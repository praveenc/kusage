//! Aggregation of normalized sessions into the metrics the report renders.
//!
//! Everything here is pure: it takes `&[NormalizedSession]` and produces owned
//! summary structs. Time handling uses the end time of each turn (falling back
//! to the session's updated time) to bucket usage by day and to apply the
//! `--since` time window.

use std::collections::{HashMap, HashSet};

use time::{Date, OffsetDateTime, UtcOffset};

use crate::normalized::{NormalizedSession, NormalizedTurn, Source, Status};

/// Top-level totals across all included sessions.
#[derive(Debug, Default, Clone)]
pub struct Summary {
    pub sessions: usize,
    pub turns: usize,
    // `None` when no turn records it.
    pub requests: Option<u64>,
    pub tool_uses: Option<u64>,
    pub tool_failures: Option<u64>,
    pub tool_denials: Option<u64>,
    /// Credits charged to turns. Every breakdown splits this number.
    pub credits: f64,
    /// Credits charged outside every turn. Not part of `credits`.
    /// `None` for v2, which does not record them.
    pub background_credits: Option<f64>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Total active duration across all turns, in seconds.
    pub duration_secs: f64,
    /// Earliest and latest day observed (for the header date range).
    pub first_day: Option<Date>,
    pub last_day: Option<Date>,
}

/// A ranked breakdown row (by model, project or agent).
#[derive(Debug, Clone)]
pub struct GroupRow {
    pub label: String,
    pub sessions: usize,
    pub turns: usize,
    pub credits: f64,
    /// Share of total credits, 0.0..=100.0.
    pub pct: f64,
}

/// Per-day usage, ordered newest to oldest.
#[derive(Debug, Clone)]
pub struct DayRow {
    pub date: Date,
    pub credits: f64,
    pub sessions: usize,
}

/// One session's in-window totals.
#[derive(Debug, Clone)]
pub struct SessionRow {
    pub id: String,
    /// `None` when there is none, or when the loader left it out.
    pub title: Option<String>,
    pub project: String,
    /// Whether `project` comes from a path, and is not a placeholder.
    pub has_path: bool,
    pub credits: f64,
    pub turns: usize,
    pub cancelled_turns: usize,
    pub error_turns: usize,
    /// The worst turn.
    pub status: Status,
    /// In `Report::recent`: signed percent change in credits versus the
    /// next-older session in the list.
    pub delta_pct: Option<f64>,
    /// When the newest in-window turn ended.
    pub when: Option<OffsetDateTime>,
}

/// The full aggregated report handed to the renderer.
#[derive(Debug, Clone)]
pub struct Report {
    pub summary: Summary,
    pub by_model: Vec<GroupRow>,
    pub by_project: Vec<GroupRow>,
    pub by_agent: Vec<GroupRow>,
    pub by_day: Vec<DayRow>,
    /// Newest first.
    pub recent: Vec<SessionRow>,
    /// Most credits first.
    pub biggest: Vec<SessionRow>,
}

/// Running totals for one group of a ranked breakdown.
#[derive(Debug, Default)]
struct GroupAcc {
    credits: f64,
    sessions: usize,
    turns: usize,
}

/// Running totals for one By Day bucket.
#[derive(Debug, Default)]
struct DayAcc {
    credits: f64,
    sessions: usize,
}

/// The time that a report covers. Without limits, it covers everything.
#[derive(Debug, Default, Clone, Copy)]
pub struct Span {
    /// Only what ended at or after this time.
    pub since: Option<OffsetDateTime>,
    /// Only what ended before this time.
    pub until: Option<OffsetDateTime>,
}

impl Span {
    #[cfg(test)]
    pub fn since(since: OffsetDateTime) -> Span {
        Span {
            since: Some(since),
            until: None,
        }
    }

    fn contains(&self, at: OffsetDateTime) -> bool {
        self.since.is_none_or(|since| at >= since) && self.until.is_none_or(|until| at < until)
    }

