//! What the Build Detective window shows (P4E-054): what a build spent its
//! time on, what set its end, why something was built again, and what
//! changed since another build.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::SystemTime;

use ide_core::build_reports::tools::compare::{Comparison, compare};
use ide_core::build_reports::tools::{Level, Reason, Report, Tool, Why, short_name};
use ide_core::build_reports::{From, Kept};

/// Rows under one heading. What is left out is one row with its number.
pub const MAX_ROWS: usize = 200;
/// Differences below this are not shown: no tool measures closer.
const LEAST_CHANGE: f64 = 0.01;

pub const CHAIN: &str = "What Set the End";
pub const LONG: &str = "What Took Long";
pub const CHANGED: &str = "What Changed";
pub const WHY: &str = "Why It Was Built Again";
pub const EACH_TIME: &str = "Runs in Every Build";
pub const FOUND: &str = "Errors and Warnings";

/// A file that a row stands for, as the tool wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub file: String,
    /// The file whose folder it can be relative to.
    pub near: Option<String>,
    /// From 1; 0 when none is known.
    pub line: u32,
}

/// A row of the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// What it is, for whether it is open or chosen.
    pub key: String,
    pub level: usize,
    pub text: String,
    /// A time, or a difference.
    pub time: String,
    pub more: String,
    /// How much of the longest it is, for a bar: 0 to 1.
    pub share: Option<f32>,
    /// It takes longer than before, or less long.
    pub longer: Option<bool>,
    pub failed: bool,
    pub expanded: Option<bool>,
    pub place: Option<Place>,
    /// The whole path of a file that the row names, as the tool wrote it.
    pub path: Option<String>,
}

impl Row {
    /// The whole row in words.
    pub fn said(&self) -> String {
        let failed = if self.failed { "failed" } else { "" };
        let parts = [self.text.as_str(), &self.time, &self.more, failed];
        let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(", ")
    }

    fn new(key: String, level: usize, text: String) -> Self {
        Self {
            key,
            level,
            text,
            time: String::new(),
            more: String::new(),
            share: None,
            longer: None,
            failed: false,
            expanded: None,
            place: None,
            path: None,
        }
    }
}

/// Whether a file's name is one that the tools give their reports.
pub fn is_named_like_one(name: &str) -> bool {
    let name = name.to_lowercase();
    name.ends_with(".binlog") || (name.starts_with("cargo-timing") && name.ends_with(".html"))
}

/// Seconds for a person: `0.35 s`, `12.4 s`, `3 min 05 s`.
pub fn time_text(seconds: f64) -> String {
    let seconds = seconds.max(0.0);
    if seconds < 0.0995 {
        format!("{:.0} ms", seconds * 1e3)
    } else if seconds < 9.995 {
        format!("{seconds:.2} s")
    } else if seconds < 59.95 {
        format!("{seconds:.1} s")
    } else {
        let whole = seconds.round();
        format!("{:.0} min {:02.0} s", (whole / 60.0).floor(), whole % 60.0)
    }
}

/// How long the build took, how much was done and how much at once.
pub fn summary(report: &Report) -> String {
    let how = match report.ok {
        Some(false) => "Failed after",
        _ => "Took",
    };
    let mut text = format!("{how} {}", time_text(report.wall));
    text.push_str(&format!(", with {} of work", time_text(report.work)));
    if report.most > 1 {
        text.push_str(&format!(", up to {} at once", report.most));
    }
    text + "."
}

/// What had to run, and what not.
pub fn freshness(report: &Report) -> Option<String> {
    let things = match report.tool {
        Tool::Cargo => ("unit", "units"),
        Tool::MsBuild => ("target", "targets"),
    };
    let count = |n: usize| format!("{n} {}", if n == 1 { things.0 } else { things.1 });
    let fresh = report.fresh?;
    Some(match (report.ran, fresh) {
        (0, _) => "Nothing had to be built.".into(),
        (ran, 0) => format!("{} ran. None was left out as up to date.", count(ran)),
        (ran, fresh) => format!("{} ran, and {fresh} were up to date.", count(ran)),
    })
}

/// The profile, the compiler and so on, in one line.
pub fn kind(report: &Report) -> String {
    let all = report.kind.iter().map(|(name, value)| match *name {
        "Compiler" => value.split(" (").next().unwrap_or(value).to_owned(),
        "MSBuild" => format!("MSBuild {value}"),
        _ => value.clone(),
    });
    all.collect::<Vec<_>>().join(", ")
}

