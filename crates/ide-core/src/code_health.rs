//! Code Health (P4E-004): which files deserve attention, and why.
//!
//! Four signals, each with where it is from. Two are measured here when a
//! person asks, from the syntax alone: how many decisions each function
//! takes ([`ide_languages::measures`]) and code that is there more than once
//! ([`copies`]). Two were known already: how often files changed, from
//! version control, and what the tests ran, from the coverage result that
//! the editor shows. Nothing is run, built, fetched or estimated. What is
//! not known is said to be unknown and never counts as good or as zero.
//!
//! [`hot_files`] puts them together: files in the order of how many reasons
//! they have. There is no score. That a file changes often is no fault by
//! itself, so it only adds to another reason.
//!
//! Tests, generated files and dependency folders are left out. Each folder
//! can say in [`FILE`] what counts as a reason and which files are left out,
//! for everybody who works on it. The file wins over the settings.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use globset::{Glob, GlobSet, GlobSetBuilder};
use ide_contracts::Origin;
use ide_extensions::settings::SettingData;
use ide_languages::GrammarId;
use ide_languages::measures::{Function, MeasureLimits, measure, measured};
use ide_vcs::{Capability, ChangeCountQuery, ChangeCounts};

use crate::Ide;
use crate::background::{Job, JobId, Outcome};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::coverage::{CoverageRun, CoverageRunState, FileSummary};
use crate::documents::DocumentId;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::search::{SearchLimits, SearchOutput};
use crate::unused_code::is_test_file;

#[path = "code_health/copies.rs"]
mod copies;

/// The bundled extension that the window belongs to.
pub const EXTENSION: &str = "sorite.code-health";
const COMMAND_OWNER: &str = EXTENSION;
/// The tool window.
pub const VIEW: &str = "sorite.code-health.overview";
/// Opens the window and measures.
pub const SHOW: &str = "sorite.code-health.show";
/// The list as a new document: Markdown.
pub const MARKDOWN: &str = "sorite.code-health.markdown";
/// The list as a new document: CSV.
pub const CSV: &str = "sorite.code-health.csv";
const COMMANDS: [(&str, &str); 3] = [
    (SHOW, "Measure Code Health"),
    (MARKDOWN, "Code Health as Markdown"),
    (CSV, "Code Health as CSV"),
];
/// What a folder says for everybody who works on it.
pub const FILE: &str = ".sorite/code-health.toml";
const MAX_FILE: u64 = 64 * 1024;
/// Files that are listed, of any kind.
pub const MAX_LISTED: usize = 100_000;
/// Files that are measured.
pub const MAX_FILES: usize = 50_000;
/// Larger files are not read.
pub const MAX_BYTES: u64 = 1024 * 1024;
/// Words of all files together.
pub const MAX_WORDS: usize = 20_000_000;
/// Functions that are kept of one file, those with the most decisions.
const MAX_KEPT: usize = 50;
/// Revisions that are counted, the newest.
pub const MAX_REVISIONS: usize = 3_000;
/// A revision that changed more files than this is not counted.
pub const LARGE_REVISION: usize = 50;
/// Repositories that are asked.
const MAX_REPOSITORIES: usize = 32;
/// A file with fewer lines that could run has no meaningful coverage.
pub const LEAST_LINES: usize = 10;
/// Folders of other people's code inside a project.
const VENDORED: [&str; 5] = [
    "vendor",
    "third_party",
    "third-party",
    "node_modules",
    "bower_components",
];
/// Start of a file in which generators say who they are.
const HEADER: usize = 1_024;

/// What counts as a reason, and which files are looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// A function with at least so many decisions.
    pub decisions: u32,
    /// The same words at least so often in a row.
    pub copied: u32,
    /// Less of the lines than this, in percent.
    pub coverage: u32,
    /// At least so many revisions.
    pub changes: u32,
    pub days: u32,
    pub tests: bool,
    /// Patterns of files, from the folder on.
    pub exclude: Vec<String>,
    /// From [`FILE`], in part or whole.
    pub shared: bool,
}

/// [`FILE`], where everything can be left out.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    decisions: Option<u32>,
    copied: Option<u32>,
    coverage: Option<u32>,
    changes: Option<u32>,
    days: Option<u32>,
    tests: Option<bool>,
    exclude: Option<Vec<String>>,
}