    /// The session's turns in this span. A turn without an end time can't be
    /// placed, so it counts only when the span has no start.
    fn turns<'a>(
        &'a self,
        session: &'a NormalizedSession,
    ) -> impl Iterator<Item = &'a NormalizedTurn> {
        session
            .turns
            .iter()
            .filter(|t| t.end.map_or(self.since.is_none(), |end| self.contains(end)))
    }

    /// Credits charged to no turn. They count even when the session has no turn
    /// in the span.
    fn background_credits(&self, session: &NormalizedSession) -> f64 {
        session
            .background
            .iter()
            .filter(|c| self.contains(c.at))
            .map(|c| c.credits)
            .sum()
    }
}

/// Add `n` to a total that is unknown until something is added.
fn add(total: &mut Option<u64>, n: Option<u64>) {
    if let Some(n) = n {
        *total = Some(total.unwrap_or(0) + n);
    }
}

/// Shorten a project path to a readable label (last two path components).
/// Splits on `/` and `\` so Windows paths work too.
fn project_label(cwd: Option<&str>) -> String {
    let Some(cwd) = cwd else {
        return "(unknown)".to_string();
    };
    let parts: Vec<&str> = cwd
        .trim_end_matches(['/', '\\'])
        .split(['/', '\\'])
        .collect();
    match parts.as_slice() {
        [.., a, b] => format!("{a}/{b}"),
        [a] => a.to_string(),
        _ => cwd.to_string(),
    }
}

/// The project label for a v3 path. Unlike [`project_label`], empty parts don't
/// count, so `/solo` is `solo` and `/a//b` is `a/b`.
fn project_label_v3(cwd: Option<&str>) -> String {
    let Some(cwd) = cwd else {
        return "(unknown)".to_string();
    };
    let mut parts = cwd.rsplit(['/', '\\']).filter(|p| !p.is_empty());
    match (parts.next(), parts.next()) {
        (Some(b), Some(a)) => format!("{a}/{b}"),
        (Some(a), None) => a.to_string(),
        _ => cwd.to_string(),
    }
}

/// The label of the project that a session ran in.
fn session_project(session: &NormalizedSession) -> String {
    let cwd = session.cwd.as_deref();
    match session.source {
        Source::V2 => project_label(cwd),
        Source::V3 => project_label_v3(cwd),
    }
}

