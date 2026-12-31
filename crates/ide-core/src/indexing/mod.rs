//! The indexing coordinator (P4-004, proposed ADR 0101).
//!
//! All indexing runs through one coordinator per session, on its own
//! thread: it schedules by priority with fairness ([`scheduler`]), adapts
//! workers, batches and cache to the computer and the person
//! ([`governor`], owner requirement of 2026-12-19), and keeps checkpoints
//! in the workspace's index store so interrupted work resumes where it
//! stopped ([`worker`]).
//!
//! - **Nothing without an indexer.** The coordinator starts only when an
//!   indexer is registered and a folder is open (P4-004 itself registers
//!   none in product builds; P4-005 and P4-006 add the first ones).
//! - **The owner thread** only sends commands (watcher batches, the active
//!   document, a rescan), bumps an input counter on keystrokes, and takes
//!   the status. Commands go through a bounded channel; a full channel is
//!   folded into one rescan.
//! - **Cancellation**: folders leaving the workspace stop the coordinator
//!   (the store is per set of folders) and the next one starts on the new
//!   store; a trust change reconciles again; shutdown stops it.
//! - **Unsaved buffers** overlay the persisted index at query time
//!   ([`IndexReader`]); the coordinator indexes what is on disk.

pub mod declarations;
pub mod governor;
pub mod listing;
pub(crate) mod platform;
pub mod postings;
pub mod provider_facts;
pub mod relations;
pub mod scheduler;
pub mod text;
pub mod worker;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Sender, TrySendError, bounded};
use ide_index_store::{FamilySnapshot, FamilySpec, IndexStore};

pub use governor::{Mode, Reason, Signals};
pub use scheduler::Priority;
use worker::{Command, Coordinator, Filter, Shared};
pub use worker::{
    FILES_FAMILY, IndexLimits, Indexer, IndexerSpec, IndexingStatus, LimitHit, LimitReport, Phase,
};

use crate::Ide;
use crate::exclusions::Consumer;
use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};
use text::Trim;

/// Commands queued for the coordinator; more become one rescan.
const MAX_COMMANDS: usize = 1024;
/// How long shutdown waits for the coordinator to stop.
const STOP_WAIT: Duration = Duration::from_secs(2);
/// A run longer than this reports progress in a notification.
const PROGRESS_AFTER: Duration = Duration::from_secs(3);
/// Most frequent progress update.
const PROGRESS_EVERY: Duration = Duration::from_secs(1);

/// Least time between two openings of a store that refuses writes.
const REOPEN_AFTER: Duration = Duration::from_secs(300);

/// Whether the open workspace has a text index ([`Ide::text_index_state`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextIndexState {
    On,
    /// `search.text_index` is off.
    OffEverywhere,
    /// Off for this workspace.
    OffHere,
    /// The disk was full in this session.
    NoRoom,
    /// The cache folder cannot be used, and an index of all text is too
    /// large to keep in memory.
    NotOnDisk,
}

struct Handle {
    tx: Sender<Command>,
    /// Commands sent (or folded into a rescan).
    sent: std::cell::Cell<u64>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    roots: Vec<PathBuf>,
    seen_version: u64,
}

