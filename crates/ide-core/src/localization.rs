//! Translation files of the open folders (P4E-022, `sorite.localization`).
//!
//! Which files belong together, what they say and what does not fit is
//! [`ide_localization`]'s to tell. They are read on a worker once one of
//! them is open or the window is shown, with the sources that ask for a
//! text; after that only files that change are read again. Every change is
//! a proposal that the person reviews. Nothing runs, and no text leaves the
//! computer.
//!
//! Where a program uses a key is found in its text, not by a compiler. This
//! is said wherever it is shown.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use ide_contracts::Origin;
use ide_extensions::settings::SettingData;
use ide_languages::inspections::{Certainty, InspectionFamily, SourceKind};
use ide_localization::{
    self as rules, Edit, Entry, Finding, Language, New, Place, Texts, Uses, falls_back_to,
};
use ide_text::{Revision, Utf16Position};

use super::stylesheets::{Lines, ending, stopped};
use super::{Ide, IdeEvent, Notice};
use crate::background::{Job, JobId, Outcome};
use crate::code_health::is_vendored;
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::{DiagnosticsFreshness, DocumentDiagnostic, DocumentId, Severity};
use crate::invalidations::Invalidation;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::resources::ResourceOp;
use crate::search::{SearchJob, SearchLimits, SearchOutput};
use crate::semantics::{LocationItem, LocationList};
use crate::transaction::{
    ChangeKind, ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange,
};

pub use ide_localization::{CONTEXT, Format, Kind, Locale, plural_forms};

/// The bundled extension that the window belongs to.
pub const EXTENSION: &str = "sorite.localization";
pub const VIEW: &str = "sorite.localization.translations";
/// Opens the window.
pub const SHOW: &str = "sorite.localization.show";
/// From a key in a source to its text.
pub const GO: &str = "sorite.localization.go";
const COMMANDS: [(&str, &str, &str); 2] = [
    (SHOW, "Show Translations", "View"),
    (GO, "Go to Translation", "Go"),
];

/// What the findings say they are from, in the problems and the settings.
pub const SOURCE: &str = "Translations";

const MAX_LISTED: usize = 100_000;
/// Larger files are not read.
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// Translation files, and their bytes together, that are kept.
pub const MAX_FILES: usize = 5_000;
const MAX_TOTAL: u64 = 64 * 1024 * 1024;
/// Places in sources.
const MAX_USES: usize = 200_000;
/// Files that are read again by name. With more, all are looked at.
const MAX_CHANGED: usize = 200;
/// Folders with translations whose changes are seen at once.
const MAX_WATCHED: usize = 200;
/// How long nobody types before what was typed is read.
const PAUSE: Duration = Duration::from_millis(700);

pub(crate) fn families() -> [InspectionFamily; 1] {
    [InspectionFamily {
        sources: &[SOURCE],
        code_prefixes: &[],
        kind: SourceKind::Sorite,
        certainty: Certainty::Heuristic,
        category: "Translations",
        explanation: "Whether the translation files of a program fit together: each language against the one that all are compared with, by the rules of the file format.",
        docs: Some("https://sorite.dev/guides/localization#{code}"),
        docs_lowercase: true,
        suppress: None,
        suppress_skip_extensions: &[],
    }]
}

/// The code and how serious a finding is.
fn told(kind: Kind) -> (&'static str, Severity) {
    match kind {
        Kind::Missing => ("missing-text", Severity::Hint),
        Kind::Unsure => ("unsure-text", Severity::Information),
        Kind::Empty => ("empty-text", Severity::Warning),
        Kind::Extra => ("extra-key", Severity::Hint),
        Kind::Twice => ("duplicate-key", Severity::Warning),
        Kind::Values => ("placeholders", Severity::Warning),
        Kind::Forms => ("plural-forms", Severity::Warning),
        Kind::Broken => ("broken-message", Severity::Warning),
    }
}

/// The file of one language.
#[derive(Debug)]
pub struct Tongue {
    pub path: PathBuf,
    pub label: String,
    /// `None` for the file that is used when no other has a text, and for
    /// the template of gettext.
    pub locale: Option<Locale>,
    pub template: bool,
    /// Keys that have no text here, and none of a wider language.
    pub missing: BTreeSet<String>,
    file: Arc<ReadFile>,
}

impl Tongue {
    pub fn texts(&self) -> &Texts {
        match &self.file.said {
            Said::Texts { texts, .. } => texts,
            _ => &NOTHING,
        }
    }

    /// `de-AT`, or what the file without a language is for.
    pub fn name(&self) -> String {
        match (&self.locale, self.template) {
            (Some(locale), _) => locale.tag(),
            (None, true) => "Template".into(),
            (None, false) => "Default".into(),
        }
    }

    /// Zero-based, and UTF-16.
    pub fn place(&self, entry: &Entry) -> (u32, u32) {
        self.line(entry.key_at.start)
    }

    fn line(&self, byte: usize) -> (u32, u32) {
        match &self.file.said {
            Said::Texts { lines, .. } => lines.place(byte),
            _ => (0, 0),
        }
    }
}

static NOTHING: Texts = Texts {
    entries: Vec::new(),
    faults: Vec::new(),
    forms: None,
    language: None,
};

/// Files that say the same in several languages.
#[derive(Debug)]
pub struct Group {
    /// The same for as long as the files keep their names.
    pub id: String,
    pub name: String,
    pub format: Format,
    /// The one that the others are compared with is first.
    pub languages: Vec<Tongue>,
    /// Whether the first is compared with. Without, as with gettext without
    /// a template, each is looked at by itself.
    pub compared: bool,
    /// But for texts that are missing.
    pub findings: Vec<Finding>,
    /// The keys in the order of the first language, and then the others.
    pub keys: Vec<String>,
    root: usize,
    place: Place,
}

impl Group {
    /// Which language has the text that is used in `language` for a key
    /// that it does not have itself: `de` for `de-AT`.
    pub fn used_instead(&self, language: usize, key: &str) -> Option<usize> {
        falls_back_to(&spoken(&self.languages), language, key)
    }

    /// Whether every file could be read as a whole.
    fn whole(&self) -> Result<(), String> {
        match self.languages.iter().find(|l| !l.texts().whole()) {
            Some(l) => {
                let (at, why) = &l.texts().faults[0];
                let line = l.line(at.start).0 + 1;
                Err(format!("{}:{line} cannot be read: {why}", l.label))
            }
            None => Ok(()),
        }
    }
}

fn spoken(languages: &[Tongue]) -> Vec<Language<'_>> {
    let all = languages.iter().map(|l| Language {
        locale: l.locale.as_ref(),
        texts: l.texts(),
    });
    all.collect()
}

/// A source that asks for texts.
#[derive(Debug)]
pub struct Asks {
    pub path: PathBuf,
    pub label: String,
    /// Keys that are only known while the program runs.
    pub dynamic: usize,
    file: Arc<ReadFile>,
}

impl Asks {
    fn lookups(&self) -> &[(rules::Lookup, (u32, u32), bool)] {
        match &self.file.said {
            Said::Source { lookups, .. } => lookups,
            _ => &[],
        }
    }
}

