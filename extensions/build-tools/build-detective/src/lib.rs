//! Build reports (`sorite.build-detective`, P4E-054). Each tool has its own
//! report; here they become one shape. Times are those that the tool
//! recorded. What a report does not hold is left out and named, never
//! worked out from something else.

pub mod cargo;
pub mod compare;
pub mod msbuild;

use std::collections::HashMap;

/// The most steps that are kept of one report.
pub const MAX_STEPS: usize = 400_000;
/// The most reasons, and the most errors and warnings, that are kept.
pub const MAX_LISTED: usize = 5_000;

/// The tool that wrote a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Cargo,
    MsBuild,
}

impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Tool::Cargo => "Cargo",
            Tool::MsBuild => "MSBuild",
        }
    }

    /// How the steps can be looked at, the most useful one first.
    pub fn levels(self) -> &'static [Level] {
        match self {
            Tool::Cargo => &[Level::Unit, Level::Package],
            Tool::MsBuild => &[Level::Project, Level::Target, Level::Task],
        }
    }
}

/// What a step is, and what steps are put together by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Level {
    /// One run of the compiler or of a build script (Cargo).
    Unit,
    /// All units of a package (Cargo).
    Package,
    Project,
    Target,
    Task,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Unit => "Units",
            Level::Package => "Packages",
            Level::Project => "Projects",
            Level::Target => "Targets",
            Level::Task => "Tasks",
        }
    }
}

/// One thing that the build did. Times are in seconds from its start.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Step {
    pub name: String,
    /// What tells it from others with its name: a crate's target, or the
    /// target framework of a project.
    pub detail: String,
    /// The project that it is a part of, as an index of [`Report::steps`].
    pub project: Option<u32>,
    pub start: f64,
    pub time: f64,
    /// Without what it only waited for: the other projects that it had
    /// built, and the steps inside it.
    pub own: f64,
    pub failed: bool,
    /// The file that defines it, as the tool wrote it.
    pub file: Option<String>,
    /// Until what others need of it was there (Cargo's metadata).
    pub useful: Option<f64>,
    /// The step whose end let this one start, and whether its first part was
    /// enough for that.
    pub after: Option<(u32, bool)>,
}

/// Why something was built again, as the tool recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    /// The unit or target.
    pub step: String,
    /// The project that the target is in, as an index of [`Report::steps`].
    pub project: Option<u32>,
    pub why: Why,
    /// The file that the reason names, as the tool wrote it.
    pub file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// An input is newer than what was made of it.
    Newer { output: Option<String> },
    /// What it makes was not there.
    Missing,
    /// Something that it needs was built again.
    Needs(String),
    /// It has no inputs to compare, so it runs in each build.
    Always,
    /// In the tool's own words.
    Said(String),
}

impl Why {
    /// A sentence without the file.
    pub fn text(&self) -> String {
        match self {
            Why::Newer { .. } => "a file changed".into(),
            Why::Missing => "what it makes was not there".into(),
            Why::Needs(what) => format!("{what} was built again"),
            Why::Always => "it names no input files, so it runs each time".into(),
            Why::Said(text) => text.clone(),
        }
    }
}

/// An error or a warning of the build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub error: bool,
    pub code: String,
    pub text: String,
    pub file: Option<String>,
    /// From 1; 0 when none is known.
    pub line: u32,
}

/// What a report says.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub tool: Tool,
    /// What was built.
    pub title: String,
    /// What makes two builds the same kind of build: the profile, the
    /// compiler. A name and its value.
    pub kind: Vec<(&'static str, String)>,
    /// When it began, as the tool wrote it.
    pub began: Option<String>,
    /// From start to end.
    pub wall: f64,
    /// The time of all steps together.
    pub work: f64,
    /// The most steps that ran at one time.
    pub most: usize,
    /// How many the tool allowed at one time.
    pub allowed: Option<usize>,
    pub ok: Option<bool>,
    /// What did not have to run: units or targets.
    pub fresh: Option<usize>,
    /// What ran, of the same kind.
    pub ran: usize,
    pub steps: Vec<Step>,
    /// The level of each step.
    pub levels: Vec<Level>,
    /// The steps that one after the other set the end of the build, from the
    /// first to the last. `None` when the report does not say what waited
    /// for what.
    pub chain: Option<Vec<u32>>,
    /// `None` when the report does not hold reasons.
    pub reasons: Option<Vec<Reason>>,
    pub findings: Vec<Finding>,
    /// What is missing, in sentences.
    pub notes: Vec<String>,
}

