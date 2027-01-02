//! What the window of Sorite Documentation shows (P4E-008): a figure for
//! each thing that is checked, and under them the findings of one. And the
//! same as texts to pass on: a report, and a changelog.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use ide_core::Ide;
use ide_core::documentation_checks::changelog::{Entry, Kind, Release};
use ide_core::documentation_checks::records::{Record, State};
use ide_core::documentation_checks::{
    Checked, Code, Doing, Draft, MAX_COMPARED, MAX_KEPT, MAX_REVISIONS, Outdated, Parameters, Past,
};

pub use super::code_health::{Figure, Line};
use super::code_health::{many, matches, number, percent};
use super::vcs_history::day;

/// Lines of the list. What is left out is one line.
pub const MAX_LINES: usize = 5_000;

/// The lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum List {
    #[default]
    Links,
    Missing,
    Parameters,
    Outdated,
    Records,
    Releases,
}

type Of = (u64, List, String, u64);

/// State of the window.
#[derive(Debug, Default)]
pub struct DocumentationModel {
    pub list: List,
    /// Part of a path or a name.
    pub filter: String,
    open: BTreeSet<String>,
    turns: u64,
    of: Option<Of>,
    lines: Vec<Line>,
}

/// The path from its open folder on. With several folders, with its name.
fn short(checked: &Checked, path: &Path) -> String {
    let holds = checked.roots.iter().filter(|r| path.starts_with(r));
    let Some(root) = holds.max_by_key(|r| r.as_os_str().len()) else {
        return path.display().to_string();
    };
    let within = path.strip_prefix(root).unwrap_or(path);
    let parts = within.components().map(|c| c.as_os_str().to_string_lossy());
    let within = parts.collect::<Vec<_>>().join("/");
    match root.file_name() {
        Some(name) if checked.roots.len() > 1 => format!("{}/{within}", name.to_string_lossy()),
        _ => within,
    }
}

/// The name of a file, and its folder.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').map_or((path, ""), |(f, n)| (n, f))
}

fn upper(text: &str) -> String {
    let mut all = text.chars();
    let first = all.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + all.as_str()
}

fn listed(names: &[String]) -> String {
    let all: Vec<String> = names.iter().take(4).cloned().collect();
    let more = names.len().saturating_sub(4);
    let rest = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!("{}{rest}", all.join(", "))
}

/// What does not fit, in words.
fn mismatch(p: &Parameters) -> String {
    let unknown: Vec<String> = p.unknown.iter().map(|(n, _)| n.clone()).collect();
    let mut out = Vec::new();
    if !unknown.is_empty() {
        out.push(format!("describes {}, not there", listed(&unknown)));
    }
    if !p.silent.is_empty() {
        out.push(format!("does not describe {}", listed(&p.silent)));
    }
    out.join("; ")
}

fn public(code: &[Code]) -> (usize, usize) {
    (code.iter()).fold((0, 0), |(d, p), c| (d + c.documented, p + c.public))
}

/// When and of how much it was checked.
pub fn summary(checked: &Checked) -> String {
    let at = checked.at.duration_since(UNIX_EPOCH);
    let day = day(at.map_or(0, |d| d.as_secs()) as i64);
    let pages = many(checked.pages, "page", "pages");
    let code = many(checked.code.len(), "file of code", "files of code");
    format!("Checked {day}: {pages} and {code}.")
}

/// What a person must know to read the lists rightly.
pub fn notes(checked: &Checked, past: Option<&Past>) -> Vec<String> {
    let mut out: Vec<String> = (checked.wrong.iter())
        .map(|(_, why)| format!("{why} Everything is checked."))
        .collect();
    out.extend(checked.cut.map(str::to_owned));
    if checked.unread > 0 {
        let files = many(checked.unread, "file", "files");
        out.push(format!("{files} could not be read or took too long."));
    }
    if let Some(past) = past {
        out.extend(past.unknown.iter().cloned());
        if past.left > 0 {
            let files = many(past.left, "file", "files");
            out.push(format!(
                "{files} changed in {} days and were not compared with the history. {} are, those \
                 that changed most.",
                past.days,
                number(MAX_COMPARED)
            ));
        }
        if past.releases.iter().any(|r| r.more) {
            let most = number(MAX_REVISIONS);
            out.push(format!("Releases are from the newest {most} revisions."));
        }
    }
    out
}