/// A place where a source asks for a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    /// Into [`Book::sources`].
    pub source: usize,
    /// Zero-based, and UTF-16.
    pub line: u32,
    pub character: u32,
    at: usize,
}

/// The translations of the open folders, and where programs ask for them.
#[derive(Debug)]
pub struct Book {
    pub at: SystemTime,
    pub roots: Vec<PathBuf>,
    pub groups: Vec<Group>,
    pub sources: Vec<Asks>,
    /// Keys that a source asks for and no file has, with the places.
    pub unknown: BTreeMap<String, Vec<Use>>,
    uses: HashMap<String, Vec<Use>>,
    /// Translation files that could not be read, or are too large.
    pub unread: Vec<String>,
    pub cut: Option<&'static str>,
    files: BTreeMap<PathBuf, Arc<ReadFile>>,
    places: BTreeMap<PathBuf, (usize, Place)>,
    classes: Vec<String>,
    compared_with: String,
    folders: Vec<PathBuf>,
}

impl Book {
    /// Where sources ask for a key, as far as their text says.
    pub fn uses(&self, key: &str) -> &[Use] {
        self.uses.get(key).map_or(&[], Vec::as_slice)
    }

    /// How often the key is only known while the program runs.
    pub fn dynamic(&self) -> usize {
        self.sources.iter().map(|s| s.dynamic).sum()
    }

