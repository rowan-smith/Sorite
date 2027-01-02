//! Steps of `.feature` files and their definitions (P4E-060,
//! `sorite.gherkin`).
//!
//! The files of the open folders are read on a worker once a feature file is
//! open or the window is shown: the features here, and the step definitions
//! by the modules of their languages ([`ide_languages::steps`]). After that
//! only files that change are read again. Which definition a step means is
//! [`ide_languages::gherkin`]'s to say. Nothing runs.
//!
//! What cannot be read from the source is never called missing.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use ide_contracts::Origin;
use ide_extensions::settings::SettingData;
use ide_languages::gherkin::{
    self as rules, BlockKind, Feature, Matcher, beginning, cases, compile, example, expression_for,
};
use ide_languages::inspections::{Certainty, InspectionFamily, SourceKind};
use ide_languages::lsp::lsp_types;
use ide_languages::provider::{RootMarker, project_root_for};
use ide_languages::steps::{Parameter, Pattern, Skeleton, StepReader, Steps};
use ide_text::{Revision, Utf16Position};

use super::stylesheets::{Lines, ending, stopped};
use super::{Ide, IdeEvent, Notice};
use crate::background::{Job, JobId, Outcome};
use crate::code_health::is_vendored;
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::{DiagnosticsFreshness, DocumentDiagnostic, DocumentId, Severity};
use crate::invalidations::Invalidation;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::search::{SearchJob, SearchLimits, SearchOutput};
use crate::semantics::{LocationItem, LocationList};
use crate::transaction::{
    ChangeKind, ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange,
};

pub use ide_languages::gherkin::{StepKind, Why};

/// The bundled extension that the window belongs to.
pub const EXTENSION: &str = "sorite.gherkin";
pub const VIEW: &str = "sorite.gherkin.steps";
/// Opens the window.
pub const SHOW: &str = "sorite.gherkin.show";
/// Writes definitions for the steps of the file that have none.
pub const WRITE: &str = "sorite.gherkin.write";
const COMMANDS: [(&str, &str, &str); 2] = [
    (SHOW, "Show Steps", "View"),
    (WRITE, "Write Missing Step Definitions", "Refactor"),
];

/// What the findings say they are from, in the problems and the settings.
pub const SOURCE: &str = "Cucumber";
const MISSING: &str = "missing-step";
const SEVERAL: &str = "ambiguous-step";

/// Says that an action is ours and not of a language server.
pub(crate) const WRITE_KIND: &str = "quickfix.sorite-gherkin";

const MAX_LISTED: usize = 100_000;
/// Larger files are not read.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_FEATURES: usize = 5_000;
pub const MAX_DEFINITIONS: usize = 20_000;
/// Cases of one file that are looked at.
const MAX_CASES: usize = 2_000;
/// Files that are read again by name. With more, all are looked at.
const MAX_CHANGED: usize = 200;
/// Definitions that are written at once.
const MAX_WRITTEN: usize = 100;
/// How long nobody types before what was typed is read.
const PAUSE: Duration = Duration::from_millis(700);
/// Files that are asked whether definitions can be written there.
const MAX_ASKED: usize = 20;

pub(crate) fn families() -> [InspectionFamily; 1] {
    [InspectionFamily {
        sources: &[SOURCE],
        code_prefixes: &[],
        kind: SourceKind::Sorite,
        certainty: Certainty::Heuristic,
        category: "Cucumber",
        explanation: "Whether the steps of this file have a definition, as far as the source of the step definitions alone tells it. A step is only called missing when every definition of the project could be read.",
        docs: Some("https://sorite.dev/guides/gherkin#{code}"),
        docs_lowercase: true,
        suppress: None,
        suppress_skip_extensions: &[],
    }]
}

/// What a step means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fit {
    /// Into [`Book::definitions`]. More than one where the tool takes the
    /// first, or where languages have their own.
    Found(Vec<usize>),
    /// Only definitions of other projects fit. Whether the tool takes them
    /// is not known.
    Elsewhere(Vec<usize>),
    /// The tool refuses to choose.
    Several(Vec<usize>),
    Missing,
    /// Nothing that could be read fits, and why that says little.
    NotKnown(String),
}

/// A step of a feature file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stood {
    /// Zero-based.
    pub line: u32,
    pub kind: StepKind,
    pub keyword: String,
    /// As written.
    pub text: String,
    /// With the values of a row, when that is what the fit is about.
    pub filled: Option<String>,
    pub fit: Fit,
    /// Bytes of the keyword and the text.
    at: Range<usize>,
    text_at: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeatureFile {
    pub path: PathBuf,
    pub label: String,
    /// What it is called in it.
    pub name: String,
    /// Into [`Book::projects`].
    pub project: usize,
    /// Scenarios, and how often they run with the rows of their examples.
    pub scenarios: usize,
    pub cases: usize,
    pub steps: Vec<Stood>,
    /// Lines that are no Gherkin.
    pub faults: usize,
}

#[derive(Debug)]
pub struct Defined {
    pub path: PathBuf,
    pub label: String,
    pub project: usize,
    pub line: u32,
    /// UTF-16.
    pub character: u32,
    pub kind: StepKind,
    /// As it is written.
    pub pattern: Pattern,
    /// The function, if it has a name.
    pub name: Option<String>,
    /// Steps that mean it: the feature file and the step in it.
    pub uses: Vec<(usize, usize)>,
    /// Why it cannot be tried.
    pub why: Option<Why>,
    /// It only counts in some scenarios.
    pub scoped: bool,
    matcher: Option<Matcher>,
    reader: usize,
}

impl Defined {
    pub fn text(&self) -> &str {
        match &self.pattern {
            Pattern::Expression(s) | Pattern::Words(s) | Pattern::Unread(s) => s,
            Pattern::Regex { source, .. } | Pattern::Parse { source, .. } => source,
        }
    }

    /// Its kinds of parameters that nobody told about.
    pub fn unknown(&self) -> &[String] {
        self.matcher.as_ref().map_or(&[], |m| &m.unknown)
    }
}

/// A tag and where it stands: the feature file and the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tagged {
    pub name: String,
    pub places: Vec<(usize, u32)>,
}

/// The features of the open folders and their step definitions.
#[derive(Debug)]
pub struct Book {
    pub at: SystemTime,
    pub roots: Vec<PathBuf>,
    /// Folders, each with the name it is shown by.
    pub projects: Vec<(PathBuf, String)>,
    pub features: Vec<FeatureFile>,
    pub definitions: Vec<Defined>,
    pub tags: Vec<Tagged>,
    /// Files that could not be read, or are too large.
    pub unread: usize,
    pub cut: Option<&'static str>,
    files: BTreeMap<PathBuf, Arc<ReadFile>>,
    /// The definitions of each project.
    by_project: Vec<Vec<usize>>,
    /// Definitions by what their steps begin with, and how long that is.
    by_beginning: HashMap<String, Vec<usize>>,
    lengths: BTreeSet<usize>,
    /// The languages of the definitions of each project.
    speaks: Vec<Vec<usize>>,
    /// How many definitions of each language could not be read.
    closed: Vec<usize>,
    readers: Readers,
    /// Of files that do not say theirs.
    language: String,
}

impl Book {
    /// How many steps have none, more than one, or cannot be told.
    pub fn counts(&self) -> (usize, usize, usize) {
        let steps = self.features.iter().flat_map(|f| &f.steps);
        steps.fold((0, 0, 0), |(a, b, c), s| match s.fit {
            Fit::Missing => (a + 1, b, c),
            Fit::Several(_) => (a, b + 1, c),
            Fit::NotKnown(_) | Fit::Elsewhere(_) => (a, b, c + 1),
            Fit::Found(_) => (a, b, c),
        })
    }

