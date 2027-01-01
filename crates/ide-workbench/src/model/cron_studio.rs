//! The Cron Studio window (P4E-062): a schedule, whose rules it follows,
//! what it says and when it runs. `ide_core::schedules` finds schedules in
//! files; what is typed here lives in this window alone.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ide_core::Ide;
use ide_core::schedules::cron::{
    self, Civil, Dialect, Fixed, HORIZON_YEARS, Problem, Run, Runs, Shift,
};

/// Next runs that are listed.
pub const NEXT: usize = 10;
/// Earlier ones.
pub const EARLIER: usize = 5;

/// A run as one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Day of the week, date, time and offset.
    pub when: String,
    /// How far from now.
    pub away: String,
    /// What a change of the clock does to it.
    pub shift: Option<&'static str>,
}

/// What is known of the schedule.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    pub problem: Option<Problem>,
    pub explanation: String,
    pub notes: Vec<String>,
    pub next: Vec<Row>,
    pub earlier: Vec<Row>,
    /// Why there are no runs, or no more.
    pub silence: Option<String>,
}

/// What an answer is for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct About {
    text: String,
    dialect: Dialect,
    from: i64,
}

#[derive(Debug)]
pub struct CronModel {
    pub text: String,
    pub dialect: Dialect,
    /// The date that runs are listed from, as typed; empty is now.
    pub from: String,
    pub earlier: bool,
    /// The time of pictures and tests.
    pub now: Option<i64>,
    /// The schedule that was adopted last, as the core counts them.
    taken: u64,
    answer: Option<(About, Arc<Answer>)>,
}

impl Default for CronModel {
    fn default() -> Self {
        Self {
            text: String::new(),
            dialect: Dialect::Crontab,
            from: String::new(),
            earlier: false,
            now: None,
            taken: 0,
            answer: None,
        }
    }
}

impl CronModel {
    /// Show the schedule that was taken from a file since the last call.
    /// Returns whether there was one.
    pub fn adopt(&mut self, ide: &Ide) -> bool {
        if self.taken == ide.schedules_taken() {
            return false;
        }
        self.taken = ide.schedules_taken();
        let Some(source) = ide.schedule_source() else {
            return false;
        };
        self.text.clone_from(&source.found.text);
        self.dialect = source.found.dialect.unwrap_or(self.dialect);
        true
    }

    /// Seconds since 1970, to the minute.
    fn now(&self) -> i64 {
        self.now.unwrap_or_else(|| {
            let since = SystemTime::now().duration_since(UNIX_EPOCH);
            let seconds = since.map_or(0, |time| time.as_secs());
            i64::try_from(seconds / 60 * 60).unwrap_or_default()
        })
    }

    /// The date that was typed, or why it is none.
    ///
    /// # Errors
    ///
    /// When the text is no date.
    pub fn start(&self) -> Result<i64, &'static str> {
        let typed = self.from.trim();
        if typed.is_empty() {
            return Ok(self.now());
        }
        // A run at that very time is one of them.
        instant(typed)
            .map(|at| at - 1)
            .ok_or("Write a date as 2027-03-28 or 2027-03-28 01:00.")
    }

    /// The answer to what stands here. `None` without a schedule.
    pub fn answer(&mut self) -> Option<Arc<Answer>> {
        if self.text.trim().is_empty() {
            self.answer = None;
            return None;
        }
        let about = About {
            text: self.text.clone(),
            dialect: self.dialect,
            from: self.start().unwrap_or_else(|_| self.now()),
        };
        if let Some((of, answer)) = &self.answer
            && *of == about
        {
            return Some(Arc::clone(answer));
        }
        let answer = Arc::new(answer(&about, self.now()));
        self.answer = Some((about, Arc::clone(&answer)));
        Some(answer)
    }
}

