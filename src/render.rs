//! Prints a report on a terminal: a one-screen overview, or everything.
//!
//! A peer version of kusage draws the same v3 screens byte for byte. `verify` can
//! compare the two.

use std::fmt::Write;

use time::Date;

use crate::aggregate::{DayRow, GroupRow, Report, SessionRow, Summary};
use crate::normalized::Status;
use crate::style::{fit, fit_middle, left, right, to_ascii, width, Ink, Style};
use crate::trend::{Chart, Typical};
use crate::window::{day_of, days_between, Window};

/// What the header says the report covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    /// Some days, the last one today.
    Last,
    /// One day.
    Day,
    AllTime,
}

/// Everything a screen shows.
pub struct View {
    /// With every row: the screens cut the tables themselves.
    pub report: Report,
    pub period: Period,
    pub window: Window,
    pub today: Date,
    pub chart: Chart,
    pub typical: Option<Typical>,
    /// All credits and sessions ever, and the first day with usage.
    pub all_credits: f64,
    pub all_sessions: usize,
    pub all_first: Date,
}

/// Columns before the first bar of the chart.
const AXIS: usize = 8;
const CHART_ROWS: usize = 4;
const EIGHTHS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

/// Bars that fit beside the chart's scale.
pub fn chart_room(style: Style) -> usize {
    (style.width - AXIS) / 2
}

/// One screen: how much, compared with what is typical, when, and on what.
pub fn overview(v: &View, style: Style) -> String {
    let mut screen = Screen::new(style);
    screen.title(v);
    screen.headline(v);
    screen.chart(&v.chart, v.today);
    screen.all_groups(
        &v.report,
        Limit {
            rows: 5,
            min_pct: 5.0,
        },
    );
    screen.sessions("Biggest sessions", &v.report.biggest, 3, DateForm::Short);
    screen.footer(v);
    screen.finish()
}

/// Every table, `top` rows each, and every day.
pub fn full(v: &View, top: usize, style: Style) -> String {
    let mut screen = Screen::new(style);
    screen.title(v);
    screen.totals(&v.report.summary);
    screen.chart(&v.chart, v.today);
    screen.all_groups(
        &v.report,
        Limit {
            rows: top,
            min_pct: 0.0,
        },
    );
    screen.sessions("Biggest sessions", &v.report.biggest, top, DateForm::Iso);
    screen.text("\n");
    screen.sessions("Recent sessions", &v.report.recent, top, DateForm::Iso);
    screen.text("\n");
    screen.days(&v.report.by_day);
    screen.finish()
}

/// Which rows of a ranked table to show. The rest become one "others" row.
#[derive(Clone, Copy)]
struct Limit {
    rows: usize,
    min_pct: f64,
}

/// How a session list writes dates.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DateForm {
    /// `Dec 4`
    Short,
    /// `2026-12-04`
    Iso,
}

/// The columns that every table shares. A narrow terminal gets no bars and no
/// notes.
#[derive(Clone, Copy)]
struct Columns {
    label: usize,
    bar: usize,
}

impl Columns {
    fn new(style: Style) -> Columns {
        if style.width < 64 {
            return Columns {
                label: style.width - 20,
                bar: 0,
            };
        }
        // A bar of 100% ends at the right edge, like the line under the title.
        let label = (style.width - 38).min(60);
        Columns {
            label,
            bar: style.width - label - 18,
        }
    }
}

/// A number with its unit, and what puts it in context.
struct Fact {
    number: String,
    unit: &'static str,
    context: String,
    ink: Option<Ink>,
}

impl Fact {
    fn new(number: String, unit: &'static str, context: Option<String>) -> Fact {
        Fact {
            number,
            unit,
            context: context.unwrap_or_default(),
            ink: Some(Ink::Dim),
        }
    }

    fn head_width(&self) -> usize {
        width(&self.number) + 1 + width(self.unit)
    }

    fn width(&self) -> usize {
        self.head_width().max(width(&self.context))
    }

    fn head(&self, style: Style) -> String {
        format!("{} {}", style.paint(Ink::Bold, &self.number), self.unit)
    }

    fn note(&self, style: Style) -> String {
        paint(style, self.ink, &self.context)
    }
}