    /// Whether it can be said that no step means a definition: every
    /// feature was read, and it could be tried.
    pub fn unused(&self, definition: &Defined) -> bool {
        definition.uses.is_empty()
            && definition.why.is_none()
            && self.cut.is_none()
            && self.unread == 0
            && self.features.iter().all(|f| f.faults == 0)
    }

    /// Whether the same files would be read in the same way.
    fn read_with(&self, readers: &Readers, language: &str) -> bool {
        let all = readers.iter().map(|r| r.extensions());
        self.language == language && self.readers.iter().map(|r| r.extensions()).eq(all)
    }

    fn judge(
        &self,
        text: &str,
        kind: StepKind,
        project: Option<usize>,
        known: &mut HashMap<(StepKind, String), Fit>,
    ) -> Fit {
        if let Some(fit) = known.get(&(kind, text.to_owned())) {
            return fit.clone();
        }
        let fit = self.fit(text, kind, project);
        known.insert((kind, text.to_owned()), fit.clone());
        fit
    }

    fn fit(&self, text: &str, kind: StepKind, project: Option<usize>) -> Fit {
        // Most need not be tried: their steps begin with other words.
        let begins = (self.lengths.iter()).map_while(|n| (*n <= text.len()).then_some(*n));
        let mut candidates: Vec<usize> = begins
            .filter_map(|n| self.by_beginning.get(text.get(..n)?))
            .flatten()
            .copied()
            .collect();
        candidates.sort_unstable();
        // Those that are sure to fit, and those that may.
        let among = |definitions: &mut dyn Iterator<Item = usize>| {
            let (mut sure, mut maybe) = (Vec::new(), Vec::new());
            for n in definitions {
                let definition = &self.definitions[n];
                let asks = self.readers[definition.reader].kinds_matter();
                let any = |k| k == StepKind::Any;
                if asks && kind != definition.kind && !any(kind) && !any(definition.kind) {
                    continue;
                }
                let Some(matcher) = &definition.matcher else {
                    continue;
                };
                if matcher.matches(text).is_some() {
                    match matcher.unknown.is_empty() && !definition.scoped {
                        true => sure.push(n),
                        false => maybe.push(n),
                    }
                }
            }
            (sure, maybe)
        };
        let own: &[usize] = project.map_or(&[], |p| &self.by_project[p]);
        let of_own = |n: &usize| project.is_some_and(|p| self.definitions[*n].project == p);
        let (sure, maybe) = among(&mut candidates.iter().copied().filter(of_own));
        if !sure.is_empty() {
            let one_too_many = sure.iter().any(|n| {
                let reader = self.definitions[*n].reader;
                let same = sure
                    .iter()
                    .filter(|m| self.definitions[**m].reader == reader);
                self.readers[reader].refuses_several() && same.count() > 1
            });
            return match one_too_many {
                true => Fit::Several(sure),
                false => Fit::Found(sure),
            };
        }
        if !maybe.is_empty() {
            return Fit::Found(maybe);
        }
        // A project can take the steps of another, in its own language when
        // it has some.
        let speaks = project.map_or(&[][..], |p| &self.speaks[p]);
        let near = |d: &Defined| speaks.is_empty() || speaks.contains(&d.reader);
        let others = candidates.iter().copied();
        let others = others.filter(|n| !of_own(n) && near(&self.definitions[*n]));
        let (sure, maybe) = among(&mut others.into_iter());
        if !sure.is_empty() || !maybe.is_empty() {
            return Fit::Elsewhere(if sure.is_empty() { maybe } else { sure });
        }
        if self.cut.is_some() {
            return Fit::NotKnown("Not every file was read.".into());
        }
        if own.is_empty() {
            return Fit::NotKnown(
                "No step definitions that Sorite reads were found in this project.".into(),
            );
        }
        let closed: usize = speaks.iter().map(|r| self.closed[*r]).sum();
        match closed {
            0 => Fit::Missing,
            1 => Fit::NotKnown("No definition fits, and one could not be read.".into()),
            n => Fit::NotKnown(format!("No definition fits, and {n} could not be read.")),
        }
    }

    /// Each step of a file with what it means, over all rows.
    fn stood(&self, feature: &Feature, lines: &Lines, project: Option<usize>) -> Vec<Stood> {
        let (all, more) = cases(feature, MAX_CASES);
        let mut filled: BTreeMap<(usize, usize), BTreeSet<&str>> = BTreeMap::new();
        for step in all.iter().flat_map(|c| &c.steps) {
            filled.entry(step.step).or_default().insert(&step.text);
        }
        let mut known = HashMap::new();
        let mut out = Vec::new();
        for (b, block) in feature.blocks.iter().enumerate() {
            for (s, step) in block.steps.iter().enumerate() {
                let mut worst: Option<(u8, Fit, Option<String>)> = None;
                let mut found: BTreeSet<usize> = BTreeSet::new();
                for text in filled.get(&(b, s)).into_iter().flatten() {
                    let fit = self.judge(text, step.kind, project, &mut known);
                    let weight = match &fit {
                        Fit::Found(all) => {
                            found.extend(all);
                            0
                        }
                        Fit::Elsewhere(_) => 1,
                        Fit::NotKnown(_) => 2,
                        Fit::Several(_) => 3,
                        Fit::Missing => 4,
                    };
                    if worst.as_ref().is_none_or(|(w, ..)| *w < weight) {
                        let other = *text != step.text;
                        worst = Some((weight, fit, other.then(|| (*text).to_owned())));
                    }
                }
                let (fit, filled) = match worst {
                    Some((0, ..)) => (Fit::Found(found.into_iter().collect()), None),
                    Some((_, fit, filled)) => (fit, filled),
                    // No case has it: examples without a row, or too many.
                    None => match self.judge(&step.text, step.kind, project, &mut known) {
                        Fit::Missing if more => {
                            (Fit::NotKnown("Not every case was looked at.".into()), None)
                        }
                        Fit::Missing => (
                            Fit::NotKnown("No row of examples says what it runs as.".into()),
                            None,
                        ),
                        fit => (fit, None),
                    },
                };
                out.push(Stood {
                    line: lines.place(step.at.start).0,
                    kind: step.kind,
                    keyword: step.keyword.clone(),
                    text: step.text.clone(),
                    filled,
                    fit,
                    at: step.at.clone(),
                    text_at: step.text_at.clone(),
                });
            }
        }
        out.sort_by_key(|s| s.at.start);
        out
    }

    fn feature(&self, path: &Path) -> Option<&FeatureFile> {
        self.features.iter().find(|f| f.path == path)
    }

    fn location(&self, definition: usize) -> LocationItem {
        let d = &self.definitions[definition];
        LocationItem {
            path: d.path.clone(),
            position: at(d.line, d.character),
            preview: Some(d.text().to_owned()),
            project: Some(self.projects[d.project].1.clone()),
            ..Default::default()
        }
    }

    fn uses(&self, definitions: &[usize]) -> Vec<LocationItem> {
        let uses = definitions.iter().flat_map(|d| &self.definitions[*d].uses);
        let uses: BTreeSet<(usize, usize)> = uses.copied().collect();
        uses.into_iter()
            .map(|(f, s)| {
                let (file, step) = (&self.features[f], &self.features[f].steps[s]);
                LocationItem {
                    path: file.path.clone(),
                    position: at(step.line, 0),
                    preview: Some(format!("{} {}", step.keyword, step.text)),
                    project: Some(self.projects[file.project].1.clone()),
                    ..Default::default()
                }
            })
            .collect()
    }
}