fn answer(about: &About, now: i64) -> Answer {
    let schedule = match cron::parse(&about.text, about.dialect) {
        Ok(schedule) => schedule,
        Err(problem) => {
            return Answer {
                problem: Some(problem),
                ..Answer::default()
            };
        }
    };
    let utc = Fixed(0);
    let next = schedule.next(about.from, &utc, NEXT);
    let earlier = schedule.previous(about.from + 1, &utc, EARLIER);
    let rows = |runs: &Runs| {
        runs.runs
            .iter()
            .map(|run| row(run, now))
            .collect::<Vec<_>>()
    };
    let silence = match next.untimed {
        Some(why) => Some(why.to_owned()),
        None if !next.ended => None,
        None if next.runs.is_empty() => Some(format!(
            "It does not run in the next {HORIZON_YEARS} years."
        )),
        None => Some(format!("There are no more in {HORIZON_YEARS} years.")),
    };
    Answer {
        problem: None,
        explanation: schedule.explain(),
        notes: schedule.notes(),
        next: rows(&next),
        earlier: rows(&earlier),
        silence,
    }
}

fn row(run: &Run, now: i64) -> Row {
    let Civil {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = run.planned;
    let week = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][run.planned.weekday() as usize];
    let second = if second == 0 {
        String::new()
    } else {
        format!(":{second:02}")
    };
    let offset = match run.offset {
        0 => String::new(),
        offset => {
            let (sign, size) = (if offset < 0 { '-' } else { '+' }, offset.unsigned_abs());
            format!("{sign}{:02}:{:02}", size / 3600, size / 60 % 60)
        }
    };
    Row {
        when: format!(
            "{week} {year}-{month:02}-{day:02} {hour:02}:{minute:02}{second} UTC{offset}"
        ),
        away: away(run.at - now),
        shift: match run.shift {
            Shift::None => None,
            Shift::Moved => Some("the clock skips this time, so it runs right after"),
            Shift::Skipped => Some("the clock skips this time, so it does not run"),
            Shift::First => Some("this time comes twice: the first"),
            Shift::Second => Some("this time comes twice: the second"),
            Shift::OnlyFirst => Some("this time comes twice, and it runs only the first time"),
            Shift::OnlySecond => Some("this time comes twice, and it runs only the second time"),
            Shift::Perhaps => Some("this time comes twice; whether it runs again is not known"),
        },
    }
}

/// How far a time is from now, in two units at most.
fn away(seconds: i64) -> String {
    let minutes = seconds.unsigned_abs() / 60;
    let (days, hours, rest) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    let text = match (days, hours) {
        (0, 0) if rest == 0 => return if seconds < 0 { "just now" } else { "now" }.into(),
        (0, 0) => format!("{rest} min"),
        (0, _) if rest == 0 => format!("{hours} h"),
        (0, _) => format!("{hours} h {rest} min"),
        (1, _) => format!("1 day {hours} h"),
        (2..=6, _) => format!("{days} days {hours} h"),
        (7..=730, _) => format!("{days} days"),
        _ => format!("{} years", days / 365),
    };
    let text = text.strip_suffix(" 0 h").unwrap_or(&text);
    if seconds < 0 {
        format!("{text} ago")
    } else {
        format!("in {text}")
    }
}

