//! Bookmarks (`sorite.bookmarks-plus`, P4E-036): lines the person marked,
//! with a name, a group, a number and a note if they like, kept per
//! workspace in `<config>/bookmarks.toml`.
//!
//! A bookmark keeps to its line while an open document is edited, and
//! remembers what the line said. When a file was changed elsewhere, the line
//! is found again by that text: where it was, or else the one line that says
//! the same. If no line or more than one does, the bookmark says so and leads
//! to no guessed place. Files that are not open are not read.
//!
//! Nothing is kept in memory while the extension is off. The file stays.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use ide_contracts::Origin;
use ide_text::{AppliedChange, Document};
use serde::{Deserialize, Serialize};

use super::{DocumentId, Ide};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};

pub const EXTENSION: &str = "sorite.bookmarks-plus";
pub const VIEW: &str = "sorite.bookmarks-plus.list";
pub const SHOW: &str = "sorite.bookmarks-plus.show";
pub const TOGGLE: &str = "sorite.bookmarks-plus.toggle";
pub const EDIT: &str = "sorite.bookmarks-plus.edit";
pub const NEXT: &str = "sorite.bookmarks-plus.next";
pub const PREVIOUS: &str = "sorite.bookmarks-plus.previous";
pub const EXPORT: &str = "sorite.bookmarks-plus.export";
pub const IMPORT: &str = "sorite.bookmarks-plus.import";
/// With the digit after it.
pub const GO_TO: &str = "sorite.bookmarks-plus.goTo";
const COMMAND_OWNER: &str = "sorite.bookmarks-plus";

/// File format version this build writes.
const FORMAT: u32 = 1;
/// Workspaces remembered, most recent first.
const MAX_WORKSPACES: usize = 64;
/// Bookmarks per workspace.
pub const MAX_BOOKMARKS: usize = 2_000;
/// Characters kept of a line.
const MAX_TEXT: usize = 200;
/// Characters of a name or a group, and of a note.
pub const MAX_NAME: usize = 100;
pub const MAX_NOTE: usize = 2_000;
/// Lines looked at to find a bookmark's line again.
const MAX_LINES: usize = 500_000;
/// Moved lines are written after this long without another move.
const PAUSE: Duration = Duration::from_secs(2);

pub type BookmarkId = u32;

/// What the person can say about a bookmark.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Words {
    pub name: String,
    pub group: String,
    pub note: String,
    /// 0 to 9: one bookmark of the workspace has it.
    pub number: Option<u8>,
}

impl Words {
    /// Trimmed, on one line but for the note, and no longer than allowed.
    fn kept(mut self) -> Self {
        let line = |s: &str| -> String {
            let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
            s.chars().take(MAX_NAME).collect()
        };
        self.name = line(&self.name);
        self.group = line(&self.group);
        self.note = self.note.trim().chars().take(MAX_NOTE).collect();
        self.number = self.number.filter(|n| *n <= 9);
        self
    }
}

/// Whether the line of a bookmark is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The file has not been open since Sorite started.
    Unread,
    Found,
    /// No line says what it said, or more than one does.
    Lost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub id: BookmarkId,
    pub path: PathBuf,
    /// From 0. Of a lost one: where it was.
    pub line: usize,
    /// What the line says, without the blanks around it.
    pub text: String,
    pub words: Words,
    pub standing: Standing,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    version: u32,
    #[serde(default, rename = "workspace")]
    workspaces: Vec<Workspace>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Workspace {
    root: PathBuf,
    #[serde(default, rename = "bookmark")]
    bookmarks: Vec<Saved>,
}

/// From 1, as people count lines.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    /// Relative to the workspace's first folder when inside it.
    path: PathBuf,
    line: u32,
    #[serde(default)]
    text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    number: Option<u8>,
}

