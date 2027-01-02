//! What the Code Health window shows (P4E-004): four figures, each with
//! where it is from, and under them the files that deserve attention, the
//! functions with many decisions, or the code that is there more than once.
//! And the same as a text to pass on.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use ide_core::Ide;
use ide_core::code_health::{Health, History, Hot, MAX_REVISIONS, Reason, hot_files};
use ide_core::coverage::CoverageRun;
use ide_core::unused_code::ScanState;

use super::vcs_history::day;

/// Lines of the list. What is left out is one line.
pub const MAX_LINES: usize = 5_000;

/// The lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum List {
    #[default]
    Files,
    Functions,
    Copies,
}

/// What a figure leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Go {
    List(List),
    /// The tests, with their coverage.
    Coverage,
    /// Look for declarations that nothing uses.
    LookForUnused,
    /// Those that were found, among the problems.
    Unused,
}

/// One figure with its name, and where it is from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Figure<G = Go> {
    pub name: &'static str,
    /// A number, or that there is none.
    pub value: String,
    pub from: String,
    pub go: G,
}

/// A line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub key: String,
    pub level: usize,
    pub name: String,
    pub more: String,
    pub whole: String,
    /// Open or closed, when there is more under it.
    pub expanded: Option<bool>,
    /// A file, and its one-based line.
    pub go: Option<(PathBuf, u32)>,
}

impl Line {
    pub(super) fn new(key: String, level: usize, name: String, more: String) -> Self {
        Self {
            key,
            level,
            whole: name.clone(),
            name,
            more,
            expanded: None,
            go: None,
        }
    }

    pub fn said(&self) -> String {
        match self.more.is_empty() {
            true => self.whole.clone(),
            false => format!("{}, {}", self.whole, self.more),
        }
    }
}

/// What the lists are made of.
type Of = (u64, Option<(u64, usize, usize)>, List, String, u64);

/// State of the window.
#[derive(Debug, Default)]
pub struct CodeHealthModel {
    pub list: List,
    /// Part of a path.
    pub filter: String,
    open: BTreeSet<String>,
    turns: u64,
    of: Option<Of>,
    hot: Vec<Hot>,
    lines: Vec<Line>,
}

/// A number with a space between its thousands: `12 345`.
pub(super) fn number(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(d);
    }
    out
}

pub(super) fn many(n: usize, one: &str, more: &str) -> String {
    format!("{} {}", number(n), if n == 1 { one } else { more })
}

/// A whole percentage that is 0 or 100 only when it is exactly that.
pub(super) fn percent(part: u64, whole: u64) -> String {
    if whole == 0 {
        return "no lines".into();
    }
    let n = (part * 100 + whole / 2) / whole;
    let n = match part {
        0 => 0,
        p if p == whole => 100,
        _ => n.clamp(1, 99),
    };
    format!("{n} %")
}

fn lines(n: u32) -> String {
    many(n as usize, "line", "lines")
}

/// The path from its open folder on. With several folders, with its name.
fn short(health: &Health, file: usize) -> String {
    let f = &health.files[file];
    let root = &health.roots[f.root].path;
    let within = f.path.strip_prefix(root).unwrap_or(&f.path);
    let parts = within.components().map(|c| c.as_os_str().to_string_lossy());
    let within = parts.collect::<Vec<_>>().join("/");
    match root.file_name() {
        Some(name) if health.roots.len() > 1 => format!("{}/{within}", name.to_string_lossy()),
        _ => within,
    }
}

/// A reason in a few words.
fn words(reason: &Reason) -> String {
    match reason {
        Reason::Complex { .. } => "many decisions".into(),
        Reason::Coverage { .. } => "little coverage".into(),
        Reason::Copied { .. } => "copied code".into(),
        Reason::Changes(_) => "changes often".into(),
    }
}

