//! Tests (Phase 3 026, proposed ADR 0076): one tree of suites and tests
//! per discovered project, their latest results with a bounded history,
//! and test runs.
//!
//! Where tests come from, cheapest first:
//!
//! - **Static discovery** reads the project's test files on a worker
//!   thread and asks the tests provider what each declares. It needs no
//!   trust and runs nothing. Edited files are scanned again from their
//!   text (unsaved edits included) after the typing pauses.
//! - **Listing** asks the test tool (a task, with workspace execution
//!   trust).
//! - **Runs** are tasks too: the task supervisor starts, bounds and
//!   cancels them, and the provider's parser turns output into results.
//!
//! A test's state comes only from a result the tool reported for its id.
//! A selected test without a result ends `Unknown`, never `Passed`, and a
//! test whose file changed after its result is marked stale.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use ide_languages::provider::{
    CancelToken, LanguageProvider, ProjectDescriptor, SnapshotLimits, TestOutcome,
    WorkspaceSnapshot,
};
use ide_languages::testing::{
    MAX_TEST_FILES, MAX_TEST_ITEMS, MAX_TEST_SOURCE, TestItem, TestKind, TestRequest,
    TestSelection, TestSource,
};

#[path = "test_explorer/impact.rs"]
mod impact;
#[path = "test_explorer/repeat.rs"]
mod repeat;
#[path = "test_explorer/store.rs"]
mod store;
pub use impact::{
    AffectedState, AffectedTest, AffectedTests, ImpactBasis, MAX_AFFECTED_CHANGES,
    MAX_AFFECTED_TESTS,
};
pub use repeat::{MAX_REPEATS, RepeatState, Repeated};
pub use store::{
    CoverageRecord, Flaky, MAX_CASE_RESULTS, MAX_CASES, MAX_COVERAGE_RECORDS, MAX_RECORDS,
    TestCase, TestRecord, flaky_of,
};

use crate::invalidations::Invalidation;
use crate::shared_ids::RunId;
pub use crate::shared_ids::TestRunId;
use crate::subsystem::{Cx, Subsystem};
pub use crate::task_requests::TestRunKind;
use crate::task_requests::{FinishedTests, RunState};
use ide_process::Holder;

/// Results kept per test, newest last.
pub const MAX_TEST_HISTORY: usize = 10;
/// Test runs kept (running ones plus the most recent finished).
pub const MAX_TEST_RUNS: usize = 32;
/// Edited files scanned again per owner turn.
const RESCANS_PER_TURN: usize = 4;
/// How long typing must pause before an edited file is scanned again.
const RESCAN_QUIET: Duration = Duration::from_millis(400);

/// What a test is known to be now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TestStatus {
    /// No result yet, or the last run reported none for it.
    Unknown,
    Passed,
    Failed,
    Errored,
    Skipped,
}

impl TestStatus {
    fn of(outcome: TestOutcome) -> Self {
        match outcome {
            TestOutcome::Passed => TestStatus::Passed,
            TestOutcome::Failed => TestStatus::Failed,
            TestOutcome::Skipped => TestStatus::Skipped,
            TestOutcome::Errored => TestStatus::Errored,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TestStatus::Unknown => "unknown",
            TestStatus::Passed => "passed",
            TestStatus::Failed => "failed",
            TestStatus::Errored => "errored",
            TestStatus::Skipped => "skipped",
        }
    }

    /// How bad a result is, when one item gets several in a run.
    fn rank(self) -> u8 {
        match self {
            TestStatus::Unknown => 0,
            TestStatus::Passed => 1,
            TestStatus::Skipped => 2,
            TestStatus::Failed => 3,
            TestStatus::Errored => 4,
        }
    }

    fn failing(self) -> bool {
        matches!(self, TestStatus::Failed | TestStatus::Errored)
    }
}

/// One suite or test with what is known about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestNode {
    pub item: TestItem,
    /// The latest result's status.
    pub status: TestStatus,
    /// In a run that has not reported it yet.
    pub running: bool,
    /// The file changed after the result.
    pub stale: bool,
    /// Where the test is: the item's file and line, absolute.
    pub location: Option<(PathBuf, u32)>,
    /// The last result's message, details and duration.
    pub message: Option<String>,
    pub details: Option<String>,
    /// Where the tool said the failure happened, checked to be inside the
    /// workspace.
    pub failure_location: Option<PathBuf>,
    pub failure_line: Option<u32>,
    pub duration: Option<Duration>,
    /// Earlier statuses, oldest first, at most [`MAX_TEST_HISTORY`].
    pub history: Vec<TestStatus>,
    /// Found by static discovery, a listing or only in a result.
    pub from_source: bool,
    pub from_listing: bool,
    /// Recorded results with durations and code stamps, oldest first, at
    /// most [`MAX_RECORDS`], kept across sessions (P4-024).
    pub records: Vec<TestRecord>,
    /// The cases of a parametrised test as its last run reported them, at
    /// most [`MAX_CASES`], with their latest results.
    pub cases: Vec<TestCase>,
    /// Passed and failed on the same code, with the evidence.
    pub flaky: Option<Flaky>,
    /// The status comes from an earlier session's result.
    pub restored: bool,
}

impl TestNode {
    fn new(item: TestItem, root: &Path) -> Self {
        let location = item
            .file
            .as_deref()
            .zip(item.line)
            .map(|(f, l)| (root.join(f), l));
        Self {
            item,
            status: TestStatus::Unknown,
            running: false,
            stale: false,
            location,
            message: None,
            details: None,
            failure_location: None,
            failure_line: None,
            duration: None,
            history: Vec::new(),
            from_source: false,
            from_listing: false,
            records: Vec::new(),
            cases: Vec::new(),
            flaky: None,
            restored: false,
        }
    }

    /// Replace the item (a new scan), keeping its results.
    fn update(&mut self, item: TestItem, root: &Path) {
        self.location = item
            .file
            .as_deref()
            .zip(item.line)
            .map(|(f, l)| (root.join(f), l));
        self.item = item;
    }
}

/// A project's tests.
#[derive(Debug)]
struct ProjectTests {
    root: PathBuf,
    language: String,
    /// Boxed: the map's own blocks stay small. With the nodes inside them,
    /// half-filled blocks took as much memory again (P4H-006).
    nodes: BTreeMap<String, Box<TestNode>>,
    /// Ids static discovery found per file.
    files: BTreeMap<String, Vec<String>>,
    /// The provider's context of each test file, for scanning it again.
    contexts: BTreeMap<String, String>,
    /// Items not kept because of [`MAX_TEST_ITEMS`].
    dropped: usize,
    /// Static discovery has finished once.
    scanned: bool,
    /// A listing has finished once.
    listed: bool,
    /// Size and time of each test file when it was scanned (P4-024).
    stamps: BTreeMap<String, (u64, u128)>,
    /// Coverage totals of earlier coverage runs, oldest first.
    coverage: Vec<CoverageRecord>,
    /// The persisted index has been read (or there was none).
    restored: bool,
    /// Files the last scan read and reused.
    scan_counts: (usize, usize),
}

impl ProjectTests {
    fn new(project: &ProjectDescriptor) -> Self {
        Self {
            root: project.root.clone(),
            language: project.language.as_str().to_owned(),
            nodes: BTreeMap::new(),
            files: BTreeMap::new(),
            contexts: BTreeMap::new(),
            dropped: 0,
            scanned: false,
            listed: false,
            stamps: BTreeMap::new(),
            coverage: Vec::new(),
            restored: false,
            scan_counts: (0, 0),
        }
    }

    /// Put back what an earlier session saved, before the first scan
    /// ends: the tree shows at once, earlier results are marked stale.
    fn restore(&mut self, stored: store::StoredProject) {
        for s in stored.nodes {
            if self.nodes.len() >= MAX_TEST_ITEMS {
                self.dropped += 1;
                continue;
            }
            let mut node = TestNode::new(s.item(), &self.root);
            node.from_source = s.from_source;
            node.from_listing = s.from_listing;
            if let Some(last) = s.records.last() {
                node.status = last.status;
                node.duration = last.duration_ms.map(Duration::from_millis);
                node.history = s.records[..s.records.len() - 1]
                    .iter()
                    .rev()
                    .take(MAX_TEST_HISTORY)
                    .rev()
                    .map(|r| r.status)
                    .collect();
                node.restored = true;
                node.stale = true;
                node.message = s.message;
            }
            node.flaky = flaky_of(&s.records);
            node.records = s.records;
            node.cases = s.cases;
            self.nodes.insert(node.item.id.clone(), Box::new(node));
        }
        for (file, f) in stored.files {
            if !f.ids.is_empty() {
                self.files.insert(file.clone(), f.ids);
            }
            self.contexts.insert(file.clone(), f.context);
            self.stamps.insert(file, (f.len, f.modified));
        }
        self.coverage = stored.coverage;
    }