    pub fn group(&self, id: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// The group and the language of a file.
    pub fn of_file(&self, path: &Path) -> Option<(&Group, usize)> {
        self.groups.iter().find_map(|g| {
            let n = g.languages.iter().position(|l| l.path == path)?;
            Some((g, n))
        })
    }

    fn use_at(&self, u: &Use, key: &str) -> LocationItem {
        let source = &self.sources[u.source];
        LocationItem {
            path: source.path.clone(),
            position: at(u.line, u.character),
            preview: Some(shown_key(key)),
            ..Default::default()
        }
    }
}

/// A key as a person reads it: gettext puts the context before the text.
pub fn shown_key(key: &str) -> String {
    match key.split_once(CONTEXT) {
        Some((context, text)) => format!("{text} ({context})"),
        None => key.to_owned(),
    }
}

fn at(line: u32, character: u32) -> Utf16Position {
    Utf16Position { line, character }
}

/// What one file says.
#[derive(Debug)]
struct ReadFile {
    /// Size and time, unless it was read from an open document.
    stamp: Option<(u64, SystemTime)>,
    said: Said,
}

#[derive(Debug)]
enum Said {
    Nothing,
    Unread,
    Texts {
        texts: Texts,
        lines: Lines,
        bytes: u64,
    },
    Source {
        /// Each with its place, and whether it stands between quotes.
        lookups: Vec<(rules::Lookup, (u32, u32), bool)>,
        dynamic: usize,
    },
}

fn stamp_of(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// Endings of files that can hold translations.
fn may_hold(path: &Path) -> bool {
    let all = ["resx", "json", "arb", "po", "pot", "properties", "xml"];
    all.contains(&ending(path).as_str())
}

fn relevant(path: &Path) -> bool {
    may_hold(path) || rules::reads_source(&ending(path))
}

/// A path within its folder, with `/`.
fn slashed(within: &Path) -> String {
    let parts: Vec<_> = (within.components())
        .map(|c| c.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

/// The folder that a file is in, and its path there.
fn within<'a>(roots: &[PathBuf], path: &'a Path) -> Option<(usize, &'a Path)> {
    let inside = roots
        .iter()
        .enumerate()
        .filter(|(_, r)| path.starts_with(r));
    let (n, root) = inside.max_by_key(|(_, r)| r.as_os_str().len())?;
    Some((n, path.strip_prefix(root).ok()?))
}

fn label_of(roots: &[PathBuf], path: &Path) -> String {
    let Some((n, inside)) = within(roots, path) else {
        return path.display().to_string();
    };
    with_root(roots, n, &slashed(inside))
}

fn with_root(roots: &[PathBuf], n: usize, inside: &str) -> String {
    let name = roots[n].file_name().and_then(|n| n.to_str()).unwrap_or("");
    match roots.len() {
        1 => inside.to_owned(),
        _ => format!("{name}/{inside}"),
    }
}

/// A change that the person asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// What a key says in one language, written new or in the place of what
    /// is there: each form with its text, or one without a form.
    Text {
        language: String,
        key: String,
        texts: Vec<(Option<String>, String)>,
    },
    /// A new key with its text in the language that all are compared with.
    Key {
        key: String,
        text: String,
    },
    Rename {
        key: String,
        name: String,
    },
    Remove {
        key: String,
    },
    /// A file for another language.
    Language {
        code: String,
    },
}

pub(crate) enum Work {
    Read(Box<Reading>),
    Write(Box<Writing>),
}

pub(crate) struct Reading {
    listing: SearchJob,
    roots: Vec<PathBuf>,
    open: HashMap<PathBuf, String>,
    compared_with: String,
    last: Option<Arc<Book>>,
    /// Only these are read again, unless one of them is new.
    changed: Option<BTreeSet<PathBuf>>,
    stop: Arc<AtomicBool>,
}

pub(crate) struct Writing {
    book: Arc<Book>,
    group: String,
    change: Change,
    /// Open files as they are now.
    open: HashMap<PathBuf, (ChangeTarget, String)>,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(crate) enum Done {
    Read(Arc<AtomicBool>, Result<Book, String>),
    Written(Arc<AtomicBool>, Result<EditProposal, String>),
}

impl Work {
    pub(crate) fn run(self) -> Done {
        match self {
            Self::Read(work) => {
                let book = work.read();
                Done::Read(work.stop, book)
            }
            Self::Write(work) => {
                let proposal = work.proposal();
                Done::Written(work.stop, proposal)
            }
        }
    }
}

impl Reading {
    fn read(&self) -> Result<Book, String> {
        let last = self.last.as_ref().filter(|b| b.roots == self.roots);
        let mut cut = None;
        if let (Some(changed), Some(last)) = (&self.changed, last) {
            let mut files = last.files.clone();
            let mut new = false;
            for path in changed {
                stopped(&self.stop)?;
                let there = self.open.contains_key(path) || path.is_file();
                match (files.contains_key(path), there) {
                    (true, true) => {
                        let read = self.file(path, &last.places, &last.classes);
                        files.insert(path.clone(), Arc::new(read));
                    }
                    (false, false) => {}
                    // What belongs together is told from all names.
                    _ => new = true,
                }
            }
            if !new {
                return self.book(files, last.places.clone(), last.classes.clone(), last.cut);
            }
        }
        let SearchOutput::Files(listed, more, _) = self.listing.run() else {
            return Err("The files could not be listed.".into());
        };
        if more.is_some() {
            cut = Some("There are more files than are listed.");
        }
        let listed: Vec<&PathBuf> = (listed.iter())
            .filter(|p| relevant(p))
            .filter(|p| within(&self.roots, p).is_none_or(|(_, w)| !is_vendored(w)))
            .collect();
        let mut places = BTreeMap::new();
        for n in 0..self.roots.len() {
            let here: Vec<(&PathBuf, String)> = (listed.iter())
                .filter(|p| may_hold(p))
                .filter_map(|p| match within(&self.roots, p) {
                    Some((root, inside)) if root == n => Some((*p, slashed(inside))),
                    _ => None,
                })
                .collect();
            let names: Vec<&str> = here.iter().map(|(_, n)| n.as_str()).collect();
            for (place, (path, _)) in rules::places(&names).into_iter().zip(&here) {
                if let Some(place) = place {
                    places.insert((*path).clone(), (n, place));
                }
            }
        }
        // .NET makes a class of each.
        let mut classes: Vec<String> = (places.values())
            .filter(|(_, p)| p.format == Format::Resx)
            .filter_map(|(_, p)| p.before.rsplit('/').next())
            .map(str::to_owned)
            .collect();
        classes.sort_unstable();
        classes.dedup();
        let known = last.filter(|b| b.classes == classes && b.places == places);
        let mut files = BTreeMap::new();
        for path in listed {
            if !places.contains_key(path) && !rules::reads_source(&ending(path)) {
                continue;
            }
            stopped(&self.stop)?;
            let same = known.and_then(|k| k.files.get(path)).filter(|old| {
                !self.open.contains_key(path) && old.stamp.is_some() && old.stamp == stamp_of(path)
            });
            let read = match same {
                Some(old) => Arc::clone(old),
                None => Arc::new(self.file(path, &places, &classes)),
            };
            files.insert(path.clone(), read);
        }
        self.book(files, places, classes, cut)
    }

    fn file(
        &self,
        path: &Path,
        places: &BTreeMap<PathBuf, (usize, Place)>,
        classes: &[String],
    ) -> ReadFile {
        let (stamp, text) = match self.open.get(path) {
            Some(text) => (None, Some(text.clone())),
            None => (
                stamp_of(path),
                ide_languages::support::read_small_file(path, MAX_BYTES),
            ),
        };
        let place = places.get(path);
        let said = match (text.filter(|t| !t.contains('\0')), place) {
            (Some(text), Some((_, place))) => {
                let texts = rules::read(place.format, &text);
                // Other files of Android and of the designer of forms have
                // no texts.
                match texts.entries.is_empty() && texts.whole() && place.format == Format::Android {
                    true => Said::Nothing,
                    false => Said::Texts {
                        lines: Lines::new(&text),
                        bytes: text.len() as u64,
                        texts,
                    },
                }
            }
            (None, Some(_)) => Said::Unread,
            (Some(text), None) => {
                let Uses { lookups, dynamic } = rules::uses(&ending(path), &text, classes);
                if lookups.is_empty() && dynamic == 0 {
                    return ReadFile {
                        stamp,
                        said: Said::Nothing,
                    };
                }
                let lines = Lines::new(&text);
                let lookups = lookups.into_iter().map(|l| {
                    let quoted = text[..l.at.start].ends_with(['"', '\'', '`']);
                    let place = lines.place(l.at.start);
                    (l, place, quoted)
                });
                Said::Source {
                    lookups: lookups.collect(),
                    dynamic,
                }
            }
            (None, None) => Said::Nothing,
        };
        ReadFile { stamp, said }
    }

    fn book(
        &self,
        files: BTreeMap<PathBuf, Arc<ReadFile>>,
        places: BTreeMap<PathBuf, (usize, Place)>,
        classes: Vec<String>,
        cut: Option<&'static str>,
    ) -> Result<Book, String> {
        let mut book = Book {
            at: SystemTime::now(),
            roots: self.roots.clone(),
            groups: Vec::new(),
            sources: Vec::new(),
            unknown: BTreeMap::new(),
            uses: HashMap::new(),
            unread: Vec::new(),
            cut,
            files: BTreeMap::new(),
            places: BTreeMap::new(),
            classes,
            compared_with: self.compared_with.clone(),
            folders: Vec::new(),
        };
        let folders: BTreeSet<&Path> = places.keys().filter_map(|p| p.parent()).collect();
        let folders = folders.into_iter().take(MAX_WATCHED);
        book.folders = folders.map(Path::to_path_buf).collect();
        let mut groups: BTreeMap<String, (usize, Place, Vec<Tongue>)> = BTreeMap::new();
        let (mut count, mut total) = (0, 0);
        for (path, (root, place)) in &places {
            let Some(file) = files.get(path) else {
                continue;
            };
            let label = label_of(&self.roots, path);
            match &file.said {
                Said::Texts { bytes, .. } => {
                    count += 1;
                    total += bytes;
                }
                Said::Unread => {
                    book.unread.push(label);
                    continue;
                }
                _ => continue,
            }
            if count > MAX_FILES || total > MAX_TOTAL {
                book.cut = Some("There are more translations than are read.");
                break;
            }
            let (format, before, after) = place.group();
            let id = format!("{root}:{format:?}:{before}|{after}");
            let group = groups
                .entry(id)
                .or_insert_with(|| (*root, place.clone(), Vec::new()));
            group.2.push(Tongue {
                path: path.clone(),
                label,
                locale: place.locale.clone(),
                template: place.template,
                missing: BTreeSet::new(),
                file: Arc::clone(file),
            });
        }
        for (id, (root, place, languages)) in groups {
            stopped(&self.stop)?;
            book.groups.push(self.group(id, root, place, languages));
        }
        book.groups.sort_by(|a, b| a.name.cmp(&b.name));
        self.ask(&mut book, &files)?;
        (book.files, book.places) = (files, places);
        Ok(book)
    }

    fn group(&self, id: String, root: usize, place: Place, mut languages: Vec<Tongue>) -> Group {
        let first = rules::reference(place.format, &spoken(&languages), &self.compared_with);
        if let Some(first) = first {
            let first = languages.remove(first);
            languages.insert(0, first);
        }
        let all = rules::check(place.format, &spoken(&languages), first.map(|_| 0));
        let (missing, findings): (Vec<Finding>, Vec<Finding>) =
            all.into_iter().partition(|f| f.kind == Kind::Missing);
        for finding in missing {
            languages[finding.language].missing.insert(finding.key);
        }
        let (mut keys, mut seen) = (Vec::new(), BTreeSet::new());
        for entry in languages.iter().flat_map(|l| &l.texts().entries) {
            if seen.insert(entry.key.as_str()) {
                keys.push(entry.key.clone());
            }
        }
        Group {
            id,
            name: with_root(&self.roots, root, &place.name()),
            format: place.format,
            compared: first.is_some(),
            languages,
            findings,
            keys,
            root,
            place,
        }
    }

    /// Who asks for which key.
    fn ask(&self, book: &mut Book, files: &BTreeMap<PathBuf, Arc<ReadFile>>) -> Result<(), String> {
        let keys: std::collections::HashSet<&str> = (book.groups.iter())
            .flat_map(|g| {
                g.keys
                    .iter()
                    .map(|k| k.split(CONTEXT).next_back().unwrap_or(k))
            })
            .chain(
                book.groups
                    .iter()
                    .flat_map(|g| g.keys.iter().map(String::as_str)),
            )
            .collect();
        let has = |key: &str| {
            let forms = ["_other", "_one"];
            keys.contains(key)
                || forms
                    .iter()
                    .any(|f| keys.contains(format!("{key}{f}").as_str()))
        };
        let mut uses: HashMap<String, Vec<Use>> = HashMap::new();
        let mut unknown: BTreeMap<String, Vec<Use>> = BTreeMap::new();
        let mut count = 0;
        for (path, file) in files {
            let Said::Source { lookups, dynamic } = &file.said else {
                continue;
            };
            stopped(&self.stop)?;
            let source = book.sources.len();
            book.sources.push(Asks {
                path: path.clone(),
                label: label_of(&self.roots, path),
                dynamic: *dynamic,
                file: Arc::clone(file),
            });
            for (n, (lookup, (line, character), _)) in lookups.iter().enumerate() {
                count += 1;
                if count > MAX_USES {
                    book.cut = Some("There are more places in sources than are kept.");
                    break;
                }
                let place = Use {
                    source,
                    line: *line,
                    character: *character,
                    at: n,
                };
                // i18next: `shop:title` is a title in shop.json.
                let own = lookup.key.split_once(':').map(|(_, k)| k);
                let key = match has(&lookup.key) {
                    true => Some(lookup.key.as_str()),
                    false => own.filter(|k| has(k)),
                };
                match key {
                    Some(key) => uses.entry(key.to_owned()).or_default().push(place),
                    None => unknown.entry(lookup.key.clone()).or_default().push(place),
                }
            }
        }
        (book.uses, book.unknown) = (uses, unknown);
        Ok(())
    }
}

impl Writing {
    /// A file as it is now.
    fn text(&self, path: &Path) -> Result<(ChangeTarget, String), String> {
        if let Some(open) = self.open.get(path) {
            return Ok(open.clone());
        }
        let limit = usize::try_from(MAX_BYTES).unwrap_or(usize::MAX);
        let (text, version) = crate::documents::read_document(path, limit)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let target = ChangeTarget::File {
            path: path.to_path_buf(),
            version: Some(version),
        };
        Ok((target, text.text()))
    }

    fn file(
        &self,
        path: &Path,
        change: impl FnOnce(&str) -> Result<Vec<Edit>, String>,
    ) -> Result<Option<FileChange>, String> {
        stopped(&self.stop)?;
        let (target, text) = self.text(path)?;
        let label = label_of(&self.book.roots, path);
        let mut edits = change(&text).map_err(|why| format!("{label}: {why}"))?;
        edits.retain(|e| text[e.at.clone()] != e.with);
        if edits.is_empty() {
            return Ok(None);
        }
        let chars = |byte: usize| text[..byte].chars().count();
        let edits = edits
            .into_iter()
            .map(|e| TextChange::chars(chars(e.at.start)..chars(e.at.end), e.with));
        Ok(Some(FileChange {
            target,
            edits: edits.collect(),
        }))
    }

    fn proposal(&self) -> Result<EditProposal, String> {
        let group = self
            .book
            .group(&self.group)
            .ok_or("These files are not there any more.")?;
        let format = group.format;
        if let Change::Remove { key } | Change::Rename { key, .. } = &self.change
            && !group.keys.contains(key)
        {
            return Err(format!("{} is not there any more.", shown_key(key)));
        }
        let made =
            |title: String, explanation: String, changes: Vec<Option<FileChange>>| EditProposal {
                kind: ChangeKind::Syntactic,
                title,
                source: ProposalSource::User,
                explanation,
                evidence: Vec::new(),
                resources: Vec::new(),
                changes: changes.into_iter().flatten().collect(),
            };
        match &self.change {
            Change::Text {
                language,
                key,
                texts,
            } => {
                let tongue = (group.languages.iter())
                    .find(|l| l.name() == *language)
                    .ok_or("This language is not there any more.")?;
                let file = self.file(&tongue.path, |now| {
                    let all = rules::read(format, now);
                    if all.of(key).next().is_none() {
                        let written = texts.iter().filter(|(_, t)| !t.is_empty());
                        let new = New {
                            key: key.clone(),
                            texts: written.cloned().collect(),
                            note: self.note(group, key),
                        };
                        return match new.texts.is_empty() {
                            true => Err("There is no text to write.".into()),
                            false => rules::add(format, now, &new, &before(group, key)),
                        };
                    }
                    let mut edits = Vec::new();
                    for (form, text) in texts {
                        match all.of(key).find(|e| e.form == *form) {
                            // gettext: a guess that somebody looked at counts.
                            Some(entry) if entry.text == *text && !entry.unsure => {}
                            Some(entry) => edits.extend(rules::set(format, now, entry, text)?),
                            None if text.is_empty() => {}
                            None => {
                                let form = form.as_deref().unwrap_or("without a name");
                                return Err(format!(
                                    "The form {form} is not there yet. Write it in the file first."
                                ));
                            }
                        }
                    }
                    edits.sort_by_key(|e| e.at.start);
                    edits.dedup();
                    Ok(edits)
                })?;
                if file.is_none() {
                    return Err("The text is the same already.".into());
                }
                Ok(made(
                    format!("Write a Text in {language}"),
                    format!("{} in {}.", shown_key(key), tongue.label),
                    vec![file],
                ))
            }
            Change::Key { key, text } => {
                if let Some(why) = rules::key_fault(format, key) {
                    return Err(why.into());
                }
                if format == Format::Po {
                    return Err("With gettext a new text begins in the source. Its tools then put it into these files.".into());
                }
                group.whole()?;
                let new = New {
                    key: key.clone(),
                    texts: vec![(None, text.clone())],
                    note: None,
                };
                let first = &group.languages[0];
                let last: Vec<&str> = group.keys.iter().rev().map(String::as_str).collect();
                let file = self.file(&first.path, |now| rules::add(format, now, &new, &last))?;
                Ok(made(
                    "Add a Key".into(),
                    format!(
                        "{key} in {}. The other languages do not have it yet.",
                        first.label
                    ),
                    vec![file],
                ))
            }
            Change::Remove { key } => {
                group.whole()?;
                let uses = self.book.uses(key).len();
                let mut changes = Vec::new();
                for language in &group.languages {
                    if language.texts().of(key).next().is_some() {
                        changes.push(
                            self.file(&language.path, |now| rules::remove(format, now, key))?,
                        );
                    }
                }
                let found = match (uses, self.book.dynamic()) {
                    (0, 0) => "No source was found that asks for it.".to_owned(),
                    (0, n) => format!(
                        "No source was found that asks for it, but {n} places put their key together while the program runs."
                    ),
                    (n, _) => format!("{n} places in sources still ask for it."),
                };
                Ok(made(
                    "Remove a Key".into(),
                    format!("{} in every language. {found}", shown_key(key)),
                    changes,
                ))
            }
            Change::Rename { key, name } => self.rename(group, key, name),
            Change::Language { code } => {
                let locale = Locale::of(code.trim())
                    .ok_or("This is no language. Write it like de, pt-BR or zh-Hans.")?;
                if (group.languages.iter()).any(|l| l.name() == locale.tag()) {
                    return Err("The language is there already.".into());
                }
                let like = group.languages.iter().find_map(|l| l.locale.as_ref());
                let inside = group.place.path_for(&locale, like.map(|l| l.code.as_str()));
                let path = inside
                    .split('/')
                    .fold(self.book.roots[group.root].clone(), |p, part| p.join(part));
                if path.exists() {
                    return Err(format!("{inside} is there already."));
                }
                let (_, from) = self.text(&group.languages[0].path)?;
                let text = rules::blank(format, &from, &locale);
                let mut out = made(
                    format!("Add {}", locale.tag()),
                    format!("A new file {inside} without texts."),
                    Vec::new(),
                );
                out.resources.push(ResourceOp::Write { path, text });
                Ok(out)
            }
        }
    }

    /// What the file that is compared with says about a key.
    fn note(&self, group: &Group, key: &str) -> Option<String> {
        let first = group.languages[0].texts().of(key).next()?;
        // Others only copy it where the tools of the format do.
        first.note.clone().filter(|_| group.format == Format::Resx)
    }

    fn rename(&self, group: &Group, key: &str, name: &str) -> Result<EditProposal, String> {
        let format = group.format;
        if let Some(why) = rules::key_fault(format, name) {
            return Err(why.into());
        }
        if key == name {
            return Err("This is its name already.".into());
        }
        group.whole()?;
        if group.keys.iter().any(|k| k == name) {
            return Err(format!("{name} is there already."));
        }
        let uses = self.book.uses(key);
        let others = (self.book.groups.iter())
            .filter(|g| g.id != group.id && g.keys.iter().any(|k| k == key));
        if let Some(other) = others.into_iter().next().filter(|_| !uses.is_empty()) {
            return Err(format!(
                "{} has this key too, and the source does not say which of the two it asks for. Rename it by hand.",
                other.name
            ));
        }
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut by_source: BTreeMap<usize, Vec<&Use>> = BTreeMap::new();
        for u in uses {
            let source = &self.book.sources[u.source];
            let quoted = source.lookups()[u.at].2;
            if !quoted && !name.chars().all(word) {
                return Err(format!(
                    "{}:{} uses the key as a name, and {name} cannot be one.",
                    source.label,
                    u.line + 1
                ));
            }
            let written = source.label.to_ascii_lowercase();
            if written.ends_with(".designer.cs") || written.ends_with(".designer.vb") {
                return Err(format!(
                    "A tool of .NET writes {} after the keys. Rename the key by hand, and let the tool write the class again.",
                    source.label
                ));
            }
            by_source.entry(u.source).or_default().push(u);
        }
        let mut changes = Vec::new();
        for language in &group.languages {
            if language.texts().of(key).next().is_some() {
                changes
                    .push(self.file(&language.path, |now| rules::rename(format, now, key, name))?);
            }
        }
        for (source, uses) in &by_source {
            let source = &self.book.sources[*source];
            changes.push(self.file(&source.path, |now| {
                let found = rules::uses(&ending(&source.path), now, &self.book.classes).lookups;
                let mut edits = Vec::new();
                for lookup in found {
                    // `shop:title` keeps what is before the key.
                    let own = lookup.key == key
                        || lookup.key.split_once(':').is_some_and(|(_, k)| k == key);
                    let end = lookup.at.end;
                    if own && now[..end].ends_with(key) {
                        edits.push(Edit {
                            at: end - key.len()..end,
                            with: name.to_owned(),
                        });
                    }
                }
                match edits.len() == uses.len() {
                    true => Ok(edits),
                    false => Err("The source changed, or writes the key in another way. Read the folder again.".into()),
                }
            })?);
        }
        let more = match self.book.dynamic() {
            0 => String::new(),
            n => format!(
                " {n} places put their key together while the program runs, and are not changed."
            ),
        };
        Ok(EditProposal {
            kind: match uses.is_empty() {
                true => ChangeKind::Syntactic,
                // Found in the text of the sources.
                false => ChangeKind::Textual,
            },
            title: "Rename a Key".into(),
            source: ProposalSource::User,
            explanation: format!(
                "{key} becomes {name} in every language, and in {} places that ask for it, found in the text of the sources.{more}",
                uses.len()
            ),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: changes.into_iter().flatten().collect(),
        })
    }
}

/// The keys before a key in the order of the group, the nearest first.
fn before<'a>(group: &'a Group, key: &str) -> Vec<&'a str> {
    let at = group.keys.iter().position(|k| k == key).unwrap_or(0);
    group.keys[..at].iter().rev().map(String::as_str).collect()
}

struct Running {
    job: JobId,
    stop: Arc<AtomicBool>,
    write: bool,
}

/// A question that waits for the files to be read.
#[derive(Debug, Clone)]
enum Asked {
    Translation(String),
    Uses(String),
}

/// Empty while the extension is off.
#[derive(Default)]
pub(crate) struct Localization {
    on: bool,
    /// The window is shown.
    watched: bool,
    book: Option<Arc<Book>>,
    /// What the book knows of open files.
    read: HashMap<DocumentId, Revision>,
    changed: BTreeSet<PathBuf>,
    /// What was typed since, and when this was seen first.
    typed: Option<(Vec<(DocumentId, Revision)>, Instant)>,
    /// Too many changed to name them.
    overflow: bool,
    /// Open files with the book that their problems are from, and how many.
    shown: HashMap<DocumentId, (Arc<Book>, Revision, usize)>,
    running: Option<Running>,
    waiting: Option<Asked>,
    failure: Option<String>,
    proposal: Option<EditProposal>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Translations".into(),
        icon: None,
        default_dock: Dock::Bottom,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

const OFF: &str = "Sorite Localization is off.";

impl Ide {
    pub fn localization_on(&self) -> bool {
        self.localization.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was read when it goes.
    pub(crate) fn localization_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.localization.on {
            return;
        }
        self.cancel_localization();
        let shown = std::mem::take(&mut self.localization).shown;
        for id in shown.into_keys() {
            self.localization_put(id, Vec::new());
        }
        self.localization.on = want;
        if want {
            let all = COMMANDS.map(|(id, title, category)| {
                CommandDescriptor::frontend(EXTENSION, id, title, category, &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "localization command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "localization view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, ..) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(EXTENSION.into()));
            }
        }
    }

