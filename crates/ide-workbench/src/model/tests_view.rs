//! The Tests tool window (Phase 3 026 and 027): every project's suites and
//! tests with their latest results, the runs, continuous testing, and the
//! coverage summary of the latest coverage result.
//!
//! The core owns discovery, runs and results; this model reads them after
//! an `Invalidation::Tests` or `Invalidation::Coverage` marked it stale
//! (only while the window shows), arranges the tree, and forwards the
//! person's actions. A status is only ever what the core says: a test with
//! no result reads *unknown*, never passed.

use std::collections::{BTreeSet, HashMap};

use ide_core::Ide;
use ide_core::coverage::{CoverageRun, CoverageRunId, CoverageRunState, FileSummary};
use ide_core::languages::testing::{TestKind, TestRef, TestSelection};
use ide_core::test_explorer::{
    ContinuousState, ContinuousStatus, TestNode, TestProject, TestRun, TestRunKind, TestRunState,
    TestStatus,
};
use ide_coverage::Ratio;

/// Runs listed under the tree (the core keeps up to 32).
pub const MAX_RUNS_SHOWN: usize = 8;

/// Covered files listed in the summary, lowest line coverage first.
pub const MAX_COVERAGE_FILES: usize = 200;

/// A project's tests as last read.
#[derive(Debug, Clone)]
pub struct ProjectTests {
    pub project: TestProject,
    pub nodes: Vec<TestNode>,
    /// Each node's look: a suite with no result of its own takes its
    /// tests' (failed over running over unknown over skipped over passed).
    pub tones: Vec<Tone>,
}

/// The latest coverage result and its files.
#[derive(Debug, Clone)]
pub struct CoverageSummary {
    pub run: CoverageRun,
    /// Lowest line coverage first, at most [`MAX_COVERAGE_FILES`].
    pub files: Vec<FileSummary>,
}

/// One row of the tree: a project, or one of its suites or tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub project: usize,
    /// `None` for the project's own row.
    pub node: Option<usize>,
    pub depth: usize,
    pub has_children: bool,
    pub collapsed: bool,
}

/// What a status looks like (the host picks colours and icons by it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Passed,
    Failed,
    Skipped,
    Unknown,
    Running,
}

/// Counts of a project's tests by their latest status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub passed: usize,
    pub failed: usize,
    pub errored: usize,
    pub skipped: usize,
    pub unknown: usize,
    pub running: usize,
    pub stale: usize,
}

/// The window's state over the core's test explorer.
#[derive(Debug, Default)]
pub struct TestsView {
    pub projects: Vec<ProjectTests>,
    /// Newest first, at most [`MAX_RUNS_SHOWN`].
    pub runs: Vec<TestRun>,
    pub coverage: Option<CoverageSummary>,
    /// The ready results, newest first: what the editor can show and lines
    /// can be compared with.
    pub results: Vec<CoverageRun>,
    /// The result chosen for the editor, or none for the newest.
    pub chosen: Option<CoverageRunId>,
    pub baseline: Option<CoverageRunId>,
    /// The last coverage comparison asked for (Compare Coverage…), until
    /// coverage is cleared.
    pub comparison: Option<ide_core::coverage::CoverageComparison>,
    pub continuous: Option<ContinuousStatus>,
    /// The latest affected-tests answer (P4-024).
    pub affected: Option<ide_core::test_explorer::AffectedState>,
    /// Coverage totals of earlier coverage runs per project (label,
    /// totals oldest first), projects with none left out.
    pub coverage_history: Vec<(String, Vec<ide_core::test_explorer::CoverageRecord>)>,
    /// Folded suites and projects: (project id, node id; empty for the
    /// project). Pruned to what exists on each read.
    pub collapsed: BTreeSet<(String, String)>,
    /// The selected row: (project id, node id; empty for the project).
    pub selected: Option<(String, String)>,
    /// Shows tests whose name contains it (any case), with their suites.
    pub filter: String,
    /// The last refusal, shown until the next action.
    pub error: Option<String>,
    stale: bool,
    visible: bool,
    /// Reads of the core (tests: none while hidden).
    pub reads: u64,
}

impl TestsView {
    /// Tests, results or coverage changed: read again when next shown.
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Once per frame: read the core when shown and something changed.
    pub fn follow(&mut self, ide: &Ide, shown: bool) {
        if shown && !self.visible {
            self.stale = true;
        }
        self.visible = shown;
        if shown && self.stale {
            self.stale = false;
            self.read(ide);
        }
    }