    /// Test files a scan may reuse: their context, stamp and items.
    fn reusable(&self) -> Reusable {
        self.stamps
            .iter()
            .filter_map(|(file, stamp)| {
                let context = self.contexts.get(file)?.clone();
                let items = self
                    .files
                    .get(file)
                    .map(|ids| {
                        ids.iter()
                            .filter_map(|id| self.nodes.get(id))
                            .filter(|n| n.from_source)
                            .map(|n| n.item.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                Some((file.clone(), (context, *stamp, items)))
            })
            .collect()
    }

    /// What is saved for the project.
    fn stored(&self, project: &str, days: u32) -> store::StoredProject {
        let mut out = store::StoredProject {
            version: 1,
            project: project.to_owned(),
            root: self.root.clone(),
            coverage: self.coverage.clone(),
            ..Default::default()
        };
        for (file, context) in &self.contexts {
            let (len, modified) = self.stamps.get(file).copied().unwrap_or((0, 0));
            out.files.insert(
                file.clone(),
                store::StoredFile {
                    context: context.clone(),
                    len,
                    modified,
                    ids: self.files.get(file).cloned().unwrap_or_default(),
                },
            );
        }
        for node in self.nodes.values() {
            let mut s = store::StoredItem::of(&node.item);
            s.from_source = node.from_source;
            s.from_listing = node.from_listing;
            s.records = node.records.clone();
            s.cases = node.cases.clone();
            if node.status.failing() {
                s.message = node.message.clone();
            }
            out.nodes.push(s);
        }
        store::retain(&mut out, days, store::now_secs());
        out
    }

    fn insert(&mut self, item: TestItem, listing: bool) {
        if let Some(node) = self.nodes.get_mut(&item.id) {
            // A listing knows less about places than the source does.
            if !(listing && node.from_source) {
                let mut item = item;
                if item.file.is_none() {
                    item.file = node.item.file.take();
                    item.line = node.item.line;
                }
                node.update(item, &self.root);
            }
            if listing {
                node.from_listing = true;
            } else {
                node.from_source = true;
            }
            return;
        }
        if self.nodes.len() >= MAX_TEST_ITEMS {
            self.dropped += 1;
            return;
        }
        let mut node = TestNode::new(item, &self.root);
        node.from_source = !listing;
        node.from_listing = listing;
        self.nodes.insert(node.item.id.clone(), Box::new(node));
    }

    /// Static discovery of `file` found `items`.
    fn replace_file(&mut self, file: &str, items: Vec<TestItem>) {
        let new: BTreeSet<String> = items.iter().map(|i| i.id.clone()).collect();
        for old in self.files.remove(file).unwrap_or_default() {
            // Another file may declare it too (a crate's root suite).
            if new.contains(&old) || self.files.values().any(|ids| ids.contains(&old)) {
                continue;
            }
            if let Some(node) = self.nodes.get_mut(&old) {
                node.from_source = false;
                if !node.from_listing {
                    self.nodes.remove(&old);
                }
            }
        }
        for item in items {
            self.insert(item, false);
        }
        if !new.is_empty() {
            self.files
                .insert(file.to_owned(), new.into_iter().collect());
        }
    }

    /// A listing replaced what earlier listings found.
    fn replace_listing(&mut self, items: Vec<TestItem>) {
        let ids: Vec<String> = self.nodes.keys().cloned().collect();
        for id in ids {
            let node = self.nodes.get_mut(&id).expect("listed above");
            node.from_listing = false;
            if !node.from_source && node.status == TestStatus::Unknown && !node.running {
                self.nodes.remove(&id);
            }
        }
        for item in items {
            self.insert(item, true);
        }
        self.listed = true;
    }

    /// Ids covered by `selection`: the items and everything below them.
    fn covered(&self, selection: &TestSelection) -> BTreeSet<String> {
        match selection {
            TestSelection::All => self
                .nodes
                .values()
                .filter(|n| n.item.kind == TestKind::Test)
                .map(|n| n.item.id.clone())
                .collect(),
            TestSelection::Items(ids) => {
                let wanted: BTreeSet<&str> = ids.iter().map(|r| r.id.as_str()).collect();
                self.nodes
                    .values()
                    .filter(|n| {
                        let mut at = Some(&n.item);
                        let mut depth = 0;
                        while let Some(item) = at {
                            if wanted.contains(item.id.as_str()) {
                                return true;
                            }
                            depth += 1;
                            at = item
                                .parent
                                .as_ref()
                                .filter(|_| depth < 64)
                                .and_then(|p| self.nodes.get(p))
                                .map(|n| &n.item);
                        }
                        false
                    })
                    .map(|n| n.item.id.clone())
                    .collect()
            }
        }
    }
}

/// One listing, run or debug of tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestRun {
    pub id: TestRunId,
    pub project: String,
    pub kind: TestRunKind,
    /// The task that runs it (for a debug, the build).
    pub task: Option<RunId>,
    /// The debug session, once started.
    pub debug_session: Option<u64>,
    /// Who answers for the run (the person; an agent session once agents
    /// may run tests, AG-013).
    pub holder: ide_process::Holder,
    pub state: TestRunState,
    pub passed: usize,
    pub failed: usize,
    pub errored: usize,
    pub skipped: usize,
    /// The revision that was checked out as it began, when version control
    /// knows one.
    pub revision: Option<String>,
    /// Selected tests the tool reported nothing for.
    pub without_result: usize,
    /// Results for ids no discovery knew (added to the tree).
    pub unexpected: usize,
    /// Problems the tool reported (a build error), shown with the task.
    pub problems: usize,
    /// Output that looked like a result but could not be read.
    pub malformed: usize,
    /// Results or listed tests not kept because of the bounds.
    pub dropped: usize,
    pub duration: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestRunState {
    Running,
    Finished,
    Cancelled,
    Failed(String),
}

/// A pending debug: debug `target` with `args` once the build `task` ends.
#[derive(Debug, Clone)]
pub(crate) struct PendingDebug {
    pub(crate) run: TestRunId,
    pub(crate) task: RunId,
    pub(crate) target: String,
    pub(crate) args: Vec<String>,
}

/// Static discovery of every project, on a worker thread.
struct Scan {
    generation: u64,
    cancel: CancelToken,
    results: Receiver<ScanMessage>,
}

enum ScanMessage {
    /// What an earlier session saved, read before the scan.
    Restored(String, Box<store::StoredProject>),
    Scanned(ScanResult),
}

struct ScanResult {
    project: String,
    /// (file, context, items, size and time).
    files: Vec<ScannedFile>,
    truncated: bool,
    /// Files read, and reused unread.
    counts: (usize, usize),
}

/// Test files a scan may reuse: file -> (context, size and time, items).
type Reusable = BTreeMap<String, (String, (u64, u128), Vec<TestItem>)>;

type ScannedFile = (String, String, Vec<TestItem>, Option<(u64, u128)>);

/// What a scan may reuse: test files whose size and time are unchanged
/// keep their items without being read.
enum Previous {
    /// The project's file in the store, read on the worker.
    Disk(PathBuf, u32),
    /// file -> (context, size and time, items).
    Memory(Reusable),
    None,
}

/// The code stamps of one run: when it started and when it ended.
#[derive(Debug)]
struct RunStamp {
    project: String,
    start: Option<Option<u64>>,
    end: Option<Option<u64>>,
}

/// The tests subsystem.
pub(crate) struct TestExplorer {
    projects: BTreeMap<String, ProjectTests>,
    runs: VecDeque<TestRun>,
    next_run: u64,
    pending_debug: Vec<PendingDebug>,
    scan: Option<Scan>,
    generation: u64,
    /// Edited files, as (project, relative path), with the last edit.
    edited: BTreeMap<(String, String), Instant>,
    /// Files whose scan said their test list was cut.
    pub(crate) truncated: bool,
    /// Opt-in continuous testing (P2).
    continuous: Continuous,
    /// The persisted index and history (P4-024): the folder and the
    /// retention in days, set with the projects.
    store_dir: Option<PathBuf>,
    history_days: u32,
    writer: store::Writer,
    stamp_limits: SnapshotLimits,
    stamp_tx: std::sync::mpsc::Sender<(TestRunId, bool, Option<u64>)>,
    stamp_rx: Receiver<(TestRunId, bool, Option<u64>)>,
    run_stamps: BTreeMap<TestRunId, RunStamp>,
    /// Affected tests the person asked for (P4-024).
    affected_job: Option<impact::AffectedJob>,
    affected: Option<AffectedState>,
    /// Tests that run several times (P4E-014).
    repeated: Option<Repeated>,
}

impl std::fmt::Debug for TestExplorer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestExplorer")
            .field("projects", &self.projects.len())
            .field("runs", &self.runs.len())
            .finish_non_exhaustive()
    }
}

impl TestExplorer {
    pub(crate) fn new() -> Self {
        let (stamp_tx, stamp_rx) = std::sync::mpsc::channel();
        Self {
            projects: BTreeMap::new(),
            runs: VecDeque::new(),
            next_run: 1,
            pending_debug: Vec::new(),
            scan: None,
            generation: 0,
            edited: BTreeMap::new(),
            truncated: false,
            continuous: Continuous::default(),
            store_dir: None,
            history_days: 0,
            writer: store::Writer::default(),
            stamp_limits: SnapshotLimits::default(),
            stamp_tx,
            stamp_rx,
            run_stamps: BTreeMap::new(),
            affected_job: None,
            affected: None,
            repeated: None,
        }
    }

    /// Projects were discovered again: keep the trees of projects that
    /// remain, drop the rest, and scan every project's test files.
    pub(crate) fn projects_changed(
        &mut self,
        cx: &mut Cx<'_>,
        projects: Vec<(ProjectDescriptor, Arc<dyn LanguageProvider>)>,
        limits: SnapshotLimits,
        store: Option<(PathBuf, u32)>,
    ) {
        if let Some((dir, days)) = store {
            self.store_dir = Some(dir);
            self.history_days = days;
        }
        self.stamp_limits = limits.clone();
        let ids: BTreeSet<&str> = projects.iter().map(|(p, _)| p.id.as_str()).collect();
        self.projects.retain(|id, _| ids.contains(id.as_str()));
        for (project, _) in &projects {
            self.projects
                .entry(project.id.clone())
                .or_insert_with(|| ProjectTests::new(project));
        }
        if let Some(scan) = self.scan.take() {
            scan.cancel.cancel();
        }
        self.generation += 1;
        cx.mark(Invalidation::Tests);
        if projects.is_empty() {
            return;
        }
        let cancel = CancelToken::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker_cancel = cancel.clone();
        let waker = Arc::clone(cx.waker);
        let projects: Vec<_> = projects
            .into_iter()
            .map(|(p, provider)| {
                let previous = match self.projects.get(&p.id) {
                    Some(t) if t.restored => Previous::Memory(t.reusable()),
                    _ => match &self.store_dir {
                        Some(dir) => {
                            Previous::Disk(store::path_for(dir, &p.id, &p.root), self.history_days)
                        }
                        None => Previous::None,
                    },
                };
                (p, provider, previous)
            })
            .collect();
        let spawned = std::thread::Builder::new()
            .name("test-discovery".into())
            .spawn(move || {
                for (project, provider, previous) in projects {
                    if worker_cancel.check().is_err() {
                        return;
                    }
                    let previous = match previous {
                        Previous::Disk(path, days) => {
                            match store::read(&path, &project.id, &project.root, days) {
                                Some(stored) => {
                                    let reuse = reusable_from(&stored);
                                    let message =
                                        ScanMessage::Restored(project.id.clone(), Box::new(stored));
                                    if tx.send(message).is_err() {
                                        return;
                                    }
                                    waker();
                                    reuse
                                }
                                None => BTreeMap::new(),
                            }
                        }
                        Previous::Memory(m) => m,
                        Previous::None => BTreeMap::new(),
                    };
                    let result = scan_project(
                        &project,
                        provider.as_ref(),
                        &limits,
                        &worker_cancel,
                        &previous,
                    );
                    if tx.send(ScanMessage::Scanned(result)).is_err() {
                        return;
                    }
                    waker();
                }
            });
        match spawned {
            Ok(_) => {
                self.scan = Some(Scan {
                    generation: self.generation,
                    cancel,
                    results: rx,
                })
            }
            Err(err) => log::error!("could not start test discovery: {err}"),
        }
    }

