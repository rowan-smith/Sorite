//! Style sheets of the open folders (P4E-045, `sorite.css-explorer`).
//!
//! When a person asks, the style sheets and the pages and code that name
//! classes are read on a worker and brought together ([`joined`]). Nothing
//! is compiled, no configuration is run and nothing watches: what a browser
//! shows depends on the page, which nobody has here.
//!
//! A variable can get another name everywhere. That is a proposal, which
//! the person reviews like every other.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ide_contracts::Origin;
use ide_languages::stylesheets::{self, Dialect, Sheet, names};

use super::{Ide, IdeEvent, Notice};
use crate::background::{Job, JobId, Outcome};
use crate::code_health::is_vendored;
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::DocumentId;
use crate::frameworks::Place;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::search::{SearchLimits, SearchOutput};
use crate::transaction::{
    ChangeKind, ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange,
};

pub mod joined;

pub use ide_languages::stylesheets::Made;
pub use joined::{
    Class, Definition, Explored, Imported, Kind, Rule, SheetFile, Spot, Use, Variable, colour_of,
};
use joined::{Joining, ReadPage, ReadSheet};

/// The bundled extension that the window belongs to.
pub const EXTENSION: &str = "sorite.css-explorer";
pub const VIEW: &str = "sorite.css-explorer.sheets";
/// Opens the window and reads.
pub const SHOW: &str = "sorite.css-explorer.show";
/// Shows the variable or class at the caret.
pub const SHOW_THIS: &str = "sorite.css-explorer.show-this";
const COMMANDS: [(&str, &str, &str); 2] = [
    (SHOW, "Show Style Sheets", "View"),
    (SHOW_THIS, "Show This Variable or Class", "Navigate"),
];

const MAX_LISTED: usize = 100_000;
pub const MAX_SHEETS: usize = 5_000;
pub const MAX_PAGES: usize = 20_000;
/// Larger files are not read.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Files that one rename changes.
const MAX_RENAMED: usize = 500;

/// What was found, with where the files are.
#[derive(Debug, PartialEq)]
pub struct Known {
    pub all: Explored,
    /// One for each of `all.files`.
    pub paths: Vec<PathBuf>,
    pub roots: Vec<PathBuf>,
    /// Files that could not be read, or are too large.
    pub unread: usize,
    pub cut: Option<&'static str>,
}

impl Known {
    pub fn place(&self, at: &Spot, name: &str) -> Place {
        Place {
            path: self.paths[at.file].clone(),
            line: at.line,
            character: at.character,
            name: name.into(),
        }
    }

    /// The variables and classes that `name` in `file` means.
    fn meant(&self, name: &str, file: &Path) -> Option<Wanted> {
        let file = self.paths.iter().position(|p| p == file);
        if name.starts_with(['-', '$', '@']) && !name.starts_with("-.") {
            let all = self.all.variables.iter().enumerate();
            let fits: Vec<usize> = all
                .filter(|(_, v)| v.name == name)
                .map(|(n, _)| n)
                .collect();
            // `$x` of this file, when it has one.
            let here = |n: &&usize| {
                let v = &self.all.variables[**n];
                v.file.is_none() || v.file == file || v.uses.iter().any(|u| Some(u.at.file) == file)
            };
            let own: Vec<usize> = fits.iter().filter(here).copied().collect();
            let variables = if own.is_empty() { fits } else { own };
            return (!variables.is_empty()).then(|| Wanted {
                name: name.into(),
                variables,
                classes: Vec::new(),
            });
        }
        let name = name.trim_start_matches('.');
        let all = self.all.classes.iter().enumerate();
        let classes: Vec<usize> = all
            .filter(|(_, c)| c.name == name)
            .map(|(n, _)| n)
            .collect();
        (!classes.is_empty()).then(|| Wanted {
            name: name.into(),
            variables: Vec::new(),
            classes,
        })
    }
}

