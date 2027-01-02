//! Documentation that is checked (P4E-008, `sorite.documentation`).
//!
//! When a person asks, the files of the open folders are read and compared:
//!
//! - links in Markdown files that lead to no file or heading
//!   ([`ide_languages::structured::markdown::broken_links`]);
//! - declarations that others can use, with and without documentation, and
//!   described parameters that do not exist
//!   ([`ide_languages::doc_comments`], from the syntax alone);
//! - decision records with their numbers and states ([`records`]).
//!
//! Then, as a second step, the history says more ([`Past`]): functions whose
//! signature changed after their documentation did, and what changed in each
//! release ([`changelog`]). Nothing is run, built or fetched; links to the
//! web are counted and not tried.
//!
//! Each finding is a fact that can be looked up, never a judgement: that a
//! signature changed after its documentation does not say that the
//! documentation is wrong.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use globset::GlobSet;
use ide_contracts::Origin;
use ide_extensions::settings::SettingData;
use ide_languages::GrammarId;
use ide_languages::declarations::{DeclarationKind, DeclarationLimits};
use ide_languages::doc_comments::{Documented, documented, documents};
use ide_languages::structured::markdown::{LinkBase, LinkChecks, broken_links, local_destination};
use ide_languages::structured::{Format, Limits as ParseLimits, analyze};
use ide_vcs::{
    AnnotateTarget, AnnotatedRevision, Annotation, Capability, ChangeCountQuery, HistoryFilter,
    HistoryQuery, HistoryScope,
};

use crate::Ide;
use crate::background::{Job, JobId, Outcome};
use crate::code_health::{globs, is_generated, is_vendored};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::DocumentId;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::search::{SearchLimits, SearchOutput};
use crate::transaction::{
    ChangeTarget, EditProposal, FileChange, FilePreview, ProposalSource, TextChange,
};
use crate::unused_code::is_test_file;
use crate::vcs::diff::RevisionReader;

pub use ide_vcs::AnnotatedRevision as Revision;

#[path = "documentation_checks/changelog.rs"]
pub mod changelog;
#[path = "documentation_checks/records.rs"]
pub mod records;

/// The bundled extension that the window belongs to.
pub const EXTENSION: &str = "sorite.documentation";
const COMMAND_OWNER: &str = EXTENSION;
/// The tool window.
pub const VIEW: &str = "sorite.documentation.checks";
/// Opens the window and checks.
pub const CHECK: &str = "sorite.documentation.check";
/// The findings as a new document.
pub const REPORT: &str = "sorite.documentation.report";
/// Asks for the title of a new decision record.
pub const NEW_RECORD: &str = "sorite.documentation.new-record";
/// What came after the last release, as a new document.
pub const CHANGELOG: &str = "sorite.documentation.changelog";
const COMMANDS: [(&str, &str); 4] = [
    (CHECK, "Check Documentation"),
    (REPORT, "Documentation Report as Markdown"),
    (NEW_RECORD, "New Decision Record"),
    (CHANGELOG, "Changelog since the Last Release"),
];
/// What a folder says for everybody who works on it.
pub const FILE: &str = ".sorite/documentation.toml";
const MAX_FILE: u64 = 64 * 1024;
const MAX_LISTED: usize = 100_000;
/// Markdown files that are read.
pub const MAX_PAGES: usize = 20_000;
/// Files of code that are read.
pub const MAX_CODE: usize = 50_000;
/// Larger files are not read.
const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Findings of each kind that are kept. All are counted.
pub const MAX_KEPT: usize = 20_000;
/// Files that links lead to.
const MAX_TARGETS: usize = 200_000;
/// Files whose lines are looked up in the history.
pub const MAX_COMPARED: usize = 500;
/// Files that are compared at the same time, at most, and never on more than
/// half of the processors.
const MAX_BESIDE: usize = 4;
/// How far back a file must have changed to be compared, in days.
const DAYS: u32 = 90;
/// Revisions that are read for the releases.
pub const MAX_REVISIONS: usize = 10_000;
/// A revision that changed more files than this says little of one.
const LARGE_REVISION: usize = 1_000;
const MAX_REPOSITORIES: usize = 8;

/// A link that leads nowhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub path: PathBuf,
    /// Zero-based.
    pub line: u32,
    pub dest: String,
    pub message: String,
}

/// A declaration without documentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    /// With the type that holds it: `Basket.total`.
    pub title: String,
    pub kind: DeclarationKind,
    /// Zero-based.
    pub line: u32,
}

/// What a file of code offers to others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    pub path: PathBuf,
    /// The open folder that holds it.
    pub root: usize,
    /// Declarations that others can use.
    pub public: usize,
    /// Those with documentation.
    pub documented: usize,
    pub missing: Vec<Missing>,
}

/// Documentation that does not fit the parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameters {
    pub path: PathBuf,
    pub title: String,
    /// Zero-based, of the function.
    pub line: u32,
    /// Described, and not there, with the line.
    pub unknown: Vec<(String, u32)>,
    /// There, and not described although others are.
    pub silent: Vec<String>,
}

