//! The Snapshots window (P4E-065): the expected values of the open folders,
//! those that wait for a person first, and how the chosen one differs. Rows
//! are made again only when the listing, the filter or a choice changed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_core::artifacts::PictureDifference;
use ide_core::snapshots::tools::Tool;
use ide_core::snapshots::{Item, Leeway, Listing, Lost, Pictures, State, Value, compare_texts};
use ide_core::test_explorer::TestStatus;

use super::images::Look;
use super::tests_view::age_text;

pub use ide_core::snapshots::VIEW as SNAPSHOTS_VIEW;

/// Rows of one group at most.
pub const MAX_GROUP: usize = 2_000;
/// The longest texts that are compared in the window.
pub const MAX_TEXT: usize = 512 * 1024;
/// Lines of a comparison at most, and equal lines around a change.
pub const MAX_LINES: usize = 2_000;
const AROUND: usize = 3;
/// Areas of a picture that can be left out.
pub const MAX_IGNORED: usize = 50;

/// A snapshot: its file and its name.
pub type Key = (PathBuf, String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Waiting,
    Inline,
    Unknown,
    Accepted,
    Lost,
    Quiet,
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::Waiting,
        Group::Inline,
        Group::Unknown,
        Group::Accepted,
        Group::Lost,
        Group::Quiet,
    ];

    pub fn of(state: &State) -> Self {
        match state {
            State::Waiting(_) => Group::Waiting,
            State::Inline(_) => Group::Inline,
            State::Unknown => Group::Unknown,
            State::Accepted => Group::Accepted,
            State::Lost(_) => Group::Lost,
            State::Quiet => Group::Quiet,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Group::Waiting => "New values to review",
            Group::Inline => "New values in source files",
            Group::Unknown => "Failed, new value not known",
            Group::Accepted => "Accepted, test not run since",
            Group::Lost => "Perhaps not used any more",
            Group::Quiet => "No difference known",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What it is known by, in every listing.
    pub key: String,
    pub group: Group,
    pub text: String,
    /// Said after it, less loud.
    pub more: String,
    /// Of a group.
    pub expanded: Option<bool>,
    /// Which snapshot of the listing.
    pub item: Option<usize>,
    /// Whether it is ticked, where it can be.
    pub ticked: Option<bool>,
}

impl Row {
    /// All of it, for a screen reader.
    pub fn said(&self) -> String {
        match self.more.is_empty() {
            true => self.text.clone(),
            false => format!("{}, {}", self.text, self.more),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Same,
    /// Only in the expected value.
    Old,
    /// Only in the new one.
    New,
    /// So many equal lines are not shown.
    Gap,
}

/// A line of a comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    pub text: String,
}

impl Line {
    pub fn sign(&self) -> &'static str {
        match self.kind {
            Kind::Same => " ",
            Kind::Old => "-",
            Kind::New => "+",
            Kind::Gap => "⋯",
        }
    }
}

/// How two texts differ.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lines {
    pub lines: Vec<Line>,
    /// What to know of the comparison.
    pub notes: Vec<String>,
}

#[derive(Debug, Default)]
pub struct SnapshotsModel {
    filter: String,
    /// Only those of one test: its project, id and name.
    only: Option<(String, String, String)>,
    chosen: Option<Key>,
    chosen_row: Option<String>,
    ticked: BTreeSet<Key>,
    /// Groups that are not as they are at first.
    turned: BTreeSet<Group>,
    rows: Vec<Row>,
    /// The listing that the rows are of.
    of: Option<Arc<Listing>>,
    stale: bool,
    lines: Option<(Key, Arc<Lines>)>,
    /// How the two pictures are shown.
    pub look: Look,
    /// What a person allows pictures to differ by.
    pub leeway: Leeway,
    /// `x, y, width, height` as it is typed.
    pub area: String,
    pub error: Option<String>,
}