impl Handle {
    fn send(&self, cmd: Command) {
        match self.tx.try_send(cmd) {
            Ok(()) => self.sent.set(self.sent.get() + 1),
            Err(TrySendError::Full(_)) => {
                self.shared.overflow.store(true, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    /// Stop the coordinator; without `wait`, its thread is returned (it
    /// stops at its next file and exits alone).
    fn stop(mut self, wait: bool) -> Option<JoinHandle<()>> {
        self.shared.cancel.store(true, Ordering::Relaxed);
        drop(self.tx);
        let thread = self.thread.take()?;
        if !wait {
            return Some(thread);
        }
        let deadline = Instant::now() + STOP_WAIT;
        while !thread.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        if thread.is_finished() {
            let _ = thread.join();
        }
        None
    }
}

/// `indexers` plus the standard ones the settings turn on: the symbol
/// index (`search.symbol_index`, on by default) for the grammars of
/// `languages`, and the text index (`search.text_index`).
pub(crate) fn standard_indexers(
    indexers: &[Arc<dyn Indexer>],
    search: &crate::search_job::SearchSettings,
    languages: &ide_languages::LanguageRegistry,
    trees: ide_languages::syntax_service::SyntaxTrees,
) -> Vec<Arc<dyn Indexer>> {
    let mut all = indexers.to_vec();
    if search.symbol_index
        && !all
            .iter()
            .any(|i| i.spec().id == declarations::DECLARATIONS_ID)
        && let Some(indexer) = declarations::DeclarationIndexer::new(languages)
    {
        all.push(Arc::new(indexer.with_trees(trees)));
    }
    // For one workspace it can be off: `Ide::indexing_tick` looks at that.
    if search.text_index && !all.iter().any(|i| i.spec().id == text::TEXT_ID) {
        all.push(Arc::new(text::TextIndexer::default()));
    }
    all
}

pub(crate) struct Indexing {
    unsaved: Arc<declarations::UnsavedDeclarations>,
    indexers: Vec<Arc<dyn Indexer>>,
    limits: IndexLimits,
    handle: Option<Handle>,
    status: Option<IndexingStatus>,
    power_save: bool,
    paused: bool,
    active: Option<PathBuf>,
    waker: Arc<dyn Fn() + Send + Sync>,
    /// Since when files have waited to be indexed.
    busy_since: Option<Instant>,
    /// The progress notification of a long run, and when it was updated.
    progress: Option<(crate::notifications::NotificationId, Instant)>,
    /// A stopped coordinator the next one waits for, and the families
    /// the next one discards first (an indexer was turned off or on).
    previous: Vec<JoinHandle<()>>,
    reset: Vec<FamilySpec>,
    /// The store waits to be trimmed before the next coordinator starts.
    trim: Option<Trim>,
    /// The disk was full in this session: no text index until the person
    /// asks for it again.
    no_room: bool,
    /// When a store that refused a write was opened again.
    reopened: Option<Instant>,
    /// The relation indexer while it is registered, for lookups (P4-015).
    relations: Option<Arc<relations::RelationIndexer>>,
}

impl Indexing {
    pub(crate) fn new(indexers: Vec<Arc<dyn Indexer>>, waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            unsaved: Arc::default(),
            indexers,
            limits: IndexLimits::default(),
            handle: None,
            status: None,
            power_save: false,
            paused: false,
            active: None,
            waker,
            busy_since: None,
            progress: None,
            previous: Vec::new(),
            reset: Vec::new(),
            trim: None,
            no_room: false,
            reopened: None,
            relations: None,
        }
    }

    fn signals(&self) -> Signals {
        Signals {
            power_save: self.power_save,
            paused: self.paused,
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
            ..Signals::default()
        }
    }

    fn update_signals(&self, change: impl FnOnce(&mut Signals)) {
        if let Some(h) = &self.handle {
            change(&mut h.shared.signals.lock().unwrap_or_else(|e| e.into_inner()));
            h.send(Command::Wake);
        }
    }

    fn start(&mut self, roots: Vec<PathBuf>, store: Arc<IndexStore>, filter: Filter) {
        let (tx, rx) = bounded(MAX_COMMANDS);
        let shared = Arc::new(Shared::new(self.signals(), Arc::clone(&self.waker)));
        let coordinator = Coordinator::new(
            &roots,
            self.indexers.clone(),
            store,
            filter,
            self.limits.clone(),
            rx,
            Arc::clone(&shared),
        )
        .replacing(
            std::mem::take(&mut self.previous),
            std::mem::take(&mut self.reset),
        );
        let thread = std::thread::Builder::new()
            .name("indexing".into())
            .spawn(move || coordinator.run())
            .ok();
        let handle = Handle {
            tx,
            sent: std::cell::Cell::new(0),
            shared,
            thread,
            roots,
            seen_version: 0,
        };
        if let Some(active) = &self.active {
            handle.send(Command::Prioritise(vec![active.clone()], Priority::Active));
        }
        self.handle = Some(handle);
    }
}

impl Subsystem for Indexing {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        let Some(h) = &mut self.handle else {
            return;
        };
        let version = h.shared.status_version.load(Ordering::Relaxed);
        if version != h.seen_version {
            h.seen_version = version;
            self.status = Some(
                h.shared
                    .status
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
            );
            cx.mark(Invalidation::Indexing);
        }
    }

    fn permission_changed(&mut self, _cx: &mut Cx<'_>) {
        if let Some(h) = &self.handle {
            h.send(Command::Rescan);
        }
    }

    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        let roots = cx.root_paths();
        if self.handle.as_ref().is_some_and(|h| h.roots != roots)
            && let Some(h) = self.handle.take()
        {
            // Waited for (bounded by STOP_WAIT): the coordinator holds the
            // workspace's store, which closing the folder releases.
            h.stop(true);
            for previous in self.previous.drain(..) {
                let _ = previous.join();
            }
            self.status = None;
            // Meant for the folders that closed; their store is put in
            // order when they are opened again.
            self.reset.clear();
            self.trim = None;
            cx.mark(Invalidation::Indexing);
        }
    }

    fn shutdown(&mut self) {
        if let Some(h) = self.handle.take() {
            h.stop(true);
        }
        for previous in self.previous.drain(..) {
            let _ = previous.join();
        }
    }
}

/// Reads an index with unsaved buffers laid over it: entries of a file
/// open with unsaved changes come from its buffer, not the store. `Send`,
/// so a query can run it on a worker.
#[derive(Debug)]
pub struct IndexReader {
    store: Arc<IndexStore>,
    indexers: Vec<Arc<dyn Indexer>>,
    roots: Vec<PathBuf>,
    /// Unsaved buffers: absolute path and text.
    overlays: Vec<(PathBuf, ide_text::Rope)>,
}

/// One file's entries for an indexer.
pub type Entries = Vec<(Vec<u8>, Vec<u8>)>;

impl IndexReader {
    fn indexer(&self, id: &str) -> Option<&Arc<dyn Indexer>> {
        self.indexers.iter().find(|i| i.spec().id == id)
    }