/// What was found in the files.
#[derive(Debug, Clone)]
pub struct Checked {
    pub at: SystemTime,
    pub roots: Vec<PathBuf>,
    /// Markdown files.
    pub pages: usize,
    /// Links in them that were looked at.
    pub links: usize,
    /// Links to the web. They are not tried.
    pub web: usize,
    /// Links from `/` on that lead to no file. A site decides where they
    /// begin, so they are not called broken.
    pub from_top: usize,
    pub broken: Vec<Link>,
    pub broken_all: usize,
    /// Files with declarations that others can use.
    pub code: Vec<Code>,
    pub parameters: Vec<Parameters>,
    /// By folder and number.
    pub records: Vec<records::Record>,
    /// Files that could not be read or took too long.
    pub unread: usize,
    /// Why a [`FILE`] is not used.
    pub wrong: Vec<(PathBuf, String)>,
    /// Something was left out because there is so much, and what.
    pub cut: Option<&'static str>,
    /// Files with documented functions, for the history.
    described: Vec<(PathBuf, GrammarId)>,
}

/// The revision that changed something, or that it is not in any yet.
pub type Changed = Option<AnnotatedRevision>;

/// A function whose signature changed after its documentation did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outdated {
    pub path: PathBuf,
    pub title: String,
    /// Zero-based.
    pub line: u32,
    /// The signature that the documentation was written for, and today's.
    pub before: String,
    pub now: String,
    /// Names of parameters changed, came or went.
    pub parameters: bool,
    /// When the documentation changed last.
    pub documented: AnnotatedRevision,
    pub changed: Changed,
}

/// The releases of a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Releases {
    pub repository: PathBuf,
    pub releases: Vec<changelog::Release>,
    /// There are older revisions that were not read.
    pub more: bool,
}

/// What the history adds.
#[derive(Debug, Clone, Default)]
pub struct Past {
    /// Those with other parameters first.
    pub outdated: Vec<Outdated>,
    pub releases: Vec<Releases>,
    /// Files that were compared with their history.
    pub compared: usize,
    /// Files that changed in that time and were not compared.
    pub left: usize,
    /// How far back a file must have changed to be looked at, in days.
    pub days: u32,
    /// What is not known, and why.
    pub unknown: Vec<String>,
}

/// [`FILE`], where everything can be left out.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    /// Patterns of files that are not checked.
    exclude: Option<Vec<String>>,
    /// Folders with decision records.
    records: Option<Vec<String>>,
}

#[derive(Debug, Default)]
struct Rules {
    exclude: GlobSet,
    records: Vec<PathBuf>,
}

impl Rules {
    fn read(root: &Path) -> Result<Self, String> {
        let path = root.join(FILE);
        if std::fs::symlink_metadata(&path).is_err() {
            return Ok(Self::default());
        }
        let text = ide_languages::support::read_small_file(&path, MAX_FILE)
            .ok_or_else(|| format!("{FILE} cannot be read or is over 64 KiB."))?;
        let wrong = |why: String| format!("{FILE} is not used: {why}.");
        let raw: Raw = toml::from_str(&text).map_err(|e| wrong(e.message().to_owned()))?;
        let exclude = globs(&raw.exclude.unwrap_or_default()).map_err(wrong)?;
        let folders = raw.records.unwrap_or_default();
        let records = folders.iter().map(|f| below(root, f)).collect();
        Ok(Self { exclude, records })
    }
}

/// `docs/adr` below `root` with the signs of this system.
fn below(root: &Path, path: &str) -> PathBuf {
    let parts = path.split('/').filter(|p| !p.is_empty() && *p != ".");
    parts.fold(root.to_path_buf(), |at, part| at.join(part))
}

/// The open folder that holds `path`: the innermost.
fn root_of(roots: &[PathBuf], path: &Path) -> Option<usize> {
    let holds = (roots.iter().enumerate()).filter(|(_, r)| path.starts_with(r));
    holds
        .max_by_key(|(_, r)| r.as_os_str().len())
        .map(|(n, _)| n)
}

fn is_page(path: &Path) -> bool {
    let ending = path.extension().and_then(|e| e.to_str());
    crate::documentation::is_page(path) || ending.is_some_and(|e| e.eq_ignore_ascii_case("mdx"))
}

/// What the files say, what their history says once it is read, and a number
/// that changes with both.
pub type Latest<'a> = (&'a Arc<Checked>, Option<&'a Arc<Past>>, u64);

/// Everything that a check needs, on a background lane.
pub(crate) enum Work {
    Files(Box<Files>),
    Past(Older),
}

pub(crate) struct Files {
    listing: crate::search::SearchJob,
    grammars: HashMap<String, GrammarId>,
    roots: Vec<PathBuf>,
    /// Unsaved documents, read instead of their files.
    open: HashMap<PathBuf, String>,
    tests: bool,
    stop: Arc<AtomicBool>,
}

