//! The coordinator thread (P4-004): takes work from the [`Scheduler`] under
//! the [`Governor`]'s budget, reads and indexes files on a bounded set of
//! scoped workers, and commits outputs and checkpoints to the index store.
//!
//! **Checkpoints.** The `sorite.index.files` family keeps, per file, the
//! stamp (size and modification time) it was indexed at and the schemas of
//! the indexers that ran; per folder, the names it held. A folder is
//! reconciled by listing it and comparing: new and changed files are
//! indexed, missing ones forgotten, subfolders queued. Outputs are written
//! before stamps, so a kill between the two only repeats that batch; work
//! committed before a kill is never redone.
//!
//! **Bounds.** The queue, files per batch, bytes per batch, file size,
//! folder entries, depth, files per root and entries per file are all
//! limited; a limit that is hit is recorded in the status (never silent).
//!
//! **Waiting.** With nothing queued the thread blocks on its command
//! channel. While work waits behind typing or a pause it wakes on commands
//! or a short timer only; nothing is polled while idle.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, hash_map};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use crossbeam_channel::{Receiver, RecvTimeoutError, TryRecvError};
use ide_index_store::{Batch, FamilySpec, IndexStore, Snapshot, StoreError};

use super::governor::{Budget, Governor, Mode, Reason, SAMPLE_EVERY, Signals};
use super::platform;
use super::postings::{self, Changes, Forward};
use super::scheduler::{Priority, Scheduler, Work};
use crate::workspace_fs::{AccessError, EntryKind, RelPath, Visit, WalkBudget, WorkspaceFs};

/// Checkpoints: file stamps and folder listings.
pub const FILES_FAMILY: FamilySpec = FamilySpec {
    name: "sorite.index.files",
    schema: 2,
};

/// A file modified this close to when it was indexed may change again
/// within the same modification time; its stamp is not trusted to prove
/// it unchanged (the "racy" case), and it is indexed again.
const RACY: Duration = Duration::from_secs(2);
/// Later than [`RACY`] that freshly changed files are looked at again:
/// [`racy`] compares whole seconds, so a file changed early in a second is
/// racy for nearly one second more.
const WHOLE_SECOND: Duration = Duration::from_millis(1100);

/// Racy files remembered for confirmation at most.
const MAX_RACY_FILES: usize = 10_000;
/// Unreadable files tried again per session.
const MAX_RETRIED: usize = 10_000;
/// Stamps rewritten in one write when an indexer's outputs are discarded.
const OUTDATE_BATCH: usize = 4096;

/// What an indexer reads and writes. Invalidation is derived from it:
/// a file is indexed when its stamp or an indexer's schema changed, or
/// when a manifest the indexer names changed in a folder above it.
#[derive(Debug, Clone)]
pub struct IndexerSpec {
    /// Stable id (`sorite.text`); recorded with each file it indexed.
    pub id: &'static str,
    /// Where its outputs go; `schema` is its output version.
    pub family: FamilySpec,
    /// File extensions it reads (without the dot); empty means every file.
    pub extensions: &'static [&'static str],
    /// File names whose change makes its outputs below that folder stale
    /// (for example `Cargo.toml`, `Cargo.lock`).
    pub manifests: &'static [&'static str],
    /// Largest file it reads.
    pub max_file_bytes: usize,
    /// For an inverted index: where the coordinator keeps, per term, the
    /// files that contain it ([`super::postings`]). The indexer's entries
    /// are then terms (values ignored), and its family holds one forward
    /// entry per file.
    pub postings: Option<FamilySpec>,
}

impl IndexerSpec {
    /// Whether it reads the file at workspace-relative `rel`.
    pub fn reads(&self, rel: &str) -> bool {
        if self.extensions.is_empty() {
            return true;
        }
        let name = rel.rsplit('/').next().unwrap_or(rel);
        name.rsplit_once('.')
            .is_some_and(|(_, ext)| self.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)))
    }
}

/// One index. Pure with respect to its inputs: the same path and bytes
/// always give the same entries, so results are reproducible and the
/// coordinator may run it on any worker. It runs no workspace code and
/// starts no process.
pub trait Indexer: Send + Sync + fmt::Debug {
    fn spec(&self) -> &IndexerSpec;

    /// Whether this index takes anything from the file `rel`. The spec
    /// goes by endings, so it may let more files through.
    fn wants(&self, rel: &str) -> bool {
        self.spec().reads(rel)
    }
    /// The store has reached [`IndexLimits::max_store_bytes`], or has room
    /// again. For an indexer that can go on with less.
    fn set_full(&self, _full: bool) {}
    /// Whether it holds back because of that.
    fn full(&self) -> bool {
        false
    }
    /// Entries for one file: `(key, value)` pairs, keys relative to the
    /// file (the coordinator prefixes them with the file's key).
    fn index(
        &self,
        rel: &str,
        bytes: &[u8],
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
    ) -> Result<(), String>;
}

/// The coordinator's limits. Functional bounds, not performance goals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexLimits {
    /// Items queued (files and folders); more are folded into their folder.
    pub max_queue: usize,
    /// Files indexed per root.
    pub max_files_per_root: usize,
    /// Folder depth below a root.
    pub max_depth: usize,
    /// Entries read from one folder.
    pub max_dir_entries: usize,
    /// Entries one indexer writes for one file.
    pub max_entries_per_file: usize,
    /// Size of the store's file from which the text index only notes
    /// further files, so that every search reads them.
    pub max_store_bytes: u64,
    /// Time an indexer may take on one file before it is reported slow.
    pub slow_file: Duration,
}

impl Default for IndexLimits {
    fn default() -> Self {
        Self {
            max_queue: 100_000,
            max_files_per_root: 500_000,
            max_depth: 64,
            max_dir_entries: 20_000,
            max_entries_per_file: 50_000,
            max_store_bytes: 2 * 1024 * 1024 * 1024,
            slow_file: Duration::from_secs(2),
        }
    }
}

/// A limit that was hit, shown to the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LimitHit {
    FileTooLarge,
    TooManyFiles,
    TooDeep,
    FolderTooLarge,
    TooManyEntries,
    Slow,
    Unreadable,
    IndexerFailed,
    IndexFull,
}

impl LimitHit {
    pub fn describe(self) -> &'static str {
        match self {
            LimitHit::FileTooLarge => "files over the size limit were not indexed",
            LimitHit::TooManyFiles => "the folder has more files than the index limit",
            LimitHit::TooDeep => "folders below the depth limit were not indexed",
            LimitHit::FolderTooLarge => "folders with too many entries were indexed in part",
            LimitHit::TooManyEntries => "files with too many entries were indexed in part",
            LimitHit::Slow => "files took long to index",
            LimitHit::Unreadable => "files could not be read",
            LimitHit::IndexFull => {
                "the text index has reached its size limit; each search reads these files"
            }
            LimitHit::IndexerFailed => "an indexer failed on some files",
        }
    }

    /// Whether the index lacks something because of it (`Slow` only
    /// reports time, the file was indexed; past the size limit a search
    /// finds the same and takes longer).
    pub fn incomplete(self) -> bool {
        !matches!(self, LimitHit::Slow | LimitHit::IndexFull)
    }
}

/// Most example paths kept per limit.
const MAX_EXAMPLES: usize = 10;

/// One limit's count and examples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitReport {
    pub hit: LimitHit,
    pub count: u64,
    pub examples: Vec<String>,
}

/// What the coordinator is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Working,
    /// Work waits: typing, a pause, Power Save Mode or low memory.
    Waiting,
    Stopped,
}

/// Paths of waiting work that the status names.
pub const MAX_WAITING: usize = 32;

/// The coordinator's status, read by the owner thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexingStatus {
    pub phase: Phase,
    pub mode: Mode,
    pub reason: Reason,
    pub queued: usize,
    /// The first of them, at most [`MAX_WAITING`], while work waits.
    pub waiting: Vec<PathBuf>,
    /// Files indexed this session.
    pub indexed: u64,
    /// Files found unchanged since their checkpoint.
    pub unchanged: u64,
    /// Folders reconciled.
    pub folders: u64,
    /// Files forgotten (deleted or now excluded).
    pub forgotten: u64,
    /// Queue items folded into their folder because the queue was full.
    pub coarsened: u64,
    pub limits: Vec<LimitReport>,
    /// Commands taken from the owner so far (with [`Ide::indexing_idle`]
    /// this tells "idle" from "not yet started on what was sent").
    pub commands: u64,
    /// Writes that recorded files looked at again after they had changed
    /// within moments of being read; one for each batch of files.
    pub confirmations: u64,
    /// Files that are still to be looked at again.
    pub to_confirm: usize,
    /// The store refused writes (another window, disk); the text says why.
    pub error: Option<String>,
    /// It takes no more until it is opened again, so nothing is read or
    /// indexed meanwhile.
    pub stopped_by: Option<StoreError>,
}