/// A reason with its figures.
fn figures(reason: &Reason) -> String {
    match reason {
        Reason::Complex { worst, count } => {
            let rest = match count - 1 {
                0 => String::new(),
                n => format!(" and {}", many(n, "more function", "more functions")),
            };
            format!("{} takes {} decisions{rest}", worst.name, worst.decisions)
        }
        Reason::Coverage { ran, lines } => format!(
            "tests ran {} of {} lines, {}",
            number(*ran),
            number(*lines),
            percent(*ran as u64, *lines as u64)
        ),
        Reason::Copied { groups, lines: n } => {
            let times = many(*groups, "piece", "pieces");
            format!("{times} of copied code, the longest of {}", lines(*n))
        }
        Reason::Changes(n) => format!("changed in {}", many(*n as usize, "revision", "revisions")),
    }
}

/// What the history is from.
fn history(health: &Health) -> Option<String> {
    let mut all = 0;
    let mut since = None;
    for root in &health.roots {
        if let History::Known {
            revisions, oldest, ..
        } = root.history
        {
            all += revisions;
            since = [since, oldest].into_iter().flatten().min();
        }
    }
    let since = since?;
    let revisions = many(all, "revision", "revisions");
    Some(format!("Changes are from {revisions} since {}", day(since)))
}

/// When and of how much it was measured.
pub fn summary(health: &Health) -> String {
    let at = health.at.duration_since(std::time::UNIX_EPOCH);
    let day = day(at.map_or(0, |d| d.as_secs()) as i64);
    let files = many(health.files.len(), "file", "files");
    let functions = many(health.functions, "function", "functions");
    let measured = format!("Measured {day}: {files} with {functions}.");
    match history(health) {
        Some(h) => format!("{measured} {h}."),
        None => measured,
    }
}

/// What a person must know to read the list rightly.
pub fn notes(health: &Health) -> Vec<String> {
    let mut out = Vec::new();
    for root in &health.roots {
        let name = root.path.file_name().unwrap_or(root.path.as_os_str());
        let of = match health.roots.len() {
            1 => String::new(),
            _ => format!("{}: ", name.to_string_lossy()),
        };
        if let Some(why) = &root.wrong {
            out.push(format!("{of}{why} The settings are used."));
        }
        match &root.history {
            History::Unknown(why) => {
                out.push(format!("{of}How often files change is not known. {why}"));
            }
            History::Known { more, cut, .. } => {
                if *cut {
                    out.push(format!("{of}This copy has only a part of the history."));
                }
                if *more {
                    let most = number(MAX_REVISIONS);
                    out.push(format!("{of}Only the newest {most} revisions are counted."));
                }
            }
        }
    }
    if let Some(what) = health.cut {
        out.push(what.to_owned());
    }
    if health.unread > 0 {
        let files = many(health.unread, "file", "files");
        out.push(format!("{files} could not be read or took too long."));
    }
    out
}

pub(super) fn matches(path: &str, filter: &str) -> bool {
    filter.is_empty() || path.to_lowercase().contains(filter)
}

