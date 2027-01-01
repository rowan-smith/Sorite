//! Days and times of the Gregorian calendar, as numbers and back.

/// Seconds of a day.
pub(crate) const DAY: i64 = 86_400;

/// A date and a time of day, without a zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Civil {
    /// Seconds since 1970-01-01 00:00:00 of the same clock.
    #[must_use]
    pub fn epoch(self) -> i64 {
        days(self.year, self.month, self.day) * DAY
            + i64::from(self.hour * 3600 + self.minute * 60 + self.second)
    }

    /// 0 is Sunday.
    #[must_use]
    pub fn weekday(self) -> u32 {
        weekday(days(self.year, self.month, self.day))
    }
}

/// The date and time that is `seconds` after 1970-01-01 00:00:00.
#[must_use]
pub fn from_epoch(seconds: i64) -> Civil {
    let (year, month, day) = date(seconds.div_euclid(DAY));
    let rest = small(seconds.rem_euclid(DAY));
    Civil {
        year,
        month,
        day,
        hour: rest / 3600,
        minute: rest / 60 % 60,
        second: rest % 60,
    }
}

/// Days from 1970-01-01 to a date. Years start in March here, so that the
/// leap day is the last one.
pub(crate) fn days(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * i64::from((month + 9) % 12) + 2) / 5 + i64::from(day) - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// Year, month and day of a day since 1970-01-01.
pub(crate) fn date(day: i64) -> (i64, u32, u32) {
    let day = day + 719_468;
    let era = day.div_euclid(146_097);
    let of_era = day.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let of_month = small(of_year - (153 * month + 2) / 5 + 1);
    let month = small(if month < 10 { month + 3 } else { month - 9 });
    (year + era * 400 + i64::from(month <= 2), month, of_month)
}

/// 0 is Sunday; 1970-01-01 was a Thursday.
pub(crate) fn weekday(day: i64) -> u32 {
    small((day + 4).rem_euclid(7))
}

pub(crate) fn month_days(year: i64, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// For values that are small by what they are.
pub(crate) fn small(value: i64) -> u32 {
    u32::try_from(value).unwrap_or_default()
}
