//! Aggregation of normalized sessions into the metrics the report renders.
//!
//! Everything here is pure: it takes `&[NormalizedSession]` and produces owned
//! summary structs. Time handling uses the end time of each turn (falling back
//! to the session's updated time) to bucket usage by day and to apply the
//! `--since` time window.

use std::collections::{HashMap, HashSet};

use time::{Date, OffsetDateTime};

use crate::normalized::{NormalizedSession, NormalizedTurn, Status};

/// Top-level totals across all included sessions.
#[derive(Debug, Default, Clone)]
pub struct Summary {
    pub sessions: usize,
    pub turns: usize,
    pub requests: u64,
    pub tool_uses: u64,
    pub credits: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Total active duration across all turns, in seconds.
    pub duration_secs: f64,
    /// Earliest and latest day observed (for the header date range).
    pub first_day: Option<Date>,
    pub last_day: Option<Date>,
}

/// A ranked breakdown row (used for By Model, By Project).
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

/// A recent session entry for the reverse-chronological feed.
#[derive(Debug, Clone)]
pub struct RecentRow {
    pub title: String,
    pub credits: f64,
    pub status: Status,
    /// Signed percent change in credits versus the previous session in the feed.
    pub delta_pct: Option<f64>,
    pub when: Option<OffsetDateTime>,
}

/// The full aggregated report handed to the renderer.
#[derive(Debug, Clone)]
pub struct Report {
    pub summary: Summary,
    pub by_model: Vec<GroupRow>,
    pub by_project: Vec<GroupRow>,
    pub by_day: Vec<DayRow>,
    pub recent: Vec<RecentRow>,
}

/// Running totals for one By Model / By Project group.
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

/// A turn is in-window when there is no cutoff, or it ended on/after the
/// cutoff. Turns without an end time are kept only when there is no window
/// (we cannot place them in time otherwise).
fn in_window(turn: &NormalizedTurn, since: Option<OffsetDateTime>) -> bool {
    match since {
        None => true,
        Some(cutoff) => turn.end.is_some_and(|t| t >= cutoff),
    }
}

/// The session's in-window turns.
fn window_turns(
    session: &NormalizedSession,
    since: Option<OffsetDateTime>,
) -> impl Iterator<Item = &NormalizedTurn> {
    session.turns.iter().filter(move |t| in_window(t, since))
}

