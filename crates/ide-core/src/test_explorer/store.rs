//! The persisted test index and history (P4-024).
//!
//! One file per project in the cache folder (`<cache>/tests/<hash>.json`,
//! owner-only on Unix): the tests static discovery and listings found,
//! each test file's size and time when it was scanned (so the next scan
//! reads only files that changed), the results of earlier runs with their
//! durations and code stamps, and coverage totals of earlier coverage
//! runs. Everything here can be rebuilt by scanning and running again;
//! nothing in it grants anything.
//!
//! **Bounds.** At most [`MAX_RECORDS`] results per test and
//! [`MAX_COVERAGE_RECORDS`] coverage totals per project; a file over
//! [`MAX_STORE_BYTES`] is not read (the project starts empty). Results
//! older than the `tests.history_days` setting are dropped when the file
//! is read and when it is written; `0` keeps no results at all.
//!
//! **Code stamps.** A run's results carry a stamp of the project's
//! source and build files (names, sizes and times) taken on a worker when
//! the run started and again when it ended; a stamp is kept only when the
//! two agree, and is absent when the listing was cut short. Two results
//! with the same stamp ran on the same code, which is the only evidence a
//! flaky mark is computed from ([`flaky_of`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ide_languages::provider::{CancelToken, SnapshotLimits, WorkspaceSnapshot};
use ide_languages::testing::{TestItem, TestKind};

use super::TestStatus;

/// Results kept per test, newest last.
pub const MAX_RECORDS: usize = 50;
/// Coverage totals kept per project, newest last.
pub const MAX_COVERAGE_RECORDS: usize = 20;
/// The largest store file read.
pub const MAX_STORE_BYTES: usize = 32 * 1024 * 1024;
/// The longest failure message kept per test.
const MAX_MESSAGE: usize = 2_048;
/// Cases of a parametrised test kept, in the order they were reported.
pub const MAX_CASES: usize = 200;
/// Results kept per case, newest last.
pub const MAX_CASE_RESULTS: usize = 10;
/// The longest text kept with one result or case.
const MAX_SHORT: usize = 300;
/// Failing results per test that keep their message, the newest.
const MAX_MESSAGES: usize = 10;
const STORE_VERSION: u32 = 1;
/// Files whose names and times make up a code stamp.
const MAX_STAMP_FILES: usize = 50_000;

/// One recorded result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TestRecord {
    pub status: TestStatus,
    /// Milliseconds, as the tool reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Seconds since the Unix epoch.
    pub at: u64,
    /// The project's code stamp for the run, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<u64>,
    /// The revision that was checked out as the run began, as version
    /// control says it. Files may have been changed since it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// Tests that the run covered. `1` ran alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<u32>,
    /// The start of a failure's message, for the newest failures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The run of this session that recorded it (to add the stamp).
    #[serde(skip)]
    pub run: Option<u64>,
}

/// One case of a parametrised test.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TestCase {
    /// As the tool printed it (`2-3-5`).
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// The start of the last result's message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Its results, oldest first, at most [`MAX_CASE_RESULTS`].
    pub results: Vec<TestStatus>,
}

/// The start of `text` that is kept with a result.
pub(super) fn short(text: Option<&String>) -> Option<String> {
    let mut text = text?.clone();
    truncate(&mut text, MAX_SHORT);
    Some(text)
}

/// Take one case's result: with its earlier ones in `before`, if it had any.
pub(super) fn take_case(
    cases: &mut Vec<TestCase>,
    before: Option<&mut Vec<TestCase>>,
    name: &str,
    status: TestStatus,
    result: &ide_languages::provider::TestResult,
) {
    let name = short(Some(&name.to_owned())).unwrap_or_default();
    let at = match cases.iter().position(|c| c.name == name) {
        Some(at) => at,
        None if cases.len() >= MAX_CASES => return,
        None => {
            let old = before.and_then(|b| {
                let at = b.iter().position(|c| c.name == name)?;
                Some(b.swap_remove(at))
            });
            cases.push(old.unwrap_or(TestCase {
                name,
                duration_ms: None,
                message: None,
                results: Vec::new(),
            }));
            cases.len() - 1
        }
    };
    let case = &mut cases[at];
    case.duration_ms = (result.duration).map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    case.message = short(result.message.as_ref());
    case.results.push(status);
    let cut = case.results.len().saturating_sub(MAX_CASE_RESULTS);
    case.results.drain(..cut);
}

