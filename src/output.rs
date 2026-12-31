//! JSON output for scripting (`--json`).
//!
//! Serializes the aggregated report into a stable, machine-friendly shape that
//! is independent of the terminal renderer. Timestamps are emitted as RFC 3339
//! strings; dates as `YYYY-MM-DD`.

use serde::Serialize;

use crate::aggregate::{Report, SessionRow};
use crate::loader::LoadStats;
use crate::normalized::Status;
use crate::style::is_unsafe;

#[derive(Serialize)]
struct JsonReport {
    summary: JsonSummary,
    by_model: Vec<JsonGroup>,
    by_project: Vec<JsonGroup>,
    by_day: Vec<JsonDay>,
    recent: Vec<JsonRecent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<JsonSource>,
}

/// Where v3 numbers came from, and what was left out.
#[derive(Serialize)]
struct JsonSource {
    kiro_schema_versions: Vec<String>,
    empty_sessions: u64,
    skipped_sessions: u64,
    bad_lines: u64,
}

#[derive(Serialize)]
struct JsonSummary {
    sessions: usize,
    turns: usize,
    requests: u64,
    tool_uses: u64,
    credits: f64,
    input_tokens: u64,
    output_tokens: u64,
    duration_secs: f64,
    first_day: Option<String>,
    last_day: Option<String>,
    #[serde(flatten)]
    v3: Option<JsonV3Summary>,
}

/// Totals that only the v3 store has.
#[derive(Serialize)]
struct JsonV3Summary {
    tool_failures: u64,
    tool_denials: u64,
    background_credits: f64,
}

#[derive(Serialize)]
struct JsonGroup {
    label: String,
    sessions: usize,
    turns: usize,
    credits: f64,
    pct: f64,
}

#[derive(Serialize)]
struct JsonDay {
    date: String,
    credits: f64,
    sessions: usize,
}

#[derive(Serialize)]
struct JsonRecent {
    /// Null for v3 unless the user asks: Kiro makes v3 titles from the prompt.
    title: Option<String>,
    credits: f64,
    status: &'static str,
    delta_pct: Option<f64>,
    when: Option<String>,
}

/// v2 rows always have a title: a session without one gets its project, or its id.
fn v2_title(r: &SessionRow) -> Option<String> {
    let title = r.title.as_ref().or(r.has_path.then_some(&r.project));
    Some(title.unwrap_or(&r.id).clone())
}

fn status_str(s: Status) -> &'static str {
    match s {
        Status::Ok => "ok",
        Status::Unfinished => "unfinished",
        Status::Cancelled => "cancelled",
        Status::Error => "error",
    }
}

/// Serialize the report as pretty-printed JSON. `v3` holds the load counts of a
/// v3 report, and is `None` for v2.
pub fn to_json(report: &Report, v3: Option<&LoadStats>) -> anyhow::Result<String> {
    let rfc3339 = &time::format_description::well_known::Rfc3339;
    let jr = JsonReport {
        summary: JsonSummary {
            sessions: report.summary.sessions,
            turns: report.summary.turns,
            requests: report.summary.requests.unwrap_or(0),
            tool_uses: report.summary.tool_uses.unwrap_or(0),
            credits: report.summary.credits,
            input_tokens: report.summary.input_tokens,
            output_tokens: report.summary.output_tokens,
            duration_secs: report.summary.duration_secs,
            first_day: report.summary.first_day.map(|d| d.to_string()),
            last_day: report.summary.last_day.map(|d| d.to_string()),
            v3: v3.map(|_| JsonV3Summary {
                tool_failures: report.summary.tool_failures.unwrap_or(0),
                tool_denials: report.summary.tool_denials.unwrap_or(0),
                background_credits: report.summary.background_credits.unwrap_or(0.0),
            }),
        },
        by_model: report.by_model.iter().map(group).collect(),
        by_project: report.by_project.iter().map(group).collect(),
        by_day: report
            .by_day
            .iter()
            .map(|d| JsonDay {
                date: d.date.to_string(),
                credits: d.credits,
                sessions: d.sessions,
            })
            .collect(),
        recent: report
            .recent
            .iter()
            .map(|r| JsonRecent {
                title: match v3 {
                    Some(_) => r.title.clone(),
                    None => v2_title(r),
                },
                credits: r.credits,
                status: status_str(r.status),
                delta_pct: r.delta_pct,
                when: r.when.and_then(|t| t.format(rfc3339).ok()),
            })
            .collect(),
        source: v3.map(|s| JsonSource {
            kiro_schema_versions: s.schema_versions.iter().cloned().collect(),
            empty_sessions: s.empty_sessions,
            skipped_sessions: s.skipped_sessions,
            bad_lines: s.bad_lines,
        }),
    };
    Ok(escape_unsafe(&serde_json::to_string_pretty(&jr)?))
}

/// Escape the unsafe characters that JSON allows as they are, because people
/// print JSON to a terminal. They can only be inside strings, and all are below
/// U+10000. The line breaks of the layout are the only ones left alone.
fn escape_unsafe(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c != '\n' && is_unsafe(c) {
            out.push_str(&format!("\\u{:04x}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

fn group(g: &crate::aggregate::GroupRow) -> JsonGroup {
    JsonGroup {
        label: g.label.clone(),
        sessions: g.sessions,
        turns: g.turns,
        credits: g.credits,
        pct: g.pct,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aggregate::{aggregate, Span};
    use crate::normalized::{parse_ts, NormalizedSession, NormalizedTurn, Source};

    fn report(source: Source) -> Report {
        let turn = NormalizedTurn::new(
            1.0,
            Status::Unfinished,
            parse_ts("2026-12-19T08:57:09.095Z"),
        );
        let session = NormalizedSession {
            cwd: Some("/x/evil\u{1b}[31m\u{202e}/a\nb\u{9b}2J".into()),
            model_id: Some("m\u{7f}\u{1b}]0;t\u{7}".into()),
            ..NormalizedSession::new("sess_1", source, vec![turn])
        };
        aggregate(&[session], Span::default(), 10)
    }

    #[test]
    fn v3_json_adds_fields_that_v2_lacks() {
        let text = to_json(&report(Source::V2), None).unwrap();
        assert!(!text.chars().any(|c| c != '\n' && is_unsafe(c)));
        let v2: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(v2.get("source").is_none());
        assert!(v2["summary"].get("background_credits").is_none());
        // The project, not the whole path.
        assert_eq!(
            v2["recent"][0]["title"],
            "evil\u{1b}[31m\u{202e}/a\nb\u{9b}2J"
        );

        let stats = LoadStats::default();
        let text = to_json(&report(Source::V3), Some(&stats)).unwrap();
        let v3: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v3["source"]["bad_lines"], 0);
        assert_eq!(v3["summary"]["tool_denials"], 0);
        assert!(v3["recent"][0]["title"].is_null());
        assert_eq!(v3["recent"][0]["status"], "unfinished");
        // Escaped on the way out, and whole again when parsed.
        assert_eq!(v3["by_model"][0]["label"], "m\u{7f}\u{1b}]0;t\u{7}");
        assert!(!text.chars().any(|c| c != '\n' && is_unsafe(c)));
    }
}