/// What the caret asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub name: String,
    /// Indexes into [`Explored::variables`].
    pub variables: Vec<usize>,
    /// Indexes into [`Explored::classes`].
    pub classes: Vec<usize>,
}

pub(crate) enum Work {
    Read(Box<Reading>),
    Rename(Box<Renaming>),
}

pub(crate) struct Reading {
    listing: crate::search::SearchJob,
    roots: Vec<PathBuf>,
    open: HashMap<PathBuf, String>,
    stop: Arc<AtomicBool>,
}

pub(crate) struct Renaming {
    known: Arc<Known>,
    variable: usize,
    to: String,
    /// The open ones of the files that change.
    open: HashMap<PathBuf, (ChangeTarget, String)>,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work").finish_non_exhaustive()
    }
}

#[derive(Debug)]
enum Found {
    Read(Result<Known, String>),
    Renamed(Result<EditProposal, String>),
}

#[derive(Debug)]
pub(crate) struct Done {
    stop: Arc<AtomicBool>,
    found: Found,
}

pub(crate) fn stopped(stop: &AtomicBool) -> Result<(), String> {
    match stop.load(Ordering::Relaxed) {
        true => Err("Stopped.".into()),
        false => Ok(()),
    }
}

pub(crate) fn ending(path: &Path) -> String {
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    ending.to_ascii_lowercase()
}

/// Whether components of this kind have `<style>`.
fn has_styles(ending: &str) -> bool {
    matches!(
        ending,
        "vue" | "svelte" | "astro" | "html" | "htm" | "razor" | "cshtml" | "php"
    )
}

impl Work {
    pub(crate) fn run(self) -> Done {
        let (found, stop) = match self {
            Work::Read(work) => (Found::Read(work.read()), work.stop),
            Work::Rename(work) => (Found::Renamed(work.proposal()), work.stop),
        };
        Done { stop, found }
    }
}

/// Where the lines of a text begin, and how far its bytes are ahead of its
/// UTF-16 units. A sheet that was made small is one line, so a place in it
/// must not be found by counting from the line's begin.
#[derive(Debug)]
pub(crate) struct Lines {
    begins: Vec<usize>,
    /// After each character that is not ASCII: the byte, and how many bytes
    /// more than units there are up to it.
    ahead: Vec<(usize, usize)>,
}

impl Lines {
    pub(crate) fn new(text: &str) -> Self {
        let after = text.match_indices('\n').map(|(n, _)| n + 1);
        let mut more = 0;
        let wide = text.char_indices().filter(|(_, c)| !c.is_ascii());
        let ahead = wide.map(|(n, c)| {
            more += c.len_utf8() - c.len_utf16();
            (n + c.len_utf8(), more)
        });
        Self {
            ahead: ahead.collect(),
            begins: std::iter::once(0).chain(after).collect(),
        }
    }

    /// Line and UTF-16 character of a byte.
    pub(crate) fn place(&self, byte: usize) -> (u32, u32) {
        let line = self.begins.partition_point(|b| *b <= byte) - 1;
        let character = self.units(byte) - self.units(self.begins[line]);
        (
            u32::try_from(line).unwrap_or(u32::MAX),
            u32::try_from(character).unwrap_or(u32::MAX),
        )
    }

    /// UTF-16 units up to a byte.
    fn units(&self, byte: usize) -> usize {
        let before = self.ahead.partition_point(|(at, _)| *at <= byte);
        byte - before.checked_sub(1).map_or(0, |n| self.ahead[n].1)
    }
}

/// The text of a file, for the places in it. Kept only where it has any.
type Texts = Vec<Option<(String, Lines)>>;

fn spot(texts: &Texts, file: usize, at: &Range<usize>) -> (u32, u32) {
    let Some((_, lines)) = &texts[file] else {
        return (0, 0);
    };
    lines.place(at.start)
}