    /// The language that the others are compared with when no file is
    /// without one.
    fn localization_compared_with(&self) -> String {
        let set = self.extension_setting(EXTENSION, "reference", None);
        let code = match set.map(|e| e.value) {
            Some(SettingData::Text(code)) => Locale::of(code.trim()).map(|l| l.tag()),
            _ => None,
        };
        code.unwrap_or_else(|| "en".into())
    }

    fn localization_marks_missing(&self) -> bool {
        let set = self.extension_setting(EXTENSION, "missing", None);
        !matches!(set.map(|e| e.value), Some(SettingData::Bool(false)))
    }

    /// Whether the name of a file alone says that it holds translations.
    fn holds_translations(&self, path: &Path) -> bool {
        let roots: Vec<PathBuf> = self.root_paths();
        may_hold(path)
            && within(&roots, path).is_some_and(|(_, inside)| {
                let name = slashed(inside);
                rules::places(&[&name]).pop().flatten().is_some()
            })
    }

    fn root_paths(&self) -> Vec<PathBuf> {
        let all = self.roots().iter().map(|r| r.root().to_path_buf());
        all.collect()
    }

    /// Files changed on disk.
    pub(crate) fn localization_paths_changed(&mut self, paths: &[PathBuf], rescan: bool) {
        if self.localization.book.is_none() && self.localization.running.is_none() {
            return;
        }
        let roots = self.root_paths();
        let counts = |p: &&PathBuf| {
            relevant(p) && within(&roots, p).is_some_and(|(_, inside)| !is_vendored(inside))
        };
        let changed: Vec<PathBuf> = paths.iter().filter(counts).cloned().collect();
        let state = &mut self.localization;
        state.changed.extend(changed);
        if rescan || state.changed.len() > MAX_CHANGED {
            state.changed.clear();
            state.overflow = true;
        }
    }

