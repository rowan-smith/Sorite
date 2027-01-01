//! A schedule as text, read by the rules of one dialect.

use std::ops::Range;

use crate::field::{Days, Fields, MonthDay, Set, WeekDay, YEARS};

/// Longest schedule, in bytes.
pub const MAX_TEXT: usize = 1000;

/// Whose rules a schedule follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dialect {
    /// What POSIX asks of every crontab.
    Posix,
    /// The crontab of cronie, close to that of Vixie cron.
    Crontab,
    Kubernetes,
    GitHub,
    Azure,
    Quartz,
}

impl Dialect {
    pub const ALL: [Self; 6] = [
        Self::Crontab,
        Self::Kubernetes,
        Self::GitHub,
        Self::Azure,
        Self::Quartz,
        Self::Posix,
    ];

    /// The name in settings and saved texts.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Posix => "posix",
            Self::Crontab => "crontab",
            Self::Kubernetes => "kubernetes",
            Self::GitHub => "github",
            Self::Azure => "azure",
            Self::Quartz => "quartz",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|dialect| dialect.id() == id)
    }

    /// The name for people.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Posix => "POSIX crontab",
            Self::Crontab => "Linux crontab",
            Self::Kubernetes => "Kubernetes CronJob",
            Self::GitHub => "GitHub Actions",
            Self::Azure => "Azure Pipelines",
            Self::Quartz => "Quartz",
        }
    }

    /// What the rules here were checked against.
    #[must_use]
    pub fn source(self) -> &'static str {
        match self {
            Self::Posix => "POSIX.1-2024, crontab",
            Self::Crontab => "cronie 1.7.1",
            Self::Kubernetes => "robfig/cron 3.0.1, which Kubernetes uses",
            Self::GitHub => "GitHub's documentation, January 2027",
            Self::Azure => "NCrontab 3.4.0, which Azure Pipelines names",
            Self::Quartz => "Quartz 2.5.1 for Java",
        }
    }

    /// Which zone a schedule of this kind is meant in when none is written.
    #[must_use]
    pub fn zone(self) -> &'static str {
        match self {
            Self::Posix | Self::Crontab => "the time zone of the computer that runs cron",
            Self::Kubernetes => "the time zone of the cluster's controller, unless timeZone is set",
            Self::GitHub => "UTC, unless timezone is set",
            Self::Azure => "always UTC",
            Self::Quartz => "the time zone of the trigger, or else of the Java process",
        }
    }

    /// The fields in their order.
    #[must_use]
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Quartz => &[
                "second",
                "minute",
                "hour",
                "day of month",
                "month",
                "day of week",
                "year",
            ],
            _ => &["minute", "hour", "day of month", "month", "day of week"],
        }
    }
}

/// What is wrong with a schedule, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Bytes of the text.
    pub range: Range<usize>,
    pub what: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Fields(Fields),
    /// `@every`, with the text after it.
    Every(String),
    /// `@reboot`
    Start,
}

/// A schedule that its dialect accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub dialect: Dialect,
    pub(crate) kind: Kind,
    /// The fields as they were written.
    pub(crate) written: Vec<String>,
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
const WEEK: [&str; 7] = [
    "sunday",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
];

/// One field's bounds.
#[derive(Clone, Copy)]
struct Bounds {
    low: u32,
    high: u32,
    names: &'static [&'static str],
    /// The number of the first name.
    named: u32,
    what: &'static str,
}

