//! A schedule in words, and what is worth knowing about it.

use crate::field::{Days, Fields, MonthDay, Set, WeekDay};
use crate::parse::{Dialect, Kind, Schedule};

const WEEK: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
/// As many times of day as are named one by one.
const TIMES: usize = 6;

impl Schedule {
    /// One sentence that says when it runs.
    #[must_use]
    pub fn explain(&self) -> String {
        let fields = match &self.kind {
            Kind::Start => return "Once each time that cron starts.".into(),
            Kind::Every(time) => return format!("Every {time}."),
            Kind::Fields(fields) => fields,
        };
        let mut text = times(fields);
        let days = days(&fields.days);
        if !days.is_empty() {
            text.push_str(&days);
        }
        if fields.months.bits.count_ones() < 12 {
            let months = runs(&fields.months.values(), |month| {
                MONTHS[month as usize - 1].into()
            });
            text.push_str(&format!(", in {}", list(&months, "and")));
        }
        if let Some(years) = &fields.years {
            let shown: Vec<String> = match years.as_slice() {
                [first, .., last] if years.len() > TIMES => {
                    vec![format!("{} years from {first} to {last}", years.len())]
                }
                _ => years.iter().map(u32::to_string).collect(),
            };
            text.push_str(&format!(", in {}", list(&shown, "and")));
        }
        text.push('.');
        text
    }

    /// What is easily missed: how this scheduler differs, and what the
    /// schedule does that its author may not expect.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        let fields = match &self.kind {
            Kind::Start => return notes,
            Kind::Every(_) => {
                notes.push("The documentation of Kubernetes does not name @every.".into());
                return notes;
            }
            Kind::Fields(fields) => fields,
        };
        self.uneven(&mut notes);
        let days = &fields.days;
        let two = days.month.bits.count_ones() < 31 && days.week.bits.count_ones() < 7;
        let either = two && !days.both && self.dialect != Dialect::Quartz;
        if either {
            notes.push(format!(
                "{} runs it when one of the two day fields fits; they need not both.",
                self.dialect.name()
            ));
        } else if two && days.both {
            notes.push(match self.dialect {
                Dialect::Azure => "Azure Pipelines runs it only on days that fit both day \
                                   fields. Linux and Kubernetes take either one."
                    .into(),
                _ => {
                    "A day field that starts with * makes this a day that fits both fields.".into()
                }
            });
        }
        if self.dialect == Dialect::GitHub {
            if either {
                notes.push("GitHub does not document how it joins the two day fields.".into());
            }
            if close(fields) {
                notes.push("GitHub runs a workflow once every 5 minutes at most.".into());
            }
            notes.push("GitHub may start runs late or leave them out when it is busy.".into());
        }
        if self.dialect == Dialect::Azure {
            for (at, part) in self.written.iter().enumerate() {
                if backwards(part, at) {
                    notes.push(format!(
                        "Azure Pipelines turns {part} around; it does not go round."
                    ));
                }
            }
        }
        if self.dialect == Dialect::Quartz
            && days.month_special.iter().any(|special| {
                matches!(
                    special,
                    MonthDay::Nearest(_)
                        | MonthDay::Last {
                            before: 1..,
                            weekday: true
                        }
                )
            })
        {
            notes.push(
                "When the nearest weekday comes after the named day, Quartz 2.5.1 for Java leaves \
                 that run out, against its documentation. The list shows it."
                    .into(),
            );
        }
        if self.dialect == Dialect::Quartz
            && self
                .written
                .iter()
                .flat_map(|part| part.split(','))
                .any(|piece| {
                    piece.contains('/')
                        && piece.contains('-')
                        && piece.starts_with(|c: char| c.is_ascii_alphabetic())
                })
        {
            notes.push("Quartz 2.5.1 for Java ignores a step after a range of names.".into());
        }
        if self.dialect == Dialect::Posix {
            notes.push("POSIX does not say what happens when the clocks change.".into());
        }
        notes
    }

    /// Steps that do not divide their field start anew and leave a shorter
    /// gap.
    fn uneven(&self, notes: &mut Vec<String>) {
        let first = usize::from(self.dialect == Dialect::Quartz);
        for (at, unit, span, whole) in [
            (first, "minutes", 60, "hour"),
            (first + 1, "hours", 24, "day"),
        ] {
            let Some(step) = self
                .written
                .get(at)
                .and_then(|part| part.strip_prefix("*/"))
            else {
                continue;
            };
            let Ok(step) = step.parse::<u32>() else {
                continue;
            };
            if step >= span {
                notes.push(format!("*/{step} is once each {whole}, at 0."));
            } else if span % step != 0 {
                let last = (span - 1) / step * step;
                notes.push(format!(
                    "*/{step} starts again each {whole}: after {last} comes 0, {} {unit} later.",
                    span - last
                ));
            }
        }
        if self
            .written
            .get(first + 2)
            .is_some_and(|part| part.starts_with("*/"))
        {
            notes.push("A step of days starts again on the 1st of each month.".into());
        }
    }
}

