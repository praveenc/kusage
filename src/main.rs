//! kusage - a local, fast CLI that displays Kiro CLI usage metrics with a
//! compact, professional TUI-style dashboard.
//!
//! Reads Kiro CLI v2 session sidecar files (`~/.kiro/sessions/cli/*.json`) or,
//! with `--store v3`, v3 session folders (`~/.kiro/sessions/<hash>/sess_*/`),
//! aggregates usage (credits, turns, requests, tool uses) by model, project,
//! and day, and renders a print-once dashboard. All processing is local: no
//! network calls, no telemetry.

mod aggregate;
mod loader;
mod loader_v3;
mod model;
mod model_v3;
mod normalized;
mod output;
mod render;
mod style;

use anyhow::Result;
use clap::Parser;
use time::{Duration, OffsetDateTime};

use crate::loader_v3::LoadStats;
use crate::normalized::Source;
use crate::style::ColorMode;

/// Display Kiro CLI usage metrics from local session data.
#[derive(Parser, Debug)]
#[command(name = "kusage", version, about, long_about = None)]
struct Cli {
    /// Which Kiro CLI session store to read.
    #[arg(long, value_enum, default_value_t = Source::V2)]
    store: Source,

    /// Only include usage from the last N days.
    #[arg(long, value_name = "DAYS")]
    since: Option<i64>,

    /// Limit ranked breakdowns and the recent feed to the top N entries.
    #[arg(long, default_value_t = 10, value_name = "N")]
    top: usize,

    /// Emit machine-readable JSON instead of the dashboard.
    #[arg(long)]
    json: bool,

    /// Disable colors and styling (plain text).
    #[arg(long)]
    plain: bool,
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    let (dir, sessions, skipped, v3_stats) = match cli.store {
        Source::V2 => {
            let dir = loader::sessions_dir()?;
            let (sessions, skipped) = loader::load_sessions(&dir)?;
            (dir, sessions, skipped, None)
        }
        Source::V3 => {
            let dir = loader_v3::sessions_dir()?;
            let loaded = loader_v3::load_sessions(&dir)?;
            (dir, loaded.sessions, 0, Some(loaded.stats))
        }
    };

    // Resolve the --since window to an absolute cutoff.
    let since = cli.since.map(|days| {
        let now = OffsetDateTime::now_utc();
        now - Duration::days(days)
    });

    let report = aggregate::aggregate(&sessions, since, cli.top.max(1));

    if cli.json {
        println!("{}", output::to_json(&report, v3_stats.as_ref())?);
        return Ok(());
    }

    if let Some(stats) = &v3_stats {
        print_v3_notes(stats);
    }

    if report.summary.sessions == 0 {
        eprintln!(
            "No Kiro CLI usage found under {}.\n\
             Set KIRO_DIR to point at your Kiro home if it lives elsewhere.",
            dir.display()
        );
        return Ok(());
    }

    let mode = ColorMode::detect(cli.plain);
    print!("{}", render::render(&report, cli.store, mode));

    if skipped > 0 {
        eprintln!("note: skipped {skipped} session file(s) that could not be parsed");
    }

    Ok(())
}

/// Say on stderr what a v3 load left out.
fn print_v3_notes(stats: &LoadStats) {
    if stats.skipped_sessions > 0 {
        eprintln!(
            "note: skipped {} session(s) that could not be read",
            stats.skipped_sessions
        );
    }
    if stats.bad_lines > 0 {
        eprintln!(
            "note: skipped {} trace line(s) that could not be read",
            stats.bad_lines
        );
    }
    for version in &stats.schema_versions {
        if version.split('.').next() != Some("1") {
            eprintln!(
                "note: kusage does not know Kiro session format {}; numbers may be wrong",
                style::clean(version)
            );
        }
    }
}