fn at(line: u32, character: u32) -> Utf16Position {
    Utf16Position { line, character }
}

type Readers = Vec<&'static dyn StepReader>;

fn reader_of(readers: &Readers, path: &Path) -> Option<usize> {
    let ending = ending(path);
    readers
        .iter()
        .position(|r| r.extensions().contains(&ending.as_str()))
}

fn is_feature(path: &Path) -> bool {
    ending(path) == rules::EXTENSION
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
    /// It has no steps.
    Nothing,
    Unread,
    Feature {
        feature: Feature,
        lines: Lines,
    },
    Steps {
        reader: usize,
        steps: Steps,
        /// Of its definitions.
        places: Vec<(u32, u32)>,
    },
}

fn stamp_of(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

pub(crate) enum Work {
    Read(Box<Reading>),
    /// At one open feature file.
    Look {
        id: DocumentId,
        revision: u64,
        path: PathBuf,
        text: ide_text::Rope,
        language: String,
        book: Arc<Book>,
        places: Places,
    },
    Write(Box<Writing>),
}

/// Where projects begin.
#[derive(Debug, Clone)]
pub(crate) struct Places {
    roots: Vec<PathBuf>,
    markers: Vec<RootMarker>,
}

impl Places {
    /// The folder of the project that a file is in, never above the folder
    /// that is open.
    fn project(&self, path: &Path) -> PathBuf {
        let root = (self.roots.iter())
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.as_os_str().len());
        let parent = path.parent().unwrap_or(path);
        let depth = root.map_or(1, |r| {
            let within = parent.strip_prefix(r).unwrap_or(parent);
            within.components().count() + 1
        });
        let found = project_root_for(path, &self.markers, depth, 512);
        // Without a mark the whole folder is one.
        match found == parent && !self.marked(parent) {
            true => root.cloned().unwrap_or(found),
            false => found,
        }
    }

    fn marked(&self, folder: &Path) -> bool {
        let names = std::fs::read_dir(folder).into_iter().flatten().take(512);
        names.flatten().any(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            self.markers.iter().any(|m| m.matches(&name))
        })
    }

    fn label(&self, path: &Path) -> String {
        let root = (self.roots.iter())
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.as_os_str().len());
        let Some(root) = root else {
            return path.display().to_string();
        };
        let within = path.strip_prefix(root).unwrap_or(path);
        let parts: Vec<_> = (within.components())
            .map(|c| c.as_os_str().to_string_lossy())
            .collect();
        let name = root.file_name().and_then(|n| n.to_str()).unwrap_or("");
        match (self.roots.len(), parts.is_empty()) {
            (_, true) => name.to_owned(),
            (1, false) => parts.join("/"),
            _ => format!("{name}/{}", parts.join("/")),
        }
    }
}

pub(crate) struct Reading {
    listing: SearchJob,
    places: Places,
    open: HashMap<PathBuf, String>,
    readers: Readers,
    language: String,
    last: Option<Arc<Book>>,
    /// Only these are read again, unless one of them is new.
    changed: Option<BTreeSet<PathBuf>>,
    stop: Arc<AtomicBool>,
}

pub(crate) struct Writing {
    book: Arc<Book>,
    places: Places,
    feature: PathBuf,
    language: String,
    /// The lines of the steps, or all that have none.
    lines: Option<Vec<u32>>,
    into: Option<PathBuf>,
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
    Looked {
        id: DocumentId,
        revision: u64,
        book: Arc<Book>,
        steps: Vec<Stood>,
    },
    Written(Arc<AtomicBool>, Result<EditProposal, String>),
}

impl Work {
    pub(crate) fn run(self) -> Done {
        match self {
            Work::Read(work) => {
                let book = work.read();
                Done::Read(work.stop, book)
            }
            Work::Look {
                id,
                revision,
                path,
                text,
                language,
                book,
                places,
            } => {
                let text = text.to_string();
                let steps = match rules::read(&text, &language) {
                    Some(feature) => {
                        let project = project_in(&book, &places, &path);
                        book.stood(&feature, &Lines::new(&text), project)
                    }
                    None => Vec::new(),
                };
                Done::Looked {
                    id,
                    revision,
                    book,
                    steps,
                }
            }
            Work::Write(work) => {
                let proposal = work.proposal();
                Done::Written(work.stop, proposal)
            }
        }
    }
}

fn project_in(book: &Book, places: &Places, path: &Path) -> Option<usize> {
    if let Some(known) = book.feature(path) {
        return Some(known.project);
    }
    let root = places.project(path);
    book.projects.iter().position(|(r, _)| *r == root)
}

impl Reading {
    fn read(&self) -> Result<Book, String> {
        let last = self.last.as_ref();
        let last = last.filter(|b| b.read_with(&self.readers, &self.language));
        let known = last.map(|b| &b.files);
        let mut cut = None;
        let mut files: BTreeMap<PathBuf, Arc<ReadFile>> = BTreeMap::new();
        let few = match (&self.changed, last) {
            (Some(changed), Some(last)) => {
                files.clone_from(&last.files);
                cut = last.cut;
                let mut new = false;
                for path in changed {
                    stopped(&self.stop)?;
                    if !files.contains_key(path) {
                        // Whether it counts is for the listing to say.
                        new |= path.is_file();
                    } else if self.open.contains_key(path) || path.is_file() {
                        files.insert(path.clone(), Arc::new(self.file(path)));
                    } else {
                        files.remove(path);
                    }
                }
                !new
            }
            _ => false,
        };
        if !few {
            files.clear();
            let SearchOutput::Files(listed, more, _) = self.listing.run() else {
                return Err("The files could not be listed.".into());
            };
            cut = more.map(|_| "There are more files than are listed.");
            for path in &listed {
                if !is_feature(path) && reader_of(&self.readers, path).is_none() {
                    continue;
                }
                let root = self.places.roots.iter().find(|r| path.starts_with(r));
                let within = root.and_then(|r| path.strip_prefix(r).ok());
                if is_vendored(within.unwrap_or(path)) {
                    continue;
                }
                stopped(&self.stop)?;
                let same = known.and_then(|k| k.get(path)).filter(|old| {
                    !self.open.contains_key(path)
                        && old.stamp.is_some()
                        && old.stamp == stamp_of(path)
                });
                let read = match same {
                    Some(old) => Arc::clone(old),
                    None => Arc::new(self.file(path)),
                };
                files.insert(path.clone(), read);
            }
        }
        self.book(files, cut)
    }

    fn file(&self, path: &Path) -> ReadFile {
        let (stamp, text) = match self.open.get(path) {
            Some(text) => (None, Some(text.clone())),
            None => (
                stamp_of(path),
                ide_languages::support::read_small_file(path, MAX_BYTES),
            ),
        };
        let said = match text.filter(|t| !t.contains('\0')) {
            Some(text) => self.said(path, &text),
            // A large program is not where steps are.
            None if is_feature(path) => Said::Unread,
            None => Said::Nothing,
        };
        ReadFile { stamp, said }
    }