impl Limits {
    /// These with what `text`, a [`FILE`], says instead.
    pub fn with(mut self, text: &str) -> Result<Self, String> {
        let raw: Raw = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        let take = |to: &mut u32, new: Option<u32>, name: &str, low: u32, high: u32| {
            match new {
                Some(n) if n < low || n > high => {
                    return Err(format!("{name} is not between {low} and {high}"));
                }
                Some(n) => *to = n,
                None => {}
            }
            Ok(())
        };
        take(&mut self.decisions, raw.decisions, "decisions", 5, 100)?;
        take(&mut self.copied, raw.copied, "copied", 50, 1000)?;
        take(&mut self.coverage, raw.coverage, "coverage", 1, 100)?;
        take(&mut self.changes, raw.changes, "changes", 2, 500)?;
        take(&mut self.days, raw.days, "days", 7, 3650)?;
        self.tests = raw.tests.unwrap_or(self.tests);
        self.exclude = raw.exclude.unwrap_or(self.exclude);
        globs(&self.exclude)?;
        self.shared = true;
        Ok(self)
    }
}

pub(crate) fn globs(patterns: &[String]) -> Result<GlobSet, String> {
    if patterns.len() > 256 {
        return Err("exclude has more than 256 patterns".into());
    }
    let mut set = GlobSetBuilder::new();
    for p in patterns {
        set.add(Glob::new(p).map_err(|e| e.to_string())?);
    }
    set.build().map_err(|e| e.to_string())
}

/// A file that was measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    pub path: PathBuf,
    /// The open folder that holds it, by its number in [`Health::roots`].
    pub root: usize,
    /// How many functions it has.
    pub functions: usize,
    /// Those with enough decisions to count, the most first.
    pub complex: Vec<Function>,
    /// Revisions that changed it; `None` when no history is known.
    pub changes: Option<u32>,
    /// Groups of [`Health::copies`] with a place in it.
    pub copies: Vec<usize>,
}

/// One place of a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyPlace {
    /// Its number in [`Health::files`].
    pub file: usize,
    /// Zero-based, first and last.
    pub lines: (u32, u32),
}

/// Code that is there more than once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copies {
    /// Words and signs.
    pub words: u32,
    pub places: Vec<CopyPlace>,
}

impl Copies {
    /// Lines of its longest place.
    pub fn lines(&self) -> u32 {
        let of = |p: &CopyPlace| p.lines.1 - p.lines.0 + 1;
        self.places.iter().map(of).max().unwrap_or(0)
    }
}

/// What is known of the history of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum History {
    Known {
        revisions: usize,
        /// Left out, because they changed very many files.
        large: usize,
        /// There are more in this time.
        more: bool,
        /// The copy has no older history.
        cut: bool,
        oldest: Option<i64>,
    },
    /// Why there is none.
    Unknown(String),
}

/// An open folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    pub path: PathBuf,
    pub limits: Limits,
    /// Why [`FILE`] is not used although it is there.
    pub wrong: Option<String>,
    pub history: History,
}

/// What was measured.
#[derive(Debug, Clone)]
pub struct Health {
    pub at: SystemTime,
    pub roots: Vec<Root>,
    pub files: Vec<Measured>,
    /// The longest first.
    pub copies: Vec<Copies>,
    /// Functions in all files.
    pub functions: usize,
    /// Files that could not be read or took too long.
    pub unread: usize,
    /// Left out because a generator wrote them.
    pub generated: usize,
    /// Something was left out because there is so much, and what.
    pub cut: Option<&'static str>,
}

/// Why a file deserves attention.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// Functions with many decisions: the one with the most, and how many.
    Complex { worst: Function, count: usize },
    /// Lines that the tests ran, of those that can run.
    Coverage { ran: usize, lines: usize },
    /// Copied code: how many groups, and the lines of the longest.
    Copied { groups: usize, lines: u32 },
    /// Changed in so many revisions. Never alone.
    Changes(u32),
}

/// A file with its reasons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hot {
    /// Its number in [`Health::files`].
    pub file: usize,
    pub reasons: Vec<Reason>,
}