    fn read(&mut self, ide: &Ide) {
        self.projects = ide
            .test_projects()
            .into_iter()
            .map(|p| {
                let nodes = ide.test_nodes(&p.id);
                let tones = rolled_up(&nodes);
                ProjectTests {
                    project: p,
                    nodes,
                    tones,
                }
            })
            .collect();
        let mut runs = ide.test_runs();
        runs.sort_by_key(|r| std::cmp::Reverse(r.id));
        runs.truncate(MAX_RUNS_SHOWN);
        self.runs = runs;
        self.results = comparable_runs(ide);
        self.chosen = ide.chosen_coverage();
        self.baseline = ide.coverage_baseline();
        self.coverage = ide
            .coverage_runs()
            .into_iter()
            .max_by_key(|r| (Some(r.id) == self.chosen, r.id))
            .map(|run| {
                let mut files = ide.coverage_files(run.id);
                files.sort_by(|a, b| {
                    let pa = a.totals.lines.percent().unwrap_or(100.0);
                    let pb = b.totals.lines.percent().unwrap_or(100.0);
                    pa.total_cmp(&pb).then_with(|| a.path.cmp(&b.path))
                });
                files.truncate(MAX_COVERAGE_FILES);
                CoverageSummary { run, files }
            });
        self.continuous = Some(ide.continuous_tests());
        self.affected = ide.affected_tests();
        self.coverage_history = self
            .projects
            .iter()
            .map(|p| {
                (
                    project_name(&p.project),
                    ide.test_coverage_history(&p.project.id),
                )
            })
            .filter(|(_, h)| !h.is_empty())
            .collect();
        let exists: BTreeSet<(String, String)> = self
            .projects
            .iter()
            .flat_map(|p| {
                std::iter::once((p.project.id.clone(), String::new())).chain(
                    p.nodes
                        .iter()
                        .map(|n| (p.project.id.clone(), n.item.id.clone())),
                )
            })
            .collect();
        self.collapsed.retain(|k| exists.contains(k));
        if self.selected.as_ref().is_some_and(|s| !exists.contains(s)) {
            self.selected = None;
        }
        self.reads += 1;
    }

    /// A project's name for people, by its id.
    pub fn project_label(&self, id: &str) -> String {
        self.projects
            .iter()
            .find(|p| p.project.id == id)
            .map_or_else(|| id.to_owned(), |p| project_name(&p.project))
    }

    /// The rows shown, in order: each project, then its suites and tests
    /// as the tree nests them (by the items' parents; an item whose parent
    /// is not listed sits at the top). With a filter, only matching tests
    /// and the suites above them.
    pub fn rows(&self) -> Vec<Row> {
        let needle = self.filter.trim().to_lowercase();
        let mut out = Vec::new();
        for (pi, p) in self.projects.iter().enumerate() {
            let pid = &p.project.id;
            let tree = Tree::new(&p.nodes);
            let keep = (!needle.is_empty()).then(|| tree.matching(&p.nodes, &needle));
            if keep.as_ref().is_some_and(BTreeSet::is_empty) {
                continue;
            }
            let collapsed = self.collapsed.contains(&(pid.clone(), String::new()));
            out.push(Row {
                project: pi,
                node: None,
                depth: 0,
                has_children: !p.nodes.is_empty(),
                collapsed,
            });
            if collapsed {
                continue;
            }
            // Depth first, iteratively (trees can be deep).
            let mut stack: Vec<(usize, usize)> = tree.roots.iter().rev().map(|&i| (i, 1)).collect();
            while let Some((i, depth)) = stack.pop() {
                if keep.as_ref().is_some_and(|k| !k.contains(&i)) {
                    continue;
                }
                let kids = tree.children.get(&i).map_or(&[][..], Vec::as_slice);
                let folded = self
                    .collapsed
                    .contains(&(pid.clone(), p.nodes[i].item.id.clone()));
                out.push(Row {
                    project: pi,
                    node: Some(i),
                    depth,
                    has_children: !kids.is_empty(),
                    collapsed: folded,
                });
                if !folded {
                    stack.extend(kids.iter().rev().map(|&k| (k, depth + 1)));
                }
            }
        }
        out
    }