/// A list of bookmarks to give to someone.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shared {
    sorite_bookmarks: u32,
    #[serde(default, rename = "bookmark")]
    bookmarks: Vec<SharedBookmark>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SharedBookmark {
    /// The name of the folder, where the workspace has more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
    /// In the folder, with `/`.
    path: String,
    line: u32,
    #[serde(default)]
    text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    note: String,
}

#[derive(Debug, Default)]
pub(crate) struct Bookmarks {
    /// The extension is on.
    on: bool,
    /// The workspace's first folder: whose bookmarks these are.
    primary: Option<PathBuf>,
    file: File,
    /// The file could not be read or is newer: never written over.
    read_only: Option<String>,
    /// By file and line.
    list: Vec<Bookmark>,
    next_id: BookmarkId,
    /// Counts every change that is seen.
    generation: u64,
    /// The revision of each open document that the lines are right for.
    seen: HashMap<DocumentId, u64>,
    /// Bookmarks whose line was edited, or has to be looked for.
    touched: HashSet<BookmarkId>,
    search: HashSet<BookmarkId>,
    /// Lines moved since the file was written.
    unsaved: Option<Instant>,
    problem: Option<String>,
}

/// A line as a bookmark remembers it.
fn said(line: &str) -> String {
    line.trim().chars().take(MAX_TEXT).collect()
}

fn line_text(text: &Document, line: usize) -> Option<String> {
    (line < text.len_lines()).then(|| {
        // Only what can be remembered of a long line, and its indentation.
        let line = text.line(line).into_iter().flat_map(|l| l.chars());
        let start: String = line
            .skip_while(|c| c.is_whitespace())
            .take(MAX_TEXT)
            .collect();
        said(&start)
    })
}

/// The one line that says `text`, the line it was on first.
fn find(text: &Document, line: usize, what: &str) -> Option<usize> {
    if line_text(text, line).as_deref() == Some(what) {
        return Some(line);
    }
    if what.is_empty() {
        return None;
    }
    let lines = 0..text.len_lines().min(MAX_LINES);
    let mut all = lines.filter(|l| line_text(text, *l).as_deref() == Some(what));
    let first = all.next()?;
    all.next().is_none().then_some(first)
}

/// What a change does to a line.
enum Moved {
    To(usize),
    /// The line itself was changed.
    Edited(usize),
    /// The line went away whole.
    Gone(usize),
}