/// Keep messages only for the newest failures.
pub(super) fn bound_messages(records: &mut [TestRecord]) {
    let failures = records.iter_mut().rev().filter(|r| r.message.is_some());
    for old in failures.skip(MAX_MESSAGES) {
        old.message = None;
    }
}

/// Evidence for a flaky mark: the test passed and failed on the same
/// code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flaky {
    /// Changes between passing and failing among results on one stamp.
    pub flips: usize,
    /// Results on that stamp.
    pub runs: usize,
    /// The stamp, and when the newest of those results was recorded.
    pub code: u64,
    pub last_at: u64,
}

/// The flaky evidence in `records`, if any: the stamp with the most flips
/// between passed and failed (or errored) results, in recorded order.
pub fn flaky_of(records: &[TestRecord]) -> Option<Flaky> {
    let mut by_code: BTreeMap<u64, (usize, usize, Option<bool>, u64)> = BTreeMap::new();
    for r in records {
        let (Some(code), Some(passed)) = (r.code, verdict(r.status)) else {
            continue;
        };
        let e = by_code.entry(code).or_insert((0, 0, None, 0));
        if e.2.is_some_and(|last| last != passed) {
            e.0 += 1;
        }
        e.1 += 1;
        e.2 = Some(passed);
        e.3 = e.3.max(r.at);
    }
    by_code
        .into_iter()
        .filter(|(_, e)| e.0 > 0)
        .max_by_key(|(_, e)| (e.0, e.3))
        .map(|(code, (flips, runs, _, last_at))| Flaky {
            flips,
            runs,
            code,
            last_at,
        })
}

fn verdict(status: TestStatus) -> Option<bool> {
    match status {
        TestStatus::Passed => Some(true),
        TestStatus::Failed | TestStatus::Errored => Some(false),
        _ => None,
    }
}

/// Coverage totals of one earlier coverage run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CoverageRecord {
    pub at: u64,
    /// Covered and total lines, branches and functions.
    pub lines: (u64, u64),
    pub branches: (u64, u64),
    pub functions: (u64, u64),
    pub files: u64,
    /// Files the result marked stale when it arrived.
    #[serde(default)]
    pub stale_files: u64,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct StoredItem {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) suite: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) line: Option<u32>,
    #[serde(default)]
    pub(super) from_source: bool,
    #[serde(default)]
    pub(super) from_listing: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) records: Vec<TestRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) cases: Vec<TestCase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) message: Option<String>,
}

impl StoredItem {
    pub(super) fn item(&self) -> TestItem {
        TestItem {
            id: self.id.clone(),
            label: self.label.clone(),
            kind: if self.suite {
                TestKind::Suite
            } else {
                TestKind::Test
            },
            parent: self.parent.clone(),
            file: self.file.clone(),
            line: self.line,
        }
    }

    pub(super) fn of(item: &TestItem) -> Self {
        Self {
            id: item.id.clone(),
            label: item.label.clone(),
            suite: item.kind == TestKind::Suite,
            parent: item.parent.clone(),
            file: item.file.clone(),
            line: item.line,
            ..Self::default()
        }
    }
}

/// A test file as the last scan saw it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct StoredFile {
    pub(super) context: String,
    pub(super) len: u64,
    /// Modification time in nanoseconds since the epoch (0 if unknown).
    pub(super) modified: u128,
    pub(super) ids: Vec<String>,
}

/// One project's file.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct StoredProject {
    pub(super) version: u32,
    pub(super) project: String,
    pub(super) root: PathBuf,
    #[serde(default)]
    pub(super) files: BTreeMap<String, StoredFile>,
    #[serde(default)]
    pub(super) nodes: Vec<StoredItem>,
    #[serde(default)]
    pub(super) coverage: Vec<CoverageRecord>,
}