/// What the chosen list does not say by itself.
pub fn about(list: List, checked: &Checked, past: Option<&Past>) -> Option<String> {
    Some(match list {
        List::Links => {
            let mut out = Vec::new();
            if checked.web > 0 {
                let web = many(checked.web, "link to the web is", "links to the web are");
                out.push(format!("{web} not tried."));
            }
            if checked.from_top > 0 {
                let top = many(checked.from_top, "link begins", "links begin");
                out.push(format!(
                    "{top} with / and no file is there. A site decides where that is."
                ));
            }
            if out.is_empty() {
                return None;
            }
            out.join(" ")
        }
        List::Missing => "What others can use, without documentation. Tests, generated files and \
                          what overrides something are not counted."
            .into(),
        List::Parameters => "Read from the syntax.".into(),
        List::Outdated => {
            let past = past?;
            let files = many(past.compared, "file", "files");
            format!(
                "The documentation can still be right. Compared: {files} that changed in {} days.",
                past.days
            )
        }
        List::Records | List::Releases => return None,
    })
}

/// What an empty list says.
pub fn nothing(list: List) -> &'static str {
    match list {
        List::Links => "Every link leads somewhere.",
        List::Missing => "Everything that others can use has documentation.",
        List::Parameters => "Every description fits its parameters.",
        List::Outdated => "No signature changed after its documentation.",
        List::Records => "There are no decision records yet.",
        List::Releases => "No history is known.",
    }
}

fn state(state: State) -> &'static str {
    match state {
        State::Proposed => "proposed",
        State::Accepted => "accepted",
        State::Rejected => "rejected",
        State::Deprecated => "deprecated",
        State::Superseded => "superseded",
        State::Other => "with a state of their own",
        State::Unknown => "without a state",
    }
}

fn name_of(release: &Release, before: Option<&Release>) -> String {
    match (&release.name, before.and_then(|b| b.name.as_deref())) {
        (Some(name), _) => name.clone(),
        (None, Some(before)) => format!("Since {before}"),
        (None, None) => "No release yet".into(),
    }
}