pub(crate) struct Older {
    checked: Arc<Checked>,
    open: HashMap<PathBuf, String>,
    /// Each repository, with its files that are changed and not committed.
    readers: Vec<(RevisionReader, HashSet<PathBuf>)>,
    days: u32,
    progress: Arc<Progress>,
    stop: Arc<AtomicBool>,
}

#[derive(Debug, Default)]
struct Progress {
    done: AtomicUsize,
    all: AtomicUsize,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work").finish_non_exhaustive()
    }
}

#[derive(Debug)]
enum Found {
    Files(Result<Checked, String>),
    Past(Result<Past, String>),
}

#[derive(Debug)]
pub(crate) struct Done {
    stop: Arc<AtomicBool>,
    found: Found,
}

fn stopped(stop: &AtomicBool) -> Result<(), String> {
    match stop.load(Ordering::Relaxed) {
        true => Err("Stopped.".into()),
        false => Ok(()),
    }
}

impl Work {
    pub(crate) fn run(self) -> Done {
        match self {
            Work::Files(work) => Done {
                found: Found::Files(work.check()),
                stop: work.stop,
            },
            Work::Past(work) => Done {
                found: Found::Past(work.look()),
                stop: work.stop,
            },
        }
    }
}

impl Files {
    fn check(&self) -> Result<Checked, String> {
        let mut out = Checked {
            at: SystemTime::now(),
            roots: self.roots.clone(),
            pages: 0,
            links: 0,
            web: 0,
            from_top: 0,
            broken: Vec::new(),
            broken_all: 0,
            code: Vec::new(),
            parameters: Vec::new(),
            records: Vec::new(),
            unread: 0,
            wrong: Vec::new(),
            cut: None,
            described: Vec::new(),
        };
        let rules = self.roots.iter().map(|root| {
            Rules::read(root).unwrap_or_else(|why| {
                out.wrong.push((root.clone(), why));
                Rules::default()
            })
        });
        let rules: Vec<Rules> = rules.collect();
        let SearchOutput::Files(listed, more, _) = self.listing.run() else {
            return Err("The files could not be listed.".into());
        };
        out.cut = more.map(|_| "There are more files than are listed.");
        let (mut pages, mut code) = (Vec::new(), Vec::new());
        for path in &listed {
            let Some(root) = root_of(&self.roots, path) else {
                continue;
            };
            let within = path.strip_prefix(&self.roots[root]).unwrap_or(path);
            if is_vendored(within) || rules[root].exclude.is_match(within) {
                continue;
            }
            let ending = path.extension().and_then(|e| e.to_str());
            let grammar = ending.and_then(|e| self.grammars.get(&e.to_ascii_lowercase()));
            if is_page(path) {
                pages.push((path, root));
            } else if let Some(grammar) = grammar
                && (self.tests || !is_test_file(within))
            {
                code.push((path, root, *grammar));
            }
        }
        if pages.len() > MAX_PAGES || code.len() > MAX_CODE {
            out.cut = Some("There are more files than are checked.");
            pages.truncate(MAX_PAGES);
            code.truncate(MAX_CODE);
        }
        self.pages(&mut out, &rules, &pages)?;
        self.code(&mut out, &code)?;
        Ok(out)
    }

    fn text(&self, out: &mut Checked, path: &Path) -> Option<String> {
        let text = match self.open.get(path) {
            Some(text) => Some(text.clone()),
            None => ide_languages::support::read_small_file(path, MAX_BYTES),
        };
        let text = text.filter(|t| !t.contains('\0'));
        out.unread += usize::from(text.is_none());
        text
    }

    fn pages(
        &self,
        out: &mut Checked,
        rules: &[Rules],
        pages: &[(&PathBuf, usize)],
    ) -> Result<(), String> {
        let mut checks = LinkChecks::new(MAX_TARGETS, MAX_PAGES);
        let parse = |text: &str| analyze(Format::Markdown, text, ParseLimits::default()).markdown;
        // What is open can have other headings than its file.
        for (path, text) in &self.open {
            if is_page(path)
                && let Some(doc) = parse(text)
            {
                checks.know(path.clone(), *doc);
            }
        }
        let mut own = Vec::new();
        for (path, root) in pages {
            stopped(&self.stop)?;
            let Some(text) = self.text(out, path) else {
                continue;
            };
            out.pages += 1;
            if let Some(number) = records::number(path, &rules[*root].records) {
                out.records.push(records::read(path, number, &text));
            }
            let Some(doc) = parse(&text) else {
                continue;
            };
            let base = LinkBase {
                dir: path.parent().unwrap_or(path).to_path_buf(),
                root: self.roots[*root].clone(),
            };
            out.links += doc.links.len();
            let web = |l: &&ide_languages::structured::markdown::Link| {
                local_destination(&l.dest).is_none()
            };
            out.web += doc.links.iter().filter(web).count();
            let mut lines = Lines::new(&text);
            for (n, problem) in broken_links(&doc, Some(&base), &mut checks) {
                let dest = &doc.links[n].dest;
                if problem.code == "markdown-broken-link" && dest.starts_with('/') {
                    out.from_top += 1;
                    continue;
                }
                out.broken_all += 1;
                if out.broken.len() < MAX_KEPT {
                    out.broken.push(Link {
                        path: path.to_path_buf(),
                        line: lines.of(problem.range.start),
                        dest: dest.clone(),
                        message: problem.message,
                    });
                }
            }
            own.push(*path);
        }
        if checks.skipped > 0 {
            out.cut = Some("There are more links than are checked.");
        }
        let key = |r: &records::Record| (r.path.parent().map(Path::to_path_buf), r.number);
        out.records
            .sort_by(|a, b| key(a).cmp(&key(b)).then_with(|| a.path.cmp(&b.path)));
        Ok(())
    }

