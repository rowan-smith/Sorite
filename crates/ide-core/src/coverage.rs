//! Code coverage (Phase 3 027): coverage runs of a project's tests,
//! imported reports, editor marks, file and project summaries, run
//! comparison and stale files.
//!
//! A coverage run is a test run through the project's tests provider
//! with [`TestRequest::Coverage`]: the provider uses its ecosystem's own
//! tool (`cargo llvm-cov`, coverlet, coverage.py, JaCoCo, Jest or Vitest,
//! gcovr) and leaves a standard report (LCOV, Cobertura or JaCoCo XML) in
//! a private folder the host made for the run. The host reads the report
//! with [`ide_coverage`] on a worker thread, resolves its paths to files
//! inside the workspace (others are counted and dropped), and keeps the
//! result. No language knowledge is involved: the formats are shared.
//!
//! **Stale.** Coverage describes the files as they were when the tests
//! ran. A file changed during the run, edited (saved or not) or changed
//! on disk afterwards is marked stale: its marks may no longer match the
//! lines, and the frontend says so instead of hiding the difference.
//! The marks follow their lines: a line that is still there keeps its
//! mark, a changed or new one has none (`lines`). When the file had
//! already changed before the report was read, nothing tells which lines
//! are still the same, and the marks are uncertain.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, SystemTime};

use ide_coverage::{Format, LineHits, Report, Totals};
use ide_extensions::SettingData;
use ide_languages::testing::{
    CoverageSetup, MAX_COVERAGE_FILE, MAX_COVERAGE_FILES, MAX_COVERAGE_REPORTS, TestRequest,
    TestSelection,
};

use crate::documents::DocumentId;
use crate::invalidations::Invalidation;
use crate::shared_ids::{RunId, TestRunId};
use crate::subsystem::{Cx, Subsystem};
use crate::task_requests::{RunState, TestRunKind};

#[path = "coverage/lines.rs"]
mod lines;
use lines::{LineMap, hashes};

/// The extension that says at each line what the tests ran (P4E-049). Its
/// setting `tests` has coverage runs note which tests ran each line.
const LENS: &str = "sorite.coverage-lens";
/// Coverage results kept (running ones plus the most recent).
pub const MAX_COVERAGE_RUNS: usize = 4;
/// Reports read for one run (several test projects, several modules).
pub const MAX_REPORTS_PER_RUN: usize = 32;
/// Changed or uncovered lines a comparison lists per file.
pub const MAX_COMPARED_LINES: usize = 1_000;
/// Entries walked to find a report file, or a source file named only by
/// its tail (`com/acme/Cart.java`).
const MAX_WALK: usize = 200_000;
/// Folder depth searched for reports.
const REPORT_DEPTH: usize = 4;
/// File times are compared with this much slack, for file systems that
/// round them.
const CLOCK_SLACK: Duration = Duration::from_secs(2);
/// Larger source files keep no record of their lines.
const MAX_SOURCE: u64 = 8 * 1024 * 1024;
/// Documents whose marks are kept for the lines that are drawn.
const MAX_FOLLOWED: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CoverageRunId(pub u64);

/// Where a coverage result came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverageSource {
    /// A coverage run of a project's tests.
    Run {
        project: String,
        test_run: TestRunId,
    },
    /// A report file the user imported.
    Import { report: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverageRunState {
    /// The tests are running (or the report step).
    Running,
    /// Reading the report.
    Reading,
    Ready,
    Cancelled,
    Failed(String),
}

/// One coverage result, as the Tests view summarises it.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverageRun {
    pub id: CoverageRunId,
    pub source: CoverageSource,
    pub label: String,
    pub state: CoverageRunState,
    /// The reports' format (the first, when several were read).
    pub format: Option<Format>,
    /// Over the files kept.
    pub totals: Totals,
    pub files: usize,
    pub stale_files: usize,
    /// Report files outside the workspace, or not found in it.
    pub unresolved: usize,
    /// Files and records not kept because of the bounds, or unreadable.
    pub dropped: usize,
    /// Hit counts are execution counts (false for JaCoCo: covered or not).
    pub exact_counts: bool,
    pub reports: usize,
    /// When the tests started or the imported report was written, in
    /// seconds since the Unix epoch.
    pub at: u64,
    /// The version checked out then, where version control knew it.
    pub revision: Option<String>,
    /// Whether the run noted which tests ran each line.
    pub by_test: bool,
}

/// A covered file in a result.
#[derive(Debug, Clone, PartialEq)]
pub struct FileSummary {
    pub path: PathBuf,
    pub totals: Totals,
    pub stale: bool,
}

/// What a line's marker shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineState {
    Covered,
    /// Ran, but not every branch on it did.
    Partial,
    Uncovered,
}

impl LineState {
    pub fn of(hits: &LineHits) -> Self {
        match (hits.hits, hits.branches) {
            (0, _) => LineState::Uncovered,
            (_, Some((covered, total))) if covered < total => LineState::Partial,
            _ => LineState::Covered,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LineState::Covered => "covered",
            LineState::Partial => "partly covered",
            LineState::Uncovered => "not covered",
        }
    }
}

/// One line's marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoverageLine {
    /// Zero-based.
    pub line: u32,
    pub state: LineState,
    pub hits: u64,
    pub branches: Option<(u32, u32)>,
}

/// Coverage markers for one open document.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverageMarks {
    pub run: CoverageRunId,
    /// The file changed since the tests ran: lines may not match.
    pub stale: bool,
    /// The file had changed before the report was read: the marks may
    /// stand on the wrong lines.
    pub uncertain: bool,
    pub exact_counts: bool,
    pub totals: Totals,
    pub lines: Vec<CoverageLine>,
}

/// One file in a comparison.
#[derive(Debug, Clone, PartialEq)]
pub struct FileDelta {
    pub path: PathBuf,
    pub before: Option<Totals>,
    pub after: Option<Totals>,
    /// One-based lines covered before and not after, at most
    /// [`MAX_COMPARED_LINES`].
    pub newly_uncovered: Vec<u32>,
    pub newly_covered: Vec<u32>,
}