    fn rel(&self, path: &Path) -> Option<(usize, String)> {
        let (i, root) = self
            .roots
            .iter()
            .enumerate()
            .filter(|(_, r)| path.starts_with(r))
            .max_by_key(|(_, r)| r.as_os_str().len())?;
        let rest = path.strip_prefix(root).ok()?;
        let parts: Option<Vec<&str>> = rest
            .components()
            .map(|c| match c {
                std::path::Component::Normal(s) => s.to_str(),
                _ => None,
            })
            .collect();
        Some((i, parts?.join("/")))
    }

    /// The entries of `indexer` for the file at `path`, keys relative to
    /// the file: from its unsaved buffer when it has one, else the store.
    pub fn file_entries(&self, indexer: &str, path: &Path) -> Result<Entries, String> {
        let spec = self
            .indexer(indexer)
            .ok_or_else(|| format!("no indexer `{indexer}`"))?;
        let (ri, rel) = self
            .rel(path)
            .ok_or("the file is outside every open folder")?;
        if let Some((_, text)) = self.overlays.iter().find(|(p, _)| p == path) {
            if !spec.spec().reads(&rel) || text.len_bytes() > spec.spec().max_file_bytes {
                return Ok(Vec::new());
            }
            let mut out = Vec::new();
            spec.index(&rel, text.to_string().as_bytes(), &mut out)?;
            return Ok(out);
        }
        let mut prefix = root_key(&self.roots[ri], &rel);
        prefix.push(0);
        let snap = match self.store.read(&spec.spec().family) {
            Ok(s) => s,
            Err(ide_index_store::StoreError::Missing) => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        };
        let (entries, _) =
            FamilySnapshot::prefix(&snap, &prefix, usize::MAX).map_err(|e| e.to_string())?;
        Ok(entries
            .into_iter()
            .map(|(k, v)| (k[prefix.len()..].to_vec(), v))
            .collect())
    }
}

/// A file's key prefix as the coordinator writes it (root id, `F`, path).
fn root_key(root: &Path, rel: &str) -> Vec<u8> {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in root.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let mut k = h.to_be_bytes().to_vec();
    k.push(b'F');
    k.extend_from_slice(rel.as_bytes());
    k
}

impl Ide {
    /// Other limits, for the folders opened from now on.
    #[cfg(any(test, feature = "testing"))]
    pub fn set_index_limits_for_test(&mut self, limits: IndexLimits) {
        self.indexing.limits = limits;
    }

    /// What the indexing coordinator is doing; `None` when it is not
    /// running (no indexer, no folder) or has reported nothing yet.
    pub fn indexing_status(&self) -> Option<&IndexingStatus> {
        self.indexing.status.as_ref()
    }

    /// Whether the current indexing run has lasted past [`PROGRESS_AFTER`]
    /// and is being reported (its background notification exists). Short
    /// runs, such as opening a small folder, are never announced, so the
    /// status bar does not flash.
    pub fn indexing_reported(&self) -> bool {
        self.indexing.progress.is_some()
    }

    /// Whether indexing has nothing to do: the coordinator is idle and has
    /// taken every command sent to it. `false` while it is not running.
    pub fn indexing_idle(&self) -> bool {
        let Some(h) = &self.indexing.handle else {
            return false;
        };
        self.indexing
            .status
            .as_ref()
            .is_some_and(|s| s.phase == Phase::Idle && s.queued == 0 && s.commands >= h.sent.get())
            && !h.shared.overflow.load(Ordering::Relaxed)
    }

    /// Power Save Mode: background indexing pauses (the status says so)
    /// until it is turned off.
    pub fn power_save(&self) -> bool {
        self.indexing.power_save
    }