    fn said(&self, path: &Path, text: &str) -> Said {
        if is_feature(path) {
            return match rules::read(text, &self.language) {
                Some(feature) => Said::Feature {
                    feature,
                    lines: Lines::new(text),
                },
                None => Said::Unread,
            };
        }
        let Some(reader) = reader_of(&self.readers, path) else {
            return Said::Nothing;
        };
        if !self.readers[reader].likely(text) {
            return Said::Nothing;
        }
        let steps = self.readers[reader].read(&self.places.label(path), text);
        if steps == Steps::default() {
            return Said::Nothing;
        }
        let lines = Lines::new(text);
        let places = steps.definitions.iter();
        Said::Steps {
            reader,
            places: places.map(|d| lines.place(d.at.start)).collect(),
            steps,
        }
    }

    fn book(
        &self,
        files: BTreeMap<PathBuf, Arc<ReadFile>>,
        cut: Option<&'static str>,
    ) -> Result<Book, String> {
        let mut book = Book {
            at: SystemTime::now(),
            roots: self.places.roots.clone(),
            projects: Vec::new(),
            features: Vec::new(),
            definitions: Vec::new(),
            tags: Vec::new(),
            unread: 0,
            cut,
            files: BTreeMap::new(),
            by_project: Vec::new(),
            by_beginning: HashMap::new(),
            lengths: BTreeSet::new(),
            speaks: Vec::new(),
            closed: vec![0; self.readers.len()],
            readers: self.readers.clone(),
            language: self.language.clone(),
        };
        // Files of a folder are of the same project.
        let mut of_folder: HashMap<PathBuf, usize> = HashMap::new();
        let mut project = |path: &Path, book: &mut Book| {
            let folder = path.parent().unwrap_or(path).to_path_buf();
            *of_folder.entry(folder).or_insert_with(|| {
                let root = self.places.project(path);
                let known = book.projects.iter().position(|(r, _)| *r == root);
                known.unwrap_or_else(|| {
                    let label = self.places.label(&root);
                    book.projects.push((root, label));
                    book.by_project.push(Vec::new());
                    book.speaks.push(Vec::new());
                    book.projects.len() - 1
                })
            })
        };
        let mut parameters: Vec<(usize, &Parameter)> = Vec::new();
        // What a file settles for its folder, the inner folders last.
        let mut settled: Vec<(&Path, usize, &str)> = Vec::new();
        for (path, file) in &files {
            if let Said::Steps { steps, reader, .. } = &file.said {
                let folder = path.parent().unwrap_or(path);
                settled.extend(steps.matcher.iter().map(|m| (folder, *reader, m.as_str())));
                let of = project(path, &mut book);
                parameters.extend(steps.parameters.iter().map(|p| (of, p)));
            }
        }
        settled.sort_by_key(|(folder, ..)| folder.components().count());
        for (path, file) in &files {
            stopped(&self.stop)?;
            let Said::Steps {
                reader,
                steps,
                places,
            } = &file.said
            else {
                continue;
            };
            let of = project(path, &mut book);
            // Its own kinds first, and then those of the others.
            let mut own: Vec<&Parameter> = Vec::new();
            for near in [true, false] {
                let some = parameters.iter().filter(|(p, _)| (*p == of) == near);
                for (_, parameter) in some {
                    if near || !own.iter().any(|o| o.name == parameter.name) {
                        own.push(parameter);
                    }
                }
            }
            if !steps.definitions.is_empty() && !book.speaks[of].contains(reader) {
                book.speaks[of].push(*reader);
            }
            let label = self.places.label(path);
            let mut settles = settled.iter().rev();
            let set = settles.find(|(folder, r, _)| r == reader && path.starts_with(folder));
            for (definition, (line, character)) in steps.definitions.iter().zip(places) {
                if book.definitions.len() == MAX_DEFINITIONS {
                    book.cut = Some("There are more step definitions than are read.");
                    break;
                }
                let pattern = match set {
                    Some((.., m)) if definition.usual => {
                        self.readers[*reader].as_set(&definition.pattern, m)
                    }
                    _ => definition.pattern.clone(),
                };
                let (matcher, why) = match compile(&pattern, &own) {
                    Ok(matcher) => (Some(matcher), None),
                    Err(why) => (None, Some(why)),
                };
                book.closed[*reader] += usize::from(matches!(why, Some(Why::NotRead(_))));
                let n = book.definitions.len();
                book.by_project[of].push(n);
                if matcher.is_some() {
                    let begins = beginning(&pattern);
                    book.lengths.insert(begins.len());
                    book.by_beginning.entry(begins).or_default().push(n);
                }
                book.definitions.push(Defined {
                    path: path.clone(),
                    label: label.clone(),
                    project: of,
                    line: *line,
                    character: *character,
                    kind: definition.kind,
                    pattern,
                    name: definition.name.clone(),
                    uses: Vec::new(),
                    why,
                    scoped: definition.scoped,
                    matcher,
                    reader: *reader,
                });
            }
        }
        let mut tags: BTreeMap<String, Vec<(usize, u32)>> = BTreeMap::new();
        for (path, file) in &files {
            stopped(&self.stop)?;
            let (feature, lines) = match &file.said {
                Said::Feature { feature, lines } => (feature, lines),
                Said::Unread => {
                    book.unread += 1;
                    continue;
                }
                _ => continue,
            };
            if book.features.len() == MAX_FEATURES {
                book.cut = Some("There are more feature files than are looked at.");
                break;
            }
            let of = project(path, &mut book);
            let n = book.features.len();
            for tag in feature.blocks.iter().flat_map(|b| &b.tags) {
                let line = lines.place(tag.at.start).0;
                tags.entry(tag.name.clone()).or_default().push((n, line));
            }
            let steps = book.stood(feature, lines, Some(of));
            for (s, step) in steps.iter().enumerate() {
                if let Fit::Found(all) | Fit::Elsewhere(all) | Fit::Several(all) = &step.fit {
                    for d in all {
                        book.definitions[*d].uses.push((n, s));
                    }
                }
            }
            let of_kind = |kind| feature.blocks.iter().filter(move |b| b.kind == kind);
            book.features.push(FeatureFile {
                path: path.clone(),
                label: self.places.label(path),
                name: (of_kind(BlockKind::Feature).next())
                    .map_or_else(String::new, |f| f.name.clone()),
                project: of,
                scenarios: of_kind(BlockKind::Scenario).count(),
                cases: cases(feature, MAX_CASES).0.len(),
                steps,
                faults: feature.faults.len(),
            });
        }
        let tagged = tags
            .into_iter()
            .map(|(name, places)| Tagged { name, places });
        book.tags = tagged.collect();
        book.files = files;
        Ok(book)
    }
}

impl Writing {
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

    /// The steps that get a definition.
    fn new_ones(&self) -> Result<Vec<Skeleton>, String> {
        let (_, text) = self.text(&self.feature)?;
        let feature = rules::read(&text, &self.language).ok_or("The file could not be read.")?;
        let project = project_in(&self.book, &self.places, &self.feature);
        let lines = Lines::new(&text);
        let steps = self.book.stood(&feature, &lines, project);
        let asked = |s: &&Stood| match &self.lines {
            Some(lines) => lines.contains(&s.line),
            None => s.fit == Fit::Missing,
        };
        let mut new: Vec<Skeleton> = Vec::new();
        for stood in steps.iter().filter(asked) {
            if matches!(
                stood.fit,
                Fit::Found(_) | Fit::Elsewhere(_) | Fit::Several(_)
            ) {
                return Err("This step has a definition now.".into());
            }
            let all = feature.blocks.iter().flat_map(|b| &b.steps);
            let step = all.into_iter().find(|s| s.at == stood.at);
            let (expression, parameters) =
                expression_for(stood.filled.as_ref().unwrap_or(&stood.text));
            if !new.iter().any(|n| n.expression == expression) {
                new.push(Skeleton {
                    kind: stood.kind,
                    expression,
                    parameters,
                    table: step.is_some_and(|s| s.table.is_some()),
                    text: step.is_some_and(|s| s.text_below.is_some()),
                });
            }
            if new.len() == MAX_WRITTEN {
                break;
            }
        }
        match new.is_empty() {
            true => Err("Every step here has a definition, or it cannot be told.".into()),
            false => Ok(new),
        }
    }