/// Two results compared.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverageComparison {
    pub before: CoverageRunId,
    pub after: CoverageRunId,
    pub totals_before: Totals,
    pub totals_after: Totals,
    /// Files whose coverage differs, by path.
    pub files: Vec<FileDelta>,
}

/// What is known of one line of a document.
#[derive(Debug, Clone, PartialEq)]
pub struct LineDetail {
    pub run: CoverageRun,
    pub line: CoverageLine,
    /// As in [`CoverageMarks`].
    pub stale: bool,
    pub uncertain: bool,
    /// The run it is compared with, and the line's state in it.
    pub baseline: Option<(CoverageRun, Option<LineState>)>,
    /// The tests that ran it, by id, when the run noted them.
    pub tests: Option<Vec<String>>,
    /// Whether the run noted them all.
    pub all_tests: bool,
}

/// The marks of a document as extensions read them, for one revision of its
/// text and one state of the results.
struct Followed {
    revision: u64,
    epoch: u64,
    facts: Vec<ide_contracts::decorations::Covered>,
}

/// One file's kept coverage.
#[derive(Debug, Clone)]
struct Kept {
    lines: BTreeMap<u32, LineHits>,
    functions: Vec<ide_coverage::Function>,
    stale: bool,
    /// It had changed before the report was read.
    uncertain: bool,
    /// A short hash of each line as the file was when the report was read.
    text: Option<Vec<u32>>,
    /// Pairs of a line, from 1, and a place in the run's tests, in order.
    tests: Vec<(u32, u32)>,
}

impl Kept {
    fn totals(&self) -> Totals {
        ide_coverage::FileCoverage {
            path: String::new(),
            lines: self.lines.clone(),
            functions: self.functions.clone(),
        }
        .totals()
    }
}

struct Entry {
    run: CoverageRun,
    files: BTreeMap<PathBuf, Kept>,
    /// The tests of the run, by id, and whether none was left out.
    tests: Vec<String>,
    all_tests: bool,
}

/// What a run waits for.
enum Stage {
    Tests(RunId),
    Report(RunId),
    Reading(Receiver<Result<Loaded, String>>),
}

struct Pending {
    run: CoverageRunId,
    project: String,
    stage: Stage,
    /// Held until the reports are read; deleted with it. `None` for an
    /// import, or once a worker owns it.
    folder: Option<tempfile::TempDir>,
    setup: CoverageSetup,
    started: SystemTime,
    root: PathBuf,
    /// Who answers for the run's tasks (AG-013).
    holder: ide_process::Holder,
}

/// A report read and resolved on a worker.
pub(crate) struct Loaded {
    format: Option<Format>,
    exact_counts: bool,
    files: BTreeMap<PathBuf, Kept>,
    unresolved: usize,
    dropped: usize,
    reports: usize,
    tests: Option<ide_coverage::line_tests::LineTests>,
}

/// The coverage subsystem.
pub(crate) struct CoverageState {
    entries: VecDeque<Entry>,
    pending: Vec<Pending>,
    next: u64,
    /// Results that became ready in this tick, to check against unsaved
    /// documents.
    arrived: Vec<CoverageRunId>,
    /// The result that the editor shows, instead of the newest.
    chosen: Option<CoverageRunId>,
    /// The result that lines are compared with.
    baseline: Option<CoverageRunId>,
    /// Counts changes, for what is worked out from the results.
    epoch: u64,
    followed: HashMap<DocumentId, Followed>,
}

impl std::fmt::Debug for CoverageState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoverageState")
            .field("entries", &self.entries.len())
            .field("pending", &self.pending.len())
            .finish()
    }
}

impl CoverageState {
    pub(crate) fn new() -> Self {
        Self {
            entries: VecDeque::new(),
            pending: Vec::new(),
            next: 1,
            arrived: Vec::new(),
            chosen: None,
            baseline: None,
            epoch: 0,
            followed: HashMap::new(),
        }
    }

    fn changed(&mut self, cx: &mut Cx<'_>) {
        self.epoch += 1;
        cx.mark(Invalidation::Coverage);
    }

    fn begin(&mut self, cx: &mut Cx<'_>, source: CoverageSource, label: String) -> CoverageRunId {
        let id = CoverageRunId(self.next);
        self.next += 1;
        self.entries.push_back(Entry {
            run: CoverageRun {
                id,
                source,
                label,
                state: CoverageRunState::Running,
                format: None,
                totals: Totals::default(),
                files: 0,
                stale_files: 0,
                unresolved: 0,
                dropped: 0,
                exact_counts: true,
                reports: 0,
                at: 0,
                revision: None,
                by_test: false,
            },
            files: BTreeMap::new(),
            tests: Vec::new(),
            all_tests: true,
        });
        // Forget the oldest results that are not in progress.
        while self.entries.len() > MAX_COVERAGE_RUNS {
            match self.entries.iter().position(|e| {
                !matches!(
                    e.run.state,
                    CoverageRunState::Running | CoverageRunState::Reading
                )
            }) {
                Some(i) => {
                    self.entries.remove(i);
                }
                None => break,
            }
        }
        self.changed(cx);
        id
    }