/// Aggregate sessions into a full report.
///
/// `span` applies to *turns*: a session that starts before it contributes only
/// its later turns, so every section covers the same dates. `top_n` limits the
/// ranked breakdowns and the session lists, but not the days.
pub fn aggregate(sessions: &[NormalizedSession], span: Span, top_n: usize) -> Report {
    // Sessions with at least one in-window turn.
    let included: Vec<&NormalizedSession> = sessions
        .iter()
        .filter(|s| span.turns(s).next().is_some())
        .collect();

    let mut summary = Summary {
        sessions: included.len(),
        background_credits: sessions
            .iter()
            .filter(|s| s.source == Source::V3)
            .map(|s| span.background_credits(s))
            .reduce(|a, b| a + b),
        ..Default::default()
    };
    let mut duration_ms = 0u64;
    let mut by_model: HashMap<String, GroupAcc> = HashMap::new();
    let mut by_project: HashMap<String, GroupAcc> = HashMap::new();
    let mut by_agent: HashMap<String, GroupAcc> = HashMap::new();
    let mut by_day: HashMap<Date, DayAcc> = HashMap::new();

    for session in &included {
        let mut s_credits = 0.0;
        let mut s_turns = 0usize;
        let mut days_seen: HashSet<Date> = HashSet::new();

        for turn in span.turns(session) {
            s_credits += turn.credits;
            s_turns += 1;

            summary.turns += 1;
            summary.credits += turn.credits;
            add(&mut summary.requests, turn.requests);
            add(&mut summary.tool_uses, turn.tool_calls);
            add(&mut summary.tool_failures, turn.tool_failures);
            add(&mut summary.tool_denials, turn.tool_denials);
            summary.input_tokens += turn.input_tokens.unwrap_or(0);
            summary.output_tokens += turn.output_tokens.unwrap_or(0);
            summary.duration_secs += turn.duration_secs.unwrap_or(0.0);
            duration_ms = duration_ms.saturating_add(turn.duration_ms.unwrap_or(0));

            // Bucket credits by the UTC day the turn ended, and track the date range.
            if let Some(day) = turn.end.map(|t| t.to_offset(UtcOffset::UTC).date()) {
                by_day.entry(day).or_default().credits += turn.credits;
                days_seen.insert(day);
                summary.first_day = Some(summary.first_day.map_or(day, |d| d.min(day)));
                summary.last_day = Some(summary.last_day.map_or(day, |d| d.max(day)));
            }
        }

        // Count this session once per day it was active in-window.
        for day in days_seen {
            by_day.entry(day).or_default().sessions += 1;
        }

        let agent = session.agent.as_deref().unwrap_or("(unknown)");
        let model = session.model_id.as_deref().unwrap_or("(unknown)");
        for acc in [
            by_model.entry(model.to_string()).or_default(),
            by_project.entry(session_project(session)).or_default(),
            by_agent.entry(agent.to_string()).or_default(),
        ] {
            acc.credits += s_credits;
            acc.sessions += 1;
            acc.turns += s_turns;
        }
    }

    summary.duration_secs += duration_ms as f64 / 1000.0;

    let mut rows: Vec<SessionRow> = included.iter().map(|s| session_row(s, &span)).collect();
    // The order of a sum can change its last bit. v3 adds up sessions, as the
    // peer version does, and v2 adds up turns, as it always did. In the same way, equal
    // times go by id in v3, and stay in load order in v2.
    if included.iter().all(|s| s.source == Source::V3) {
        summary.credits = rows.iter().map(|r| r.credits).sum::<f64>() + 0.0;
        rows.sort_by(|a, b| a.id.cmp(&b.id));
    }

    let total = summary.credits.max(f64::EPSILON);

    let mut by_day: Vec<DayRow> = by_day
        .into_iter()
        .map(|(date, acc)| DayRow {
            date,
            credits: acc.credits,
            sessions: acc.sessions,
        })
        .collect();
    // Newest day first, like the recent sessions.
    by_day.sort_by_key(|r| std::cmp::Reverse(r.date));

    Report {
        summary,
        by_model: rank_groups(by_model, total, top_n),
        by_project: rank_groups(by_project, total, top_n),
        by_agent: rank_groups(by_agent, total, top_n),
        by_day,
        recent: recent(rows.clone(), top_n),
        biggest: biggest(rows, top_n),
    }
}

/// Turn a label -> totals map into a ranked, truncated list. Ties on credits
/// are broken by label, so the order is stable from run to run.
fn rank_groups(map: HashMap<String, GroupAcc>, total: f64, top_n: usize) -> Vec<GroupRow> {
    let mut rows: Vec<GroupRow> = map
        .into_iter()
        .map(|(label, acc)| GroupRow {
            label,
            sessions: acc.sessions,
            turns: acc.turns,
            credits: acc.credits,
            pct: acc.credits / total * 100.0,
        })
        .collect();
    rows.sort_by(|a, b| {
        b.credits
            .total_cmp(&a.credits)
            .then_with(|| a.label.cmp(&b.label))
    });
    rows.truncate(top_n);
    rows
}