    /// Where definitions can be written, the best place first: where most
    /// steps of this file are defined, and then where most are.
    fn targets(&self) -> Vec<PathBuf> {
        if let Some(into) = &self.into {
            return vec![into.clone()];
        }
        let project = project_in(&self.book, &self.places, &self.feature);
        let here = (self.book.features.iter()).position(|f| f.path == self.feature);
        let mut files: BTreeMap<&PathBuf, (usize, usize)> = BTreeMap::new();
        for definition in &self.book.definitions {
            if project.is_none_or(|p| p == definition.project) {
                let count = files.entry(&definition.path).or_default();
                count.0 += (definition.uses.iter())
                    .filter(|u| Some(u.0) == here)
                    .count();
                count.1 += 1;
            }
        }
        let mut files: Vec<_> = files.into_iter().collect();
        files.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        files
            .into_iter()
            .take(MAX_ASKED)
            .map(|(p, _)| p.clone())
            .collect()
    }

    fn proposal(&self) -> Result<EditProposal, String> {
        stopped(&self.stop)?;
        let new = self.new_ones()?;
        let targets = self.targets();
        if targets.is_empty() {
            return Err("No file of this project has step definitions yet. Write the first one by hand, and Sorite adds the others beside it.".into());
        }
        for path in targets {
            stopped(&self.stop)?;
            let Some(reader) = reader_of(&self.book.readers, &path) else {
                continue;
            };
            let (target, text) = match self.text(&path) {
                Ok(read) => read,
                Err(why) if self.into.is_some() => return Err(why),
                Err(_) => continue,
            };
            let label = self.places.label(&path);
            let Some(added) = self.book.readers[reader].add(&label, &text, &new) else {
                continue;
            };
            let edits = added.into_iter().map(|(at, with)| {
                let at = text[..at].chars().count();
                TextChange::chars(at..at, with)
            });
            return Ok(EditProposal {
                kind: ChangeKind::Syntactic,
                title: match new.len() {
                    1 => "Write 1 Step Definition".into(),
                    n => format!("Write {n} Step Definitions"),
                },
                source: ProposalSource::User,
                explanation: format!(
                    "New step definitions in {label}. Each one says that it is still to be written."
                ),
                evidence: new.iter().map(|n| n.expression.clone()).collect(),
                resources: Vec::new(),
                changes: vec![FileChange {
                    target,
                    edits: edits.collect(),
                }],
            });
        }
        Err("Sorite cannot tell where a step definition goes in the files of this project.".into())
    }
}

/// The steps of an open feature file.
struct Live {
    revision: u64,
    book: Arc<Book>,
    steps: Vec<Stood>,
    /// How many of them are among its problems.
    shown: usize,
}

struct Running {
    job: JobId,
    stop: Arc<AtomicBool>,
    write: bool,
}

/// A question that waits for the files to be read.
#[derive(Debug, Clone)]
enum Asked {
    Definition(DocumentId),
    References(DocumentId),
}

/// Empty while the extension is off.
#[derive(Default)]
pub(crate) struct Gherkin {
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
    live: HashMap<DocumentId, Live>,
    looking: Option<JobId>,
    running: Option<Running>,
    waiting: Option<Asked>,
    failure: Option<String>,
    proposal: Option<EditProposal>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Steps".into(),
        icon: None,
        default_dock: Dock::Bottom,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

const OFF: &str = "Sorite Cucumber / Gherkin is off.";

impl Ide {
    pub fn gherkin_on(&self) -> bool {
        self.gherkin.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was read when it goes.
    pub(crate) fn gherkin_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.gherkin.on {
            return;
        }
        self.cancel_gherkin();
        if let Some(job) = self.gherkin.looking {
            self.background.cancel(job);
        }
        let live = std::mem::take(&mut self.gherkin).live;
        for id in live.into_keys() {
            self.gherkin_put(id, Vec::new());
        }
        self.gherkin.on = want;
        if want {
            let all = COMMANDS.map(|(id, title, category)| {
                CommandDescriptor::frontend(EXTENSION, id, title, category, &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "gherkin command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "gherkin view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, ..) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(EXTENSION.into()));
            }
        }
    }

    fn step_readers(&self) -> Readers {
        let all = self.providers().iter().filter_map(|p| p.steps());
        all.collect()
    }

    fn gherkin_language(&self) -> String {
        let set = self.extension_setting(EXTENSION, "language", None);
        match set.map(|e| e.value) {
            Some(SettingData::Text(code)) if rules::languages().contains_key(code.trim()) => {
                code.trim().to_owned()
            }
            _ => "en".into(),
        }
    }

    fn gherkin_places(&self) -> Places {
        let mut markers: Vec<RootMarker> = (self.providers().iter())
            .filter(|p| p.steps().is_some())
            .flat_map(|p| p.root_markers().iter().copied())
            .collect();
        markers.dedup();
        Places {
            roots: (self.roots().iter())
                .map(|r| r.root().to_path_buf())
                .collect(),
            markers,
        }
    }

    /// Whether a file can have steps or definitions.
    fn gherkin_reads(&self, path: &Path) -> bool {
        is_feature(path) || reader_of(&self.step_readers(), path).is_some()
    }

    /// Files changed on disk.
    pub(crate) fn gherkin_paths_changed(&mut self, paths: &[PathBuf], rescan: bool) {
        if self.gherkin.book.is_none() && self.gherkin.running.is_none() {
            return;
        }
        let readers = self.step_readers();
        let counts = |p: &&PathBuf| {
            let root = self
                .owner_root(p)
                .and_then(|r| p.strip_prefix(r.root()).ok());
            (is_feature(p) || reader_of(&readers, p).is_some())
                && root.is_some_and(|within| !is_vendored(within))
        };
        let changed: Vec<PathBuf> = paths.iter().filter(counts).cloned().collect();
        let state = &mut self.gherkin;
        state.changed.extend(changed);
        if rescan || state.changed.len() > MAX_CHANGED {
            state.changed.clear();
            state.overflow = true;
        }
    }

    /// The window is shown, or not any more. What is shown is kept up to
    /// date.
    pub fn watch_gherkin(&mut self, shown: bool) {
        self.gherkin.watched = shown;
    }