    /// The (project id, node id) of a row.
    pub fn key(&self, row: &Row) -> (String, String) {
        let p = &self.projects[row.project];
        (
            p.project.id.clone(),
            row.node
                .map(|i| p.nodes[i].item.id.clone())
                .unwrap_or_default(),
        )
    }

    pub fn toggle(&mut self, key: (String, String)) {
        if !self.collapsed.remove(&key) {
            self.collapsed.insert(key);
        }
    }

    /// The selected node, if a suite or test is selected.
    pub fn selected_node(&self) -> Option<(&TestProject, &TestNode)> {
        let (pid, id) = self.selected.as_ref()?;
        let p = self.projects.iter().find(|p| &p.project.id == pid)?;
        let n = p.nodes.iter().find(|n| &n.item.id == id)?;
        Some((&p.project, n))
    }

    /// What a row runs: a project row its whole project, a node itself
    /// (a suite covers what is below it).
    pub fn selection(&self, key: &(String, String)) -> (String, TestSelection) {
        let (pid, id) = key;
        if id.is_empty() {
            return (pid.clone(), TestSelection::All);
        }
        let kind = self
            .projects
            .iter()
            .find(|p| &p.project.id == pid)
            .and_then(|p| p.nodes.iter().find(|n| &n.item.id == id))
            .map_or(TestKind::Test, |n| n.item.kind);
        let r = match kind {
            TestKind::Suite => TestRef::suite(id.clone()),
            _ => TestRef::test(id.clone()),
        };
        (pid.clone(), TestSelection::Items(vec![r]))
    }

    pub fn run(&mut self, ide: &mut Ide, key: &(String, String)) {
        let (p, s) = self.selection(key);
        self.done(ide.run_tests(&p, s).map(drop));
    }

    pub fn debug(&mut self, ide: &mut Ide, key: &(String, String)) {
        let (p, s) = self.selection(key);
        self.done(ide.debug_tests(&p, s).map(drop));
    }

    pub fn run_with_coverage(&mut self, ide: &mut Ide, key: &(String, String)) {
        let (p, s) = self.selection(key);
        self.done(ide.run_tests_with_coverage(&p, s).map(drop));
    }

    /// Run every project's tests (as `test.runAll`).
    pub fn run_all(&mut self, ide: &mut Ide) {
        let ids: Vec<String> = self.projects.iter().map(|p| p.project.id.clone()).collect();
        let errors: Vec<String> = ids
            .iter()
            .filter_map(|p| ide.run_tests(p, TestSelection::All).err())
            .collect();
        self.done(errors.into_iter().next().map_or(Ok(()), Err));
    }

    /// Run again what failed, in every project that has failures.
    pub fn rerun_failed(&mut self, ide: &mut Ide) {
        let failing: Vec<String> = self
            .projects
            .iter()
            .filter(|p| p.nodes.iter().any(|n| failing(n.status)))
            .map(|p| p.project.id.clone())
            .collect();
        if failing.is_empty() {
            self.done(Err("no test failed in the latest results".into()));
            return;
        }
        let errors: Vec<String> = failing
            .iter()
            .filter_map(|p| ide.rerun_failed_tests(p).err())
            .collect();
        self.done(errors.into_iter().next().map_or(Ok(()), Err));
    }

    /// List every project's tests through its tool.
    pub fn discover(&mut self, ide: &mut Ide) {
        let ids: Vec<String> = self.projects.iter().map(|p| p.project.id.clone()).collect();
        let errors: Vec<String> = ids.iter().filter_map(|p| ide.list_tests(p).err()).collect();
        self.done(errors.into_iter().next().map_or(Ok(()), Err));
    }

    /// Cancel every running test run.
    pub fn cancel(&mut self, ide: &mut Ide) {
        for r in ide.test_runs() {
            if r.state == TestRunState::Running {
                ide.cancel_test_run(r.id);
            }
        }
        self.done(Ok(()));
    }

    /// Find the tests affected by version control's changed files.
    pub fn find_affected(&mut self, ide: &mut Ide) {
        self.error = ide.request_affected_tests_for_changes().err();
        self.stale = true;
    }

    /// Run the affected tests last found.
    pub fn run_affected(&mut self, ide: &mut Ide) {
        self.error = ide.run_affected_tests().err();
        self.stale = true;
    }