fn paint(style: Style, ink: Option<Ink>, text: &str) -> String {
    ink.map_or_else(|| text.to_string(), |ink| style.paint(ink, text))
}

/// The text of a screen while it is drawn.
struct Screen {
    style: Style,
    out: String,
}

impl Screen {
    fn new(style: Style) -> Screen {
        Screen {
            style,
            out: String::new(),
        }
    }

    fn finish(self) -> String {
        if self.style.ascii {
            to_ascii(&self.out)
        } else {
            self.out
        }
    }

    fn text(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn ink(&mut self, ink: Ink, text: &str) {
        self.out.push_str(&self.style.paint(ink, text));
    }

    /// What and when, over a thin line as wide as the screen.
    fn title(&mut self, v: &View) {
        let what = match v.period {
            Period::AllTime => "all time".to_string(),
            Period::Day if v.window.last != v.today => v.window.last.weekday().to_string(),
            Period::Last if v.window.days() > 1 => {
                format!("last {} days so far", v.window.days())
            }
            Period::Day | Period::Last => "today so far".to_string(),
        };
        let range = format!("{} UTC", date_range(v.window));
        let used = 8 + width(&what);
        // The empty line keeps the title apart from the command line above it.
        self.text("\n");
        self.ink(Ink::BoldCyan, "kusage");
        self.text(&format!("  {what}"));
        if used + 2 + width(&range) <= self.style.width {
            self.ink(Ink::Dim, &right(&range, self.style.width - used));
        } else {
            self.text("\n");
            self.ink(Ink::Dim, &range);
        }
        self.text("\n");
        self.ink(Ink::Dim, &"─".repeat(self.style.width));
        self.text("\n\n");
    }

    /// Credits, turns and credits per turn side by side, or below each other if
    /// they don't fit.
    fn headline(&mut self, v: &View) {
        let style = self.style;
        let facts = headline_facts(v);
        // Columns start at 0, 3/8 and 11/16 of the width, or later if the text
        // before is longer.
        let mut starts = Vec::with_capacity(facts.len());
        let mut free = 0;
        for (fact, start) in facts
            .iter()
            .zip([0, style.width * 3 / 8, style.width * 11 / 16])
        {
            let start = start.max(free);
            starts.push(start);
            free = start + fact.width() + 2;
        }
        if free - 2 <= style.width {
            let (mut heads, mut notes) = (String::new(), String::new());
            let (mut head_used, mut note_used) = (0, 0);
            for (fact, start) in facts.iter().zip(starts) {
                heads += &" ".repeat(start - head_used);
                heads += &fact.head(style);
                head_used = start + fact.head_width();
                if !fact.context.is_empty() {
                    notes += &" ".repeat(start - note_used);
                    notes += &fact.note(style);
                    note_used = start + width(&fact.context);
                }
            }
            self.text(&format!("{heads}\n"));
            if !notes.is_empty() {
                self.text(&format!("{notes}\n"));
            }
        } else {
            for fact in &facts {
                self.text(&fact.head(style));
                if !fact.context.is_empty() {
                    if fact.head_width() + 3 + width(&fact.context) <= style.width {
                        self.ink(Ink::Dim, " · ");
                    } else {
                        self.text("\n");
                    }
                    self.text(&fact.note(style));
                }
                self.text("\n");
            }
        }
        self.text("\n");
    }

    fn totals(&mut self, s: &Summary) {
        // `None` means that the store does not record it.
        let count = |n: Option<u64>| n.map_or("n/a".to_string(), whole);
        let background = s.background_credits.map_or("n/a".to_string(), credits);
        let rows = [
            ("Credits", credits(s.credits), "Background", background),
            (
                "Sessions",
                whole(s.sessions as u64),
                "Turns",
                whole(s.turns as u64),
            ),
            (
                "Requests",
                count(s.requests),
                "Tool uses",
                count(s.tool_uses),
            ),
            (
                "Failed",
                count(s.tool_failures),
                "Denied",
                count(s.tool_denials),
            ),
        ];
        let (gap, second) = if self.style.width < 44 {
            ("\n  ", 10)
        } else {
            ("    ", 11)
        };
        for (a, x, b, y) in rows {
            self.text(&format!("  {}", left(a, 10)));
            self.ink(Ink::Bold, &right(&x, 8));
            self.text(&format!("{gap}{}", left(b, second)));
            self.ink(Ink::Bold, &right(&y, 8));
            self.text("\n");
        }
        self.text("\n");
    }

    /// Bars in the window are bright, the rest are dim, and the peak is yellow. A
    /// dot is a day with no usage.
    fn chart(&mut self, c: &Chart, today: Date) {
        // The first of equal peaks.
        let peak = c
            .bars
            .iter()
            .enumerate()
            .rev()
            .max_by(|a, b| a.1.credits.total_cmp(&b.1.credits));
        let Some((peak, most)) = peak.filter(|(_, b)| b.credits > 0.0) else {
            return;
        };
        self.chart_caption(c, most.credits, &near_date(most.first, today));

        let top = nice_ceiling(most.credits);
        let levels = CHART_ROWS * 8;
        for row in 0..CHART_ROWS {
            let floor = (CHART_ROWS - 1 - row) * 8;
            let label = match row {
                0 => scale(top),
                _ if floor == 0 => "0".to_string(),
                _ => String::new(),
            };
            let mut line = self
                .style
                .paint(Ink::Dim, &format!("{} │", right(&label, AXIS - 2)));
            for (i, b) in c.bars.iter().enumerate() {
                if i > 0 {
                    line.push(' ');
                }
                if b.credits <= 0.0 {
                    line += &if floor == 0 {
                        self.style.paint(Ink::Dim, "·")
                    } else {
                        " ".to_string()
                    };
                    continue;
                }
                let height = (b.credits / top * levels as f64).round() as usize;
                let height = height.clamp(1, levels);
                if height <= floor {
                    line.push(' ');
                    continue;
                }
                let ink = match b.inside {
                    _ if i == peak => Ink::Yellow,
                    true => Ink::Cyan,
                    false => Ink::DimCyan,
                };
                line += &self.style.paint(ink, EIGHTHS[(height - floor).min(8) - 1]);
            }
            self.text(line.trim_end());
            self.text("\n");
        }

        let years = c.step > 1 && c.bars[0].first.year() != c.last.year();
        let mut axis = String::new();
        for (i, b) in c.bars.iter().enumerate().step_by(7) {
            let date = if years {
                month_year(b.first)
            } else {
                short_date(b.first)
            };
            if AXIS + 2 * i + date.len() <= self.style.width {
                axis = left(&axis, AXIS + 2 * i) + &date;
            }
        }
        self.ink(Ink::Dim, &axis);
        self.text("\n\n");
    }

    /// `Credits per day   peak 118 on Dec 25`. Wraps between parts, so that no
    /// line is wider than the terminal.
    fn chart_caption(&mut self, c: &Chart, peak: f64, date: &str) {
        let unit = match c.step {
            1 => "day".to_string(),
            7 => "week".to_string(),
            n => format!("{n} days"),
        };
        let on = if c.step == 1 { "on" } else { "from" };
        let mut used = 0;
        for (ink, part) in [
            (Ink::Bold, format!("Credits per {unit}")),
            (Ink::Dim, "   peak ".to_string()),
            (Ink::Yellow, credits(peak)),
            (Ink::Dim, format!(" {on} {date}")),
        ] {
            let mut shown = part;
            if used + width(&shown) > self.style.width {
                shown = format!("    {}", shown.trim());
                self.text("\n");
                used = 0;
            }
            used += width(&shown);
            self.ink(ink, &shown);
        }
        self.text("\n");
    }

    /// The three ranked tables. The first one has the column titles.
    fn all_groups(&mut self, r: &Report, limit: Limit) {
        let total = r.summary.credits;
        self.groups("By project", &r.by_project, total, limit, Ink::Cyan, true);
        self.text("\n");
        self.groups("By agent", &r.by_agent, total, limit, Ink::Magenta, false);
        self.text("\n");
        self.groups("By model", &r.by_model, total, limit, Ink::Green, false);
        self.text("\n");
    }

    fn groups(
        &mut self,
        title: &str,
        rows: &[GroupRow],
        total: f64,
        limit: Limit,
        ink: Ink,
        first: bool,
    ) {
        if rows.is_empty() {
            return;
        }
        let cols = Columns::new(self.style);
        self.ink(Ink::Bold, title);
        if first {
            let titles = right("credits  share", cols.label + 17 - title.len());
            self.ink(Ink::Dim, &titles);
        }
        self.text("\n");
        let mut shown = rows
            .iter()
            .take(limit.rows)
            .enumerate()
            .take_while(|(i, row)| *i == 0 || row.pct >= limit.min_pct)
            .count();
        // One leftover row takes no more space than "1 other".
        if rows.len() == shown + 1 {
            shown += 1;
        }
        let (shown, rest) = rows.split_at(shown);
        for row in shown {
            let label = fit_middle(&row.label, cols.label);
            self.group_row(&label, row.credits, total, cols, ink);
        }
        if !rest.is_empty() {
            let label = left(&format!("{} others", whole(rest.len() as u64)), cols.label);
            let label = self.style.paint(Ink::Dim, &label);
            let credits = rest.iter().map(|r| r.credits).sum();
            self.group_row(&label, credits, total, cols, Ink::Dim);
        }
    }

    fn group_row(&mut self, label: &str, amount: f64, total: f64, cols: Columns, ink: Ink) {
        let part = if total > 0.0 { amount / total } else { 0.0 };
        self.text(&format!(
            "  {label}{}{}",
            right(&credits(amount), 8),
            right(&percent(part), 6)
        ));
        if cols.bar > 0 && amount > 0.0 {
            self.text("  ");
            self.ink(ink, &bar(part, cols.bar));
        }
        self.text("\n");
    }

    fn sessions(&mut self, title: &str, rows: &[SessionRow], most: usize, dates: DateForm) {
        if rows.is_empty() {
            return;
        }
        let cols = Columns::new(self.style);
        let (label, date_width) = match dates {
            DateForm::Iso => (cols.label - 4, 10),
            DateForm::Short if cols.bar == 0 => (cols.label - 3, 6),
            DateForm::Short => (cols.label, 6),
        };
        self.ink(Ink::Bold, &left(title, label + 2));
        self.ink(Ink::Dim, " credits  last active");
        self.text("\n");
        for row in rows.iter().take(most) {
            let name = match row.title.as_deref() {
                Some(title) if !title.is_empty() => fit(title, label),
                _ => fit_middle(&row.project, label),
            };
            let when = match (row.when.map(day_of), dates) {
                (Some(day), DateForm::Iso) => day.to_string(),
                (Some(day), DateForm::Short) => short_date(day),
                (None, _) => "n/a".to_string(),
            };
            self.text(&format!("  {name}{}  ", right(&credits(row.credits), 8)));
            if cols.bar == 0 {
                self.text(&when);
            } else {
                let (ink, note) = session_note(row);
                self.text(&format!("{}  ", left(&when, date_width)));
                self.ink(ink, &note);
            }
            self.text("\n");
        }
    }

    fn days(&mut self, rows: &[DayRow]) {
        if rows.is_empty() {
            return;
        }
        let narrow = self.style.width < 64;
        let peak = rows.iter().map(|d| d.credits).fold(0.0, f64::max);
        self.ink(Ink::Bold, "By day");
        self.ink(
            Ink::Dim,
            if narrow {
                "   newest first"
            } else {
                "   newest first, bars show the share of the peak day"
            },
        );
        self.text("\n");
        let mut newer: Option<Date> = None;
        for d in rows {
            let gap = newer.map_or(0, |n| days_between(d.date, n) - 1);
            if gap > 0 {
                let note = format!("  · {gap} {} without usage", plural(gap as u64, "day"));
                self.ink(Ink::Dim, &note);
                self.text("\n");
            }
            newer = Some(d.date);
            self.text("  ");
            self.ink(Ink::Dim, &d.date.weekday().to_string()[..3]);
            self.text(&format!(" {}{}  ", d.date, right(&credits(d.credits), 8)));
            if !narrow {
                let drawn = if d.credits > 0.0 {
                    bar(d.credits / peak, 24)
                } else {
                    String::new()
                };
                let ink = if d.credits == peak {
                    Ink::Yellow
                } else {
                    Ink::Cyan
                };
                self.ink(ink, &drawn);
                self.text(&" ".repeat(24 - width(&drawn) + 2));
            }
            let sessions = format!("{} {}", d.sessions, plural(d.sessions as u64, "session"));
            self.ink(Ink::Dim, &sessions);
            self.text("\n");
        }
    }

    /// The all-time line, and flags that show more.
    fn footer(&mut self, v: &View) {
        let wide = self.style.width >= 64;
        let mut all = format!("All time: {} credits", credits(v.all_credits));
        if wide {
            let n = v.all_sessions as u64;
            let since = long_date(v.all_first);
            let _ = write!(
                all,
                " in {} {} since {since}",
                whole(n),
                plural(n, "session")
            );
        }
        self.text("\n");
        self.ink(Ink::Dim, &all);
        self.text("\n");
        self.ink(Ink::Dim, "More:");

        let mut hints = Vec::new();
        let days = (v.period == Period::Last).then(|| v.window.days());
        if wide && days.is_some_and(|n| n > 1) && v.chart.step == 1 {
            // The first of equal peaks.
            let peak = v
                .chart
                .bars
                .iter()
                .rev()
                .filter(|b| b.inside && b.credits > 0.0)
                .max_by(|a, b| a.credits.total_cmp(&b.credits));
            hints.extend(peak.map(|b| format!("--day {}", b.first)));
        }
        if days != Some(30) {
            hints.push("--since 30".to_string());
        }
        hints.extend(["--all", "--help"].map(String::from));
        for hint in hints {
            self.text("  ");
            self.ink(Ink::Cyan, &hint);
        }
        self.text("\n");
    }
}

fn headline_facts(v: &View) -> Vec<Fact> {
    let s = &v.report.summary;
    let turns = s.turns as u64;
    let mut spent = Fact::new(credits(s.credits), "credits", None);
    if let Some(t) = &v.typical {
        (spent.context, spent.ink) = compare(s.credits, t, v.window.days());
    }
    // Days before the first usage would make the average too low.
    let days = days_between(v.window.first.max(v.all_first), v.window.last) + 1;
    let a_day = (days > 1).then(|| format!("{} a day", credits(turns as f64 / days as f64)));
    let unit = if turns == 1 { "turn" } else { "turns" };
    let mut facts = vec![spent, Fact::new(whole(turns), unit, a_day)];
    if turns > 0 {
        let usual = v
            .typical
            .map(|t| format!("usually {}", credits(t.per_turn)));
        let per_turn = credits(s.credits / turns as f64);
        facts.push(Fact::new(per_turn, "credits per turn", usual));
    }
    facts
}

/// Colors only what differs: green well below typical, yellow above, red from
/// twice as much.
fn compare(now: f64, t: &Typical, days: i64) -> (String, Option<Ink>) {
    let base = match (days, t.windows) {
        (1, 1) => "the day before".to_string(),
        (1, _) => "your typical day".to_string(),
        (7, 1) => "the week before".to_string(),
        (7, _) => "your typical week".to_string(),
        (_, 1) => format!("the {days} days before"),
        _ => format!("your typical {days} days"),
    };
    let ratio = now / t.credits;
    let pct = ((ratio - 1.0).abs() * 100.0).round();
    if ratio >= 2.0 {
        (format!("{}× {base}", tenths(ratio)), Some(Ink::Red))
    } else if ratio > 1.05 {
        let ink = (ratio >= 1.25).then_some(Ink::Yellow);
        (format!("{pct}% above {base}"), ink)
    } else if ratio < 0.95 {
        let ink = (ratio <= 0.75).then_some(Ink::Green);
        (format!("{pct}% below {base}"), ink)
    } else {
        (format!("close to {base}"), None)
    }
}

/// Counts the turns that went wrong, so that one bad turn doesn't condemn a long
/// session.
fn session_note(r: &SessionRow) -> (Ink, String) {
    if r.error_turns > 0 {
        (Ink::Red, format!("✗ {}/{} failed", r.error_turns, r.turns))
    } else if r.cancelled_turns > 0 {
        (
            Ink::Yellow,
            format!("{}/{} cancelled", r.cancelled_turns, r.turns),
        )
    } else if r.status == Status::Unfinished {
        (Ink::Yellow, "unfinished".to_string())
    } else {
        let n = r.turns as u64;
        (Ink::Dim, format!("{} {}", whole(n), plural(n, "turn")))
    }
}

/// `part` of `size` columns, in halves. Anything above zero shows.
fn bar(part: f64, size: usize) -> String {
    let halves = (part * (size * 2) as f64).round() as usize;
    let halves = halves.clamp(1, size * 2);
    "█".repeat(halves / 2) + &"▌".repeat(halves % 2)
}

fn percent(part: f64) -> String {
    if part > 0.0 && part < 0.005 {
        return "<1%".to_string();
    }
    format!("{}%", (part * 100.0).round())
}

/// The chart's top value in at most 6 columns.
fn scale(x: f64) -> String {
    if x >= 100_000_000.0 {
        format!("{}M", whole((x / 1_000_000.0) as u64))
    } else if x >= 100_000.0 {
        format!("{}k", whole((x / 1000.0) as u64))
    } else {
        credits(x)
    }
}

/// The next 1, 2, 2.5 or 5 times a power of ten.
fn nice_ceiling(x: f64) -> f64 {
    let mut unit = 1.0;
    while unit * 10.0 < x {
        unit *= 10.0;
    }
    [1.0, 2.0, 2.5, 5.0]
        .into_iter()
        .map(|m| unit * m)
        .find(|&top| top >= x)
        .unwrap_or(unit * 10.0)
}

/// Credits with thousands separators: `1,249`, `86`, `4.3`, `<0.1`.
fn credits(c: f64) -> String {
    if c >= 9.95 {
        whole(c.round() as u64)
    } else if c > 0.0 && c < 0.05 {
        "<0.1".to_string()
    } else {
        // An empty sum can be -0.0.
        tenths(c + 0.0)
    }
}

/// One decimal, with ties away from zero. The formatter sends ties to the even
/// digit, and of the two exact ties, .25 and .75, only .25 goes down.
fn tenths(x: f64) -> String {
    let x = if x.fract() == 0.25 { x.next_up() } else { x };
    format!("{x:.1}")
}

/// A count with thousands separators.
fn whole(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn plural(n: u64, noun: &str) -> String {
    if n == 1 {
        noun.to_string()
    } else {
        format!("{noun}s")
    }
}

/// `Dec 30, 2026`, `Dec 1 – 30, 2026`, `Oct 2 – Dec 30, 2026`. Says the month and
/// year once if it can.
fn date_range(w: Window) -> String {
    let (first, last) = (w.first, w.last);
    if first == last {
        long_date(last)
    } else if first.year() != last.year() {
        format!("{} – {}", long_date(first), long_date(last))
    } else if first.month() != last.month() {
        format!("{} – {}", short_date(first), long_date(last))
    } else {
        format!("{} – {}, {}", short_date(first), last.day(), last.year())
    }
}

/// `Dec`
fn month(day: Date) -> String {
    day.month().to_string()[..3].to_string()
}

/// `Dec 4`
fn short_date(day: Date) -> String {
    format!("{} {}", month(day), day.day())
}

/// `Dec 2026`
fn month_year(day: Date) -> String {
    format!("{} {}", month(day), day.year())
}

/// `Dec 4, 2026`
fn long_date(day: Date) -> String {
    format!("{}, {}", short_date(day), day.year())
}

/// Leaves out the year when it is this year.
fn near_date(day: Date, today: Date) -> String {
    if day.year() == today.year() {
        short_date(day)
    } else {
        long_date(day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aggregate::{aggregate, Span};
    use crate::normalized::{NormalizedSession, NormalizedTurn, Source};
    use crate::trend::Daily;
    use crate::window::start_of;
    use time::macros::date;
    use time::Duration;

    const TODAY: Date = date!(2026 - 12 - 30);
    const PLAIN: Style = Style {
        color: false,
        ascii: false,
        width: 80,
    };

    /// A turn that ended `ago` days before today.
    fn turn(ago: i64, credits: f64, status: Status) -> NormalizedTurn {
        NormalizedTurn::new(credits, status, Some(start_of(TODAY - Duration::days(ago))))
    }

    fn session(
        id: &str,
        path: &str,
        agent: &str,
        model: &str,
        turns: Vec<NormalizedTurn>,
    ) -> NormalizedSession {
        NormalizedSession {
            cwd: Some(path.into()),
            agent: Some(agent.into()),
            model_id: Some(model.into()),
            ..NormalizedSession::new(id, Source::V3, turns)
        }
    }

    fn some_sessions() -> Vec<NormalizedSession> {
        use Status::*;
        vec![
            session(
                "s1",
                "/home/me/app",
                "vibe",
                "opus",
                vec![turn(1, 6.0, Ok), turn(0, 3.0, Ok)],
            ),
            session(
                "s2",
                "/home/me/site",
                "plan",
                "haiku",
                vec![turn(13, 10.0, Ok), turn(3, 2.0, Cancelled)],
            ),
            session(
                "s3",
                "/home/me/tool",
                "vibe",
                "haiku",
                vec![turn(5, 1.0, Error)],
            ),
        ]
    }

    /// Long names, big numbers and every session note.
    fn wide_sessions() -> Vec<NormalizedSession> {
        let long = "/home/someone/a-project-with-a-very-long-name-indeed-and-then-some";
        let mut out = vec![session(
            "s0",
            long,
            "an-agent-with-a-long-name",
            "a-model-with-a-very-long-name-2026",
            vec![
                turn(40, 9000.0, Status::Ok),
                turn(9, 1000.0, Status::Ok),
                turn(1, 1234.0, Status::Error),
            ],
        )];
        out.extend((0..12).map(|i| {
            session(
                &format!("s{}", i + 1),
                &format!("/p/日本語の\u{1b}プロジェクト{i}"),
                &format!("agent{i}"),
                &format!("model{i}"),
                vec![
                    turn(2, 3.0, Status::Cancelled),
                    turn(i * 3, 1.0, Status::Unfinished),
                ],
            )
        }));
        out
    }

    fn view(sessions: &[NormalizedSession], days: u64, style: Style) -> View {
        let window = Window::ending(TODAY, days);
        let daily = Daily::new(sessions, TODAY);
        View {
            report: aggregate(sessions, Span::since(start_of(window.first)), usize::MAX),
            period: Period::Last,
            window,
            today: TODAY,
            chart: daily.chart(window, TODAY, chart_room(style)),
            typical: daily.typical(window, TODAY),
            all_credits: daily.credits(),
            all_sessions: sessions.len(),
            all_first: daily.first,
        }
    }

    const OVERVIEW: &str = "
kusage  last 7 days so far                                 Dec 24 – 30, 2026 UTC
────────────────────────────────────────────────────────────────────────────────

12 credits                    4 turns                  3.0 credits per turn
20% above the week before     0.6 a day                usually 10

Credits per day   peak 10 on Dec 17
    10 │                                █
       │                                █                       ▃
       │                                █                       █ ▂
     0 │· · · · · · · · · · · · · · · · █ · · · · · · · ▃ · ▆ · █ █
        Dec 1         Dec 8         Dec 15        Dec 22        Dec 29

By project                                   credits  share
  me/app                                         9.0   75%  ███████████████
  me/site                                        2.0   17%  ███▌
  me/tool                                        1.0    8%  █▌

By agent
  vibe                                            10   83%  ████████████████▌
  plan                                           2.0   17%  ███▌

By model
  opus                                           9.0   75%  ███████████████
  haiku                                          3.0   25%  █████

Biggest sessions                             credits  last active
  me/app                                         9.0  Dec 30  2 turns
  me/site                                        2.0  Dec 27  1/1 cancelled
  me/tool                                        1.0  Dec 25  ✗ 1/1 failed

All time: 22 credits in 3 sessions since Dec 17, 2026
More:  --day 2026-12-29  --since 30  --all  --help
";

    #[test]
    fn plain_overview() {
        assert_eq!(overview(&view(&some_sessions(), 7, PLAIN), PLAIN), OVERVIEW);
    }

    #[test]
    fn full_screen_ends_with_the_days() {
        let text = full(&view(&some_sessions(), 7, PLAIN), 10, PLAIN);
        assert!(text.contains("  Credits         12    Background      0.0\n"));
        let days = "
By day   newest first, bars show the share of the peak day
  Wed 2026-12-30     3.0  ████████████              1 session
  Tue 2026-12-29     6.0  ████████████████████████  1 session
  · 1 day without usage
  Sun 2026-12-27     2.0  ████████                  1 session
  · 1 day without usage
  Fri 2026-12-25     1.0  ████                      1 session
";
        assert!(text.ends_with(days), "{text}");
    }

    #[test]
    fn what_v2_does_not_record_is_not_zero() {
        let mut sessions = some_sessions();
        for s in &mut sessions {
            s.source = Source::V2;
        }
        let text = full(&view(&sessions, 7, PLAIN), 10, PLAIN);
        assert!(text.contains("Background      n/a\n"));
        assert!(text.contains("  Failed         n/a    Denied          n/a\n"));
    }

    #[test]
    fn titles_show_only_when_loaded() {
        let mut sessions = some_sessions();
        assert!(!overview(&view(&sessions, 7, PLAIN), PLAIN).contains("a title"));
        sessions[0].title = Some("a title\u{1b}[2J".into());
        assert!(overview(&view(&sessions, 7, PLAIN), PLAIN).contains("  a title [2J  "));
    }

    /// `text` without its SGR escape codes.
    fn strip(text: &str) -> String {
        let mut parts = text.split("\x1b[");
        let first = parts.next().unwrap_or("").to_string();
        parts.fold(first, |out, p| out + p.split_once('m').unwrap().1)
    }

    #[test]
    fn no_line_is_too_wide_and_color_changes_only_color() {
        let sessions = wide_sessions();
        for width in 40..=100 {
            let plain = Style { width, ..PLAIN };
            let color = Style {
                color: true,
                ..plain
            };
            let ascii = Style {
                ascii: true,
                ..plain
            };
            for days in [1, 7, 30, 365] {
                let v = view(&sessions, days, plain);
                let draw = |style| [overview(&v, style), full(&v, 10, style)];
                for (plain, color) in draw(plain).iter().zip(draw(color)) {
                    assert_eq!(*plain, strip(&color));
                    for line in plain.lines() {
                        assert!(crate::style::width(line) <= width, "{width}: {line}");
                    }
                    assert!(!plain.contains('\x1b'));
                }
                assert!(draw(ascii).iter().all(|s| s.is_ascii()));
            }
        }
    }

    #[test]
    fn numbers() {
        for (x, want) in [
            (0.0, "0.0"),
            (-0.0, "0.0"),
            (0.04, "<0.1"),
            (0.25, "0.3"),
            (0.75, "0.8"),
            (0.15, "0.1"),
            (9.94, "9.9"),
            (9.95, "10"),
            (10.5, "11"),
            (1249.4, "1,249"),
            (1_000_000.0, "1,000,000"),
        ] {
            assert_eq!(credits(x), want, "{x}");
        }
        assert_eq!(["<1%", "1%", "3%"], [0.004, 0.005, 0.025].map(percent)[..]);
        assert_eq!([1.0, 200.0, 250.0], [0.3, 118.0, 201.0].map(nice_ceiling));
        assert_eq!(["200k", "100M"], [2e5, 1e8].map(scale)[..]);
    }

    #[test]
    fn comparisons() {
        let t = Typical {
            credits: 100.0,
            per_turn: 1.0,
            windows: 4,
        };
        for (now, days, text, ink) in [
            (225.0, 7, "2.3× your typical week", Some(Ink::Red)),
            (125.0, 1, "25% above your typical day", Some(Ink::Yellow)),
            (110.0, 30, "10% above your typical 30 days", None),
            (103.0, 7, "close to your typical week", None),
            (75.0, 7, "25% below your typical week", Some(Ink::Green)),
        ] {
            assert_eq!(compare(now, &t, days), (text.to_string(), ink));
        }
    }

    #[test]
    fn date_ranges_say_things_once() {
        let range = |first, last| date_range(Window { first, last });
        assert_eq!(range(TODAY, TODAY), "Dec 30, 2026");
        assert_eq!(range(date!(2026 - 12 - 01), TODAY), "Dec 1 – 30, 2026");
        assert_eq!(range(date!(2026 - 10 - 02), TODAY), "Oct 2 – Dec 30, 2026");
        assert_eq!(
            range(date!(2025 - 12 - 31), TODAY),
            "Dec 31, 2025 – Dec 30, 2026"
        );
    }
}