    fn code(&self, out: &mut Checked, code: &[(&PathBuf, usize, GrammarId)]) -> Result<(), String> {
        let limits = DeclarationLimits::default();
        let mut kept = 0;
        for (path, root, grammar) in code {
            stopped(&self.stop)?;
            let Some(text) = self.text(out, path) else {
                continue;
            };
            if is_generated(&text) {
                continue;
            }
            let Ok(found) = documented(*grammar, &text, &limits) else {
                out.unread += 1;
                continue;
            };
            let mut file = Code {
                path: path.to_path_buf(),
                root: *root,
                public: 0,
                documented: 0,
                missing: Vec::new(),
            };
            for d in &found {
                // What another declaration says counts for this one.
                if d.public && !d.inherits {
                    file.public += 1;
                    file.documented += usize::from(d.doc.is_some());
                    if d.doc.is_none() && kept < MAX_KEPT {
                        kept += 1;
                        file.missing.push(Missing {
                            title: d.title(),
                            kind: d.kind,
                            line: d.line,
                        });
                    }
                }
                let unknown: Vec<_> = d.unknown().cloned().collect();
                let silent: Vec<_> = d.silent().cloned().collect();
                let wrong = !unknown.is_empty() || !silent.is_empty();
                if wrong && out.parameters.len() < MAX_KEPT {
                    out.parameters.push(Parameters {
                        path: path.to_path_buf(),
                        title: d.title(),
                        line: d.line,
                        unknown,
                        silent,
                    });
                }
            }
            if found.iter().any(|d| d.is_function() && d.doc.is_some()) {
                out.described.push((path.to_path_buf(), *grammar));
            }
            if file.public > 0 {
                out.code.push(file);
            }
        }
        // What is described and is not there is the clearer fault.
        out.parameters.sort_by_key(|p| p.unknown.is_empty());
        Ok(())
    }
}

/// Lines of places in a text that come in order.
struct Lines<'a> {
    chars: std::str::Chars<'a>,
    at: usize,
    line: u32,
    text: &'a str,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            chars: text.chars(),
            at: 0,
            line: 0,
            text,
        }
    }

    fn of(&mut self, offset: usize) -> u32 {
        if offset < self.at {
            *self = Self::new(self.text);
        }
        while self.at < offset {
            self.line += u32::from(self.chars.next() == Some('\n'));
            self.at += 1;
        }
        self.line
    }
}

/// Without spaces, without a comma that only ends a list, and without the
/// `mut` of a parameter that the function changes for itself: none of them
/// makes another signature.
fn squashed(shape: &str) -> String {
    let shape = shape.replace("(mut ", "(").replace(" mut ", " ");
    let all: String = shape.split_whitespace().collect();
    all.replace(",)", ")").replace(",>", ">")
}