/// The store file of a project.
pub(super) fn path_for(dir: &Path, project: &str, root: &Path) -> PathBuf {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in root
        .to_string_lossy()
        .bytes()
        .chain([0])
        .chain(project.bytes())
    {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    dir.join(format!("{h:016x}.json"))
}

pub(super) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Read a project's file (on a worker). A missing, unreadable, oversized
/// or foreign file gives `None`; results older than `days` are dropped.
pub(super) fn read(path: &Path, project: &str, root: &Path, days: u32) -> Option<StoredProject> {
    let (bytes, _) = crate::fsio::read_bounded(path, MAX_STORE_BYTES).ok()?;
    let mut stored: StoredProject = serde_json::from_slice(&bytes).ok()?;
    if stored.version != STORE_VERSION || stored.project != project || stored.root != root {
        return None;
    }
    unpack(&mut stored);
    retain(&mut stored, days, now_secs());
    Some(stored)
}

/// Stands for the revision of the result before it. Many results in a row
/// have the same one.
const SAME: &str = "=";

fn pack(stored: &mut StoredProject) {
    for node in &mut stored.nodes {
        for n in (1..node.records.len()).rev() {
            let (before, rest) = node.records.split_at_mut(n);
            if rest[0].revision.is_some() && rest[0].revision == before[n - 1].revision {
                rest[0].revision = Some(SAME.to_owned());
            }
        }
    }
}

fn unpack(stored: &mut StoredProject) {
    for node in &mut stored.nodes {
        let mut last: Option<String> = None;
        for r in &mut node.records {
            if r.revision.as_deref() == Some(SAME) {
                r.revision.clone_from(&last);
            }
            last.clone_from(&r.revision);
        }
    }
}

/// The file's content, at most `most` bytes where that is possible: a larger
/// one would not be read again, and all results would be lost. Every test
/// keeps its newest results.
fn to_bytes(mut stored: StoredProject, most: usize) -> serde_json::Result<Vec<u8>> {
    let mut keep = MAX_RECORDS;
    loop {
        // What is cut may hold the revision that later ones refer to.
        pack(&mut stored);
        let bytes = serde_json::to_vec(&stored)?;
        if bytes.len() <= most || keep <= 1 {
            return Ok(bytes);
        }
        unpack(&mut stored);
        keep /= 2;
        for node in &mut stored.nodes {
            let cut = node.records.len().saturating_sub(keep);
            node.records.drain(..cut);
            for case in &mut node.cases {
                let cut = case.results.len().saturating_sub(keep);
                case.results.drain(..cut);
            }
        }
    }
}

/// Drop results and coverage totals older than `days` (all of them for
/// `0`), and cut lists to their bounds.
pub(super) fn retain(stored: &mut StoredProject, days: u32, now: u64) {
    let oldest = now.saturating_sub(u64::from(days) * 86_400);
    for node in &mut stored.nodes {
        if days == 0 {
            node.records.clear();
            node.message = None;
        }
        node.records.retain(|r| r.at >= oldest);
        let cut = node.records.len().saturating_sub(MAX_RECORDS);
        node.records.drain(..cut);
        if node.records.is_empty() {
            node.cases.clear();
        }
        if let Some(m) = &mut node.message {
            truncate(m, MAX_MESSAGE);
        }
    }
    if days == 0 {
        stored.coverage.clear();
    }
    stored.coverage.retain(|c| c.at >= oldest);
    let cut = stored.coverage.len().saturating_sub(MAX_COVERAGE_RECORDS);
    stored.coverage.drain(..cut);
}

fn truncate(s: &mut String, max: usize) {
    if s.len() > max {
        let mut end = max;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
}

/// A file's size and modification time, for reuse checks.
pub(super) fn file_stamp(path: &Path) -> Option<(u64, u128)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Some((meta.len(), modified))
}

/// Source and build files that make up a code stamp: names that run code
/// or describe the build, never outputs, caches or hidden folders.
const STAMP_EXTENSIONS: &[&str] = &[
    "rs", "py", "pyi", "js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts", "vue", "svelte",
    "java", "kt", "kts", "groovy", "gradle", "scala", "cs", "fs", "vb", "csproj", "fsproj",
    "vbproj", "props", "targets", "sln", "slnx", "c", "cc", "cpp", "cxx", "h", "hh", "hpp", "hxx",
    "ipp", "inl", "cmake", "go",
];
const STAMP_NAMES: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "pyproject.toml",
    "setup.cfg",
    "requirements.txt",
    "package.json",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "tsconfig.json",
    "pom.xml",
    "CMakeLists.txt",
    "CMakePresets.json",
    "global.json",
    "conftest.py",
];

fn stamped(path: &str) -> bool {
    if path.split('/').any(|c| c.starts_with('.')) {
        return false;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    STAMP_NAMES.contains(&name)
        || name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| STAMP_EXTENSIONS.contains(&ext))
}