    pub fn set_power_save(&mut self, on: bool) {
        if self.indexing.power_save == on {
            return;
        }
        self.indexing.power_save = on;
        self.indexing.update_signals(|s| s.power_save = on);
        self.mark(Invalidation::Indexing);
    }

    /// Pause or resume indexing (the status bar item's action).
    pub fn set_indexing_paused(&mut self, paused: bool) {
        if self.indexing.paused == paused {
            return;
        }
        self.indexing.paused = paused;
        self.indexing.update_signals(|s| s.paused = paused);
        self.mark(Invalidation::Indexing);
    }

    pub fn indexing_paused(&self) -> bool {
        self.indexing.paused
    }

    /// Input in an editor: background indexing yields at once and stays
    /// slow while the person types. An atomic store and a clock reading;
    /// nothing when the coordinator is not running.
    pub(crate) fn indexing_note_input(&mut self, now: Instant) {
        if let Some(h) = &self.indexing.handle {
            h.shared.input_seq.fetch_add(1, Ordering::Relaxed);
            h.shared
                .signals
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .last_input = Some(now);
        }
    }

    /// Paths the watcher reported changed.
    pub(crate) fn indexing_files_changed(&mut self, paths: &[PathBuf]) {
        if let Some(h) = &self.indexing.handle
            && !paths.is_empty()
        {
            h.send(Command::Changed(paths.to_vec()));
        }
    }

    /// The watcher lost events: reconcile every folder.
    pub(crate) fn indexing_rescan(&mut self) {
        if let Some(h) = &self.indexing.handle {
            h.send(Command::Rescan);
        }
    }

    /// An indexer's outputs are stale everywhere (its toolchain or
    /// configuration changed): reindex what it reads.
    pub fn invalidate_indexer(&mut self, id: &str) {
        if let Some(h) = &self.indexing.handle {
            for root in &h.roots {
                h.send(Command::Reconcile {
                    folder: root.clone(),
                    priority: Priority::Background,
                    force: [id.to_owned()].into(),
                });
            }
        }
    }

    /// The editor the person works in and the documents on screen: indexed
    /// first, and their language servers stay when memory is short. The
    /// frontend calls this when what is on screen changes.
    pub fn set_indexing_focus(&mut self, active: Option<&Path>, visible: &[PathBuf]) {
        self.set_shown_files(visible);
        let active = active.map(Path::to_path_buf);
        if active == self.indexing.active {
            return;
        }
        self.indexing.active = active.clone();
        if let Some(h) = &self.indexing.handle {
            if !visible.is_empty() {
                h.send(Command::Prioritise(visible.to_vec(), Priority::Visible));
            }
            if let Some(path) = active {
                h.send(Command::Prioritise(vec![path], Priority::Active));
            }
        }
    }

    /// Ask for a folder to be reconciled at `priority` (open projects at
    /// [`Priority::Project`], their dependencies at
    /// [`Priority::Dependency`], a folder a query waits for at
    /// [`Priority::Interactive`]).
    pub fn prioritise_indexing(&mut self, folder: &Path, priority: Priority) {
        if let Some(h) = &self.indexing.handle {
            h.send(Command::Reconcile {
                folder: folder.to_path_buf(),
                priority,
                force: Default::default(),
            });
        }
    }

    /// Whether this workspace is to have a text index now.
    pub(crate) fn text_index_wanted(&self) -> bool {
        self.text_index_state() == TextIndexState::On
    }

    /// Whether the open workspace has a text index, and why not.
    pub fn text_index_state(&self) -> TextIndexState {
        let search = &self.settings().search;
        if !search.text_index {
            TextIndexState::OffEverywhere
        } else if self.text_index_off_here() {
            TextIndexState::OffHere
        } else if self.indexing.no_room {
            TextIndexState::NoRoom
        } else if self
            .index_store()
            .is_some_and(|s| matches!(s.mode(), ide_index_store::Mode::Memory(_)))
        {
            TextIndexState::NotOnDisk
        } else {
            TextIndexState::On
        }
    }

    /// Whether the person turned the text index off for this workspace.
    pub fn text_index_off_here(&self) -> bool {
        (self.settings().search.text_index_off).contains(&self.extension_workspace_key())
    }

    /// The person chose; `on` asks for it again after a full disk.
    pub(crate) fn text_index_choice_changed(&mut self, on: bool) {
        if on {
            self.indexing.no_room = false;
        }
        self.text_index_sync(self.text_index_wanted());
    }