impl Older {
    fn look(&self) -> Result<Past, String> {
        let mut out = Past {
            days: self.days,
            ..Past::default()
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let since = now.map_or(0, |d| d.as_secs()) as i64 - i64::from(self.days) * 86_400;
        let mut wanted = Vec::new();
        for (n, (reader, changed)) in self.readers.iter().enumerate() {
            stopped(&self.stop)?;
            let root = reader.root();
            match self.releases(reader) {
                Ok((releases, more)) => out.releases.push(Releases {
                    repository: root.to_path_buf(),
                    releases,
                    more,
                }),
                Err(why) => out.unknown.push(why),
            }
            if !reader.offers(Capability::Annotation) || !reader.offers(Capability::Content) {
                continue;
            }
            // The innermost repository owns a file.
            let inner = |path: &Path| {
                let others = self.readers.iter().map(|(r, _)| r.root());
                others
                    .filter(|r| path.starts_with(r))
                    .all(|r| root.starts_with(r))
            };
            let counted = reader.change_counts(&ChangeCountQuery {
                folder: root.to_path_buf(),
                since,
                max_revisions: MAX_REVISIONS,
                max_files: LARGE_REVISION,
            });
            let counts: HashMap<PathBuf, u32> = match counted {
                Ok(c) => c.files.into_iter().collect(),
                Err(why) => {
                    out.unknown.push(why);
                    continue;
                }
            };
            for (path, grammar) in &self.checked.described {
                let touched = changed.contains(path) || self.open.contains_key(path);
                let count = counts.get(path).copied().unwrap_or(0);
                if path.starts_with(root) && inner(path) && (touched || count > 0) {
                    wanted.push((touched, count, path, *grammar, n));
                }
            }
        }
        // What is being worked on first, then what changes often.
        wanted.sort_by(|a, b| (b.0, b.1, a.2).cmp(&(a.0, a.1, b.2)));
        out.left = wanted.len().saturating_sub(MAX_COMPARED);
        wanted.truncate(MAX_COMPARED);
        self.progress.all.store(wanted.len(), Ordering::Relaxed);
        // Version control takes a fifth of a second for a file, most of it
        // in a program of its own.
        let (next, failed) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let found = Mutex::new(Vec::new());
        let compare = || {
            while let Some((_, _, path, grammar, n)) =
                wanted.get(next.fetch_add(1, Ordering::Relaxed))
                && stopped(&self.stop).is_ok()
            {
                match self.outdated(&self.readers[*n].0, path, *grammar) {
                    Ok(one) => found.lock().unwrap_or_else(|e| e.into_inner()).extend(one),
                    Err(_) => {
                        failed.fetch_add(1, Ordering::Relaxed);
                    }
                }
                self.progress.done.fetch_add(1, Ordering::Relaxed);
            }
        };
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        std::thread::scope(|scope| {
            for _ in 1..(cores / 2).clamp(1, MAX_BESIDE) {
                scope.spawn(compare);
            }
            compare();
        });
        stopped(&self.stop)?;
        out.outdated = found.into_inner().unwrap_or_else(|e| e.into_inner());
        let failed = failed.into_inner();
        out.compared = wanted.len() - failed;
        if failed > 0 {
            let files = if failed == 1 { "file" } else { "files" };
            out.unknown.push(format!(
                "The history of {failed} {files} could not be read."
            ));
        }
        (out.outdated).sort_by(|a, b| {
            (!a.parameters, &a.path, a.line).cmp(&(!b.parameters, &b.path, b.line))
        });
        Ok(out)
    }

    fn releases(&self, reader: &RevisionReader) -> Result<(Vec<changelog::Release>, bool), String> {
        let (mut all, mut cursor) = (Vec::new(), None);
        loop {
            stopped(&self.stop)?;
            let page = reader.history(&HistoryQuery {
                scope: HistoryScope::Repository,
                filter: HistoryFilter::default(),
                cursor: cursor.take(),
                limit: (MAX_REVISIONS - all.len()).min(ide_vcs::history::MAX_PAGE),
            })?;
            all.extend(page.revisions);
            cursor = page.next;
            if cursor.is_none() || all.len() >= MAX_REVISIONS {
                return Ok((changelog::releases(&all), cursor.is_some()));
            }
        }
    }

    /// Functions of `path` whose signature is not the one that their
    /// documentation was written for.
    fn outdated(
        &self,
        reader: &RevisionReader,
        path: &Path,
        grammar: GrammarId,
    ) -> Result<Vec<Outdated>, String> {
        let unsaved = self.open.get(path).cloned();
        let text = match &unsaved {
            Some(text) => text.clone(),
            None => ide_languages::support::read_small_file(path, MAX_BYTES).ok_or("unread")?,
        };
        let limits = DeclarationLimits::default();
        let now = documented(grammar, &text, &limits).map_err(|e| format!("{e:?}"))?;
        let lines = reader.annotate(path, &AnnotateTarget::Working(unsaved))?;
        let mut before: HashMap<&str, Vec<Documented>> = HashMap::new();
        let mut out = Vec::new();
        for d in now.iter().filter(|d| d.is_function()) {
            let Some(doc) = &d.doc else {
                continue;
            };
            // Documentation that is being written is newer than all.
            let Some(Some(documented_in)) = newest(&lines, doc.clone()) else {
                continue;
            };
            let Some(changed) = newest(&lines, d.signature.clone()) else {
                continue;
            };
            if changed.is_some_and(|c| c.time <= documented_in.time || c.id == documented_in.id) {
                continue;
            }
            // The lines are newer. Is the signature another one?
            let id = documented_in.id.as_str();
            if !before.contains_key(id) {
                let text = reader.read(&documented_in.path, id);
                let old = text.and_then(|t| documented(grammar, &t, &limits).ok());
                before.insert(id, old.unwrap_or_default());
            }
            let title = d.title();
            let same: Vec<&Documented> = (before[id].iter())
                .filter(|o| o.is_function() && o.title() == title)
                .collect();
            let own = now.iter().filter(|o| o.is_function() && o.title() == title);
            // With several of one name nobody can say which it was.
            let [old] = same[..] else {
                continue;
            };
            if own.count() > 1 || squashed(&old.shape) == squashed(&d.shape) {
                continue;
            }
            out.push(Outdated {
                path: path.to_path_buf(),
                title,
                line: d.line,
                before: old.shape.clone(),
                now: d.shape.clone(),
                parameters: old.parameters != d.parameters,
                documented: documented_in.clone(),
                changed: changed.cloned(),
            });
        }
        Ok(out)
    }
}

/// The newest revision of some lines; `Some(None)` when one of them is not
/// in any yet.
fn newest(lines: &Annotation, rows: std::ops::Range<u32>) -> Option<Option<&AnnotatedRevision>> {
    let mut out: Option<&AnnotatedRevision> = None;
    for row in rows {
        // The last line can be past the end when the text has no line break.
        let Some(of) = lines.lines.get(row as usize) else {
            continue;
        };
        let Some(of) = of else {
            return Some(None);
        };
        let of = lines.revisions.get(*of as usize)?;
        if out.is_none_or(|o| o.time < of.time) {
            out = Some(of);
        }
    }
    out.map(Some)
}

struct Running {
    job: JobId,
    stop: Arc<AtomicBool>,
    cancel: ide_vcs::Cancel,
    /// While it is in the history.
    progress: Option<Arc<Progress>>,
}

/// Empty while the extension is off.
#[derive(Default)]
pub(crate) struct Checking {
    on: bool,
    checked: Option<Arc<Checked>>,
    past: Option<Arc<Past>>,
    /// Counts the answers, for what is made of them.
    times: u64,
    running: Option<Running>,
    /// Repositories are being looked for; then the history is read.
    waiting: bool,
    failure: Option<String>,
}

/// What a check is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing {
    Nothing,
    Files,
    /// So many files of so many are compared with their history.
    Past {
        done: usize,
        all: usize,
    },
}