    /// A document of `project` changed at `file` (project-relative):
    /// results there are stale, and the file is scanned again later.
    pub(crate) fn document_edited(&mut self, cx: &mut Cx<'_>, path: &Path) {
        let Some((project, file)) = self.locate(path) else {
            return;
        };
        let mut changed = false;
        if let Some(tests) = self.projects.get_mut(&project) {
            for node in tests.nodes.values_mut() {
                if node.item.file.as_deref() == Some(file.as_str())
                    && node.status != TestStatus::Unknown
                    && !node.stale
                {
                    node.stale = true;
                    changed = true;
                }
            }
        }
        self.edited.insert((project, file), cx.now);
        if changed {
            cx.mark(Invalidation::Tests);
        }
    }

    /// The project (innermost root) and project-relative path of `path`.
    fn locate(&self, path: &Path) -> Option<(String, String)> {
        let (id, tests) = self
            .projects
            .iter()
            .filter(|(_, t)| path.starts_with(&t.root))
            .max_by_key(|(_, t)| t.root.components().count())?;
        let relative = path.strip_prefix(&tests.root).ok()?;
        let file = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        Some((id.clone(), file))
    }

    /// Edited files whose typing paused, at most a few per turn.
    pub(crate) fn due_rescans(&mut self, now: Instant) -> Vec<(String, String)> {
        let due: Vec<(String, String)> = self
            .edited
            .iter()
            .filter(|(_, at)| now.saturating_duration_since(**at) >= RESCAN_QUIET)
            .map(|(k, _)| k.clone())
            .take(RESCANS_PER_TURN)
            .collect();
        for key in &due {
            self.edited.remove(key);
        }
        due
    }

    pub(crate) fn has_edits(&self) -> bool {
        !self.edited.is_empty()
    }

    /// The scan of one edited file.
    pub(crate) fn rescanned(
        &mut self,
        cx: &mut Cx<'_>,
        project: &str,
        file: &str,
        items: Vec<TestItem>,
    ) {
        if let Some(tests) = self.projects.get_mut(project) {
            tests.replace_file(file, items);
            // The items may come from unsaved text: the next scan reads
            // the file again instead of reusing them.
            tests.stamps.remove(file);
            cx.mark(Invalidation::Tests);
        }
    }

    /// The context of a test file found by the last scan; `None` for a
    /// file the provider does not list.
    pub(crate) fn context_of(&self, project: &str, file: &str) -> Option<&str> {
        self.projects
            .get(project)?
            .contexts
            .get(file)
            .map(String::as_str)
    }

    pub(crate) fn root_of(&self, project: &str) -> Option<&Path> {
        self.projects.get(project).map(|t| t.root.as_path())
    }

    // ---- runs --------------------------------------------------------------

    /// A run started: its selected tests are running.
    pub(crate) fn started(
        &mut self,
        cx: &mut Cx<'_>,
        project: &str,
        kind: TestRunKind,
        task: Option<RunId>,
    ) -> TestRunId {
        let id = TestRunId(self.next_run);
        self.next_run += 1;
        if let (TestRunKind::Run(selection) | TestRunKind::Coverage(selection), Some(tests)) =
            (&kind, self.projects.get_mut(project))
        {
            for covered in tests.covered(selection) {
                if let Some(node) = tests.nodes.get_mut(&covered) {
                    node.running = true;
                }
            }
            let root = tests.root.clone();
            self.run_stamps.insert(
                id,
                RunStamp {
                    project: project.to_owned(),
                    start: None,
                    end: None,
                },
            );
            while self.run_stamps.len() > MAX_TEST_RUNS {
                self.run_stamps.pop_first();
            }
            self.spawn_stamp(cx, id, false, root);
        }
        self.runs.push_back(TestRun {
            id,
            project: project.to_owned(),
            kind,
            task,
            debug_session: None,
            holder: ide_process::Holder::Person,
            state: TestRunState::Running,
            passed: 0,
            failed: 0,
            errored: 0,
            skipped: 0,
            revision: None,
            without_result: 0,
            unexpected: 0,
            problems: 0,
            malformed: 0,
            dropped: 0,
            duration: None,
        });
        // Forget the oldest finished runs.
        while self.runs.len() > MAX_TEST_RUNS {
            match self
                .runs
                .iter()
                .position(|r| r.state != TestRunState::Running)
            {
                Some(i) => {
                    self.runs.remove(i);
                }
                None => break,
            }
        }
        cx.mark(Invalidation::Tests);
        id
    }

    pub(crate) fn add_pending_debug(&mut self, pending: PendingDebug) {
        self.pending_debug.push(pending);
    }

    /// Runs whose task may have finished.
    pub(crate) fn waiting(&self) -> Vec<(TestRunId, RunId)> {
        self.runs
            .iter()
            .filter(|r| r.state == TestRunState::Running && r.debug_session.is_none())
            .filter_map(|r| r.task.map(|t| (r.id, t)))
            .collect()
    }

    pub(crate) fn take_pending_debug(&mut self, run: TestRunId) -> Option<PendingDebug> {
        let i = self.pending_debug.iter().position(|p| p.run == run)?;
        Some(self.pending_debug.remove(i))
    }

    /// The debug session of a debug run started (or could not).
    pub(crate) fn debug_started(
        &mut self,
        cx: &mut Cx<'_>,
        run: TestRunId,
        result: Result<u64, String>,
    ) {
        if let Some(r) = self.runs.iter_mut().find(|r| r.id == run) {
            match result {
                Ok(session) => {
                    r.debug_session = Some(session);
                    r.state = TestRunState::Finished;
                }
                Err(err) => r.state = TestRunState::Failed(err),
            }
            cx.mark(Invalidation::Tests);
        }
    }

    /// A run's task ended: take its listing or its results.
    pub(crate) fn finished(&mut self, cx: &mut Cx<'_>, run: TestRunId, outcome: FinishedTests) {
        let Some(index) = self.runs.iter().position(|r| r.id == run) else {
            return;
        };
        let state = match &outcome.state {
            RunState::Cancelled => TestRunState::Cancelled,
            RunState::Failed(reason) if outcome.results.is_empty() => {
                TestRunState::Failed(reason.clone())
            }
            _ => TestRunState::Finished,
        };
        let project = self.runs[index].project.clone();
        let kind = self.runs[index].kind.clone();
        let revision = self.runs[index].revision.clone();
        let mut counts = [0usize; 6];
        if let Some(tests) = self.projects.get_mut(&project) {
            match &kind {
                TestRunKind::List => {
                    // A listing that failed lists nothing: keep what was known.
                    if !outcome.discovered.is_empty() || state == TestRunState::Finished {
                        tests.replace_listing(outcome.discovered);
                    }
                }
                TestRunKind::Run(selection) | TestRunKind::Coverage(selection) => {
                    let covered = tests.covered(selection);
                    let mut reported = BTreeSet::new();
                    // The cases that a test had before this run.
                    let mut before: BTreeMap<String, Vec<TestCase>> = BTreeMap::new();
                    for item in outcome.discovered {
                        tests.insert(item, true);
                    }
                    let narrowed = matches!(selection, TestSelection::Items(_));
                    for result in outcome.results {
                        let checked = result.location;
                        let r = result.result;
                        // Runners report the tests a filter left out as
                        // skipped: they were not asked for and keep their
                        // own results.
                        if narrowed
                            && r.outcome == TestOutcome::Skipped
                            && tests.nodes.contains_key(&r.name)
                            && !covered.contains(&r.name)
                        {
                            continue;
                        }
                        if !tests.nodes.contains_key(&r.name) {
                            counts[5] += 1;
                            tests
                                .insert(TestItem::test(r.name.clone(), r.name.clone(), None), true);
                        }
                        let Some(node) = tests.nodes.get_mut(&r.name) else {
                            continue;
                        };
                        let status = TestStatus::of(r.outcome);
                        if !reported.contains(&r.name) && !node.cases.is_empty() {
                            before.insert(r.name.clone(), std::mem::take(&mut node.cases));
                        }
                        if let Some(case) = &r.case {
                            let before = before.get_mut(&r.name);
                            store::take_case(&mut node.cases, before, case, status, &r);
                        }
                        // Several results for one item (parametrised cases):
                        // the worst one stands, and history gains one entry.
                        if reported.contains(&r.name) {
                            if status.rank() <= node.status.rank() {
                                continue;
                            }
                            node.status = status;
                        } else {
                            record(node, status, r.duration, Some(run.0));
                        }
                        if let Some(last) = node.records.last_mut()
                            && last.run == Some(run.0)
                        {
                            last.status = node.status;
                            last.message = (status.failing())
                                .then(|| store::short(r.message.as_ref()))
                                .flatten();
                        }
                        node.message = r.message;
                        node.details = r.details;
                        node.duration = r.duration;
                        node.failure_location = checked;
                        node.failure_line = r.location.as_ref().map(|(_, l)| *l);
                        reported.insert(r.name);
                    }
                    // Counted per test, after several results merged.
                    let ran = (reported.iter())
                        .filter_map(|id| tests.nodes.get(id))
                        .filter(|n| n.status != TestStatus::Skipped)
                        .count();
                    let ran = u32::try_from(ran).unwrap_or(u32::MAX);
                    for id in &reported {
                        if let Some(node) = tests.nodes.get_mut(id) {
                            if let Some(last) = node.records.last_mut()
                                && last.run == Some(run.0)
                            {
                                last.with = Some(ran);
                                last.revision.clone_from(&revision);
                            }
                            store::bound_messages(&mut node.records);
                            // A run that was stopped did not get to all.
                            if state == TestRunState::Cancelled
                                && let Some(rest) = before.remove(id)
                            {
                                node.cases.extend(rest);
                                node.cases.truncate(MAX_CASES);
                            }
                        }
                        if let Some(node) = tests.nodes.get(id) {
                            counts[match node.status {
                                TestStatus::Passed => 0,
                                TestStatus::Failed => 1,
                                TestStatus::Errored => 2,
                                _ => 3,
                            }] += 1;
                        }
                    }
                    // Selected tests the tool said nothing about: unknown.
                    for id in covered.difference(&reported) {
                        if let Some(node) = tests.nodes.get_mut(id)
                            && node.running
                        {
                            counts[4] += 1;
                            record(node, TestStatus::Unknown, None, None);
                            node.message = Some(match &state {
                                TestRunState::Cancelled => "the run was cancelled".into(),
                                _ => "the test tool reported no result for this test".into(),
                            });
                            node.details = None;
                            node.duration = None;
                        }
                    }
                }
                TestRunKind::Debug(_) => {}
            }
        }
        let r = &mut self.runs[index];
        r.state = state;
        [
            r.passed,
            r.failed,
            r.errored,
            r.skipped,
            r.without_result,
            r.unexpected,
        ] = counts;
        r.duration = outcome.duration;
        r.problems = outcome.problems;
        r.malformed = outcome.malformed;
        r.dropped = outcome.dropped;
        cx.mark(Invalidation::Tests);
        // The code as the run ended: results keep a stamp only if it is
        // the one it started with.
        if self.run_stamps.contains_key(&run)
            && let Some(root) = self.projects.get(&project).map(|t| t.root.clone())
        {
            self.spawn_stamp(cx, run, true, root);
        }
        self.persist(&project);
    }