/// Reads a schedule by the rules of `dialect`.
///
/// # Errors
///
/// The first thing that this dialect does not accept, and where it is.
pub fn parse(text: &str, dialect: Dialect) -> Result<Schedule, Problem> {
    let all = 0..text.len();
    let fail = |range, what: String| Err(Problem { range, what });
    if text.len() > MAX_TEXT {
        return fail(all, format!("A schedule has at most {MAX_TEXT} bytes."));
    }
    let parts = words(text);
    let Some(first) = parts.first() else {
        return fail(all, "There is no schedule.".into());
    };
    if first.1.starts_with('@') {
        return shortcut(&parts, dialect);
    }
    if dialect == Dialect::Kubernetes
        && (first.1.starts_with("TZ=") || first.1.starts_with("CRON_TZ="))
    {
        let what = "Kubernetes refuses a time zone here. Set spec.timeZone instead.";
        return fail(first.0.clone(), what.into());
    }
    let wanted = dialect.fields();
    let least = if dialect == Dialect::Quartz { 6 } else { 5 };
    if parts.len() < least || parts.len() > wanted.len() {
        return fail(all, count(parts.len(), dialect));
    }
    let reader = Reader { dialect };
    let parts: Vec<_> = parts
        .into_iter()
        .map(|(range, word)| (range.start, word))
        .collect();
    let written = parts.iter().map(|(_, word)| (*word).to_owned()).collect();
    let (seconds, rest) = if dialect == Dialect::Quartz {
        (Some(&parts[0]), &parts[1..])
    } else {
        (None, &parts[..])
    };
    let bounds = |low, high, what| Bounds {
        low,
        high,
        names: &[],
        named: 0,
        what,
    };
    let seconds = match seconds {
        Some(part) => reader.set(part, bounds(0, 59, "second"))?,
        None => Set {
            bits: 1,
            star: false,
        },
    };
    let fields = Fields {
        seconds,
        minutes: reader.set(&rest[0], bounds(0, 59, "minute"))?,
        hours: reader.set(&rest[1], bounds(0, 23, "hour"))?,
        days: reader.days(&rest[2], &rest[4])?,
        months: reader.set(
            &rest[3],
            Bounds {
                low: 1,
                high: 12,
                names: &MONTHS,
                named: 1,
                what: "month",
            },
        )?,
        years: rest
            .get(5)
            .map(|part| reader.years(part))
            .transpose()?
            .flatten(),
    };
    Ok(Schedule {
        dialect,
        kind: Kind::Fields(fields),
        written,
    })
}

fn words(text: &str) -> Vec<(Range<usize>, &str)> {
    let mut words = Vec::new();
    let mut start = None;
    for (at, letter) in text.char_indices().chain([(text.len(), ' ')]) {
        if letter == ' ' || letter == '\t' {
            if let Some(start) = start.take() {
                words.push((start..at, &text[start..at]));
            }
        } else if start.is_none() {
            start = Some(at);
        }
    }
    words
}

fn count(found: usize, dialect: Dialect) -> String {
    let wanted = match dialect {
        Dialect::Quartz => "6 or 7 fields, seconds first",
        _ => "5 fields, minutes first",
    };
    let other = match (found, dialect) {
        (5, Dialect::Quartz) => " Crontabs have 5.",
        (6 | 7, Dialect::Quartz) => "",
        (6 | 7, _) => " Quartz has 6 or 7.",
        _ => "",
    };
    let have = if found == 1 {
        "This has 1.".to_owned()
    } else {
        format!("This has {found}.")
    };
    format!("{} takes {wanted}. {have}{other}", dialect.name())
}

fn shortcut(parts: &[(Range<usize>, &str)], dialect: Dialect) -> Result<Schedule, Problem> {
    let (range, word) = &parts[0];
    let fail = |range: &Range<usize>, what: String| {
        Err(Problem {
            range: range.clone(),
            what,
        })
    };
    let macros = matches!(dialect, Dialect::Crontab | Dialect::Kubernetes);
    if !macros {
        return fail(
            range,
            format!("{} has no shortcuts such as {word}.", dialect.name()),
        );
    }
    let written = parts.iter().map(|(_, word)| (*word).to_owned()).collect();
    let kind = match (*word, dialect) {
        ("@reboot", Dialect::Crontab) => Kind::Start,
        ("@reboot", _) => {
            return fail(range, "@reboot is known to crontabs only.".into());
        }
        ("@every", Dialect::Kubernetes) => {
            let Some((at, time)) = parts.get(1) else {
                return fail(range, "@every takes a time, such as 1h30m.".into());
            };
            if !duration(time) {
                return fail(at, format!("{time} is not a time such as 1h30m."));
            }
            if let Some((more, _)) = parts.get(2) {
                return fail(more, "Nothing comes after the time.".into());
            }
            return Ok(Schedule {
                dialect,
                kind: Kind::Every((*time).to_owned()),
                written,
            });
        }
        _ => {
            let fields = match *word {
                "@yearly" | "@annually" => "0 0 1 1 *",
                "@monthly" => "0 0 1 * *",
                "@weekly" => "0 0 * * 0",
                "@daily" | "@midnight" => "0 0 * * *",
                "@hourly" => "0 * * * *",
                _ => {
                    return fail(range, format!("{} does not know {word}.", dialect.name()));
                }
            };
            parse(fields, dialect)?.kind
        }
    };
    if let Some((more, _)) = parts.get(1) {
        return fail(more, format!("Nothing comes after {word}."));
    }
    Ok(Schedule {
        dialect,
        kind,
        written,
    })
}