/// A range in this field goes from a higher to a lower number.
fn backwards(part: &str, at: usize) -> bool {
    part.split(',').any(|piece| {
        let range = piece.split('/').next().unwrap_or_default();
        let value = |text: &str| {
            text.parse::<usize>().ok().or_else(|| {
                let names: &[&str] = if at == 3 { &MONTHS } else { &WEEK };
                let text = text.get(..3)?;
                names
                    .iter()
                    .position(|name| name[..3].eq_ignore_ascii_case(text))
            })
        };
        range
            .split_once('-')
            .and_then(|(low, high)| Some(value(low)? > value(high)?))
            .unwrap_or_default()
    })
}

/// Two runs are less than five minutes apart.
fn close(fields: &Fields) -> bool {
    let minutes = fields.minutes.values();
    minutes.windows(2).any(|pair| pair[1] - pair[0] < 5)
        || minutes.len() > 1
            && minutes[0] + 60 - minutes[minutes.len() - 1] < 5
            && fields.hours.bits & fields.hours.bits.rotate_left(1) != 0
}

fn times(fields: &Fields) -> String {
    let (seconds, minutes, hours) = (
        fields.seconds.values(),
        fields.minutes.values(),
        fields.hours.values(),
    );
    let at_zero = seconds == [0];
    if seconds.len() * minutes.len() * hours.len() <= TIMES {
        let mut all = Vec::new();
        for hour in &hours {
            for minute in &minutes {
                for second in &seconds {
                    all.push(if at_zero {
                        format!("{hour:02}:{minute:02}")
                    } else {
                        format!("{hour:02}:{minute:02}:{second:02}")
                    });
                }
            }
        }
        return format!("At {}", list(&all, "and"));
    }
    let within = |set: &Set, span: u32, unit: &str, whole: &str| -> String {
        let values = set.values();
        // "Every 30 minutes" of some hours only would read as going on.
        let few = unit == "minute" && values.len() <= 4 && hours.len() < 24;
        match every(&values, span).filter(|_| !few) {
            Some((1, _)) => format!("every {unit}"),
            Some((step, 0)) => format!("every {step} {unit}s"),
            Some((step, first)) => format!("every {step} {unit}s from {unit} {first}"),
            None => {
                let some = list(&runs(&values, |value| value.to_string()), "and");
                let plural = if values.len() == 1 { "" } else { "s" };
                format!("at {unit}{plural} {some} of the {whole}")
            }
        }
    };
    let mut text = String::new();
    if !at_zero {
        text = within(&fields.seconds, 60, "second", "minute");
        if minutes.len() < 60 {
            text.push_str(", ");
        }
    }
    if at_zero || minutes.len() < 60 {
        text.push_str(&within(&fields.minutes, 60, "minute", "hour"));
    }
    if hours.len() < 24 {
        text.push_str(&match every(&hours, 24) {
            Some((step, first)) if hours.len() > 2 => {
                let from = if first == 0 {
                    String::new()
                } else {
                    format!(" from {first:02}:00")
                };
                format!(" of every {} hour{from}", ordinal(step))
            }
            _ => {
                let spans = spans(&hours);
                format!(", {}", list(&spans, "and"))
            }
        });
    }
    // "At minute 5 of the hour" for every hour reads as one hour only.
    let text = text.replace(" of the hour of every", " of every");
    let text = text.replace(" of the hour, from", " of each hour from");
    let text = if hours.len() == 24 {
        text.replace(" of the hour", " of every hour")
    } else {
        text
    };
    upper(&text)
}