fn moved(sheet: &mut Sheet, by: usize) {
    let shift = |at: &mut Range<usize>| *at = at.start + by..at.end + by;
    sheet.defined.iter_mut().for_each(|d| shift(&mut d.at));
    sheet.reads.iter_mut().for_each(|r| shift(&mut r.at));
    sheet.classes.iter_mut().for_each(|c| shift(&mut c.at));
    sheet.taken.iter_mut().for_each(|t| shift(&mut t.at));
    sheet.imports.iter_mut().for_each(|i| shift(&mut i.at));
    sheet.layers.iter_mut().for_each(|(_, at)| shift(at));
    sheet.conditions.iter_mut().for_each(|(_, at)| shift(at));
    if let Some((_, at)) = &mut sheet.broken {
        *at += by;
    }
}

impl Reading {
    fn read(&self) -> Result<Known, String> {
        let SearchOutput::Files(listed, more, _) = self.listing.run() else {
            return Err("The files could not be listed.".into());
        };
        let mut cut = more.map(|_| "There are more files than are listed.");
        let (mut sheets, mut pages) = (Vec::new(), Vec::new());
        for path in &listed {
            let Some(root) = (self.roots.iter())
                .filter(|r| path.starts_with(r))
                .max_by_key(|r| r.as_os_str().len())
            else {
                continue;
            };
            let within = path.strip_prefix(root).unwrap_or(path);
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if is_vendored(within) || name.contains(".min.") {
                continue;
            }
            let ending = ending(path);
            let label = within.to_string_lossy().replace('\\', "/");
            let label = match self.roots.len() {
                1 => label,
                _ => {
                    let root = root.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    format!("{root}/{label}")
                }
            };
            if Dialect::of(&ending).is_some() {
                sheets.push((label, path.clone(), ending));
            } else if names::PAGES.contains(&ending.as_str()) {
                pages.push((label, path.clone(), ending));
            }
        }
        if sheets.len() > MAX_SHEETS || pages.len() > MAX_PAGES {
            cut = Some("There are more files than are read.");
            sheets.truncate(MAX_SHEETS);
            pages.truncate(MAX_PAGES);
        }
        let count = sheets.len();
        let mut all = sheets;
        all.append(&mut pages);
        let mut unread = 0;
        let mut texts: Texts = Vec::with_capacity(all.len());
        for (_, path, _) in &all {
            stopped(&self.stop)?;
            let text = match self.open.get(path) {
                Some(text) => Some(text.clone()),
                None => ide_languages::support::read_small_file(path, MAX_BYTES),
            };
            let text = text.filter(|t| !t.contains('\0'));
            unread += usize::from(text.is_none());
            texts.push(text.map(|t| {
                let lines = Lines::new(&t);
                (t, lines)
            }));
        }
        let mut read_sheets = Vec::new();
        for (file, (_, path, ending)) in all.iter().enumerate() {
            stopped(&self.stop)?;
            let Some((text, _)) = &texts[file] else {
                continue;
            };
            if let Some(dialect) = Dialect::of(ending) {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                read_sheets.push(ReadSheet {
                    file,
                    sheet: stylesheets::read(text, dialect),
                    own: name.contains(".module."),
                });
            } else if has_styles(ending) {
                for (at, dialect, own) in stylesheets::blocks(text) {
                    let mut sheet = stylesheets::read(&text[at.clone()], dialect);
                    moved(&mut sheet, at.start);
                    read_sheets.push(ReadSheet { file, sheet, own });
                }
            }
        }
        let classes: HashSet<&str> = (read_sheets.iter())
            .flat_map(|s| s.sheet.classes.iter())
            .map(|c| c.name.as_str())
            .collect();
        let mut read_pages = Vec::new();
        for (file, entry) in texts.iter().enumerate().skip(count) {
            stopped(&self.stop)?;
            let Some((text, _)) = entry else { continue };
            let words: BTreeSet<String> = (names::words(text))
                .filter(|w| classes.contains(w))
                .map(str::to_owned)
                .collect();
            read_pages.push(ReadPage {
                file,
                names: names::read(text),
                words,
            });
        }
        let (files, paths) = all
            .into_iter()
            .map(|(label, path, _)| (label, path))
            .unzip();
        let all = Joining {
            files,
            sheets: read_sheets,
            pages: read_pages,
            spot: &|file, at| spot(&texts, file, at),
        }
        .join();
        Ok(Known {
            all,
            paths,
            roots: self.roots.clone(),
            unread,
            cut,
        })
    }
}

