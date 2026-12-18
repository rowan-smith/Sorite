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

use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};
use crate::tasks::{FinishedTests, RunId, RunState};

/// Results kept per test, newest last.
pub const MAX_TEST_HISTORY: usize = 10;
/// Test runs kept (running ones plus the most recent finished).
pub const MAX_TEST_RUNS: usize = 32;
/// Edited files scanned again per owner turn.
const RESCANS_PER_TURN: usize = 4;
/// How long typing must pause before an edited file is scanned again.
const RESCAN_QUIET: Duration = Duration::from_millis(400);

/// What a test is known to be now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    nodes: BTreeMap<String, TestNode>,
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
        }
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
        self.nodes.insert(node.item.id.clone(), node);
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

/// Listing tests or running them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TestRunKind {
    List,
    Run(TestSelection),
    /// The build before debugging, then the debug session.
    Debug(TestSelection),
    /// A run with the ecosystem's coverage tool (Phase 3 027): results
    /// as [`TestRunKind::Run`]; the coverage itself is in
    /// [`crate::coverage`].
    Coverage(TestSelection),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TestRunId(pub u64);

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
    pub holder: crate::debug::Holder,
    pub state: TestRunState,
    pub passed: usize,
    pub failed: usize,
    pub errored: usize,
    pub skipped: usize,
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
    results: Receiver<ScanResult>,
}