    pub fn set_continuous(&mut self, ide: &mut Ide, on: bool) {
        ide.set_continuous_tests(on);
        self.done(Ok(()));
    }

    /// Whether any run is in progress.
    pub fn running(&self) -> bool {
        self.runs.iter().any(|r| r.state == TestRunState::Running)
    }

    /// Run `command` from a row's menu (a test subject command, AW-003):
    /// the core resolves the row to a subject and runs the command on it.
    pub fn run_command(&mut self, ide: &mut Ide, key: &(String, String), command: &str) {
        let result = ide
            .subject_test(&key.0, &key.1)
            .and_then(|subject| ide.execute_command_on(command, subject))
            .map(drop);
        self.done(result);
    }

    fn done(&mut self, result: Result<(), String>) {
        self.error = result.err();
        self.stale = true;
    }
}

/// The nesting of a project's nodes, by parent id.
struct Tree {
    roots: Vec<usize>,
    children: HashMap<usize, Vec<usize>>,
    parent: Vec<Option<usize>>,
}

impl Tree {
    fn new(nodes: &[TestNode]) -> Self {
        let by_id: HashMap<&str, usize> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.item.id.as_str(), i))
            .collect();
        let mut roots = Vec::new();
        let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut parent = vec![None; nodes.len()];
        for (i, n) in nodes.iter().enumerate() {
            match n
                .item
                .parent
                .as_deref()
                .and_then(|p| by_id.get(p))
                .filter(|&&p| p != i)
            {
                Some(&p) => {
                    children.entry(p).or_default().push(i);
                    parent[i] = Some(p);
                }
                None => roots.push(i),
            }
        }
        // A cycle of parents would leave its nodes unreachable: list them
        // at the top instead.
        let mut seen = vec![false; nodes.len()];
        let mut stack = roots.clone();
        while let Some(i) = stack.pop() {
            if !std::mem::replace(&mut seen[i], true) {
                stack.extend(children.get(&i).into_iter().flatten().copied());
            }
        }
        for (i, s) in seen.iter().enumerate() {
            if !s {
                roots.push(i);
                if let Some(p) = parent[i].take()
                    && let Some(k) = children.get_mut(&p)
                {
                    k.retain(|&c| c != i);
                }
            }
        }
        Self {
            roots,
            children,
            parent,
        }
    }

    /// Nodes whose label or id contains `needle` (lower case), with every
    /// suite above them.
    fn matching(&self, nodes: &[TestNode], needle: &str) -> BTreeSet<usize> {
        let mut keep = BTreeSet::new();
        for (i, n) in nodes.iter().enumerate() {
            if n.item.label.to_lowercase().contains(needle)
                || n.item.id.to_lowercase().contains(needle)
            {
                let mut at = Some(i);
                while let Some(j) = at {
                    if !keep.insert(j) {
                        break;
                    }
                    at = self.parent[j];
                }
            }
        }
        keep
    }
}

/// Every node's tone, suites rolled up from the nodes under them.
pub fn rolled_up(nodes: &[TestNode]) -> Vec<Tone> {
    let tree = Tree::new(nodes);
    let mut out: Vec<Tone> = nodes.iter().map(tone).collect();
    // Children before parents: a post-order walk from the roots (the tree
    // has no cycles left, see `Tree::new`).
    let mut order = Vec::with_capacity(nodes.len());
    let mut stack: Vec<(usize, bool)> = tree.roots.iter().map(|&r| (r, false)).collect();
    while let Some((i, done)) = stack.pop() {
        if done {
            order.push(i);
            continue;
        }
        stack.push((i, true));
        stack.extend(
            tree.children
                .get(&i)
                .into_iter()
                .flatten()
                .map(|&c| (c, false)),
        );
    }
    let rank = |t: Tone| match t {
        Tone::Passed => 0,
        Tone::Skipped => 1,
        Tone::Unknown => 2,
        Tone::Running => 3,
        Tone::Failed => 4,
    };
    for i in order {
        if out[i] != Tone::Unknown {
            continue;
        }
        if let Some(worst) = tree
            .children
            .get(&i)
            .into_iter()
            .flatten()
            .map(|&c| out[c])
            .max_by_key(|&t| rank(t))
        {
            out[i] = worst;
        }
    }
    out
}