/// The code stamp of the project at `root` (on a worker): `None` when the
/// listing was cut short or cancelled, so no comparison is ever made from
/// a partial view.
pub(super) fn code_stamp(
    root: &Path,
    limits: &SnapshotLimits,
    cancel: &CancelToken,
) -> Option<u64> {
    let snapshot = WorkspaceSnapshot::scan(root, limits, cancel).ok()?;
    if snapshot.truncated {
        return None;
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    let mut files = 0usize;
    for entry in snapshot
        .entries
        .iter()
        .filter(|e| !e.is_dir && stamped(&e.path))
    {
        cancel.check().ok()?;
        files += 1;
        if files > MAX_STAMP_FILES {
            return None;
        }
        let (len, modified) = file_stamp(&root.join(&entry.path)).unwrap_or((0, 0));
        mix(entry.path.as_bytes());
        mix(&[0]);
        mix(&len.to_le_bytes());
        mix(&modified.to_le_bytes());
    }
    Some(h)
}

// ---- the writer --------------------------------------------------------------------

#[derive(Default)]
struct Mailbox {
    /// Latest content per file; older content for the same file is
    /// replaced (only the newest state matters).
    jobs: BTreeMap<PathBuf, StoredProject>,
    busy: bool,
    closing: bool,
    error: Option<String>,
    written: u64,
}

#[derive(Default)]
struct Shared {
    mailbox: Mutex<Mailbox>,
    wake: Condvar,
}

/// The writer thread, started on the first write.
#[derive(Default)]
pub(super) struct Writer {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for Writer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Writer").finish_non_exhaustive()
    }
}

impl Writer {
    pub(super) fn post(&mut self, path: PathBuf, stored: StoredProject) {
        if self.thread.is_none() {
            let shared = Arc::clone(&self.shared);
            self.thread = std::thread::Builder::new()
                .name("sorite-test-history".into())
                .spawn(move || write_loop(shared))
                .ok();
        }
        let mut m = self
            .shared
            .mailbox
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        m.jobs.insert(path, stored);
        self.shared.wake.notify_all();
    }

    /// Wait until everything posted is written (bounded by the writes).
    pub(super) fn flush(&self) {
        if self.thread.is_none() {
            return;
        }
        let mut m = self
            .shared
            .mailbox
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        while !m.jobs.is_empty() || m.busy {
            let (next, _) = self
                .shared
                .wake
                .wait_timeout(m, Duration::from_secs(5))
                .unwrap_or_else(|e| e.into_inner());
            m = next;
        }
    }

    pub(super) fn status(&self) -> (u64, Option<String>) {
        let m = self
            .shared
            .mailbox
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        (m.written, m.error.clone())
    }