/// A record that can be made, as one change that can be undone.
#[derive(Debug, Clone)]
pub struct Draft {
    pub path: PathBuf,
    pub text: String,
    /// Other files that change: the list of the records, and the one that
    /// is superseded.
    pub others: Vec<PathBuf>,
    proposal: EditProposal,
    files: Vec<FilePreview>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Documentation Checks".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

fn said(all: Vec<crate::transaction::Conflict>) -> String {
    let all: Vec<String> = all.iter().map(ToString::to_string).collect();
    all.join("; ")
}

impl Ide {
    pub fn documentation_checks_on(&self) -> bool {
        self.documentation_checks.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was found when it goes.
    pub(crate) fn documentation_checks_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.documentation_checks.on {
            return;
        }
        self.cancel_documentation_check();
        self.documentation_checks = Checking {
            on: want,
            ..Checking::default()
        };
        if want {
            let all = COMMANDS.map(|(id, title)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, "View", &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Documentation command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Documentation view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, ..) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
        }
    }

    fn unsaved_texts(&self) -> HashMap<PathBuf, String> {
        (self.documents.values())
            .filter(|d| d.is_dirty())
            .map(|d| (d.path.clone(), d.text.text()))
            .collect()
    }

    /// Check the files of the open folders, and then what their history
    /// says. Nothing of them is run.
    ///
    /// # Errors
    ///
    /// Why it is not done.
    pub fn check_documentation(&mut self) -> Result<(), String> {
        if !self.documentation_checks.on {
            return Err("Sorite Documentation is off.".into());
        }
        if self.roots().is_empty() {
            return Err("Open a folder first.".into());
        }
        self.cancel_documentation_check();
        self.documentation_checks.failure = None;
        let stop = Arc::new(AtomicBool::new(false));
        let listing = self.file_listing_job(
            SearchLimits {
                max_files: MAX_LISTED,
                max_file_bytes: MAX_BYTES,
                ..SearchLimits::default()
            },
            Arc::clone(&stop),
        )?;
        let grammars = crate::indexing::declarations::grammar_extensions(self.languages())
            .into_iter()
            .filter(|(_, g)| documents(*g))
            .collect();
        let tests = self.extension_setting(EXTENSION, "tests", None);
        let work = Work::Files(Box::new(Files {
            listing,
            grammars,
            roots: (self.roots().iter())
                .map(|r| r.root().to_path_buf())
                .collect(),
            open: self.unsaved_texts(),
            tests: matches!(tests.map(|t| t.value), Some(SettingData::Bool(true))),
            stop: Arc::clone(&stop),
        }));
        // Version control wakes up when something needs it.
        self.vcs_activate();
        self.run_documentation(work, stop, ide_vcs::Cancel::new(), None)
    }