/// The files with reasons, those with the most first, then by how often they
/// changed, then by the most decisions. `coverage` has the files of the
/// result that is used; one that changed since says nothing.
pub fn hot_files(health: &Health, coverage: &[FileSummary]) -> Vec<Hot> {
    let covered: HashMap<&Path, &FileSummary> = (coverage.iter())
        .filter(|f| !f.stale)
        .map(|f| (f.path.as_path(), f))
        .collect();
    let mut out: Vec<(Hot, u32, u32)> = Vec::new();
    for (n, file) in health.files.iter().enumerate() {
        let limits = &health.roots[file.root].limits;
        let mut reasons = Vec::new();
        if let Some(worst) = file.complex.first() {
            reasons.push(Reason::Complex {
                worst: worst.clone(),
                count: file.complex.len(),
            });
        }
        if let Some(f) = covered.get(file.path.as_path()) {
            let (ran, lines) = (
                f.totals.lines.covered as usize,
                f.totals.lines.total as usize,
            );
            if lines >= LEAST_LINES && ran * 100 < lines * limits.coverage as usize {
                reasons.push(Reason::Coverage { ran, lines });
            }
        }
        if !file.copies.is_empty() {
            let lines = file.copies.iter().map(|c| health.copies[*c].lines());
            reasons.push(Reason::Copied {
                groups: file.copies.len(),
                lines: lines.max().unwrap_or(0),
            });
        }
        if reasons.is_empty() {
            continue;
        }
        let changes = file.changes.unwrap_or(0);
        if changes >= limits.changes {
            reasons.push(Reason::Changes(changes));
        }
        let worst = file.complex.first().map_or(0, |f| f.decisions);
        out.push((Hot { file: n, reasons }, changes, worst));
    }
    out.sort_by(|(a, ac, aw), (b, bc, bw)| {
        (b.reasons.len(), bc, bw)
            .cmp(&(a.reasons.len(), ac, aw))
            .then_with(|| health.files[a.file].path.cmp(&health.files[b.file].path))
    });
    out.into_iter().map(|(hot, ..)| hot).collect()
}

/// Everything that a measurement needs, on a background lane.
pub(crate) struct Work {
    listing: crate::search::SearchJob,
    grammars: HashMap<String, GrammarId>,
    /// Each folder with its settings.
    roots: Vec<(PathBuf, Limits)>,
    /// Unsaved documents, read instead of their files.
    open: HashMap<PathBuf, String>,
    history: Vec<(PathBuf, crate::vcs::diff::RevisionReader)>,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(crate) struct Done {
    stop: Arc<AtomicBool>,
    health: Result<Health, String>,
}

impl Work {
    pub(crate) fn run(self) -> Done {
        let health = self.health();
        Done {
            stop: self.stop,
            health,
        }
    }

    fn health(&self) -> Result<Health, String> {
        let at = SystemTime::now();
        let mut roots = Vec::new();
        let mut left_out = Vec::new();
        for (path, limits) in &self.roots {
            let (limits, wrong) = match shared(path, limits) {
                Ok(l) => (l, None),
                Err(why) => (limits.clone(), Some(why)),
            };
            left_out.push(globs(&limits.exclude).unwrap_or_default());
            roots.push(Root {
                path: path.clone(),
                limits,
                wrong,
                history: History::Unknown("It is not under version control.".into()),
            });
        }
        let SearchOutput::Files(listed, more, _) = self.listing.run() else {
            return Err("The files could not be listed.".into());
        };
        let mut health = Health {
            at,
            roots,
            files: Vec::new(),
            copies: Vec::new(),
            functions: 0,
            unread: 0,
            generated: 0,
            cut: more.map(|_| "There are more files than are listed."),
        };
        let words = self.measure(&mut health, &left_out, &listed)?;
        self.copies(&mut health, &words)?;
        drop(words);
        self.changes(&mut health, at);
        match self.stop.load(Ordering::Relaxed) {
            true => Err("Stopped.".into()),
            false => Ok(health),
        }
    }

    fn root_of(&self, path: &Path) -> Option<usize> {
        let holds = (self.roots.iter().enumerate()).filter(|(_, (r, _))| path.starts_with(r));
        holds
            .max_by_key(|(_, (r, _))| r.as_os_str().len())
            .map(|(n, _)| n)
    }