    /// Stamp the project's code on a worker.
    fn spawn_stamp(&self, cx: &Cx<'_>, run: TestRunId, end: bool, root: PathBuf) {
        let tx = self.stamp_tx.clone();
        let limits = self.stamp_limits.clone();
        let waker = Arc::clone(cx.waker);
        let spawned = std::thread::Builder::new()
            .name("test-code-stamp".into())
            .spawn(move || {
                let stamp = store::code_stamp(&root, &limits, &CancelToken::new());
                if tx.send((run, end, stamp)).is_ok() {
                    waker();
                }
            });
        if let Err(err) = spawned {
            log::warn!("could not stamp the code of a test run: {err}");
        }
    }

    /// Stamps that arrived: once a run has both, its results get the
    /// stamp (when equal) and flaky marks are computed again.
    fn take_stamps(&mut self, cx: &mut Cx<'_>) {
        let mut done = Vec::new();
        while let Ok((run, end, stamp)) = self.stamp_rx.try_recv() {
            let Some(s) = self.run_stamps.get_mut(&run) else {
                continue;
            };
            if end {
                s.end = Some(stamp);
            } else {
                s.start = Some(stamp);
            }
            if let (Some(a), Some(b)) = (s.start, s.end) {
                done.push((run, if a == b { a } else { None }));
            }
        }
        let mut changed = BTreeSet::new();
        for (run, code) in done {
            let Some(s) = self.run_stamps.remove(&run) else {
                continue;
            };
            let Some(tests) = self.projects.get_mut(&s.project) else {
                continue;
            };
            for node in tests.nodes.values_mut() {
                let mut touched = false;
                for r in node.records.iter_mut().filter(|r| r.run == Some(run.0)) {
                    r.code = code;
                    touched = true;
                }
                if touched {
                    node.flaky = flaky_of(&node.records);
                }
            }
            changed.insert(s.project);
        }
        for project in changed {
            cx.mark(Invalidation::Tests);
            self.persist(&project);
        }
    }

    /// Save a project's index and history (on the writer thread).
    fn persist(&mut self, project: &str) {
        let (Some(dir), Some(tests)) = (&self.store_dir, self.projects.get(project)) else {
            return;
        };
        let path = store::path_for(dir, project, &tests.root);
        let stored = tests.stored(project, self.history_days);
        self.writer.post(path, stored);
    }

    /// A coverage run of `project` was read: keep its totals.
    pub(crate) fn record_coverage(
        &mut self,
        cx: &mut Cx<'_>,
        project: &str,
        mut record: CoverageRecord,
    ) {
        let Some(tests) = self.projects.get_mut(project) else {
            return;
        };
        record.at = store::now_secs();
        tests.coverage.push(record);
        let cut = tests.coverage.len().saturating_sub(MAX_COVERAGE_RECORDS);
        tests.coverage.drain(..cut);
        cx.mark(Invalidation::Tests);
        self.persist(project);
    }

    /// Forget every recorded result and coverage total, and save that.
    pub(crate) fn clear_history(&mut self, cx: &mut Cx<'_>) {
        let ids: Vec<String> = self.projects.keys().cloned().collect();
        for tests in self.projects.values_mut() {
            tests.coverage.clear();
            for node in tests.nodes.values_mut() {
                node.records.clear();
                node.history.clear();
                node.flaky = None;
                if node.restored {
                    node.status = TestStatus::Unknown;
                    node.message = None;
                    node.duration = None;
                    node.restored = false;
                    node.stale = false;
                }
            }
        }
        for id in ids {
            self.persist(&id);
        }
        cx.mark(Invalidation::Tests);
    }