    /// The window is shown, or not any more. What is shown is kept up to
    /// date.
    pub fn watch_localization(&mut self, shown: bool) {
        let state = &mut self.localization;
        // Folders that nobody looks at tell of no changes.
        state.overflow |= shown && !state.watched && state.book.is_some();
        state.watched = shown;
    }

    /// The folders with translations: what changes there is seen also when
    /// the tree of files does not show them.
    pub(crate) fn localization_folders(&self) -> &[PathBuf] {
        let book = self.localization.book.as_ref();
        book.map_or(&[], |b| &b.folders)
    }

    /// Read what is not read yet, and show what is wrong in open files.
    pub(crate) fn localization_tick(&mut self) {
        if !self.localization.on {
            return;
        }
        let documents = &self.documents;
        (self.localization.shown).retain(|id, _| documents.contains_key(id));
        let book = self.localization.book.as_ref();
        let in_book = |p: &Path| book.is_some_and(|b| b.places.contains_key(p));
        let open: Vec<DocumentId> = (self.documents.iter())
            .filter(|(_, d)| may_hold(&d.path) && !d.is_large())
            .filter(|(_, d)| in_book(&d.path) || self.holds_translations(&d.path))
            .map(|(id, _)| *id)
            .collect();
        if open.is_empty() && !self.localization.watched {
            return;
        }
        self.localization_typed();
        let state = &self.localization;
        let stale = state.overflow
            || !state.changed.is_empty()
            || state
                .book
                .as_ref()
                .is_none_or(|b| b.compared_with != self.localization_compared_with());
        if stale
            && state.running.is_none()
            && state.failure.is_none()
            && !self.roots().is_empty()
            && let Err(why) = self.start_localization()
        {
            self.localization.failure = Some(why);
        }
        let Some(book) = self.localization.book.clone() else {
            return;
        };
        for id in open {
            let doc = &self.documents[&id];
            let now = doc.revision();
            // The places are of the text that was read.
            let same = match self.localization.read.get(&id) {
                Some(read) => *read == now,
                None => !doc.is_dirty(),
            };
            let ours = |d: &&DocumentDiagnostic| d.source.as_deref() == Some(SOURCE);
            let there = doc.diagnostics.iter().filter(ours).count();
            let done = (self.localization.shown.get(&id))
                .is_some_and(|(b, r, n)| Arc::ptr_eq(b, &book) && *r == now && *n == there);
            if same && !done {
                self.localization_publish(id);
            }
        }
    }