impl IndexingStatus {
    fn new() -> Self {
        Self {
            phase: Phase::Idle,
            mode: Mode::Normal,
            reason: Reason::None,
            queued: 0,
            waiting: Vec::new(),
            indexed: 0,
            unchanged: 0,
            folders: 0,
            forgotten: 0,
            coarsened: 0,
            limits: Vec::new(),
            commands: 0,
            confirmations: 0,
            to_confirm: 0,
            error: None,
            stopped_by: None,
        }
    }

    /// Whether some limit left the index incomplete.
    pub fn incomplete(&self) -> bool {
        self.limits.iter().any(|l| l.hit.incomplete())
    }

    /// Whether files wait to be indexed (shown as "Indexing").
    pub fn busy(&self) -> bool {
        self.queued > 0 || self.phase == Phase::Working
    }

    /// One line of progress: files indexed and still queued, and why it
    /// is slower or paused.
    pub fn progress_text(&self) -> String {
        let mut text = format!(
            "{} indexed, {} queued",
            files(self.indexed),
            files(self.queued as u64)
        );
        if self.reason != Reason::None && self.reason != Reason::Settling {
            let verb = if self.mode == Mode::Paused {
                "paused"
            } else {
                "slower"
            };
            text.push_str(&format!(" ({verb}: {})", self.reason.describe()));
        }
        text
    }

    /// The limits that left the index incomplete or slow, one line each,
    /// with an example path.
    pub fn limit_lines(&self) -> Vec<String> {
        self.limits
            .iter()
            .map(|l| {
                let mut line = format!("{}: {}", count(l.count), l.hit.describe());
                if let Some(example) = l.examples.first() {
                    line.push_str(&format!(" (for example {example})"));
                }
                line
            })
            .collect()
    }
}

fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn files(n: u64) -> String {
    if n == 1 {
        "1 file".into()
    } else {
        format!("{} files", count(n))
    }
}

/// Commands from the owner thread.
#[derive(Debug)]
pub(crate) enum Command {
    /// Files or folders changed on disk (watcher batch).
    Changed(Vec<PathBuf>),
    /// Work the person is waiting for, or near (the active document).
    Prioritise(Vec<PathBuf>, Priority),
    /// Reconcile a folder (a project root at `Project` priority, or a
    /// forced reindex for named indexers).
    Reconcile {
        folder: PathBuf,
        priority: Priority,
        force: BTreeSet<String>,
    },
    /// Reconcile every root (watcher overflow, trust change, focus).
    Rescan,
    /// Signals changed; decide again.
    Wake,
}

/// State shared between the owner and the coordinator thread.
pub(crate) struct Shared {
    pub(crate) signals: Mutex<Signals>,
    /// Bumped by the owner on every input, so a batch of background work
    /// stops taking files at once.
    pub(crate) input_seq: AtomicU64,
    pub(crate) cancel: AtomicBool,
    /// The command channel was full: reconcile everything instead.
    pub(crate) overflow: AtomicBool,
    pub(crate) status: Mutex<IndexingStatus>,
    /// Bumped when the status changed.
    pub(crate) status_version: AtomicU64,
    pub(crate) waker: Arc<dyn Fn() + Send + Sync>,
}

impl Shared {
    pub(crate) fn new(signals: Signals, waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            signals: Mutex::new(signals),
            input_seq: AtomicU64::new(0),
            cancel: AtomicBool::new(false),
            overflow: AtomicBool::new(false),
            status: Mutex::new(IndexingStatus::new()),
            status_version: AtomicU64::new(0),
            waker,
        }
    }
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Decides whether the coordinator visits a path (exclusions).
pub(crate) type Filter = Arc<dyn Fn(&Path, bool) -> bool + Send + Sync>;

struct Root {
    path: PathBuf,
    id: [u8; 8],
    fs: Arc<WorkspaceFs>,
}

/// FNV-1a: stable across builds (the key prefix must not change).
pub(super) fn root_id(path: &Path) -> [u8; 8] {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h.to_be_bytes()
}

fn key(root: &Root, tag: u8, rel: &str) -> Vec<u8> {
    let mut k = Vec::with_capacity(9 + rel.len());
    k.extend_from_slice(&root.id);
    k.push(tag);
    k.extend_from_slice(rel.as_bytes());
    k
}

fn file_key(root: &Root, rel: &str) -> Vec<u8> {
    key(root, b'F', rel)
}

/// The mark that a root's listings are complete.
pub(super) fn complete_key(root: &[u8; 8]) -> Vec<u8> {
    let mut k = root.to_vec();
    k.push(b'C');
    k
}

fn dir_key(root: &Root, rel: &str) -> Vec<u8> {
    key(root, b'D', rel)
}

fn outputs_prefix(file_key: &[u8]) -> Vec<u8> {
    let mut p = file_key.to_vec();
    p.push(0);
    p
}

/// How many files of `root` the index holds.
fn files_held(store: &IndexStore, root: &Root) -> usize {
    let mut count = 0;
    let _ = store.read(&FILES_FAMILY).and_then(|s| {
        s.visit_prefix(&file_key(root, ""), &mut |_, _| {
            count += 1;
            true
        })
    });
    count
}

/// A file's state at its checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileState {
    Indexed = 0,
    TooLarge = 1,
    Unreadable = 2,
    Failed = 3,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: (i64, u32),
    state: FileState,
    /// `(indexer id, schema)` of the indexers that ran.
    indexers: Vec<(String, u32)>,
    /// Modified within [`RACY`] of being indexed.
    racy: bool,
    /// FNV-1a of the bytes indexed: a racy stamp is confirmed by reading
    /// the file again once the window has passed, without re-indexing.
    hash: u64,
}

/// FNV-1a over file bytes.
fn content_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Whether a modification time is within [`RACY`] of now.
fn racy(modified: (i64, u32)) -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    modified.0 + RACY.as_secs() as i64 >= now
}

impl Stamp {
    fn encode(&self) -> Vec<u8> {
        let mut v = vec![2u8];
        v.extend_from_slice(&self.size.to_le_bytes());
        v.extend_from_slice(&self.modified.0.to_le_bytes());
        v.extend_from_slice(&self.modified.1.to_le_bytes());
        v.push(self.state as u8);
        v.push(self.indexers.len().min(255) as u8);
        for (id, schema) in self.indexers.iter().take(255) {
            let id = &id.as_bytes()[..id.len().min(255)];
            v.push(id.len() as u8);
            v.extend_from_slice(id);
            v.extend_from_slice(&schema.to_le_bytes());
        }
        v.push(u8::from(self.racy));
        v.extend_from_slice(&self.hash.to_le_bytes());
        v
    }

    fn decode(v: &[u8]) -> Option<Self> {
        let mut r = v.get(1..)?;
        if v.first() != Some(&2) {
            return None;
        }
        let mut take = |n: usize| -> Option<&[u8]> {
            let (a, b) = r.split_at_checked(n)?;
            r = b;
            Some(a)
        };
        let size = u64::from_le_bytes(take(8)?.try_into().ok()?);
        let secs = i64::from_le_bytes(take(8)?.try_into().ok()?);
        let nanos = u32::from_le_bytes(take(4)?.try_into().ok()?);
        let state = match take(1)?[0] {
            0 => FileState::Indexed,
            1 => FileState::TooLarge,
            2 => FileState::Unreadable,
            _ => FileState::Failed,
        };
        let n = take(1)?[0] as usize;
        let mut indexers = Vec::with_capacity(n);
        for _ in 0..n {
            let len = take(1)?[0] as usize;
            let id = String::from_utf8(take(len)?.to_vec()).ok()?;
            let schema = u32::from_le_bytes(take(4)?.try_into().ok()?);
            indexers.push((id, schema));
        }
        let racy = take(1)?[0] != 0;
        let hash = u64::from_le_bytes(take(8)?.try_into().ok()?);
        Some(Self {
            size,
            modified: (secs, nanos),
            state,
            indexers,
            racy,
            hash,
        })
    }
}

/// Whether indexer `id` (at `schema`) covers the file `rel` of the root
/// with id `root`, and the file is unchanged on disk since: its stamp says
/// indexed, by that indexer, not racy, and size and modification time are
/// the disk's. A query may then trust the index for it.
pub(super) fn covered_and_unchanged(
    files: &Snapshot,
    root: &[u8; 8],
    rel: &str,
    abs: &Path,
    id: &str,
    schema: u32,
) -> bool {
    let mut k = Vec::with_capacity(9 + rel.len());
    k.extend_from_slice(root);
    k.push(b'F');
    k.extend_from_slice(rel.as_bytes());
    let Some(stamp) = files.get(&k).ok().flatten().and_then(|v| Stamp::decode(&v)) else {
        return false;
    };
    stamp.state == FileState::Indexed
        && !stamp.racy
        && stamp.indexers.iter().any(|(i, s)| i == id && *s == schema)
        && disk_stamp(abs) == Some((stamp.size, stamp.modified))
}