    /// The scan worker's results.
    fn take_scans(&mut self, cx: &mut Cx<'_>) {
        let Some(scan) = &self.scan else {
            return;
        };
        let mut done = false;
        let mut got = Vec::new();
        loop {
            match scan.results.try_recv() {
                Ok(result) => got.push(result),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        if scan.generation != self.generation {
            // A newer discovery replaced it: late results are dropped.
            return;
        }
        let mut changed_projects = Vec::new();
        for message in got {
            let result = match message {
                ScanMessage::Restored(project, stored) => {
                    if let Some(tests) = self.projects.get_mut(&project)
                        && !tests.restored
                        && !tests.scanned
                        && tests.nodes.is_empty()
                    {
                        tests.restore(*stored);
                        tests.restored = true;
                        cx.mark(Invalidation::Tests);
                    }
                    continue;
                }
                ScanMessage::Scanned(result) => result,
            };
            if let Some(tests) = self.projects.get_mut(&result.project) {
                let found: BTreeSet<String> =
                    result.files.iter().map(|(f, _, _, _)| f.clone()).collect();
                let gone: Vec<String> = tests
                    .files
                    .keys()
                    .filter(|f| !found.contains(*f))
                    .cloned()
                    .collect();
                for file in gone {
                    tests.replace_file(&file, Vec::new());
                }
                tests.contexts.clear();
                tests.stamps.clear();
                for (file, context, items, stamp) in result.files {
                    tests.replace_file(&file, items);
                    if let Some(stamp) = stamp {
                        tests.stamps.insert(file.clone(), stamp);
                    }
                    tests.contexts.insert(file, context);
                }
                tests.scanned = true;
                tests.restored = true;
                tests.scan_counts = result.counts;
                self.truncated |= result.truncated;
                cx.mark(Invalidation::Tests);
                changed_projects.push(result.project);
            }
        }
        for project in changed_projects {
            self.persist(&project);
        }
        if done {
            self.scan = None;
        }
    }

    // ---- reads -------------------------------------------------------------

    pub(crate) fn project_ids(&self) -> impl Iterator<Item = &String> {
        self.projects.keys()
    }

    pub(crate) fn summary(&self, project: &str) -> Option<(usize, usize, bool, bool, &str)> {
        let t = self.projects.get(project)?;
        let tests = t
            .nodes
            .values()
            .filter(|n| n.item.kind == TestKind::Test)
            .count();
        Some((tests, t.dropped, t.scanned, t.listed, t.language.as_str()))
    }

    /// Nodes of `project`, parents before children, in file and line order.
    pub(crate) fn nodes(&self, project: &str) -> Vec<&TestNode> {
        let Some(tests) = self.projects.get(project) else {
            return Vec::new();
        };
        let mut children: BTreeMap<Option<&str>, Vec<&TestNode>> = BTreeMap::new();
        for node in tests.nodes.values() {
            // A parent nobody knows: show the node at the top.
            let parent = node
                .item
                .parent
                .as_deref()
                .filter(|p| tests.nodes.contains_key(*p) && *p != node.item.id);
            children.entry(parent).or_default().push(node);
        }
        for list in children.values_mut() {
            list.sort_by(|a, b| {
                (&a.item.file, a.item.line, &a.item.id).cmp(&(
                    &b.item.file,
                    b.item.line,
                    &b.item.id,
                ))
            });
        }
        let mut out = Vec::with_capacity(tests.nodes.len());
        let mut stack: Vec<&TestNode> = children.get(&None).cloned().unwrap_or_default();
        stack.reverse();
        let mut seen = BTreeSet::new();
        while let Some(node) = stack.pop() {
            if !seen.insert(node.item.id.as_str()) {
                continue;
            }
            out.push(node);
            if let Some(list) = children.get(&Some(node.item.id.as_str())) {
                stack.extend(list.iter().rev());
            }
        }
        out
    }

    /// Every suite and test, with its project.
    pub(crate) fn all_nodes(&self) -> impl Iterator<Item = (&str, &TestNode)> {
        self.projects.iter().flat_map(|(project, tests)| {
            (tests.nodes.values()).map(move |n| (project.as_str(), &**n))
        })
    }

    pub(crate) fn node(&self, project: &str, id: &str) -> Option<&TestNode> {
        self.projects.get(project)?.nodes.get(id).map(|n| &**n)
    }

    pub(crate) fn failing(&self, project: &str) -> Vec<String> {
        self.projects
            .get(project)
            .map(|t| {
                t.nodes
                    .values()
                    .filter(|n| n.item.kind == TestKind::Test && n.status.failing())
                    .map(|n| n.item.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Tests of `selection` whose latest result failed or errored, at most
    /// `limit`, and how many there were.
    pub(crate) fn failing_in(
        &self,
        project: &str,
        selection: &TestSelection,
        limit: usize,
    ) -> (Vec<String>, usize) {
        let Some(tests) = self.projects.get(project) else {
            return (Vec::new(), 0);
        };
        let failing: Vec<String> = tests
            .covered(selection)
            .into_iter()
            .filter(|id| tests.nodes.get(id).is_some_and(|n| n.status.failing()))
            .collect();
        let count = failing.len();
        (failing.into_iter().take(limit).collect(), count)
    }

    /// Who answers for run `id` (the person unless an agent session
    /// started it, AG-013; the person again once handed over).
    pub(crate) fn set_holder(&mut self, id: TestRunId, holder: Holder) {
        if let Some(run) = self.runs.iter_mut().find(|r| r.id == id) {
            run.holder = holder;
        }
    }

    /// The revision that was checked out as run `id` began.
    pub(crate) fn set_revision(&mut self, id: TestRunId, revision: Option<String>) {
        if let Some(run) = self.runs.iter_mut().find(|r| r.id == id) {
            run.revision = revision;
        }
    }

    pub(crate) fn runs(&self) -> &VecDeque<TestRun> {
        &self.runs
    }

    pub(crate) fn run(&self, id: TestRunId) -> Option<&TestRun> {
        self.runs.iter().find(|r| r.id == id)
    }

    /// Nodes declared in `file` (absolute), for gutter marks.
    pub(crate) fn in_file(&self, path: &Path) -> Vec<(&str, &TestNode)> {
        let Some((project, file)) = self.locate(path) else {
            return Vec::new();
        };
        let Some(tests) = self.projects.get(&project) else {
            return Vec::new();
        };
        let ids = tests.files.get(&file).cloned().unwrap_or_default();
        let project = self
            .projects
            .get_key_value(&project)
            .map(|(k, _)| k.as_str())
            .unwrap_or_default();
        ids.iter()
            .filter_map(|id| tests.nodes.get(id))
            .map(|n| (project, &**n))
            .collect()
    }
}

fn record(node: &mut TestNode, status: TestStatus, duration: Option<Duration>, run: Option<u64>) {
    // The first result has no earlier one to remember.
    if !(node.history.is_empty() && node.status == TestStatus::Unknown && node.message.is_none()) {
        node.history.push(node.status);
    }
    while node.history.len() > MAX_TEST_HISTORY {
        node.history.remove(0);
    }
    node.status = status;
    node.running = false;
    node.stale = false;
    node.restored = false;
    // A result the tool reported is recorded; "no result" is not one.
    if status != TestStatus::Unknown {
        node.records.push(TestRecord {
            status,
            duration_ms: duration.map(|d| d.as_millis().min(u128::from(u64::MAX)) as u64),
            at: store::now_secs(),
            code: None,
            revision: None,
            with: None,
            message: None,
            run,
        });
        let cut = node.records.len().saturating_sub(MAX_RECORDS);
        node.records.drain(..cut);
        node.flaky = flaky_of(&node.records);
    }
}

/// Static discovery of one project, on the worker.
fn scan_project(
    project: &ProjectDescriptor,
    provider: &dyn LanguageProvider,
    limits: &SnapshotLimits,
    cancel: &CancelToken,
    previous: &Reusable,
) -> ScanResult {
    let mut out = ScanResult {
        project: project.id.clone(),
        files: Vec::new(),
        truncated: false,
        counts: (0, 0),
    };
    let Ok(snapshot) = WorkspaceSnapshot::scan(&project.root, limits, cancel) else {
        return out;
    };
    out.truncated = snapshot.truncated;
    let files = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        provider.test_files(project, &snapshot)
    }))
    .unwrap_or_default();
    if files.len() > MAX_TEST_FILES {
        out.truncated = true;
    }
    for file in files.into_iter().take(MAX_TEST_FILES) {
        if cancel.check().is_err() {
            break;
        }
        let ide_languages::testing::TestFile {
            path: file,
            context,
        } = file;
        let context = ide_languages::testing::bounded(&context);
        let path = snapshot.absolute(&file);
        let stamp = store::file_stamp(&path);
        // Unchanged since the last scan (size, time, context): reuse.
        if let (Some(stamp), Some((was_context, was, items))) = (stamp, previous.get(&file))
            && *was == stamp
            && stamp.1 != 0
            && *was_context == context
        {
            out.files.push((file, context, items.clone(), Some(stamp)));
            out.counts.1 += 1;
            continue;
        }
        let Some(text) = read_source(&path) else {
            continue;
        };
        let items = discover(provider, project, &file, &context, &text);
        out.counts.0 += 1;
        // Kept even when empty: an edit may add the first test.
        out.files.push((file, context, items, stamp));
    }
    out
}

/// What a stored project lets a scan reuse.
fn reusable_from(stored: &store::StoredProject) -> Reusable {
    let by_id: BTreeMap<&str, &store::StoredItem> =
        stored.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    stored
        .files
        .iter()
        .map(|(file, f)| {
            let items = f
                .ids
                .iter()
                .filter_map(|id| by_id.get(id.as_str()))
                .filter(|n| n.from_source)
                .map(|n| n.item())
                .collect();
            (
                file.clone(),
                (f.context.clone(), (f.len, f.modified), items),
            )
        })
        .collect()
}

/// A provider's static discovery of one file's text, bounded.
pub(crate) fn discover(
    provider: &dyn LanguageProvider,
    project: &ProjectDescriptor,
    file: &str,
    context: &str,
    text: &str,
) -> Vec<TestItem> {
    if text.len() > MAX_TEST_SOURCE {
        return Vec::new();
    }
    let source = TestSource {
        path: file,
        text,
        context,
    };
    let mut items = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        provider.discover_tests(project, &source)
    }))
    .unwrap_or_default();
    items.truncate(MAX_TEST_ITEMS);
    for item in &mut items {
        item.id = ide_languages::testing::bounded(&item.id);
        item.label = ide_languages::testing::bounded(&item.label);
        // A file the item names must be the scanned one.
        if item.file.as_deref().is_some_and(|f| f != file) {
            item.file = Some(file.to_owned());
        }
    }
    items
}

impl Subsystem for TestExplorer {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        self.take_scans(cx);
        if !self.run_stamps.is_empty() {
            self.take_stamps(cx);
        }
        if let Some(job) = &self.affected_job {
            match job.result.try_recv() {
                Ok(result) => {
                    self.affected = Some(AffectedState::Ready(Arc::new(result)));
                    self.affected_job = None;
                    cx.mark(Invalidation::Tests);
                }
                Err(TryRecvError::Disconnected) => {
                    self.affected = Some(AffectedState::Failed(
                        "the affected tests could not be found".into(),
                    ));
                    self.affected_job = None;
                    cx.mark(Invalidation::Tests);
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((job, _, _)) = &self.continuous.job {
            match job.result.try_recv() {
                Ok(result) => {
                    let (_, project, refs) = self.continuous.job.take().expect("checked");
                    self.continuous.ready = Some((project, refs, result));
                    cx.mark(Invalidation::Tests);
                }
                Err(TryRecvError::Disconnected) => {
                    self.continuous.job = None;
                    self.continuous.blocked = Some("the affected tests could not be found".into());
                    cx.mark(Invalidation::Tests);
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        let roots = cx.root_paths();
        let before = self.projects.len();
        self.projects
            .retain(|_, t| roots.iter().any(|r| t.root.starts_with(r)));
        if self.projects.len() != before {
            cx.mark(Invalidation::Tests);
        }
    }

    fn shutdown(&mut self) {
        if let Some(scan) = self.scan.take() {
            scan.cancel.cancel();
        }
        self.affected_job = None;
        self.continuous.job = None;
        self.writer.close();
    }
}

/// The request a run kind sends to the provider.
pub(crate) fn request_of(kind: &TestRunKind) -> Option<TestRequest> {
    match kind {
        TestRunKind::List => Some(TestRequest::List),
        TestRunKind::Run(selection) => Some(TestRequest::Run(selection.clone())),
        TestRunKind::Debug(_) | TestRunKind::Coverage(_) => None,
    }
}

// ---- the Ide surface -----------------------------------------------------------------

/// A project with a tests provider, as the Tests view lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestProject {
    pub id: String,
    pub language: String,
    pub root: PathBuf,
    /// Tests (not suites) known.
    pub tests: usize,
    /// Items not kept because of the per-project bound.
    pub dropped: usize,
    /// Static discovery finished once.
    pub scanned: bool,
    /// A listing finished once.
    pub listed: bool,
    /// Test files the last static scan read, and those it reused from
    /// the saved index because their size and time had not changed.
    pub files_read: usize,
    pub files_reused: usize,
    /// The tree was restored from the saved index and the first scan of
    /// this session has not finished yet.
    pub restored: bool,
}

/// A gutter mark: a test or suite declared on `line` (zero-based).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestMark {
    pub line: u32,
    pub project: String,
    pub id: String,
    pub kind: TestKind,
    pub status: TestStatus,
    pub running: bool,
    pub stale: bool,
}

/// A filter for the Tests view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TestFilter {
    /// Case-insensitive text in the label or id.
    pub text: String,
    /// Only tests with this status.
    pub status: Option<TestStatus>,
}

impl crate::Ide {
    /// Whether a project has a tests provider (asked for each picture).
    pub fn has_test_projects(&self) -> bool {
        self.test_explorer.project_ids().next().is_some()
    }

    /// Projects with a tests provider, in id order. Counts every test.
    pub fn test_projects(&self) -> Vec<TestProject> {
        self.test_explorer
            .project_ids()
            .filter_map(|id| {
                let (tests, dropped, scanned, listed, language) = self.test_explorer.summary(id)?;
                let t = self.test_explorer.projects.get(id)?;
                Some(TestProject {
                    files_read: t.scan_counts.0,
                    files_reused: t.scan_counts.1,
                    restored: t.restored && !t.scanned,
                    id: id.clone(),
                    language: language.to_owned(),
                    root: self.test_explorer.root_of(id)?.to_path_buf(),
                    tests,
                    dropped,
                    scanned,
                    listed,
                })
            })
            .collect()
    }

    /// A project's suites and tests, parents before children.
    pub fn test_nodes(&self, project: &str) -> Vec<TestNode> {
        self.test_explorer
            .nodes(project)
            .into_iter()
            .cloned()
            .collect()
    }

    pub fn test_node(&self, project: &str, id: &str) -> Option<TestNode> {
        self.test_explorer.node(project, id).cloned()
    }

    /// Tests of every project matching `filter`, as (project, node).
    pub fn find_tests(&self, filter: &TestFilter) -> Vec<(String, TestNode)> {
        let text = filter.text.to_lowercase();
        let mut out = Vec::new();
        for project in self.test_explorer.project_ids() {
            for node in self.test_explorer.nodes(project) {
                if node.item.kind != TestKind::Test {
                    continue;
                }
                if filter.status.is_some_and(|s| s != node.status) {
                    continue;
                }
                if !text.is_empty()
                    && !node.item.label.to_lowercase().contains(&text)
                    && !node.item.id.to_lowercase().contains(&text)
                {
                    continue;
                }
                out.push((project.clone(), node.clone()));
            }
        }
        out
    }

    /// Test listings, runs and debugs, oldest first.
    /// Coverage totals of `project`'s earlier coverage runs, oldest first
    /// (P4-024), kept for `tests.history_days`.
    pub fn test_coverage_history(&self, project: &str) -> Vec<CoverageRecord> {
        self.test_explorer
            .projects
            .get(project)
            .map(|t| t.coverage.clone())
            .unwrap_or_default()
    }

    /// Forget every recorded test result and coverage total (the
    /// discovered tests stay), here and in the saved history.
    pub fn clear_test_history(&mut self) {
        let crate::session::Parts {
            mut cx,
            test_explorer,
            ..
        } = self.parts(Instant::now());
        test_explorer.clear_history(&mut cx);
    }

    /// Keep test results and coverage totals for `days` (`0`: none);
    /// what is saved already is cut at the next save.
    pub(crate) fn set_test_history_days(&mut self, days: u32) {
        self.test_explorer.history_days = days.min(MAX_HISTORY_DAYS);
        let ids: Vec<String> = self.test_explorer.projects.keys().cloned().collect();
        for id in ids {
            self.test_explorer.persist(&id);
        }
    }

    /// Saved test history files written this session, and the last write
    /// error, if the latest write failed.
    pub fn test_history_writes(&self) -> (u64, Option<String>) {
        self.test_explorer.writer.status()
    }

    /// Wait until the test history posted so far is written (bounded by
    /// the writes; for tests and shutdown).
    pub fn flush_test_history(&self) {
        self.test_explorer.writer.flush();
    }

    pub fn test_runs(&self) -> Vec<TestRun> {
        self.test_explorer.runs().iter().cloned().collect()
    }

    pub fn test_run(&self, id: TestRunId) -> Option<TestRun> {
        self.test_explorer.run(id).cloned()
    }

    /// Ask the test tool for `project`'s tests. Runs workspace code, so it
    /// needs workspace execution trust.
    pub fn list_tests(&mut self, project: &str) -> Result<TestRunId, String> {
        self.start_test_task(project, TestRunKind::List, Holder::Person)
    }

    /// Run `selection` of `project`'s tests.
    pub fn run_tests(
        &mut self,
        project: &str,
        selection: TestSelection,
    ) -> Result<TestRunId, String> {
        if let TestSelection::Items(ids) = &selection
            && ids.is_empty()
        {
            return Err("no tests are selected".into());
        }
        self.start_test_task(project, TestRunKind::Run(selection), Holder::Person)
    }

    /// Run `selection` of `project`'s tests for `holder` (an agent
    /// session's run, AG-013): its process tree and the run answer to it.
    pub(crate) fn run_tests_held(
        &mut self,
        project: &str,
        selection: TestSelection,
        holder: Holder,
    ) -> Result<TestRunId, String> {
        if let TestSelection::Items(ids) = &selection
            && ids.is_empty()
        {
            return Err("no tests are selected".into());
        }
        self.start_test_task(project, TestRunKind::Run(selection), holder)
    }

    /// Run the tests of `project` whose latest result failed or errored.
    pub fn rerun_failed_tests(&mut self, project: &str) -> Result<TestRunId, String> {
        let failing = self.test_explorer.failing(project);
        if failing.is_empty() {
            return Err("no test failed in the latest results".into());
        }
        self.run_tests(
            project,
            TestSelection::Items(
                failing
                    .into_iter()
                    .map(ide_languages::testing::TestRef::test)
                    .collect(),
            ),
        )
    }

    /// The revision that version control last read for `project`'s folder.
    pub(crate) fn revision_of(&self, project: &str) -> Option<String> {
        let root = self.project(project)?.root.clone();
        self.vcs_owner(&root)?.head
    }

    fn start_test_task(
        &mut self,
        project: &str,
        kind: TestRunKind,
        holder: Holder,
    ) -> Result<TestRunId, String> {
        let request = request_of(&kind).ok_or("not a test task")?;
        let label = match &kind {
            TestRunKind::List => format!("List tests: {}", crate::roots::local_project_id(project)),
            TestRunKind::Run(TestSelection::All) => {
                format!("Test: {}", crate::roots::local_project_id(project))
            }
            TestRunKind::Run(TestSelection::Items(ids)) if ids.len() == 1 => {
                format!("Test: {}", ids[0].id)
            }
            TestRunKind::Run(TestSelection::Items(ids)) => format!("Test: {} selected", ids.len()),
            TestRunKind::Debug(_) | TestRunKind::Coverage(_) => {
                unreachable!("request_of refused it")
            }
        };
        let task = self.run_tests_task(project, label, request, holder)?;
        let now = Instant::now();
        let revision = self.revision_of(project);
        let crate::session::Parts {
            mut cx,
            test_explorer,
            ..
        } = self.parts(now);
        let id = test_explorer.started(&mut cx, project, kind, Some(task));
        test_explorer.set_holder(id, holder);
        test_explorer.set_revision(id, revision);
        Ok(id)
    }

    /// Cancel a test run: its task (or, for a debug, its build) stops.
    pub fn cancel_test_run(&mut self, id: TestRunId) {
        if let Some(task) = self.test_explorer.run(id).and_then(|r| r.task) {
            self.cancel_task(task);
        }
    }

    /// Debug `selection` of `project`'s tests: the provider says how (a
    /// program, an interpreter module, or a build then a test executable).
    /// Needs workspace execution trust.
    pub fn debug_tests(
        &mut self,
        project: &str,
        selection: TestSelection,
    ) -> Result<TestRunId, String> {
        self.authorize(crate::trust::Permission::WorkspaceExecution)?;
        let provider = self
            .tests_provider_of(project)
            .ok_or("this project has no tests provider")?;
        let descriptor = self
            .project(project)
            .cloned()
            .ok_or("the project is not discovered")?;
        let how = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            provider.debug_tests(&descriptor, &selection)
        }))
        .map_err(|_| "the tests provider panicked".to_string())?
        .map_err(|e| e.to_string())?;
        let kind = TestRunKind::Debug(selection);
        match how {
            ide_languages::testing::TestDebug::Program { program, args } => {
                let program = crate::workspace::canonicalize(&program)
                    .ok()
                    .filter(|p| self.owner_root(p).is_some())
                    .ok_or("the test program is not in the workspace")?;
                let session = self.debug_program_with(project, &program, args)?;
                let run = self.test_run_started(project, kind, None);
                self.test_debug_started(run, Ok(session));
                Ok(run)
            }
            ide_languages::testing::TestDebug::Module { module, args } => {
                let session = self.debug_module(&descriptor, &module, args)?;
                let run = self.test_run_started(project, kind, None);
                self.test_debug_started(run, Ok(session));
                Ok(run)
            }
            ide_languages::testing::TestDebug::AfterBuild { task, target, args } => {
                let config = crate::tasks::TaskConfig {
                    id: crate::tasks::TaskId(format!("tests-build:{project}")),
                    label: format!("Build tests: {}", crate::roots::local_project_id(project)),
                    action: ide_languages::provider::TaskAction::Build,
                    project: Some(project.to_owned()),
                    target: None,
                    command: crate::tasks::TaskCommand::Provider {
                        provider: self
                            .tasks_provider_id_of(project)
                            .ok_or("this project has no tasks provider")?,
                        project: project.to_owned(),
                        task,
                    },
                    extra_args: Vec::new(),
                    cwd: None,
                    env: Vec::new(),
                    configuration: None,
                    terminal: false,
                    problems: None,
                };
                let build = self.run_task_config(config)?;
                let run = self.test_run_started(project, kind, Some(build));
                self.test_explorer.add_pending_debug(PendingDebug {
                    run,
                    task: build,
                    target,
                    args,
                });
                Ok(run)
            }
        }
    }