fn moved(line: usize, c: &AppliedChange) -> Moved {
    let (start, old, new) = (c.start_position, c.old_end_position, c.new_end_position);
    if line < start.line {
        return Moved::To(line);
    }
    if line > old.line {
        return Moved::To(line - old.line + new.line);
    }
    let whole = |p: ide_text::ByteTextPosition| p.byte_column == 0;
    if start.line == old.line {
        // Lines put in front of the line move it down.
        return if whole(start) && whole(old) && new.line > start.line && whole(new) {
            Moved::To(new.line)
        } else if whole(start) && whole(old) && new.line > start.line {
            Moved::Edited(new.line)
        } else {
            Moved::Edited(line)
        };
    }
    if line == old.line {
        return if whole(old) && whole(new) {
            Moved::To(new.line)
        } else {
            Moved::Edited(new.line)
        };
    }
    if line == start.line && !whole(start) {
        return Moved::Edited(line);
    }
    Moved::Gone(start.line)
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Bookmarks".into(),
        icon: Some("bookmark".into()),
        default_dock: Dock::Bottom,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

fn commands() -> Vec<CommandDescriptor> {
    let command = |id: &str, title: &str, key: Option<&str>| {
        let c = CommandDescriptor::frontend(COMMAND_OWNER, id, title, "Bookmarks", &[]);
        match key {
            Some(key) => c.with_default_shortcut(key),
            None => c,
        }
    };
    let mut all = vec![
        command(SHOW, "Show Bookmarks", None),
        command(TOGGLE, "Toggle Bookmark", Some("Ctrl+Alt+K")),
        command(EDIT, "Name Bookmark…", None),
        command(NEXT, "Go to Next Bookmark", Some("Ctrl+Alt+N")),
        command(PREVIOUS, "Go to Previous Bookmark", Some("Ctrl+Alt+P")),
        command(EXPORT, "Export Bookmarks to New File", None),
        command(IMPORT, "Import Bookmarks from Open File", None),
    ];
    for n in 0..=9 {
        all.push(command(
            &format!("{GO_TO}{n}"),
            &format!("Go to Bookmark {n}"),
            None,
        ));
    }
    all
}

impl Bookmarks {
    fn load(&mut self, path: &Path, primary: Option<PathBuf>) {
        *self = Self {
            on: true,
            primary,
            generation: self.generation + 1,
            next_id: self.next_id,
            ..Self::default()
        };
        let refuse = |why: String| {
            log::warn!("bookmarks: {why}");
            Some(format!(
                "{why} Bookmarks are not saved until that is put right."
            ))
        };
        match crate::breakpoints::read_small(path) {
            Ok(None) => {}
            Ok(Some(text)) => match toml::from_str::<File>(&text) {
                Ok(file) if file.version > FORMAT => {
                    let why = format!("{} is from a newer Sorite.", path.display());
                    self.read_only = refuse(why);
                    self.file = file;
                }
                Ok(file) => self.file = file,
                Err(e) => {
                    let why = format!("{} cannot be read: {}.", path.display(), e.message());
                    self.read_only = refuse(why);
                }
            },
            Err(e) => self.read_only = refuse(format!("{e}.")),
        }
        let Some(root) = self.primary.clone() else {
            return;
        };
        let saved = self.file.workspaces.iter().find(|w| w.root == root);
        let saved = saved.map(|w| w.bookmarks.clone()).unwrap_or_default();
        for b in saved.into_iter().take(MAX_BOOKMARKS) {
            let Some(line) = (b.line as usize).checked_sub(1) else {
                continue;
            };
            let words = Words {
                name: b.name,
                group: b.group,
                note: b.note,
                number: b.number,
            };
            // An absolute path stays as it is.
            self.add(
                root.join(b.path),
                line,
                said(&b.text),
                words,
                Standing::Unread,
            );
        }
        self.sort();
    }

    fn add(
        &mut self,
        path: PathBuf,
        line: usize,
        text: String,
        words: Words,
        standing: Standing,
    ) -> BookmarkId {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let mut words = words.kept();
        if words.number.is_some() && self.list.iter().any(|b| b.words.number == words.number) {
            words.number = None;
        }
        self.list.push(Bookmark {
            id,
            path,
            line,
            text,
            words,
            standing,
        });
        id
    }

    fn sort(&mut self) {
        self.list
            .sort_by(|a, b| (&a.path, a.line, a.id).cmp(&(&b.path, b.line, b.id)));
        self.generation += 1;
    }

    fn save(&mut self, path: &Path) {
        self.unsaved = None;
        let Some(root) = self.primary.clone().filter(|_| self.read_only.is_none()) else {
            return;
        };
        let bookmarks: Vec<Saved> = self
            .list
            .iter()
            .map(|b| Saved {
                path: b
                    .path
                    .strip_prefix(&root)
                    .map_or_else(|_| b.path.clone(), Path::to_path_buf),
                line: u32::try_from(b.line + 1).unwrap_or(u32::MAX),
                text: b.text.clone(),
                name: b.words.name.clone(),
                group: b.words.group.clone(),
                note: b.words.note.clone(),
                number: b.words.number,
            })
            .collect();
        self.file.version = FORMAT;
        self.file.workspaces.retain(|w| w.root != root);
        if !bookmarks.is_empty() {
            self.file
                .workspaces
                .insert(0, Workspace { root, bookmarks });
        }
        self.file.workspaces.truncate(MAX_WORKSPACES);
        let written = toml::to_string(&self.file)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                crate::config::write_config_file(path, &text).map_err(|e| e.to_string())
            });
        self.problem = written.err().map(|e| {
            log::warn!("bookmarks: {e}");
            format!("Bookmarks could not be saved: {e}.")
        });
    }
}