/// A report in a list of them.
pub fn name(kept: &Kept, now: SystemTime) -> String {
    let what = match &kept.from {
        From::File(path) => {
            let name = path.file_name().unwrap_or(path.as_os_str());
            name.to_string_lossy().into_owned()
        }
        From::Build(label) => label.clone(),
    };
    let revision = kept.revision.as_deref().map(|r| {
        let short: String = r.chars().take(8).collect();
        format!(" at {short}")
    });
    let revision = revision.unwrap_or_default();
    let seconds = |t: SystemTime| {
        let since = t.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        i64::try_from(since.as_secs()).ok()
    };
    match (kept.at.and_then(seconds), seconds(now)) {
        (Some(at), Some(now)) => {
            let when = super::vcs_history::format_time(at, now);
            format!("{what}{revision}, {when}")
        }
        _ => format!("{what}{revision}"),
    }
}

type Of = (u64, Option<u64>, Option<Level>, String, u64);

/// State of the window.
#[derive(Debug, Default)]
pub struct BuildReportsModel {
    pub filter: String,
    /// What the steps are put together by. `None`: the first of the tool.
    pub by: Option<Level>,
    /// The report that is shown. `None`: the last one.
    pub shown: Option<u64>,
    /// What it is compared with.
    pub with: Option<u64>,
    chosen: Option<String>,
    opened: BTreeSet<String>,
    closed: BTreeSet<String>,
    turns: u64,
    rows: Vec<Row>,
    rows_of: Option<Of>,
    /// What makes the two builds unlike, or why they are not compared.
    unlike: Vec<String>,
}