    fn test_run_started(
        &mut self,
        project: &str,
        kind: TestRunKind,
        task: Option<RunId>,
    ) -> TestRunId {
        let crate::session::Parts {
            mut cx,
            test_explorer,
            ..
        } = self.parts(Instant::now());
        test_explorer.started(&mut cx, project, kind, task)
    }

    fn test_debug_started(&mut self, run: TestRunId, result: Result<u64, String>) {
        let crate::session::Parts {
            mut cx,
            test_explorer,
            ..
        } = self.parts(Instant::now());
        test_explorer.debug_started(&mut cx, run, result);
    }

    /// Debug an interpreter module (`-m pytest …`) of `project`.
    fn debug_module(
        &mut self,
        project: &ProjectDescriptor,
        module: &str,
        args: Vec<String>,
    ) -> Result<u64, String> {
        let id = self
            .debug_provider_of(&project.id)
            .ok_or_else(|| format!("no debug provider for {}", project.language))?;
        let provider = self
            .providers
            .get(&id)
            .cloned()
            .ok_or_else(|| format!("no debug provider for {}", project.language))?;
        let mut options = crate::debug_requests::LaunchOptions::default();
        self.add_project_env_to_launch(Some(&project.id), &mut options)?;
        let launched = crate::debug::Launched::from(&options);
        let config = ide_languages::provider::DebugConfig {
            toolchain: self.launch_toolchain(project)?,
            tools: self.resolved_tools(&project.language, Some(project)),
            name: module.to_owned(),
            project: Some(project.id.clone()),
            request: ide_languages::provider::DebugRequest::Launch {
                program: project.root.clone(),
                args: args.clone(),
            },
            env: options.env,
            cwd: Some(project.root.clone()),
            adapter: None,
        };
        let mut plan = provider
            .debug_module_plan(&config, module, &args)
            .map_err(|e| e.to_string())?;
        self.approve_declared_plan(&id, &mut plan)?;
        self.start_debugging_masked(
            plan,
            module,
            launched,
            Some(&project.id),
            ide_process::Holder::Person,
        )
    }