    /// Read what is not read yet, and look at the next open feature file
    /// that changed.
    pub(crate) fn gherkin_tick(&mut self) {
        if !self.gherkin.on {
            return;
        }
        let documents = &self.documents;
        self.gherkin.live.retain(|id, _| documents.contains_key(id));
        let features: Vec<DocumentId> = (self.documents.iter())
            .filter(|(_, d)| is_feature(&d.path) && !d.is_large())
            .map(|(id, _)| *id)
            .collect();
        if features.is_empty() && !self.gherkin.watched {
            return;
        }
        self.gherkin_lost();
        self.gherkin_typed();
        let state = &self.gherkin;
        let stale = state.overflow
            || !state.changed.is_empty()
            || state
                .book
                .as_ref()
                .is_none_or(|book| !book.read_with(&self.step_readers(), &self.gherkin_language()));
        if stale
            && state.running.is_none()
            && state.failure.is_none()
            && !self.roots().is_empty()
            && let Err(why) = self.start_gherkin()
        {
            self.gherkin.failure = Some(why);
        }
        let Some(book) = self.gherkin.book.clone() else {
            return;
        };
        if self.gherkin.looking.is_some() {
            return;
        }
        let next = features.into_iter().find(|id| {
            self.gherkin.live.get(id).is_none_or(|l| {
                l.revision != self.documents[id].revision().0 || !Arc::ptr_eq(&l.book, &book)
            })
        });
        let Some(id) = next else {
            return;
        };
        let doc = &self.documents[&id];
        let work = Work::Look {
            id,
            revision: doc.revision().0,
            path: doc.path.clone(),
            text: doc.text.rope().clone(),
            language: self.gherkin_language(),
            places: self.gherkin_places(),
            book,
        };
        // When others are before it, the next tick asks again.
        if let Ok(job) = self.background.submit(Job::Gherkin(Box::new(work))) {
            self.jobs.insert(job, super::PendingJob::Gherkin);
            self.gherkin.looking = Some(job);
        }
    }

    /// What is typed in a file with step definitions counts after a pause,
    /// and in a feature file when the window is there. The steps of the file
    /// itself are looked at at once.
    fn gherkin_typed(&mut self) {
        let state = &self.gherkin;
        let Some(book) = state.book.as_ref().filter(|_| state.running.is_none()) else {
            return;
        };
        let readers = &book.readers;
        let mut typed: Vec<(DocumentId, Revision)> = (self.documents.iter())
            .filter(|(id, doc)| {
                let read = state.read.get(id);
                let feature = is_feature(&doc.path);
                read.map_or(doc.is_dirty(), |r| *r != doc.revision())
                    && (!feature || state.watched)
                    && (feature || reader_of(readers, &doc.path).is_some())
            })
            .map(|(id, doc)| (*id, doc.revision()))
            .collect();
        typed.sort_unstable_by_key(|(id, _)| id.0);
        if typed.is_empty() {
            self.gherkin.typed = None;
            return;
        }
        match &state.typed {
            Some((same, since)) if *same == typed => {
                if since.elapsed() < PAUSE {
                    return;
                }
            }
            _ => {
                self.gherkin.typed = Some((typed, Instant::now()));
                return;
            }
        }
        // Most programs have no steps, and are not read for this.
        let counts = |id: &DocumentId| {
            let doc = &self.documents[id];
            let known = book.files.get(&doc.path);
            let has_some = known.is_some_and(|f| !matches!(f.said, Said::Nothing));
            let reader = reader_of(readers, &doc.path);
            has_some || reader.is_none_or(|r| readers[r].likely(&doc.text.text()))
        };
        let paths: Vec<PathBuf> = (typed.iter().filter(|(id, _)| counts(id)))
            .map(|(id, _)| self.documents[id].path.clone())
            .collect();
        self.gherkin.typed = None;
        match paths.is_empty() {
            true => self.gherkin.read.extend(typed),
            false => self.gherkin.changed.extend(paths),
        }
    }

    pub(crate) fn gherkin_deadline(&self) -> Option<Instant> {
        self.gherkin.typed.as_ref().map(|(_, since)| *since + PAUSE)
    }

    /// Others put their problems in place of all.
    fn gherkin_lost(&mut self) {
        let lost: Vec<DocumentId> = (self.gherkin.live.iter())
            .filter(|(id, live)| {
                let doc = &self.documents[id];
                let ours = |d: &&DocumentDiagnostic| d.source.as_deref() == Some(SOURCE);
                live.revision == doc.revision().0
                    && doc.diagnostics.iter().filter(ours).count() != live.shown
            })
            .map(|(id, _)| *id)
            .collect();
        for id in lost {
            self.gherkin_publish(id);
        }
    }

    fn gherkin_problems(&self, id: DocumentId) -> Vec<DocumentDiagnostic> {
        let (Some(doc), Some(live)) = (self.documents.get(&id), self.gherkin.live.get(&id)) else {
            return Vec::new();
        };
        let inspections = self.inspections_for(&doc.path);
        let root = self.owner_root(&doc.path);
        let relative = root.and_then(|w| doc.path.strip_prefix(w.root()).ok());
        let relative = relative.unwrap_or(&doc.path);
        let problem = |s: &Stood| {
            let (code, mut message) = match &s.fit {
                Fit::Missing => (MISSING, "No step definition fits this step".to_owned()),
                Fit::Several(all) => {
                    let places = all.iter().take(3).map(|n| {
                        let d = &live.book.definitions[*n];
                        format!("{}:{}", d.label, d.line + 1)
                    });
                    let places: Vec<String> = places.collect();
                    let more = if all.len() > 3 { " and more" } else { "" };
                    let message = format!(
                        "{} step definitions fit this step: {}{more}",
                        all.len(),
                        places.join(", ")
                    );
                    (SEVERAL, message)
                }
                Fit::Found(_) | Fit::Elsewhere(_) | Fit::NotKnown(_) => return None,
            };
            if let Some(filled) = &s.filled {
                message += &format!(", as “{filled}”");
            }
            let severity =
                inspections.severity(Severity::Warning, Some(SOURCE), Some(code), relative)?;
            Some(DocumentDiagnostic {
                range: doc.text.byte_to_char(s.text_at.start)..doc.text.byte_to_char(s.text_at.end),
                severity,
                message,
                source: Some(SOURCE.into()),
                code: Some(code.into()),
                unnecessary: false,
            })
        };
        live.steps.iter().filter_map(problem).collect()
    }

    fn gherkin_publish(&mut self, id: DocumentId) {
        let problems = self.gherkin_problems(id);
        if let Some(live) = self.gherkin.live.get_mut(&id) {
            live.shown = problems.len();
        }
        self.gherkin_put(id, problems);
    }