impl DocumentationModel {
    /// Bring the list up to date. Nothing is done while nothing changed.
    pub fn view(&mut self, ide: &Ide) {
        let Some((checked, past, times)) = ide.documentation_check() else {
            if self.of.take().is_some() {
                self.lines = Vec::new();
                self.open.clear();
            }
            return;
        };
        let filter = self.filter.trim().to_lowercase();
        let of = (times, self.list, filter, self.turns);
        if self.of.as_ref() == Some(&of) {
            return;
        }
        let (checked, past) = (Arc::clone(checked), past.cloned());
        let filter = of.2.as_str();
        self.lines = match (self.list, past.as_deref()) {
            (List::Links, _) => links(&checked, filter),
            (List::Missing, _) => self.missing(&checked, filter),
            (List::Parameters, _) => parameters(&checked, filter),
            (List::Records, _) => record_lines(&checked, filter),
            (List::Outdated, Some(past)) => self.outdated(&checked, past, filter),
            (List::Releases, Some(past)) => self.releases(&checked, past, filter),
            (_, None) => Vec::new(),
        };
        if self.lines.len() > MAX_LINES {
            let more = self.lines.len() - MAX_LINES;
            self.lines.truncate(MAX_LINES);
            let text = format!("{} that are not listed", many(more, "line", "lines"));
            let line = Line::new("more".into(), 1, text, String::new());
            self.lines.push(line);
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

    /// Adds `line`, which others are under. Returns whether it is open.
    fn group(&self, out: &mut Vec<Line>, mut line: Line) -> bool {
        let open = self.open.contains(&line.key);
        line.expanded = Some(open);
        out.push(line);
        open
    }

    /// By folder and file, those with the most first.
    fn missing(&self, checked: &Checked, filter: &str) -> Vec<Line> {
        let mut folders: BTreeMap<String, Vec<(String, &Code)>> = BTreeMap::new();
        for code in &checked.code {
            let path = short(checked, &code.path);
            if code.public > code.documented && matches(&path, filter) {
                let (name, folder) = split(&path);
                let of = folders.entry(folder.to_owned()).or_default();
                of.push((name.to_owned(), code));
            }
        }
        let left = |c: &Code| c.public - c.documented;
        let mut all: Vec<_> = (folders.into_iter())
            .map(|(f, files)| (files.iter().map(|(_, c)| left(c)).sum::<usize>(), f, files))
            .collect();
        all.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let mut out = Vec::new();
        for (n, folder, mut files) in all {
            let public: usize = files.iter().map(|(_, c)| c.public).sum();
            let of = |n: usize, all: usize| format!("{} of {} without", number(n), number(all));
            let name = if folder.is_empty() { "." } else { &folder };
            let line = Line::new(format!("m {folder}"), 1, name.into(), of(n, public));
            if !self.group(&mut out, line) {
                continue;
            }
            files.sort_by(|a, b| left(b.1).cmp(&left(a.1)).then_with(|| a.0.cmp(&b.0)));
            for (name, code) in files {
                let key = format!("m {folder}/{name}");
                let mut line = Line::new(key.clone(), 2, name, of(left(code), code.public));
                line.whole = short(checked, &code.path);
                if !self.group(&mut out, line) {
                    continue;
                }
                for m in &code.missing {
                    let more = format!("{}, line {}", m.kind.label(), m.line + 1);
                    let key = format!("{key} {}", m.line);
                    let mut line = Line::new(key, 3, m.title.clone(), more);
                    line.go = Some((code.path.clone(), m.line + 1));
                    out.push(line);
                }
            }
        }
        out
    }

    fn outdated(&self, checked: &Checked, past: &Past, filter: &str) -> Vec<Line> {
        let mut out = Vec::new();
        for o in &past.outdated {
            let path = short(checked, &o.path);
            if !matches(&format!("{path} {}", o.title), filter) {
                continue;
            }
            let what = if o.parameters {
                "other parameters"
            } else {
                "another type"
            };
            let more = format!("{what}  {}:{}", split(&path).0, o.line + 1);
            let key = format!("o {path} {}", o.line);
            let mut line = Line::new(key.clone(), 1, o.title.clone(), more);
            line.whole = format!("{} in {path}", o.title);
            if !self.group(&mut out, line) {
                continue;
            }
            for (n, text) in outdated_lines(o).into_iter().enumerate() {
                let mut line = Line::new(format!("{key} {n}"), 2, text, String::new());
                line.go = Some((o.path.clone(), o.line + 1));
                out.push(line);
            }
        }
        out
    }

    fn releases(&self, checked: &Checked, past: &Past, filter: &str) -> Vec<Line> {
        let mut out = Vec::new();
        for (r, of) in past.releases.iter().enumerate() {
            for (n, release) in of.releases.iter().enumerate() {
                let name = name_of(release, of.releases.get(n + 1));
                let several = past.releases.len() > 1;
                let place = several.then(|| short(checked, &of.repository));
                let place = place.filter(|p| !p.is_empty());
                if !matches(&name, filter) {
                    continue;
                }
                let breaking = release.entries.iter().filter(|e| e.breaking).count();
                let mut more = many(release.entries.len(), "change", "changes");
                if breaking > 0 {
                    more.push_str(&format!(", {} breaking", number(breaking)));
                }
                if release.name.is_some() {
                    more.push_str(&format!("  {}", day(release.time)));
                }
                if let Some(place) = place {
                    more.push_str(&format!("  {place}"));
                }
                let key = format!("v {r} {n}");
                if !self.group(&mut out, Line::new(key.clone(), 1, name, more)) {
                    continue;
                }
                let text = "As a new document".to_owned();
                out.push(Line::new(format!("text {r} {n}"), 2, text, String::new()));
                for (i, e) in release.entries.iter().enumerate() {
                    let more = format!("{}  {}", e.short_id, day(e.time));
                    out.push(Line::new(format!("{key} {i}"), 2, said(e), more));
                }
            }
        }
        out
    }

    /// The release whose line [`Line::key`] was pressed, as a document.
    pub fn document(&self, key: &str, past: &Past) -> Option<String> {
        let (r, n) = key.strip_prefix("text ")?.split_once(' ')?;
        let of = past.releases.get(r.parse::<usize>().ok()?)?;
        of.releases.get(n.parse::<usize>().ok()?).map(changelog)
    }

    pub fn figures(&self, ide: &Ide, checked: &Checked, past: Option<&Past>) -> Vec<Figure<List>> {
        let (documented, all) = public(&checked.code);
        let figure = |name, value, from, go| Figure {
            name,
            value,
            from,
            go,
        };
        let waits = || match ide.checking_documentation() {
            Doing::Past { done, all } if all > 0 => {
                let of = format!("{} of {} files", number(done), number(all));
                ("Comparing".to_owned(), of)
            }
            Doing::Past { .. } => ("Comparing".into(), "the history is read".into()),
            _ => ("Not known".into(), "the history was not read".into()),
        };
        let outdated = past.map_or_else(waits, |p| {
            (
                many(p.outdated.len(), "function", "functions"),
                "after their documentation".into(),
            )
        });
        let latest = past.map_or_else(waits, |p| {
            let of = p.releases.first().map(|r| &r.releases[..]);
            match of {
                Some([first, rest @ ..]) => (
                    many(first.entries.len(), "change", "changes"),
                    match (&first.name, rest.first().and_then(|r| r.name.as_ref())) {
                        (Some(name), _) => format!("in {name}"),
                        (None, Some(before)) => format!("since {before}"),
                        (None, None) => "no release yet".into(),
                    },
                ),
                _ => ("Not known".into(), "no history".into()),
            }
        });
        let open = (checked.records.iter()).filter(|r| r.state == State::Proposed);
        vec![
            figure(
                "Broken links",
                number(checked.broken_all),
                format!(
                    "of {} in {}",
                    number(checked.links),
                    many(checked.pages, "page", "pages")
                ),
                List::Links,
            ),
            figure(
                "Documented",
                match all {
                    0 => "Nothing to document".into(),
                    _ => percent_of(documented, all),
                },
                format!(
                    "{} of {} that others can use",
                    number(documented),
                    number(all)
                ),
                List::Missing,
            ),
            figure(
                "Do not fit",
                many(checked.parameters.len(), "description", "descriptions"),
                "other parameters than the function".into(),
                List::Parameters,
            ),
            figure("Signature changed", outdated.0, outdated.1, List::Outdated),
            figure(
                "Decisions",
                many(checked.records.len(), "record", "records"),
                format!("{} proposed", number(open.count())),
                List::Records,
            ),
            figure("Changes", latest.0, latest.1, List::Releases),
        ]
    }

    /// All findings as Markdown.
    pub fn markdown(&self, checked: &Checked, past: Option<&Past>) -> String {
        let (documented, all) = public(&checked.code);
        let mut out = format!("# Documentation\n\n{}", summary(checked));
        if all > 0 {
            out.push_str(&format!(
                " {} of {} declarations that others can use have documentation, {}.",
                number(documented),
                number(all),
                percent_of(documented, all)
            ));
        }
        out.push('\n');
        for note in notes(checked, past) {
            out.push_str(&format!("\n> {note}\n"));
        }
        let code = |t: &str| format!("`{}`", t.replace('`', "'").replace('|', "\\|"));
        let cell = |t: &str| t.replace('|', "\\|").replace('<', "\\<");
        let mut table = |title: &str, head: [&str; 2], rows: Vec<(String, String)>, all: usize| {
            out.push_str(&format!("\n## {title}\n\n"));
            if rows.is_empty() {
                out.push_str("None.\n");
                return;
            }
            out.push_str(&format!("| {} | {} |\n|---|---|\n", head[0], head[1]));
            let left = all.saturating_sub(rows.len());
            for (a, b) in rows {
                out.push_str(&format!("| {a} | {b} |\n"));
            }
            if left > 0 {
                out.push_str(&format!("\n{} more are not listed.\n", number(left)));
            }
        };
        let place =
            |path: &PathBuf, line: u32| code(&format!("{}:{}", short(checked, path), line + 1));
        let links = checked.broken.iter();
        let links = links.map(|l| (place(&l.path, l.line), cell(&l.message)));
        table(
            "Broken links",
            ["Where", "What"],
            links.collect(),
            checked.broken_all,
        );
        if let Some(past) = past {
            let rows = past.outdated.iter().map(|o| {
                let text = outdated_lines(o).join("; ");
                (place(&o.path, o.line), cell(&text))
            });
            let n = past.outdated.len();
            let title = "Signatures that changed after their documentation";
            table(title, ["Where", "What"], rows.collect(), n);
        }
        let rows = (checked.parameters.iter()).map(|p| {
            let text = format!("{} {}", code(&p.title), cell(&mismatch(p)));
            (place(&p.path, p.line), text)
        });
        let n = checked.parameters.len();
        let title = "Descriptions that do not fit the parameters";
        table(title, ["Where", "What"], rows.collect(), n);
        let missing = (checked.code.iter()).flat_map(|c| {
            c.missing
                .iter()
                .map(move |m| (place(&c.path, m.line), code(&m.title)))
        });
        let n = all - documented;
        let title = "Without documentation";
        table(
            title,
            ["Where", "What"],
            missing.take(MAX_KEPT).collect(),
            n,
        );
        out
    }
}

/// A new decision record that is being named.
#[derive(Debug, Clone, Default)]
pub struct NewRecord {
    pub title: String,
    /// The folders with records, and their names from the open folder on.
    folders: Vec<PathBuf>,
    pub names: Vec<String>,
    pub folder: usize,
    /// "None", and then the records that it can take the place of.
    pub instead: Vec<String>,
    pub instead_of: usize,
    records: Vec<(PathBuf, PathBuf)>,
    draft: Option<Draft>,
    /// Why there is none.
    pub why: Option<String>,
}

impl NewRecord {
    pub fn new(ide: &Ide) -> Self {
        let folders = ide.record_folders();
        let name = |f: &PathBuf| match ide.documentation_check() {
            Some((checked, ..)) => short(checked, f),
            None => f.display().to_string(),
        };
        let mut out = Self {
            names: folders.iter().map(name).collect(),
            folders,
            ..Self::default()
        };
        out.refresh(ide);
        out
    }

    /// Work out again what it would be.
    pub fn refresh(&mut self, ide: &Ide) {
        let Some(folder) = self.folders.get(self.folder).cloned() else {
            self.why = Some("Open a folder first.".into());
            return;
        };
        if self.records.first().is_none_or(|(f, _)| *f != folder) {
            self.instead = vec!["None".into()];
            self.records.clear();
            self.instead_of = 0;
            let checked = ide.documentation_check().map(|(c, ..)| c);
            let all = checked.into_iter().flat_map(|c| c.records.iter().rev());
            for r in all.filter(|r| r.path.parent() == Some(&folder)) {
                let open = matches!(r.state, State::Accepted | State::Proposed | State::Other);
                if open && r.line.is_some() {
                    self.instead.push(format!("{}  {}", r.number, r.title));
                    self.records.push((folder.clone(), r.path.clone()));
                }
            }
        }
        (self.draft, self.why) = (None, None);
        if self.title.trim().is_empty() {
            return;
        }
        let instead = self.instead_of.checked_sub(1);
        let instead = instead.and_then(|n| self.records.get(n)).map(|(_, p)| &**p);
        let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH);
        let today = day(now.map_or(0, |d| d.as_secs()) as i64);
        match ide.draft_record(&folder, &self.title, instead, &today) {
            Ok(draft) => self.draft = Some(draft),
            Err(why) => self.why = Some(why),
        }
    }

    pub fn draft(&self) -> Option<&Draft> {
        self.draft.as_ref()
    }

    /// What making it does, in a sentence.
    pub fn said(&self) -> Option<String> {
        let draft = self.draft.as_ref()?;
        let name = |p: &Path| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let others: Vec<String> = draft.others.iter().map(|p| name(p)).collect();
        let also = match others.len() {
            0 => String::new(),
            _ => format!(" Also changes {}.", others.join(" and ")),
        };
        Some(format!("Makes {}.{also}", name(&draft.path)))
    }
}

fn percent_of(part: usize, whole: usize) -> String {
    percent(part as u64, whole as u64)
}

fn outdated_lines(o: &Outdated) -> Vec<String> {
    let of = |r: &ide_core::documentation_checks::Revision| {
        format!("{} {}, {}", r.short_id, r.subject, day(r.time))
    };
    let changed = match &o.changed {
        Some(r) => of(r),
        None => "not committed yet".into(),
    };
    vec![
        format!("Was: {}", o.before),
        format!("Is: {}", o.now),
        format!("Documentation: {}", of(&o.documented)),
        format!("Signature: {changed}"),
    ]
}

fn links(checked: &Checked, filter: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for (n, link) in checked.broken.iter().enumerate() {
        let path = short(checked, &link.path);
        if !matches(&format!("{path} {}", link.dest), filter) {
            continue;
        }
        let name = match link.dest.trim() {
            "" => "No destination".to_owned(),
            dest => dest.to_owned(),
        };
        let more = format!("in {path}:{}", link.line + 1);
        let mut line = Line::new(format!("l {n}"), 1, name, more);
        line.whole = link.message.clone();
        line.go = Some((link.path.clone(), link.line + 1));
        out.push(line);
    }
    out
}

fn parameters(checked: &Checked, filter: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for p in &checked.parameters {
        let path = short(checked, &p.path);
        if !matches(&format!("{path} {}", p.title), filter) {
            continue;
        }
        let what = mismatch(p);
        let more = format!("{what}  {}", split(&path).0);
        let key = format!("p {path} {}", p.line);
        let mut line = Line::new(key, 1, p.title.clone(), more);
        line.whole = format!("{} in {path}", p.title);
        let at = p.unknown.first().map_or(p.line, |(_, line)| *line);
        line.go = Some((p.path.clone(), at + 1));
        out.push(line);
    }
    out
}

fn record_lines(checked: &Checked, filter: &str) -> Vec<Line> {
    let mut out = Vec::new();
    // The newest first, folder by folder.
    let folder = |r: &Record| r.path.parent().map(Path::to_path_buf);
    let mut all: Vec<&Record> = checked.records.iter().collect();
    all.sort_by(|a, b| (folder(a), b.number).cmp(&(folder(b), a.number)));
    for r in &all {
        let (path, name) = (
            short(checked, &r.path),
            format!("{}  {}", r.number, r.title),
        );
        if !matches(&format!("{path} {name}"), filter) {
            continue;
        }
        let same = all
            .iter()
            .filter(|o| o.number == r.number && folder(o) == folder(r));
        let mut more = match r.status.as_str() {
            "" => upper(state(r.state)),
            said => said.to_owned(),
        };
        if same.count() > 1 {
            more = format!("number is there twice, {more}");
        }
        let mut line = Line::new(format!("r {path}"), 1, name, more);
        line.go = Some((r.path.clone(), r.line.unwrap_or(0) + 1));
        out.push(line);
    }
    out
}

/// A change in a few words, with what it is about.
fn said(e: &Entry) -> String {
    let breaking = if e.breaking { "Breaking: " } else { "" };
    match &e.scope {
        Some(scope) => format!("{breaking}{scope}: {}", e.text),
        None => format!("{breaking}{}", e.text),
    }
}

/// A release the way that "Keep a Changelog" has it.
pub fn changelog(release: &Release) -> String {
    let mut out = match &release.name {
        Some(name) => format!("## {name} - {}\n", day(release.time)),
        None => "## Unreleased\n".to_owned(),
    };
    let plain = |t: &str| t.replace('<', "\\<");
    let named = (release.entries.iter()).any(|e| !matches!(e.kind, Kind::Other));
    if !named {
        // No rule is used here: in the order of time, with the days.
        out.push('\n');
        for e in &release.entries {
            let text = plain(&said(e));
            out.push_str(&format!("- {}: {text} ({})\n", day(e.time), e.short_id));
        }
        return out;
    }
    for (kind, title) in [
        (Kind::Added, "Added"),
        (Kind::Changed, "Changed"),
        (Kind::Removed, "Removed"),
        (Kind::Fixed, "Fixed"),
        (Kind::Other, "Other changes"),
    ] {
        let mut of: Vec<&Entry> = release.entries.iter().filter(|e| e.kind == kind).collect();
        if of.is_empty() {
            continue;
        }
        of.sort_by_key(|e| !e.breaking);
        out.push_str(&format!("\n### {title}\n\n"));
        for e in of {
            let breaking = if e.breaking { "**Breaking:** " } else { "" };
            let scope = e.scope.as_ref().map(|s| format!("**{}:** ", plain(s)));
            let scope = scope.unwrap_or_default();
            out.push_str(&format!(
                "- {breaking}{scope}{} ({})\n",
                plain(&upper(&e.text)),
                e.short_id
            ));
        }
    }
    let inner = (release.entries.iter()).filter(|e| e.kind == Kind::Internal);
    let n = inner.count();
    if n > 0 {
        let changes = many(n, "change", "changes");
        out.push_str(&format!(
            "\n<!-- {changes} to documentation, tests and builds are left out. -->\n"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: Kind, text: &str) -> Entry {
        Entry {
            kind,
            scope: None,
            text: text.into(),
            breaking: false,
            id: "abcdef".into(),
            short_id: "abc".into(),
            time: 1_767_312_000,
        }
    }

    #[test]
    fn a_changelog_groups_by_kind_or_keeps_the_order() {
        let mut release = Release {
            name: Some("v2".into()),
            time: 1_767_312_000,
            entries: vec![
                entry(Kind::Fixed, "the sum"),
                entry(Kind::Internal, "tests"),
                entry(Kind::Added, "rebates <b>"),
                entry(Kind::Added, "gifts"),
            ],
        };
        release.entries[3].breaking = true;
        release.entries[3].scope = Some("shop".into());
        assert_eq!(
            changelog(&release),
            "## v2 - 2026-01-02\n\n### Added\n\n- **Breaking:** **shop:** Gifts (abc)\n- Rebates \\<b> (abc)\n\n### Fixed\n\n- The sum (abc)\n\n<!-- 1 change to documentation, tests and builds are left out. -->\n"
        );
        release.name = None;
        release.entries = vec![entry(Kind::Other, "Say more"), entry(Kind::Other, "Begin")];
        assert_eq!(
            changelog(&release),
            "## Unreleased\n\n- 2026-01-02: Say more (abc)\n- 2026-01-02: Begin (abc)\n"
        );
    }

    #[test]
    fn what_does_not_fit_is_said_in_words() {
        let p = Parameters {
            path: PathBuf::new(),
            title: String::new(),
            line: 0,
            unknown: vec![("a".into(), 1)],
            silent: ["b", "c", "d", "e", "f"].map(String::from).to_vec(),
        };
        assert_eq!(
            mismatch(&p),
            "describes a, not there; does not describe b, c, d, e and 1 more"
        );
    }
}