    fn entry_mut(&mut self, id: CoverageRunId) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.run.id == id)
    }

    fn set_state(&mut self, cx: &mut Cx<'_>, id: CoverageRunId, state: CoverageRunState) {
        if let Some(e) = self.entry_mut(id) {
            e.run.state = state;
            self.changed(cx);
        }
    }

    fn loaded(&mut self, cx: &mut Cx<'_>, id: CoverageRunId, result: Result<Loaded, String>) {
        let Some(e) = self.entry_mut(id) else {
            return;
        };
        match result {
            Ok(loaded) => {
                let mut totals = Totals::default();
                for kept in loaded.files.values() {
                    totals.add(kept.totals());
                }
                e.run.totals = totals;
                e.run.files = loaded.files.len();
                e.run.stale_files = loaded.files.values().filter(|k| k.stale).count();
                e.run.format = loaded.format;
                e.run.exact_counts = loaded.exact_counts;
                e.run.unresolved = loaded.unresolved;
                e.run.dropped = loaded.dropped;
                e.run.reports = loaded.reports;
                e.files = loaded.files;
                if let Some(t) = loaded.tests {
                    e.run.by_test = true;
                    e.tests = t.tests;
                    e.all_tests = t.whole;
                }
                e.run.state = CoverageRunState::Ready;
                // What just arrived is what the person waits for.
                self.chosen = None;
                self.arrived.push(id);
            }
            Err(reason) => e.run.state = CoverageRunState::Failed(reason),
        }
        self.changed(cx);
    }

    /// `path` changed (edited, saved, or changed on disk): its coverage no
    /// longer describes it.
    pub(crate) fn file_changed(&mut self, cx: &mut Cx<'_>, path: &Path) {
        let mut changed = false;
        for e in &mut self.entries {
            if let Some(kept) = e.files.get_mut(path)
                && !kept.stale
            {
                kept.stale = true;
                e.run.stale_files += 1;
                changed = true;
            }
        }
        if changed {
            self.changed(cx);
        }
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The result shown for `path`: the chosen one, or the newest ready one
    /// that covers it.
    fn shown_for(&self, path: &Path) -> Option<(&Entry, &Kept)> {
        let ready = self.entries.iter().rev().filter(|e| {
            e.run.state == CoverageRunState::Ready && self.chosen.is_none_or(|c| c == e.run.id)
        });
        ready.filter_map(|e| Some((e, e.files.get(path)?))).next()
    }

    fn entry(&self, id: CoverageRunId) -> Option<&Entry> {
        self.entries.iter().find(|e| e.run.id == id)
    }

    fn take_readings(&mut self, cx: &mut Cx<'_>) {
        let mut done = Vec::new();
        for (i, p) in self.pending.iter().enumerate() {
            if let Stage::Reading(rx) = &p.stage {
                match rx.try_recv() {
                    Ok(result) => done.push((i, p.run, result)),
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Disconnected) => {
                        done.push((i, p.run, Err("reading the report stopped".into())))
                    }
                }
            }
        }
        for (i, run, result) in done.into_iter().rev() {
            self.pending.remove(i);
            self.loaded(cx, run, result);
        }
    }
}

impl Subsystem for CoverageState {
    fn poll(&mut self, _cx: &mut Cx<'_>) {
        // Readings are taken in `Ide::coverage_tick`, which also checks
        // them against unsaved documents before anyone can read them.
    }

    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        let roots = cx.root_paths();
        let mut changed = false;
        for e in &mut self.entries {
            let before = e.files.len();
            e.files
                .retain(|p, _| roots.iter().any(|r| p.starts_with(r)));
            if e.files.len() != before {
                e.run.files = e.files.len();
                changed = true;
            }
        }
        if changed {
            self.changed(cx);
        }
    }

    fn shutdown(&mut self) {
        // Run folders are deleted when dropped; workers own theirs.
        self.pending.clear();
    }
}

// ---- reading reports (worker thread) ---------------------------------------------------

/// What the worker needs to know to place report paths.
struct Placement {
    /// Canonical workspace roots: only files inside them are kept.
    roots: Vec<PathBuf>,
    /// Bases tried first for relative paths (the project root).
    bases: Vec<PathBuf>,
    /// Only files changed after this are reported as fresh.
    started: Option<SystemTime>,
    /// The run folder: what the run itself put there is no one's source.
    folder: Option<PathBuf>,
    /// The file in it that says which tests ran each line.
    line_tests: Option<PathBuf>,
}

