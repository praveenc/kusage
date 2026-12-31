//! Credits over time: the chart, and what counts as typical. Pure.

use time::{Date, Duration};

use crate::normalized::NormalizedSession;
use crate::window::{day_of, days_between, Window};

/// Credits and turns for every day from the first one with usage to today, with
/// zeros in the gaps.
#[derive(Debug, Clone)]
pub struct Daily {
    pub first: Date,
    days: Vec<DayTotal>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct DayTotal {
    credits: f64,
    turns: u64,
}

impl Daily {
    /// Turns that ended after `today`, or at an unknown time, are left out.
    pub fn new(sessions: &[NormalizedSession], today: Date) -> Daily {
        let turns = || {
            sessions
                .iter()
                .flat_map(|s| &s.turns)
                .filter_map(|t| Some((day_of(t.end?), t.credits)))
                .filter(|&(day, _)| day <= today)
        };
        let first = turns().map(|(day, _)| day).min().unwrap_or(today);
        let mut days = vec![DayTotal::default(); days_between(first, today) as usize + 1];
        for (day, credits) in turns() {
            let total = &mut days[days_between(first, day) as usize];
            total.credits += credits;
            total.turns += 1;
        }
        Daily { first, days }
    }

    pub fn credits(&self) -> f64 {
        self.days.iter().map(|d| d.credits).sum()
    }

    /// The newest day with a turn.
    pub fn newest(&self) -> Option<Date> {
        let i = self.days.iter().rposition(|d| d.turns > 0)?;
        Some(self.first + Duration::days(i as i64))
    }

    /// The total from `from` to `to`, both included.
    fn total(&self, from: Date, to: Date) -> DayTotal {
        let index = |day| days_between(self.first, day).clamp(0, self.days.len() as i64) as usize;
        let mut sum = DayTotal::default();
        for day in &self.days[index(from)..index(to + Duration::days(1))] {
            sum.credits += day.credits;
            sum.turns += day.turns;
        }
        sum
    }

    /// Compare with the 4 windows before `w`, or with the 28 days before a
    /// single day. Windows that start before the first usage don't count. `None`
    /// when there is nothing to compare with, and for today alone, which isn't
    /// over yet.
    pub fn typical(&self, w: Window, today: Date) -> Option<Typical> {
        if w.first == today {
            return None;
        }
        let length = w.days();
        let most = if length == 1 { 28 } else { 4 };
        let before: Vec<DayTotal> = (1..=most)
            .map(|back| w.first - Duration::days(back * length))
            .take_while(|&from| from >= self.first)
            .map(|from| self.total(from, from + Duration::days(length - 1)))
            .collect();
        let credits: f64 = before.iter().map(|t| t.credits).sum();
        let turns: u64 = before.iter().map(|t| t.turns).sum();
        let middle = median(before.iter().map(|t| t.credits).collect())?;
        (turns > 0 && middle > 0.0).then_some(Typical {
            credits: middle,
            per_turn: credits / turns as f64,
            windows: before.len(),
        })
    }

    /// At least 30 days with a bar each, when they fit in `room` bars. A longer
    /// window gets a bar for each week, then for each 30 days or more. A window
    /// in the past shows the week after it too.
    pub fn chart(&self, w: Window, today: Date, room: usize) -> Chart {
        let room = room as i64;
        let length = w.days();
        let mut step = 1;
        let mut last = (w.last + Duration::days(7)).min(today.max(w.last));
        let mut first = last - Duration::days(room.min(30) - 1);
        if first > w.first {
            Window { first, last } = w;
            if length > room {
                step = 7;
            }
            if div_up(length, step) > room {
                step = div_up(length, room).max(30);
            }
        }
        let count = div_up(days_between(first, last) + 1, step);
        let bars = (0..count)
            .rev()
            .map(|back| {
                // Counts from the end, so that the newest bar is a full one.
                let end = last - Duration::days(back * step);
                let start = first.max(end - Duration::days(step - 1));
                Bar {
                    first: start,
                    credits: self.total(start, end).credits,
                    inside: w.first <= start && start <= w.last,
                }
            })
            .collect();
        Chart { step, bars, last }
    }
}

/// What a window of the same length usually costs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Typical {
    /// The median of the windows before. One very busy week would lift an
    /// average.
    pub credits: f64,
    /// Average credits per turn in those windows.
    pub per_turn: f64,
    pub windows: usize,
}

/// One bar of the chart.
#[derive(Debug, Clone, Copy)]
pub struct Bar {
    pub first: Date,
    pub credits: f64,
    /// Whether the bar is in the window the report covers.
    pub inside: bool,
}

#[derive(Debug, Clone)]
pub struct Chart {
    /// Days in each bar.
    pub step: i64,
    pub bars: Vec<Bar>,
    /// The last day of the last bar.
    pub last: Date,
}

fn median(mut xs: Vec<f64>) -> Option<f64> {
    xs.sort_by(f64::total_cmp);
    let half = xs.len() / 2;
    let upper = *xs.get(half)?;
    Some(if xs.len() % 2 == 1 {
        upper
    } else {
        (xs[half - 1] + upper) / 2.0
    })
}