    /// Register or drop the text indexer. The coordinator restarts with the
    /// new set of indexers, after the old one on its own thread. Turned
    /// off, the store is trimmed in between, so its entries and their space
    /// go; turned on, it starts clean.
    fn text_index_sync(&mut self, on: bool) {
        if on == self.text_index_enabled() {
            return;
        }
        let indexer: Option<Arc<dyn Indexer>> =
            on.then(|| Arc::new(text::TextIndexer::default()) as Arc<dyn Indexer>);
        if self.indexing.handle.is_none() && self.indexing.previous.is_empty() {
            // Before the first coordinator: the store is put in order when
            // it is opened.
            self.indexing
                .indexers
                .retain(|i| i.spec().id != text::TEXT_ID);
            self.indexing.indexers.extend(indexer);
            let written = |s: Arc<IndexStore>| *s.mode() == ide_index_store::Mode::Writer;
            if !on && self.index_store().is_some_and(written) {
                self.indexing.trim = Some(Trim::TurnedOff);
            }
            return;
        }
        let reset = if on {
            vec![text::TEXT_FAMILY, text::TEXT_POSTINGS]
        } else {
            self.indexing.trim = Some(Trim::TurnedOff);
            Vec::new()
        };
        self.replace_indexer(text::TEXT_ID, indexer, reset);
    }

    /// Stop the coordinator, trim the store, and go on after it.
    pub(crate) fn indexing_trim(&mut self, why: Trim) {
        if let Some(thread) = self.indexing.handle.take().and_then(|h| h.stop(false)) {
            self.indexing.previous.push(thread);
        }
        self.indexing.status = None;
        self.indexing.trim = Some(why);
        self.mark(Invalidation::Indexing);
    }

    /// The store refused a write. A full disk gets the room of the text
    /// index back; otherwise the store is opened again, once in
    /// [`REOPEN_AFTER`].
    fn indexing_recover(&mut self, now: Instant) {
        use ide_index_store::StoreError;
        let Some(why) = self
            .indexing
            .status
            .as_ref()
            .and_then(|s| s.stopped_by.clone())
        else {
            return;
        };
        if why == StoreError::Full && self.text_index_enabled() {
            self.indexing.no_room = true;
            self.indexing
                .indexers
                .retain(|i| i.spec().id != text::TEXT_ID);
            self.indexing_trim(Trim::NoRoom);
        } else if matches!(why, StoreError::Full | StoreError::Io(_))
            && self
                .indexing
                .reopened
                .is_none_or(|at| now.saturating_duration_since(at) >= REOPEN_AFTER)
        {
            self.indexing.reopened = Some(now);
            self.indexing_trim(Trim::Reopen);
        }
    }

    /// Register or drop the declaration indexer (`search.symbol_index`),
    /// as [`Ide::text_index_sync`] does for the text index. On with no
    /// language that has a declaration query registers nothing until one
    /// arrives ([`Ide::symbol_index_languages_changed`]).
    pub(crate) fn symbol_index_sync(&mut self, on: bool) {
        if on == self.symbol_index_enabled() {
            return;
        }
        let indexer: Option<Arc<dyn Indexer>> = if on {
            match declarations::DeclarationIndexer::new(self.languages()) {
                Some(i) => Some(Arc::new(i.with_trees(self.syntax_trees()))),
                None => return,
            }
        } else {
            None
        };
        self.replace_indexer(
            declarations::DECLARATIONS_ID,
            indexer,
            vec![declarations::DECLARATIONS_FAMILY],
        );
        self.relation_index_sync(on);
    }

    /// Language contributions changed (also once while the session
    /// starts): when the symbol index is on, its indexer follows the
    /// languages that have a declaration query. Before the coordinator
    /// has started the indexer is simply swapped; a running coordinator
    /// restarts and reads every file again for it.
    pub(crate) fn symbol_index_languages_changed(&mut self) {
        let wanted = if self.settings().search.symbol_index {
            declarations::DeclarationIndexer::new(self.languages())
                .map(|i| i.with_trees(self.syntax_trees()))
        } else {
            None
        };
        let current = self
            .indexing
            .indexers
            .iter()
            .find(|i| i.spec().id == declarations::DECLARATIONS_ID);
        let same = match (current, &wanted) {
            (Some(c), Some(w)) => c.spec().extensions == w.spec().extensions,
            (None, None) => true,
            _ => false,
        };
        let symbols_on = self.settings().search.symbol_index;
        if same {
            self.relation_index_sync(symbols_on);
            return;
        }
        let wanted = wanted.map(|w| Arc::new(w) as Arc<dyn Indexer>);
        if self.indexing.handle.is_none() && self.indexing.previous.is_empty() {
            self.indexing
                .indexers
                .retain(|i| i.spec().id != declarations::DECLARATIONS_ID);
            self.indexing.indexers.extend(wanted);
            self.relation_index_sync(symbols_on);
            return;
        }
        self.replace_indexer(
            declarations::DECLARATIONS_ID,
            wanted,
            vec![declarations::DECLARATIONS_FAMILY],
        );
        self.relation_index_sync(symbols_on);
    }