    pub(super) fn close(&mut self) {
        self.flush();
        {
            let mut m = self
                .shared
                .mailbox
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            m.closing = true;
            self.shared.wake.notify_all();
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn write_loop(shared: Arc<Shared>) {
    loop {
        let job = {
            let mut m = shared.mailbox.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(key) = m.jobs.keys().next().cloned() {
                    let stored = m.jobs.remove(&key).expect("listed");
                    m.busy = true;
                    break Some((key, stored));
                }
                if m.closing {
                    break None;
                }
                m = shared.wake.wait(m).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some((path, stored)) = job else {
            return;
        };
        let result = to_bytes(stored, MAX_STORE_BYTES)
            .map_err(|e| e.to_string())
            .and_then(|bytes| write_private(&path, &bytes).map_err(|e| crate::fsio::describe(&e)));
        let mut m = shared.mailbox.lock().unwrap_or_else(|e| e.into_inner());
        m.busy = false;
        match result {
            Ok(()) => {
                m.written += 1;
                m.error = None;
            }
            Err(e) => {
                log::warn!("could not save the test history: {e}");
                m.error = Some(e);
            }
        }
        shared.wake.notify_all();
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        crate::fsio::replace_private_file(path, bytes)
    }
    #[cfg(not(unix))]
    {
        crate::fsio::replace_owned_file(path, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(status: TestStatus, at: u64, code: Option<u64>) -> TestRecord {
        TestRecord {
            status,
            duration_ms: None,
            at,
            code,
            run: None,
            revision: None,
            with: None,
            message: None,
        }
    }

    #[test]
    fn a_large_history_keeps_its_newest_results() {
        use TestStatus::{Failed, Passed};
        let node = |n: u64| {
            let mut item = StoredItem::of(&TestItem::test(format!("t{n}"), "t", None));
            item.records = (0..50).map(|at| rec(Passed, at, Some(n))).collect();
            for (at, r) in item.records.iter_mut().enumerate() {
                let revision = if at < 30 { "a" } else { "b" };
                r.revision = Some(revision.repeat(40));
            }
            item.records[49].status = Failed;
            item
        };
        let stored = StoredProject {
            version: STORE_VERSION,
            nodes: (0..20).map(node).collect(),
            ..Default::default()
        };
        let whole = to_bytes(stored.clone(), usize::MAX).unwrap();
        let mut back: StoredProject = serde_json::from_slice(&whole).unwrap();
        unpack(&mut back);
        for (now, before) in back.nodes.iter().zip(&stored.nodes) {
            assert_eq!(now.records, before.records);
        }

        let most = whole.len() / 3;
        let less = to_bytes(stored.clone(), most).unwrap();
        assert!(less.len() <= most);
        let mut back: StoredProject = serde_json::from_slice(&less).unwrap();
        unpack(&mut back);
        for (now, before) in back.nodes.iter().zip(&stored.nodes) {
            let n = now.records.len();
            assert!((5..25).contains(&n), "{n}");
            assert_eq!(now.records, before.records[50 - n..]);
        }
        // Even what cannot be made small enough is written.
        assert!(!to_bytes(stored, 10).unwrap().is_empty());
    }

    #[test]
    fn flaky_needs_a_flip_on_the_same_code() {
        use TestStatus::*;
        // Passed then failed, but on different code: a regression, not flaky.
        assert_eq!(
            flaky_of(&[rec(Passed, 1, Some(1)), rec(Failed, 2, Some(2))]),
            None
        );
        // Without stamps nothing is known.
        assert_eq!(
            flaky_of(&[rec(Passed, 1, None), rec(Failed, 2, None)]),
            None
        );
        // Skipped and unknown results are no evidence.
        assert_eq!(
            flaky_of(&[rec(Passed, 1, Some(1)), rec(Skipped, 2, Some(1))]),
            None
        );
        let f = flaky_of(&[
            rec(Passed, 1, Some(7)),
            rec(Failed, 2, Some(7)),
            rec(Failed, 3, Some(8)),
            rec(Passed, 4, Some(7)),
        ])
        .unwrap();
        assert_eq!((f.flips, f.runs, f.code, f.last_at), (2, 3, 7, 4));
    }

    #[test]
    fn retention_drops_old_results_and_keeps_the_bounds() {
        let mut stored = StoredProject::default();
        stored.nodes.push(StoredItem {
            records: (0..80)
                .map(|i| rec(TestStatus::Passed, 1_000_000 + i, None))
                .collect(),
            message: Some("é".repeat(MAX_MESSAGE)),
            ..StoredItem::default()
        });
        stored.coverage = (0..30)
            .map(|i| CoverageRecord {
                at: 1_000_000 + i,
                lines: (1, 2),
                branches: (0, 0),
                functions: (0, 0),
                files: 1,
                stale_files: 0,
            })
            .collect();
        retain(&mut stored, 1, 1_000_000 + 86_400 + 40);
        assert_eq!(
            stored.nodes[0].records.len(),
            40,
            "older than a day dropped"
        );
        assert_eq!(stored.coverage.len(), 0);
        assert!(stored.nodes[0].message.as_ref().unwrap().len() <= MAX_MESSAGE);
        let mut again = stored.clone();
        again.nodes[0].records = (0..80)
            .map(|i| rec(TestStatus::Passed, 5 + i, None))
            .collect();
        retain(&mut again, 30, 100);
        assert_eq!(again.nodes[0].records.len(), MAX_RECORDS);
        retain(&mut again, 0, 100);
        assert!(again.nodes[0].records.is_empty() && again.nodes[0].message.is_none());
    }

    #[test]
    fn stamps_follow_source_files_not_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::create_dir_all(root.join(".pytest_cache")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn a() {}").unwrap();
        let limits = SnapshotLimits {
            max_depth: 8,
            ..SnapshotLimits::default()
        };
        let cancel = CancelToken::new();
        let first = code_stamp(root, &limits, &cancel).unwrap();
        std::fs::write(root.join("target/out.rs"), "x").unwrap();
        std::fs::write(root.join(".pytest_cache/v"), "x").unwrap();
        std::fs::write(root.join("junit.xml"), "<x/>").unwrap();
        assert_eq!(code_stamp(root, &limits, &cancel), Some(first));
        std::fs::write(root.join("src/lib.rs"), "fn a() { 1; }").unwrap();
        assert_ne!(code_stamp(root, &limits, &cancel), Some(first));
        let tiny = SnapshotLimits {
            max_entries: 1,
            ..limits
        };
        assert_eq!(
            code_stamp(root, &tiny, &cancel),
            None,
            "a cut listing has no stamp"
        );
    }
}