/// One session's row. Only turns in `span` count, so the row agrees with the rest
/// of the report.
fn session_row(session: &NormalizedSession, span: &Span) -> SessionRow {
    let turns: Vec<_> = span.turns(session).collect();
    let count = |status| turns.iter().filter(|t| t.status == status).count();
    SessionRow {
        id: session.id.clone(),
        title: session.title.clone(),
        project: session_project(session),
        has_path: session.cwd.is_some(),
        credits: turns.iter().map(|t| t.credits).sum(),
        turns: turns.len(),
        cancelled_turns: count(Status::Cancelled),
        error_turns: count(Status::Error),
        status: turns.iter().fold(Status::Ok, |s, t| s.worst(t.status)),
        delta_pct: None,
        when: (turns.iter().filter_map(|t| t.end).max())
            .or(session.updated)
            .or(session.created),
    }
}

/// The newest sessions first, each with its change from the next one.
fn recent(mut rows: Vec<SessionRow>, top_n: usize) -> Vec<SessionRow> {
    rows.sort_by_key(|r| std::cmp::Reverse(r.when));
    rows.truncate(top_n);
    for i in 1..rows.len() {
        let older = rows[i].credits;
        if older.abs() >= f64::EPSILON {
            rows[i - 1].delta_pct = Some((rows[i - 1].credits - older) / older * 100.0);
        }
    }
    rows
}

