//! The days a report covers. Days are UTC, and none is before 1970.

use std::str::FromStr;

use time::macros::{date, format_description};
use time::{Date, Duration, OffsetDateTime};

const FIRST_DAY: Date = date!(1970 - 01 - 01);

/// From the start of `first` to the end of `last`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub first: Date,
    pub last: Date,
}

impl Window {
    /// `count` days that end with `today`, stopping at 1970.
    pub fn ending(today: Date, count: u64) -> Window {
        let first = i64::try_from(count)
            .ok()
            .filter(|&n| n <= days_between(FIRST_DAY, today))
            .map_or(FIRST_DAY, |n| today - Duration::days(n - 1));
        Window { first, last: today }
    }

    pub fn days(self) -> i64 {
        days_between(self.first, self.last) + 1
    }
}

/// How many days `to` is after `from`.
pub fn days_between(from: Date, to: Date) -> i64 {
    i64::from(to.to_julian_day()) - i64::from(from.to_julian_day())
}

/// The UTC day that holds `at`. A time before 1970 counts as the first day.
pub fn day_of(at: OffsetDateTime) -> Date {
    OffsetDateTime::from_unix_timestamp(at.unix_timestamp().max(0)).map_or(Date::MAX, |t| t.date())
}

pub fn start_of(day: Date) -> OffsetDateTime {
    day.midnight().assume_utc()
}

/// A date as `YYYY-MM-DD`, and nothing else.
fn parse_date(text: &str) -> Option<Date> {
    // The length keeps out signs and years of more than four digits.
    (text.len() == 10)
        .then(|| Date::parse(text, format_description!("[year]-[month]-[day]")).ok())
        .flatten()
}

/// The value of `--since`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Since {
    Days(u64),
    From(Date),
}

impl FromStr for Since {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Since, Self::Err> {
        if let Some(date) = parse_date(text) {
            return Ok(Since::From(date));
        }
        match text.strip_suffix('d').unwrap_or(text).parse() {
            Ok(days) if days > 0 => Ok(Since::Days(days)),
            _ => Err("expected a number of days such as 7, or a date such as 2026-12-01"),
        }
    }
}

impl Since {
    /// The days this names, up to `today`. `None` when it starts after `today`.
    pub fn window(self, today: Date) -> Option<Window> {
        match self {
            Since::Days(count) => Some(Window::ending(today, count)),
            Since::From(date) if date > today => None,
            Since::From(date) => Some(Window {
                first: date.max(FIRST_DAY),
                last: today,
            }),
        }
    }
}

/// The value of `--day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Day {
    Today,
    Yesterday,
    On(Date),
}

impl FromStr for Day {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Day, Self::Err> {
        match text {
            "today" => Ok(Day::Today),
            "yesterday" => Ok(Day::Yesterday),
            _ => parse_date(text)
                .map(Day::On)
                .ok_or("expected a date such as 2026-12-01, today or yesterday"),
        }
    }
}

impl Day {
    /// The one day this names. `None` when it is after `today`.
    pub fn window(self, today: Date) -> Option<Window> {
        let day = match self {
            Day::Today => today,
            Day::Yesterday => today - Duration::days(1),
            Day::On(date) => date,
        };
        let day = day.max(FIRST_DAY);
        (day <= today).then_some(Window {
            first: day,
            last: day,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    const TODAY: Date = date!(2026 - 12 - 30);

    fn window(first: Date, last: Date) -> Option<Window> {
        Some(Window { first, last })
    }

    #[test]
    fn since_takes_days_or_a_date() {
        assert_eq!("7".parse(), Ok(Since::Days(7)));
        assert_eq!("7d".parse(), Ok(Since::Days(7)));
        assert_eq!("2026-12-01".parse(), Ok(Since::From(date!(2026 - 12 - 01))));
        for bad in [
            "0",
            "0d",
            "d",
            "-1",
            "junk",
            "7w",
            "",
            "2026-02-30",
            "2026-13-01",
            "2026-1-011",
        ] {
            assert!(bad.parse::<Since>().is_err(), "{bad}");
        }
    }

    #[test]
    fn day_takes_a_date_today_or_yesterday() {
        assert_eq!("today".parse(), Ok(Day::Today));
        assert_eq!("yesterday".parse(), Ok(Day::Yesterday));
        assert_eq!("2026-12-01".parse(), Ok(Day::On(date!(2026 - 12 - 01))));
        for bad in ["7", "tomorrow", "", "2026-02-30"] {
            assert!(bad.parse::<Day>().is_err(), "{bad}");
        }
    }

    #[test]
    fn since_windows_count_today() {
        let first = date!(2026 - 12 - 24);
        assert_eq!(Since::Days(7).window(TODAY), window(first, TODAY));
        assert_eq!(Window::ending(TODAY, 7).days(), 7);
        assert_eq!(Since::Days(1).window(TODAY), window(TODAY, TODAY));
        assert_eq!(Since::From(TODAY).window(TODAY), window(TODAY, TODAY));
        assert_eq!(Since::From(date!(2026 - 12 - 31)).window(TODAY), None);
    }

    #[test]
    fn windows_stop_at_1970() {
        let today = date!(1970 - 01 - 04);
        for count in [4, 5, u64::MAX] {
            assert_eq!(Window::ending(today, count).first, FIRST_DAY);
        }
        assert_eq!(Window::ending(today, 3).first, date!(1970 - 01 - 02));
        let old = date!(1960 - 01 - 01);
        assert_eq!(Since::From(old).window(TODAY), window(FIRST_DAY, TODAY));
        assert_eq!(Day::On(old).window(TODAY), window(FIRST_DAY, FIRST_DAY));
    }

    #[test]
    fn day_windows() {
        let yesterday = date!(2026 - 12 - 29);
        assert_eq!(Day::Today.window(TODAY), window(TODAY, TODAY));
        assert_eq!(Day::Yesterday.window(TODAY), window(yesterday, yesterday));
        assert_eq!(Day::On(date!(2026 - 12 - 31)).window(TODAY), None);
    }

    #[test]
    fn days_are_utc() {
        assert_eq!(
            day_of(datetime!(2026-12-30 23:30 -5)),
            date!(2026 - 12 - 31)
        );
        assert_eq!(day_of(start_of(TODAY)), TODAY);
        assert_eq!(day_of(datetime!(1969-12-31 23:00 UTC)), FIRST_DAY);
    }
}