impl BuildReportsModel {
    /// The report to show, and the one to compare it with.
    pub fn pick<'a>(
        &mut self,
        all: &'a [Arc<Kept>],
    ) -> Option<(&'a Arc<Kept>, Option<&'a Arc<Kept>>)> {
        let find = |id: Option<u64>| all.iter().find(|k| Some(k.id) == id);
        let shown = match find(self.shown) {
            Some(shown) => shown,
            None => {
                self.shown = None;
                all.first()?
            }
        };
        let with = find(self.with).filter(|w| w.id != shown.id);
        if with.is_none() {
            self.with = None;
        }
        Some((shown, with))
    }

    /// What the steps are put together by.
    pub fn level(&self, report: &Report) -> Level {
        let all = report.tool.levels();
        self.by.filter(|by| all.contains(by)).unwrap_or(all[0])
    }

    /// Bring the rows up to date. Nothing is done while nothing changed.
    pub fn view(&mut self, shown: &Kept, with: Option<&Kept>) {
        let of = (
            shown.id,
            with.map(|w| w.id),
            self.by,
            self.filter.clone(),
            self.turns,
        );
        if self.rows_of.as_ref() == Some(&of) {
            return;
        }
        self.rows = self.rows_for(&shown.report, with.map(|w| &w.report));
        self.rows_of = Some(of);
    }

    /// Let the rows go: no report is there.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn unlike(&self) -> &[String] {
        &self.unlike
    }

    pub fn is_chosen(&self, row: &Row) -> bool {
        self.chosen.as_ref() == Some(&row.key)
    }

    pub fn choose(&mut self, row: &Row) {
        self.chosen = Some(row.key.clone());
    }

    /// Open a row or close it.
    pub fn toggle(&mut self, row: &Row) {
        let Some(expanded) = row.expanded else {
            return;
        };
        let (from, to) = match expanded {
            true => (&mut self.opened, &mut self.closed),
            false => (&mut self.closed, &mut self.opened),
        };
        from.remove(&row.key);
        to.insert(row.key.clone());
        self.turns += 1;
    }

    /// Choose the row after or before the chosen one.
    pub fn step(&mut self, by: isize) {
        let at = self.rows.iter().position(|r| self.is_chosen(r));
        let last = self.rows.len().saturating_sub(1);
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        self.chosen = self.rows.get(to).map(|r| r.key.clone());
    }

    /// Choose the row that the chosen one is under.
    pub fn up(&mut self) {
        let Some(at) = self.rows.iter().position(|r| self.is_chosen(r)) else {
            return;
        };
        let level = self.rows[at].level;
        let over = self.rows[..at].iter().rev().find(|r| r.level < level);
        if let Some(over) = over {
            self.chosen = Some(over.key.clone());
        }
    }

    fn is_open(&self, key: &str, otherwise: bool) -> bool {
        self.opened.contains(key) || (otherwise && !self.closed.contains(key))
    }

    /// A heading with its rows, of which the first ones are shown.
    fn group(&self, out: &mut Vec<Row>, text: &str, open: bool, more: String, rows: Vec<Row>) {
        let expanded = self.is_open(text, open);
        let mut heading = Row::new(text.to_owned(), 1, text.to_owned());
        heading.more = more;
        heading.expanded = Some(expanded);
        out.push(heading);
        if !expanded {
            return;
        }
        let top = rows.iter().filter(|r| r.level == 2).count();
        let mut seen = 0;
        for row in rows {
            seen += usize::from(row.level == 2);
            if seen > MAX_ROWS {
                break;
            }
            out.push(row);
        }
        if top > MAX_ROWS {
            let text = format!("{} more", top - MAX_ROWS);
            out.push(Row::new(format!("{}:more", out.len()), 2, text));
        }
    }

    fn rows_for(&mut self, report: &Report, with: Option<&Report>) -> Vec<Row> {
        let level = self.level(report);
        let filter = self.filter.trim().to_lowercase();
        let fits = |parts: &[&str]| {
            filter.is_empty() || parts.iter().any(|p| p.to_lowercase().contains(&filter))
        };
        let mut out = Vec::new();
        self.unlike.clear();
        let mut compared = false;
        match with.map(|old| compare(old, report, level)) {
            Some(Ok(comparison)) => {
                let rows = changes(&comparison, &fits);
                let more = match rows.len() {
                    0 => "nothing that can be measured".to_owned(),
                    n => n.to_string(),
                };
                self.unlike = comparison.unlike;
                compared = true;
                self.group(&mut out, CHANGED, true, more, rows);
            }
            Some(Err(why)) => self.unlike.push(why),
            None => {}
        }
        if let Some(chain) = &report.chain {
            let rows = chain_rows(report, chain, &fits);
            self.group(&mut out, CHAIN, !compared, rows.len().to_string(), rows);
        }
        let rows = self.long(report, level, &fits);
        let count = rows.iter().filter(|r| r.level == 2).count().to_string();
        self.group(&mut out, LONG, !compared, count, rows);
        if let Some(reasons) = &report.reasons {
            let (each, why): (Vec<&Reason>, Vec<&Reason>) =
                reasons.iter().partition(|r| r.why == Why::Always);
            for (name, open, all) in [(WHY, true, why), (EACH_TIME, false, each)] {
                let rows = reason_rows(report, name, &all, &fits);
                if name == WHY || !rows.is_empty() {
                    let more = match all.len() {
                        0 => "no reason was recorded".into(),
                        _ => rows.len().to_string(),
                    };
                    self.group(&mut out, name, open, more, rows);
                }
            }
        }
        let failed = report.ok == Some(false);
        let before = out.len();
        if !report.findings.is_empty() {
            let rows: Vec<Row> = (report.findings.iter().enumerate())
                .filter(|(_, f)| fits(&[&f.text, &f.code, f.file.as_deref().unwrap_or("")]))
                .map(|(i, f)| {
                    let mut row = Row::new(format!("found:{i}"), 2, f.text.clone());
                    row.time = match (f.error, f.code.is_empty()) {
                        (true, true) => "error".into(),
                        (false, true) => "warning".into(),
                        (true, false) => format!("error {}", f.code),
                        (false, false) => format!("warning {}", f.code),
                    };
                    row.failed = f.error;
                    if let Some(file) = &f.file {
                        let name = short_name(file);
                        row.more = match f.line {
                            0 => name.to_owned(),
                            line => format!("{name}:{line}"),
                        };
                        row.path = Some(file.clone());
                        row.place = Some(Place {
                            file: file.clone(),
                            near: None,
                            line: f.line,
                        });
                    }
                    row
                })
                .collect();
            self.group(&mut out, FOUND, failed, rows.len().to_string(), rows);
            // What a person looks for first when it failed.
            if failed {
                out.rotate_left(before);
            }
        }
        out
    }

    fn long(&self, report: &Report, level: Level, fits: &dyn Fn(&[&str]) -> bool) -> Vec<Row> {
        let mut out = Vec::new();
        let rows = report.rows(level);
        let most = rows.first().map_or(0.0, |r| r.own);
        for row in rows.iter().filter(|r| fits(&[&r.name, &r.detail])) {
            let key = format!("long:{level:?}:{}:{}", row.name, row.detail);
            let longest = &report.steps[row.longest as usize];
            let mut shown = Row::new(key.clone(), 2, row.name.clone());
            shown.time = time_text(row.own);
            shown.more = row.detail.clone();
            if row.count > 1 {
                let times = format!("{} times", row.count);
                shown.more = match shown.more.is_empty() {
                    true => times,
                    false => format!("{}, {times}", shown.more),
                };
            }
            shown.share = (most > 0.0).then(|| share(row.own, most));
            shown.failed = row.failed;
            shown.place = place_of(longest);
            let open = (row.count > 1).then(|| self.is_open(&key, false));
            shown.expanded = open;
            out.push(shown);
            if open != Some(true) {
                continue;
            }
            for at in report.members(level, row).into_iter().take(MAX_ROWS) {
                let step = &report.steps[at as usize];
                let project = step.project.map(|p| &report.steps[p as usize]);
                let text = match project {
                    Some(project) => project.name.clone(),
                    None if step.detail.is_empty() => format!("at {}", time_text(step.start)),
                    None => step.detail.clone(),
                };
                let mut member = Row::new(format!("{key}:{at}"), 3, text);
                member.time = time_text(step.own);
                member.more = match project.map(|p| p.detail.as_str()) {
                    Some(detail) if !detail.is_empty() => {
                        format!("{detail}, at {}", time_text(step.start))
                    }
                    _ => format!("at {}", time_text(step.start)),
                };
                member.share = (most > 0.0).then(|| share(step.own, most));
                member.failed = step.failed;
                member.place = place_of(step);
                out.push(member);
            }
        }
        out
    }
}

