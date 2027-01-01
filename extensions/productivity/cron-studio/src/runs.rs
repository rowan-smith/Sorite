//! When a schedule runs, in a time zone that is given. The clocks of a
//! zone change at some instants; between two of them the offset stays. In
//! each such segment the runs are those of a plain clock, and at its edges
//! the scheduler's own rule for clock changes applies.

use crate::civil::{Civil, from_epoch};
use crate::field::Fields;
use crate::parse::{Dialect, Kind, Schedule};

/// Most runs that one question lists.
pub const MAX_RUNS: usize = 50;
/// Nothing is looked for further away than this.
pub const HORIZON_YEARS: i64 = 50;
const HORIZON: i64 = HORIZON_YEARS * 366 * crate::civil::DAY;

/// A time in which a zone's offset stays the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// First instant, in seconds since 1970 in UTC; `None`: no change before.
    pub start: Option<i64>,
    /// First instant after it.
    pub end: Option<i64>,
    /// Seconds that the zone's clock is ahead of UTC.
    pub offset: i32,
}

/// A time zone.
pub trait Zone {
    /// The segment that holds an instant.
    fn segment(&self, at: i64) -> Segment;
}

/// A zone whose clock never changes, by its offset in seconds. `Fixed(0)`
/// is UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fixed(pub i32);

impl Zone for Fixed {
    fn segment(&self, _at: i64) -> Segment {
        Segment {
            start: None,
            end: None,
            offset: self.0,
        }
    }
}

/// What a change of the clock did to a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    None,
    /// The planned time does not exist; it runs when the clock has moved.
    Moved,
    /// The planned time does not exist; there is no run. One entry stands
    /// for all that one change leaves out.
    Skipped,
    /// The time comes twice, and it runs both times.
    First,
    Second,
    /// The time comes twice, and it runs only then.
    OnlyFirst,
    OnlySecond,
    /// The time comes twice, and whether it runs the second time is not
    /// documented.
    Perhaps,
}

/// One run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    /// Seconds since 1970 in UTC.
    pub at: i64,
    /// Date and time as the schedule means it.
    pub planned: Civil,
    /// Offset of the zone at that instant, in seconds.
    pub offset: i32,
    pub shift: Shift,
}

/// The answer to one question.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Runs {
    /// In the order that they were asked for. [`Shift::Skipped`] entries
    /// are not counted as runs.
    pub runs: Vec<Run>,
    /// Nothing more was found as far as it looks.
    pub ended: bool,
    /// Why no times can be given for this schedule.
    pub untimed: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gap {
    Skip,
    Each,
    Once,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fold {
    Both,
    First,
    Last,
    Unknown,
}

/// What a scheduler does when the clocks change. Measured with Quartz 2.5.1
/// and robfig/cron 3.0.1; documented for cronie and GitHub.
fn rule(dialect: Dialect, fields: &Fields) -> (Gap, Fold) {
    match dialect {
        Dialect::Crontab if fields.minutes.star || fields.hours.star => (Gap::Skip, Fold::Both),
        Dialect::Crontab => (Gap::Each, Fold::First),
        Dialect::GitHub => (Gap::Once, Fold::Unknown),
        Dialect::Quartz => (Gap::Skip, Fold::Last),
        Dialect::Kubernetes | Dialect::Azure | Dialect::Posix => (Gap::Skip, Fold::Both),
    }
}

struct Walk<'a> {
    fields: &'a Fields,
    zone: &'a dyn Zone,
    gap: Gap,
    fold: Fold,
}