    /// What is typed counts after a pause.
    fn localization_typed(&mut self) {
        let state = &self.localization;
        let Some(book) = state.book.as_ref().filter(|_| state.running.is_none()) else {
            return;
        };
        let mut typed: Vec<(DocumentId, Revision)> = (self.documents.iter())
            .filter(|(id, doc)| {
                let read = state.read.get(id);
                read.map_or(doc.is_dirty(), |r| *r != doc.revision())
                    && (book.places.contains_key(&doc.path)
                        || state.watched && rules::reads_source(&ending(&doc.path)))
            })
            .map(|(id, doc)| (*id, doc.revision()))
            .collect();
        typed.sort_unstable_by_key(|(id, _)| id.0);
        if typed.is_empty() {
            self.localization.typed = None;
            return;
        }
        match &state.typed {
            Some((same, since)) if *same == typed => {
                if since.elapsed() < PAUSE {
                    return;
                }
            }
            _ => {
                self.localization.typed = Some((typed, Instant::now()));
                return;
            }
        }
        let paths = typed.iter().map(|(id, _)| self.documents[id].path.clone());
        let paths: Vec<PathBuf> = paths.collect();
        self.localization.typed = None;
        self.localization.changed.extend(paths);
    }

    pub(crate) fn localization_deadline(&self) -> Option<Instant> {
        let typed = self.localization.typed.as_ref();
        typed.map(|(_, since)| *since + PAUSE)
    }

    fn localization_problems(&self, id: DocumentId) -> Vec<DocumentDiagnostic> {
        let (Some(doc), Some(book)) = (self.documents.get(&id), &self.localization.book) else {
            return Vec::new();
        };
        let Some((group, n)) = book.of_file(&doc.path) else {
            return Vec::new();
        };
        let inspections = self.inspections_for(&doc.path);
        let root = self.owner_root(&doc.path);
        let relative = root.and_then(|w| doc.path.strip_prefix(w.root()).ok());
        let relative = relative.unwrap_or(&doc.path);
        let made = |kind: Kind, at: Range<usize>, message: String| {
            let (code, severity) = told(kind);
            let severity = inspections.severity(severity, Some(SOURCE), Some(code), relative)?;
            Some(DocumentDiagnostic {
                range: doc.text.byte_to_char(at.start)..doc.text.byte_to_char(at.end),
                severity,
                message: message.trim_end_matches('.').to_owned(),
                source: Some(SOURCE.into()),
                code: Some(code.into()),
                unnecessary: false,
            })
        };
        let texts = group.languages[n].texts();
        let mut out: Vec<DocumentDiagnostic> = (texts.faults.iter())
            .filter_map(|(at, why)| made(Kind::Broken, at.clone(), why.clone()))
            .collect();
        let own = group.findings.iter().filter(|f| f.language == n);
        out.extend(own.filter_map(|f| {
            let entry = &texts.entries[f.entry?];
            let at = match f.kind {
                Kind::Extra | Kind::Twice | Kind::Empty => entry.key_at.clone(),
                _ => entry.text_at.clone(),
            };
            made(f.kind, at, f.says.clone())
        }));
        if self.localization_marks_missing() {
            for entry in &texts.entries {
                let message = if group.languages[n].missing.contains(&entry.key) {
                    "There is no text yet".to_owned()
                } else if n == 0 {
                    let without = group
                        .languages
                        .iter()
                        .filter(|l| l.missing.contains(&entry.key));
                    let without: Vec<String> = without.map(Tongue::name).collect();
                    match without.as_slice() {
                        [] => continue,
                        all if all.len() > 6 => {
                            format!("{} languages have no text for this", all.len())
                        }
                        all => format!("No text for this in {}", all.join(", ")),
                    }
                } else {
                    continue;
                };
                out.extend(made(Kind::Missing, entry.key_at.clone(), message));
            }
        }
        out
    }