impl Ide {
    /// Register the view and the commands while the extension is on, and
    /// forget everything when it goes. Its file stays.
    pub(crate) fn bookmarks_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.bookmarks.on {
            return;
        }
        if want {
            for err in self.register_commands(commands()) {
                debug_assert!(false, "Bookmarks command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Bookmarks view: {err}");
            }
            let primary = self.bookmarks_primary();
            self.bookmarks.load(&self.paths.bookmarks(), primary);
        } else {
            self.bookmarks_write_moves();
            self.unregister_first_party_presentation(VIEW);
            for command in commands() {
                let owner = CommandSource::Frontend(COMMAND_OWNER.into());
                self.unregister_command(&command.id, &owner);
            }
            self.bookmarks = Bookmarks::default();
        }
    }

    fn bookmarks_primary(&self) -> Option<PathBuf> {
        self.roots().first().map(|r| r.root().to_path_buf())
    }

    /// The open folders changed: the bookmarks are those of the first.
    pub(crate) fn bookmarks_roots_changed(&mut self) {
        let primary = self.bookmarks_primary();
        if self.bookmarks.on && primary != self.bookmarks.primary {
            self.bookmarks_write_moves();
            self.bookmarks.load(&self.paths.bookmarks(), primary);
        }
    }

    fn bookmarks_write_moves(&mut self) {
        if self.bookmarks.unsaved.is_some() {
            let path = self.paths.bookmarks();
            self.bookmarks.save(&path);
        }
    }

    fn bookmarks_changed(&mut self) {
        self.bookmarks.sort();
        let path = self.paths.bookmarks();
        self.bookmarks.save(&path);
    }

    /// The bookmarks of the workspace, by file and line.
    pub fn bookmarks(&self) -> &[Bookmark] {
        &self.bookmarks.list
    }

    /// Changes with every change of [`Ide::bookmarks`].
    pub fn bookmarks_generation(&self) -> u64 {
        self.bookmarks.generation
    }

    /// Why bookmarks are not saved.
    pub fn bookmarks_problem(&self) -> Option<&str> {
        let b = &self.bookmarks;
        b.read_only.as_deref().or(b.problem.as_deref())
    }

    pub fn bookmark(&self, id: BookmarkId) -> Option<&Bookmark> {
        self.bookmarks.list.iter().find(|b| b.id == id)
    }

    /// The bookmark on a line of a document.
    pub fn bookmark_at(&self, doc: DocumentId, line: usize) -> Option<&Bookmark> {
        let path = &self.documents.get(&doc)?.path;
        let mut all = self.bookmarks.list.iter();
        all.find(|b| b.line == line && b.standing != Standing::Lost && b.path == *path)
    }

    /// The marked lines of a file, in order, with the number of each.
    pub fn bookmark_lines(&self, path: &Path) -> Vec<(usize, Option<u8>)> {
        let list = &self.bookmarks.list;
        let from = list.partition_point(|b| b.path.as_path() < path);
        list[from..]
            .iter()
            .take_while(|b| b.path == path)
            .filter(|b| b.standing != Standing::Lost)
            .map(|b| (b.line, b.words.number))
            .collect()
    }

    /// Mark a line, or take the mark off. Returns the new bookmark.
    ///
    /// # Errors
    ///
    /// Without an open folder, for a document without a file, and past
    /// [`MAX_BOOKMARKS`].
    pub fn toggle_bookmark(
        &mut self,
        doc: DocumentId,
        line: usize,
    ) -> Result<Option<BookmarkId>, String> {
        if let Some(id) = self.bookmark_at(doc, line).map(|b| b.id) {
            self.remove_bookmark(id);
            return Ok(None);
        }
        if !self.bookmarks.on {
            return Err("Bookmarks Plus is off.".into());
        }
        if self.bookmarks.primary.is_none() {
            return Err("Open a folder first: bookmarks belong to one.".into());
        }
        if self.bookmarks.list.len() >= MAX_BOOKMARKS {
            return Err(format!(
                "A workspace has at most {MAX_BOOKMARKS} bookmarks."
            ));
        }
        let d = self.documents.get(&doc).ok_or("There is no open file.")?;
        if d.untitled {
            return Err("Save the file first: a bookmark belongs to a file.".into());
        }
        let text = line_text(&d.text, line).ok_or("There is no such line.")?;
        let (path, revision) = (d.path.clone(), d.revision().0);
        let b = &mut self.bookmarks;
        b.seen.entry(doc).or_insert(revision);
        let id = b.add(path, line, text, Words::default(), Standing::Found);
        self.bookmarks_changed();
        Ok(Some(id))
    }

    pub fn remove_bookmark(&mut self, id: BookmarkId) {
        self.remove_bookmarks(&[id]);
    }

    pub fn remove_bookmarks(&mut self, ids: &[BookmarkId]) {
        let before = self.bookmarks.list.len();
        self.bookmarks.list.retain(|b| !ids.contains(&b.id));
        if self.bookmarks.list.len() != before {
            self.bookmarks_changed();
        }
    }

    /// Change what is said about a bookmark. Its number is taken from the
    /// one that had it.
    pub fn describe_bookmark(&mut self, id: BookmarkId, words: Words) {
        let words = words.kept();
        let list = &mut self.bookmarks.list;
        let Some(at) = list.iter().position(|b| b.id == id) else {
            return;
        };
        if list[at].words == words {
            return;
        }
        for b in list.iter_mut() {
            if words.number.is_some() && b.words.number == words.number {
                b.words.number = None;
            }
        }
        list[at].words = words;
        self.bookmarks_changed();
    }

    /// The bookmark after (or before) a place, round and round. Lost ones
    /// are left out.
    pub fn next_bookmark(
        &self,
        from: Option<(DocumentId, usize)>,
        forward: bool,
    ) -> Option<BookmarkId> {
        let at = from.and_then(|(doc, line)| Some((&self.documents.get(&doc)?.path, line)));
        let found = self.bookmarks.list.iter();
        let found: Vec<_> = found.filter(|b| b.standing != Standing::Lost).collect();
        let beyond = |b: &&&Bookmark| match at {
            None => true,
            Some(at) if forward => (&b.path, b.line) > at,
            Some(at) => (&b.path, b.line) < at,
        };
        let next = if forward {
            found.iter().find(beyond).or(found.first())
        } else {
            found.iter().rev().find(beyond).or(found.last())
        };
        next.map(|b| b.id)
    }

    /// A document was changed, step by step: its bookmarks keep to their
    /// lines.
    pub(crate) fn bookmarks_follow(&mut self, doc: DocumentId, changes: &[AppliedChange]) {
        let b = &mut self.bookmarks;
        if b.list.is_empty() {
            return;
        }
        let Some(d) = self.documents.get(&doc) else {
            return;
        };
        let Some(seen) = b.seen.get_mut(&doc) else {
            return;
        };
        *seen = d.revision().0;
        let mut moves = false;
        for mark in b.list.iter_mut().filter(|m| m.path == d.path) {
            for change in changes {
                if mark.standing == Standing::Lost {
                    // It may have come back, with an undo for one.
                    if !mark.text.is_empty() && change.inserted_text.contains(&mark.text) {
                        b.search.insert(mark.id);
                    }
                    continue;
                }
                let line = match moved(mark.line, change) {
                    Moved::To(line) => line,
                    Moved::Edited(line) => {
                        b.touched.insert(mark.id);
                        line
                    }
                    Moved::Gone(line) => {
                        b.search.insert(mark.id);
                        line
                    }
                };
                moves |= line != mark.line;
                mark.line = line;
            }
        }
        if moves || !b.touched.is_empty() || !b.search.is_empty() {
            b.unsaved = Some(Instant::now());
            b.generation += 1;
        }
    }

    /// Look at the documents that were opened or read again, and write
    /// moved lines once it is quiet.
    /// Look now for the bookmarks of a document that was just opened,
    /// rather than with the next [`Ide::poll_events`].
    pub fn find_bookmarks(&mut self) {
        self.bookmarks_tick(Instant::now());
    }

    pub(crate) fn bookmarks_tick(&mut self, now: Instant) {
        let b = &mut self.bookmarks;
        if b.list.is_empty() {
            b.seen.clear();
            return;
        }
        b.seen.retain(|id, _| self.documents.contains_key(id));
        let mut looked: BTreeMap<&Path, &Document> = BTreeMap::new();
        for (id, d) in &self.documents {
            let fresh = b.seen.insert(*id, d.revision().0) != Some(d.revision().0);
            let marks = || b.list.iter().filter(|m| m.path == d.path);
            if fresh {
                // An edited line of a text that was then read again is
                // looked for by what it said before.
                b.search.extend(marks().map(|m| m.id));
            }
            let due = |m: &Bookmark| b.search.contains(&m.id) || b.touched.contains(&m.id);
            if marks().any(due) {
                looked.insert(&d.path, &d.text);
            }
        }
        if !looked.is_empty() {
            let mut changed = false;
            for m in &mut b.list {
                let Some(text) = looked.get(m.path.as_path()) else {
                    continue;
                };
                let (line, standing, says) = if b.search.contains(&m.id) {
                    match find(text, m.line, &m.text) {
                        Some(line) => (line, Standing::Found, m.text.clone()),
                        None => (m.line, Standing::Lost, m.text.clone()),
                    }
                } else if b.touched.contains(&m.id) {
                    let says = line_text(text, m.line).unwrap_or_default();
                    // Enter in the blanks before the text leaves an empty
                    // line: the text is what was marked.
                    let fled = says.is_empty() && !m.text.is_empty();
                    match fled.then(|| find(text, m.line, &m.text)).flatten() {
                        Some(line) => (line, m.standing, m.text.clone()),
                        None => (m.line, m.standing, says),
                    }
                } else {
                    continue;
                };
                if (line, standing, &says) != (m.line, m.standing, &m.text) {
                    changed |= line != m.line || says != m.text;
                    (m.line, m.standing, m.text) = (line, standing, says);
                }
            }
            b.search.clear();
            b.touched.clear();
            b.sort();
            if changed {
                b.unsaved.get_or_insert(now);
            }
        }
        if b.unsaved
            .is_some_and(|since| now.saturating_duration_since(since) >= PAUSE)
        {
            self.bookmarks_write_moves();
        }
    }

    /// A file or folder was renamed or moved in Sorite.
    pub(crate) fn bookmarks_moved(&mut self, from: &Path, to: &Path) {
        let mut any = false;
        for b in &mut self.bookmarks.list {
            if let Ok(rest) = b.path.strip_prefix(from) {
                b.path = if rest.as_os_str().is_empty() {
                    to.to_path_buf()
                } else {
                    to.join(rest)
                };
                any = true;
            }
        }
        if any {
            self.bookmarks_changed();
        }
    }

    /// Write the bookmarks, or those of one group, as a text to share: a new
    /// document that the person saves where they like. Returns it with how
    /// many were left out because their file is in no open folder.
    ///
    /// # Errors
    ///
    /// When there is nothing to write.
    pub fn export_bookmarks(&mut self, group: Option<&str>) -> Result<(DocumentId, usize), String> {
        let roots = self.roots();
        let many = roots.len() > 1;
        let wanted = |b: &&Bookmark| group.is_none_or(|g| b.words.group == g);
        let chosen: Vec<_> = self.bookmarks.list.iter().filter(wanted).collect();
        let bookmarks: Vec<SharedBookmark> = chosen
            .iter()
            .filter_map(|b| {
                let root = roots.iter().find(|r| b.path.starts_with(r.root()))?;
                let inside = b.path.strip_prefix(root.root()).ok()?;
                let parts: Option<Vec<&str>> = inside
                    .components()
                    .map(|c| c.as_os_str().to_str())
                    .collect();
                Some(SharedBookmark {
                    folder: if many { folder_name(root.root()) } else { None },
                    path: parts?.join("/"),
                    line: u32::try_from(b.line + 1).ok()?,
                    text: b.text.clone(),
                    name: b.words.name.clone(),
                    group: b.words.group.clone(),
                    note: b.words.note.clone(),
                })
            })
            .collect();
        if bookmarks.is_empty() {
            return Err("There is no bookmark to export.".into());
        }
        let left = chosen.len() - bookmarks.len();
        let shared = Shared {
            sorite_bookmarks: FORMAT,
            bookmarks,
        };
        let text = toml::to_string(&shared).map_err(|e| e.to_string())?;
        Ok((self.new_untitled_as(&text, "toml"), left))
    }

    /// Add the bookmarks that a document lists. All or none: a list with a
    /// wrong entry changes nothing. What is there already stays as it is.
    /// Returns how many are new.
    ///
    /// # Errors
    ///
    /// When the document is no such list, names a place outside the open
    /// folders, or has too many.
    pub fn import_bookmarks(&mut self, doc: DocumentId) -> Result<usize, String> {
        if !self.bookmarks.on || self.bookmarks.primary.is_none() {
            return Err("Open a folder first: bookmarks belong to one.".into());
        }
        let d = self.documents.get(&doc).ok_or("There is no open file.")?;
        if d.text.len_bytes() as u64 > crate::breakpoints::MAX_FILE_BYTES {
            return Err("This file is too large for a list of bookmarks.".into());
        }
        let shared: Shared = toml::from_str(&d.text.text())
            .map_err(|e| format!("This is no list of bookmarks: {}.", e.message()))?;
        if shared.sorite_bookmarks != FORMAT {
            let found = shared.sorite_bookmarks;
            return Err(format!(
                "This list has format {found}, and Sorite reads {FORMAT}."
            ));
        }
        let mut new: Vec<(PathBuf, usize, String, Words)> = Vec::new();
        for (i, b) in shared.bookmarks.into_iter().enumerate() {
            let wrong = |why: &str| format!("Bookmark {} of the list {why}.", i + 1);
            let line = (b.line as usize)
                .checked_sub(1)
                .ok_or_else(|| wrong("has line 0"))?;
            let inside = Path::new(&b.path);
            let plain = inside
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
            if b.path.is_empty() || b.path.contains('\\') || !plain {
                return Err(wrong("names a place outside the folder"));
            }
            let mut roots = self.roots().iter().map(|r| r.root());
            let root = match &b.folder {
                None => roots.next(),
                Some(name) => roots.find(|r| folder_name(r).as_ref() == Some(name)),
            };
            let root = root.ok_or_else(|| wrong("names a folder that is not open"))?;
            let path = root.join(inside);
            let words = Words {
                name: b.name,
                group: b.group,
                note: b.note,
                number: None,
            };
            let text = said(&b.text);
            let known = self.bookmarks.list.iter();
            let known = known.map(|k| (&k.path, k.line)).collect::<HashSet<_>>();
            if !known.contains(&(&path, line))
                && !new.iter().any(|(p, l, ..)| (p, *l) == (&path, line))
            {
                new.push((path, line, text, words));
            }
        }
        if self.bookmarks.list.len() + new.len() > MAX_BOOKMARKS {
            return Err(format!(
                "A workspace has at most {MAX_BOOKMARKS} bookmarks."
            ));
        }
        let count = new.len();
        for (path, line, text, words) in new {
            let b = &mut self.bookmarks;
            b.add(path, line, text, words, Standing::Unread);
        }
        // Open files are looked at again.
        self.bookmarks.seen.clear();
        self.bookmarks_changed();
        Ok(count)
    }
}

fn folder_name(root: &Path) -> Option<String> {
    Some(root.file_name()?.to_str()?.to_owned())
}