/// Seconds since 1970 of `2027-03-28` or `2027-03-28 01:00`.
fn instant(text: &str) -> Option<i64> {
    let (date, time) = text.split_once([' ', 'T']).unwrap_or((text, "00:00"));
    let number = |part: Option<&str>| -> Option<u32> {
        let part = part.filter(|p| !p.is_empty() && p.len() <= 4)?;
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let mut date = date.split('-');
    let mut time = time.trim().split(':');
    let at = Civil {
        year: number(date.next())
            .filter(|year| (1970..=2199).contains(year))?
            .into(),
        month: number(date.next()).filter(|month| (1..=12).contains(month))?,
        day: number(date.next()).filter(|day| (1..=31).contains(day))?,
        hour: number(time.next()).filter(|hour| *hour < 24)?,
        minute: number(time.next()).filter(|minute| *minute < 60)?,
        second: 0,
    };
    // February 30 would come back as a day of March.
    let whole = date.next().is_none() && time.next().is_none();
    (whole && cron::from_epoch(at.epoch()) == at).then(|| at.epoch())
}

/// In which zone the times are, and in which the schedule is meant.
pub fn zoned(dialect: Dialect, named: Option<&str>) -> String {
    let utc = |name: &str| matches!(name, "UTC" | "Etc/UTC" | "GMT" | "Etc/GMT" | "Z");
    match (dialect, named) {
        (Dialect::Azure, _) => "Times are in UTC, as Azure Pipelines takes them.".into(),
        (_, Some(name)) if utc(name) => "Times are in UTC, as the file says.".into(),
        (_, Some(name)) => {
            format!("Times are in UTC. The file says {name}, which Sorite cannot show yet.")
        }
        (Dialect::GitHub, None) => {
            "Times are in UTC, as GitHub takes them without a timezone.".into()
        }
        _ => format!("Times are in UTC. It is meant in {}.", dialect.zone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(text: &str, dialect: Dialect) -> CronModel {
        let now = instant("2027-01-01 18:00");
        CronModel {
            text: text.into(),
            dialect,
            now,
            ..CronModel::default()
        }
    }

    #[test]
    fn a_schedule_is_explained_with_its_runs() {
        let mut m = model("30 4 * * 1-5", Dialect::Crontab);
        let answer = m.answer().unwrap();
        assert_eq!(answer.explanation, "At 04:30, on Monday to Friday.");
        assert_eq!((answer.next.len(), answer.earlier.len()), (NEXT, EARLIER));
        assert_eq!(answer.next[0].when, "Mon 2027-01-04 04:30 UTC");
        assert_eq!(answer.next[0].away, "in 2 days 10 h");
        assert_eq!(answer.earlier[0].when, "Fri 2027-01-01 04:30 UTC");
        assert_eq!(answer.earlier[0].away, "13 h 30 min ago");
        // Nothing is worked out twice.
        assert!(Arc::ptr_eq(&answer, &m.answer().unwrap()));
        m.text = "30 4 * * 8".into();
        let answer = m.answer().unwrap();
        assert!(answer.problem.is_some() && answer.next.is_empty());
        m.text = " ".into();
        assert!(m.answer().is_none());
    }

    #[test]
    fn runs_are_listed_from_a_date() {
        let mut m = model("0 0 29 2 *", Dialect::Crontab);
        m.from = "2028-02-29".into();
        assert_eq!(m.answer().unwrap().next[0].when, "Tue 2028-02-29 00:00 UTC");
        for wrong in [
            "soon",
            "2027-02-30",
            "2027-13-01",
            "2027-01-01 25:00",
            "2027-01-01-01",
            "1-1-1",
        ] {
            m.from = wrong.into();
            assert!(m.start().is_err(), "{wrong}");
        }
        for right in ["2027-02-28", " 2027-02-28 23:59 ", "2027-02-28T01:00"] {
            m.from = right.into();
            assert!(m.start().is_ok(), "{right}");
        }
    }

    #[test]
    fn silence_has_a_reason() {
        let why = |text, dialect| model(text, dialect).answer().unwrap().silence.clone();
        assert_eq!(why("* * * * *", Dialect::Crontab), None);
        assert!(
            why("0 0 30 2 *", Dialect::Crontab)
                .unwrap()
                .starts_with("It does not run")
        );
        assert!(
            why("0 0 0 1 1 ? 2028", Dialect::Quartz)
                .unwrap()
                .starts_with("There are no more")
        );
        assert!(
            why("@reboot", Dialect::Crontab)
                .unwrap()
                .contains("when cron starts")
        );
    }

    #[test]
    fn distances_are_short() {
        let text = |minutes: i64| away(minutes * 60);
        assert_eq!(
            [0, 5, 60, 61, 1440, 1500, 2880, 11_520, 1_576_800].map(text),
            [
                "now",
                "in 5 min",
                "in 1 h",
                "in 1 h 1 min",
                "in 1 day",
                "in 1 day 1 h",
                "in 2 days",
                "in 8 days",
                "in 3 years"
            ]
        );
        assert_eq!(text(-90), "1 h 30 min ago");
    }

    #[test]
    fn the_zone_is_always_said() {
        assert!(zoned(Dialect::Azure, None).contains("as Azure"));
        assert!(zoned(Dialect::GitHub, None).contains("as GitHub"));
        assert!(zoned(Dialect::GitHub, Some("Europe/Berlin")).contains("cannot show yet"));
        assert!(zoned(Dialect::Quartz, Some("Etc/UTC")).contains("as the file says"));
        assert!(zoned(Dialect::Crontab, None).contains("computer that runs cron"));
    }
}