/// A row's state in words: a suite without a result of its own says what
/// its tests say.
pub fn row_status(p: &ProjectTests, i: usize) -> String {
    let n = &p.nodes[i];
    if n.running || n.status != TestStatus::Unknown || n.item.kind != TestKind::Suite {
        return status_text(n);
    }
    let mut s = match p.tones.get(i) {
        Some(Tone::Passed) => "passed",
        Some(Tone::Failed) => "failed",
        Some(Tone::Skipped) => "skipped",
        Some(Tone::Running) => "running",
        _ => "not run",
    }
    .to_owned();
    if n.restored {
        s.push_str(", from an earlier session");
    }
    if n.stale {
        s.push_str(", stale");
    }
    if n.flaky.is_some() {
        s.push_str(", flaky");
    }
    s
}

/// The flaky evidence in words: "Flaky: passed and failed 3 times in 5
/// runs on the same code".
pub fn flaky_text(n: &TestNode) -> Option<String> {
    let f = n.flaky.as_ref()?;
    Some(format!(
        "Flaky: switched between passing and failing {} time{} in {} runs on the same code",
        f.flips,
        if f.flips == 1 { "" } else { "s" },
        f.runs
    ))
}

/// Recorded results, newest first, one line each: status, duration and
/// whether the code was the same as the newest result's.
pub fn history_lines(n: &TestNode, now_secs: u64) -> Vec<String> {
    let newest = n.records.last().and_then(|r| r.code);
    n.records
        .iter()
        .rev()
        .map(|r| {
            let mut line = format!(
                "{} {}",
                r.status.label(),
                age_text(now_secs.saturating_sub(r.at))
            );
            if let Some(ms) = r.duration_ms {
                line.push_str(&format!(
                    ", {}",
                    duration_text(std::time::Duration::from_millis(ms))
                ));
            }
            match (r.code, newest) {
                (Some(a), Some(b)) if a == b => line.push_str(", same code"),
                (Some(_), Some(_)) => line.push_str(", other code"),
                _ => line.push_str(", code not known"),
            }
            line
        })
        .collect()
}

/// How long ago, roughly: "just now", "5 min ago", "3 h ago", "2 days ago".
pub fn age_text(secs: u64) -> String {
    match secs {
        0..60 => "just now".into(),
        60..3_600 => format!("{} min ago", secs / 60),
        3_600..86_400 => format!("{} h ago", secs / 3_600),
        _ => {
            let days = secs / 86_400;
            format!("{days} day{} ago", if days == 1 { "" } else { "s" })
        }
    }
}

/// An affected test in one line: label, basis and reason.
pub fn affected_text(t: &ide_core::test_explorer::AffectedTest) -> String {
    format!("{} ({}: {})", t.label, t.basis.label(), t.reason)
}

/// A summary of an affected-tests answer, always saying it is not a
/// complete list.
pub fn affected_summary(a: &ide_core::test_explorer::AffectedTests) -> String {
    let n = a.tests.len();
    let mut s = format!(
        "{n} test{} or suite{} likely affected by {} changed file{}",
        if n == 1 { "" } else { "s" },
        if n == 1 { "" } else { "s" },
        a.changes.len(),
        if a.changes.len() == 1 { "" } else { "s" }
    );
    if !a.unmatched.is_empty() {
        s.push_str(&format!("; nothing found for {}", a.unmatched.len()));
    }
    if a.truncated {
        s.push_str("; cut short at a limit");
    }
    s.push_str(". Not a complete list: found by names and conventions, not by running.");
    s
}

/// A coverage total of the history in one line.
pub fn coverage_record_text(r: &ide_core::test_explorer::CoverageRecord, now_secs: u64) -> String {
    let lines = Ratio {
        covered: r.lines.0,
        total: r.lines.1,
    };
    format!(
        "{} lines covered, {} file{}, {}",
        ratio_text(lines),
        r.files,
        if r.files == 1 { "" } else { "s" },
        age_text(now_secs.saturating_sub(r.at))
    )
}

/// A project's name for people: its folder, then its language.
pub fn project_name(p: &TestProject) -> String {
    folder_label(&p.id, &p.root, &p.language)
}

/// A project's folder name and language ("app (rust)"); its id where the
/// root has no name.
pub fn folder_label(id: &str, root: &std::path::Path, language: &str) -> String {
    let folder = root
        .file_name()
        .map_or_else(|| id.to_owned(), |f| f.to_string_lossy().into_owned());
    if language.is_empty() {
        folder
    } else {
        format!("{folder} ({language})")
    }
}