/// What `name` can become, or why not.
fn new_name(variable: &Variable, to: &str) -> Result<String, String> {
    let to = to.trim();
    let sign = match variable.name.starts_with("--") {
        true => "--",
        false => &variable.name[..1],
    };
    let bare = to.strip_prefix(sign).unwrap_or(to);
    let good = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let first = bare.chars().next();
    if first.is_none() || !bare.chars().all(good) {
        return Err("A name has letters, digits, - and _ only.".into());
    }
    if sign != "--" && first.is_some_and(|c| c.is_ascii_digit()) {
        return Err("This name cannot begin with a digit.".into());
    }
    Ok(format!("{sign}{bare}"))
}

/// Goes through a text from one place to the next. Lines are counted, and
/// not bytes: the text may have other line ends than the file that was read.
struct Walk<'a> {
    text: &'a str,
    /// The byte where it is, and that place as line and character.
    at: usize,
    line: u32,
    character: u32,
}

impl Walk<'_> {
    /// The byte where `spot` is, which is not before the last one.
    fn to(&mut self, spot: &Spot) -> usize {
        while self.line < spot.line {
            match self.text[self.at..].find('\n') {
                Some(n) => self.at += n + 1,
                None => {
                    self.at = self.text.len();
                    return self.at;
                }
            }
            self.line += 1;
            self.character = 0;
        }
        for c in self.text[self.at..].chars() {
            if self.character >= spot.character {
                break;
            }
            self.character += if c.len_utf16() == 2 { 2 } else { 1 };
            self.at += c.len_utf8();
        }
        self.at
    }
}

impl Renaming {
    fn proposal(&self) -> Result<EditProposal, String> {
        let all = &self.known.all;
        let variable = &all.variables[self.variable];
        let mut spots: Vec<&Spot> = (variable.definitions.iter())
            .map(|d| &all.definitions[*d].at)
            .chain(variable.uses.iter().map(|u| &u.at))
            .chain(&variable.given)
            .collect();
        spots.sort_by_key(|s| (s.file, s.bytes.start));
        spots.dedup_by_key(|s| (s.file, s.bytes.start));
        let mut changes: Vec<FileChange> = Vec::new();
        let sign = if variable.name.starts_with("--") {
            2
        } else {
            1
        };
        for of_file in spots.chunk_by(|a, b| a.file == b.file) {
            stopped(&self.stop)?;
            let file = of_file[0].file;
            let (label, path) = (&all.files[file], &self.known.paths[file]);
            let read;
            let (target, text) = match self.open.get(path) {
                Some((target, text)) => (target.clone(), text),
                None => {
                    let limit = usize::try_from(MAX_BYTES).unwrap_or(usize::MAX);
                    let (text, version) = crate::documents::read_document(path, limit)
                        .map_err(|e| format!("{label}: {e}"))?;
                    read = text.text();
                    let target = ChangeTarget::File {
                        path: path.clone(),
                        version: Some(version),
                    };
                    (target, &read)
                }
            };
            let mut edits = Vec::new();
            let (mut before, mut counted) = (0, 0);
            let mut walk = Walk {
                text,
                at: 0,
                line: 0,
                character: 0,
            };
            for spot in of_file {
                let length = variable.name.chars().count();
                let begin = walk.to(spot);
                let there: String = text[begin..].chars().take(length).collect();
                let from = before + text[counted..begin].chars().count();
                (before, counted) = (from, begin);
                let to = from + there.chars().count();
                // `@{name}` of Less has its bracket between.
                let plain = there == variable.name;
                let bracket =
                    !plain && there.starts_with('{') && there.get(1..) == variable.name.get(sign..);
                if !plain && !bracket {
                    return Err(format!(
                        "{label} changed since it was read. Read the style sheets again."
                    ));
                }
                let new = match plain {
                    true => self.to.clone(),
                    false => format!("{{{}", &self.to[sign..]),
                };
                edits.push(TextChange::chars(from..to, new).expecting(there));
            }
            changes.push(FileChange { target, edits });
        }
        Ok(EditProposal {
            kind: ChangeKind::Syntactic,
            title: format!("Rename {} to {}", variable.name, self.to),
            source: ProposalSource::User,
            explanation: "Every place where the style sheets, pages and code of the open folders write this name. A name that is put together when the program runs is not found.".into(),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes,
        })
    }
}