fn ordinal(number: u32) -> String {
    let end = match (number % 10, number / 10) {
        (_, 1) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{number}{end}")
}

/// Hours as the time they cover.
fn spans(hours: &[u32]) -> Vec<String> {
    groups(hours)
        .into_iter()
        .map(|(first, last)| format!("from {first:02}:00 to {last:02}:59"))
        .collect()
}

/// A step that fills its span evenly, and where it starts.
fn every(values: &[u32], span: u32) -> Option<(u32, u32)> {
    let [first, second, ..] = values else {
        return None;
    };
    let step = second - first;
    let even = span.is_multiple_of(step)
        && *first < step
        && values.len() == (span / step) as usize
        && values.windows(2).all(|pair| pair[1] - pair[0] == step);
    even.then_some((step, *first))
}

fn days(days: &Days) -> String {
    let mut month: Vec<String> = Vec::new();
    if days.month.bits != 0 && days.month.bits.count_ones() < 31 {
        let values = days.month.values();
        let step = values.get(1).map_or(1, |second| second - values[0]);
        let even = values.windows(2).all(|pair| pair[1] - pair[0] == step);
        month.push(
            if step > 1 && even && values.len() > 4 && values[values.len() - 1] + step > 31 {
                format!(
                    "every {} day of the month from day {} on",
                    ordinal(step),
                    values[0]
                )
            } else {
                let named = runs(&values, |day| day.to_string());
                let plural = if values.len() == 1 { "" } else { "s" };
                format!("day{plural} {} of the month", list(&named, "and"))
            },
        );
    }
    for special in &days.month_special {
        month.push(match *special {
            MonthDay::Last {
                before: 0,
                weekday: false,
            } => "the last day of the month".into(),
            MonthDay::Last {
                before: 0,
                weekday: true,
            } => "the last weekday of the month".into(),
            MonthDay::Last { before, weekday } => {
                let days = if before == 1 {
                    "1 day".into()
                } else {
                    format!("{before} days")
                };
                let day = format!("{days} before the last day of the month");
                if weekday {
                    format!("the weekday nearest to {day}")
                } else {
                    day
                }
            }
            MonthDay::Nearest(day) => format!("the weekday nearest to day {day} of the month"),
        });
    }
    let mut week: Vec<String> = Vec::new();
    if days.week.bits != 0 && days.week.bits.count_ones() < 7 {
        // Monday first, so that a weekend stays together.
        let mut values = days.week.values();
        if values.first() == Some(&0) && values.contains(&6) {
            values.remove(0);
            values.push(7);
        }
        week = runs(&values, |day| WEEK[day as usize % 7].into());
    }
    for special in &days.week_special {
        week.push(match *special {
            WeekDay::Last(day) => format!("the last {} of the month", WEEK[day as usize]),
            WeekDay::Nth(day, nth) => {
                let nth = ["first", "second", "third", "fourth", "fifth"][nth as usize - 1];
                format!("the {nth} {} of the month", WEEK[day as usize])
            }
            WeekDay::Saturday => "Saturday".into(),
        });
    }
    let (month, week) = (list(&month, "and"), list(&week, "and"));
    match (month.is_empty(), week.is_empty()) {
        (true, true) => String::new(),
        (false, true) => format!(", on {month}"),
        (true, false) => format!(", on {week}"),
        (false, false) if days.both => format!(", on {month} when that is {week}"),
        (false, false) => format!(", on {month} and also on {week}"),
    }
}

/// Neighbours as first and last.
fn groups(values: &[u32]) -> Vec<(u32, u32)> {
    let mut groups: Vec<(u32, u32)> = Vec::new();
    for value in values {
        match groups.last_mut() {
            Some((_, last)) if *last + 1 == *value => *last = *value,
            _ => groups.push((*value, *value)),
        }
    }
    groups
}

/// Three or more neighbours are written as first "to" last.
fn runs(values: &[u32], name: impl Fn(u32) -> String) -> Vec<String> {
    groups(values)
        .into_iter()
        .flat_map(|(first, last)| match last - first {
            0 => vec![name(first)],
            1 => vec![name(first), name(last)],
            _ => vec![format!("{} to {}", name(first), name(last))],
        })
        .collect()
}

fn list(items: &[String], word: &str) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} {word} {last}", most.join(", ")),
    }
}

fn upper(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}