fn failing(s: TestStatus) -> bool {
    matches!(s, TestStatus::Failed | TestStatus::Errored)
}

/// How a node's state looks.
pub fn tone(n: &TestNode) -> Tone {
    if n.running {
        return Tone::Running;
    }
    match n.status {
        TestStatus::Passed => Tone::Passed,
        TestStatus::Failed | TestStatus::Errored => Tone::Failed,
        TestStatus::Skipped => Tone::Skipped,
        TestStatus::Unknown => Tone::Unknown,
    }
}

/// A node's state in words, for its accessible name.
pub fn status_text(n: &TestNode) -> String {
    let mut s = if n.running {
        "running".to_owned()
    } else {
        n.status.label().to_owned()
    };
    if n.stale {
        s.push_str(", stale");
    }
    s
}

/// Counts of the tests (not suites) of a project.
pub fn counts(nodes: &[TestNode]) -> Counts {
    let mut c = Counts::default();
    for n in nodes.iter().filter(|n| n.item.kind != TestKind::Suite) {
        match n.status {
            TestStatus::Passed => c.passed += 1,
            TestStatus::Failed => c.failed += 1,
            TestStatus::Errored => c.errored += 1,
            TestStatus::Skipped => c.skipped += 1,
            TestStatus::Unknown => c.unknown += 1,
        }
        c.running += usize::from(n.running);
        c.stale += usize::from(n.stale);
    }
    c
}

/// Counts in words, leaving out what is zero (`no tests` when empty).
pub fn counts_text(c: &Counts) -> String {
    let parts: Vec<String> = [
        (c.passed, "passed"),
        (c.failed, "failed"),
        (c.errored, "errored"),
        (c.skipped, "skipped"),
        (c.unknown, "unknown"),
        (c.running, "running"),
        (c.stale, "stale"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, w)| format!("{n} {w}"))
    .collect();
    if parts.is_empty() {
        "no tests".into()
    } else {
        parts.join(", ")
    }
}

/// A run in one line: what it did and how it ended.
pub fn run_text(r: &TestRun, project: &str) -> String {
    let what = match &r.kind {
        TestRunKind::List => "List",
        TestRunKind::Run(_) => "Run",
        TestRunKind::Debug(_) => "Debug",
        TestRunKind::Coverage(_) => "Coverage",
    };
    let state = match &r.state {
        TestRunState::Running => "running".to_owned(),
        TestRunState::Finished => "finished".to_owned(),
        TestRunState::Cancelled => "cancelled".to_owned(),
        TestRunState::Failed(why) => format!("failed: {why}"),
    };
    let mut s = format!("{what} {project}: {state}");
    let results: Vec<String> = [
        (r.passed, "passed"),
        (r.failed, "failed"),
        (r.errored, "errored"),
        (r.skipped, "skipped"),
        (r.without_result, "without a result"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, w)| format!("{n} {w}"))
    .collect();
    if !results.is_empty() {
        s.push_str(" · ");
        s.push_str(&results.join(", "));
    }
    if r.dropped > 0 {
        s.push_str(&format!(" · {} not kept (limit)", r.dropped));
    }
    if let Some(d) = r.duration {
        s.push_str(&format!(" · {}", duration_text(d)));
    }
    s
}

pub fn duration_text(d: std::time::Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", d.as_secs_f64())
    }
}

/// Continuous testing in words (`None` when off).
pub fn continuous_text(s: &ContinuousStatus) -> Option<String> {
    Some(match &s.state {
        ContinuousState::Off => return None,
        ContinuousState::Paused => "Continuous testing paused".into(),
        ContinuousState::Idle => match &s.last_selection {
            Some(last) => format!("Continuous testing on; last run: {last}"),
            None => "Continuous testing on".into(),
        },
        ContinuousState::Waiting { projects } => {
            format!("Continuous testing: changes in {projects} project(s), waiting for quiet")
        }
        ContinuousState::Running { project, .. } => {
            format!("Continuous testing: running {project}")
        }
        ContinuousState::Blocked(why) => format!("Continuous testing blocked: {why}"),
    })
}