/// Best available timestamp for a session: latest turn end, else updated,
/// else created.
fn session_time(session: &NormalizedSession) -> Option<OffsetDateTime> {
    session
        .turns
        .iter()
        .filter_map(|t| t.end)
        .max()
        .or(session.updated)
        .or(session.created)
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

/// Aggregate sessions into a full report.
///
/// `since` optionally drops usage older than the cutoff. The window is applied
/// at the *turn* level: a session that spans the cutoff contributes only the
/// turns that fall inside the window, so the Summary, By Model, By Project, and
/// By Day sections all agree on the same date range. Recent Sessions lists
/// sessions with any in-window activity, using their in-window totals.
/// `top_n` limits the By-X breakdowns and recent feed length.
pub fn aggregate(
    sessions: &[NormalizedSession],
    since: Option<OffsetDateTime>,
    top_n: usize,
) -> Report {
    // Sessions with at least one in-window turn.
    let included: Vec<&NormalizedSession> = sessions
        .iter()
        .filter(|s| window_turns(s, since).next().is_some())
        .collect();

    let mut summary = Summary {
        sessions: included.len(),
        ..Default::default()
    };
    let mut by_model: HashMap<String, GroupAcc> = HashMap::new();
    let mut by_project: HashMap<String, GroupAcc> = HashMap::new();
    let mut by_day: HashMap<Date, DayAcc> = HashMap::new();

    for session in &included {
        let mut s_credits = 0.0;
        let mut s_turns = 0usize;
        let mut days_seen: HashSet<Date> = HashSet::new();

        for turn in window_turns(session, since) {
            s_credits += turn.credits;
            s_turns += 1;

            summary.turns += 1;
            summary.credits += turn.credits;
            summary.requests += turn.requests.unwrap_or(0);
            summary.tool_uses += turn.tool_calls.unwrap_or(0);
            summary.input_tokens += turn.input_tokens.unwrap_or(0);
            summary.output_tokens += turn.output_tokens.unwrap_or(0);
            summary.duration_secs += turn.duration_secs.unwrap_or(0.0);

            // Bucket credits by the day the turn ended, and track the date range.
            if let Some(day) = turn.end.map(|t| t.date()) {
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

        let model = session.model_id.as_deref().unwrap_or("(unknown)");
        for acc in [
            by_model.entry(model.to_string()).or_default(),
            by_project
                .entry(project_label(session.cwd.as_deref()))
                .or_default(),
        ] {
            acc.credits += s_credits;
            acc.sessions += 1;
            acc.turns += s_turns;
        }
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
    // Most recent day first, matching the reverse-chronological Recent feed.
    by_day.sort_by_key(|r| std::cmp::Reverse(r.date));

    Report {
        summary,
        by_model: rank_groups(by_model, total, top_n),
        by_project: rank_groups(by_project, total, top_n),
        by_day,
        recent: build_recent(&included, since, top_n),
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

/// Build the reverse-chronological recent feed with signed deltas.
///
/// Credits and status reflect only in-window turns (see [`aggregate`]), so the
/// feed agrees with the rest of the report under a `--since` window.
fn build_recent(
    sessions: &[&NormalizedSession],
    since: Option<OffsetDateTime>,
    top_n: usize,
) -> Vec<RecentRow> {
    let win_credits =
        |s: &NormalizedSession| -> f64 { window_turns(s, since).map(|t| t.credits).sum() };

    // Order by most recent activity, newest first.
    let mut ordered: Vec<(&NormalizedSession, Option<OffsetDateTime>)> =
        sessions.iter().map(|s| (*s, session_time(s))).collect();
    ordered.sort_by_key(|x| std::cmp::Reverse(x.1));
    ordered.truncate(top_n);

    let mut rows = Vec::with_capacity(ordered.len());
    for (i, (session, when)) in ordered.iter().enumerate() {
        let credits = win_credits(session);
        // Status: worst in-window turn status wins (Error > Cancelled > Ok).
        let status = window_turns(session, since).fold(Status::Ok, |acc, t| acc.worst(t.status));

        // Delta vs the next-older session in the feed.
        let delta_pct = ordered.get(i + 1).and_then(|(prev, _)| {
            let prev_credits = win_credits(prev);
            if prev_credits.abs() < f64::EPSILON {
                None
            } else {
                Some((credits - prev_credits) / prev_credits * 100.0)
            }
        });

        let title = session
            .title
            .clone()
            .or_else(|| session.cwd.clone())
            .unwrap_or_else(|| session.id.clone());

        rows.push(RecentRow {
            title,
            credits,
            status,
            delta_pct,
            when: *when,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::normalized::{parse_ts, Source};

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
        NormalizedSession {
            id: id.to_string(),
            source: Source::V2,
            cwd: Some(cwd.to_string()),
            title: Some(format!("t-{id}")),
            model_id: Some(model.to_string()),
            agent: None,
            effort: None,
            created: None,
            updated: parse_ts(turns.last().map(|t| t.2).unwrap_or("2026-07-01T00:00:00Z")),
            turns: turns
                .iter()
                .map(|(c, s, ts)| NormalizedTurn::new(*c, status(s), parse_ts(ts)))
                .collect(),
            unattributed_credits: 0.0,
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
        let r = aggregate(&fixtures(), None, 10);
        assert_eq!(r.summary.sessions, 3);
        assert_eq!(r.summary.turns, 3);
        assert!((r.summary.credits - 6.0).abs() < 1e-9);
    }

    #[test]
    fn by_model_ranked_desc_with_pct() {
        let r = aggregate(&fixtures(), None, 10);
        assert_eq!(r.by_model.len(), 2);
        // opus = 5.0, sonnet = 1.0
        assert_eq!(r.by_model[0].label, "opus");
        assert!((r.by_model[0].credits - 5.0).abs() < 1e-9);
        assert!((r.by_model[0].pct - (5.0 / 6.0 * 100.0)).abs() < 1e-6);
        assert_eq!(r.by_model[1].label, "sonnet");
    }

    #[test]
    fn by_project_uses_short_labels() {
        let r = aggregate(&fixtures(), None, 10);
        let labels: Vec<&str> = r.by_project.iter().map(|g| g.label.as_str()).collect();
        assert!(labels.contains(&"a/proj-x"));
        assert!(labels.contains(&"a/proj-y"));
    }

    #[test]
    fn by_day_bucketed_and_sorted_descending() {
        let r = aggregate(&fixtures(), None, 10);
        assert_eq!(r.by_day.len(), 2);
        // Newest day first.
        assert!(r.by_day[0].date > r.by_day[1].date);
        // 2026-07-02 (newest) has 3.0 + 1.0 = 4.0 credits.
        assert_eq!(r.by_day[0].date.to_string(), "2026-07-02");
        assert!((r.by_day[0].credits - 4.0).abs() < 1e-9);
    }

    #[test]
    fn top_n_truncates_breakdowns() {
        let r = aggregate(&fixtures(), None, 1);
        assert_eq!(r.by_model.len(), 1);
        assert_eq!(r.recent.len(), 1);
    }

    #[test]
    fn recent_is_reverse_chronological() {
        let r = aggregate(&fixtures(), None, 10);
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
        let r = aggregate(&[s], None, 10);
        assert_eq!(r.recent[0].status, Status::Error);
    }

    #[test]
    fn since_filter_excludes_old_sessions() {
        let cutoff = parse_ts("2026-07-02T00:00:00Z").unwrap();
        let r = aggregate(&fixtures(), Some(cutoff), 10);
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
        let r = aggregate(&[spanning], Some(cutoff), 10);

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
        let r = aggregate(&[old], Some(cutoff), 10);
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
        let r = aggregate(&sessions, None, 10);
        let labels: Vec<&str> = r.by_model.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, ["alpha", "mid", "zeta"]);
    }

    #[test]
    fn worst_status_orders_error_over_cancelled() {
        assert_eq!(Status::Ok.worst(Status::Cancelled), Status::Cancelled);
        assert_eq!(Status::Cancelled.worst(Status::Error), Status::Error);
        assert_eq!(Status::Ok.worst(Status::Ok), Status::Ok);
    }
}