    /// Read the files and measure them; their words are the answer.
    fn measure(
        &self,
        health: &mut Health,
        left_out: &[GlobSet],
        listed: &[PathBuf],
    ) -> Result<Vec<Vec<copies::Word>>, String> {
        let limits = MeasureLimits {
            max_bytes: MAX_BYTES as usize,
            ..MeasureLimits::default()
        };
        let mut ids: HashMap<String, u32> = HashMap::new();
        let mut words = Vec::new();
        let mut total = 0;
        for path in listed {
            if self.stop.load(Ordering::Relaxed) {
                return Err("Stopped.".into());
            }
            let ending = path.extension().and_then(|e| e.to_str());
            let grammar = ending.and_then(|e| self.grammars.get(&e.to_ascii_lowercase()));
            let (Some(grammar), Some(root)) = (grammar, self.root_of(path)) else {
                continue;
            };
            let within = path.strip_prefix(&self.roots[root].0).unwrap_or(path);
            let tests = health.roots[root].limits.tests;
            if is_vendored(within)
                || (!tests && is_test_file(within))
                || left_out[root].is_match(within)
            {
                continue;
            }
            let text = match self.open.get(path) {
                Some(text) => Some(text.clone()),
                None => ide_languages::support::read_small_file(path, MAX_BYTES),
            };
            let Some(text) = text.filter(|t| !t.contains('\0')) else {
                health.unread += 1;
                continue;
            };
            if is_generated(&text) {
                health.generated += 1;
                continue;
            }
            if health.files.len() == MAX_FILES || total > MAX_WORDS {
                health.cut = Some("There is more code than is measured.");
                break;
            }
            let Ok(found) = measure(*grammar, &text, tests, &limits) else {
                health.unread += 1;
                continue;
            };
            total += found.tokens.len();
            let word = |t: &ide_languages::measures::Token| {
                let text = &text[t.bytes.start as usize..t.bytes.end as usize];
                let next = ids.len() as u32;
                let id = match ids.get(text) {
                    Some(id) => *id,
                    None => *ids.entry(text.to_owned()).or_insert(next),
                };
                copies::Word { id, line: t.line }
            };
            words.push(found.tokens.iter().map(word).collect());
            let functions = found.functions.len();
            let least = health.roots[root].limits.decisions;
            let mut complex = found.functions;
            complex.retain(|f| f.decisions >= least);
            complex.sort_by(|a, b| (b.decisions, a.line).cmp(&(a.decisions, b.line)));
            complex.truncate(MAX_KEPT);
            health.functions += functions;
            health.files.push(Measured {
                path: path.clone(),
                root,
                functions,
                complex,
                changes: None,
                copies: Vec::new(),
            });
        }
        Ok(words)
    }

    fn copies(&self, health: &mut Health, words: &[Vec<copies::Word>]) -> Result<(), String> {
        let asked = health.roots.iter().map(|r| r.limits.copied);
        let Some(least) = asked.min() else {
            return Ok(());
        };
        let found = copies::find(words, least as usize, &self.stop);
        if self.stop.load(Ordering::Relaxed) {
            return Err("Stopped.".into());
        }
        if found.cut && health.cut.is_none() {
            health.cut = Some("Some code is there so often that not every copy is listed.");
        }
        for group in found.groups {
            let of = |p: &copies::Place| health.files[p.file as usize].root;
            let needed = group
                .places
                .iter()
                .map(|p| health.roots[of(p)].limits.copied);
            if needed.max().is_some_and(|n| group.words < n) {
                continue;
            }
            let n = health.copies.len();
            let place = |p: &copies::Place| {
                let all = &words[p.file as usize][p.start as usize..][..group.words as usize];
                CopyPlace {
                    file: p.file as usize,
                    lines: (all[0].line, all[all.len() - 1].line),
                }
            };
            let places: Vec<CopyPlace> = group.places.iter().map(place).collect();
            for p in &places {
                let of = &mut health.files[p.file].copies;
                if of.last() != Some(&n) {
                    of.push(n);
                }
            }
            health.copies.push(Copies {
                words: group.words,
                places,
            });
        }
        Ok(())
    }