impl CodeHealthModel {
    /// Bring the lists up to date. Nothing is done while nothing changed.
    pub fn view(&mut self, ide: &Ide) {
        let Some((health, times)) = ide.code_health() else {
            if self.of.take().is_some() {
                (self.hot, self.lines) = (Vec::new(), Vec::new());
                self.open.clear();
            }
            return;
        };
        let run = ide.code_health_coverage();
        let filter = self.filter.trim().to_lowercase();
        let of = (
            times,
            run.as_ref().map(|r| (r.id.0, r.files, r.stale_files)),
            self.list,
            filter,
            self.turns,
        );
        if self.of.as_ref() == Some(&of) {
            return;
        }
        let same = |o: &Of| (o.0, &o.1) == (of.0, &of.1);
        if !self.of.as_ref().is_some_and(same) {
            let covered = run.map(|r| ide.coverage_files(r.id)).unwrap_or_default();
            self.hot = hot_files(health, &covered);
        }
        let health = Arc::clone(health);
        self.lines = match self.list {
            List::Files => self.files(&health, &of.3),
            List::Functions => functions(&health, &of.3),
            List::Copies => self.copies(&health, &of.3),
        };
        if self.lines.len() > MAX_LINES {
            let more = self.lines.len() - MAX_LINES;
            self.lines.truncate(MAX_LINES);
            let text = format!("{} that are not listed", many(more, "line", "lines"));
            self.lines
                .push(Line::new("more".into(), 1, text, String::new()));
        }
        self.of = Some(of);
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// Open a line or close it.
    pub fn toggle(&mut self, line: &Line) {
        if line.expanded.is_some() {
            if !self.open.remove(&line.key) {
                self.open.insert(line.key.clone());
            }
            self.turns += 1;
        }
    }

    fn files(&self, health: &Health, filter: &str) -> Vec<Line> {
        let mut out = Vec::new();
        for hot in &self.hot {
            let path = short(health, hot.file);
            if !matches(&path, filter) {
                continue;
            }
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
            let why: Vec<String> = hot.reasons.iter().map(words).collect();
            let mut line = Line::new(format!("f {path}"), 1, name.into(), why.join(", "));
            if !folder.is_empty() {
                line.more = format!("{}  {folder}", line.more);
            }
            line.whole = path.clone();
            let expanded = self.open.contains(&line.key);
            line.expanded = Some(expanded);
            let key = line.key.clone();
            out.push(line);
            if expanded {
                self.reasons(health, hot, &key, &mut out);
            }
        }
        out
    }

    fn reasons(&self, health: &Health, hot: &Hot, key: &str, out: &mut Vec<Line>) {
        let file = &health.files[hot.file];
        for reason in &hot.reasons {
            match reason {
                Reason::Complex { .. } => {
                    for (n, f) in file.complex.iter().enumerate() {
                        let more = format!("{} decisions, {}", f.decisions, lines(f.lines));
                        let mut line = Line::new(format!("{key} d{n}"), 2, f.name.clone(), more);
                        line.go = Some((file.path.clone(), f.line + 1));
                        out.push(line);
                    }
                }
                Reason::Copied { .. } => {
                    for n in &file.copies {
                        let group = &health.copies[*n];
                        let places = group.places.iter();
                        let Some(own) = places.clone().find(|p| p.file == hot.file) else {
                            continue;
                        };
                        let others = group.places.len() - 1;
                        let more = format!("also in {}", many(others, "place", "places"));
                        let name = format!("{} copied", lines(own.lines.1 - own.lines.0 + 1));
                        let mut line = Line::new(format!("{key} c{n}"), 2, name, more);
                        line.expanded = Some(self.open.contains(&line.key));
                        let open = line.expanded == Some(true);
                        out.push(line);
                        if open {
                            self.places(health, *n, &format!("{key} c{n}"), 3, out);
                        }
                    }
                }
                Reason::Coverage { .. } | Reason::Changes(_) => {
                    let text = figures(reason);
                    let mut all = text.chars();
                    let first = all.next().map(|c| c.to_uppercase().to_string());
                    let text = first.unwrap_or_default() + all.as_str();
                    let key = format!("{key} {}", words(reason));
                    out.push(Line::new(key, 2, text, String::new()));
                }
            }
        }
    }

    fn places(&self, health: &Health, n: usize, key: &str, level: usize, out: &mut Vec<Line>) {
        for (i, p) in health.copies[n].places.iter().enumerate() {
            let path = short(health, p.file);
            let name = path.rsplit_once('/').map_or(path.as_str(), |(_, n)| n);
            let more = format!("lines {} to {}", p.lines.0 + 1, p.lines.1 + 1);
            let mut line = Line::new(format!("{key} {i}"), level, name.to_owned(), more);
            line.whole = path;
            line.go = Some((health.files[p.file].path.clone(), p.lines.0 + 1));
            out.push(line);
        }
    }

    fn copies(&self, health: &Health, filter: &str) -> Vec<Line> {
        let mut out = Vec::new();
        for (n, group) in health.copies.iter().enumerate() {
            let mut names: Vec<String> = (group.places.iter())
                .map(|p| short(health, p.file))
                .collect();
            if !names.iter().any(|p| matches(p, filter)) {
                continue;
            }
            names.dedup();
            let last = |p: &String| p.rsplit_once('/').map_or(p.clone(), |(_, n)| n.to_owned());
            let places = many(group.places.len(), "place", "places");
            let more = format!(
                "{places}: {}",
                names.iter().map(last).collect::<Vec<_>>().join(", ")
            );
            let mut line = Line::new(format!("c{n}"), 1, lines(group.lines()), more);
            let open = self.open.contains(&line.key);
            line.expanded = Some(open);
            out.push(line);
            if open {
                self.places(health, n, &format!("c{n}"), 2, &mut out);
            }
        }
        out
    }

    /// The four figures, and how many files have a reason.
    pub fn figures(&self, ide: &Ide, health: &Health) -> Vec<Figure> {
        let complex = health.files.iter().map(|f| f.complex.len()).sum();
        let least = health.roots.iter().map(|r| r.limits.decisions);
        let run = ide.code_health_coverage();
        let (value, from) = match &run {
            Some(run) => coverage(run),
            None => ("Not recorded".into(), "Run tests with coverage".into()),
        };
        let mut out = vec![
            Figure {
                name: "Files to look at",
                value: number(self.hot.len()),
                from: format!("of {} measured", number(health.files.len())),
                go: Go::List(List::Files),
            },
            Figure {
                name: "Many decisions",
                value: many(complex, "function", "functions"),
                from: format!("with {} or more", least.min().unwrap_or(0)),
                go: Go::List(List::Functions),
            },
            Figure {
                name: "Copied code",
                value: many(health.copies.len(), "piece", "pieces"),
                from: "the same in two places or more".into(),
                go: Go::List(List::Copies),
            },
            Figure {
                name: "Tests ran",
                value,
                from,
                go: Go::Coverage,
            },
        ];
        out.push(unused(ide));
        out
    }

    /// The files with their reasons as Markdown.
    pub fn markdown(&self, health: &Health, coverage: Option<&CoverageRun>) -> String {
        let mut out = format!("# Code health\n\n{}", summary(health));
        if let Some(run) = coverage {
            let (value, from) = self::coverage(run);
            out.push_str(&format!(" Tests ran {value}, {from}."));
        }
        out.push_str("\n\nDecisions are counted from the syntax and are approximate.\n");
        for note in notes(health) {
            out.push_str(&format!("\n> {note}\n"));
        }
        out.push_str("\n| File | Why |\n|---|---|\n");
        for hot in &self.hot {
            let why: Vec<String> = hot.reasons.iter().map(figures).collect();
            let cell = |t: &str| t.replace('|', "\\|");
            let path = short(health, hot.file).replace('`', "'");
            let why = cell(&why.join("; "));
            out.push_str(&format!("| `{}` | {why} |\n", cell(&path)));
        }
        out
    }

    /// The files with the figures as CSV.
    pub fn csv(&self, health: &Health) -> String {
        let mut out = String::from(
            "file,reasons,most decisions,function,functions with many,lines run,lines,copied pieces,revisions\n",
        );
        for hot in &self.hot {
            let file = &health.files[hot.file];
            let (mut most, mut name, mut count) = (String::new(), String::new(), 0);
            let (mut ran, mut all, mut copied) = (String::new(), String::new(), 0);
            for reason in &hot.reasons {
                match reason {
                    Reason::Complex { worst, count: n } => {
                        (most, name, count) = (worst.decisions.to_string(), worst.name.clone(), *n);
                    }
                    Reason::Coverage { ran: r, lines } => {
                        (ran, all) = (r.to_string(), lines.to_string());
                    }
                    Reason::Copied { groups, .. } => copied = *groups,
                    Reason::Changes(_) => {}
                }
            }
            let cells = [
                field(&short(health, hot.file)),
                hot.reasons.len().to_string(),
                most,
                field(&name),
                count.to_string(),
                ran,
                all,
                copied.to_string(),
                file.changes.map_or_else(String::new, |n| n.to_string()),
            ];
            out.push_str(&cells.join(","));
            out.push('\n');
        }
        out
    }
}

fn functions(health: &Health, filter: &str) -> Vec<Line> {
    let mut all = Vec::new();
    for (n, file) in health.files.iter().enumerate() {
        let path = short(health, n);
        if !matches(&path, filter) {
            continue;
        }
        for f in &file.complex {
            let name = path.rsplit_once('/').map_or(path.as_str(), |(_, n)| n);
            let more = format!("{} decisions, {}  {name}", f.decisions, lines(f.lines));
            let key = format!("d {path} {}", f.line);
            let mut line = Line::new(key, 1, f.name.clone(), more);
            line.whole = format!("{} in {path}", f.name);
            line.go = Some((file.path.clone(), f.line + 1));
            all.push((f.decisions, line));
        }
    }
    all.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.key.cmp(&y.key)));
    all.into_iter().map(|(_, line)| line).collect()
}