/// Size and modification time without following a link; `None` for a
/// link, a folder or a missing file.
fn disk_stamp(path: &Path) -> Option<(u64, (i64, u32))> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let modified = meta
        .modified()
        .ok()
        .map_or((0, 0), |t| match t.duration_since(UNIX_EPOCH) {
            Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
            Err(e) => (
                -(e.duration().as_secs() as i64),
                e.duration().subsec_nanos(),
            ),
        });
    Some((meta.len(), modified))
}

/// A folder listing at its checkpoint: `f` or `d` then the name, `\0`
/// separated.
fn encode_listing(files: &[String], dirs: &[String]) -> Vec<u8> {
    let mut v = Vec::new();
    for (tag, names) in [(b'f', files), (b'd', dirs)] {
        for name in names {
            v.push(tag);
            v.extend_from_slice(name.as_bytes());
            v.push(0);
        }
    }
    v
}

pub(super) fn decode_listing(v: &[u8]) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut files = BTreeSet::new();
    let mut dirs = BTreeSet::new();
    for part in v.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let name = String::from_utf8_lossy(&part[1..]).into_owned();
        match part[0] {
            b'f' => files.insert(name),
            _ => dirs.insert(name),
        };
    }
    (files, dirs)
}

fn join_rel(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

fn abs_of(root: &Root, rel: &str) -> PathBuf {
    let mut p = root.path.clone();
    if !rel.is_empty() {
        p.extend(rel.split('/'));
    }
    p
}

/// One indexer's entries for one file.
type Entries = Vec<(Vec<u8>, Vec<u8>)>;

/// A file to index.
struct Item {
    root: usize,
    rel: String,
    stamp: (u64, (i64, u32)),
    /// The index holds the file already, from an earlier reading.
    known: bool,
}

enum Outcome {
    Indexed {
        outputs: Vec<(usize, Entries)>,
        indexers: Vec<(String, u32)>,
        hash: u64,
    },
    Skipped(FileState),
    Gone,
}

/// The newest files that were queued without being known: a save's
/// temporary file can be one of them. The report that it went can be missing
/// (Windows keeps a name for a moment while its file is being removed), and
/// then it would wait in the queue for nothing. So they are looked at again
/// with the next change, and once after the last one.
#[derive(Default)]
struct Passing(std::collections::VecDeque<PathBuf>);

/// How long after the last change its new files are looked at again.
const LOOK_AGAIN: Duration = Duration::from_millis(500);

impl Passing {
    /// Few, because each costs a look per change.
    const MAX: usize = 8;

    fn add(&mut self, path: PathBuf) {
        self.0.retain(|p| *p != path);
        if self.0.len() == Self::MAX {
            self.0.pop_front();
        }
        self.0.push_back(path);
    }

    /// Those that are gone now.
    fn went(&mut self) -> Vec<PathBuf> {
        let mut went = Vec::new();
        self.0.retain(|path| {
            let there = std::fs::symlink_metadata(path).is_ok();
            if !there {
                went.push(path.clone());
            }
            there
        });
        went
    }
}

pub(crate) struct Coordinator {
    roots: Vec<Root>,
    indexers: Vec<Arc<dyn Indexer>>,
    store: Arc<IndexStore>,
    filter: Filter,
    limits: IndexLimits,
    rx: Receiver<Command>,
    shared: Arc<Shared>,
    sched: Scheduler,
    governor: Governor,
    sampled: Option<Instant>,
    status: IndexingStatus,
    limit_hits: BTreeMap<LimitHit, (u64, Vec<String>)>,
    /// Files the index holds, by root; a root is counted when its first
    /// new file comes.
    files_per_root: HashMap<usize, usize>,
    last_publish: Option<Instant>,
    published: Option<(Phase, Mode)>,
    /// Whether the listings were marked complete since the last work.
    listed: bool,
    /// A folder limit left listings out since the last full rescan.
    gaps: bool,
    /// Racy files to confirm after [`RACY`], and when the last was noted.
    racy_files: Vec<PathBuf>,
    /// Stamps found right after their racy window, not written yet.
    confirmed: Batch,
    /// Files recorded as unreadable that were tried again this session.
    retried: HashSet<PathBuf>,
    passing: Passing,
    /// New files wait that were not looked at again since.
    look_again: bool,
    racy_since: Option<Instant>,
    /// The coordinator this one replaces: waited for on this thread
    /// before anything is written.
    previous: Vec<std::thread::JoinHandle<()>>,
    /// Families discarded before the first rescan (an indexer turned off
    /// or on).
    reset: Vec<FamilySpec>,
}

impl Coordinator {
    pub(crate) fn new(
        roots: &[PathBuf],
        indexers: Vec<Arc<dyn Indexer>>,
        store: Arc<IndexStore>,
        filter: Filter,
        limits: IndexLimits,
        rx: Receiver<Command>,
        shared: Arc<Shared>,
    ) -> Self {
        let roots = roots
            .iter()
            .filter_map(|p| {
                Some(Root {
                    id: root_id(p),
                    fs: Arc::new(WorkspaceFs::open(p).ok()?),
                    path: p.clone(),
                })
            })
            .collect();
        let sched = Scheduler::new(limits.max_queue);
        Self {
            roots,
            indexers,
            store,
            filter,
            limits,
            rx,
            shared,
            sched,
            governor: Governor::new(),
            sampled: None,
            status: IndexingStatus::new(),
            limit_hits: BTreeMap::new(),
            files_per_root: HashMap::new(),
            last_publish: None,
            published: None,
            listed: false,
            gaps: false,
            racy_files: Vec::new(),
            confirmed: Batch::new(),
            retried: HashSet::new(),
            passing: Passing::default(),
            look_again: false,
            racy_since: None,
            previous: Vec::new(),
            reset: Vec::new(),
        }
    }

    /// Wait for `previous` and discard `reset` before indexing.
    pub(crate) fn replacing(
        mut self,
        previous: Vec<std::thread::JoinHandle<()>>,
        reset: Vec<FamilySpec>,
    ) -> Self {
        self.previous = previous;
        self.reset = reset;
        self
    }

    /// The store did not take or give something. After an error of the disk
    /// it refuses everything until it is opened again, and in a second
    /// window it never writes: going on would read every file for nothing.
    fn refused(&mut self, why: StoreError) {
        self.status.error = Some(why.to_string());
        if matches!(
            why,
            StoreError::Full | StoreError::Io(_) | StoreError::ReadOnly
        ) {
            self.status.stopped_by.get_or_insert(why);
        }
    }

    fn cancelled(&self) -> bool {
        self.shared.cancel.load(Ordering::Relaxed)
    }

    pub(crate) fn run(mut self) {
        for previous in std::mem::take(&mut self.previous) {
            let _ = previous.join();
        }
        // The indexers whose families are discarded read every file again.
        // The stamps lose their names first, so a session that ends in
        // between leaves nothing that looks done.
        let reset = std::mem::take(&mut self.reset);
        let force: BTreeSet<String> = self
            .indexers
            .iter()
            .filter(|i| {
                let spec = i.spec();
                reset
                    .iter()
                    .any(|f| *f == spec.family || Some(*f) == spec.postings)
            })
            .map(|i| i.spec().id.to_owned())
            .collect();
        for ri in 0..self.roots.len() {
            self.outdate(ri, "", &force);
        }
        // Forward entries first: a file is covered only with both.
        for family in &reset {
            if let Err(e) = self.store.reset(family) {
                self.refused(e);
            }
        }
        for root in &self.roots {
            self.sched.push(
                Work::Reconcile {
                    folder: root.path.clone(),
                    force: BTreeSet::new(),
                },
                Priority::Background,
            );
        }
        loop {
            if self.cancelled() {
                break;
            }
            if self.status.stopped_by.is_some() {
                self.shared.overflow.store(false, Ordering::Relaxed);
                self.sched = Scheduler::new(self.limits.max_queue);
                self.racy_files.clear();
                self.publish(Phase::Idle, true);
                match self.rx.recv() {
                    Ok(_) => self.status.commands += 1,
                    Err(_) => return self.stop(),
                }
                continue;
            }
            if self.shared.overflow.swap(false, Ordering::Relaxed) {
                self.rescan(Priority::Background);
            }
            loop {
                match self.rx.try_recv() {
                    Ok(cmd) => self.apply(cmd),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return self.stop(),
                }
            }
            if self.sched.is_empty() {
                // The mode follows the person's switches while idle too,
                // without platform readings (nothing is queued).
                let signals = locked(&self.shared.signals).clone();
                let budget = self.governor.decide(&signals, Instant::now());
                self.status.mode = budget.mode;
                self.status.reason = budget.reason;
                self.mark_listings();
                self.publish(Phase::Idle, true);
                // One timed wake confirms racy files; otherwise idle
                // waits for a command without polling.
                let due = self
                    .racy_since
                    .filter(|_| !self.racy_files.is_empty())
                    .map(|t| (t + RACY + WHOLE_SECOND).saturating_duration_since(Instant::now()));
                let got = match due {
                    None => self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(d) => self.rx.recv_timeout(d),
                };
                match got {
                    Ok(cmd) => self.apply(cmd),
                    Err(RecvTimeoutError::Timeout) => {
                        self.racy_since = None;
                        let mut files = std::mem::take(&mut self.racy_files);
                        files.sort();
                        files.dedup();
                        for path in files {
                            self.sched.push(Work::File(path), Priority::Background);
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => return self.stop(),
                }
                continue;
            }
            self.listed = false;
            let budget = self.budget();
            let Some((work, priority)) = self.sched.next(|p| budget.admits(p)) else {
                self.publish(Phase::Waiting, true);
                let wait = match (budget.mode, budget.reason) {
                    (Mode::Paused, Reason::PowerSave | Reason::PausedByPerson) => None,
                    (Mode::Paused, _) => Some(SAMPLE_EVERY),
                    _ => Some(Duration::from_millis(250)),
                };
                // One timed wake after a change, then no polling.
                let wait = if self.look_again {
                    Some(wait.map_or(LOOK_AGAIN, |w| w.min(LOOK_AGAIN)))
                } else {
                    wait
                };
                let got = match wait {
                    None => self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(d) => self.rx.recv_timeout(d),
                };
                match got {
                    Ok(cmd) => self.apply(cmd),
                    Err(RecvTimeoutError::Timeout) => {
                        self.look_again = false;
                        self.forget_passed();
                    }
                    Err(RecvTimeoutError::Disconnected) => return self.stop(),
                }
                continue;
            };
            self.publish(Phase::Working, false);
            match work {
                Work::File(path) => {
                    let mut paths = vec![path];
                    while paths.len() < budget.batch_files.max(1) {
                        match self.sched.next(|p| p == priority) {
                            Some((Work::File(p), _)) => paths.push(p),
                            Some((other, p)) => {
                                self.sched.push(other, p);
                                break;
                            }
                            None => break,
                        }
                    }
                    self.files(paths, priority, &budget);
                }
                Work::Reconcile { folder, force } => {
                    self.reconcile(&folder, &force, priority, &budget)
                }
            }
        }
        self.stop();
    }

    fn stop(&mut self) {
        self.publish(Phase::Stopped, true);
    }

    /// A racy stamp (the file changed within moments of being read) is
    /// trusted again once the window has passed and the bytes still hash
    /// the same; the stamp is rewritten without running the indexers.
    /// Within the window it counts as unchanged for the coordinator (the
    /// search prefilter never trusts it) and is checked again later.
    fn confirm_racy(&mut self, old: &Stamp, ri: usize, rel: &str) -> bool {
        let abs = abs_of(&self.roots[ri], rel);
        if racy(old.modified) {
            self.note_racy(abs);
            return true;
        }
        if old.state != FileState::Indexed {
            return true;
        }
        let root = &self.roots[ri];
        let cancel = || self.shared.cancel.load(Ordering::Relaxed);
        let limit = usize::try_from(old.size.saturating_add(1)).unwrap_or(usize::MAX);
        let same = root
            .fs
            .relative(&abs)
            .ok()
            .and_then(|r| root.fs.read(&r, limit, &cancel).ok())
            .is_some_and(|b| b.len() as u64 == old.size && content_hash(&b) == old.hash);
        if same {
            let clear = Stamp {
                size: old.size,
                modified: old.modified,
                state: old.state,
                indexers: old.indexers.clone(),
                racy: false,
                hash: old.hash,
            };
            let (key, value) = (file_key(root, rel), clear.encode());
            if self.confirmed.put(&key, &value).is_err() {
                self.write_confirmed();
                let _ = self.confirmed.put(&key, &value);
            }
        }
        same
    }

    /// Write the stamps that [`confirm_racy`](Self::confirm_racy) cleared,
    /// together: each write waits for the disk. Called before anything else
    /// is written about these files. Losing them only costs another look.
    fn write_confirmed(&mut self) {
        if !self.confirmed.is_empty() {
            let batch = std::mem::take(&mut self.confirmed);
            let _ = self.store.write(&FILES_FAMILY, &batch);
            self.status.confirmations += 1;
        }
    }

    /// Remember a racy file to confirm once its window has passed
    /// (bounded; past the bound, the next rescan confirms the rest).
    fn note_racy(&mut self, path: PathBuf) {
        if self.racy_files.len() < MAX_RACY_FILES {
            self.racy_files.push(path);
        }
        self.racy_since = Some(Instant::now());
    }

    /// With the queue drained, every root's listings describe its tree:
    /// mark them complete, so Quick Open can answer from them. A folder
    /// limit (depth, entries, unreadable) that left listings out removes
    /// the mark instead, until a full rescan finds none.
    fn mark_listings(&mut self) {
        if self.listed {
            return;
        }
        self.listed = true;
        let complete = !self.gaps && self.status.error.is_none();
        let mut batch = Batch::new();
        for root in &self.roots {
            let k = complete_key(&root.id);
            let r = if complete {
                batch.put(&k, &[])
            } else {
                batch.delete(&k)
            };
            if r.is_err() {
                return;
            }
        }
        if let Err(e) = self.store.write(&FILES_FAMILY, &batch) {
            self.refused(e);
        }
    }

    fn rescan(&mut self, priority: Priority) {
        self.gaps = false;
        for root in &self.roots {
            self.sched.push(
                Work::Reconcile {
                    folder: root.path.clone(),
                    force: BTreeSet::new(),
                },
                priority,
            );
        }
    }

    fn forget_passed(&mut self) {
        for path in self.passing.went() {
            self.sched.forget_file(&path);
        }
    }

    fn apply(&mut self, cmd: Command) {
        self.status.commands += 1;
        match cmd {
            Command::Changed(paths) => {
                self.forget_passed();
                for path in paths {
                    self.changed(path);
                }
            }
            Command::Prioritise(paths, priority) => {
                for path in paths {
                    if self.locate(&path).is_some() {
                        self.sched.push(Work::File(path), priority);
                    }
                }
            }
            Command::Reconcile {
                folder,
                priority,
                force,
            } => {
                if self.locate(&folder).is_some() {
                    self.sched.push(Work::Reconcile { folder, force }, priority);
                }
            }
            Command::Rescan => self.rescan(Priority::Background),
            Command::Wake => {}
        }
    }

    /// A watcher path: a folder is reconciled, a file indexed; a manifest
    /// also reconciles its folder for the indexers that name it.
    fn changed(&mut self, path: PathBuf) {
        if self.locate(&path).is_none() {
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let force: BTreeSet<String> = self
            .indexers
            .iter()
            .filter(|i| i.spec().manifests.iter().any(|m| *m == name))
            .map(|i| i.spec().id.to_owned())
            .collect();
        if !force.is_empty()
            && let Some(folder) = path.parent()
        {
            self.sched.push(
                Work::Reconcile {
                    folder: folder.to_path_buf(),
                    force,
                },
                Priority::Background,
            );
        }
        let meta = std::fs::symlink_metadata(&path);
        // Windows denies access to a name whose file is being removed, and
        // reports nothing more about it.
        let gone = meta.is_err();
        if meta.is_ok_and(|m| m.is_dir()) {
            self.sched.push(
                Work::Reconcile {
                    folder: path,
                    force: BTreeSet::new(),
                },
                Priority::Background,
            );
        } else {
            // A file, or something gone: the file path decides (a deleted
            // folder is found by its parent's reconciliation). A file that
            // came and went unseen, as every save's temporary file does,
            // leaves nothing to forget: queued, such names would pile up
            // for as long as background work is held back. One that was
            // still there when its first report was read is queued, and
            // forgotten with the report that it went.
            let recorded = self.recorded(&path);
            if !gone || recorded {
                if !recorded {
                    self.passing.add(path.clone());
                    self.look_again = true;
                }
                self.sched
                    .push(Work::File(path.clone()), Priority::Background);
            } else {
                self.sched.forget_file(&path);
            }
            if let Some(parent) = path.parent()
                && !parent.exists()
            {
                // Its folder went too.
                if let Some(grand) = parent.parent() {
                    self.sched.push(
                        Work::Reconcile {
                            folder: grand.to_path_buf(),
                            force: BTreeSet::new(),
                        },
                        Priority::Background,
                    );
                }
            }
        }
    }

    /// Whether the index holds something about the file. True when that
    /// cannot be told, so nothing stale is kept.
    fn recorded(&self, path: &Path) -> bool {
        let Some((ri, rel)) = self.locate(path) else {
            return false;
        };
        let fkey = file_key(&self.roots[ri], &rel);
        (self.store.read(&FILES_FAMILY))
            .and_then(|s| s.get(&fkey))
            .map_or(true, |v| v.is_some())
    }

    fn locate(&self, path: &Path) -> Option<(usize, String)> {
        let (i, root) = self
            .roots
            .iter()
            .enumerate()
            .filter(|(_, r)| path.starts_with(&r.path))
            .max_by_key(|(_, r)| r.path.as_os_str().len())?;
        let rest = path.strip_prefix(&root.path).ok()?;
        let mut parts = Vec::new();
        for c in rest.components() {
            match c {
                std::path::Component::Normal(s) => parts.push(s.to_str()?.to_owned()),
                _ => return None,
            }
        }
        Some((i, parts.join("/")))
    }

    fn budget(&mut self) -> Budget {
        let now = Instant::now();
        let mut signals = locked(&self.shared.signals).clone();
        let stale = self
            .sampled
            .is_none_or(|at| now.saturating_duration_since(at) >= SAMPLE_EVERY);
        if stale {
            platform::sample(&mut signals, self.store.dir());
            let mut shared = locked(&self.shared.signals);
            shared.memory = signals.memory;
            shared.on_battery = signals.on_battery;
            shared.thermal = signals.thermal;
            shared.disk_low = signals.disk_low;
            drop(shared);
            let full = self.store.file_bytes() >= self.limits.max_store_bytes;
            for indexer in &self.indexers {
                indexer.set_full(full);
            }
            self.sampled = Some(now);
        }
        let budget = self.governor.decide(&signals, now);
        self.status.mode = budget.mode;
        self.status.reason = budget.reason;
        budget
    }

    fn hit(&mut self, hit: LimitHit, rel: &str) {
        let entry = self.limit_hits.entry(hit).or_insert((0, Vec::new()));
        entry.0 += 1;
        if entry.1.len() < MAX_EXAMPLES && !entry.1.iter().any(|e| e == rel) {
            entry.1.push(rel.to_owned());
        }
    }

    /// Stop taking background files: input arrived, the session is
    /// cancelled, or a command waits.
    fn should_yield(&self, priority: Priority, seq: u64) -> bool {
        self.cancelled()
            || (!priority.interactive() && self.shared.input_seq.load(Ordering::Relaxed) != seq)
            || !self.rx.is_empty()
    }

    fn reconcile(
        &mut self,
        folder: &Path,
        force: &BTreeSet<String>,
        priority: Priority,
        budget: &Budget,
    ) {
        let Some((ri, rel)) = self.locate(folder) else {
            return;
        };
        if rel.split('/').filter(|s| !s.is_empty()).count() > self.limits.max_depth {
            self.gaps = true;
            self.hit(LimitHit::TooDeep, &rel);
            return;
        }
        if !rel.is_empty() && !(self.filter)(folder, true) {
            self.forget_tree(ri, &rel);
            return;
        }
        if !force.is_empty() {
            self.outdate(ri, &rel, force);
        }
        self.status.folders += 1;
        let root = &self.roots[ri];
        let fs = Arc::clone(&root.fs);
        let start = match fs.relative(folder) {
            Ok(r) => r,
            Err(_) => return,
        };
        let mut files = Vec::new();
        let mut dirs = Vec::new();
        let walk_budget = WalkBudget {
            max_entries: self.limits.max_dir_entries + 1,
            max_depth: 2,
            max_dir_entries: self.limits.max_dir_entries,
        };
        let cancel = || self.shared.cancel.load(Ordering::Relaxed);
        let listed = fs.walk(
            &start,
            &walk_budget,
            &cancel,
            &mut |path: &RelPath, kind| {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    match kind {
                        EntryKind::File => files.push(name.to_owned()),
                        EntryKind::Dir => dirs.push(name.to_owned()),
                    }
                }
                Visit::Skip
            },
        );
        let stop = match listed {
            Ok(stop) => stop,
            Err(AccessError::NotFound) => {
                self.forget_tree(ri, &rel);
                return;
            }
            Err(_) => {
                self.gaps = true;
                self.hit(LimitHit::Unreadable, &rel);
                return;
            }
        };
        if matches!(
            stop,
            Some(
                crate::workspace_fs::WalkStop::Entries | crate::workspace_fs::WalkStop::DirEntries
            )
        ) {
            self.gaps = true;
            self.hit(LimitHit::FolderTooLarge, &rel);
        }
        if matches!(stop, Some(crate::workspace_fs::WalkStop::Cancelled)) {
            return;
        }
        files.retain(|n| (self.filter)(&abs_of(&self.roots[ri], &join_rel(&rel, n)), false));
        dirs.retain(|n| (self.filter)(&abs_of(&self.roots[ri], &join_rel(&rel, n)), true));
        let snapshot = match self.store.read(&FILES_FAMILY) {
            Ok(s) => Some(s),
            Err(StoreError::Missing) => None,
            Err(e) => {
                self.refused(e);
                return;
            }
        };
        let root = &self.roots[ri];
        let dkey = dir_key(root, &rel);
        let (old_files, old_dirs) = snapshot
            .as_ref()
            .and_then(|s| s.get(&dkey).ok().flatten())
            .map(|v| decode_listing(&v))
            .unwrap_or_default();
        let now_files: BTreeSet<String> = files.iter().cloned().collect();
        let now_dirs: BTreeSet<String> = dirs.iter().cloned().collect();
        for gone in old_files.difference(&now_files) {
            self.forget_file(ri, &join_rel(&rel, gone));
        }
        for gone in old_dirs.difference(&now_dirs) {
            self.forget_tree(ri, &join_rel(&rel, gone));
        }
        let mut batch = Batch::new();
        let written = batch
            .put(&dkey, &encode_listing(&files, &dirs))
            .and_then(|()| self.store.write(&FILES_FAMILY, &batch));
        match written {
            Ok(()) => {}
            Err(StoreError::Limit(_)) => {
                // A listing too large to record is reconciled again next
                // time; nothing is lost.
                self.gaps = true;
                self.hit(LimitHit::FolderTooLarge, &rel);
            }
            Err(e) => {
                self.gaps = true;
                self.refused(e);
                return;
            }
        }
        for dir in &dirs {
            self.sched.push(
                Work::Reconcile {
                    folder: abs_of(&self.roots[ri], &join_rel(&rel, dir)),
                    force: BTreeSet::new(),
                },
                priority,
            );
        }
        let snapshot = self.store.read(&FILES_FAMILY).ok();
        let mut changed = Vec::new();
        for name in &files {
            let file_rel = join_rel(&rel, name);
            let abs = abs_of(&self.roots[ri], &file_rel);
            let Some(stamp) = disk_stamp(&abs) else {
                continue;
            };
            let old = snapshot
                .as_ref()
                .and_then(|s| s.get(&file_key(&self.roots[ri], &file_rel)).ok().flatten())
                .and_then(|v| Stamp::decode(&v));
            if self.unchanged(old.as_ref(), stamp, ri, &file_rel) {
                continue;
            }
            changed.push(Item {
                root: ri,
                rel: file_rel,
                stamp,
                known: old.is_some(),
            });
        }
        self.write_confirmed();
        let seq = self.shared.input_seq.load(Ordering::Relaxed);
        let mut rest = changed;
        while !rest.is_empty() {
            let take = budget.batch_files.max(1).min(rest.len());
            let chunk: Vec<Item> = rest.drain(..take).collect();
            let left = self.index_batch(chunk, priority, budget, seq);
            if !left.is_empty() || (!rest.is_empty() && self.should_yield(priority, seq)) {
                // Yield: the folder comes back later and its stamps say
                // what is still to do.
                self.sched.push(
                    Work::Reconcile {
                        folder: folder.to_path_buf(),
                        force: BTreeSet::new(),
                    },
                    priority,
                );
                return;
            }
            self.publish(Phase::Working, false);
        }
    }

    /// What the indexers `ids` wrote for the files below `rel` no longer
    /// counts: their names leave the stamps, and the reconciliation that
    /// follows finds the files by that. It holds however often the work
    /// is interrupted, by the person's input, a full batch or the end of
    /// the session; an order to read everything would begin anew each time.
    /// Not cut off by a shutdown itself: that would lose the rest.
    fn outdate(&mut self, ri: usize, rel: &str, ids: &BTreeSet<String>) {
        if ids.is_empty() {
            return;
        }
        let mut prefix = file_key(&self.roots[ri], rel);
        if !rel.is_empty() {
            prefix.push(b'/');
        }
        if let Err(e) = outdate(&self.store, Some(&prefix), ids) {
            self.refused(e);
        }
    }

    /// Whether the file is as its checkpoint says (and every indexer that
    /// reads it ran at its current schema). Limits recorded at the
    /// checkpoint are reported again.
    fn unchanged(
        &mut self,
        old: Option<&Stamp>,
        stamp: (u64, (i64, u32)),
        ri: usize,
        rel: &str,
    ) -> bool {
        let Some(old) = old else {
            return false;
        };
        if (old.size, old.modified) != stamp {
            return false;
        }
        if old.racy && !self.confirm_racy(old, ri, rel) {
            return false;
        }
        let wanted: Vec<(String, u32)> = self
            .indexers
            .iter()
            .filter(|i| i.spec().reads(rel))
            .map(|i| (i.spec().id.to_owned(), i.spec().family.schema))
            .collect();
        let same = match old.state {
            FileState::Indexed => old.indexers == wanted,
            // Not indexed: retried only when the file or the indexers change.
            _ => {
                let ids: Vec<&str> = wanted.iter().map(|(i, _)| i.as_str()).collect();
                old.indexers.iter().map(|(i, _)| i.as_str()).eq(ids) || old.indexers.is_empty()
            }
        };
        // Whether a file can be read changes without the file changing, so
        // each session tries once.
        if same
            && old.state == FileState::Unreadable
            && self.retried.len() < MAX_RETRIED
            && self.retried.insert(abs_of(&self.roots[ri], rel))
        {
            return false;
        }
        if same {
            self.status.unchanged += 1;
            match old.state {
                FileState::TooLarge if lacks_large(&self.indexers, rel) => {
                    self.hit(LimitHit::FileTooLarge, rel)
                }
                FileState::TooLarge => {}
                FileState::Unreadable => self.hit(LimitHit::Unreadable, rel),
                FileState::Failed => self.hit(LimitHit::IndexerFailed, rel),
                FileState::Indexed => {}
            }
        }
        same
    }

    fn files(&mut self, paths: Vec<PathBuf>, priority: Priority, budget: &Budget) {
        let snapshot = self.store.read(&FILES_FAMILY).ok();
        let mut items = Vec::new();
        for path in paths {
            let Some((ri, rel)) = self.locate(&path) else {
                continue;
            };
            if rel.is_empty() {
                continue;
            }
            let meta = std::fs::symlink_metadata(&path);
            if meta.as_ref().is_ok_and(|m| m.is_dir()) {
                self.sched.push(
                    Work::Reconcile {
                        folder: path,
                        force: BTreeSet::new(),
                    },
                    priority,
                );
                continue;
            }
            let Some(stamp) = disk_stamp(&path).filter(|_| (self.filter)(&path, false)) else {
                self.forget_file(ri, &rel);
                continue;
            };
            let old = snapshot
                .as_ref()
                .and_then(|s| s.get(&file_key(&self.roots[ri], &rel)).ok().flatten())
                .and_then(|v| Stamp::decode(&v));
            if self.unchanged(old.as_ref(), stamp, ri, &rel) {
                continue;
            }
            if old.is_none() {
                // A new file: its folder's listing records it.
                if let Some(parent) = path.parent() {
                    self.sched.push(
                        Work::Reconcile {
                            folder: parent.to_path_buf(),
                            force: BTreeSet::new(),
                        },
                        Priority::Background,
                    );
                }
            }
            items.push(Item {
                root: ri,
                rel,
                stamp,
                known: old.is_some(),
            });
        }
        self.write_confirmed();
        let seq = self.shared.input_seq.load(Ordering::Relaxed);
        for item in self.index_batch(items, priority, budget, seq) {
            let path = abs_of(&self.roots[item.root], &item.rel);
            self.sched.push(Work::File(path), priority);
        }
    }

    /// Read and index `items` on up to `budget.workers` threads, this one
    /// among them, then commit outputs, then stamps. So one changed file
    /// starts no thread, and none is left when a batch ends. Returns the items not started
    /// because the batch yielded.
    fn index_batch(
        &mut self,
        mut items: Vec<Item>,
        priority: Priority,
        budget: &Budget,
        seq: u64,
    ) -> Vec<Item> {
        if items.is_empty() {
            return items;
        }
        // Files per root: a file that is read again is no further one.
        let mut kept = Vec::with_capacity(items.len());
        for item in items.drain(..) {
            if item.known {
                kept.push(item);
                continue;
            }
            let count = match self.files_per_root.entry(item.root) {
                hash_map::Entry::Occupied(e) => e.into_mut(),
                hash_map::Entry::Vacant(e) => {
                    e.insert(files_held(&self.store, &self.roots[item.root]))
                }
            };
            if *count >= self.limits.max_files_per_root {
                let rel = item.rel.clone();
                self.hit(LimitHit::TooManyFiles, &rel);
                continue;
            }
            *count += 1;
            kept.push(item);
        }
        let items = kept;
        let next = AtomicUsize::new(0);
        let budget_bytes = AtomicUsize::new(budget.batch_bytes.max(1));
        let results: Mutex<Vec<(usize, Outcome, Vec<LimitHit>)>> = Mutex::new(Vec::new());
        let workers = budget.workers.max(1).min(items.len());
        let shared = &self.shared;
        let roots = &self.roots;
        let indexers = &self.indexers;
        let limits = &self.limits;
        let stop = AtomicBool::new(false);
        let work = || {
            loop {
                if shared.cancel.load(Ordering::Relaxed)
                    || stop.load(Ordering::Relaxed)
                    || (!priority.interactive() && shared.input_seq.load(Ordering::Relaxed) != seq)
                {
                    stop.store(true, Ordering::Relaxed);
                    return;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else {
                    return;
                };
                let Some((outcome, hits)) = index_one(roots, indexers, limits, shared, item) else {
                    stop.store(true, Ordering::Relaxed);
                    return;
                };
                if let Outcome::Indexed { outputs, .. } = &outcome {
                    let bytes: usize = outputs
                        .iter()
                        .flat_map(|(_, e)| e.iter())
                        .map(|(k, v)| k.len() + v.len())
                        .sum::<usize>()
                        .max(item.stamp.0 as usize);
                    let before = budget_bytes.fetch_sub(
                        bytes.min(budget_bytes.load(Ordering::Relaxed)),
                        Ordering::Relaxed,
                    );
                    if before <= bytes {
                        // The batch's byte budget is spent.
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                locked(&results).push((i, outcome, hits));
            }
        };
        std::thread::scope(|scope| {
            for _ in 1..workers {
                scope.spawn(work);
            }
            work();
        });
        let mut results = results.into_inner().unwrap_or_else(|e| e.into_inner());
        results.sort_by_key(|(i, _, _)| *i);
        let done: BTreeSet<usize> = results.iter().map(|(i, _, _)| *i).collect();
        let mut left = Vec::new();
        let mut processed = Vec::new();
        for (i, item) in items.into_iter().enumerate() {
            if done.contains(&i) {
                processed.push(item);
            } else {
                left.push(item);
            }
        }
        for item in left.iter().filter(|i| !i.known) {
            if let Some(c) = self.files_per_root.get_mut(&item.root) {
                *c = c.saturating_sub(1);
            }
        }
        self.commit(&processed, results);
        left
    }

    fn commit(&mut self, items: &[Item], results: Vec<(usize, Outcome, Vec<LimitHit>)>) {
        // Outputs first, family by family.
        let mut stamps = Batch::new();
        let mut per_family: Vec<Batch> = self.indexers.iter().map(|_| Batch::new()).collect();
        let snapshots: Vec<Option<Snapshot>> = self
            .indexers
            .iter()
            .map(|i| self.store.read(&i.spec().family).ok())
            .collect();
        let mut forgotten = Vec::new();
        // Inverted indexes: postings snapshots and the changes to make.
        let posting_snaps: Vec<Option<Snapshot>> = self
            .indexers
            .iter()
            .map(|i| i.spec().postings.and_then(|f| self.store.read(&f).ok()))
            .collect();
        let mut changes: Vec<Changes> = self.indexers.iter().map(|_| Changes::default()).collect();
        for ((_, outcome, hits), item) in results.into_iter().zip(items) {
            for hit in hits {
                self.hit(hit, &item.rel);
            }
            let root = &self.roots[item.root];
            let fkey = file_key(root, &item.rel);
            let prefix = outputs_prefix(&fkey);
            // Old outputs go in every family (an indexer may no longer
            // read the file); an inverted index's forward entry is kept
            // aside to work out the difference.
            let mut old_forward: Vec<Option<Forward>> =
                self.indexers.iter().map(|_| None).collect();
            for (fi, snap) in snapshots.iter().enumerate() {
                if let Some(snap) = snap
                    && let Ok((old, _)) = snap.prefix(&prefix, usize::MAX)
                {
                    for (k, v) in old {
                        if self.indexers[fi].spec().postings.is_some() && k == prefix {
                            old_forward[fi] = Forward::decode(&v);
                        }
                        let _ = per_family[fi].delete(&k);
                    }
                }
            }
            let mut new_terms: Vec<Option<Vec<Vec<u8>>>> =
                self.indexers.iter().map(|_| None).collect();
            match outcome {
                Outcome::Gone => {
                    forgotten.push(fkey);
                }
                Outcome::Skipped(state) => {
                    let stamp = Stamp {
                        size: item.stamp.0,
                        modified: item.stamp.1,
                        racy: racy(item.stamp.1),
                        hash: 0,
                        state,
                        indexers: self
                            .indexers
                            .iter()
                            .filter(|i| i.spec().reads(&item.rel))
                            .map(|i| (i.spec().id.to_owned(), i.spec().family.schema))
                            .collect(),
                    };
                    let _ = stamps.put(&fkey, &stamp.encode());
                }
                Outcome::Indexed {
                    outputs,
                    indexers,
                    hash,
                } => {
                    for (fi, entries) in outputs {
                        if self.indexers[fi].spec().postings.is_some() {
                            let mut terms: Vec<Vec<u8>> = entries
                                .into_iter()
                                .map(|(k, _)| k)
                                .filter(|k| k.len() <= postings::MAX_TERM)
                                .collect();
                            terms.sort();
                            terms.dedup();
                            new_terms[fi] = Some(terms);
                            continue;
                        }
                        for (k, v) in entries {
                            let mut full = prefix.clone();
                            full.extend_from_slice(&k);
                            if per_family[fi].put(&full, &v).is_err() {
                                self.hit(LimitHit::TooManyEntries, &item.rel);
                                break;
                            }
                        }
                    }
                    let stamp = Stamp {
                        size: item.stamp.0,
                        modified: item.stamp.1,
                        racy: racy(item.stamp.1),
                        hash,
                        state: FileState::Indexed,
                        indexers,
                    };
                    if stamp.racy {
                        self.note_racy(abs_of(&self.roots[item.root], &item.rel));
                    }
                    if !stamp.indexers.is_empty() {
                        self.status.indexed += 1;
                    }
                    let _ = stamps.put(&fkey, &stamp.encode());
                }
            }
            // Inverted indexes: the file's terms moved from its old
            // forward entry to its new terms (none when gone, skipped or
            // not read by that indexer any more).
            let root_id = self.roots[item.root].id;
            for fi in 0..self.indexers.len() {
                if self.indexers[fi].spec().postings.is_none() {
                    continue;
                }
                let old = old_forward[fi].take();
                match new_terms[fi].take() {
                    Some(terms) => {
                        let slot = match &old {
                            Some(f) => f.slot,
                            None => changes[fi].allocate(posting_snaps[fi].as_ref(), &root_id),
                        };
                        let old_terms = old.map(|f| f.terms).unwrap_or_default();
                        changes[fi].update(&root_id, slot, Some(&item.rel), &old_terms, &terms);
                        let forward = Forward { slot, terms };
                        let _ = per_family[fi].put(&prefix, &forward.encode());
                    }
                    None => {
                        if let Some(f) = old {
                            changes[fi].update(&root_id, f.slot, None, &f.terms, &[]);
                        }
                    }
                }
            }
        }
        for (fi, batch) in per_family.iter().enumerate() {
            if let Some(family) = self.indexers[fi].spec().postings {
                let c = std::mem::take(&mut changes[fi]);
                if !c.is_empty()
                    && let Err(e) = c.apply(&self.store, &family)
                {
                    // Neither forward entries nor stamps are written: the
                    // files are indexed again.
                    self.refused(e);
                    return;
                }
            }
            if batch.is_empty() {
                continue;
            }
            if let Err(e) = self.store.write(&self.indexers[fi].spec().family, batch) {
                // Stamps are not written: the files are indexed again.
                self.refused(e);
                return;
            }
        }
        for key in forgotten {
            let _ = stamps.delete(&key);
            self.status.forgotten += 1;
        }
        if !stamps.is_empty()
            && let Err(e) = self.store.write(&FILES_FAMILY, &stamps)
        {
            self.refused(e);
            return;
        }
        self.status.error = None;
    }

    fn forget_file(&mut self, ri: usize, rel: &str) {
        let fkey = file_key(&self.roots[ri], rel);
        let had = self
            .store
            .read(&FILES_FAMILY)
            .ok()
            .and_then(|s| s.get(&fkey).ok().flatten())
            .is_some();
        if !had {
            return;
        }
        let prefix = outputs_prefix(&fkey);
        let root_id = self.roots[ri].id;
        for indexer in &self.indexers {
            let family = indexer.spec().family;
            if let Ok(snap) = self.store.read(&family)
                && let Ok((old, _)) = snap.prefix(&prefix, usize::MAX)
                && !old.is_empty()
            {
                let mut batch = Batch::new();
                for (k, v) in old {
                    // An inverted index takes the file out of its postings
                    // first (idempotent if this is cut short).
                    if let Some(pf) = indexer.spec().postings
                        && k == prefix
                        && let Some(f) = Forward::decode(&v)
                    {
                        let mut c = Changes::default();
                        c.update(&root_id, f.slot, None, &f.terms, &[]);
                        if c.apply(&self.store, &pf).is_err() {
                            return;
                        }
                    }
                    let _ = batch.delete(&k);
                }
                let _ = self.store.write(&family, &batch);
            }
        }
        let mut batch = Batch::new();
        let _ = batch.delete(&fkey);
        if self.store.write(&FILES_FAMILY, &batch).is_ok() {
            self.status.forgotten += 1;
            if let Some(c) = self.files_per_root.get_mut(&ri) {
                *c = c.saturating_sub(1);
            }
        }
    }

    /// Forget a folder that went away (or became excluded): its listing,
    /// its files' stamps and outputs, and its subfolders.
    fn forget_tree(&mut self, ri: usize, rel: &str) {
        let Ok(snap) = self.store.read(&FILES_FAMILY) else {
            return;
        };
        let root = &self.roots[ri];
        let mut dir_prefix = dir_key(root, rel);
        let mut file_prefix = file_key(root, rel);
        if !rel.is_empty() {
            file_prefix.push(b'/');
        }
        let files: Vec<String> = snap
            .prefix(&file_prefix, usize::MAX)
            .map(|(e, _)| e)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(k, _)| String::from_utf8(k[9..].to_vec()).ok())
            .collect();
        for file in files {
            self.forget_file(ri, &file);
        }
        let mut batch = Batch::new();
        let _ = batch.delete(&dir_prefix);
        if !rel.is_empty() {
            dir_prefix.push(b'/');
        }
        if let Ok((dirs, _)) = snap.prefix(&dir_prefix, usize::MAX) {
            for (k, _) in dirs {
                let _ = batch.delete(&k);
            }
        }
        let _ = self.store.write(&FILES_FAMILY, &batch);
    }

    /// Publish the status. Always on a phase or mode change (`now`), else
    /// at most twice a second.
    fn publish(&mut self, phase: Phase, force: bool) {
        let now = Instant::now();
        let changed = self.published != Some((phase, self.status.mode));
        if !force
            && !changed
            && self
                .last_publish
                .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(500))
        {
            return;
        }
        let stats = self.sched.stats();
        self.status.phase = phase;
        self.status.queued = stats.queued;
        self.status.to_confirm = self.racy_files.len();
        self.status.waiting = if phase == Phase::Waiting {
            self.sched.first(MAX_WAITING)
        } else {
            Vec::new()
        };
        self.status.coarsened = stats.coarsened;
        self.status.limits = self
            .limit_hits
            .iter()
            .map(|(hit, (count, examples))| LimitReport {
                hit: *hit,
                count: *count,
                examples: examples.clone(),
            })
            .collect();
        {
            let mut shared = locked(&self.shared.status);
            if *shared == self.status {
                self.last_publish = Some(now);
                return;
            }
            *shared = self.status.clone();
        }
        self.published = Some((phase, self.status.mode));
        self.last_publish = Some(now);
        self.shared.status_version.fetch_add(1, Ordering::Relaxed);
        (self.shared.waker)();
    }
}

/// Take the indexers `ids` out of the stamps of the files whose key starts
/// with `prefix`, or of all files.
pub(super) fn outdate(
    store: &IndexStore,
    prefix: Option<&[u8]>,
    ids: &BTreeSet<String>,
) -> Result<(), StoreError> {
    let snap = match store.read(&FILES_FAMILY) {
        Ok(snap) => snap,
        Err(StoreError::Missing) => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut batch = Batch::new();
    let mut failed = None;
    let visited = snap.visit_prefix(prefix.unwrap_or_default(), &mut |key, value| {
        // Behind the root's eight bytes: a file, or a folder's listing.
        let Some(mut stamp) = (key.get(8) == Some(&b'F'))
            .then(|| Stamp::decode(value))
            .flatten()
        else {
            return true;
        };
        let named = stamp.indexers.len();
        stamp.indexers.retain(|(id, _)| !ids.contains(id));
        if stamp.indexers.len() == named {
            return true;
        }
        // A file that could not be indexed is tried again.
        let changed = if stamp.state == FileState::Indexed {
            batch.put(key, &stamp.encode())
        } else {
            batch.delete(key)
        };
        let written = changed.and_then(|()| {
            if batch.len() < OUTDATE_BATCH {
                return Ok(());
            }
            store.write(&FILES_FAMILY, &std::mem::replace(&mut batch, Batch::new()))
        });
        failed = written.err();
        failed.is_none()
    });
    failed.map_or(Ok(()), Err)?;
    visited?;
    if batch.is_empty() {
        return Ok(());
    }
    store.write(&FILES_FAMILY, &batch)
}

/// Whether an index lacks something when the file `rel` is too large. An
/// inverted index only tells a search what to leave out: without a file,
/// the search looks at the file itself.
fn lacks_large(indexers: &[Arc<dyn Indexer>], rel: &str) -> bool {
    indexers
        .iter()
        .any(|i| i.spec().postings.is_none() && i.wants(rel))
}

/// Read one file and run the indexers that read it.
/// `None`: the session ends and the file was not read.
fn index_one(
    roots: &[Root],
    indexers: &[Arc<dyn Indexer>],
    limits: &IndexLimits,
    shared: &Shared,
    item: &Item,
) -> Option<(Outcome, Vec<LimitHit>)> {
    let mut hits = Vec::new();
    let reading: Vec<usize> = indexers
        .iter()
        .enumerate()
        .filter(|(_, i)| i.spec().reads(&item.rel))
        .map(|(n, _)| n)
        .collect();
    if reading.is_empty() {
        return Some((
            Outcome::Indexed {
                outputs: Vec::new(),
                indexers: Vec::new(),
                hash: 0,
            },
            hits,
        ));
    }
    let limit = reading
        .iter()
        .map(|n| indexers[*n].spec().max_file_bytes)
        .max()
        .unwrap_or(0);
    let root = &roots[item.root];
    let Ok(rel) = root.fs.relative(&abs_of(root, &item.rel)) else {
        return Some((Outcome::Gone, hits));
    };
    let cancel = || shared.cancel.load(Ordering::Relaxed);
    let bytes = match root.fs.read(&rel, limit, &cancel) {
        Ok(b) => b,
        Err(AccessError::TooLarge { .. }) => {
            if lacks_large(indexers, &item.rel) {
                hits.push(LimitHit::FileTooLarge);
            }
            return Some((Outcome::Skipped(FileState::TooLarge), hits));
        }
        Err(AccessError::NotFound) => return Some((Outcome::Gone, hits)),
        // Nothing is known about the file: it is still to do.
        Err(AccessError::Cancelled) => return None,
        Err(_) => {
            hits.push(LimitHit::Unreadable);
            return Some((Outcome::Skipped(FileState::Unreadable), hits));
        }
    };
    let mut outputs = Vec::new();
    let mut ran = Vec::new();
    let mut failed = false;
    for n in reading {
        let indexer = &indexers[n];
        let spec = indexer.spec();
        if bytes.len() > spec.max_file_bytes {
            if spec.postings.is_none() && indexer.wants(&item.rel) {
                hits.push(LimitHit::FileTooLarge);
            }
            continue;
        }
        let started = Instant::now();
        let mut out = Vec::new();
        let full = indexer.full();
        let result = indexer.index(&item.rel, &bytes, &mut out);
        if started.elapsed() > limits.slow_file {
            hits.push(LimitHit::Slow);
        }
        match result {
            Ok(()) => {
                if full {
                    hits.push(LimitHit::IndexFull);
                }
                if out.len() > limits.max_entries_per_file {
                    if spec.postings.is_some() {
                        // An inverted index must not drop terms (a query
                        // would miss the file): the file matches every
                        // query instead.
                        out = vec![(postings::ALL.to_vec(), Vec::new())];
                    } else {
                        out.truncate(limits.max_entries_per_file);
                        hits.push(LimitHit::TooManyEntries);
                    }
                }
                outputs.push((n, out));
                ran.push((spec.id.to_owned(), spec.family.schema));
            }
            Err(_) => {
                hits.push(LimitHit::IndexerFailed);
                failed = true;
            }
        }
    }
    if failed && ran.is_empty() {
        return Some((Outcome::Skipped(FileState::Failed), hits));
    }
    Some((
        Outcome::Indexed {
            outputs,
            indexers: ran,
            hash: content_hash(&bytes),
        },
        hits,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_and_listings_round_trip() {
        let stamp = Stamp {
            size: 12,
            modified: (1_700_000_000, 123),
            state: FileState::TooLarge,
            indexers: vec![("sorite.text".into(), 3)],
            racy: true,
            hash: 0x1234_5678_9abc_def0,
        };
        assert_eq!(Stamp::decode(&stamp.encode()), Some(stamp));
        assert_eq!(Stamp::decode(&[9, 1, 2]), None);
        let (files, dirs) = decode_listing(&encode_listing(
            &["a.rs".into(), "b c.txt".into()],
            &["src".into()],
        ));
        assert_eq!(files.into_iter().collect::<Vec<_>>(), ["a.rs", "b c.txt"]);
        assert_eq!(dirs.into_iter().collect::<Vec<_>>(), ["src"]);
    }

    /// macOS CI 51934386120: a file whose reading the end of a session
    /// interrupted was recorded as unreadable and never indexed.
    #[test]
    fn a_read_the_end_of_a_session_interrupts_says_nothing_about_the_file() {
        #[derive(Debug)]
        struct Any(IndexerSpec);
        impl Indexer for Any {
            fn spec(&self) -> &IndexerSpec {
                &self.0
            }
            fn index(
                &self,
                _: &str,
                _: &[u8],
                _: &mut Vec<(Vec<u8>, Vec<u8>)>,
            ) -> Result<(), String> {
                Ok(())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = crate::workspace::canonicalize(dir.path()).unwrap();
        std::fs::write(path.join("a.txt"), "x").unwrap();
        let roots = [Root {
            id: root_id(&path),
            fs: Arc::new(WorkspaceFs::open(&path).unwrap()),
            path,
        }];
        let indexers: [Arc<dyn Indexer>; 1] = [Arc::new(Any(IndexerSpec {
            id: "test.any",
            family: FamilySpec {
                name: "test.any",
                schema: 1,
            },
            extensions: &["txt"],
            manifests: &[],
            max_file_bytes: 1024,
            postings: None,
        }))];
        let shared = Shared::new(Signals::default(), Arc::new(|| {}));
        let item = Item {
            root: 0,
            rel: "a.txt".into(),
            stamp: (1, (0, 0)),
            known: false,
        };
        let one = || index_one(&roots, &indexers, &IndexLimits::default(), &shared, &item);
        assert!(matches!(one(), Some((Outcome::Indexed { .. }, _))));
        shared.cancel.store(true, Ordering::Relaxed);
        assert!(one().is_none());
    }

    #[test]
    fn a_new_file_that_went_without_a_report_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let mut passing = Passing::default();
        let name = |i: usize| dir.path().join(format!("{i}.tmp"));
        for i in 0..Passing::MAX + 2 {
            std::fs::write(name(i), "").unwrap();
            passing.add(name(i));
            passing.add(name(i));
        }
        assert!(passing.went().is_empty());
        for i in [0, 4, 9] {
            std::fs::remove_file(name(i)).unwrap();
        }
        // The oldest two are no longer looked at.
        assert_eq!(passing.went(), [name(4), name(9)]);
        assert!(passing.went().is_empty());
        assert_eq!(passing.0.len(), Passing::MAX - 2);
    }

    #[test]
    fn extensions_select_files() {
        let spec = IndexerSpec {
            id: "t",
            family: FamilySpec {
                name: "t",
                schema: 1,
            },
            extensions: &["rs"],
            manifests: &[],
            max_file_bytes: 10,
            postings: None,
        };
        assert!(spec.reads("src/main.RS"));
        assert!(!spec.reads("src/rs"));
        assert!(!spec.reads("a.rsx"));
    }
}