    /// How often the files changed. A folder can be in a repository, or hold
    /// some.
    fn changes(&self, health: &mut Health, at: SystemTime) {
        let now = at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
        let mut counts: HashMap<PathBuf, u32> = HashMap::new();
        let mut asked: Vec<PathBuf> = Vec::new();
        for (folder, reader) in &self.history {
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            let Some(root) = self.root_of(folder) else {
                continue;
            };
            let root = &mut health.roots[root];
            let answer = reader.change_counts(&ChangeCountQuery {
                folder: folder.clone(),
                since: now - i64::from(root.limits.days) * 86_400,
                max_revisions: MAX_REVISIONS,
                max_files: LARGE_REVISION,
            });
            match answer {
                Ok(found) => {
                    asked.push(folder.clone());
                    add(&mut root.history, &found);
                    counts.extend(found.files);
                }
                Err(why) => {
                    if matches!(root.history, History::Unknown(_)) {
                        root.history = History::Unknown(why);
                    }
                }
            }
        }
        for file in &mut health.files {
            if asked.iter().any(|a| file.path.starts_with(a)) {
                file.changes = Some(counts.get(&file.path).copied().unwrap_or(0));
            }
        }
    }
}

/// `found` added to what is known of a folder.
fn add(history: &mut History, found: &ChangeCounts) {
    let (mut revisions, mut large, mut more, mut cut, mut oldest) = (
        found.revisions,
        found.large,
        found.more,
        found.cut,
        found.oldest,
    );
    if let History::Known {
        revisions: r,
        large: l,
        more: m,
        cut: c,
        oldest: o,
    } = history
    {
        revisions += *r;
        large += *l;
        more |= *m;
        cut |= *c;
        oldest = [*o, oldest].into_iter().flatten().min();
    }
    *history = History::Known {
        revisions,
        large,
        more,
        cut,
        oldest,
    };
}

/// `limits` with what the folder's own file says.
fn shared(root: &Path, limits: &Limits) -> Result<Limits, String> {
    let path = root.join(FILE);
    if std::fs::symlink_metadata(&path).is_err() {
        return Ok(limits.clone());
    }
    let text = ide_languages::support::read_small_file(&path, MAX_FILE)
        .ok_or_else(|| format!("{FILE} cannot be read or is over 64 KiB."))?;
    (limits.clone().with(&text)).map_err(|e| format!("{FILE} is not used: {e}."))
}

/// Whether a path is in a folder of other people's code.
pub(crate) fn is_vendored(within: &Path) -> bool {
    let is = |c: std::path::Component<'_>| {
        let c = c.as_os_str();
        VENDORED.iter().any(|v| c.eq_ignore_ascii_case(v))
    };
    within.components().any(is)
}

/// Whether a file says at its start that a generator wrote it.
pub(crate) fn is_generated(text: &str) -> bool {
    let end = (0..=HEADER.min(text.len()))
        .rev()
        .find(|n| text.is_char_boundary(*n))
        .unwrap_or(0);
    let start = text[..end].to_ascii_lowercase();
    [
        "@generated",
        "<auto-generated",
        "<autogenerated",
        "automatically generated",
    ]
    .iter()
    .any(|m| start.contains(m))
        || (start.contains("generated") && start.contains("do not edit"))
}

struct Measuring {
    job: JobId,
    stop: Arc<AtomicBool>,
    cancel: ide_vcs::Cancel,
}

/// Empty while the extension is off.
#[derive(Default)]
pub(crate) struct Overview {
    on: bool,
    health: Option<Arc<Health>>,
    /// Counts what was measured, for what is made of it.
    times: u64,
    measuring: Option<Measuring>,
    /// Repositories are being looked for; then it is measured.
    waiting: bool,
    failure: Option<String>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Code Health".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

impl Ide {
    pub fn code_health_on(&self) -> bool {
        self.code_health.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was measured when it goes.
    pub(crate) fn code_health_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.code_health.on {
            return;
        }
        self.cancel_code_health();
        self.code_health = Overview {
            on: want,
            ..Overview::default()
        };
        if want {
            let all = COMMANDS.map(|(id, title)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, "View", &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Code Health command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Code Health view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, ..) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
        }
    }

    fn health_limits(&self) -> Limits {
        let value = |key: &str| {
            self.extension_setting(EXTENSION, key, None)
                .map(|e| e.value)
        };
        let number = |key: &str, otherwise: u32| match value(key) {
            Some(SettingData::Integer(n)) => u32::try_from(n).unwrap_or(otherwise),
            _ => otherwise,
        };
        Limits {
            decisions: number("decisions", 15),
            copied: number("copied", 100),
            coverage: number("coverage", 50),
            changes: number("changes", 10),
            days: number("days", 365),
            tests: matches!(value("tests"), Some(SettingData::Bool(true))),
            exclude: Vec::new(),
            shared: false,
        }
    }

    /// Measure the files of the open folders. Nothing of them is run.
    ///
    /// # Errors
    ///
    /// Why it is not done.
    pub fn measure_code_health(&mut self) -> Result<(), String> {
        if !self.code_health.on {
            return Err("Code Health is off.".into());
        }
        if self.roots().is_empty() {
            return Err("Open a folder first.".into());
        }
        self.cancel_code_health();
        self.code_health.failure = None;
        // Version control wakes up when something needs it.
        self.vcs_activate();
        self.code_health.waiting = true;
        Ok(())
    }