/// A field of CSV. A program for tables would take `=` and its like at the
/// start for a formula.
fn field(text: &str) -> String {
    let formula = text.starts_with(['=', '+', '-', '@', '\t', '\r']);
    let text = format!("{}{text}", if formula { "'" } else { "" });
    match text.contains([',', '"', '\n', '\r', '\'']) {
        true => format!("\"{}\"", text.replace('"', "\"\"")),
        false => text,
    }
}

fn coverage(run: &CoverageRun) -> (String, String) {
    let lines = run.totals.lines;
    let mut from = format!("{}, {}", run.label, day(run.at as i64));
    if run.stale_files > 0 {
        let files = many(run.stale_files, "file", "files");
        from.push_str(&format!(", {files} changed since"));
    }
    let value = percent(lines.covered, lines.total);
    (format!("{value} of lines"), from)
}

fn unused(ide: &Ide) -> Figure {
    let (value, from, go) = match ide.unused_declaration_scan() {
        None => ("Not looked for", "Look for them".into(), Go::LookForUnused),
        Some(scan) => match &scan.state {
            ScanState::Running => ("Looking", "in all files".into(), Go::Unused),
            ScanState::Done => {
                let value = many(scan.findings.len(), "declaration", "declarations");
                return Figure {
                    name: "Seem unused",
                    value,
                    from: "listed under Problems".into(),
                    go: Go::Unused,
                };
            }
            ScanState::Cancelled => ("Stopped", "Look again".into(), Go::LookForUnused),
            ScanState::Failed(why) => ("Not known", why.clone(), Go::LookForUnused),
        },
    };
    Figure {
        name: "Seem unused",
        value: value.into(),
        from,
        go,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_said_rightly() {
        assert_eq!(number(0), "0");
        assert_eq!(number(1234), "1\u{a0}234");
        assert_eq!(number(1_234_567), "1\u{a0}234\u{a0}567");
        assert_eq!(percent(1, 1000), "1 %", "not 0");
        assert_eq!(percent(999, 1000), "99 %", "not 100");
        assert_eq!(
            (percent(0, 9), percent(9, 9)),
            ("0 %".into(), "100 %".into())
        );
        assert_eq!(percent(0, 0), "no lines");
    }

    #[test]
    fn a_name_is_no_formula_in_a_table() {
        assert_eq!(field("src/a.rs"), "src/a.rs");
        assert_eq!(field("=1+1"), "\"'=1+1\"");
        assert_eq!(field("a,\"b\""), "\"a,\"\"b\"\"\"");
    }
}