    /// Gutter marks for the tests declared in `doc`.
    pub fn test_marks(&self, doc: crate::documents::DocumentId) -> Vec<TestMark> {
        let Some(document) = self.documents.get(&doc) else {
            return Vec::new();
        };
        self.test_explorer
            .in_file(&document.path)
            .into_iter()
            .filter_map(|(project, node)| {
                Some(TestMark {
                    line: node.item.line?.checked_sub(1)?,
                    project: project.to_owned(),
                    id: node.item.id.clone(),
                    kind: node.item.kind,
                    status: node.status,
                    running: node.running,
                    stale: node.stale,
                })
            })
            .collect()
    }

    /// Projects with a tests provider changed: rebuild the trees and scan.
    pub(crate) fn tests_projects_changed(&mut self) {
        // Only a finished discovery replaces the trees: while one runs the
        // previous projects (and their results) stay.
        let crate::ProjectsState::Ready(report) = self.projects() else {
            return;
        };
        let projects: Vec<(ProjectDescriptor, Arc<dyn LanguageProvider>)> = report
            .projects
            .clone()
            .into_iter()
            .filter_map(|p| {
                let provider = self.tests_provider_for(&p)?;
                Some((p, provider))
            })
            .collect();
        // Test sources sit deeper than project manifests (Java packages,
        // build modules): the same entry bound, a deeper folder bound.
        let mut limits = self.snapshot_limits.clone();
        limits.max_depth = limits.max_depth.max(TEST_SCAN_DEPTH);
        let dir = self.config_paths().cache_base().join("tests");
        let days = self.settings.tests.history_days;
        let crate::session::Parts {
            mut cx,
            test_explorer,
            ..
        } = self.parts(Instant::now());
        test_explorer.projects_changed(&mut cx, projects, limits, Some((dir, days)));
    }

    /// A document changed: results in it are stale and it is scanned again
    /// once typing pauses.
    pub(crate) fn tests_document_edited(&mut self, path: &Path) {
        let crate::session::Parts {
            mut cx,
            test_explorer,
            ..
        } = self.parts(Instant::now());
        test_explorer.document_edited(&mut cx, path);
    }

    /// Owner turn: scan edited files again and take finished test tasks.
    pub(crate) fn tests_tick(&mut self, now: Instant) {
        if self.test_explorer.has_edits() {
            for (project, file) in self.test_explorer.due_rescans(now) {
                let Some(root) = self.test_explorer.root_of(&project).map(Path::to_path_buf) else {
                    continue;
                };
                // Only files the provider lists hold tests.
                let Some(context) = self
                    .test_explorer
                    .context_of(&project, &file)
                    .map(str::to_owned)
                else {
                    continue;
                };
                let path = root.join(&file);
                let open = self
                    .documents
                    .values()
                    .find(|d| d.path == path)
                    .map(|d| d.text.slice_to_string(0..d.text.len_chars()));
                let text = match open {
                    Some(text) => text,
                    None => read_source(&path).unwrap_or_default(),
                };
                let (Some(provider), Some(descriptor)) = (
                    self.tests_provider_of(&project),
                    self.project(&project).cloned(),
                ) else {
                    continue;
                };
                let items = discover(provider.as_ref(), &descriptor, &file, &context, &text);
                let crate::session::Parts {
                    mut cx,
                    test_explorer,
                    ..
                } = self.parts(now);
                test_explorer.rescanned(&mut cx, &project, &file, items);
            }
        }
        self.continuous_tick(now);
        for (run, task) in self.test_explorer.waiting() {
            let Some(outcome) = self.tasks.finished_tests(task) else {
                continue;
            };
            if let Some(pending) = self.test_explorer.take_pending_debug(run) {
                let result = match &outcome.state {
                    RunState::Exited { success: true, .. } => self.debug_artifact_options(
                        pending.task,
                        &pending.target,
                        crate::debug_requests::LaunchOptions {
                            args: pending.args,
                            ..Default::default()
                        },
                    ),
                    RunState::Cancelled => Err("the build was cancelled".into()),
                    other => Err(format!("the build did not succeed: {}", other.label())),
                };
                self.test_debug_started(run, result);
                continue;
            }
            let crate::session::Parts {
                mut cx,
                test_explorer,
                ..
            } = self.parts(now);
            test_explorer.finished(&mut cx, run, outcome);
        }
        self.repeat_tick();
    }
}

/// A test file's text: never through a link, never a huge file.
fn read_source(path: &std::path::Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_TEST_SOURCE as u64 {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

// ---- continuous testing (Phase 3 027, P2) ----------------------------------------------

/// Folder levels below a project root that static test discovery lists
/// (the workspace snapshot's entry bound still applies).
pub const TEST_SCAN_DEPTH: usize = 12;

/// How long files must stay unchanged before a continuous run starts.
pub const CONTINUOUS_QUIET: Duration = Duration::from_millis(1_500);
/// Changed files remembered per project; more mean "everything changed".
pub const MAX_CONTINUOUS_FILES: usize = 256;

/// `[tests]` settings.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TestSettings {
    /// Run the affected tests after files change (P2, experimental). Off
    /// unless the user turns it on: nothing runs in the background by
    /// default.
    pub continuous: bool,
    /// What a continuous run runs after a source file changes: the
    /// affected tests (default) or all of the project's tests.
    pub continuous_selection: ContinuousSelection,
    /// Days test results and coverage totals are kept (P4-024); `0`
    /// keeps none.
    pub history_days: u32,
}

impl Default for TestSettings {
    fn default() -> Self {
        Self {
            continuous: false,
            continuous_selection: ContinuousSelection::Affected,
            history_days: DEFAULT_HISTORY_DAYS,
        }
    }
}

/// The default of `tests.history_days`.
pub const DEFAULT_HISTORY_DAYS: u32 = 30;
/// The largest `tests.history_days`.
pub const MAX_HISTORY_DAYS: u32 = 3_650;

/// What continuous testing runs after a source (not test) file changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContinuousSelection {
    /// The tests [`crate::Ide::affected_tests`] suggests (never complete).
    #[default]
    Affected,
    /// Every test of the project.
    All,
}

/// What continuous testing is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContinuousState {
    /// Turned off in the settings.
    Off,
    Paused,
    /// On, nothing changed.
    Idle,
    /// Files changed; a run starts once they stay unchanged for
    /// [`CONTINUOUS_QUIET`].
    Waiting {
        projects: usize,
    },
    Running {
        run: TestRunId,
        project: String,
    },
    /// On, but cannot run here.
    Blocked(String),
}

/// Continuous testing as the status bar shows it (P2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContinuousStatus {
    pub state: ContinuousState,
    /// Continuous runs started this session.
    pub runs: u64,
    /// Continuous runs cancelled because files changed again.
    pub cancelled: u64,
    /// What the last continuous run ran ("3 affected tests", "all tests").
    pub last_selection: Option<String>,
}

/// Changes of one project since its last continuous run.
#[derive(Debug, Default, Clone)]
struct Changed {
    /// Test files (by the provider's list), project-relative.
    test_files: BTreeSet<String>,
    /// A file that is not a test file changed (or too many changed): run
    /// every test of the project.
    everything: bool,
    /// Files that are not test files, for the affected tests (P4-024).
    sources: BTreeSet<PathBuf>,
}

#[derive(Debug, Default)]
struct Continuous {
    paused: bool,
    changed: BTreeMap<String, Changed>,
    last_change: Option<Instant>,
    running: Option<(TestRunId, String)>,
    /// A newer change cancelled the running run; wait for it to end.
    cancelling: bool,
    blocked: Option<String>,
    runs: u64,
    cancelled: u64,
    /// Finding the affected tests of a project's changes: the job, the
    /// project and the tests of its changed test files.
    job: Option<(
        impact::AffectedJob,
        String,
        Vec<ide_languages::testing::TestRef>,
    )>,
    ready: Option<(String, Vec<ide_languages::testing::TestRef>, AffectedTests)>,
    /// What the last continuous run ran, for the status bar.
    last_selection: Option<String>,
}

impl TestExplorer {
    /// A file of a project with tests changed on disk.
    fn continuous_changed(&mut self, path: &Path, now: Instant) -> bool {
        let Some((project, file)) = self.locate(path) else {
            return false;
        };
        let test_file = self.context_of(&project, &file).is_some();
        let changed = self.continuous.changed.entry(project).or_default();
        if test_file && changed.test_files.len() < MAX_CONTINUOUS_FILES {
            changed.test_files.insert(file);
        } else if !test_file && changed.sources.len() < MAX_CONTINUOUS_FILES {
            changed.sources.insert(path.to_path_buf());
        } else {
            changed.everything = true;
        }
        self.continuous.last_change = Some(now);
        true
    }

    /// The suites and tests declared in `file` that are not inside another
    /// one in the same file.
    fn tops_in(&self, project: &str, file: &str) -> Vec<ide_languages::testing::TestRef> {
        let Some(tests) = self.projects.get(project) else {
            return Vec::new();
        };
        let ids = tests.files.get(file).cloned().unwrap_or_default();
        ids.iter()
            .filter_map(|id| tests.nodes.get(id))
            .filter(|n| n.item.parent.as_ref().is_none_or(|p| !ids.contains(p)))
            .map(|n| ide_languages::testing::TestRef {
                id: n.item.id.clone(),
                kind: n.item.kind,
            })
            .collect()
    }
}

impl crate::Ide {
    /// Continuous testing's state (P2).
    pub fn continuous_tests(&self) -> ContinuousStatus {
        let c = &self.test_explorer.continuous;
        let state = if !self.settings.tests.continuous {
            ContinuousState::Off
        } else if c.paused {
            ContinuousState::Paused
        } else if let Some((run, project)) = &c.running {
            ContinuousState::Running {
                run: *run,
                project: project.clone(),
            }
        } else if c.job.is_some() {
            ContinuousState::Waiting {
                projects: c.changed.len() + 1,
            }
        } else if let Some(reason) = &c.blocked {
            ContinuousState::Blocked(reason.clone())
        } else if !c.changed.is_empty() {
            ContinuousState::Waiting {
                projects: c.changed.len(),
            }
        } else {
            ContinuousState::Idle
        };
        ContinuousStatus {
            state,
            runs: c.runs,
            cancelled: c.cancelled,
            last_selection: c.last_selection.clone(),
        }
    }