    /// From [`Ide::poll`]: start when the repositories are known.
    pub(crate) fn code_health_tick(&mut self) {
        if self.code_health.waiting && !self.vcs_discovering() {
            self.code_health.waiting = false;
            self.code_health.failure = self.start_code_health().err();
        }
    }

    fn start_code_health(&mut self) -> Result<(), String> {
        let limits = self.health_limits();
        let roots: Vec<(PathBuf, Limits)> = (self.roots().iter())
            .map(|r| (r.root().to_path_buf(), limits.clone()))
            .collect();
        let cancel = ide_vcs::Cancel::new();
        let mut history: BTreeMap<PathBuf, _> = BTreeMap::new();
        let repositories: Vec<PathBuf> = (self.vcs_repositories().into_iter())
            .map(|r| r.root)
            .filter(|r| roots.iter().any(|(root, _)| r.starts_with(root)))
            .collect();
        let folders = roots.iter().map(|(r, _)| r.clone()).chain(repositories);
        for folder in folders {
            if history.len() == MAX_REPOSITORIES || history.contains_key(&folder) {
                continue;
            }
            if let Some(reader) = self.vcs_history_reader(&folder, cancel.clone())
                && reader.offers(Capability::ChangeCounts)
            {
                history.insert(folder, reader);
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        let listing = self.file_listing_job(
            SearchLimits {
                max_files: MAX_LISTED,
                max_file_bytes: MAX_BYTES,
                ..SearchLimits::default()
            },
            Arc::clone(&stop),
        )?;
        let open = (self.documents.values())
            .filter(|d| d.is_dirty())
            .map(|d| (d.path.clone(), d.text.text()))
            .collect();
        let grammars = crate::indexing::declarations::grammar_extensions(self.languages())
            .into_iter()
            .filter(|(_, g)| measured(*g))
            .collect();
        let work = Work {
            listing,
            grammars,
            roots,
            open,
            history: history.into_iter().collect(),
            stop: Arc::clone(&stop),
        };
        let job = (self.background.submit(Job::CodeHealth(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::CodeHealth);
        self.code_health.measuring = Some(Measuring { job, stop, cancel });
        Ok(())
    }

    /// Stop measuring; what was measured before stays.
    pub fn cancel_code_health(&mut self) {
        self.code_health.waiting = false;
        if let Some(measuring) = self.code_health.measuring.take() {
            measuring.stop.store(true, Ordering::Relaxed);
            measuring.cancel.cancel();
            self.background.cancel(measuring.job);
        }
    }

    pub(super) fn finish_code_health(&mut self, outcome: Outcome) {
        let Outcome::CodeHealth(done) = outcome else {
            return;
        };
        let state = &mut self.code_health;
        let ours = |m: &mut Measuring| Arc::ptr_eq(&m.stop, &done.stop);
        if state.measuring.take_if(ours).is_none() {
            return;
        }
        match done.health {
            Ok(health) => {
                state.health = Some(Arc::new(health));
                state.times += 1;
            }
            Err(why) => state.failure = Some(why),
        }
    }

    /// Folders were closed or opened: what was measured is of others.
    pub(crate) fn recheck_code_health(&mut self) {
        let Some(health) = &self.code_health.health else {
            return;
        };
        let now = self.roots().iter().map(|r| r.root());
        if !now.eq(health.roots.iter().map(|r| r.path.as_path())) {
            self.cancel_code_health();
            self.code_health.health = None;
            self.code_health.times += 1;
        }
    }

    /// What was measured last, with a number that changes with it.
    pub fn code_health(&self) -> Option<(&Arc<Health>, u64)> {
        let state = &self.code_health;
        state.health.as_ref().map(|h| (h, state.times))
    }

    pub fn measuring_code_health(&self) -> bool {
        self.code_health.waiting || self.code_health.measuring.is_some()
    }

    pub fn code_health_failure(&self) -> Option<&str> {
        self.code_health.failure.as_deref()
    }

    /// The coverage result whose files count: the one that the editor shows.
    pub fn code_health_coverage(&self) -> Option<CoverageRun> {
        let ready = |r: &CoverageRun| r.state == CoverageRunState::Ready;
        match self.chosen_coverage() {
            Some(id) => self.coverage_run(id).filter(ready),
            None => self.coverage_runs().into_iter().rev().find(ready),
        }
    }

    /// `text` as a new document without a file. Nothing is written until the
    /// person saves it.
    pub fn code_health_document(&mut self, text: &str, ending: &str) -> DocumentId {
        self.new_untitled_as(text, ending)
    }
}