#[allow(clippy::cast_possible_truncation)]
fn share(of: f64, most: f64) -> f32 {
    (of / most).clamp(0.0, 1.0) as f32
}

fn place_of(step: &ide_core::build_reports::tools::Step) -> Option<Place> {
    step.file.clone().map(|file| Place {
        file,
        near: None,
        line: 0,
    })
}

fn chain_rows(report: &Report, chain: &[u32], fits: &dyn Fn(&[&str]) -> bool) -> Vec<Row> {
    let steps = chain.iter().map(|at| (*at, &report.steps[*at as usize]));
    let most = steps.clone().map(|(_, s)| s.time).fold(0.0, f64::max);
    let mut out = Vec::new();
    for (at, step) in steps.filter(|(_, s)| fits(&[&s.name, &s.detail])) {
        let mut row = Row::new(format!("chain:{at}"), 2, step.name.clone());
        row.time = time_text(step.time);
        row.more = step.detail.clone();
        // Less is how the tool starts a program, and no free place.
        let waited = report.waited(at).filter(|w| *w >= 0.05);
        if let Some(waited) = waited {
            row.more += &format!(", waited {} for a free place", time_text(waited));
        }
        let next = chain.iter().skip_while(|a| **a != at).nth(1);
        let enough = next.and_then(|n| report.steps[*n as usize].after);
        if let Some(useful) = step.useful.filter(|_| matches!(enough, Some((_, true)))) {
            row.more += &format!(", needed for {}", time_text(useful));
        }
        row.share = (most > 0.0).then(|| share(step.time, most));
        out.push(row);
    }
    out
}

fn reason_rows(
    report: &Report,
    group: &str,
    reasons: &[&Reason],
    fits: &dyn Fn(&[&str]) -> bool,
) -> Vec<Row> {
    let mut out = Vec::new();
    for (i, reason) in reasons.iter().enumerate() {
        let project = reason.project.map(|p| &report.steps[p as usize]);
        let file = reason.file.as_deref().unwrap_or("");
        let short = short_name(file);
        // The name of the file first: it is what a person looks for.
        let why = match &reason.why {
            Why::Newer { .. } if !short.is_empty() => format!("{short} changed"),
            Why::Missing if !short.is_empty() => format!("{short} was not there"),
            other => other.text(),
        };
        let of = project.map_or("", |p| &p.name);
        if !fits(&[&reason.step, &why, file, of]) {
            continue;
        }
        let mut row = Row::new(format!("{group}:{i}"), 2, reason.step.clone());
        row.more = match of.is_empty() {
            true => why,
            false => format!("{why}, {of}"),
        };
        row.path = (!file.is_empty()).then(|| file.to_owned());
        // A file that is missing cannot be opened.
        if reason.why != Why::Missing && !file.is_empty() {
            row.place = Some(Place {
                file: file.to_owned(),
                near: project.and_then(|p| p.file.clone()),
                line: 0,
            });
        }
        out.push(row);
    }
    out
}

fn changes(comparison: &Comparison, fits: &dyn Fn(&[&str]) -> bool) -> Vec<Row> {
    let rows = (comparison.rows.iter())
        .filter(|c| c.by().abs() >= LEAST_CHANGE && fits(&[&c.name, &c.detail]));
    let most = rows.clone().map(|c| c.by().abs()).fold(0.0, f64::max);
    rows.map(|c| {
        let mut row = Row::new(
            format!("changed:{}:{}", c.name, c.detail),
            2,
            c.name.clone(),
        );
        let sign = if c.by() > 0.0 { '+' } else { '−' };
        row.time = format!("{sign}{}", time_text(c.by().abs()));
        let how = match (c.old, c.new) {
            (Some(old), Some(new)) => format!("{} before, {} now", time_text(old), time_text(new)),
            (None, _) => "did not run before".into(),
            (_, None) => "did not run now".into(),
        };
        row.more = match c.detail.is_empty() {
            true => how,
            false => format!("{}, {how}", c.detail),
        };
        row.share = Some(share(c.by().abs(), most));
        row.longer = Some(c.by() > 0.0);
        row
    })
    .collect()
}