    /// Register, replace or drop the cross-language relation indexer
    /// (P4-015): it follows the symbol index setting and the relation
    /// providers of the contract formats and of the language providers.
    /// Unchanged providers leave the coordinator alone.
    pub(crate) fn relation_index_sync(&mut self, on: bool) {
        let wanted = if on {
            let mut providers = ide_languages::contracts::providers();
            for p in self.providers().iter() {
                providers.extend(p.relations());
            }
            relations::RelationIndexer::new(self.languages(), providers, false)
                .map(|i| i.with_trees(self.syntax_trees()))
        } else {
            None
        };
        let ids = |i: &relations::RelationIndexer| -> Vec<&'static str> {
            i.providers().iter().map(|p| p.spec().id).collect()
        };
        let same = match (&self.indexing.relations, &wanted) {
            (Some(c), Some(w)) => ids(c) == ids(w) && c.spec().extensions == w.spec().extensions,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let wanted = wanted.map(Arc::new);
        self.indexing.relations = wanted.clone();
        let wanted = wanted.map(|w| w as Arc<dyn Indexer>);
        if self.indexing.handle.is_none() && self.indexing.previous.is_empty() {
            self.indexing
                .indexers
                .retain(|i| i.spec().id != relations::RELATIONS_ID);
            self.indexing.indexers.extend(wanted);
            return;
        }
        self.replace_indexer(
            relations::RELATIONS_ID,
            wanted,
            vec![relations::RELATIONS_FAMILY],
        );
    }

    /// A relation lookup for `path` at a UTF-16 position, to run on a
    /// worker; `None` unless the relation index is registered and the path
    /// is inside an open folder. Works before the coordinator has stored
    /// anything: the file asked about is then read from its buffer.
    pub(crate) fn relation_lookup(
        &self,
        path: &Path,
        text: Option<String>,
        line: u32,
        character: u32,
        mode: relations::LookupMode,
    ) -> Option<relations::RelationLookup> {
        let indexer = Arc::clone(self.indexing.relations.as_ref()?);
        let root = self.owner_root(path)?.root().to_path_buf();
        let rel = path
            .strip_prefix(&root)
            .ok()?
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let store = self
            .indexing
            .handle
            .as_ref()
            .and_then(|_| self.index_store());
        Some(relations::RelationLookup {
            store,
            roots: self
                .roots()
                .iter()
                .map(|r| r.root().to_path_buf())
                .collect(),
            indexer,
            path: path.to_path_buf(),
            root,
            rel,
            overlay: text,
            line,
            character,
            mode,
        })
    }

    /// Whether the relation index is registered.
    pub fn relation_index_enabled(&self) -> bool {
        self.indexing.relations.is_some()
    }

    /// Whether a build-reference provider of the relation index reads
    /// `path` (a manifest or project file whose move can be followed).
    pub(crate) fn relation_build_file(&self, path: &Path) -> bool {
        let (Some(indexer), Some(root)) = (&self.indexing.relations, self.owner_root(path)) else {
            return false;
        };
        let Ok(rel) = path.strip_prefix(root.root()) else {
            return false;
        };
        let rel = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        indexer.providers().iter().any(|p| {
            p.spec()
                .kinds
                .contains(&ide_languages::relations::RelationKind::BuildReference)
                && p.spec().reads(&rel)
        })
    }

    /// Put `indexer` in place of the one with `id` (or drop it), restart
    /// the coordinator and discard `reset` first.
    fn replace_indexer(
        &mut self,
        id: &str,
        indexer: Option<Arc<dyn Indexer>>,
        reset: Vec<FamilySpec>,
    ) {
        self.indexing.indexers.retain(|i| i.spec().id != id);
        if let Some(indexer) = indexer {
            self.indexing.indexers.push(indexer);
        }
        for family in reset {
            if !self.indexing.reset.contains(&family) {
                self.indexing.reset.push(family);
            }
        }
        if let Some(thread) = self.indexing.handle.take().and_then(|h| h.stop(false)) {
            self.indexing.previous.push(thread);
        }
        self.indexing.status = None;
        self.mark(Invalidation::Indexing);
    }

    /// Stop the coordinator and wait for it (bounded), so the store it
    /// holds can be released; it starts again on the next tick.
    pub(crate) fn indexing_release(&mut self) {
        if let Some(h) = self.indexing.handle.take() {
            h.stop(true);
        }
        for previous in self.indexing.previous.drain(..) {
            let _ = previous.join();
        }
        self.indexing.status = None;
        self.mark(Invalidation::Indexing);
    }