fn read_reports(paths: Vec<PathBuf>, place: Placement) -> Result<Loaded, String> {
    let mut loaded = Loaded {
        format: None,
        exact_counts: true,
        files: BTreeMap::new(),
        unresolved: 0,
        dropped: 0,
        reports: 0,
        tests: None,
    };
    let mut errors = Vec::new();
    let mut index: Option<BTreeMap<String, Vec<PathBuf>>> = None;
    for path in paths {
        let bytes = match read_bounded(&path) {
            Ok(b) => b,
            Err(e) => {
                errors.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        let report = match ide_coverage::parse(&bytes) {
            Ok(r) => r,
            Err(e) => {
                errors.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        loaded.reports += 1;
        loaded.format.get_or_insert(report.format);
        // A tool that only says whether a line ran writes 1 for each.
        let mut hits = report.files.iter().flat_map(|f| f.lines.values());
        loaded.exact_counts &= report.exact_counts && hits.any(|l| l.hits > 1);
        loaded.dropped += report.dropped_files + report.dropped_records;
        let mut bases: Vec<PathBuf> = report
            .sources
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .collect();
        bases.extend(place.bases.iter().cloned());
        if let Some(dir) = path.parent() {
            bases.push(dir.to_path_buf());
        }
        bases.extend(place.roots.iter().cloned());
        merge(&mut loaded, report, &bases, &place, &mut index);
    }
    if loaded.reports == 0 {
        return Err(if errors.is_empty() {
            "the coverage tool wrote no report".into()
        } else {
            errors.join("; ")
        });
    }
    if loaded.files.is_empty() {
        return Err(format!(
            "the report covers no file in the open folders ({} outside them or not found)",
            loaded.unresolved
        ));
    }
    if let Some(path) = &place.line_tests {
        loaded.tests = read_line_tests(path, &place, &mut loaded.files);
    }
    for (path, kept) in &mut loaded.files {
        kept.text = line_hashes(path);
    }
    Ok(loaded)
}

/// Which tests ran each line, where the run says so. Coverage counts
/// without it, so a file that is missing or wrong is left alone.
fn read_line_tests(
    path: &Path,
    place: &Placement,
    files: &mut BTreeMap<PathBuf, Kept>,
) -> Option<ide_coverage::line_tests::LineTests> {
    let bytes = read_bounded(path).ok()?;
    let mut found = ide_coverage::line_tests::parse(&bytes).ok()?;
    for (name, pairs) in std::mem::take(&mut found.files) {
        let source = resolve(&name, &place.bases, place, &mut None);
        if let Some(kept) = source.and_then(|p| files.get_mut(&p)) {
            kept.tests = pairs;
        }
    }
    Some(found)
}

fn line_hashes(path: &Path) -> Option<Vec<u32>> {
    let size = std::fs::metadata(path).ok()?.len();
    if size > MAX_SOURCE {
        return None;
    }
    let text = crate::text::Document::from_bytes(&std::fs::read(path).ok()?).ok()?;
    Some(hashes(text.rope()))
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a file".into());
    }
    if meta.len() > ide_coverage::MAX_REPORT_BYTES as u64 {
        return Err(ide_coverage::CoverageError::TooLarge {
            bytes: meta.len() as usize,
        }
        .to_string());
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

fn merge(
    loaded: &mut Loaded,
    report: Report,
    bases: &[PathBuf],
    place: &Placement,
    index: &mut Option<BTreeMap<String, Vec<PathBuf>>>,
) {
    for file in report.files {
        let own = |folder: &PathBuf| Path::new(&file.path).starts_with(folder);
        if place.folder.as_ref().is_some_and(own) {
            continue;
        }
        let Some(path) = resolve(&file.path, bases, place, index) else {
            loaded.unresolved += 1;
            continue;
        };
        let changed_during_run = place.started.is_some_and(|started| {
            std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .is_ok_and(|m| m > started + CLOCK_SLACK)
        });
        let kept = loaded.files.entry(path).or_insert_with(|| Kept {
            lines: BTreeMap::new(),
            functions: Vec::new(),
            stale: false,
            uncertain: false,
            text: None,
            tests: Vec::new(),
        });
        kept.stale |= changed_during_run;
        kept.uncertain |= changed_during_run;
        for (line, hits) in file.lines {
            let e = kept.lines.entry(line).or_default();
            e.hits = e.hits.saturating_add(hits.hits);
            e.branches = match (e.branches, hits.branches) {
                (Some((c1, t1)), Some((c2, t2))) => Some((c1.max(c2), t1.max(t2))),
                (a, b) => a.or(b),
            };
        }
        for f in file.functions {
            match kept.functions.iter_mut().find(|k| k.name == f.name) {
                Some(k) => k.hits = k.hits.saturating_add(f.hits),
                None => kept.functions.push(f),
            }
        }
    }
}

/// A report path as a canonical file inside the workspace.
fn resolve(
    text: &str,
    bases: &[PathBuf],
    place: &Placement,
    index: &mut Option<BTreeMap<String, Vec<PathBuf>>>,
) -> Option<PathBuf> {
    let inside = |p: PathBuf| {
        let p = crate::workspace::canonicalize(&p).ok()?;
        (p.is_file() && place.roots.iter().any(|r| p.starts_with(r))).then_some(p)
    };
    let raw = Path::new(text);
    // `file://` URIs appear in some writers.
    let raw = text.strip_prefix("file://").map(Path::new).unwrap_or(raw);
    if raw.is_absolute() {
        return inside(raw.to_path_buf());
    }
    if raw
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        // Relative paths that climb are tried against the bases only.
        return bases.iter().find_map(|b| inside(b.join(raw)));
    }
    if let Some(p) = bases.iter().find_map(|b| inside(b.join(raw))) {
        return Some(p);
    }
    // Named by its tail (JaCoCo: package path and file name): find the one
    // file under the bases ending so.
    let index = index.get_or_insert_with(|| file_index(&place.bases));
    let name = raw.file_name()?.to_str()?;
    let mut found = index
        .get(name)?
        .iter()
        .filter(|p| p.ends_with(raw))
        .cloned();
    let first = found.next()?;
    if found.next().is_some() {
        return None; // ambiguous: never guess
    }
    inside(first)
}

/// Files under `bases` by name, skipping hidden and dependency folders.
fn file_index(bases: &[PathBuf]) -> BTreeMap<String, Vec<PathBuf>> {
    let mut index: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut seen = 0usize;
    let mut stack: Vec<PathBuf> = bases.to_vec();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_WALK {
                return index;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !name.starts_with('.') && !matches!(name.as_str(), "node_modules" | "target") {
                    stack.push(entry.path());
                }
            } else if kind.is_file() {
                index.entry(name).or_default().push(entry.path());
            }
        }
    }
    index
}

/// Report files a provider pointed at, written after `started`.
fn find_reports(setup: &CoverageSetup, started: SystemTime) -> Vec<PathBuf> {
    let fresh = |p: &Path| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .is_ok_and(|m| m + CLOCK_SLACK >= started)
    };
    let looks_like_report = |p: &Path| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        name.ends_with(".info")
            || name.ends_with(".lcov")
            || (name.ends_with(".xml")
                && (name.contains("cobertura")
                    || name.contains("jacoco")
                    || name.contains("coverage")))
    };
    let mut out = Vec::new();
    let mut seen = 0usize;
    for place in setup.reports.iter().take(MAX_COVERAGE_REPORTS) {
        if place.is_file() {
            if fresh(place) {
                out.push(place.clone());
            }
            continue;
        }
        let mut stack = vec![(place.clone(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
            entries.sort();
            for path in entries {
                seen += 1;
                if seen > MAX_WALK || out.len() >= MAX_REPORTS_PER_RUN {
                    return out;
                }
                if path.is_dir() && depth < REPORT_DEPTH {
                    stack.push((path, depth + 1));
                } else if path.is_file() && looks_like_report(&path) && fresh(&path) {
                    out.push(path);
                }
            }
        }
    }
    out
}

fn seconds(at: SystemTime) -> u64 {
    at.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Whether `name` is a file name and no path.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && Path::new(name).file_name().is_some_and(|n| n == name)
}

/// A setup from a provider, checked against the contract's bounds.
fn checked(setup: CoverageSetup) -> Result<CoverageSetup, String> {
    if setup.files.len() > MAX_COVERAGE_FILES {
        return Err("the tests provider asked for too many coverage files".into());
    }
    for (name, contents) in &setup.files {
        if !plain(name) {
            return Err(format!("`{name}` is not a plain file name"));
        }
        if contents.len() > MAX_COVERAGE_FILE {
            return Err(format!("`{name}` is too large"));
        }
    }
    if let Some(name) = setup.line_tests.as_ref().filter(|n| !plain(n)) {
        return Err(format!("`{name}` is not a plain file name"));
    }
    if setup.reports.len() > MAX_COVERAGE_REPORTS || setup.reports.iter().any(|p| !p.is_absolute())
    {
        return Err("the tests provider named report places that are not absolute".into());
    }
    Ok(setup)
}

// ---- the Ide surface -------------------------------------------------------------------

impl crate::Ide {
    /// Run `selection` of `project`'s tests with the ecosystem's coverage
    /// tool. Needs workspace execution trust, like any test run. Results
    /// reach the Tests view as a normal run's do; the coverage arrives
    /// when the report is read.
    pub fn run_tests_with_coverage(
        &mut self,
        project: &str,
        selection: TestSelection,
    ) -> Result<CoverageRunId, String> {
        self.run_tests_with_coverage_held(project, selection, ide_process::Holder::Person)
    }

    /// [`Ide::run_tests_with_coverage`] for `holder` (an agent session's
    /// run, AG-013): the test run, the report step and their process trees
    /// answer to it.
    pub(crate) fn run_tests_with_coverage_held(
        &mut self,
        project: &str,
        selection: TestSelection,
        holder: ide_process::Holder,
    ) -> Result<CoverageRunId, String> {
        if let TestSelection::Items(ids) = &selection
            && ids.is_empty()
        {
            return Err("no tests are selected".into());
        }
        self.authorize(crate::trust::Permission::WorkspaceExecution)?;
        let provider = self
            .tests_provider_of(project)
            .ok_or("this project has no tests provider")?;
        let descriptor = self
            .project(project)
            .cloned()
            .ok_or("the project is not discovered")?;
        let folder =
            crate::tool_runs::private_folder(&self.config_paths().cache_base(), "sorite-coverage-")
                .map_err(|e| format!("no folder for the coverage run: {e}"))?;
        let setup = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            provider.coverage(&descriptor, folder.path())
        }))
        .map_err(|_| "the tests provider panicked".to_string())?
        .map_err(|e| e.to_string())?;
        let setup = checked(setup)?;
        for (name, contents) in &setup.files {
            std::fs::write(folder.path().join(name), contents)
                .map_err(|e| format!("could not write {name}: {e}"))?;
        }
        // Only for a person's run, and only while something shows it.
        let by_test = setup.line_tests.is_some()
            && holder == ide_process::Holder::Person
            && self.decorations.reads_coverage()
            && self
                .extension_setting(LENS, "tests", None)
                .is_some_and(|s| s.value == SettingData::Bool(true));
        let started = SystemTime::now();
        let name = match descriptor.root.file_name() {
            Some(folder) => format!("{} ({})", folder.to_string_lossy(), descriptor.language),
            None => crate::roots::local_project_id(project).to_owned(),
        };
        let label = match &selection {
            TestSelection::All => format!("Coverage: {name}"),
            TestSelection::Items(ids) if ids.len() == 1 => format!("Coverage: {}", ids[0].id),
            TestSelection::Items(ids) => format!("Coverage: {} selected", ids.len()),
        };
        let task = self.run_tests_task(
            project,
            label.clone(),
            TestRequest::Coverage {
                selection: selection.clone(),
                folder: folder.path().to_path_buf(),
                by_test,
            },
            holder,
        )?;
        let now = std::time::Instant::now();
        let revision = self.revision_of(project);
        let crate::session::Parts {
            mut cx,
            test_explorer,
            coverage,
            ..
        } = self.parts(now);
        let test_run = test_explorer.started(
            &mut cx,
            project,
            TestRunKind::Coverage(selection),
            Some(task),
        );
        test_explorer.set_holder(test_run, holder);
        test_explorer.set_revision(test_run, revision.clone());
        let id = coverage.begin(
            &mut cx,
            CoverageSource::Run {
                project: project.to_owned(),
                test_run,
            },
            label,
        );
        if let Some(e) = coverage.entry_mut(id) {
            e.run.at = seconds(started);
            e.run.revision = revision;
        }
        coverage.pending.push(Pending {
            run: id,
            project: project.to_owned(),
            stage: Stage::Tests(task),
            folder: Some(folder),
            setup,
            started,
            root: descriptor.root.clone(),
            holder,
        });
        Ok(id)
    }

    /// Read a coverage report file (LCOV, Cobertura XML or JaCoCo XML).
    /// Its paths are placed in the open folders; files outside them are
    /// counted, not shown. Reading runs nothing.
    pub fn import_coverage(&mut self, report: &Path) -> Result<CoverageRunId, String> {
        let report = crate::workspace::canonicalize(report).map_err(|e| e.to_string())?;
        if !report.is_file() {
            return Err(format!("{} is not a file", report.display()));
        }
        let modified = std::fs::metadata(&report).and_then(|m| m.modified()).ok();
        let roots = self.canonical_roots();
        if roots.is_empty() {
            return Err("no folder is open".into());
        }
        let name = report
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = std::sync::Arc::clone(&self.waker);
        let path = report.clone();
        let place = Placement {
            bases: roots.clone(),
            roots,
            started: modified,
            folder: None,
            line_tests: None,
        };
        std::thread::Builder::new()
            .name("coverage-import".into())
            .spawn(move || {
                let _ = tx.send(read_reports(vec![path], place));
                waker();
            })
            .map_err(|e| e.to_string())?;
        let crate::session::Parts {
            mut cx, coverage, ..
        } = self.parts(std::time::Instant::now());
        let id = coverage.begin(
            &mut cx,
            CoverageSource::Import { report },
            format!("Imported: {name}"),
        );
        if let (Some(e), Some(modified)) = (coverage.entry_mut(id), modified) {
            e.run.at = seconds(modified);
        }
        coverage.set_state(&mut cx, id, CoverageRunState::Reading);
        coverage.pending.push(Pending {
            run: id,
            project: String::new(),
            stage: Stage::Reading(rx),
            folder: None,
            setup: CoverageSetup::default(),
            started: SystemTime::UNIX_EPOCH,
            root: PathBuf::new(),
            holder: ide_process::Holder::Person,
        });
        Ok(id)
    }

    /// The coverage run of test run `test_run`, and the report step's task
    /// while it runs (AG-013: an agent's cancel and cleanup stop it too).
    pub(crate) fn coverage_of_test_run(
        &self,
        test_run: TestRunId,
    ) -> Option<(CoverageRunId, Option<RunId>)> {
        let run = &self
            .coverage
            .entries
            .iter()
            .find(|e| {
                matches!(&e.run.source, CoverageSource::Run { test_run: t, .. } if *t == test_run)
            })?
            .run;
        let report = self
            .coverage
            .pending
            .iter()
            .find(|p| p.run == run.id)
            .and_then(|p| match p.stage {
                Stage::Report(task) => Some(task),
                _ => None,
            });
        Some((run.id, report))
    }

    /// Whether there is a coverage result (asked for each picture).
    pub fn has_coverage_runs(&self) -> bool {
        !self.coverage.entries.is_empty()
    }

    /// Coverage results, oldest first.
    pub fn coverage_runs(&self) -> Vec<CoverageRun> {
        self.coverage
            .entries
            .iter()
            .map(|e| e.run.clone())
            .collect()
    }

    pub fn coverage_run(&self, id: CoverageRunId) -> Option<CoverageRun> {
        self.coverage.entry(id).map(|e| e.run.clone())
    }

    /// A result's files with their totals, by path.
    pub fn coverage_files(&self, id: CoverageRunId) -> Vec<FileSummary> {
        let Some(e) = self.coverage.entry(id) else {
            return Vec::new();
        };
        e.files
            .iter()
            .map(|(path, kept)| FileSummary {
                path: path.clone(),
                totals: kept.totals(),
                stale: kept.stale,
            })
            .collect()
    }

    /// The result that the editor shows when it is not the newest.
    pub fn chosen_coverage(&self) -> Option<CoverageRunId> {
        self.coverage.chosen
    }

    /// Show `run` in the editor, or the newest result for `None`. A result
    /// that arrives is shown again at once.
    pub fn choose_coverage(&mut self, run: Option<CoverageRunId>) {
        let crate::session::Parts {
            mut cx, coverage, ..
        } = self.parts(std::time::Instant::now());
        coverage.chosen = run.filter(|id| coverage.entry(*id).is_some());
        coverage.changed(&mut cx);
    }

    /// The result that lines are compared with.
    pub fn coverage_baseline(&self) -> Option<CoverageRunId> {
        let id = self.coverage.baseline?;
        self.coverage.entry(id).map(|e| e.run.id)
    }

    /// Compare lines with `run`, until told otherwise.
    pub fn set_coverage_baseline(&mut self, run: Option<CoverageRunId>) {
        let crate::session::Parts {
            mut cx, coverage, ..
        } = self.parts(std::time::Instant::now());
        coverage.baseline = run.filter(|id| coverage.entry(*id).is_some());
        coverage.changed(&mut cx);
    }

    /// Where the lines of `kept` stand in `document` now.
    fn lines_now(document: &crate::session::OpenDocument, kept: &Kept) -> LineMap {
        match &kept.text {
            Some(then) => LineMap::new(then, &hashes(document.text.rope())),
            None => LineMap::same(),
        }
    }

    /// Markers for `doc` from the result shown: the chosen one, or the
    /// newest that covers it. Lines that changed since have none.
    pub fn coverage_marks(&self, doc: DocumentId) -> Option<CoverageMarks> {
        let document = self.documents.get(&doc)?;
        let (entry, kept) = self.coverage.shown_for(&document.path)?;
        Some(Self::marks_of(document, &entry.run, kept))
    }

    fn marks_of(
        document: &crate::session::OpenDocument,
        run: &CoverageRun,
        kept: &Kept,
    ) -> CoverageMarks {
        let count = document.text.len_lines() as u32;
        let now = Self::lines_now(document, kept);
        let lines = kept.lines.iter().filter_map(|(line, hits)| {
            let line = now.of(line.checked_sub(1)?).filter(|l| *l < count)?;
            Some(CoverageLine {
                line,
                state: LineState::of(hits),
                hits: hits.hits,
                branches: hits.branches,
            })
        });
        CoverageMarks {
            run: run.id,
            stale: kept.stale,
            uncertain: kept.uncertain,
            exact_counts: run.exact_counts,
            totals: kept.totals(),
            lines: lines.collect(),
        }
    }

    /// The result that `doc` is compared with, and its marks in it, by line.
    fn baseline_marks(
        &self,
        document: &crate::session::OpenDocument,
        shown: CoverageRunId,
    ) -> Option<(&CoverageRun, BTreeMap<u32, LineState>)> {
        let base = (self.coverage.baseline).filter(|b| *b != shown)?;
        let entry = self.coverage.entry(base)?;
        let kept = entry.files.get(&document.path)?;
        let marks = Self::marks_of(document, &entry.run, kept);
        let states = marks.lines.iter().map(|l| (l.line, l.state));
        Some((&entry.run, states.collect()))
    }

    /// What is known of 0-based `line` of `doc`.
    pub fn coverage_line(&self, doc: DocumentId, line: u32) -> Option<LineDetail> {
        let document = self.documents.get(&doc)?;
        let (entry, kept) = self.coverage.shown_for(&document.path)?;
        let marks = Self::marks_of(document, &entry.run, kept);
        let found = *marks.lines.iter().find(|l| l.line == line)?;
        let now = Self::lines_now(document, kept);
        let baseline = (self.baseline_marks(document, entry.run.id))
            .map(|(run, states)| (run.clone(), states.get(&line).copied()));
        let tests = entry.run.by_test.then(|| {
            let here = |l: &(u32, u32)| l.0.checked_sub(1).and_then(|l| now.of(l)) == Some(line);
            let ran = kept.tests.iter().filter(|pair| here(pair));
            ran.filter_map(|(_, t)| entry.tests.get(*t as usize).cloned())
                .collect()
        });
        Some(LineDetail {
            run: entry.run.clone(),
            line: found,
            stale: marks.stale,
            uncertain: marks.uncertain,
            baseline,
            tests,
            all_tests: entry.all_tests,
        })
    }

    /// The next 0-based line of `doc` after `line`, or the one before it,
    /// that did not run or missed a branch. It goes on at the other end.
    pub fn next_uncovered(&self, doc: DocumentId, line: u32, forward: bool) -> Option<u32> {
        let marks = self.coverage_marks(doc)?;
        let missed = marks.lines.iter().filter(|l| l.state != LineState::Covered);
        let mut missed: Vec<u32> = missed.map(|l| l.line).collect();
        missed.sort_unstable();
        // Lines in a row that all did not run are one place.
        let starts = (0..missed.len()).filter(|i| *i == 0 || missed[i - 1] + 1 < missed[*i]);
        let starts: Vec<u32> = starts.map(|i| missed[i]).collect();
        if forward {
            let next = starts.iter().find(|l| **l > line);
            next.or(starts.first()).copied()
        } else {
            let before = starts.iter().rev().find(|l| **l < line);
            before.or(starts.last()).copied()
        }
    }

    /// As a frontend that shows `doc`: work out its marks for the extension
    /// that shows them at each line. Does nothing while none is on.
    pub fn follow_coverage(&mut self, doc: DocumentId) {
        if !self.decorations.reads_coverage() {
            self.coverage.followed.clear();
            return;
        }
        if self.coverage.entries.is_empty() {
            return;
        }
        let Some(document) = self.documents.get(&doc) else {
            return;
        };
        let (revision, epoch) = (document.revision().0, self.coverage.epoch);
        let current = |f: &Followed| f.revision == revision && f.epoch == epoch;
        if self.coverage.followed.get(&doc).is_some_and(current) {
            return;
        }
        let facts = self.coverage_facts(document).unwrap_or_default();
        if self.coverage.followed.len() >= MAX_FOLLOWED {
            self.coverage.followed.clear();
        }
        let followed = Followed {
            revision,
            epoch,
            facts,
        };
        self.coverage.followed.insert(doc, followed);
    }

    fn coverage_facts(
        &self,
        document: &crate::session::OpenDocument,
    ) -> Option<Vec<ide_contracts::decorations::Covered>> {
        use ide_contracts::decorations::{Covered, Ran};
        let (entry, kept) = self.coverage.shown_for(&document.path)?;
        let marks = Self::marks_of(document, &entry.run, kept);
        let now = Self::lines_now(document, kept);
        let baseline = self.baseline_marks(document, entry.run.id);
        let mut tests: HashMap<u32, u32> = HashMap::new();
        for (line, _) in &kept.tests {
            if let Some(line) = line.checked_sub(1).and_then(|l| now.of(l)) {
                *tests.entry(line).or_default() += 1;
            }
        }
        let ran = |state| match state {
            LineState::Covered => Ran::Whole,
            LineState::Partial => Ran::InPart,
            LineState::Uncovered => Ran::Never,
        };
        let facts = marks.lines.iter().map(|l| Covered {
            line: l.line as usize,
            ran: ran(l.state),
            hits: marks.exact_counts.then_some(l.hits),
            branches: l.branches,
            before: (baseline.as_ref()).and_then(|(_, s)| s.get(&l.line).copied().map(ran)),
            tests: (entry.run.by_test).then(|| tests.get(&l.line).copied().unwrap_or(0)),
            uncertain: marks.uncertain,
        });
        let mut facts: Vec<Covered> = facts.collect();
        facts.sort_by_key(|f| f.line);
        Some(facts)
    }

    /// What [`Ide::follow_coverage`] worked out for `lines`.
    pub(crate) fn coverage_on(
        &self,
        doc: DocumentId,
        lines: &std::ops::Range<usize>,
    ) -> &[ide_contracts::decorations::Covered] {
        let Some(followed) = self.coverage.followed.get(&doc) else {
            return &[];
        };
        let facts = &followed.facts;
        let from = facts.partition_point(|f| f.line < lines.start);
        let to = facts.partition_point(|f| f.line < lines.end);
        &facts[from..to.max(from)]
    }

    /// Compare two ready results file by file. Lines are those of `after`;
    /// when the file changed in between, only lines that are in both are
    /// compared.
    pub fn compare_coverage(
        &self,
        before: CoverageRunId,
        after: CoverageRunId,
    ) -> Result<CoverageComparison, String> {
        let get = |id| {
            self.coverage
                .entry(id)
                .filter(|e| e.run.state == CoverageRunState::Ready)
                .ok_or_else(|| format!("coverage result {} is not ready", id.0))
        };
        let (a, b) = (get(before)?, get(after)?);
        let mut paths: Vec<&PathBuf> = a.files.keys().chain(b.files.keys()).collect();
        paths.sort();
        paths.dedup();
        let mut files = Vec::new();
        for path in paths {
            let (x, y) = (a.files.get(path), b.files.get(path));
            let mut newly_uncovered = Vec::new();
            let mut newly_covered = Vec::new();
            if let (Some(x), Some(y)) = (x, y) {
                let now = match (&x.text, &y.text) {
                    (Some(then), Some(now)) if then != now => LineMap::new(then, now),
                    _ => LineMap::same(),
                };
                for (line, before) in &x.lines {
                    let moved = line.checked_sub(1).and_then(|l| now.of(l)).map(|l| l + 1);
                    let Some((line, after)) = moved.and_then(|l| Some((l, y.lines.get(&l)?)))
                    else {
                        continue;
                    };
                    if before.hits > 0
                        && after.hits == 0
                        && newly_uncovered.len() < MAX_COMPARED_LINES
                    {
                        newly_uncovered.push(line);
                    }
                    if before.hits == 0
                        && after.hits > 0
                        && newly_covered.len() < MAX_COMPARED_LINES
                    {
                        newly_covered.push(line);
                    }
                }
            }
            let (tx, ty) = (x.map(Kept::totals), y.map(Kept::totals));
            if tx != ty || !newly_uncovered.is_empty() || !newly_covered.is_empty() {
                files.push(FileDelta {
                    path: path.clone(),
                    before: tx,
                    after: ty,
                    newly_uncovered,
                    newly_covered,
                });
            }
        }
        Ok(CoverageComparison {
            before,
            after,
            totals_before: a.run.totals,
            totals_after: b.run.totals,
            files,
        })
    }

    /// Forget every coverage result that is not in progress.
    pub fn clear_coverage(&mut self) {
        let crate::session::Parts {
            mut cx, coverage, ..
        } = self.parts(std::time::Instant::now());
        let before = coverage.entries.len();
        coverage.entries.retain(|e| {
            matches!(
                e.run.state,
                CoverageRunState::Running | CoverageRunState::Reading
            )
        });
        if coverage.entries.len() != before {
            coverage.changed(&mut cx);
        }
    }

    /// Workspace roots, canonical.
    fn canonical_roots(&self) -> Vec<PathBuf> {
        self.roots
            .iter()
            .filter_map(|r| crate::workspace::canonicalize(r.root()).ok())
            .collect()
    }

    /// `path` changed on disk or in an editor.
    pub(crate) fn coverage_file_changed(&mut self, path: &Path) {
        if self.coverage.entries.is_empty() {
            return;
        }
        let crate::session::Parts {
            mut cx, coverage, ..
        } = self.parts(std::time::Instant::now());
        coverage.file_changed(&mut cx, path);
    }

    /// Owner turn: move coverage runs along (report step, reading).
    pub(crate) fn coverage_tick(&mut self) {
        if !self.coverage.has_pending() {
            return;
        }
        let waiting: Vec<(CoverageRunId, Option<RunId>, bool)> = self
            .coverage
            .pending
            .iter()
            .filter_map(|p| match p.stage {
                Stage::Tests(t) => Some((p.run, Some(t), true)),
                Stage::Report(t) => Some((p.run, Some(t), false)),
                Stage::Reading(_) => None,
            })
            .collect();
        // The task can end between the test explorer's turn and this one. Its
        // tests are taken first: no coverage is ready while they still run.
        let not_taken = self.test_explorer.waiting();
        for (run, task, tests_stage) in waiting {
            if tests_stage && not_taken.iter().any(|(_, t)| Some(*t) == task) {
                continue;
            }
            let Some(outcome) = task.and_then(|t| self.tasks.finished_tests(t)) else {
                continue;
            };
            let Some(index) = self.coverage.pending.iter().position(|p| p.run == run) else {
                continue;
            };
            if outcome.state == RunState::Cancelled {
                self.coverage.pending.remove(index);
                let crate::session::Parts {
                    mut cx, coverage, ..
                } = self.parts(std::time::Instant::now());
                coverage.set_state(&mut cx, run, CoverageRunState::Cancelled);
                continue;
            }
            let pending = &self.coverage.pending[index];
            if tests_stage && pending.setup.report_step {
                let project = pending.project.clone();
                let folder = pending
                    .folder
                    .as_ref()
                    .map(|f| f.path().to_path_buf())
                    .unwrap_or_default();
                let label = format!(
                    "Coverage report: {}",
                    crate::roots::local_project_id(&project)
                );
                let holder = pending.holder;
                match self.run_tests_task(
                    &project,
                    label,
                    TestRequest::CoverageReport { folder },
                    holder,
                ) {
                    Ok(task) => self.coverage.pending[index].stage = Stage::Report(task),
                    Err(reason) => {
                        self.coverage.pending.remove(index);
                        let crate::session::Parts {
                            mut cx, coverage, ..
                        } = self.parts(std::time::Instant::now());
                        coverage.set_state(
                            &mut cx,
                            run,
                            CoverageRunState::Failed(format!(
                                "the report step did not start: {reason}"
                            )),
                        );
                    }
                }
                continue;
            }
            self.start_reading(index);
        }
        let dirty: Vec<PathBuf> = self
            .documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| d.path.clone())
            .collect();
        let crate::session::Parts {
            mut cx, coverage, ..
        } = self.parts(std::time::Instant::now());
        coverage.take_readings(&mut cx);
        // A result that just arrived for a file with unsaved edits
        // describes the file on disk, not the editor's text.
        let arrived = std::mem::take(&mut coverage.arrived);
        let mut changed = false;
        let mut history = Vec::new();
        for id in arrived {
            if let Some(e) = coverage.entry_mut(id) {
                // Coverage runs of a project are kept in its test history
                // (P4-024); imported reports are not.
                if let CoverageSource::Run { project, .. } = &e.run.source {
                    history.push((project.clone(), e.run.clone()));
                }
                for path in &dirty {
                    if let Some(kept) = e.files.get_mut(path)
                        && !kept.stale
                    {
                        kept.stale = true;
                        e.run.stale_files += 1;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            coverage.changed(&mut cx);
        }
        let crate::session::Parts {
            mut cx,
            test_explorer,
            ..
        } = self.parts(std::time::Instant::now());
        for (project, run) in history {
            let t = &run.totals;
            test_explorer.record_coverage(
                &mut cx,
                &project,
                crate::test_explorer::CoverageRecord {
                    at: 0,
                    lines: (t.lines.covered, t.lines.total),
                    branches: (t.branches.covered, t.branches.total),
                    functions: (t.functions.covered, t.functions.total),
                    files: run.files as u64,
                    stale_files: run.stale_files as u64,
                },
            );
        }
    }

    fn start_reading(&mut self, index: usize) {
        let roots = self.canonical_roots();
        let waker = std::sync::Arc::clone(&self.waker);
        let pending = &mut self.coverage.pending[index];
        let reports = find_reports(&pending.setup, pending.started);
        let folder = pending.folder.take();
        let requires = pending.setup.requires.clone();
        let place = Placement {
            roots,
            line_tests: folder
                .as_ref()
                .zip(pending.setup.line_tests.as_ref())
                .map(|(f, name)| f.path().join(name)),
            folder: folder.as_ref().map(|f| f.path().to_path_buf()),
            bases: crate::workspace::canonicalize(&pending.root)
                .ok()
                .into_iter()
                .collect(),
            started: Some(pending.started),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("coverage-read".into())
            .spawn(move || {
                let result = read_reports(reports, place).map_err(|e| {
                    if requires.is_empty() {
                        e
                    } else {
                        format!("{e}. Coverage here needs {requires}; the task output says more")
                    }
                });
                // The run folder goes with the worker.
                drop(folder);
                let _ = tx.send(result);
                waker();
            });
        let run = pending.run;
        match spawned {
            Ok(_) => {
                pending.stage = Stage::Reading(rx);
                let crate::session::Parts {
                    mut cx, coverage, ..
                } = self.parts(std::time::Instant::now());
                coverage.set_state(&mut cx, run, CoverageRunState::Reading);
            }
            Err(e) => {
                self.coverage.pending.remove(index);
                let crate::session::Parts {
                    mut cx, coverage, ..
                } = self.parts(std::time::Instant::now());
                coverage.set_state(&mut cx, run, CoverageRunState::Failed(e.to_string()));
            }
        }
    }
}