/// A covered share: `covered/total (percent)`, or `none` when there is
/// nothing to cover.
pub fn ratio_text(r: Ratio) -> String {
    match r.percent() {
        Some(p) => format!("{}/{} ({p:.1}%)", r.covered, r.total),
        None => "none".into(),
    }
}

/// The ready coverage results a comparison can use, newest first.
pub fn comparable_runs(ide: &Ide) -> Vec<CoverageRun> {
    let mut runs: Vec<CoverageRun> = ide
        .coverage_runs()
        .into_iter()
        .filter(|r| r.state == CoverageRunState::Ready)
        .collect();
    runs.sort_by_key(|r| std::cmp::Reverse(r.id.0));
    runs
}

/// A result by its name and age.
pub fn result_name(r: &CoverageRun, now_secs: u64) -> String {
    let now = i64::try_from(now_secs).unwrap_or(0);
    let at = i64::try_from(r.at).unwrap_or(0);
    format!("{}, {}", r.label, super::vcs_history::format_time(at, now))
}

/// A comparison in lines: the totals, then each changed file with the
/// lines that lost or gained coverage (one-based, the first few).
pub fn comparison_lines(c: &ide_core::coverage::CoverageComparison) -> Vec<String> {
    let lines = |v: &[u32]| {
        let shown: Vec<String> = v.iter().take(8).map(u32::to_string).collect();
        let more = if v.len() > 8 { ", …" } else { "" };
        format!("{}{more}", shown.join(", "))
    };
    let mut out = vec![format!(
        "Lines {} to {}",
        ratio_text(c.totals_before.lines),
        ratio_text(c.totals_after.lines)
    )];
    if c.files.is_empty() {
        out.push("No file's coverage changed".into());
    }
    for f in &c.files {
        let mut text = format!(
            "{}: {} to {}",
            f.path.display(),
            f.before.map_or("none".into(), |t| ratio_text(t.lines)),
            f.after.map_or("none".into(), |t| ratio_text(t.lines)),
        );
        if !f.newly_uncovered.is_empty() {
            text.push_str(&format!("; no longer run: {}", lines(&f.newly_uncovered)));
        }
        if !f.newly_covered.is_empty() {
            text.push_str(&format!("; newly run: {}", lines(&f.newly_covered)));
        }
        out.push(text);
    }
    out
}