    /// Whether the symbol index is on (`search.symbol_index`).
    pub fn symbol_index_enabled(&self) -> bool {
        self.indexing
            .indexers
            .iter()
            .any(|i| i.spec().id == declarations::DECLARATIONS_ID)
    }

    /// A declaration lookup for `query` to run on a worker; `None` unless
    /// the symbol index is on and the coordinator runs on an open store.
    pub(crate) fn declaration_lookup(
        &self,
        query: &str,
        types_only: bool,
    ) -> Option<declarations::DeclarationLookup> {
        self.indexing.handle.as_ref()?;
        if !self.symbol_index_enabled() {
            return None;
        }
        let store = self.index_store()?;
        let overlays = self
            .documents()
            .filter(|d| d.is_dirty() && !d.untitled)
            .filter_map(|d| {
                let grammar = self.languages().detect(&d.path).grammar?;
                ide_languages::declarations::query_source(grammar)?;
                Some(declarations::Overlay {
                    id: d.id,
                    revision: d.text.revision().0,
                    path: d.path.clone(),
                    grammar,
                    text: d.text.rope().clone(),
                })
            })
            .collect();
        Some(declarations::DeclarationLookup {
            store,
            roots: self
                .roots()
                .iter()
                .map(|r| r.root().to_path_buf())
                .collect(),
            root_ids: self
                .roots()
                .iter()
                .map(|r| (r.id().0, r.root().to_path_buf()))
                .collect(),
            overlays,
            unsaved: Arc::clone(&self.indexing.unsaved),
            trees: self.syntax_trees(),
            query: query.to_owned(),
            limit: declarations::MAX_LOOKUP_RESULTS,
            types_only,
        })
    }

    /// Whether the text indexer is registered.
    pub fn text_index_enabled(&self) -> bool {
        self.indexing
            .indexers
            .iter()
            .any(|i| i.spec().id == text::TEXT_ID)
    }

    /// The store whose folder listings may answer Quick Open: the
    /// coordinator runs on it (whether they are complete is read on the
    /// listing thread).
    pub(crate) fn index_listing_store(&self) -> Option<Arc<IndexStore>> {
        self.indexing.handle.as_ref()?;
        // Held back or stopped, the listings no longer follow the folders.
        let behind =
            self.indexing.status.as_ref().is_some_and(|s| {
                s.stopped_by.is_some() || (s.mode == Mode::Paused && s.queued > 0)
            });
        if behind {
            return None;
        }
        self.index_store()
    }

    /// The text index query for a workspace search: `None` unless the
    /// text indexer is registered, the coordinator runs on an open store
    /// and the pattern requires some trigrams. Reading the postings
    /// happens on the search thread.
    pub(crate) fn text_query(
        &self,
        query: &crate::search_job::SearchQuery,
    ) -> Option<text::TextQuery> {
        self.indexing.handle.as_ref()?;
        if !self
            .indexing
            .indexers
            .iter()
            .any(|i| i.spec().id == text::TEXT_ID)
        {
            return None;
        }
        let store = self.index_store()?;
        let trigrams = text::query_trigrams(&query.pattern, query.regex, query.case_sensitive);
        if trigrams.is_empty() {
            return None;
        }
        Some(text::TextQuery {
            store,
            roots: self
                .roots()
                .iter()
                .map(|r| r.root().to_path_buf())
                .collect(),
            trigrams,
        })
    }

    /// The grammar that finds declarations in files ending in `extension`.
    pub(crate) fn declaration_grammar(&self, extension: &str) -> Option<ide_languages::GrammarId> {
        let wanted = extension.to_ascii_lowercase();
        declarations::grammar_extensions(self.languages())
            .into_iter()
            .find_map(|(e, g)| (e == wanted).then_some(g))
    }

    /// A reader over the open store with this session's unsaved buffers
    /// laid over it; `None` until the coordinator runs.
    pub fn index_reader(&self) -> Option<IndexReader> {
        let h = self.indexing.handle.as_ref()?;
        let store = self.index_store()?;
        let overlays = self
            .documents()
            .filter(|d| d.is_dirty() && !d.untitled)
            .map(|d| (d.path.clone(), d.text.rope().clone()))
            .collect();
        Some(IndexReader {
            store,
            indexers: self.indexing.indexers.clone(),
            roots: h.roots.clone(),
            overlays,
        })
    }