impl Walk<'_> {
    /// The runs that the change at the start of a segment moves or drops.
    fn edge(&self, segment: Segment) -> Vec<Run> {
        let Some(start) = segment.start else {
            return Vec::new();
        };
        let before = self.zone.segment(start - 1).offset;
        if before >= segment.offset {
            return Vec::new();
        }
        let end = start + i64::from(segment.offset);
        let mut from = start + i64::from(before);
        let mut runs = Vec::new();
        while let Some(planned) = self.fields.next(from, end) {
            let shift = if self.gap == Gap::Skip {
                Shift::Skipped
            } else {
                Shift::Moved
            };
            runs.push(Run {
                at: start,
                planned: from_epoch(planned),
                offset: segment.offset,
                shift,
            });
            if self.gap != Gap::Each || runs.len() == MAX_RUNS {
                break;
            }
            from = planned + 1;
        }
        // It runs at that moment anyway.
        if self.gap == Gap::Once && self.fields.next(end, end + 1).is_some() {
            runs.clear();
        }
        runs
    }

    /// The parts of a segment in which local times come twice: until when
    /// they are repeats, and from when on they come again.
    fn twice(&self, segment: Segment) -> (i64, i64) {
        let offset = i64::from(segment.offset);
        let repeats = segment.start.map_or(i64::MIN, |start| {
            start + i64::from(self.zone.segment(start - 1).offset).max(offset)
        });
        let again = segment.end.map_or(i64::MAX, |end| {
            end + i64::from(self.zone.segment(end).offset).min(offset)
        });
        (repeats, again)
    }

    fn shift(&self, local: i64, (repeats, again): (i64, i64)) -> Option<Shift> {
        match (local < repeats, local >= again, self.fold) {
            (false, false, _) => Some(Shift::None),
            (true, _, Fold::First) | (_, true, Fold::Last) => None,
            (true, _, Fold::Both) => Some(Shift::Second),
            (true, _, Fold::Last) => Some(Shift::OnlySecond),
            (true, _, Fold::Unknown) => Some(Shift::Perhaps),
            (_, true, Fold::Both | Fold::Unknown) => Some(Shift::First),
            (_, true, Fold::First) => Some(Shift::OnlyFirst),
        }
    }

    fn next(&self, after: i64, count: usize) -> Runs {
        let limit = after.saturating_add(HORIZON);
        let mut found = Runs::default();
        let mut from = after.saturating_add(1);
        while from < limit {
            let segment = self.zone.segment(from);
            let offset = i64::from(segment.offset);
            if segment.start == Some(from) {
                found.runs.extend(self.edge(segment));
            }
            let end = segment.end.unwrap_or(limit).min(limit);
            let twice = self.twice(segment);
            let mut local = from + offset;
            while count_of(&found.runs) < count
                && let Some(at) = self.fields.next(local, end + offset)
            {
                local = at + 1;
                if let Some(shift) = self.shift(at, twice) {
                    found.runs.push(run(at, segment.offset, shift));
                } else if at < twice.0 {
                    local = twice.0;
                } else {
                    break;
                }
            }
            if count_of(&found.runs) >= count {
                cut(&mut found.runs, count);
                return found;
            }
            from = end;
        }
        found.ended = true;
        found
    }

    fn previous(&self, before: i64, count: usize) -> Runs {
        let limit = before.saturating_sub(HORIZON);
        let mut found = Runs::default();
        let mut to = before;
        while to > limit {
            let segment = self.zone.segment(to - 1);
            let offset = i64::from(segment.offset);
            let start = segment.start.unwrap_or(limit).max(limit);
            let twice = self.twice(segment);
            let mut local = to + offset;
            while count_of(&found.runs) < count
                && let Some(at) = self.fields.previous(local, start + offset)
            {
                local = at;
                if let Some(shift) = self.shift(at, twice) {
                    found.runs.push(run(at, segment.offset, shift));
                } else if at >= twice.1 {
                    local = twice.1;
                } else {
                    break;
                }
            }
            if count_of(&found.runs) < count && segment.start == Some(start) {
                found.runs.extend(self.edge(segment).into_iter().rev());
            }
            if count_of(&found.runs) >= count {
                cut(&mut found.runs, count);
                return found;
            }
            to = start;
        }
        found.ended = true;
        found
    }
}

fn run(local: i64, offset: i32, shift: Shift) -> Run {
    Run {
        at: local - i64::from(offset),
        planned: from_epoch(local),
        offset,
        shift,
    }
}

fn count_of(runs: &[Run]) -> usize {
    runs.iter()
        .filter(|run| run.shift != Shift::Skipped)
        .count()
}

fn cut(runs: &mut Vec<Run>, count: usize) {
    while count_of(runs) > count {
        runs.pop();
    }
}

impl Schedule {
    fn walk<'a>(&'a self, zone: &'a dyn Zone) -> Result<Walk<'a>, &'static str> {
        match &self.kind {
            Kind::Fields(fields) => {
                let (gap, fold) = rule(self.dialect, fields);
                let zone = if self.dialect == Dialect::Azure {
                    &Fixed(0)
                } else {
                    zone
                };
                Ok(Walk {
                    fields,
                    zone,
                    gap,
                    fold,
                })
            }
            Kind::Every(_) => {
                Err("It counts from when the scheduler last looked, so no times can be given.")
            }
            Kind::Start => Err("It runs when cron starts, so no times can be given."),
        }
    }

    /// The next `count` runs after an instant, at most [`MAX_RUNS`].
    #[must_use]
    pub fn next(&self, after: i64, zone: &dyn Zone, count: usize) -> Runs {
        match self.walk(zone) {
            Ok(walk) => walk.next(after, count.clamp(1, MAX_RUNS)),
            Err(why) => Runs {
                untimed: Some(why),
                ..Runs::default()
            },
        }
    }

    /// The last `count` times before an instant that it was due, the
    /// latest first. Whether it did run is not known here.
    #[must_use]
    pub fn previous(&self, before: i64, zone: &dyn Zone, count: usize) -> Runs {
        match self.walk(zone) {
            Ok(walk) => walk.previous(before, count.clamp(1, MAX_RUNS)),
            Err(why) => Runs {
                untimed: Some(why),
                ..Runs::default()
            },
        }
    }
}