/// A duration as Go writes it, of one second at least.
fn duration(text: &str) -> bool {
    let mut rest = text;
    let mut seconds = 0.0_f64;
    while !rest.is_empty() {
        let digits = rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(rest.len());
        let Ok(number) = rest[..digits].parse::<f64>() else {
            return false;
        };
        rest = &rest[digits..];
        let units = [
            ("ms", 0.001),
            ("ns", 1e-9),
            ("us", 1e-6),
            ("h", 3600.0),
            ("m", 60.0),
            ("s", 1.0),
        ];
        let Some((unit, worth)) = units.into_iter().find(|(unit, _)| rest.starts_with(unit)) else {
            return false;
        };
        rest = &rest[unit.len()..];
        seconds += number * worth;
    }
    seconds >= 1.0
}

/// A field: where it starts in the text, and its letters.
type Part<'a> = (usize, &'a str);

struct Reader {
    dialect: Dialect,
}

impl Reader {
    fn fail<T>(&self, at: usize, text: &str, what: String) -> Result<T, Problem> {
        Err(Problem {
            range: at..at + text.len(),
            what,
        })
    }

    /// The pieces between commas.
    fn pieces<'a>(&self, (at, text): Part<'a>) -> Result<Vec<Part<'a>>, Problem> {
        let mut pieces = Vec::new();
        let mut start = at;
        for piece in text.split(',') {
            if !piece.is_empty() {
                pieces.push((start, piece));
            } else if self.dialect != Dialect::Kubernetes || text == "," {
                return self.fail(
                    at,
                    text,
                    "A list has a value on each side of a comma.".into(),
                );
            }
            start += piece.len() + 1;
        }
        Ok(pieces)
    }

    fn set(&self, part: &Part<'_>, bounds: Bounds) -> Result<Set, Problem> {
        let mut set = Set::default();
        for piece in self.pieces(*part)? {
            let values = self.piece(piece, bounds)?;
            set.bits |= values.bits;
            set.star |= values.star;
        }
        if self.dialect == Dialect::Crontab {
            set.star = part.1.starts_with('*');
        }
        Ok(set)
    }

    fn piece(&self, (at, text): Part<'_>, bounds: Bounds) -> Result<Set, Problem> {
        let who = self.dialect.name();
        if self.dialect == Dialect::Crontab && text.contains('~') {
            let what = "cronie takes a random value here each time that it reads the file, so \
                        the runs cannot be told.";
            return self.fail(at, text, what.into());
        }
        let (range, step) = match text.split_once('/') {
            Some((range, step)) => (range, Some((at + range.len() + 1, step))),
            None => (text, None),
        };
        if step.is_some() && self.dialect == Dialect::Posix {
            let what = "POSIX has no steps. Most systems take them: choose Linux crontab.";
            return self.fail(at, text, what.into());
        }
        let step_by = step
            .map(|step| self.step(step, text, at, bounds))
            .transpose()?;
        let any = range == "*"
            || range == "?" && self.dialect == Dialect::Kubernetes
            || range.is_empty() && step.is_some() && self.dialect == Dialect::Quartz;
        if any {
            let star = match self.dialect {
                Dialect::Kubernetes => step_by.unwrap_or(1) == 1,
                _ => range == "*" && step.is_none(),
            };
            return Ok(Set {
                bits: bits(bounds.low, bounds.high, step_by.unwrap_or(1), bounds),
                star,
            });
        }
        if range.starts_with('?') {
            return self.fail(at, text, self.question(bounds));
        }
        let mut step_by = step_by.unwrap_or(1);
        let (low, high) = match range.split_once('-') {
            Some((low, high)) => {
                let named = |text: &str| text.starts_with(|c: char| c.is_ascii_alphabetic());
                let end = (at + low.len() + 1, high);
                let both = (
                    self.value((at, low), (at, text), bounds)?,
                    self.value(end, (at, text), bounds)?,
                );
                if self.dialect == Dialect::Quartz && named(low) != named(high) {
                    let what = "Quartz takes two names or two numbers, not one of each.";
                    return self.fail(at, range, what.into());
                }
                // Quartz for Java takes such a step and does nothing with it.
                if self.dialect == Dialect::Quartz && named(low) {
                    step_by = 1;
                }
                both
            }
            None => {
                let low = self.value((at, range), (at, text), bounds)?;
                if step.is_none() {
                    return Ok(Set {
                        bits: 1 << low,
                        star: false,
                    });
                }
                if self.dialect == Dialect::Crontab {
                    let what = format!(
                        "Linux crontabs take a step after * or a range only. Write {range}-{}/{}.",
                        bounds.high,
                        step.map_or("", |step| step.1),
                    );
                    return self.fail(at, text, what);
                }
                (low, bounds.high)
            }
        };
        if low <= high {
            return Ok(Set {
                bits: bits(low, high, step_by, bounds),
                star: false,
            });
        }
        match self.dialect {
            // NCrontab turns the two around.
            Dialect::Azure => Ok(Set {
                bits: bits(high, low, step_by, bounds),
                star: false,
            }),
            Dialect::Quartz => {
                let span = bounds.high - bounds.low + 1;
                Ok(Set {
                    bits: bits(low, high + span, step_by, bounds),
                    star: false,
                })
            }
            _ => {
                let what = format!("{range} ends before it starts. {who} does not go round.");
                self.fail(at, text, what)
            }
        }
    }

    fn question(&self, bounds: Bounds) -> String {
        match self.dialect {
            Dialect::Quartz => format!(
                "? stands alone, and only for the day of month or the day of week, not for the {}.",
                bounds.what
            ),
            _ => format!("{} does not know ?. Write *.", self.dialect.name()),
        }
    }

    fn step(
        &self,
        (at, step): Part<'_>,
        whole: &str,
        start: usize,
        bounds: Bounds,
    ) -> Result<u32, Problem> {
        let number = step
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| step.parse::<u32>());
        let Some(Ok(number)) = number else {
            let what = "A step is a number after one /.";
            return if step.is_empty() {
                self.fail(start, whole, what.into())
            } else {
                self.fail(at, step, what.into())
            };
        };
        if number == 0 {
            return self.fail(at, step, "A step is at least 1.".into());
        }
        // Quartz limits steps without a range; the others take any step.
        if self.dialect == Dialect::Quartz && number > bounds.high && !whole.contains('-') {
            let what = format!(
                "Quartz takes a step up to {} for the {}.",
                bounds.high, bounds.what
            );
            return self.fail(at, step, what);
        }
        Ok(number)
    }

    fn value(&self, (at, text): Part<'_>, whole: Part<'_>, bounds: Bounds) -> Result<u32, Problem> {
        if text.is_empty() {
            let (at, whole) = whole;
            return self.fail(at, whole, format!("{whole} is not a {}.", bounds.what));
        }
        if text.bytes().all(|byte| byte.is_ascii_digit()) {
            let value = text.parse().unwrap_or(u32::MAX);
            if value < bounds.low || value > bounds.high {
                let hint = if bounds.what == "day of week" {
                    self.week_hint(value)
                } else {
                    ""
                };
                let what = format!(
                    "The {} is {} to {} in {}.{hint}",
                    bounds.what,
                    bounds.low,
                    bounds.high,
                    self.dialect.name()
                );
                return self.fail(at, text, what);
            }
            return Ok(value);
        }
        let name = text.to_ascii_lowercase();
        let known = bounds
            .names
            .iter()
            .position(|full| full[..3] == name || *full == name && self.dialect == Dialect::Azure);
        match known {
            Some(_) if self.dialect == Dialect::Posix => {
                let what = "POSIX has no names. Most systems take them: choose Linux crontab.";
                self.fail(at, text, what.into())
            }
            Some(index) => Ok(bounds.named + crate::civil::small(index as i64)),
            None if bounds.names.iter().any(|full| *full == name) => {
                let what = format!(
                    "{} takes three letters: {}.",
                    self.dialect.name(),
                    name[..3].to_ascii_uppercase()
                );
                self.fail(at, text, what)
            }
            None => self.fail(at, text, format!("{text} is not a {}.", bounds.what)),
        }
    }

    fn week_hint(&self, value: u32) -> &'static str {
        match (self.dialect, value) {
            (Dialect::Quartz, 0) => " Sunday is 1.",
            (Dialect::Quartz, _) => "",
            (_, 7) => " Sunday is 0.",
            _ => "",
        }
    }

    fn days(&self, month: &Part<'_>, week: &Part<'_>) -> Result<Days, Problem> {
        let of_month = Bounds {
            low: 1,
            high: 31,
            names: &[],
            named: 0,
            what: "day of month",
        };
        let of_week = Bounds {
            low: 0,
            high: 6,
            names: &WEEK,
            named: 0,
            what: "day of week",
        };
        if self.dialect == Dialect::Quartz {
            return self.quartz_days(month, week, of_month, of_week);
        }
        let of_week = if self.dialect == Dialect::Crontab {
            Bounds { high: 7, ..of_week }
        } else {
            of_week
        };
        let month = self.set(month, of_month)?;
        let mut week = self.set(week, of_week)?;
        // 7 is Sunday too.
        if week.has(7) {
            week.bits = week.bits & 0x7f | 1;
        }
        let both = self.dialect == Dialect::Azure || month.star || week.star;
        Ok(Days {
            month,
            week,
            both,
            ..Days::default()
        })
    }

    fn quartz_days(
        &self,
        month: &Part<'_>,
        week: &Part<'_>,
        of_month: Bounds,
        of_week: Bounds,
    ) -> Result<Days, Problem> {
        match (month.1 == "?", week.1 == "?") {
            (true, true) => {
                let what = "Quartz takes ? for one of the two day fields, not for both.";
                return self.fail(week.0, week.1, what.into());
            }
            (false, false) => {
                let what = "Quartz takes only one of day of month and day of week. Write ? for \
                            the other.";
                let at = if month.1 == "*" { month } else { week };
                return self.fail(at.0, at.1, what.into());
            }
            _ => {}
        }
        let mut days = Days {
            both: false,
            ..Days::default()
        };
        if week.1 == "?" {
            for piece in self.pieces(*month)? {
                match self.month_special(piece)? {
                    Some(special) => days.month_special.push(special),
                    None => days.month.bits |= self.piece(piece, of_month)?.bits,
                }
            }
            days.month.star = month.1 == "*";
            return Ok(days);
        }
        let quartz = Bounds {
            low: 1,
            high: 7,
            named: 1,
            ..of_week
        };
        let pieces = self.pieces(*week)?;
        for piece in &pieces {
            if let Some(special) = self.week_special(*piece, quartz)? {
                if pieces.len() > 1 {
                    let what = "Quartz takes L or # for the day of week only alone.";
                    return self.fail(week.0, week.1, what.into());
                }
                days.week_special.push(special);
            } else {
                // Sunday is 1 there and 0 here.
                days.week.bits |= self.piece(*piece, quartz)?.bits >> 1;
            }
        }
        days.week.star = week.1 == "*";
        Ok(days)
    }

    /// `L`, `L-3`, `LW`, `L-3W` and `15W`.
    fn month_special(&self, (at, text): Part<'_>) -> Result<Option<MonthDay>, Problem> {
        let upper = text.to_ascii_uppercase();
        let (rest, weekday) = upper
            .strip_suffix('W')
            .map_or((&*upper, false), |rest| (rest, true));
        if let Some(rest) = rest.strip_prefix('L') {
            let before = if rest.is_empty() {
                Some(0)
            } else {
                rest.strip_prefix('-')
                    .and_then(digits)
                    .filter(|before| *before <= 30)
            };
            return match before {
                Some(before) => Ok(Some(MonthDay::Last { before, weekday })),
                None => self.fail(
                    at,
                    text,
                    "L-3 is three days before the last; up to 30.".into(),
                ),
            };
        }
        if !weekday {
            return Ok(None);
        }
        match digits(rest) {
            Some(day @ 1..=31) => Ok(Some(MonthDay::Nearest(day))),
            _ => self.fail(
                at,
                text,
                "W follows one day of the month, 1 to 31, or L.".into(),
            ),
        }
    }

    /// `6L`, `FRIL`, `L` and `6#3`.
    fn week_special(
        &self,
        (at, text): Part<'_>,
        bounds: Bounds,
    ) -> Result<Option<WeekDay>, Problem> {
        if let Some((day, nth)) = text.split_once('#') {
            let day = self.value((at, day), (at, text), bounds)?;
            return match digits(nth) {
                Some(nth @ 1..=5) => Ok(Some(WeekDay::Nth(day - 1, nth))),
                _ => self.fail(
                    at,
                    text,
                    "After # comes which one of the month, 1 to 5.".into(),
                ),
            };
        }
        let Some(day) = text.strip_suffix(['L', 'l']) else {
            return Ok(None);
        };
        if day.is_empty() {
            // For Quartz, L alone is the last day of the week: Saturday.
            return Ok(Some(WeekDay::Saturday));
        }
        Ok(Some(WeekDay::Last(
            self.value((at, day), (at, text), bounds)? - 1,
        )))
    }

    fn years(&self, part: &Part<'_>) -> Result<Option<Vec<u32>>, Problem> {
        if part.1 == "*" {
            return Ok(None);
        }
        let (low, high) = YEARS;
        let bounds = Bounds {
            low,
            high,
            names: &[],
            named: 0,
            what: "year",
        };
        let mut years = Vec::new();
        for (at, text) in self.pieces(*part)? {
            let (range, step) = match text.split_once('/') {
                Some((range, step)) => {
                    let place = (at + range.len() + 1, step);
                    (range, Some(self.step(place, text, at, bounds)?))
                }
                None => (text, None),
            };
            let (from, to) = match range.split_once('-') {
                _ if range == "*" => (low, high),
                Some((from, to)) => {
                    let end = (at + from.len() + 1, to);
                    (
                        self.value((at, from), (at, text), bounds)?,
                        self.value(end, (at, text), bounds)?,
                    )
                }
                None => {
                    let from = self.value((at, range), (at, text), bounds)?;
                    (from, if step.is_some() { high } else { from })
                }
            };
            if from > to {
                let what = format!("{range} ends before it starts.");
                return self.fail(at, text, what);
            }
            years.extend((from..=to).step_by(step.unwrap_or(1) as usize));
        }
        years.sort_unstable();
        years.dedup();
        Ok(Some(years))
    }
}

fn digits(text: &str) -> Option<u32> {
    (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// From `low` to `high` by steps; values over the bounds go round.
fn bits(low: u32, high: u32, step: u32, bounds: Bounds) -> u64 {
    let span = bounds.high - bounds.low + 1;
    (low..=high)
        .step_by(step as usize)
        .map(|value| {
            if value > bounds.high {
                value - span
            } else {
                value
            }
        })
        .fold(0, |bits, value| bits | 1 << value)
}