struct Running {
    job: JobId,
    stop: Arc<AtomicBool>,
    rename: bool,
}

struct Asked {
    name: String,
    file: PathBuf,
}

/// Empty while the extension is off.
#[derive(Default)]
pub(crate) struct Exploring {
    on: bool,
    known: Option<Arc<Known>>,
    running: Option<Running>,
    failure: Option<String>,
    /// The revisions of the open files that were read.
    read: HashMap<DocumentId, ide_text::Revision>,
    /// A question of the editor that waits for the reading.
    waiting: Option<Asked>,
    wanted: Option<Wanted>,
    proposal: Option<EditProposal>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Style Sheets".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

/// The name at `at`, with what CSS has in names.
fn name_at(doc: &ide_text::Document, at: usize) -> Option<String> {
    let is = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let mut start = at.min(doc.len_chars());
    while start > 0 && doc.char_at(start - 1).is_some_and(is) {
        start -= 1;
    }
    let before = start.checked_sub(1).and_then(|n| doc.char_at(n));
    let begin = start;
    // The caret can stand before the sign.
    let sign = |c: char| matches!(c, '$' | '@' | '.');
    if before.is_some_and(sign) {
        start -= 1;
    }
    let mut end = at.max(begin);
    if start == at && doc.char_at(at).is_some_and(sign) {
        end += 1;
    }
    while doc.char_at(end).is_some_and(is) {
        end += 1;
    }
    let name = doc.slice_to_string(start..end);
    (name.len() > 1).then_some(name)
}

impl Ide {
    pub fn css_explorer_on(&self) -> bool {
        self.css_explorer.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was found when it goes.
    pub(crate) fn css_explorer_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.css_explorer.on {
            return;
        }
        self.cancel_style_sheets();
        self.css_explorer = Exploring {
            on: want,
            ..Exploring::default()
        };
        if want {
            let all = COMMANDS.map(|(id, title, category)| {
                CommandDescriptor::frontend(EXTENSION, id, title, category, &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "style sheet command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "style sheet view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, ..) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(EXTENSION.into()));
            }
        }
    }

    /// Read the style sheets of the open folders, and where their names are
    /// used. Replaces what is running.
    ///
    /// # Errors
    ///
    /// Why it is not done.
    pub fn read_style_sheets(&mut self) -> Result<(), String> {
        if !self.css_explorer.on {
            return Err("Sorite CSS Explorer is off.".into());
        }
        if self.roots().is_empty() {
            return Err("Open a folder first.".into());
        }
        self.cancel_style_sheets();
        let stop = Arc::new(AtomicBool::new(false));
        let listing = self.file_listing_job(
            SearchLimits {
                max_files: MAX_LISTED,
                max_file_bytes: MAX_BYTES,
                ..SearchLimits::default()
            },
            Arc::clone(&stop),
        )?;
        let work = Work::Read(Box::new(Reading {
            listing,
            roots: (self.roots().iter())
                .map(|r| r.root().to_path_buf())
                .collect(),
            open: (self.documents.values())
                .filter(|d| d.is_dirty())
                .map(|d| (d.path.clone(), d.text.text()))
                .collect(),
            stop: Arc::clone(&stop),
        }));
        let read = self.documents.iter().map(|(id, d)| (*id, d.revision()));
        self.css_explorer.read = read.collect();
        self.run_style_sheets(work, stop, false)
    }