/// The sessions with the most credits first.
fn biggest(mut rows: Vec<SessionRow>, top_n: usize) -> Vec<SessionRow> {
    rows.sort_by(|a, b| {
        b.credits
            .total_cmp(&a.credits)
            .then_with(|| a.id.cmp(&b.id))
    });
    rows.truncate(top_n);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::normalized::{parse_ts, Charge};

    fn status(s: &str) -> Status {
        match s {
            "Cancelled" => Status::Cancelled,
            "Error" => Status::Error,
            _ => Status::Ok,
        }
    }

    /// Build a session with a given model, cwd, and a list of
    /// (credits, status, end_timestamp) turns.
    fn make_session(
        id: &str,
        model: &str,
        cwd: &str,
        turns: &[(f64, &str, &str)],
    ) -> NormalizedSession {
        let turns: Vec<_> = turns
            .iter()
            .map(|(c, s, ts)| NormalizedTurn::new(*c, status(s), parse_ts(ts)))
            .collect();
        NormalizedSession {
            cwd: Some(cwd.to_string()),
            title: Some(format!("t-{id}")),
            model_id: Some(model.to_string()),
            ..NormalizedSession::new(id, Source::V2, turns)
        }
    }

    fn fixtures() -> Vec<NormalizedSession> {
        vec![
            make_session(
                "s1",
                "opus",
                "/a/proj-x",
                &[(2.0, "UserTurnEnd", "2026-07-01T10:00:00Z")],
            ),
            make_session(
                "s2",
                "opus",
                "/a/proj-x",
                &[(3.0, "Cancelled", "2026-07-02T10:00:00Z")],
            ),
            make_session(
                "s3",
                "sonnet",
                "/a/proj-y",
                &[(1.0, "Error", "2026-07-02T12:00:00Z")],
            ),
        ]
    }

    #[test]
    fn summary_totals() {
        let r = aggregate(&fixtures(), Span::default(), 10);
        assert_eq!(r.summary.sessions, 3);
        assert_eq!(r.summary.turns, 3);
        assert!((r.summary.credits - 6.0).abs() < 1e-9);
    }

    #[test]
    fn by_model_ranked_desc_with_pct() {
        let r = aggregate(&fixtures(), Span::default(), 10);
        assert_eq!(r.by_model.len(), 2);
        // opus = 5.0, sonnet = 1.0
        assert_eq!(r.by_model[0].label, "opus");
        assert!((r.by_model[0].credits - 5.0).abs() < 1e-9);
        assert!((r.by_model[0].pct - (5.0 / 6.0 * 100.0)).abs() < 1e-6);
        assert_eq!(r.by_model[1].label, "sonnet");
    }

    #[test]
    fn by_project_uses_short_labels() {
        let r = aggregate(&fixtures(), Span::default(), 10);
        let labels: Vec<&str> = r.by_project.iter().map(|g| g.label.as_str()).collect();
        assert!(labels.contains(&"a/proj-x"));
        assert!(labels.contains(&"a/proj-y"));
    }

    #[test]
    fn by_day_bucketed_and_sorted_descending() {
        let r = aggregate(&fixtures(), Span::default(), 10);
        assert_eq!(r.by_day.len(), 2);
        // Newest day first.
        assert!(r.by_day[0].date > r.by_day[1].date);
        // 2026-07-02 (newest) has 3.0 + 1.0 = 4.0 credits.
        assert_eq!(r.by_day[0].date.to_string(), "2026-07-02");
        assert!((r.by_day[0].credits - 4.0).abs() < 1e-9);
    }

    #[test]
    fn days_are_utc_in_any_time_zone() {
        // 2026-07-01 23:30 and 2026-07-03 01:00 in UTC.
        let turns = [
            (1.0, "UserTurnEnd", "2026-07-02T08:30:00+09:00"),
            (2.0, "UserTurnEnd", "2026-07-02T20:00:00-05:00"),
        ];
        let r = aggregate(
            &[make_session("s", "m", "/a/b", &turns)],
            Span::default(),
            10,
        );
        let days: Vec<_> = r.by_day.iter().map(|d| d.date.to_string()).collect();
        assert_eq!(days, ["2026-07-03", "2026-07-01"]);
        assert_eq!(r.summary.first_day, Some(r.by_day[1].date));
    }

    #[test]
    fn top_n_truncates_breakdowns() {
        let r = aggregate(&fixtures(), Span::default(), 1);
        assert_eq!(r.by_model.len(), 1);
        assert_eq!(r.recent.len(), 1);
    }

    #[test]
    fn recent_is_reverse_chronological() {
        let r = aggregate(&fixtures(), Span::default(), 10);
        // Newest activity first: s2/s3 are on 07-02, s1 on 07-01.
        assert!(r.recent[0].when >= r.recent[1].when);
        assert!(r.recent[1].when >= r.recent[2].when);
    }

    #[test]
    fn status_derived_from_worst_turn() {
        let s = make_session(
            "mix",
            "opus",
            "/a/b",
            &[
                (1.0, "UserTurnEnd", "2026-07-01T10:00:00Z"),
                (1.0, "Error", "2026-07-01T10:05:00Z"),
            ],
        );
        let r = aggregate(&[s], Span::default(), 10);
        assert_eq!(r.recent[0].status, Status::Error);
    }

    #[test]
    fn since_filter_excludes_old_sessions() {
        let cutoff = parse_ts("2026-07-02T00:00:00Z").unwrap();
        let r = aggregate(&fixtures(), Span::since(cutoff), 10);
        // Only s2 and s3 are on/after the cutoff.
        assert_eq!(r.summary.sessions, 2);
    }

    #[test]
    fn since_window_applies_at_turn_level_across_all_sections() {
        // A single session spanning the cutoff: one old turn, one in-window turn.
        let spanning = make_session(
            "span",
            "opus",
            "/a/proj-x",
            &[
                (10.0, "UserTurnEnd", "2026-07-01T09:00:00Z"), // before cutoff
                (4.0, "UserTurnEnd", "2026-07-03T09:00:00Z"),  // in window
            ],
        );
        let cutoff = parse_ts("2026-07-02T00:00:00Z").unwrap();
        let r = aggregate(&[spanning], Span::since(cutoff), 10);

        // Only the in-window turn counts, everywhere.
        assert_eq!(r.summary.turns, 1);
        assert!((r.summary.credits - 4.0).abs() < 1e-9);

        // By Day must not include the pre-cutoff day (the original bug).
        assert_eq!(r.by_day.len(), 1);
        assert_eq!(r.by_day[0].date.to_string(), "2026-07-03");
        assert!((r.by_day[0].credits - 4.0).abs() < 1e-9);

        // By Model / By Project reflect the same in-window total.
        assert!((r.by_model[0].credits - 4.0).abs() < 1e-9);
        assert!((r.by_project[0].credits - 4.0).abs() < 1e-9);

        // Recent feed uses the in-window credit total too.
        assert!((r.recent[0].credits - 4.0).abs() < 1e-9);

        // Summary date range is bounded by the window.
        assert_eq!(r.summary.first_day.unwrap().to_string(), "2026-07-03");
        assert_eq!(r.summary.last_day.unwrap().to_string(), "2026-07-03");
    }

    #[test]
    fn since_excludes_sessions_with_no_in_window_turns() {
        let old = make_session(
            "old",
            "opus",
            "/a/proj-x",
            &[(5.0, "UserTurnEnd", "2026-07-01T09:00:00Z")],
        );
        let cutoff = parse_ts("2026-07-02T00:00:00Z").unwrap();
        let r = aggregate(&[old], Span::since(cutoff), 10);
        assert_eq!(r.summary.sessions, 0);
        assert_eq!(r.by_day.len(), 0);
    }

    #[test]
    fn project_label_handles_unix_and_windows_paths() {
        assert_eq!(project_label(Some("/a/proj-x")), "a/proj-x");
        assert_eq!(project_label(Some("/a/proj-y/")), "a/proj-y");
        assert_eq!(project_label(Some(r"C:\Users\me\proj")), "me/proj");
        assert_eq!(project_label(Some(r"C:\Users\me\proj\")), "me/proj");
        assert_eq!(project_label(Some("proj-z")), "proj-z");
        assert_eq!(project_label(None), "(unknown)");
    }

    #[test]
    fn rank_ties_break_by_label() {
        let sessions = vec![
            make_session(
                "a",
                "zeta",
                "/p/z",
                &[(1.0, "UserTurnEnd", "2026-07-01T10:00:00Z")],
            ),
            make_session(
                "b",
                "alpha",
                "/p/a",
                &[(1.0, "UserTurnEnd", "2026-07-01T10:00:00Z")],
            ),
            make_session(
                "c",
                "mid",
                "/p/m",
                &[(1.0, "UserTurnEnd", "2026-07-01T10:00:00Z")],
            ),
        ];
        let r = aggregate(&sessions, Span::default(), 10);
        let labels: Vec<&str> = r.by_model.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, ["alpha", "mid", "zeta"]);
    }

    #[test]
    fn worst_status_orders_error_over_cancelled() {
        assert_eq!(Status::Ok.worst(Status::Cancelled), Status::Cancelled);
        assert_eq!(Status::Cancelled.worst(Status::Error), Status::Error);
        assert_eq!(Status::Ok.worst(Status::Ok), Status::Ok);
        assert_eq!(Status::Unfinished.worst(Status::Ok), Status::Unfinished);
        assert_eq!(
            Status::Unfinished.worst(Status::Cancelled),
            Status::Cancelled
        );
    }

    #[test]
    fn v3_project_label_ignores_empty_parts() {
        for (path, want) in [
            ("/a/proj-x/", "a/proj-x"),
            ("/a//b", "a/b"),
            (r"C:\Users\me\proj", "me/proj"),
            ("/solo", "solo"),
            ("/", "/"),
        ] {
            assert_eq!(project_label_v3(Some(path)), want);
        }
        assert_eq!(project_label_v3(None), "(unknown)");
    }

    #[test]
    fn v3_recent_shows_the_project() {
        let mut s = make_session("a", "m", "/x/y/z", &[(1.0, "", "2026-07-01T10:00:00Z")]);
        s.source = Source::V3;
        assert_eq!(
            aggregate(&[s], Span::default(), 10).recent[0].project,
            "y/z"
        );
    }

    #[test]
    fn equal_times_go_by_id_in_v3() {
        let at = [(1.0, "", "2026-07-01T10:00:00Z")];
        let ids = |source| {
            let sessions = ["b", "a"].map(|id| {
                let mut s = make_session(id, "m", "/p", &at);
                s.source = source;
                s
            });
            let rows = aggregate(&sessions, Span::default(), 10).recent;
            rows.into_iter().map(|r| r.id).collect::<String>()
        };
        assert_eq!(
            (ids(Source::V3), ids(Source::V2)),
            ("ab".into(), "ba".into())
        );
    }

    #[test]
    fn background_credits_follow_the_window_without_a_turn() {
        let mut s = make_session("a", "m", "/p", &[(1.0, "", "2026-07-01T10:00:00Z")]);
        s.source = Source::V3;
        s.background = ["2026-07-01T10:00:00Z", "2026-07-03T10:00:00Z"]
            .map(|at| Charge {
                at: parse_ts(at).unwrap(),
                credits: 0.5,
            })
            .to_vec();
        let all = aggregate(std::slice::from_ref(&s), Span::default(), 10).summary;
        assert_eq!((all.credits, all.background_credits), (1.0, Some(1.0)));
        let cutoff = parse_ts("2026-07-02T00:00:00Z").unwrap();
        let late = aggregate(&[s], Span::since(cutoff), 10).summary;
        assert_eq!((late.sessions, late.background_credits), (0, Some(0.5)));
    }

    #[test]
    fn whole_milliseconds_add_up_in_any_order() {
        let mut sessions: Vec<_> = [100, 200, 300, 700]
            .map(|ms| {
                let mut s = make_session("a", "m", "/p", &[(1.0, "", "2026-07-01T10:00:00Z")]);
                s.turns[0].duration_ms = Some(ms);
                s
            })
            .to_vec();
        assert_eq!(
            aggregate(&sessions, Span::default(), 10)
                .summary
                .duration_secs,
            1.3
        );
        sessions.reverse();
        assert_eq!(
            aggregate(&sessions, Span::default(), 10)
                .summary
                .duration_secs,
            1.3
        );
    }

    #[test]
    fn span_can_end_before_the_newest_turn() {
        let span = Span {
            since: parse_ts("2026-07-01T00:00:00Z"),
            until: parse_ts("2026-07-02T10:00:00Z"),
        };
        let r = aggregate(&fixtures(), span, 10);
        assert_eq!((r.summary.sessions, r.recent[0].id.as_str()), (1, "s1"));
    }

    #[test]
    fn undated_turns_count_only_without_a_start() {
        let turns = vec![NormalizedTurn::new(2.0, Status::Ok, None)];
        let s = [NormalizedSession::new("a", Source::V2, turns)];
        let until = Span {
            since: None,
            until: parse_ts("2026-07-02T10:00:00Z"),
        };
        assert_eq!(aggregate(&s, until, 10).summary.turns, 1);
        let since = Span::since(parse_ts("2020-01-01T00:00:00Z").unwrap());
        assert_eq!(aggregate(&s, since, 10).summary.turns, 0);
    }

    #[test]
    fn unrecorded_counts_are_unknown() {
        let mut sessions = fixtures();
        sessions[0].turns[0].requests = Some(2);
        let s = aggregate(&sessions, Span::default(), 10).summary;
        assert_eq!((s.requests, s.tool_failures), (Some(2), None));
        assert_eq!(s.background_credits, None);
    }

    #[test]
    fn biggest_and_agents_rank_by_credits() {
        let mut sessions = fixtures();
        sessions[0].agent = Some("vibe".into());
        let r = aggregate(&sessions, Span::default(), 10);
        let ids: Vec<_> = r.biggest.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["s2", "s1", "s3"]);
        let agents: Vec<_> = r.by_agent.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(agents, ["(unknown)", "vibe"]);
        assert_eq!(
            (r.biggest[0].cancelled_turns, r.biggest[2].error_turns),
            (1, 1)
        );
    }
}