/// A coverage result's state and totals in one line.
pub fn coverage_text(r: &CoverageRun) -> String {
    let state = match &r.state {
        CoverageRunState::Running => return format!("{}: running", r.label),
        CoverageRunState::Reading => return format!("{}: reading the report", r.label),
        CoverageRunState::Cancelled => return format!("{}: cancelled", r.label),
        CoverageRunState::Failed(why) => return format!("{}: failed: {why}", r.label),
        CoverageRunState::Ready => "",
    };
    let mut s = format!(
        "{}{state}: lines {}, branches {}, functions {}",
        r.label,
        ratio_text(r.totals.lines),
        ratio_text(r.totals.branches),
        ratio_text(r.totals.functions)
    );
    if r.stale_files > 0 {
        s.push_str(&format!(" · {} file(s) changed since", r.stale_files));
    }
    if r.unresolved > 0 {
        s.push_str(&format!(
            " · {} report path(s) not in the workspace",
            r.unresolved
        ));
    }
    if r.dropped > 0 {
        s.push_str(&format!(" · {} not kept (limit)", r.dropped));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::languages::testing::TestItem;
    use std::path::PathBuf;

    fn node(id: &str, parent: Option<&str>, kind: TestKind, status: TestStatus) -> TestNode {
        let mut item = match kind {
            TestKind::Suite => TestItem::suite(id, id, parent.map(Into::into)),
            _ => TestItem::test(id, id, parent.map(Into::into)),
        };
        item.label = id.rsplit("::").next().unwrap_or(id).to_owned();
        TestNode {
            cases: Vec::new(),
            item,
            status,
            running: false,
            stale: false,
            location: None,
            message: None,
            details: None,
            failure_location: None,
            failure_line: None,
            duration: None,
            history: Vec::new(),
            from_source: true,
            from_listing: false,
            records: Vec::new(),
            flaky: None,
            restored: false,
        }
    }

    fn view() -> TestsView {
        let nodes = vec![
            node("a", None, TestKind::Suite, TestStatus::Unknown),
            node("a::one", Some("a"), TestKind::Test, TestStatus::Passed),
            node("a::two", Some("a"), TestKind::Test, TestStatus::Failed),
            node(
                "b::lone",
                Some("missing"),
                TestKind::Test,
                TestStatus::Unknown,
            ),
        ];
        TestsView {
            projects: vec![ProjectTests {
                project: TestProject {
                    id: "p".into(),
                    language: "rust".into(),
                    root: PathBuf::from("p"),
                    tests: 3,
                    dropped: 0,
                    scanned: true,
                    listed: false,
                    files_read: 1,
                    files_reused: 0,
                    restored: false,
                },
                tones: rolled_up(&nodes),
                nodes,
            }],
            ..TestsView::default()
        }
    }

    #[test]
    fn the_tree_nests_by_parent_and_folds() {
        let mut v = view();
        let rows = v.rows();
        let shape: Vec<(Option<usize>, usize)> = rows.iter().map(|r| (r.node, r.depth)).collect();
        assert_eq!(
            shape,
            [
                (None, 0),
                (Some(0), 1),
                (Some(1), 2),
                (Some(2), 2),
                (Some(3), 1)
            ]
        );
        assert!(rows[1].has_children && !rows[2].has_children);
        v.toggle(("p".into(), "a".into()));
        assert_eq!(v.rows().len(), 3, "the suite's tests are folded away");
        v.toggle(("p".into(), String::new()));
        assert_eq!(v.rows().len(), 1, "a folded project shows only itself");
    }

    #[test]
    fn a_suite_without_a_result_shows_its_tests_worst_state() {
        let v = view();
        let p = &v.projects[0];
        assert_eq!(
            p.tones,
            [Tone::Failed, Tone::Passed, Tone::Failed, Tone::Unknown]
        );
        assert_eq!(row_status(p, 0), "failed");
        assert_eq!(project_name(&p.project), "p (rust)");
        let mut nodes = p.nodes.clone();
        nodes[2].status = TestStatus::Passed;
        assert_eq!(rolled_up(&nodes)[0], Tone::Passed);
        nodes[2].running = true;
        assert_eq!(rolled_up(&nodes)[0], Tone::Running);
    }

    #[test]
    fn a_filter_keeps_matching_tests_and_their_suites() {
        let mut v = view();
        v.filter = "TWO".into();
        let nodes: Vec<Option<usize>> = v.rows().iter().map(|r| r.node).collect();
        assert_eq!(nodes, [None, Some(0), Some(2)]);
        v.filter = "nothing like it".into();
        assert!(v.rows().is_empty(), "a project with no match is left out");
    }

    #[test]
    fn a_parent_cycle_still_lists_every_node() {
        let mut v = view();
        v.projects[0].nodes = vec![
            node("x", Some("y"), TestKind::Suite, TestStatus::Unknown),
            node("y", Some("x"), TestKind::Suite, TestStatus::Unknown),
        ];
        assert_eq!(v.rows().len(), 3);
    }

    #[test]
    fn counts_and_statuses_never_guess() {
        let v = view();
        let c = counts(&v.projects[0].nodes);
        assert_eq!(counts_text(&c), "1 passed, 1 failed, 1 unknown");
        assert_eq!(counts_text(&Counts::default()), "no tests");
        let mut n = v.projects[0].nodes[3].clone();
        assert_eq!(tone(&n), Tone::Unknown);
        n.stale = true;
        assert_eq!(status_text(&n), "unknown, stale");
        n.running = true;
        assert_eq!(tone(&n), Tone::Running);
    }

    #[test]
    fn a_row_selects_what_it_runs() {
        let v = view();
        assert_eq!(
            v.selection(&("p".into(), String::new())),
            ("p".into(), TestSelection::All)
        );
        assert_eq!(
            v.selection(&("p".into(), "a".into())).1,
            TestSelection::Items(vec![TestRef::suite("a")])
        );
        assert_eq!(
            v.selection(&("p".into(), "a::one".into())).1,
            TestSelection::Items(vec![TestRef::test("a::one")])
        );
    }

    #[test]
    fn coverage_reads_none_where_nothing_is_covered() {
        assert_eq!(
            ratio_text(Ratio {
                covered: 0,
                total: 0
            }),
            "none"
        );
        assert_eq!(
            ratio_text(Ratio {
                covered: 3,
                total: 4
            }),
            "3/4 (75.0%)"
        );
    }
}
