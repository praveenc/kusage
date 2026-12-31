//! kusage shows what your Kiro CLI sessions cost in credits, and on what.
//!
//! It loads the sessions of one Kiro store (v3 by default, or v2), adds them up
//! and prints one screen, every table, or JSON. All processing is local: no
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
mod trend;
mod window;

use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use clap::error::ErrorKind as Usage;
use clap::{CommandFactory, Parser};
use time::{Date, Duration, OffsetDateTime};

use crate::aggregate::{aggregate, Span};
use crate::loader::LoadStats;
use crate::normalized::{NormalizedSession, NormalizedTurn, Source};
use crate::render::{chart_room, Period, View};
use crate::style::{clean, Style};
use crate::trend::Daily;
use crate::window::{start_of, Day, Since, Window};

#[derive(Parser, Debug)]
#[command(name = "kusage", version, about = ABOUT, after_help = EXAMPLES)]
struct Cli {
    /// Start this many days ago, counting today, or on this date
    #[arg(long, value_name = "DAYS|DATE", conflicts_with = "day")]
    since: Option<Since>,

    /// Show one day: a date, today or yesterday
    #[arg(long, value_name = "DATE")]
    day: Option<Day>,

    /// Show every table and every day
    #[arg(long, overrides_with = "all")]
    all: bool,

    /// Rows in each table of --all, and in each ranked list of --json
    #[arg(long, value_name = "N", default_value = "10", value_parser = parse_top)]
    top: usize,

    /// Print the report as JSON
    #[arg(long, overrides_with = "json")]
    json: bool,

    /// Turn off colors
    #[arg(long, overrides_with = "plain")]
    plain: bool,

    /// Draw with ASCII characters only
    #[arg(long, overrides_with = "ascii")]
    ascii: bool,

    /// Show session titles, which Kiro makes from your first prompt
    #[arg(long, overrides_with = "titles")]
    titles: bool,

    /// Read the sessions of Kiro CLI v3 or v2
    #[arg(long, value_name = "v3|v2", value_enum, default_value_t = Source::V3, hide_possible_values = true)]
    store: Source,
}

const ABOUT: &str =
    "Shows what your Kiro CLI sessions cost in credits, and on what. Reads only this machine.";

const EXAMPLES: &str = "\
Examples:
  kusage                     the last 7 days, compared with your typical week
  kusage --since 30          the last 30 days
  kusage --day yesterday     what one day was spent on
  kusage --all               every table and every day, for all time
  kusage --json | jq .summary
  kusage --store v2          the sessions of Kiro CLI v2

Days are UTC. --all and --json cover all time unless you add --since or --day.";

fn parse_top(text: &str) -> Result<usize, &'static str> {
    match text.parse() {
        Ok(0) => Err("must be at least 1"),
        Ok(n) => Ok(n),
        Err(_) => Err("expected a number"),
    }
}

impl Cli {
    /// The days the flags ask for. `None` means all time. Exits when they start
    /// after today.
    fn window(&self, today: Date) -> Option<Window> {
        let refuse = |flag: &str| -> ! {
            Cli::command()
                .error(Usage::ValueValidation, format!("{flag} is after today"))
                .exit()
        };
        if let Some(day) = self.day {
            Some(day.window(today).unwrap_or_else(|| refuse("--day")))
        } else if let Some(since) = self.since {
            Some(since.window(today).unwrap_or_else(|| refuse("--since")))
        } else {
            (!self.all && !self.json).then(|| Window::ending(today, 7))
        }
    }
}