    /// Put these in place of our problems of a file; others' stay.
    fn gherkin_put(&mut self, id: DocumentId, problems: Vec<DocumentDiagnostic>) {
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
    pub(crate) fn gherkin_settings_changed(&mut self) {
        let all: Vec<DocumentId> = self.gherkin.live.keys().copied().collect();
        for id in all {
            let doc = self.documents.get(&id);
            if doc.is_some_and(|d| self.gherkin.live[&id].revision == d.revision().0) {
                self.gherkin_publish(id);
            }
        }
    }

    /// Read the feature files and step definitions of the open folders.
    /// Replaces what is running.
    ///
    /// # Errors
    ///
    /// Why it is not done.
    pub fn read_gherkin(&mut self) -> Result<(), String> {
        self.gherkin.overflow = true;
        self.start_gherkin()
    }

    /// Read what changed since the last time, or everything.
    fn start_gherkin(&mut self) -> Result<(), String> {
        if !self.gherkin.on {
            return Err(OFF.into());
        }
        if self.roots().is_empty() {
            return Err("Open a folder first.".into());
        }
        let waiting = self.gherkin.waiting.take();
        self.cancel_gherkin();
        self.gherkin.waiting = waiting;
        let stop = Arc::new(AtomicBool::new(false));
        let listing = self.file_listing_job(
            SearchLimits {
                max_files: MAX_LISTED,
                max_file_bytes: MAX_BYTES,
                ..SearchLimits::default()
            },
            Arc::clone(&stop),
        )?;
        let readers = self.step_readers();
        let relevant = |path: &Path| is_feature(path) || reader_of(&readers, path).is_some();
        // What was typed and is not saved counts too, and no longer does
        // when it was given up.
        let mut changed = self.gherkin.changed.clone();
        for (id, doc) in self.documents.iter().filter(|(_, d)| relevant(&d.path)) {
            if doc.is_dirty()
                || self
                    .gherkin
                    .read
                    .get(id)
                    .is_some_and(|r| *r != doc.revision())
            {
                changed.insert(doc.path.clone());
            }
        }
        if let Some(book) = &self.gherkin.book {
            // Closed without saving.
            let from_open = (book.files.iter()).filter(|(_, f)| f.stamp.is_none());
            changed.extend(from_open.map(|(p, _)| p.clone()));
        }
        let all = self.gherkin.overflow || self.gherkin.book.is_none();
        let work = Work::Read(Box::new(Reading {
            listing,
            places: self.gherkin_places(),
            open: (self.documents.values())
                .filter(|d| d.is_dirty() && relevant(&d.path))
                .map(|d| (d.path.clone(), d.text.text()))
                .collect(),
            readers: readers.clone(),
            language: self.gherkin_language(),
            last: self.gherkin.book.clone(),
            changed: (!all).then_some(changed),
            stop: Arc::clone(&stop),
        }));
        let read = self.documents.iter().map(|(id, d)| (*id, d.revision()));
        let read: HashMap<DocumentId, Revision> = read.collect();
        self.run_gherkin(work, stop, false)?;
        self.gherkin.read = read;
        self.gherkin.changed.clear();
        self.gherkin.overflow = false;
        Ok(())
    }

    fn run_gherkin(
        &mut self,
        work: Work,
        stop: Arc<AtomicBool>,
        write: bool,
    ) -> Result<(), String> {
        let job = (self.background.submit(Job::Gherkin(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::Gherkin);
        self.gherkin.running = Some(Running { job, stop, write });
        Ok(())
    }

    /// Stop reading or writing; what was read stays.
    pub fn cancel_gherkin(&mut self) {
        let state = &mut self.gherkin;
        (state.waiting, state.failure, state.proposal) = (None, None, None);
        if let Some(running) = state.running.take() {
            running.stop.store(true, Ordering::Relaxed);
            self.background.cancel(running.job);
            // What it was to read is read the next time.
            state.overflow |= !running.write;
        }
    }

    pub(super) fn finish_gherkin(
        &mut self,
        job: JobId,
        outcome: Outcome,
        events: &mut Vec<IdeEvent>,
    ) {
        let state = &mut self.gherkin;
        // Also when it was given up or failed.
        state.looking.take_if(|j| *j == job);
        let Outcome::Gherkin(done) = outcome else {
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
                        self.answer_gherkin(&asked, events);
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
            Done::Looked {
                id,
                revision,
                book,
                steps,
            } if state.on => {
                let Some(doc) = self.documents.get(&id) else {
                    return;
                };
                let now = doc.revision().0;
                let live = Live {
                    revision,
                    book,
                    steps,
                    shown: 0,
                };
                state.live.insert(id, live);
                // What was typed since is looked at next.
                if revision == now {
                    self.gherkin_publish(id);
                }
            }
            _ => {}
        }
    }

    /// Folders were closed or opened: what was read is of others.
    pub(crate) fn recheck_gherkin(&mut self) {
        let Some(book) = &self.gherkin.book else {
            return;
        };
        let now = self.roots().iter().map(|r| r.root());
        if !now.eq(book.roots.iter().map(PathBuf::as_path)) {
            self.cancel_gherkin();
            self.gherkin.book = None;
        }
    }

    /// What was read.
    pub fn gherkin_book(&self) -> Option<&Arc<Book>> {
        self.gherkin.book.as_ref()
    }

    /// Whether the files are read at this moment.
    pub fn reading_gherkin(&self) -> bool {
        (self.gherkin.running.as_ref()).is_some_and(|r| !r.write)
    }

    pub fn gherkin_failure(&self) -> Option<&str> {
        self.gherkin.failure.as_deref()
    }

    /// Whether a file is not as it was read.
    fn gherkin_outdated(&self) -> bool {
        let state = &self.gherkin;
        state.book.is_none()
            || state.overflow
            || !state.changed.is_empty()
            || self.documents.iter().any(|(id, doc)| {
                let changed = match state.read.get(id) {
                    Some(read) => *read != doc.revision(),
                    None => doc.is_dirty(),
                };
                changed && self.gherkin_reads(&doc.path)
            })
    }

    /// The step at the caret of an open feature file, for its text as it is
    /// now.
    fn step_at_caret(&self, id: DocumentId) -> Option<rules::Step> {
        let doc = self.documents.get(&id)?;
        if !is_feature(&doc.path) || doc.is_large() {
            return None;
        }
        let caret = doc.text.char_to_byte(doc.selection.head);
        let feature = rules::read(&doc.text.text(), &self.gherkin_language())?;
        let mut steps = feature.blocks.into_iter().flat_map(|b| b.steps);
        steps.find(|s| s.at.start <= caret && caret <= s.at.end)
    }

    /// The definition at the caret of an open program: its place.
    fn definition_at_caret(&self, id: DocumentId) -> Option<(u32, u32)> {
        let doc = self.documents.get(&id)?;
        let readers = self.step_readers();
        let reader = readers[reader_of(&readers, &doc.path)?];
        let text = doc.text.text();
        if doc.is_large() || !reader.likely(&text) {
            return None;
        }
        let caret = doc.text.char_to_byte(doc.selection.head);
        let name = doc.file_name();
        let steps = reader.read(&name, &text);
        let mut all = steps.definitions.into_iter();
        let found = all.find(|d| d.at.start <= caret && caret <= d.at.end)?;
        Some(Lines::new(&text).place(found.at.start))
    }

    /// Go to the definition of the step at the caret. `false` when there is
    /// no step, or when it is for others to answer: a column of the
    /// examples.
    pub(crate) fn gherkin_definition(&mut self, id: DocumentId) -> bool {
        if !self.gherkin.on || self.step_at_caret(id).is_none() {
            return false;
        }
        if self.analysis_names(id) {
            return false;
        }
        self.ask_gherkin(Asked::Definition(id));
        true
    }

    /// List the steps that mean the definition at the caret, or the same as
    /// the step there. `false` when there is none.
    pub(crate) fn gherkin_references(&mut self, id: DocumentId) -> bool {
        if !self.gherkin.on {
            return false;
        }
        let step = self.step_at_caret(id).is_some() && !self.analysis_names(id);
        if !step && self.definition_at_caret(id).is_none() {
            return false;
        }
        self.ask_gherkin(Asked::References(id));
        true
    }

    fn ask_gherkin(&mut self, asked: Asked) {
        if self.gherkin_outdated() {
            self.gherkin.waiting = Some(asked);
            let busy = self.reading_gherkin() && self.gherkin.changed.is_empty();
            if !busy && let Err(why) = self.start_gherkin() {
                self.gherkin.waiting = None;
                self.notices.push(Notice::Warning(why));
            }
            return;
        }
        let mut events = Vec::new();
        self.answer_gherkin(&asked, &mut events);
        self.pending_events.extend(events);
        (self.waker)();
    }

    fn answer_gherkin(&mut self, asked: &Asked, events: &mut Vec<IdeEvent>) {
        let Some(book) = self.gherkin.book.clone() else {
            return;
        };
        let (Asked::Definition(id) | Asked::References(id)) = asked;
        let Some(doc) = self.documents.get(id) else {
            return;
        };
        let path = doc.path.clone();
        let mut say = |what: String| events.push(IdeEvent::Notice(Notice::Info(what)));
        let mut why = None;
        let meant: Vec<usize> = match self.step_at_caret(*id) {
            Some(step) => {
                let line = doc.text.char_to_utf16(doc.text.byte_to_char(step.at.start));
                let stood = (book.feature(&path))
                    .and_then(|f| f.steps.iter().find(|s| s.line == line.line));
                match stood.map(|s| &s.fit) {
                    Some(Fit::Found(all) | Fit::Elsewhere(all) | Fit::Several(all)) => all.clone(),
                    Some(Fit::NotKnown(reason)) => {
                        why = Some(reason.clone());
                        Vec::new()
                    }
                    Some(Fit::Missing) => {
                        why = Some("No step definition fits this step".into());
                        Vec::new()
                    }
                    None => {
                        why = Some("This file is not among those that were read".into());
                        Vec::new()
                    }
                }
            }
            None => {
                let at = self.definition_at_caret(*id);
                let all = book.definitions.iter().enumerate();
                all.filter(|(_, d)| d.path == path && Some((d.line, d.character)) == at)
                    .map(|(n, _)| n)
                    .collect()
            }
        };
        if let Some(why) = why {
            return say(why);
        }
        if matches!(asked, Asked::Definition(_)) {
            if let [one] = meant[..] {
                let item = book.location(one);
                self.go_to_path(&item.path, item.position, events);
                return;
            }
            return self.show_locations(LocationList {
                title: "Step definitions".into(),
                items: meant.iter().map(|n| book.location(*n)).collect(),
                ..Default::default()
            });
        }
        let items = book.uses(&meant);
        if items.is_empty() {
            return say("No step means this definition".into());
        }
        let title = meant.first().map_or("", |n| book.definitions[*n].text());
        self.show_locations(LocationList {
            title: format!("{title}: {} steps", items.len()),
            references: true,
            items,
            partial: (book.cut.iter())
                .map(|cut| (*cut).to_owned())
                .chain(
                    (book.unread > 0)
                        .then(|| format!("{} feature files could not be read.", book.unread)),
                )
                .collect(),
            ..Default::default()
        });
    }

    /// What can be written for the step at `range` (chars).
    pub(crate) fn gherkin_actions(
        &self,
        id: DocumentId,
        range: &Range<usize>,
    ) -> Vec<lsp_types::CodeActionOrCommand> {
        let (Some(doc), Some(live)) = (self.documents.get(&id), self.gherkin.live.get(&id)) else {
            return Vec::new();
        };
        if live.revision != doc.revision().0 {
            return Vec::new();
        }
        let (start, end) = (
            doc.text.char_to_byte(range.start),
            doc.text.char_to_byte(range.end),
        );
        let here = |s: &Stood| s.at.start <= end && start <= s.at.end && s.fit == Fit::Missing;
        if !live.steps.iter().any(here) {
            return Vec::new();
        }
        let action = |title: &str, command: &str| {
            lsp_types::CodeActionOrCommand::CodeAction(lsp_types::CodeAction {
                title: title.into(),
                kind: Some(lsp_types::CodeActionKind::new(WRITE_KIND)),
                data: Some(command.into()),
                ..Default::default()
            })
        };
        let missing = live.steps.iter().filter(|s| s.fit == Fit::Missing).count();
        let mut all = vec![action("Write Step Definition", "one")];
        if missing > 1 {
            all.push(action("Write All Missing Step Definitions", "all"));
        }
        all
    }

    /// One of [`Ide::gherkin_actions`] was chosen.
    pub(crate) fn run_gherkin_action(&mut self, id: DocumentId, which: &str) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let path = doc.path.clone();
        let lines = (which == "one").then(|| {
            let range = doc.selection.range();
            let line = |at| doc.text.char_to_line(at);
            let all = line(range.start)..=line(range.end);
            all.filter_map(|l| u32::try_from(l).ok()).collect()
        });
        self.write_steps(&path, lines, None)
    }

    /// Write definitions for the steps on these lines of a feature file, or
    /// for all that have none, into `into` or where the file's other steps
    /// are. The change is made on a worker and comes as a proposal
    /// ([`Ide::take_gherkin_proposal`]).
    ///
    /// # Errors
    ///
    /// Why it cannot be.
    pub fn write_steps(
        &mut self,
        feature: &Path,
        lines: Option<Vec<u32>>,
        into: Option<PathBuf>,
    ) -> Result<(), String> {
        if !self.gherkin.on {
            return Err(OFF.into());
        }
        if self.reading_gherkin() {
            return Err("The step definitions are being read. Try again in a moment.".into());
        }
        let book = self.gherkin.book.clone().ok_or("Nothing was read yet.")?;
        // On several lines there can be others.
        let lines = match (lines, self.gherkin_missing(feature)) {
            (Some(lines), Some(missing)) => {
                Some(lines.into_iter().filter(|l| missing.contains(l)).collect())
            }
            (lines, _) => lines,
        };
        let open = self
            .documents
            .values()
            .filter(|d| self.gherkin_reads(&d.path));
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
            places: self.gherkin_places(),
            feature: feature.to_path_buf(),
            language: self.gherkin_language(),
            lines,
            into,
            open,
            stop: Arc::clone(&stop),
        }));
        self.cancel_gherkin();
        self.run_gherkin(work, stop, true)
    }