fn key(item: &Item) -> Key {
    (item.file.clone(), item.name.clone())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Where the value is, in a few words.
fn place(item: &Item) -> String {
    let file = file_name(&item.file);
    match item.waiting() {
        Some(w) if w.old == Value::None => format!("new, {file}"),
        Some(w) if w.same_data => format!("same data, {file}"),
        _ => file,
    }
}

impl SnapshotsModel {
    /// Follow the listing. Returns whether the rows were made again.
    pub fn follow(&mut self, listing: Option<&Arc<Listing>>) -> bool {
        let same = match (&self.of, listing) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same && !self.stale {
            return false;
        }
        if !same {
            self.of = listing.cloned();
            self.lines = None;
        }
        self.stale = false;
        self.make();
        true
    }

    /// Forget what belongs to the listing; choices stay.
    pub fn close(&mut self) {
        self.of = None;
        self.lines = None;
        self.rows.clear();
    }

    fn items(&self) -> &[Item] {
        self.of.as_deref().map_or(&[], |l| &l.items)
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    pub fn set_filter(&mut self, filter: String) {
        self.stale |= self.filter != filter;
        self.filter = filter;
    }

    /// Show the snapshots of one test, or of all again.
    pub fn show_only(&mut self, test: Option<(String, String, String)>) {
        self.filter.clear();
        self.only = test;
        self.chosen = None;
        self.chosen_row = None;
        self.error = None;
        self.stale = true;
    }

    /// The name of the test that is shown alone.
    pub fn only(&self) -> Option<&str> {
        self.only.as_ref().map(|(_, _, name)| name.as_str())
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    fn open(&self, group: Group) -> bool {
        // Those where there is nothing to do start closed, except when a
        // person looks for something.
        let first = group != Group::Quiet || self.only.is_some() || !self.filter.trim().is_empty();
        first != self.turned.contains(&group)
    }

    fn make(&mut self) {
        let words = self.filter.trim().to_lowercase();
        let mut groups: Vec<Vec<usize>> = vec![Vec::new(); Group::ALL.len()];
        for (i, item) in self.items().iter().enumerate() {
            let has = |text: &str| text.to_lowercase().contains(&words);
            let fits = words.is_empty()
                || has(&item.name)
                || has(item.tool.label())
                || has(&item.file.to_string_lossy())
                || item.test.as_ref().is_some_and(|t| has(&t.id));
            let of = match &self.only {
                None => true,
                Some((project, id, _)) => {
                    (item.test.as_ref()).is_some_and(|t| t.project == *project && t.id == *id)
                }
            };
            if fits && of {
                groups[Group::of(&item.state) as usize].push(i);
            }
        }
        let waits: BTreeSet<Key> = (self.items().iter())
            .filter(|i| matches!(i.state, State::Waiting(_)))
            .map(key)
            .collect();
        self.ticked.retain(|k| waits.contains(k));
        let mut rows = Vec::new();
        for (group, found) in Group::ALL.into_iter().zip(groups) {
            if found.is_empty() {
                continue;
            }
            let expanded = self.open(group);
            let n = found.len();
            rows.push(Row {
                key: group.title().to_owned(),
                group,
                text: group.title().to_owned(),
                more: match n > MAX_GROUP {
                    true => format!("{n}, the first {MAX_GROUP} are shown"),
                    false => n.to_string(),
                },
                expanded: Some(expanded),
                item: None,
                ticked: None,
            });
            if !expanded {
                continue;
            }
            rows.extend(found.into_iter().take(MAX_GROUP).map(|i| {
                let item = &self.items()[i];
                Row {
                    key: format!("{}\n{}", item.file.display(), item.name),
                    group,
                    text: item.name.clone(),
                    more: place(item),
                    expanded: None,
                    item: Some(i),
                    ticked: (group == Group::Waiting).then(|| self.ticked.contains(&key(item))),
                }
            }));
        }
        self.rows = rows;
        // What was chosen can be in another group now, or gone.
        let here = |i: Option<usize>| i.map(|i| key(&self.items()[i]));
        if self.chosen.is_some() {
            let row = self.rows.iter().find(|r| here(r.item) == self.chosen);
            self.chosen_row = row.map(|r| r.key.clone());
        }
        if self.chosen_row.is_none() {
            let first = self.rows.iter().find(|r| r.item.is_some()).cloned();
            self.chosen = None;
            if let Some(row) = first.filter(|r| r.group != Group::Quiet || self.only.is_some()) {
                self.choose(&row);
            }
        }
    }

    pub fn is_chosen(&self, row: &Row) -> bool {
        self.chosen_row.as_ref() == Some(&row.key)
    }

    pub fn choose(&mut self, row: &Row) {
        self.chosen_row = Some(row.key.clone());
        if let Some(item) = row.item.and_then(|i| self.items().get(i)) {
            let to = key(item);
            if self.chosen.as_ref() != Some(&to) {
                self.chosen = Some(to);
                // What was allowed for one picture is not for another.
                self.leeway = Leeway::default();
                self.look = Look::default();
                self.area.clear();
                self.error = None;
            }
        }
    }

    /// Choose the row after or before the chosen one.
    pub fn step(&mut self, by: isize) {
        let at = self.rows.iter().position(|r| self.is_chosen(r));
        let last = self.rows.len().saturating_sub(1);
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        if let Some(row) = self.rows.get(to).cloned() {
            self.choose(&row);
        }
    }

    /// Open a group or close it, or tick a snapshot.
    pub fn toggle(&mut self, row: &Row) {
        if row.expanded.is_some() {
            if !self.turned.remove(&row.group) {
                self.turned.insert(row.group);
            }
        } else if row.ticked.is_some()
            && let Some(item) = row.item.and_then(|i| self.items().get(i))
        {
            let key = key(item);
            if !self.ticked.remove(&key) {
                self.ticked.insert(key);
            }
        }
        self.stale = true;
    }

    /// Those that wait and are in the list, as it is filtered now.
    fn waiting(&self) -> impl Iterator<Item = usize> {
        let found = self.rows.iter().filter(|r| r.group == Group::Waiting);
        found.filter_map(|r| r.item)
    }

    /// Ticks all that are listed, or none when they are.
    pub fn tick_all(&mut self) {
        let all: BTreeSet<Key> = self.waiting().map(|i| key(&self.items()[i])).collect();
        match all.is_subset(&self.ticked) {
            true => self.ticked.retain(|k| !all.contains(k)),
            false => self.ticked.extend(all),
        }
        self.stale = true;
    }

    /// Whether all that are listed are ticked; `None` without any.
    pub fn all_ticked(&self) -> Option<bool> {
        let mut all = self.waiting().peekable();
        all.peek()?;
        Some(all.all(|i| self.ticked.contains(&key(&self.items()[i]))))
    }

    /// The ticked ones, also those that the filter hides, by their place in
    /// the listing.
    pub fn ticked(&self) -> Vec<usize> {
        let items = self.items().iter().enumerate();
        (items.filter(|(_, item)| self.ticked.contains(&key(item))))
            .map(|(i, _)| i)
            .collect()
    }

    /// The chosen snapshot and its place in the listing.
    pub fn chosen(&self) -> Option<(usize, &Item)> {
        let chosen = self.chosen.as_ref()?;
        let mut items = self.items().iter().enumerate();
        items.find(|(_, item)| item.file == chosen.0 && item.name == chosen.1)
    }

    /// How the texts of the chosen one differ.
    pub fn lines(&mut self) -> Option<Arc<Lines>> {
        let (_, item) = self.chosen()?;
        let w = item.waiting()?;
        let Value::Text(new) = &w.new else {
            return None;
        };
        let old: Arc<str> = match &w.old {
            Value::Text(old) => old.clone(),
            Value::None => "".into(),
            _ => return None,
        };
        let (new, key) = (new.clone(), key(item));
        if self.lines.as_ref().is_none_or(|(of, _)| *of != key) {
            self.lines = Some((key, Arc::new(compared(&old, &new))));
        }
        self.lines.as_ref().map(|(_, lines)| lines.clone())
    }

    /// Leave out the area that was typed.
    pub fn ignore_area(&mut self) {
        match area(&self.area) {
            _ if self.leeway.ignored.len() >= MAX_IGNORED => {
                self.error = Some(format!("At most {MAX_IGNORED} areas can be left out."));
            }
            Ok(found) => {
                self.leeway.ignored.push(found);
                self.area.clear();
                self.error = None;
            }
            Err(why) => self.error = Some(why),
        }
    }
}

/// An area that is left out, as it is typed.
pub fn area_text([x, y, right, below]: [u32; 4]) -> String {
    format!("{x}, {y}, {}, {}", right - x, below - y)
}

/// From left, top, width and height to the two corners.
fn area(text: &str) -> Result<[u32; 4], String> {
    let found: Result<Vec<u32>, _> = text.split(',').map(|n| n.trim().parse()).collect();
    match found.ok().and_then(|n| <[u32; 4]>::try_from(n).ok()) {
        Some([x, y, w, h]) if w > 0 && h > 0 => {
            Ok([x, y, x.saturating_add(w), y.saturating_add(h)])
        }
        _ => Err("An area is four numbers: left, top, width, height.".into()),
    }
}

/// The two texts line by line, with a few equal lines around each change.
pub fn compared(old: &str, new: &str) -> Lines {
    let mut out = Lines::default();
    if old.len().max(new.len()) > MAX_TEXT {
        let note = "These values are too long to compare here. Compare Side by Side shows them.";
        out.notes.push(note.into());
        return out;
    }
    let Some(diff) = compare_texts(old, new) else {
        out.notes.push("These values cannot be compared.".into());
        return out;
    };
    let plain = |text: &str| -> Vec<String> {
        let text = text.strip_suffix('\n').unwrap_or(text);
        (text.split('\n'))
            .map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned())
            .collect()
    };
    let (a, b) = (plain(old), plain(new));
    let line = |kind, text: &str| Line {
        kind,
        text: text.to_owned(),
    };
    let same = |out: &mut Lines, from: usize, to: usize, before: bool, after: bool| {
        // Equal lines between two changes, shortened when there are many.
        let to = to.min(b.len());
        let from = from.min(to);
        let (head, tail) = match (before, after) {
            (true, true) => (AROUND, AROUND),
            (true, false) => (AROUND, 0),
            _ => (0, AROUND),
        };
        let all = &b[from..to];
        if all.len() <= head + tail + 1 {
            out.lines.extend(all.iter().map(|l| line(Kind::Same, l)));
            return;
        }
        out.lines
            .extend(all[..head].iter().map(|l| line(Kind::Same, l)));
        let n = all.len() - head - tail;
        out.lines.push(line(Kind::Gap, &format!("{n} equal lines")));
        let rest = &all[all.len() - tail..];
        out.lines.extend(rest.iter().map(|l| line(Kind::Same, l)));
    };
    let mut at = 0;
    for (i, hunk) in diff.hunks.iter().enumerate() {
        same(&mut out, at, hunk.new_start, i > 0, true);
        let gone = a.iter().skip(hunk.old_start).take(hunk.old_len);
        out.lines.extend(gone.map(|l| line(Kind::Old, l)));
        let come = b.iter().skip(hunk.new_start).take(hunk.new_len);
        out.lines.extend(come.map(|l| line(Kind::New, l)));
        at = hunk.new_end();
        if out.lines.len() > MAX_LINES {
            break;
        }
    }
    if out.lines.len() > MAX_LINES {
        out.lines.truncate(MAX_LINES);
        out.notes.push(format!(
            "Only the first {MAX_LINES} lines are shown. Compare Side by Side shows all."
        ));
    } else if !diff.hunks.is_empty() {
        same(&mut out, at, b.len(), true, false);
    }
    if !diff.exact {
        out.notes.push(
            "The values differ in so much that only the whole changed part is marked.".into(),
        );
    }
    if diff.line_endings_differ {
        out.notes.push("The line ends differ.".into());
    }
    if old.ends_with('\n') != new.ends_with('\n') && !old.is_empty() {
        out.notes.push(
            match new.ends_with('\n') {
                true => "The new value ends with a line end, the expected one does not.",
                false => "The expected value ends with a line end, the new one does not.",
            }
            .into(),
        );
    }
    out
}

fn ended(status: TestStatus) -> &'static str {
    match status {
        TestStatus::Skipped => "was skipped",
        TestStatus::Errored => "could not run",
        other => other.label(),
    }
}

/// What is known of a snapshot, each with what it rests on.
pub fn findings(item: &Item, now: u64) -> Vec<String> {
    let mut out = Vec::new();
    match &item.state {
        State::Waiting(w) | State::Inline(w) => {
            if w.old == Value::None {
                out.push("There is no expected value yet.".into());
            }
            if w.same_data {
                out.push("Both hold the same data. Only how it is written differs.".into());
            }
            if let (Value::Bytes(a), Value::Bytes(b)) = (&w.old, &w.new) {
                out.push(format!(
                    "Neither text nor a picture that can be drawn: {a} bytes expected, {b} bytes new."
                ));
            } else if let Value::Bytes(n) = &w.new {
                out.push(format!(
                    "The new value is neither text nor a picture that can be drawn: {n} bytes."
                ));
            }
            if w.received.is_none() && matches!(item.state, State::Waiting(_)) {
                out.push(
                    "The new value was worked out from the difference that the last run printed."
                        .into(),
                );
            }
        }
        State::Unknown => out.push(
            "The last run says that it differs, but not by enough to know the whole new value."
                .into(),
        ),
        State::Accepted => out.push(
            "The expected value is what the last run made. Run the test again to see it pass."
                .into(),
        ),
        State::Lost(Lost::File) => out.push(
            "The test file that it belongs to is not there. It may have another name now.".into(),
        ),
        State::Lost(Lost::Name) => out.push(
            "No test with its name is known. A test that makes names while it runs, or a run that left tests out, looks the same."
                .into(),
        ),
        State::Quiet => {}
    }
    match &item.test {
        None if !matches!(item.state, State::Lost(_)) => {
            out.push("The test that it belongs to is not known.".into());
        }
        None => {}
        Some(t) => {
            let when = t.at.map(|at| age_text(now.saturating_sub(at)));
            let mut text = match (t.status, when) {
                (TestStatus::Unknown, _) => "Its test has not run yet".to_owned(),
                (status, Some(when)) => format!("Its test {} {when}", ended(status)),
                (status, None) => format!("Its test {}", ended(status)),
            };
            if let Some(revision) = &t.revision {
                text.push_str(&format!(", at {}", revision.get(..8).unwrap_or(revision)));
            }
            out.push(text + ".");
            if t.stale && t.status != TestStatus::Unknown {
                out.push("The test file changed after that run.".into());
            }
        }
    }
    out
}

/// What the tool itself has to do, and the command for it.
pub fn by_tool(item: &Item, root: Option<&Path>) -> Option<(&'static str, Option<String>)> {
    let source = (item.source.as_ref())
        .and_then(|(path, _)| root.and_then(|r| path.strip_prefix(r).ok()))
        .and_then(argument);
    let with = |before: &str, after: &str| {
        let file = source.as_ref()?;
        Some(format!("{before} {file} {after}").trim_end().to_owned())
    };
    Some(match (&item.state, item.tool) {
        (State::Inline(_), _) => (
            "The expected value stands in the source file. insta writes it there.",
            Some("cargo insta review".into()),
        ),
        (State::Unknown, Tool::Insta) => (
            "insta writes new values to files when it runs without INSTA_UPDATE=no.",
            Some("cargo insta test --review".into()),
        ),
        (State::Unknown, Tool::Jest | Tool::JestImages) => (
            "Jest can write what the tests of this file make now.",
            with("npx jest", "-u"),
        ),
        (State::Unknown, Tool::Vitest) => (
            "Vitest can write what the tests of this file make now.",
            with("npx vitest run", "-u"),
        ),
        (State::Unknown, Tool::Syrupy) => (
            "syrupy can write what the tests of this file make now.",
            with("pytest", "--snapshot-update"),
        ),
        (State::Lost(_), Tool::Insta) => (
            "insta deletes those that no test uses when it runs all tests.",
            Some("cargo insta test --unreferenced=delete".into()),
        ),
        (State::Lost(_), Tool::Jest) => (
            "Jest removes those that no test uses when it runs all tests.",
            Some("npx jest --ci -u".into()),
        ),
        (State::Lost(_), Tool::Vitest) => (
            "Vitest removes those that no test uses when it runs all tests.",
            Some("npx vitest run -u".into()),
        ),
        (State::Lost(_), Tool::Syrupy) => (
            "syrupy removes those that no test uses when it runs all tests.",
            Some("pytest --snapshot-update".into()),
        ),
        (State::Lost(_), Tool::Verify | Tool::JestImages) => (
            "The tool leaves such files alone. Delete the file when you are sure.",
            None,
        ),
        _ => return None,
    })
}

/// A path for a command that a person pastes into any shell. None when it
/// has something in it that a shell could read in another way.
fn argument(path: &Path) -> Option<String> {
    // With slashes, which every shell and each of the tools takes.
    let parts: Option<Vec<&str>> = path.iter().map(|part| part.to_str()).collect();
    let text = parts?.join("/");
    let plain = |c: char| c.is_alphanumeric() || "_-./@+ ".contains(c);
    if text.is_empty() || text.starts_with('-') || !text.chars().all(plain) {
        return None;
    }
    Some(match text.contains(' ') {
        true => format!("\"{text}\""),
        false => text,
    })
}

/// What was compared of two pictures, and how.
pub fn picture_text(found: &Pictures) -> Vec<String> {
    let size = |p: &ide_core::artifacts::Picture| {
        format!("{} × {}", p.width * p.reduced, p.height * p.reduced)
    };
    let mut out = Vec::new();
    match (&found.old, &found.difference) {
        (None, _) => out.push(format!("New picture, {}.", size(&found.new))),
        (Some(old), None) => out.push(format!(
            "The pictures have different sizes: {} expected, {} new.",
            size(old),
            size(&found.new)
        )),
        (Some(_), Some(d)) => {
            out.push(difference(d));
            let n = found.leeway.ignored.len();
            let areas = match n {
                0 => "no area is left out".to_owned(),
                1 => "1 area is left out".to_owned(),
                n => format!("{n} areas are left out"),
            };
            let channel = match found.leeway.channel {
                0 => "Every difference counts".to_owned(),
                n => format!("A difference of up to {n} of 255 does not count"),
            };
            out.push(format!("{channel}, {areas}."));
        }
    }
    if found.new.reduced > 1 || found.old.as_ref().is_some_and(|o| o.reduced > 1) {
        out.push(
            "The pictures are too large to compare in full and were made smaller first: small differences can be missed."
                .into(),
        );
    }
    let notes = found.old.iter().chain([&found.new]);
    for note in notes.flat_map(|p| &p.notes) {
        out.push(note.clone());
    }
    out
}

fn difference(d: &PictureDifference) -> String {
    let share = d.different as f64 * 100.0 / d.pixels.max(1) as f64;
    let share = match share {
        s if d.different > 0 && s < 0.1 => "under 0.1 %".to_owned(),
        s => format!("{s:.1} %"),
    };
    let mut text = match (d.different, d.left_out) {
        (0, 0) => return "Every pixel is the same.".into(),
        (n, _) => format!("{n} of {} pixels differ ({share})", d.pixels),
    };
    if d.largest > 0 {
        text.push_str(&format!(", at most by {} of 255", d.largest));
    }
    if d.left_out > 0 {
        text.push_str(&format!("; {} more were left out", d.left_out));
    }
    text + "."
}

/// What the window says when it lists nothing.
pub fn nothing(listing: Option<&Listing>, filter: &str, only: bool) -> &'static str {
    match listing {
        None => "Reading the snapshot files…",
        Some(_) if only => "No snapshot of this test is known.",
        Some(l) if !l.items.is_empty() && !filter.trim().is_empty() => "No snapshot fits.",
        Some(_) => {
            "No snapshot files are in the open folders. They are found for insta, Verify, Jest, Vitest, jest-image-snapshot and syrupy."
        }
    }
}