fn main() -> ExitCode {
    match run(&Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kusage: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<()> {
    let today = OffsetDateTime::now_utc().date();
    let chosen = cli.window(today);
    let sessions_dir = loader::sessions_dir()?;
    let loaded = match cli.store {
        Source::V3 => loader_v3::load_sessions(&sessions_dir, cli.titles)?,
        // v2 JSON has always had titles.
        Source::V2 => loader::load_sessions(&sessions_dir.join("cli"), cli.titles || cli.json)?,
    };
    let mut span = Span::default();
    if let Some(w) = chosen {
        span.since = Some(start_of(w.first));
        if cli.day.is_some() {
            span.until = Some(start_of(w.last + Duration::days(1)));
        }
    }
    if cli.json {
        let report = aggregate(&loaded.sessions, span, cli.top);
        let v3 = (cli.store == Source::V3).then_some(&loaded.stats);
        print(&(output::to_json(&report, v3)? + "\n"))?;
    } else {
        show(cli, &loaded.sessions, chosen, span, today, &sessions_dir)?;
    }
    print_notes(&loaded.stats);
    Ok(())
}

/// Print the overview or the full screen, or say why there is nothing to show.
fn show(
    cli: &Cli,
    sessions: &[NormalizedSession],
    chosen: Option<Window>,
    mut span: Span,
    today: Date,
    sessions_dir: &Path,
) -> Result<()> {
    // One end for every number on the screen. A later turn means a wrong clock.
    let tomorrow = start_of(today + Duration::days(1));
    span.until = span.until.or(Some(tomorrow));
    let is_late = |t: &NormalizedTurn| t.end.is_some_and(|end| end >= tomorrow);
    let turns = sessions.iter().flat_map(|s| &s.turns);
    let late = turns.clone().filter(|t| is_late(t)).count();
    let all_sessions = sessions
        .iter()
        .filter(|s| s.turns.iter().any(|t| !is_late(t)))
        .count();
    if late > 0 {
        eprintln!("note: left out {late} turn(s) dated after today; check this machine's clock");
    }

    let report = aggregate(sessions, span, usize::MAX);
    let daily = Daily::new(sessions, today);
    let window = chosen.unwrap_or(Window {
        first: daily.first,
        last: today,
    });
    if report.summary.sessions == 0 {
        if late == 0 || all_sessions > 0 {
            explain_empty(cli.store, sessions_dir, &daily, window);
        }
        return Ok(());
    }

    let mut style = Style::detect(cli.plain);
    style.ascii |= cli.ascii;
    let undated: f64 = turns.filter(|t| t.end.is_none()).map(|t| t.credits).sum();
    let view = View {
        report,
        period: match chosen {
            None => Period::AllTime,
            Some(_) if cli.day.is_some() => Period::Day,
            Some(_) => Period::Last,
        },
        window,
        today,
        chart: daily.chart(window, today, chart_room(style)),
        typical: daily.typical(window, today),
        all_credits: daily.credits() + undated,
        all_sessions,
        all_first: daily.first,
    };
    print(&if cli.all {
        render::full(&view, cli.top, style)
    } else {
        render::overview(&view, style)
    })
}

/// Say why there is nothing to show, and where the newest usage is.
fn explain_empty(store: Source, sessions_dir: &Path, daily: &Daily, w: Window) {
    let v2_dir = sessions_dir.join("cli");
    if let Some(day) = daily.newest() {
        let span = if w.first == w.last {
            format!("on {}", w.first)
        } else {
            format!("from {} to {}", w.first, w.last)
        };
        eprintln!("No Kiro CLI usage {span} (UTC).");
        eprintln!("Your last usage was on {day}. Try --day {day}, or --all.");
        return;
    }
    let show_path = |dir: &Path| clean(&dir.to_string_lossy());
    match store {
        Source::V3 => {
            let dir = show_path(sessions_dir);
            eprintln!("No Kiro CLI v3 usage found under {dir}.");
            eprintln!("Set KIRO_HOME if your Kiro folder is elsewhere. Cloud sessions are not stored on this machine.");
            if loader::has_sessions(&v2_dir) {
                eprintln!("There are Kiro CLI v2 sessions here. Try --store v2.");
            }
        }
        Source::V2 => {
            let dir = show_path(&v2_dir);
            eprintln!("No Kiro CLI v2 usage found under {dir}.");
            eprintln!("Set KIRO_HOME if your Kiro folder is elsewhere.");
        }
    }
}

/// Write to standard output. A reader that stopped early, such as `head`, is not
/// an error.
fn print(text: &str) -> Result<()> {
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() != ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    }
}

/// Say what the load left out. This goes to standard error, so `--json` output
/// stays valid.
fn print_notes(stats: &LoadStats) {
    if stats.skipped_sessions > 0 {
        let n = stats.skipped_sessions;
        eprintln!("note: skipped {n} session(s) that could not be read");
    }
    if stats.bad_lines > 0 {
        let n = stats.bad_lines;
        eprintln!("note: skipped {n} trace line(s) that could not be read");
    }
    for version in &stats.schema_versions {
        if version.split('.').next() != Some("1") {
            let shown = clean(version);
            eprintln!(
                "note: Kiro session format {shown} is not one kusage knows; numbers may be wrong"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, Usage> {
        Cli::try_parse_from([&["kusage"], args].concat()).map_err(|e| e.kind())
    }

    #[test]
    fn v3_is_the_default_store() {
        assert_eq!(parse(&[]).unwrap().store, Source::V3);
        assert_eq!(parse(&["--store", "v2"]).unwrap().store, Source::V2);
    }

    #[test]
    fn refuses_what_makes_no_sense() {
        for (args, kind) in [
            (&["--top", "0"][..], Usage::ValueValidation),
            (&["--since", "0"], Usage::ValueValidation),
            (&["--day", "x"], Usage::ValueValidation),
            (&["--since", "7", "--day", "today"], Usage::ArgumentConflict),
            (&["--since", "7", "--since", "8"], Usage::ArgumentConflict),
        ] {
            assert_eq!(parse(args).unwrap_err(), kind, "{args:?}");
        }
        assert!(parse(&["--json", "--json", "--plain"]).unwrap().json);
    }

    #[test]
    fn default_window_depends_on_the_view() {
        let today = time::macros::date!(2026 - 12 - 30);
        let days = |args: &[&str]| parse(args).unwrap().window(today).map(Window::days);
        assert_eq!(days(&[]), Some(7));
        assert_eq!((days(&["--all"]), days(&["--json"])), (None, None));
        assert_eq!(days(&["--all", "--since", "30"]), Some(30));
        assert_eq!(days(&["--json", "--day", "yesterday"]), Some(1));
    }
}