    /// The lines of an open feature file whose step has no definition.
    fn gherkin_missing(&self, path: &Path) -> Option<Vec<u32>> {
        let id = self.documents.values().find(|d| d.path == path)?.id;
        let live = self.gherkin.live.get(&id)?;
        let missing = live.steps.iter().filter(|s| s.fit == Fit::Missing);
        Some(missing.map(|s| s.line).collect())
    }

    /// The change that is ready to be reviewed, once.
    pub fn take_gherkin_proposal(&mut self) -> Option<EditProposal> {
        self.gherkin.proposal.take()
    }

    /// Steps to offer at the caret: one for each definition of the project.
    /// With how many characters before the caret they replace.
    pub(crate) fn gherkin_offers(
        &self,
        id: DocumentId,
    ) -> Option<(usize, Vec<ide_languages::analysis::CompletionItem>)> {
        const MAX_OFFERED: usize = 2_000;
        let book = self.gherkin.book.as_ref()?;
        let doc = self.documents.get(&id)?;
        let caret = doc.text.char_to_byte(doc.selection.head);
        let line = doc.text.char_to_line(doc.selection.head);
        let begin = doc.text.line_to_char(line);
        let step = self.step_at_caret(id);
        let (typed, kind) = match &step {
            Some(step) if step.text_at.start <= caret => {
                let from = doc.text.byte_to_char(step.text_at.start);
                (doc.selection.head - from.max(begin), step.kind)
            }
            _ => return None,
        };
        let project = book.feature(&doc.path).map(|f| f.project);
        let mut all: BTreeMap<String, ide_languages::analysis::CompletionItem> = BTreeMap::new();
        for definition in &book.definitions {
            let asks = book.readers[definition.reader].kinds_matter();
            let any = |k| k == StepKind::Any;
            let other = kind != definition.kind && !any(kind) && !any(definition.kind);
            if asks && other || project.is_some_and(|p| p != definition.project) {
                continue;
            }
            let Some(insert) = example(&definition.pattern) else {
                continue;
            };
            let item = ide_languages::analysis::CompletionItem {
                label: definition.text().to_owned(),
                // A function.
                kind: 3,
                detail: Some(format!("{}:{}", definition.label, definition.line + 1)),
                insert,
            };
            all.entry(definition.text().to_owned()).or_insert(item);
            if all.len() == MAX_OFFERED {
                break;
            }
        }
        Some((typed, all.into_values().collect()))
    }
}