    fn run_style_sheets(
        &mut self,
        work: Work,
        stop: Arc<AtomicBool>,
        rename: bool,
    ) -> Result<(), String> {
        let job = (self.background.submit(Job::StyleSheets(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::StyleSheets);
        self.css_explorer.running = Some(Running { job, stop, rename });
        Ok(())
    }

    /// Stop reading or renaming; what was found stays.
    pub fn cancel_style_sheets(&mut self) {
        let state = &mut self.css_explorer;
        (state.waiting, state.failure, state.proposal) = (None, None, None);
        if let Some(running) = state.running.take() {
            running.stop.store(true, Ordering::Relaxed);
            self.background.cancel(running.job);
        }
    }

    pub(super) fn finish_style_sheets(&mut self, outcome: Outcome, events: &mut Vec<IdeEvent>) {
        let Outcome::StyleSheets(done) = outcome else {
            return;
        };
        let state = &mut self.css_explorer;
        let ours = |r: &mut Running| Arc::ptr_eq(&r.stop, &done.stop);
        if state.running.take_if(ours).is_none() {
            return;
        }
        match done.found {
            Found::Read(Ok(known)) => {
                state.known = Some(Arc::new(known));
                self.answer_style_question(events);
            }
            Found::Read(Err(why)) => {
                state.waiting = None;
                state.failure = Some(why);
            }
            Found::Renamed(Ok(proposal)) => state.proposal = Some(proposal),
            Found::Renamed(Err(why)) => events.push(IdeEvent::Notice(Notice::Warning(why))),
        }
    }

    /// Folders were closed or opened: what was found is of others.
    pub(crate) fn recheck_style_sheets(&mut self) {
        let Some(known) = &self.css_explorer.known else {
            return;
        };
        let now = self.roots().iter().map(|r| r.root());
        if !now.eq(known.roots.iter().map(PathBuf::as_path)) {
            self.cancel_style_sheets();
            self.css_explorer.known = None;
            self.css_explorer.wanted = None;
        }
    }

    pub fn style_sheets(&self) -> Option<&Arc<Known>> {
        self.css_explorer.known.as_ref()
    }

    /// Whether the files are read at this moment.
    pub fn reading_style_sheets(&self) -> bool {
        (self.css_explorer.running.as_ref()).is_some_and(|r| !r.rename)
    }

    pub fn style_sheets_failure(&self) -> Option<&str> {
        self.css_explorer.failure.as_deref()
    }

    /// Whether an open file is not as it was read.
    pub fn style_sheets_outdated(&self) -> bool {
        let Some(known) = &self.css_explorer.known else {
            return false;
        };
        self.documents.iter().any(|(id, doc)| {
            let changed = match self.css_explorer.read.get(id) {
                Some(read) => *read != doc.revision(),
                None => doc.is_dirty(),
            };
            let ending = ending(&doc.path);
            changed
                && (Dialect::of(&ending).is_some() || names::PAGES.contains(&ending.as_str()))
                && known.roots.iter().any(|r| doc.path.starts_with(r))
        })
    }

    /// Show the variable or class at the caret, after the files are read if
    /// that is needed.
    ///
    /// # Errors
    ///
    /// Why there is no answer.
    pub fn ask_style_sheets(&mut self, id: DocumentId) -> Result<Vec<IdeEvent>, String> {
        if !self.css_explorer.on {
            return Err("Sorite CSS Explorer is off.".into());
        }
        let doc = self.documents.get(&id).ok_or("no document")?;
        let name = name_at(&doc.text, doc.selection.head).ok_or("No name at the caret")?;
        let file = doc.path.clone();
        if self.css_explorer.known.is_none() || self.style_sheets_outdated() {
            self.read_style_sheets()?;
        }
        self.css_explorer.waiting = Some(Asked { name, file });
        let mut events = Vec::new();
        if !self.reading_style_sheets() {
            self.answer_style_question(&mut events);
        }
        Ok(events)
    }

    fn answer_style_question(&mut self, events: &mut Vec<IdeEvent>) {
        let state = &mut self.css_explorer;
        let (Some(asked), Some(known)) = (state.waiting.take(), &state.known) else {
            return;
        };
        match known.meant(&asked.name, &asked.file) {
            Some(wanted) => {
                state.wanted = Some(wanted);
                events.push(IdeEvent::Changed);
            }
            None => events.push(IdeEvent::Notice(Notice::Info(format!(
                "No style sheet here has {}",
                asked.name
            )))),
        }
    }

    /// What the window has to show now, once.
    pub fn take_wanted_style(&mut self) -> Option<Wanted> {
        self.css_explorer.wanted.take()
    }

    /// Give a variable another name in every file. The change is made on a
    /// worker and comes as a proposal ([`Ide::take_style_proposal`]).
    ///
    /// # Errors
    ///
    /// Why the name cannot be given.
    pub fn rename_style_variable(&mut self, variable: usize, to: &str) -> Result<(), String> {
        let known = self.css_explorer.known.clone().ok_or("Nothing was read.")?;
        let all = &known.all;
        let old = all.variables.get(variable).ok_or("No such variable.")?;
        let to = new_name(old, to)?;
        if to == old.name {
            return Err("This is its name now.".into());
        }
        if self.style_sheets_outdated() {
            return Err("Files changed since they were read. Read them again first.".into());
        }
        let files: BTreeSet<usize> = (old.definitions.iter())
            .map(|d| all.definitions[*d].at.file)
            .chain(old.uses.iter().map(|u| u.at.file))
            .chain(old.given.iter().map(|g| g.file))
            .collect();
        if files.len() > MAX_RENAMED {
            return Err(format!("It is in more than {MAX_RENAMED} files."));
        }
        // Two variables must not become one.
        let taken = all.variables.iter().find(|v| {
            v.name == to
                && (v.file.is_none()
                    || v.file.is_some_and(|f| files.contains(&f))
                    || v.uses.iter().any(|u| files.contains(&u.at.file)))
        });
        if taken.is_some() {
            return Err(format!("{to} is there already."));
        }
        // What holds in a part only is not told apart from it.
        let part = all.sheets.iter().find(|s| {
            files.contains(&s.file)
                && (s.arguments.contains(&old.name) || s.arguments.contains(&to))
        });
        if let Some(sheet) = part {
            return Err(format!(
                "{} also has an argument with this name. Rename it there by hand.",
                all.files[sheet.file]
            ));
        }
        if !old.utilities.is_empty() {
            return Err("Classes are made of its name. They would have to change with it.".into());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let paths: HashSet<&PathBuf> = files.iter().map(|f| &known.paths[*f]).collect();
        let open = (self.documents.values())
            .filter(|d| paths.contains(&d.path))
            .map(|d| {
                let target = ChangeTarget::Document {
                    id: d.id,
                    revision: d.revision(),
                };
                (d.path.clone(), (target, d.text.text()))
            })
            .collect();
        self.cancel_style_sheets();
        let work = Work::Rename(Box::new(Renaming {
            known: Arc::clone(&known),
            variable,
            to,
            open,
            stop: Arc::clone(&stop),
        }));
        self.run_style_sheets(work, stop, true)
    }

    /// The rename that is ready to be reviewed, once.
    pub fn take_style_proposal(&mut self) -> Option<EditProposal> {
        self.css_explorer.proposal.take()
    }
}