    /// Turn continuous testing on or off (saved in the settings). Turning
    /// it off cancels a continuous run and forgets pending changes.
    pub fn set_continuous_tests(&mut self, enabled: bool) {
        if self.settings.tests.continuous != enabled {
            self.settings.tests.continuous = enabled;
            self.persist_settings();
        }
        if !enabled {
            self.stop_continuous();
        }
        self.mark(Invalidation::Tests);
    }

    /// Pause or resume continuous testing for this session. Pausing
    /// cancels a continuous run and forgets pending changes.
    pub fn set_continuous_tests_paused(&mut self, paused: bool) {
        self.test_explorer.continuous.paused = paused;
        if paused {
            self.stop_continuous();
        }
        self.mark(Invalidation::Tests);
    }

    fn stop_continuous(&mut self) {
        let c = &mut self.test_explorer.continuous;
        c.changed.clear();
        c.last_change = None;
        c.blocked = None;
        c.job = None;
        c.ready = None;
        if let Some((run, _)) = c.running.take() {
            self.cancel_test_run(run);
        }
    }

    /// Files changed on disk (saved, or changed by another program).
    pub(crate) fn continuous_paths_changed(&mut self, paths: &[PathBuf]) {
        if !self.settings.tests.continuous || self.test_explorer.continuous.paused {
            return;
        }
        let now = Instant::now();
        let mut any = false;
        for path in paths {
            // Hidden files (an editor's temporary save, tool state) and
            // ignored ones are not the project's code.
            let hidden = path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if hidden || self.exclusions.status(path, false).ignored() {
                continue;
            }
            any |= self.test_explorer.continuous_changed(path, now);
        }
        if any {
            self.mark(Invalidation::Tests);
        }
    }

    /// Owner turn: start, cancel or finish continuous runs.
    pub(crate) fn continuous_tick(&mut self, now: Instant) {
        if !self.settings.tests.continuous || self.test_explorer.continuous.paused {
            return;
        }
        // A continuous run that ended frees the slot.
        if let Some((run, _)) = &self.test_explorer.continuous.running
            && self
                .test_explorer
                .run(*run)
                .is_none_or(|r| r.state != TestRunState::Running)
        {
            self.test_explorer.continuous.running = None;
            self.test_explorer.continuous.cancelling = false;
            self.mark(Invalidation::Tests);
        }
        // Affected tests found for a project's changes: run them.
        if self.test_explorer.continuous.running.is_none()
            && let Some((project, mut refs, affected)) = self.test_explorer.continuous.ready.take()
        {
            let found = affected.selection(&project);
            let count = found.len();
            for r in found {
                if !refs.iter().any(|x| x.id == r.id) {
                    refs.push(r);
                }
            }
            if refs.is_empty() {
                self.test_explorer.continuous.last_selection =
                    Some("no affected tests found".into());
                self.mark(Invalidation::Tests);
            } else {
                let label = format!(
                    "{} affected test{}",
                    count,
                    if count == 1 { "" } else { "s" }
                );
                self.start_continuous(project, TestSelection::Items(refs), label);
            }
        }
        let c = &self.test_explorer.continuous;
        if c.job.is_some() {
            return;
        }
        let Some(last) = c.last_change else {
            return;
        };
        if c.changed.is_empty() || now.saturating_duration_since(last) < CONTINUOUS_QUIET {
            return;
        }
        // Files changed again while a run was going: its results are
        // already outdated. Cancel it and start once it has stopped; one
        // continuous run at a time.
        if let Some((run, _)) = c.running.clone() {
            if !c.cancelling {
                self.test_explorer.continuous.cancelling = true;
                self.test_explorer.continuous.cancelled += 1;
                self.cancel_test_run(run);
            }
            return;
        }
        let Some((project, changed)) = self.test_explorer.continuous.changed.pop_first() else {
            return;
        };
        if self.test_explorer.continuous.changed.is_empty() {
            self.test_explorer.continuous.last_change = None;
        }
        let Some(root) = self.test_explorer.root_of(&project).map(Path::to_path_buf) else {
            return;
        };
        let crate::session::Parts { cx, .. } = self.parts(now);
        if !cx.may_execute_in(&root) {
            self.test_explorer.continuous.blocked =
                Some("the workspace is not trusted to run its tests".into());
            self.test_explorer.continuous.changed.clear();
            self.test_explorer.continuous.last_change = None;
            self.mark(Invalidation::Tests);
            return;
        }
        let refs: Vec<_> = changed
            .test_files
            .iter()
            .flat_map(|f| self.test_explorer.tops_in(&project, f))
            .collect();
        let affected = self.settings.tests.continuous_selection == ContinuousSelection::Affected;
        if !changed.everything && !changed.sources.is_empty() && affected {
            // Source files changed: find the affected tests first (on a
            // worker), then run them with the changed test files' tests.
            let input = self.impact_input(changed.sources.into_iter().collect());
            match impact::AffectedJob::start(input, Arc::clone(&self.waker)) {
                Some(job) => self.test_explorer.continuous.job = Some((job, project, refs)),
                None => {
                    self.test_explorer.continuous.blocked =
                        Some("could not start finding the affected tests".into())
                }
            }
            self.mark(Invalidation::Tests);
            return;
        }
        let (selection, label) =
            if changed.everything || !changed.sources.is_empty() || refs.is_empty() {
                (TestSelection::All, "all tests".to_owned())
            } else {
                let label = format!("tests of {} changed file(s)", changed.test_files.len());
                (TestSelection::Items(refs), label)
            };
        self.start_continuous(project, selection, label);
    }

    fn start_continuous(&mut self, project: String, selection: TestSelection, label: String) {
        match self.run_tests(&project, selection) {
            Ok(run) => {
                let c = &mut self.test_explorer.continuous;
                c.running = Some((run, project));
                c.blocked = None;
                c.runs += 1;
                c.last_selection = Some(label);
            }
            Err(reason) => self.test_explorer.continuous.blocked = Some(reason),
        }
        self.mark(Invalidation::Tests);
    }

    /// What the affected-tests worker needs: every project with tests,
    /// its test files and items, and the projects that depend on it.
    fn impact_input(&self, changes: Vec<PathBuf>) -> impact::ImpactInput {
        let model = self.project_model();
        let index_of: BTreeMap<&str, usize> = model
            .projects
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id(), i))
            .collect();
        let mut projects = Vec::new();
        for (id, tests) in &self.test_explorer.projects {
            let mut dependents = Vec::new();
            if let Some(&start) = index_of.get(id.as_str()) {
                let mut seen = BTreeSet::from([start]);
                let mut queue = std::collections::VecDeque::from([start]);
                while let Some(p) = queue.pop_front() {
                    for d in model.dependents(p) {
                        if seen.insert(d) && seen.len() < 512 {
                            dependents.push(model.projects[d].id().to_owned());
                            queue.push_back(d);
                        }
                    }
                }
            }
            let mut files = BTreeMap::new();
            for (file, ids) in &tests.files {
                let set: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
                let items = ids
                    .iter()
                    .filter_map(|i| tests.nodes.get(i))
                    .map(|n| impact::FileItem {
                        id: n.item.id.clone(),
                        label: n.item.label.clone(),
                        kind: n.item.kind,
                        line: n.item.line,
                        top: n.item.parent.as_deref().is_none_or(|p| !set.contains(p)),
                    })
                    .collect();
                files.insert(file.clone(), items);
            }
            projects.push(impact::ProjectInput {
                id: id.clone(),
                root: tests.root.clone(),
                files,
                dependents,
            });
        }
        let grammars = crate::indexing::declarations::grammar_extensions(self.languages())
            .into_iter()
            .collect();
        let texts = self
            .documents
            .values()
            .filter(|d| d.is_dirty() && changes.contains(&d.path))
            .map(|d| {
                (
                    d.path.clone(),
                    d.text.slice_to_string(0..d.text.len_chars()),
                )
            })
            .collect();
        impact::ImpactInput {
            changes,
            projects,
            grammars,
            texts,
            limits: self.test_explorer.stamp_limits.clone(),
        }
    }

    /// Find the tests likely affected by `changes` (absolute paths), on a
    /// worker; the answer arrives in [`Self::affected_tests`]. Each test
    /// carries the basis it was found on, and the answer is never
    /// complete (see [`ImpactBasis`]).
    pub fn request_affected_tests(&mut self, changes: Vec<PathBuf>) -> Result<(), String> {
        if changes.is_empty() {
            return Err("there are no changed files".into());
        }
        if self.test_explorer.projects.is_empty() {
            return Err("no project with tests is open".into());
        }
        let input = self.impact_input(changes);
        let job = impact::AffectedJob::start(input, Arc::clone(&self.waker))
            .ok_or("could not start finding the affected tests")?;
        self.test_explorer.affected_job = Some(job);
        self.test_explorer.affected = Some(AffectedState::Computing);
        self.mark(Invalidation::Tests);
        Ok(())
    }

    /// Find the tests likely affected by the files version control lists
    /// as changed (staged, unstaged and untracked files).
    pub fn request_affected_tests_for_changes(&mut self) -> Result<(), String> {
        let mut changes = Vec::new();
        for repo in self.vcs_repositories() {
            for (path, _) in self.vcs_changes(&repo.provider, &repo.root) {
                if !path.is_dir() {
                    changes.push(path);
                }
            }
        }
        if changes.is_empty() {
            return Err("version control lists no changed files".into());
        }
        self.request_affected_tests(changes)
    }

    /// The latest affected-tests answer, or that one is being worked out.
    pub fn affected_tests(&self) -> Option<AffectedState> {
        self.test_explorer.affected.clone()
    }

    /// Run the affected tests of the latest answer: one run per project.
    pub fn run_affected_tests(&mut self) -> Result<Vec<TestRunId>, String> {
        let Some(AffectedState::Ready(answer)) = self.affected_tests() else {
            return Err("there is no affected-tests answer to run".into());
        };
        if answer.tests.is_empty() {
            return Err("no affected tests were found".into());
        }
        let mut runs = Vec::new();
        for project in answer.projects() {
            runs.push(self.run_tests(&project, TestSelection::Items(answer.selection(&project)))?);
        }
        Ok(runs)
    }
}
