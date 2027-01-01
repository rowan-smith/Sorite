//! What one part of a schedule allows.

use crate::civil::{month_days, weekday};

/// The values of a field, one bit each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Set {
    pub bits: u64,
    /// The scheduler takes the field as "not restricted".
    pub star: bool,
}

impl Set {
    pub fn has(self, value: u32) -> bool {
        self.bits >> value & 1 == 1
    }

    pub fn first_from(self, value: u32) -> Option<u32> {
        let rest = if value > 63 { 0 } else { self.bits >> value };
        (rest != 0).then(|| value + rest.trailing_zeros())
    }

    /// The last value up to and with `value`.
    pub fn last_to(self, value: u32) -> Option<u32> {
        let rest = self.bits & (u64::MAX >> (63 - value.min(63)));
        (rest != 0).then(|| 63 - rest.leading_zeros())
    }

    pub fn values(self) -> Vec<u32> {
        (0..64).filter(|value| self.has(*value)).collect()
    }
}

/// Days of a month that depend on the month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MonthDay {
    /// So many days before the last one; on the nearest weekday or not.
    Last { before: u32, weekday: bool },
    /// The weekday nearest to a day, in the same month.
    Nearest(u32),
}

impl MonthDay {
    pub fn day(self, year: i64, month: u32, first: u32) -> Option<u32> {
        let last = month_days(year, month);
        let (day, nearest) = match self {
            Self::Last { before, weekday } => (last.checked_sub(before)?, weekday),
            Self::Nearest(day) => (day, true),
        };
        if day == 0 || day > last {
            return None;
        }
        if !nearest {
            return Some(day);
        }
        Some(match (first + day - 1) % 7 {
            6 if day == 1 => 3,
            6 => day - 1,
            0 if day == last => day - 2,
            0 => day + 1,
            _ => day,
        })
    }
}

/// Days of the week that depend on the month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WeekDay {
    /// The last such day of the month; 0 is Sunday.
    Last(u32),
    /// The third Friday, and so on.
    Nth(u32, u32),
    /// Every Saturday: how Quartz reads `L` alone.
    Saturday,
}

/// Which days a schedule runs on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Days {
    pub month: Set,
    pub month_special: Vec<MonthDay>,
    pub week: Set,
    pub week_special: Vec<WeekDay>,
    /// Both fields must allow the day; else one is enough.
    pub both: bool,
}

impl Days {
    pub fn allow(&self, year: i64, month: u32, day: u32, of_week: u32) -> bool {
        let by_month = self.month.has(day)
            || self.month_special.iter().any(|special| {
                let first = (of_week + 35 - (day - 1)) % 7;
                special.day(year, month, first) == Some(day)
            });
        let by_week = self.week.has(of_week)
            || self.week_special.iter().any(|special| match *special {
                WeekDay::Last(wanted) => wanted == of_week && day + 7 > month_days(year, month),
                WeekDay::Saturday => of_week == 6,
                WeekDay::Nth(wanted, nth) => wanted == of_week && (day - 1) / 7 + 1 == nth,
            });
        if self.both {
            by_month && by_week
        } else {
            by_month || by_week
        }
    }
}

/// First and last year that a schedule can name.
pub(crate) const YEARS: (u32, u32) = (1970, 2199);

/// The whole schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fields {
    pub seconds: Set,
    pub minutes: Set,
    pub hours: Set,
    pub days: Days,
    pub months: Set,
    /// `None` is every year.
    pub years: Option<Vec<u32>>,
}

impl Fields {
    fn year(&self, year: i64) -> bool {
        self.years
            .as_ref()
            .is_none_or(|years| years.iter().any(|one| i64::from(*one) == year))
    }

    fn day(&self, day: i64) -> bool {
        let (year, month, of_month) = crate::civil::date(day);
        self.months.has(month)
            && self.year(year)
            && self.days.allow(year, month, of_month, weekday(day))
    }

    /// The first time of a day from `second` of the day on.
    fn time_from(&self, second: u32) -> Option<u32> {
        let mut hour = self.hours.first_from(second / 3600)?;
        let (mut minute, mut of_minute) = if hour == second / 3600 {
            (second / 60 % 60, second % 60)
        } else {
            (0, 0)
        };
        loop {
            if let Some(found) = self.minutes.first_from(minute) {
                if found != minute {
                    of_minute = 0;
                }
                if let Some(last) = self.seconds.first_from(of_minute) {
                    return Some(hour * 3600 + found * 60 + last);
                }
                minute = found + 1;
            } else {
                hour = self.hours.first_from(hour + 1)?;
                minute = 0;
            }
            of_minute = 0;
        }
    }

    /// The last time of a day up to and with `second` of the day.
    fn time_to(&self, second: u32) -> Option<u32> {
        let mut hour = self.hours.last_to(second / 3600)?;
        let (mut minute, mut of_minute) = if hour == second / 3600 {
            (second / 60 % 60, second % 60)
        } else {
            (59, 59)
        };
        loop {
            if let Some(found) = self.minutes.last_to(minute) {
                if found != minute {
                    of_minute = 59;
                }
                if let Some(last) = self.seconds.last_to(of_minute) {
                    return Some(hour * 3600 + found * 60 + last);
                }
                if found > 0 {
                    minute = found - 1;
                    of_minute = 59;
                    continue;
                }
            }
            hour = self.hours.last_to(hour.checked_sub(1)?)?;
            (minute, of_minute) = (59, 59);
        }
    }

    /// The first time from `from` on and before `end`, on a clock that
    /// never changes.
    pub fn next(&self, from: i64, end: i64) -> Option<i64> {
        const DAY: i64 = crate::civil::DAY;
        let mut day = from.div_euclid(DAY);
        let mut second = crate::civil::small(from.rem_euclid(DAY));
        while day * DAY < end {
            if self.day(day)
                && let Some(found) = self.time_from(second)
            {
                let at = day * DAY + i64::from(found);
                return (at < end).then_some(at);
            }
            day += 1;
            second = 0;
        }
        None
    }

    /// The last time before `before`, not earlier than `start`.
    pub fn previous(&self, before: i64, start: i64) -> Option<i64> {
        const DAY: i64 = crate::civil::DAY;
        let to = before - 1;
        let mut day = to.div_euclid(DAY);
        let mut second = crate::civil::small(to.rem_euclid(DAY));
        while (day + 1) * DAY > start {
            if self.day(day)
                && let Some(found) = self.time_to(second)
            {
                let at = day * DAY + i64::from(found);
                return (at >= start).then_some(at);
            }
            day -= 1;
            second = 86_399;
        }
        None
    }
}