    fn run_documentation(
        &mut self,
        work: Work,
        stop: Arc<AtomicBool>,
        cancel: ide_vcs::Cancel,
        progress: Option<Arc<Progress>>,
    ) -> Result<(), String> {
        let job = (self.background.submit(Job::Documentation(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::Documentation);
        self.documentation_checks.running = Some(Running {
            job,
            stop,
            cancel,
            progress,
        });
        Ok(())
    }

    /// From [`Ide::poll`]: read the history when the repositories are known.
    pub(crate) fn documentation_checks_tick(&mut self) {
        if self.documentation_checks.waiting && !self.vcs_discovering() {
            self.documentation_checks.waiting = false;
            if let Err(why) = self.start_documentation_history() {
                self.documentation_checks.failure = Some(why);
            }
        }
    }

    fn start_documentation_history(&mut self) -> Result<(), String> {
        let Some(checked) = self.documentation_checks.checked.clone() else {
            return Ok(());
        };
        let days = match self.extension_setting(EXTENSION, "days", None) {
            Some(e) => match e.value {
                SettingData::Integer(n) => u32::try_from(n).unwrap_or(DAYS),
                _ => DAYS,
            },
            None => DAYS,
        };
        let cancel = ide_vcs::Cancel::new();
        // The repositories within the folders, and those around them.
        let mut readers: BTreeMap<PathBuf, _> = BTreeMap::new();
        let views = self.vcs_repositories();
        let within = (views.iter().map(|v| v.root.clone()))
            .filter(|r| checked.roots.iter().any(|root| r.starts_with(root)));
        for folder in checked.roots.iter().cloned().chain(within) {
            if readers.len() == MAX_REPOSITORIES {
                break;
            }
            if let Some(reader) = self.vcs_history_reader(&folder, cancel.clone()) {
                let root = reader.root().to_path_buf();
                let changed = self.vcs_changes(reader.provider_id(), &root);
                let changed = changed.into_iter().map(|(p, _)| p).collect();
                readers.entry(root).or_insert((reader, changed));
            }
        }
        if readers.is_empty() {
            self.documentation_checks.past = Some(Arc::new(Past {
                days,
                unknown: vec!["Nothing here is under version control.".into()],
                ..Past::default()
            }));
            self.documentation_checks.times += 1;
            return Ok(());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Progress::default());
        let work = Work::Past(Older {
            checked,
            open: self.unsaved_texts(),
            readers: readers.into_values().collect(),
            days,
            progress: Arc::clone(&progress),
            stop: Arc::clone(&stop),
        });
        self.run_documentation(work, stop, cancel, Some(progress))
    }

    /// Stop checking; what was found stays.
    pub fn cancel_documentation_check(&mut self) {
        self.documentation_checks.waiting = false;
        if let Some(running) = self.documentation_checks.running.take() {
            running.stop.store(true, Ordering::Relaxed);
            running.cancel.cancel();
            self.background.cancel(running.job);
        }
    }

    pub(super) fn finish_documentation_check(&mut self, outcome: Outcome) {
        let Outcome::Documentation(done) = outcome else {
            return;
        };
        let state = &mut self.documentation_checks;
        let ours = |r: &mut Running| Arc::ptr_eq(&r.stop, &done.stop);
        if state.running.take_if(ours).is_none() {
            return;
        }
        match done.found {
            Found::Files(Ok(checked)) => {
                state.checked = Some(Arc::new(checked));
                state.past = None;
                state.times += 1;
                state.waiting = true;
            }
            Found::Past(Ok(past)) => {
                state.past = Some(Arc::new(past));
                state.times += 1;
            }
            Found::Files(Err(why)) | Found::Past(Err(why)) => state.failure = Some(why),
        }
    }

    /// Folders were closed or opened: what was found is of others.
    pub(crate) fn recheck_documentation_checks(&mut self) {
        let Some(checked) = &self.documentation_checks.checked else {
            return;
        };
        let now = self.roots().iter().map(|r| r.root());
        if !now.eq(checked.roots.iter().map(PathBuf::as_path)) {
            self.cancel_documentation_check();
            let state = &mut self.documentation_checks;
            (state.checked, state.past) = (None, None);
            state.times += 1;
        }
    }

    /// What was found last, with a number that changes with it.
    pub fn documentation_check(&self) -> Option<Latest<'_>> {
        let state = &self.documentation_checks;
        let checked = state.checked.as_ref()?;
        Some((checked, state.past.as_ref(), state.times))
    }

    pub fn checking_documentation(&self) -> Doing {
        let state = &self.documentation_checks;
        match &state.running {
            Some(r) => match &r.progress {
                None => Doing::Files,
                Some(p) => Doing::Past {
                    done: p.done.load(Ordering::Relaxed),
                    all: p.all.load(Ordering::Relaxed),
                },
            },
            None if state.waiting => Doing::Past { done: 0, all: 0 },
            None => Doing::Nothing,
        }
    }

    pub fn documentation_check_failure(&self) -> Option<&str> {
        self.documentation_checks.failure.as_deref()
    }

    /// `text` as a new document without a file. Nothing is written until the
    /// person saves it.
    pub fn documentation_document(&mut self, text: &str) -> DocumentId {
        self.new_untitled_as(text, "md")
    }

    /// The folders with decision records, as the last check found them, or
    /// where the first record would go.
    pub fn record_folders(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        if let Some(checked) = &self.documentation_checks.checked {
            for folder in checked.records.iter().filter_map(|r| r.path.parent()) {
                if out.last().is_none_or(|o| o != folder) {
                    out.push(folder.to_path_buf());
                }
            }
        }
        if out.is_empty() {
            let first = self.roots().first();
            out.extend(first.map(|r| below(r.root(), records::FIRST_FOLDER)));
        }
        out
    }

    /// The text of a file as it is now, open or not, and how to change it.
    fn text_to_change(&self, path: &Path) -> Result<(ChangeTarget, String), String> {
        if let Some(d) = self.documents.values().find(|d| d.path == path) {
            let target = ChangeTarget::Document {
                id: d.id,
                revision: d.revision(),
            };
            return Ok((target, d.text.text()));
        }
        let (read, version) = crate::documents::read_document(path, MAX_BYTES as usize)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let target = ChangeTarget::File {
            path: path.to_path_buf(),
            version: Some(version),
        };
        Ok((target, read.text()))
    }

    /// The next decision record of `folder`, written like those that are
    /// there. `instead` is the record that it supersedes, `day` is today.
    /// Nothing is made.
    ///
    /// # Errors
    ///
    /// Why it cannot be.
    pub fn draft_record(
        &self,
        folder: &Path,
        title: &str,
        instead: Option<&Path>,
        day: &str,
    ) -> Result<Draft, String> {
        if title.trim().is_empty() {
            return Err("The record needs a title.".into());
        }
        if self.owner_root(folder).is_none() {
            return Err("The folder is outside the workspace.".into());
        }
        let mut texts = Vec::new();
        let (mut index, mut count) = (Vec::new(), 0);
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            count += 1;
            if count > 10_000 {
                return Err("The folder has too many files.".into());
            }
            let path = entry.path();
            if !is_page(&path) {
                continue;
            }
            match records::number(&path, &[folder.to_path_buf()]) {
                Some(number) => texts.push((number, path)),
                None => index.push(path),
            }
        }
        // Only the last are read whole: a new one is written like them.
        texts.sort();
        let from = texts.len().saturating_sub(5);
        let mut kept = Vec::new();
        for (n, (number, path)) in texts.into_iter().enumerate() {
            let text = match n >= from {
                true => self.text_to_change(&path)?.1,
                false => String::new(),
            };
            kept.push((number, path, text));
        }
        let known: Vec<records::Known<'_>> = (kept.iter())
            .map(|(number, path, text)| records::Known {
                path,
                number: *number,
                text,
            })
            .collect();
        let last: Vec<records::Known<'_>> = (kept[from..].iter())
            .map(|(number, path, text)| records::Known {
                path,
                number: *number,
                text,
            })
            .collect();
        let new = records::next(&last, title, day);
        let path = folder.join(&new.file);
        let mut changes = vec![FileChange {
            target: ChangeTarget::NewFile { path: path.clone() },
            edits: vec![TextChange::chars(0..0, new.text.clone())],
        }];
        let mut others = Vec::new();
        let chars = |text: &str, at: usize| text[..at].chars().count();
        if let Some(old) = instead {
            let (target, text) = self.text_to_change(old)?;
            let (range, state) = records::superseded(&text, &new.label, &new.file)
                .ok_or("The record that it supersedes says no state.")?;
            let range = chars(&text, range.start)..chars(&text, range.end);
            changes.push(FileChange {
                target,
                edits: vec![TextChange::chars(range, state)],
            });
            others.push(old.to_path_buf());
        }
        index.sort();
        for file in index {
            let Ok((target, text)) = self.text_to_change(&file) else {
                continue;
            };
            if let Some((at, line)) = records::index_line(&text, &known, &new, title) {
                let at = chars(&text, at);
                changes.push(FileChange {
                    target,
                    edits: vec![TextChange::chars(at..at, line)],
                });
                others.push(file);
            }
        }
        let proposal = EditProposal {
            kind: Default::default(),
            title: format!("New decision record {}", new.label),
            source: ProposalSource::User,
            explanation: "Written like the records that are there.".into(),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes,
        };
        Ok(Draft {
            path,
            text: new.text,
            others,
            files: self.preview_proposal(&proposal).map_err(said)?,
            proposal,
        })
    }

    /// Make what `draft` shows, as one change that can be undone. All of it
    /// is open and unsaved. Returns the record.
    ///
    /// # Errors
    ///
    /// When something changed since the draft, and nothing is made.
    pub fn create_record(&mut self, draft: &Draft) -> Result<Option<DocumentId>, String> {
        self.apply_reviewed_with_resources(&draft.proposal, &|_, _| true, &draft.files, &[])
            .map_err(said)?;
        let found = self.documents.values().find(|d| d.path == draft.path);
        Ok(found.map(|d| d.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_layout_is_no_new_signature() {
        let one = "total( basket: &[Item], with: Rebate, ) -> u32";
        let two = "total(mut basket: &[Item], mut with: Rebate) -> u32";
        assert_eq!(squashed(one), squashed(two));
        assert_ne!(squashed(two), squashed("total(basket: &[Item]) -> u32"));
    }

    #[test]
    fn lines_of_places_in_order_and_back() {
        let mut lines = Lines::new("é\nb\nc");
        assert_eq!((lines.of(0), lines.of(2), lines.of(4)), (0, 1, 2));
        assert_eq!(lines.of(1), 0);
    }
}