    fn localization_publish(&mut self, id: DocumentId) {
        let problems = self.localization_problems(id);
        let (Some(doc), Some(book)) = (self.documents.get(&id), &self.localization.book) else {
            return;
        };
        let shown = (Arc::clone(book), doc.revision(), problems.len());
        self.localization.shown.insert(id, shown);
        self.localization_put(id, problems);
    }

    /// Put these in place of our problems of a file; others' stay.
    fn localization_put(&mut self, id: DocumentId, problems: Vec<DocumentDiagnostic>) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let ours = |d: &&DocumentDiagnostic| d.source.as_deref() == Some(SOURCE);
        if doc.diagnostics.iter().filter(ours).eq(problems.iter()) {
            return;
        }
        doc.diagnostics
            .retain(|d| d.source.as_deref() != Some(SOURCE));
        doc.diagnostics.extend(problems);
        if doc.service.is_none() {
            doc.diagnostics_freshness = DiagnosticsFreshness::Versioned {
                version: doc.lsp_version(),
                mapped: false,
            };
        }
        self.mark(Invalidation::Diagnostics { doc: None });
    }

    /// The settings or a file of them changed.
    pub(crate) fn localization_settings_changed(&mut self) {
        self.localization.shown.clear();
    }

    /// Read the translations of the open folders. Replaces what is running.
    ///
    /// # Errors
    ///
    /// Why it is not done.
    pub fn read_localization(&mut self) -> Result<(), String> {
        self.localization.overflow = true;
        self.start_localization()
    }

    /// Read what changed since the last time, or everything.
    fn start_localization(&mut self) -> Result<(), String> {
        if !self.localization.on {
            return Err(OFF.into());
        }
        if self.roots().is_empty() {
            return Err("Open a folder first.".into());
        }
        let waiting = self.localization.waiting.take();
        self.cancel_localization();
        self.localization.waiting = waiting;
        let stop = Arc::new(AtomicBool::new(false));
        let listing = self.file_listing_job(
            SearchLimits {
                max_files: MAX_LISTED,
                max_file_bytes: MAX_BYTES,
                ..SearchLimits::default()
            },
            Arc::clone(&stop),
        )?;
        // What was typed and is not saved counts too, and no longer does
        // when it was given up.
        let state = &self.localization;
        let mut changed = state.changed.clone();
        for (id, doc) in self.documents.iter().filter(|(_, d)| relevant(&d.path)) {
            let read = state.read.get(id);
            if doc.is_dirty() || read.is_some_and(|r| *r != doc.revision()) {
                changed.insert(doc.path.clone());
            }
        }
        if let Some(book) = &state.book {
            // Closed without saving.
            let from_open = book.files.iter().filter(|(_, f)| f.stamp.is_none());
            changed.extend(from_open.map(|(p, _)| p.clone()));
            // Neither translations nor sources.
            changed.retain(|p| {
                book.files.contains_key(p) || may_hold(p) || rules::reads_source(&ending(p))
            });
        }
        let all = state.overflow || state.book.is_none();
        let work = Work::Read(Box::new(Reading {
            listing,
            roots: self.root_paths(),
            open: (self.documents.values())
                .filter(|d| d.is_dirty() && relevant(&d.path))
                .map(|d| (d.path.clone(), d.text.text()))
                .collect(),
            compared_with: self.localization_compared_with(),
            last: state.book.clone(),
            changed: (!all).then_some(changed),
            stop: Arc::clone(&stop),
        }));
        let read = self.documents.iter().map(|(id, d)| (*id, d.revision()));
        let read: HashMap<DocumentId, Revision> = read.collect();
        self.run_localization(work, stop, false)?;
        self.localization.read = read;
        self.localization.changed.clear();
        self.localization.overflow = false;
        Ok(())
    }

