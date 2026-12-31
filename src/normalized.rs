//! Version-neutral session model.
//!
//! Each store loader (v2 sidecar, v3 trace) converts its own format
//! into these types, and `aggregate` reads only these. Timestamps are parsed
//! once, at load.
// Some fields are kept for later reports.
#![allow(dead_code)]

use time::OffsetDateTime;

/// Which Kiro store a session came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Source {
    /// `sessions/cli`, written by Kiro CLI v2.
    V2,
    /// `sessions/<workspace hash>`, written by Kiro CLI v3.
    V3,
}

/// Status of a turn or session, from best to worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// Turn completed normally.
    Ok,
    /// Turn has no end yet (v3 only): it is running, or Kiro stopped in the
    /// middle of it.
    Unfinished,
    /// Turn was cancelled or interrupted.
    Cancelled,
    /// Turn errored, was refused or truncated, or a tool use was rejected.
    Error,
}

impl Status {
    /// Map a v3 `turn_end.stopReason`. Unknown or missing values count as Ok,
    /// as in v2.
    pub fn from_v3_stop_reason(reason: Option<&str>) -> Status {
        match reason {
            Some("cancelled") => Status::Cancelled,
            Some("error" | "refusal" | "max_tokens" | "max_turn_requests") => Status::Error,
            _ => Status::Ok,
        }
    }

    /// The worse of two statuses (Error > Cancelled > Unfinished > Ok).
    pub fn worst(self, other: Status) -> Status {
        self.max(other)
    }
}

/// One session, whichever store it came from.
#[derive(Debug, Clone)]
pub struct NormalizedSession {
    pub id: String,
    pub source: Source,
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub model_id: Option<String>,
    pub agent: Option<String>,
    pub effort: Option<String>,
    pub created: Option<OffsetDateTime>,
    pub updated: Option<OffsetDateTime>,
    pub turns: Vec<NormalizedTurn>,
    /// Credits charged to the session but to no turn (growth of the v3
    /// `creditSplit.auxiliary`). Always empty for v2.
    pub background: Vec<Charge>,
}

impl NormalizedSession {
    /// A session with only its turns.
    pub fn new(id: &str, source: Source, turns: Vec<NormalizedTurn>) -> Self {
        NormalizedSession {
            id: id.to_string(),
            source,
            cwd: None,
            title: None,
            model_id: None,
            agent: None,
            effort: None,
            created: None,
            updated: None,
            turns,
            background: Vec::new(),
        }
    }
}

/// Credits charged at one moment, outside every turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Charge {
    pub at: OffsetDateTime,
    pub credits: f64,
}

/// One user turn: a prompt and the agent work it drove.
#[derive(Debug, Clone)]
pub struct NormalizedTurn {
    /// v3 `executionId`; v2 turns have no id.
    pub id: Option<String>,
    pub end: Option<OffsetDateTime>,
    pub credits: f64,
    pub status: Status,
    /// v2 duration, which has nanoseconds.
    pub duration_secs: Option<f64>,
    /// v3 duration. Whole numbers add up to the same total in any order.
    pub duration_ms: Option<u64>,
    pub requests: Option<u64>,
    pub tool_calls: Option<u64>,
    pub tool_failures: Option<u64>,
    pub tool_denials: Option<u64>,
    pub mcp_calls: Option<u64>,
    pub sub_agents: Vec<String>,
    pub context_pct: Option<f64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

impl NormalizedTurn {
    /// A turn with only credits, status and end time set.
    pub fn new(credits: f64, status: Status, end: Option<OffsetDateTime>) -> Self {
        NormalizedTurn {
            id: None,
            end,
            credits,
            status,
            duration_secs: None,
            duration_ms: None,
            requests: None,
            tool_calls: None,
            tool_failures: None,
            tool_denials: None,
            mcp_calls: None,
            sub_agents: Vec::new(),
            context_pct: None,
            input_tokens: None,
            output_tokens: None,
        }
    }
}

/// Parse an RFC 3339 timestamp, as both Kiro stores write them.
pub fn parse_ts(s: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v3_stop_reasons_map_to_status() {
        assert_eq!(Status::from_v3_stop_reason(Some("end_turn")), Status::Ok);
        assert_eq!(
            Status::from_v3_stop_reason(Some("cancelled")),
            Status::Cancelled
        );
        for r in ["error", "refusal", "max_tokens", "max_turn_requests"] {
            assert_eq!(Status::from_v3_stop_reason(Some(r)), Status::Error);
        }
        assert_eq!(Status::from_v3_stop_reason(Some("new_reason")), Status::Ok);
        assert_eq!(Status::from_v3_stop_reason(None), Status::Ok);
    }

    #[test]
    fn parses_v3_millisecond_timestamps() {
        assert!(parse_ts("2026-12-19T08:57:09.095Z").is_some());
    }
}