fn div_up(a: i64, b: i64) -> i64 {
    (a + b - 1) / b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::normalized::{NormalizedTurn, Source, Status};
    use crate::window::start_of;
    use time::macros::date;

    /// Day `n`, counted from 2000-01-01.
    fn day(n: i64) -> Date {
        date!(2000 - 01 - 01) + Duration::days(n)
    }

    fn window(first: i64, last: i64) -> Window {
        Window {
            first: day(first),
            last: day(last),
        }
    }

    /// One turn for each `(day, credits)`.
    fn daily(rows: impl IntoIterator<Item = (i64, f64)>, today: i64) -> Daily {
        let turns = rows
            .into_iter()
            .map(|(n, credits)| NormalizedTurn::new(credits, Status::Ok, Some(start_of(day(n)))))
            .collect();
        Daily::new(
            &[NormalizedSession::new("s", Source::V3, turns)],
            day(today),
        )
    }

    fn every_day(last: i64) -> Daily {
        daily((0..=last).map(|n| (n, 1.0)), last)
    }

    fn inside(c: &Chart) -> f64 {
        c.bars.iter().filter(|b| b.inside).map(|b| b.credits).sum()
    }

    #[test]
    fn gaps_are_zeros_and_later_turns_are_ignored() {
        let d = daily([(3, 2.0), (3, 1.0), (6, 4.0), (9, 100.0)], 7);
        assert_eq!((d.first, d.newest()), (day(3), Some(day(6))));
        let days: Vec<_> = d.days.iter().map(|d| (d.credits, d.turns)).collect();
        assert_eq!(days, [(3.0, 2), (0.0, 0), (0.0, 0), (4.0, 1), (0.0, 0)]);
        let none = daily([], 7);
        assert_eq!((none.first, none.newest()), (day(7), None));
    }

    #[test]
    fn typical_is_the_median_of_the_4_windows_before() {
        let d = daily(
            [
                (0, 900.0),
                (7, 1.0),
                (14, 2.0),
                (21, 3.0),
                (28, 100.0),
                (35, 50.0),
            ],
            41,
        );
        let want = Typical {
            credits: 2.5,
            per_turn: 26.5,
            windows: 4,
        };
        assert_eq!(d.typical(window(35, 41), day(41)), Some(want));
    }

    #[test]
    fn windows_before_the_first_usage_do_not_count() {
        let t = daily([(14, 2.0), (21, 3.0), (28, 10.0)], 41)
            .typical(window(35, 41), day(41))
            .unwrap();
        assert_eq!((t.windows, t.credits, t.per_turn), (3, 3.0, 5.0));
    }

    #[test]
    fn a_single_day_compares_with_the_28_days_before() {
        let rows = (12..40).map(|n| (n, n as f64)).chain([(11, 1000.0)]);
        let t = daily(rows, 41).typical(window(40, 40), day(41)).unwrap();
        assert_eq!((t.windows, t.credits, t.per_turn), (28, 25.5, 25.5));
    }

    #[test]
    fn nothing_to_compare_with() {
        // Today alone isn't over.
        assert_eq!(every_day(41).typical(window(41, 41), day(41)), None);
        // No windows before, only empty ones, and mostly empty ones.
        for first in [35, 0, 7] {
            let d = daily([(first, 5.0)], 41);
            assert_eq!(d.typical(window(35, 41), day(41)), None);
        }
    }

    #[test]
    fn a_short_window_shows_30_days() {
        let d = every_day(100);
        let c = d.chart(window(94, 100), day(100), 36);
        assert_eq!((c.step, c.bars.len(), c.last), (1, 30, day(100)));
        assert_eq!(inside(&c), 7.0);
        assert!(!c.bars[22].inside && c.bars[23].inside);
        assert_eq!(d.chart(window(94, 100), day(100), 16).bars.len(), 16);
    }

    #[test]
    fn a_window_in_the_past_shows_the_week_after_it() {
        let d = every_day(100);
        let c = d.chart(window(50, 56), day(100), 36);
        assert_eq!((c.last, c.bars.len(), inside(&c)), (day(63), 30, 7.0));
        // Never past today.
        assert_eq!(d.chart(window(95, 95), day(100), 36).last, day(100));
    }

    #[test]
    fn bars_fit_the_room_and_add_up_to_the_window() {
        let d = every_day(6000);
        for length in [1, 7, 16, 17, 30, 31, 36, 37, 112, 113, 252, 253, 1000, 6001] {
            for room in [16, 17, 28, 36, 46] {
                let c = d.chart(Window::ending(day(6000), length), day(6000), room);
                assert!(c.bars.len() <= room);
                assert_eq!((inside(&c), c.last), (length as f64, day(6000)));
            }
        }
        let steps = [90, 400].map(|n| d.chart(Window::ending(day(6000), n), day(6000), 36).step);
        assert_eq!(steps, [7, 30]);
    }
}