    fn run_localization(
        &mut self,
        work: Work,
        stop: Arc<AtomicBool>,
        write: bool,
    ) -> Result<(), String> {
        let job = (self.background.submit(Job::Localization(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::Localization);
        self.localization.running = Some(Running { job, stop, write });
        Ok(())
    }

    /// Stop reading or writing; what was read stays.
    pub fn cancel_localization(&mut self) {
        let state = &mut self.localization;
        (state.waiting, state.failure, state.proposal) = (None, None, None);
        if let Some(running) = state.running.take() {
            running.stop.store(true, Ordering::Relaxed);
            self.background.cancel(running.job);
            // What it was to read is read the next time.
            state.overflow |= !running.write;
        }
    }

    pub(super) fn finish_localization(
        &mut self,
        job: JobId,
        outcome: Outcome,
        events: &mut Vec<IdeEvent>,
    ) {
        let state = &mut self.localization;
        let Outcome::Localization(done) = outcome else {
            // It was given up, or it failed.
            if let Some(r) = state.running.take_if(|r| r.job == job) {
                r.stop.store(true, Ordering::Relaxed);
                state.waiting = None;
                state.failure = Some("This could not be done.".into());
            }
            return;
        };
        let mut ours = |stop: &Arc<AtomicBool>| {
            let same = |r: &mut Running| Arc::ptr_eq(&r.stop, stop);
            state.running.take_if(same).is_some()
        };
        match *done {
            Done::Read(stop, book) if ours(&stop) => match book {
                Ok(book) => {
                    state.book = Some(Arc::new(book));
                    if let Some(asked) = state.waiting.take() {
                        self.answer_localization(&asked, events);
                    }
                }
                Err(why) => {
                    state.waiting = None;
                    state.failure = Some(why);
                }
            },
            Done::Written(stop, change) if ours(&stop) => match change {
                Ok(proposal) => state.proposal = Some(proposal),
                Err(why) => events.push(IdeEvent::Notice(Notice::Warning(why))),
            },
            _ => {}
        }
    }

    /// Folders were closed or opened: what was read is of others.
    pub(crate) fn recheck_localization(&mut self) {
        let Some(book) = &self.localization.book else {
            return;
        };
        if book.roots != self.root_paths() {
            self.cancel_localization();
            self.localization.book = None;
        }
    }

    /// What was read.
    pub fn localization_book(&self) -> Option<&Arc<Book>> {
        self.localization.book.as_ref()
    }

    /// Whether the files are read at this moment.
    pub fn reading_localization(&self) -> bool {
        (self.localization.running.as_ref()).is_some_and(|r| !r.write)
    }

    pub fn localization_failure(&self) -> Option<&str> {
        self.localization.failure.as_deref()
    }

    /// The key at the caret of a source, and whether it stands between
    /// quotes.
    fn key_asked_at_caret(&self, id: DocumentId) -> Option<(String, bool)> {
        let doc = self.documents.get(&id)?;
        let ending = ending(&doc.path);
        if doc.is_large() || !rules::reads_source(&ending) {
            return None;
        }
        let text = doc.text.text();
        let caret = doc.text.char_to_byte(doc.selection.head);
        let book = self.localization.book.as_ref();
        let classes = book.map_or(&[][..], |b| &b.classes);
        let all = rules::uses(&ending, &text, classes).lookups;
        let found = all
            .into_iter()
            .find(|l| l.at.start <= caret && caret <= l.at.end)?;
        let quoted = text[..found.at.start].ends_with(['"', '\'', '`']);
        Some((found.key, quoted))
    }

    /// The key at the caret of a translation file.
    fn key_at_caret(&self, id: DocumentId) -> Option<String> {
        let doc = self.documents.get(&id)?;
        let book = self.localization.book.as_ref()?;
        let (_, place) = book.places.get(&doc.path)?;
        let caret = doc.text.char_to_byte(doc.selection.head);
        let texts = rules::read(place.format, &doc.text.text());
        let on = |at: &Range<usize>| at.start <= caret && caret <= at.end;
        let found = texts
            .entries
            .into_iter()
            .find(|e| on(&e.key_at) || on(&e.text_at));
        found.map(|e| e.key)
    }

    /// Go to the text of the key at the caret, if it stands between quotes:
    /// names are for the language to answer. `false` when there is none.
    pub(crate) fn localization_definition(&mut self, id: DocumentId) -> bool {
        if !self.localization.on {
            return false;
        }
        match self.key_asked_at_caret(id) {
            Some((key, true)) => {
                self.ask_localization(Asked::Translation(key));
                true
            }
            _ => false,
        }
    }

    /// Go to the text of the key at the caret, also of a name.
    ///
    /// # Errors
    ///
    /// Why there is nothing to go to.
    pub fn go_to_translation(&mut self, id: DocumentId) -> Result<(), String> {
        if !self.localization.on {
            return Err(OFF.into());
        }
        let (key, _) = self
            .key_asked_at_caret(id)
            .ok_or("There is no key of a translation at the caret.")?;
        self.ask_localization(Asked::Translation(key));
        Ok(())
    }

    /// List where sources ask for the key at the caret of a translation
    /// file. `false` when there is none.
    pub(crate) fn localization_references(&mut self, id: DocumentId) -> bool {
        if !self.localization.on {
            return false;
        }
        let Some(key) = self.key_at_caret(id) else {
            return false;
        };
        self.ask_localization(Asked::Uses(key));
        true
    }

    fn ask_localization(&mut self, asked: Asked) {
        let state = &self.localization;
        let typed = self.documents.iter().any(|(id, doc)| {
            let read = state.read.get(id);
            read.map_or(doc.is_dirty(), |r| *r != doc.revision()) && relevant(&doc.path)
        });
        if state.book.is_none() || state.overflow || !state.changed.is_empty() || typed {
            let busy = self.reading_localization() && self.localization.changed.is_empty();
            self.localization.waiting = Some(asked);
            if !busy && let Err(why) = self.start_localization() {
                self.localization.waiting = None;
                self.notices.push(Notice::Warning(why));
            }
            return;
        }
        let mut events = Vec::new();
        self.answer_localization(&asked, &mut events);
        self.pending_events.extend(events);
        (self.waker)();
    }

    fn answer_localization(&mut self, asked: &Asked, events: &mut Vec<IdeEvent>) {
        let Some(book) = self.localization.book.clone() else {
            return;
        };
        let mut say = |what: String| events.push(IdeEvent::Notice(Notice::Info(what)));
        match asked {
            Asked::Translation(key) => {
                let own = key.split_once(':').map(|(_, k)| k);
                let mut items = Vec::new();
                let all = [Some(key.as_str()), own];
                for key in all.into_iter().flatten() {
                    for group in &book.groups {
                        for language in &group.languages {
                            let forms =
                                [key.to_owned(), format!("{key}_other"), format!("{key}_one")];
                            let same = |e: &&Entry| {
                                forms.contains(&e.key)
                                    || e.key.split(CONTEXT).next_back() == Some(key)
                            };
                            let Some(entry) = language.texts().entries.iter().find(same) else {
                                continue;
                            };
                            let (line, character) = language.place(entry);
                            items.push(LocationItem {
                                path: language.path.clone(),
                                position: at(line, character),
                                preview: Some(entry.text.clone()),
                                project: Some(language.name()),
                                ..Default::default()
                            });
                        }
                    }
                    if !items.is_empty() {
                        break;
                    }
                }
                match items.as_slice() {
                    [] => say(format!("No translation file has “{key}”")),
                    [one] => {
                        let (path, position) = (one.path.clone(), one.position);
                        self.go_to_path(&path, position, events);
                    }
                    _ => self.show_locations(LocationList {
                        title: format!("{}: {} languages", shown_key(key), items.len()),
                        items,
                        ..Default::default()
                    }),
                }
            }
            Asked::Uses(key) => {
                // i18next asks for the key without its form.
                let base = key.rsplit_once('_').map_or("", |(b, _)| b);
                let text = key.split(CONTEXT).next_back().unwrap_or(key);
                let found = [key.as_str(), text, base].map(|k| book.uses(k));
                let found = found.into_iter().find(|u| !u.is_empty()).unwrap_or(&[]);
                if found.is_empty() {
                    return say(match book.dynamic() {
                        0 => "No source was found that asks for this key".into(),
                        n => format!(
                            "No source was found that asks for this key, but {n} places put theirs together while the program runs"
                        ),
                    });
                }
                self.show_locations(LocationList {
                    title: format!("{}: {} places in sources", shown_key(key), found.len()),
                    references: true,
                    items: found.iter().map(|u| book.use_at(u, key)).collect(),
                    partial: vec!["Found in the text of the sources, not by a compiler.".into()],
                    ..Default::default()
                });
            }
        }
    }

    /// Where a source asks for a key.
    pub fn show_translation_uses(&mut self, key: &str) -> Result<(), String> {
        if !self.localization.on {
            return Err(OFF.into());
        }
        self.ask_localization(Asked::Uses(key.to_owned()));
        Ok(())
    }

    /// Make a change of a group. It is made on a worker and comes as a
    /// proposal ([`Ide::take_localization_proposal`]).
    ///
    /// # Errors
    ///
    /// Why it cannot be.
    pub fn change_translations(&mut self, group: &str, change: Change) -> Result<(), String> {
        if !self.localization.on {
            return Err(OFF.into());
        }
        if self.reading_localization() {
            return Err("The translations are being read. Try again in a moment.".into());
        }
        let book = self
            .localization
            .book
            .clone()
            .ok_or("Nothing was read yet.")?;
        let open = self.documents.values().filter(|d| relevant(&d.path));
        let open = open.map(|d| {
            let target = ChangeTarget::Document {
                id: d.id,
                revision: d.revision(),
            };
            (d.path.clone(), (target, d.text.text()))
        });
        let open = open.collect();
        let stop = Arc::new(AtomicBool::new(false));
        let work = Work::Write(Box::new(Writing {
            book,
            group: group.to_owned(),
            change,
            open,
            stop: Arc::clone(&stop),
        }));
        self.cancel_localization();
        self.run_localization(work, stop, true)
    }

    /// The change that is ready to be reviewed, once.
    pub fn take_localization_proposal(&mut self) -> Option<EditProposal> {
        self.localization.proposal.take()
    }
}