/// Steps with one name, put together.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub name: String,
    pub detail: String,
    pub count: usize,
    /// The time of all of them, without what they only waited for.
    pub own: f64,
    /// The longest of them, as an index of [`Report::steps`].
    pub longest: u32,
    pub failed: bool,
}

impl Report {
    /// The steps of `level` put together by name, the most expensive first.
    pub fn rows(&self, level: Level) -> Vec<Row> {
        let mut at: HashMap<(&str, &str), usize> = HashMap::new();
        let mut rows: Vec<Row> = Vec::new();
        let of = match level {
            Level::Package => Level::Unit,
            other => other,
        };
        for (i, step) in (0_u32..).zip(&self.steps) {
            if self.levels[i as usize] != of {
                continue;
            }
            let detail = match level {
                Level::Unit | Level::Project => step.detail.as_str(),
                _ => "",
            };
            let row = *at.entry((&step.name, detail)).or_insert_with(|| {
                rows.push(Row {
                    name: step.name.clone(),
                    detail: detail.to_owned(),
                    count: 0,
                    own: 0.0,
                    longest: i,
                    failed: false,
                });
                rows.len() - 1
            });
            let row = &mut rows[row];
            row.count += 1;
            row.own += step.own;
            row.failed |= step.failed;
            if step.own > self.steps[row.longest as usize].own {
                row.longest = i;
            }
        }
        rows.sort_by(|a, b| b.own.total_cmp(&a.own).then_with(|| a.name.cmp(&b.name)));
        rows
    }

    /// The steps that `row` of `level` stands for, the longest first.
    pub fn members(&self, level: Level, row: &Row) -> Vec<u32> {
        let of = match level {
            Level::Package => Level::Unit,
            other => other,
        };
        let same_detail = matches!(level, Level::Unit | Level::Project);
        let mut all: Vec<u32> = (0_u32..)
            .zip(&self.steps)
            .filter(|(i, s)| {
                self.levels[*i as usize] == of
                    && s.name == row.name
                    && (!same_detail || s.detail == row.detail)
            })
            .map(|(i, _)| i)
            .collect();
        all.sort_by(|a, b| {
            let own = |i: &u32| self.steps[*i as usize].own;
            own(b).total_cmp(&own(a))
        });
        all
    }

    /// How long a step could have started before it did: it waited for a
    /// free place, not for another step.
    pub fn waited(&self, step: u32) -> Option<f64> {
        let step = &self.steps[step as usize];
        let (before, first_part) = step.after?;
        let before = &self.steps[before as usize];
        let ready = match before.useful.filter(|_| first_part) {
            Some(useful) => before.start + useful,
            None => before.start + before.time,
        };
        Some((step.start - ready).max(0.0))
    }
}

/// The most spans that overlap at one moment.
pub(crate) fn most_at_once(spans: impl Iterator<Item = (f64, f64)>) -> usize {
    let mut edges: Vec<(f64, i32)> = spans
        .filter(|(start, end)| end > start)
        .flat_map(|(start, end)| [(start, 1), (end, -1)])
        .collect();
    // An end before a start at the same moment: they do not overlap.
    edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let (mut now, mut most) = (0_i32, 0_i32);
    for (_, by) in edges {
        now += by;
        most = most.max(now);
    }
    usize::try_from(most).unwrap_or(0)
}

/// How much of a span the others cover. Overlaps count once.
pub(crate) fn covered(start: f64, end: f64, others: &mut [(f64, f64)]) -> f64 {
    others.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut sum, mut until) = (0.0, start);
    for (from, to) in others {
        let from = from.max(until);
        let to = to.min(end);
        if to > from {
            sum += to - from;
            until = to;
        }
    }
    sum
}

/// The name of a file, in the spelling of whichever system built it.
pub fn short_name(file: &str) -> &str {
    file.rsplit(['/', '\\']).next().unwrap_or(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_that_is_covered_twice_counts_once() {
        let mut others = [(4.0, 6.0), (1.0, 3.0), (2.0, 5.0), (9.0, 12.0)];
        assert!((covered(0.0, 10.0, &mut others) - 6.0).abs() < 1e-9);
        assert_eq!(covered(0.0, 1.0, &mut []), 0.0);
    }

    #[test]
    fn what_ends_when_another_starts_did_not_run_with_it() {
        assert_eq!(
            most_at_once([(0.0, 1.0), (1.0, 2.0), (1.5, 3.0), (2.0, 2.0)].into_iter()),
            2
        );
        assert_eq!(most_at_once(std::iter::empty()), 0);
    }
}