    /// Start the coordinator when there is something to index, and keep
    /// it told about the active document and competing work. Bounded
    /// bookkeeping; nothing at all without a registered indexer.
    pub(crate) fn indexing_tick(&mut self) {
        let now = Instant::now();
        if self.index_store_busy() {
            // Opened, cleared or trimmed: nothing uses the store meanwhile.
            return;
        }
        self.indexing_recover(now);
        if !self.roots().is_empty() {
            self.text_index_sync(self.text_index_wanted());
        }
        if let Some(why) = self.indexing.trim.take()
            && (self.index_store_exists() || self.index_store().is_some())
        {
            let previous = std::mem::take(&mut self.indexing.previous);
            self.trim_index_store(why, previous);
            return;
        }
        if self.indexing.indexers.is_empty() {
            // The last indexer was turned off: discard its families once
            // the coordinator has stopped, off this thread.
            if !self.indexing.reset.is_empty()
                && let Some(store) = self.index_store()
            {
                let previous = std::mem::take(&mut self.indexing.previous);
                let reset = std::mem::take(&mut self.indexing.reset);
                // A coordinator started later waits for this thread too.
                if let Ok(thread) = std::thread::Builder::new()
                    .name("indexing-reset".into())
                    .spawn(move || {
                        for p in previous {
                            let _ = p.join();
                        }
                        // Stamps first: they say what the others hold.
                        let _ = store.reset(&worker::FILES_FAMILY);
                        for family in reset {
                            let _ = store.reset(&family);
                        }
                    })
                {
                    self.indexing.previous.push(thread);
                }
            }
            return;
        }
        let roots: Vec<PathBuf> = self
            .roots()
            .iter()
            .map(|r| r.root().to_path_buf())
            .collect();
        if self.indexing.handle.is_none() {
            if roots.is_empty() {
                return;
            }
            let Some(store) = self.index_store() else {
                self.request_index_store();
                return;
            };
            let exclusions = self.exclusions().clone();
            let filter: Filter = Arc::new(move |path: &Path, is_dir: bool| {
                exclusions.visits(Consumer::Scan, path, is_dir)
            });
            self.indexing.start(roots, store, filter);
        }
        // Builds, tests and debug sessions Sorite runs. Not a language
        // server that loads its project: with one worker the index took a
        // quarter longer and the server not a moment less (P4H-009).
        let competing = (self.running_task_count()
            + self
                .debug_sessions()
                .iter()
                .filter(|d| d.state.is_live())
                .count()) as u32;
        if let Some(h) = &self.indexing.handle {
            let mut signals = h.shared.signals.lock().unwrap_or_else(|e| e.into_inner());
            if signals.competing != competing {
                signals.competing = competing;
                drop(signals);
                h.send(Command::Wake);
            }
        }
        self.indexing_progress(now);
    }

    /// A run that lasts past [`PROGRESS_AFTER`] reports through one
    /// background notification (never shown over the editor), updated at
    /// most every [`PROGRESS_EVERY`] and finished when the queue drains.
    fn indexing_progress(&mut self, now: Instant) {
        use crate::notifications as n;
        let status = self.indexing.status.clone();
        let busy = status.as_ref().is_some_and(|s| s.busy());
        if !busy {
            self.indexing.busy_since = None;
            if let Some((id, _)) = self.indexing.progress.take() {
                let (level, text) = match &status {
                    Some(s) if s.incomplete() => (
                        n::NotificationLevel::Warning,
                        format!(
                            "Indexed {} files. The index is incomplete:\n{}",
                            s.indexed,
                            s.limit_lines().join("\n")
                        ),
                    ),
                    Some(s) => (
                        n::NotificationLevel::Success,
                        format!("Indexed {} files.", s.indexed),
                    ),
                    None => (n::NotificationLevel::Info, "Indexing stopped.".into()),
                };
                self.finish_notification(id, level, &text);
            }
            return;
        }
        let Some(status) = status else { return };
        let since = *self.indexing.busy_since.get_or_insert(now);
        match self.indexing.progress {
            None if now.saturating_duration_since(since) >= PROGRESS_AFTER => {
                let mut spec = n::NotificationSpec::new(
                    n::NotificationLevel::Info,
                    n::NotificationSource::Subsystem("index"),
                    "Indexing",
                    status.progress_text(),
                );
                spec.progress = Some(n::NotificationProgress {
                    fraction: None,
                    cancellable: false,
                    steps: Vec::new(),
                });
                spec.key = Some("index:progress".into());
                let id = self.notify(spec);
                self.indexing.progress = Some((id, now));
            }
            Some((id, at)) if now.saturating_duration_since(at) >= PROGRESS_EVERY => {
                self.notification_progress(id, None, Some(&status.progress_text()));
                self.indexing.progress = Some((id, now));
            }
            _ => {}
        }
    }
}