struct ScanResult {
    project: String,
    /// (file, context, items).
    files: Vec<(String, String, Vec<TestItem>)>,
    truncated: bool,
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
        }
    }

    /// Projects were discovered again: keep the trees of projects that
    /// remain, drop the rest, and scan every project's test files.
    pub(crate) fn projects_changed(
        &mut self,
        cx: &mut Cx<'_>,
        projects: Vec<(ProjectDescriptor, Arc<dyn LanguageProvider>)>,
        limits: SnapshotLimits,
    ) {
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
        let spawned = std::thread::Builder::new()
            .name("test-discovery".into())
            .spawn(move || {
                for (project, provider) in projects {
                    if worker_cancel.check().is_err() {
                        return;
                    }
                    let result = scan_project(&project, provider.as_ref(), &limits, &worker_cancel);
                    if tx.send(result).is_err() {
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
        }
        self.runs.push_back(TestRun {
            id,
            project: project.to_owned(),
            kind,
            task,
            debug_session: None,
            holder: crate::debug::Holder::Person,
            state: TestRunState::Running,
            passed: 0,
            failed: 0,
            errored: 0,
            skipped: 0,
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
                        // Several results for one item (parametrised cases):
                        // the worst one stands, and history gains one entry.
                        if reported.contains(&r.name) {
                            if status.rank() <= node.status.rank() {
                                continue;
                            }
                            node.status = status;
                        } else {
                            record(node, status);
                        }
                        node.message = r.message;
                        node.details = r.details;
                        node.duration = r.duration;
                        node.failure_location = checked;
                        node.failure_line = r.location.as_ref().map(|(_, l)| *l);
                        reported.insert(r.name);
                    }
                    // Counted per test, after several results merged.
                    for id in &reported {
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
                            record(node, TestStatus::Unknown);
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
        for result in got {
            if let Some(tests) = self.projects.get_mut(&result.project) {
                let found: BTreeSet<String> =
                    result.files.iter().map(|(f, _, _)| f.clone()).collect();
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
                for (file, context, items) in result.files {
                    tests.replace_file(&file, items);
                    tests.contexts.insert(file, context);
                }
                tests.scanned = true;
                self.truncated |= result.truncated;
                cx.mark(Invalidation::Tests);
            }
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

    pub(crate) fn node(&self, project: &str, id: &str) -> Option<&TestNode> {
        self.projects.get(project)?.nodes.get(id)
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
            .map(|n| (project, n))
            .collect()
    }
}

fn record(node: &mut TestNode, status: TestStatus) {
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
}

/// Static discovery of one project, on the worker.
fn scan_project(
    project: &ProjectDescriptor,
    provider: &dyn LanguageProvider,
    limits: &SnapshotLimits,
    cancel: &CancelToken,
) -> ScanResult {
    let mut out = ScanResult {
        project: project.id.clone(),
        files: Vec::new(),
        truncated: false,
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
        let Some(text) = read_source(&path) else {
            continue;
        };
        let items = discover(provider, project, &file, &context, &text);
        // Kept even when empty: an edit may add the first test.
        out.files.push((file, context, items));
    }
    out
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
    /// Projects with a tests provider, in id order.
    pub fn test_projects(&self) -> Vec<TestProject> {
        self.test_explorer
            .project_ids()
            .filter_map(|id| {
                let (tests, dropped, scanned, listed, language) = self.test_explorer.summary(id)?;
                Some(TestProject {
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
    pub fn test_runs(&self) -> Vec<TestRun> {
        self.test_explorer.runs().iter().cloned().collect()
    }

    pub fn test_run(&self, id: TestRunId) -> Option<TestRun> {
        self.test_explorer.run(id).cloned()
    }

    /// Ask the test tool for `project`'s tests. Runs workspace code, so it
    /// needs workspace execution trust.
    pub fn list_tests(&mut self, project: &str) -> Result<TestRunId, String> {
        self.start_test_task(project, TestRunKind::List)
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
        self.start_test_task(project, TestRunKind::Run(selection))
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

    fn start_test_task(&mut self, project: &str, kind: TestRunKind) -> Result<TestRunId, String> {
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
        let task = self.run_tests_task(project, label, request)?;
        let now = Instant::now();
        let crate::session::Parts {
            mut cx,
            test_explorer,
            ..
        } = self.parts(now);
        Ok(test_explorer.started(&mut cx, project, kind, Some(task)))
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
            .current_or_stale_projects()
            .and_then(|r| r.projects.iter().find(|p| p.id == project))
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
        let config = ide_languages::provider::DebugConfig {
            toolchain: project.toolchain.clone(),
            tools: self.resolved_tools(&project.language, Some(project)),
            name: module.to_owned(),
            project: Some(project.id.clone()),
            request: ide_languages::provider::DebugRequest::Launch {
                program: project.root.clone(),
                args: args.clone(),
            },
            env: Default::default(),
            cwd: Some(project.root.clone()),
        };
        let mut plan = provider
            .debug_module_plan(&config, module, &args)
            .map_err(|e| e.to_string())?;
        self.approve_declared_plan(&id, &mut plan)?;
        self.start_debugging_masked(
            plan,
            module,
            Vec::new(),
            Some(&project.id),
            crate::debug::Holder::Person,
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
                let provider = self.tests_provider_of(&p.id)?;
                Some((p, provider))
            })
            .collect();
        // Test sources sit deeper than project manifests (Java packages,
        // build modules): the same entry bound, a deeper folder bound.
        let mut limits = self.snapshot_limits.clone();
        limits.max_depth = limits.max_depth.max(TEST_SCAN_DEPTH);
        let crate::session::Parts {
            mut cx,
            test_explorer,
            ..
        } = self.parts(Instant::now());
        test_explorer.projects_changed(&mut cx, projects, limits);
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
                    self.current_or_stale_projects()
                        .and_then(|r| r.projects.iter().find(|p| p.id == project))
                        .cloned(),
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
                        crate::debug::LaunchOptions {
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
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TestSettings {
    /// Run the affected tests after files change (P2, experimental). Off
    /// unless the user turns it on: nothing runs in the background by
    /// default.
    pub continuous: bool,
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
}

/// Changes of one project since its last continuous run.
#[derive(Debug, Default, Clone)]
struct Changed {
    /// Test files (by the provider's list), project-relative.
    test_files: BTreeSet<String>,
    /// A file that is not a test file changed (or too many changed): run
    /// every test of the project.
    everything: bool,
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
        let c = &self.test_explorer.continuous;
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
        let selection = if changed.everything {
            TestSelection::All
        } else {
            let refs: Vec<_> = changed
                .test_files
                .iter()
                .flat_map(|f| self.test_explorer.tops_in(&project, f))
                .collect();
            if refs.is_empty() {
                TestSelection::All
            } else {
                TestSelection::Items(refs)
            }
        };
        match self.run_tests(&project, selection) {
            Ok(run) => {
                let c = &mut self.test_explorer.continuous;
                c.running = Some((run, project));
                c.blocked = None;
                c.runs += 1;
            }
            Err(reason) => self.test_explorer.continuous.blocked = Some(reason),
        }
        self.mark(Invalidation::Tests);
    }
}
