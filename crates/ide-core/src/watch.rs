//! The shared file system event service.
//!
//! One watcher per [`Ide`] serves every consumer: open documents, folders
//! loaded in the explorer, project manifests, Git metadata, ignore rules,
//! EditorConfig and schema files. It watches **folders, not trees**:
//! each subscription is one non-recursive native watch, so the number of
//! watches is the number of folders someone looks at, never the size of
//! the workspace. Generated and ignored folders (`target`, `node_modules`)
//! and folders reached through links out of the workspace are never
//! watched natively; ignored folders a user has open are polled instead.
//!
//! Events are coalesced: the first one wakes the owner thread once, more
//! arrive in a bounded channel, and the batch is applied after a short
//! quiet period. A full channel, too many changed paths, or the platform
//! reporting lost events starts a **rescan**: every loaded folder is read
//! again, every open document is checked, and every cached decision is
//! dropped. Folders over the native budget, or when the platform watcher
//! is unavailable, are polled by modification time at a slow interval.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use notify::Watcher;

use super::{Ide, IdeEvent, PendingJob};
use crate::background::Job;
use crate::documents::DocumentId;
use crate::workspace::RootId;
use ide_languages::provider::RootMarker;

/// Bounds of the watcher. Functional limits, not performance goals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchLimits {
    /// Use the platform's watcher (else everything is polled).
    pub native: bool,
    /// Folders watched natively.
    pub max_native_dirs: usize,
    /// Folders polled when over the native budget or without a native
    /// watcher; folders beyond this are only checked on focus.
    pub max_polled_dirs: usize,
    /// Quiet time before a batch of events is applied.
    pub debounce: Duration,
    /// A batch is applied this long after its first event even without a
    /// quiet moment: a file that is written all the time holds nothing up.
    /// While that goes on, the next ones wait twice and four times as long,
    /// because each batch has its price (the version control status, say).
    pub max_wait: Duration,
    /// How often polled folders are checked.
    pub poll_interval: Duration,
    /// Events queued between batches; more means a rescan.
    pub max_queued_events: usize,
    /// Changed paths in one batch; more means a rescan.
    pub max_batch_paths: usize,
}

impl Default for WatchLimits {
    fn default() -> Self {
        Self {
            native: true,
            max_native_dirs: 2048,
            max_polled_dirs: 256,
            debounce: Duration::from_millis(100),
            max_wait: Duration::from_secs(1),
            poll_interval: Duration::from_secs(5),
            max_queued_events: 4096,
            max_batch_paths: 8192,
        }
    }
}

/// What the watcher did, for tests and diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchStatus {
    /// Folders watched natively.
    pub native: usize,
    /// Folders polled.
    pub polled: usize,
    /// Folders wanted but over both budgets (checked on focus only).
    pub unwatched: usize,
    /// Why the platform watcher is not used, if it is not.
    pub native_error: Option<String>,
    /// Batches applied, and how many of them were rescans.
    pub batches: u64,
    pub rescans: u64,
    /// Rounds of polling finished: each compares every polled folder with
    /// the round before.
    pub polls: u64,
    /// Bumped when version control metadata changed (Git: `HEAD`, the
    /// index, refs).
    pub vcs_version: u64,
    /// Bumped when an EditorConfig or JSON schema file changed.
    pub config_version: u64,
}

/// Native watches set up in one turn. The rest follows in the next turns,
/// so many folders at once do not hold up the window.
const WATCHES_PER_TURN: usize = 64;

type EventResult = notify::Result<notify::Event>;

pub(crate) struct WatchState {
    limits: WatchLimits,
    native: Option<notify::RecommendedWatcher>,
    events: Option<crossbeam_channel::Receiver<EventResult>>,
    /// Set by the watcher thread when the channel was full.
    overflow: Arc<AtomicBool>,
    /// Set by the watcher thread on its first event of a batch, so the
    /// owner is woken once per batch.
    signalled: Arc<AtomicBool>,
    watched: BTreeSet<PathBuf>,
    /// Folders still to be watched natively, most important first.
    adding: VecDeque<PathBuf>,
    polled: BTreeMap<PathBuf, Option<Stamp>>,
    /// What was known of a polled folder that is tried natively again.
    stamps: BTreeMap<PathBuf, Option<Stamp>>,
    pending: BTreeSet<PathBuf>,
    /// Those of `pending` that are read again without being known to have
    /// changed: a folder polling checks for the first time, or whose
    /// stamped files became others, and open documents.
    rechecked: BTreeSet<PathBuf>,
    /// Folders newly watched: a change between their listing and the
    /// subscription had no event, so they are read once more.
    relist: BTreeSet<PathBuf>,
    /// When the last search for projects began, in the time that files get.
    /// Their folders are watched only once it has found them.
    pub(super) discovery_began: Option<SystemTime>,
    rescan: bool,
    deadline: Option<Instant>,
    /// The first event of the batch that waits.
    first_event: Option<Instant>,
    last_event: Option<Instant>,
    /// Batches in a row that had no quiet moment.
    restless: u32,
    next_poll: Option<Instant>,
    /// Inputs of the last reconciliation.
    inputs: u64,
    status: WatchStatus,
    waker: Arc<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for WatchState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WatchState")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

/// A polled folder's state: its modification time and those of the open
/// documents in it.
/// A polled folder's time, a hash of its documents' and stamped files'
/// stamps, and a hash of which files were stamped (a folder that just
/// became a project root, or whose evaluated inputs changed, takes a new
/// baseline rather than reporting its files as edited).
type Stamp = (Option<SystemTime>, u64, u64);

impl WatchState {
    pub(crate) fn new(limits: WatchLimits, waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            limits,
            native: None,
            events: None,
            overflow: Arc::new(AtomicBool::new(false)),
            signalled: Arc::new(AtomicBool::new(false)),
            watched: BTreeSet::new(),
            adding: VecDeque::new(),
            polled: BTreeMap::new(),
            stamps: BTreeMap::new(),
            pending: BTreeSet::new(),
            rechecked: BTreeSet::new(),
            relist: BTreeSet::new(),
            discovery_began: None,
            rescan: false,
            deadline: None,
            first_event: None,
            last_event: None,
            restless: 0,
            next_poll: None,
            inputs: 0,
            status: WatchStatus::default(),
            waker,
        }
    }

    /// Start the platform watcher the first time a folder is wanted.
    fn ensure_native(&mut self) {
        if self.native.is_some() || self.status.native_error.is_some() {
            return;
        }
        if !self.limits.native {
            self.status.native_error = Some("turned off".into());
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded(self.limits.max_queued_events);
        let overflow = Arc::clone(&self.overflow);
        let signalled = Arc::clone(&self.signalled);
        let waker = Arc::clone(&self.waker);
        let handler = move |event: EventResult| {
            // Reads (ours included: discovery, search) change nothing and
            // must not wake the owner.
            if let Ok(e) = &event
                && matches!(e.kind, notify::EventKind::Access(_))
            {
                return;
            }
            if tx.try_send(event).is_err() {
                overflow.store(true, Ordering::Release);
            }
            if !signalled.swap(true, Ordering::AcqRel) {
                waker();
            }
        };
        match notify::recommended_watcher(handler) {
            Ok(watcher) => {
                self.native = Some(watcher);
                self.events = Some(rx);
            }
            Err(err) => {
                log::warn!("file watching unavailable, polling instead: {err}");
                self.status.native_error = Some(err.to_string());
            }
        }
    }

    /// Watch exactly `wanted` (in priority order): natively up to the
    /// budget, then polled, the rest not at all. New native watches are
    /// set up by [`WatchState::add_some`], a few in each turn.
    fn subscribe(&mut self, wanted: Vec<(PathBuf, bool)>) {
        if !wanted.is_empty() {
            self.ensure_native();
        }
        let mut native = BTreeSet::new();
        let mut adding = VecDeque::new();
        let mut polled = BTreeSet::new();
        let mut unwatched = 0;
        for (dir, natively) in wanted {
            if native.contains(&dir) || polled.contains(&dir) {
                continue;
            }
            if natively && self.native.is_some() && native.len() < self.limits.max_native_dirs {
                if !self.watched.contains(&dir) {
                    adding.push_back(dir.clone());
                }
                native.insert(dir);
            } else if polled.len() < self.limits.max_polled_dirs {
                polled.insert(dir);
            } else {
                unwatched += 1;
            }
        }
        if let Some(watcher) = &mut self.native {
            self.watched.retain(|dir| {
                let kept = native.contains(dir);
                if !kept {
                    let _ = watcher.unwatch(dir);
                }
                kept
            });
        }
        let mut before = std::mem::take(&mut self.polled);
        self.polled = polled
            .into_iter()
            .map(|dir| {
                let stamp = before.remove(&dir).flatten();
                (dir, stamp)
            })
            .collect();
        self.stamps = before;
        self.adding = adding;
        self.status.unwatched = unwatched;
        self.add_some();
    }

    /// Set up the next native watches; a folder the platform refuses
    /// (gone, or out of watches) is polled.
    fn add_some(&mut self) {
        if let Some(watcher) = &mut self.native {
            for _ in 0..WATCHES_PER_TURN {
                let Some(dir) = self.adding.pop_front() else {
                    break;
                };
                match watcher.watch(&dir, notify::RecursiveMode::NonRecursive) {
                    Ok(()) => {
                        self.relist.insert(dir.clone());
                        self.watched.insert(dir);
                    }
                    Err(err) => {
                        log::debug!("not watching {}: {err}", dir.display());
                        if dir.is_dir() && self.polled.len() < self.limits.max_polled_dirs {
                            let stamp = self.stamps.remove(&dir).flatten();
                            self.polled.insert(dir, stamp);
                        } else {
                            self.status.unwatched += 1;
                        }
                    }
                }
            }
        }
        if self.adding.is_empty() {
            self.stamps.clear();
        }
        self.status.native = self.watched.len();
        self.status.polled = self.polled.len();
        if self.polled.is_empty() {
            self.next_poll = None;
        } else if self.next_poll.is_none() {
            self.next_poll = Some(Instant::now() + self.limits.poll_interval);
        }
    }

    /// Move queued events into the pending batch; `true` if anything
    /// arrived.
    fn drain(&mut self, now: Instant) -> bool {
        self.signalled.store(false, Ordering::Release);
        let mut arrived = false;
        if let Some(rx) = &self.events {
            for event in rx.try_iter().take(self.limits.max_queued_events) {
                match event {
                    // Reads (ours included: discovery, search) change
                    // nothing and start no batch.
                    Ok(event) if matches!(event.kind, notify::EventKind::Access(_)) => {}
                    Ok(event) => {
                        arrived = true;
                        if event.need_rescan() {
                            self.rescan = true;
                        }
                        for path in event.paths {
                            if self.pending.len() >= self.limits.max_batch_paths {
                                self.rescan = true;
                                break;
                            }
                            self.rechecked.remove(&path);
                            self.pending.insert(path);
                        }
                    }
                    Err(err) => {
                        arrived = true;
                        log::debug!("watch error: {err}");
                        self.rescan = true;
                    }
                }
            }
        }
        if self.overflow.swap(false, Ordering::AcqRel) {
            arrived = true;
            self.rescan = true;
        }
        if arrived {
            // Applied once the folders have been quiet for a moment, or
            // after a while if they never are.
            let first = *self.first_event.get_or_insert(now);
            self.last_event = Some(now);
            let longest = self.limits.max_wait * (1 << self.restless.min(2));
            self.deadline = Some((now + self.limits.debounce).min(first + longest));
        }
        arrived
    }

    /// Make the next reconciliation recompute subscriptions.
    pub(crate) fn invalidate(&mut self) {
        self.inputs = 0;
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        if !self.adding.is_empty() {
            return Some(Instant::now());
        }
        [self.deadline, self.next_poll].into_iter().flatten().min()
    }

    /// Why the watcher wants a wakeup (diagnostics).
    pub(crate) fn wakeup_reason(&self) -> Option<String> {
        self.next_deadline()?;
        Some(format!(
            "watch: batch {:?}, poll {:?}, rescan {}, pending {:?}, polled {:?}",
            self.deadline
                .map(|t| t.saturating_duration_since(Instant::now())),
            self.next_poll
                .map(|t| t.saturating_duration_since(Instant::now())),
            self.rescan,
            self.pending,
            self.polled.keys().collect::<Vec<_>>(),
        ))
    }
}

impl Ide {
    /// What the watcher is doing.
    pub fn watch_status(&self) -> WatchStatus {
        self.watch.status.clone()
    }

    /// The folders watched natively and the folders polled (tests and
    /// diagnostics).
    pub fn watch_subscriptions(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        (
            self.watch.watched.iter().cloned().collect(),
            self.watch.polled.keys().cloned().collect(),
        )
    }

    /// From [`Ide::poll`]: keep subscriptions current, take events, poll
    /// what is polled, and apply a batch once it is quiet.
    pub(super) fn watch_tick(&mut self, now: Instant, events: &mut Vec<IdeEvent>) {
        self.reconcile_watches();
        self.watch.drain(now);
        if self.watch.next_poll.is_some_and(|t| now >= t) {
            self.poll_folders();
            self.watch.next_poll = Some(now + self.watch.limits.poll_interval);
        } else if self.watch.polled.values().any(Option::is_none) {
            // Baseline newly polled folders right away, so a change before
            // the first interval is still seen.
            self.poll_folders();
        }
        if self.watch.deadline.is_some_and(|t| now >= t) {
            let quiet =
                (self.watch.last_event).is_none_or(|t| t + self.watch.limits.debounce <= now);
            self.watch.restless = if quiet {
                0
            } else {
                self.watch.restless.saturating_add(1)
            };
            self.watch.deadline = None;
            self.watch.first_event = None;
            self.apply_watch_batch(events);
        }
    }

    /// Recompute subscriptions when their inputs changed.
    pub(super) fn reconcile_watches(&mut self) {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.roots_generation.hash(&mut h);
        self.workspace_epoch.hash(&mut h);
        for root in &self.roots {
            root.tree.version().hash(&mut h);
        }
        for doc in self.documents.values() {
            doc.path.hash(&mut h);
        }
        if let super::ProjectsState::Ready(report) = &self.projects {
            report.projects.len().hash(&mut h);
            report.manifest_folders.hash(&mut h);
        }
        self.exclusions.version().hash(&mut h);
        self.vcs_watch_folders().hash(&mut h);
        self.toolchains_active().len().hash(&mut h);
        self.project_model_watched_inputs().0.hash(&mut h);
        self.guidance_scan_shown().hash(&mut h);
        let pictures = self.pictures.folders();
        pictures.hash(&mut h);
        self.localization_folders().hash(&mut h);
        let inputs = h.finish();
        if inputs != self.watch.inputs {
            self.watch.inputs = inputs;
            let wanted = self.wanted_folders();
            self.watch.subscribe(wanted);
        } else if !self.watch.adding.is_empty() {
            self.watch.add_some();
        } else {
            return;
        }
        // Together at the end, so that what reads a whole set of folders
        // does it once.
        if !self.watch.adding.is_empty() {
            return;
        }
        // Newly watched folders that are already listed are read once more
        // (a change between their listing and the watch had no event).
        let relist = std::mem::take(&mut self.watch.relist);
        self.guidance_watched(&relist);
        self.manifests_before_watch(&relist);
        let mut reread: Vec<(RootId, crate::workspace::NodeId)> = Vec::new();
        for dir in &relist {
            for root in &self.roots {
                if let Some(id) = root.tree.find(dir)
                    && root.tree.node(id).children.is_some()
                {
                    reread.push((root.id(), id));
                }
            }
        }
        for (root, node) in reread {
            self.refresh_folder(root, node);
        }
    }

    /// Manifests and Sorite's own files in newly watched folders that
    /// changed while the projects were searched for: no event told of it,
    /// and the search may have read what was there before.
    fn manifests_before_watch(&mut self, dirs: &BTreeSet<PathBuf>) {
        let super::ProjectsState::Ready(report) = &self.projects else {
            return;
        };
        let Some(began) = self.watch.discovery_began else {
            return;
        };
        let roots: HashSet<&Path> = (report.projects.iter().map(|p| p.root.as_path()))
            .chain(report.manifest_folders.iter().map(PathBuf::as_path))
            .collect();
        let markers = self.manifest_markers();
        let mut changed = Vec::new();
        for dir in dirs {
            if roots.contains(dir.as_path()) {
                changed.extend(manifests_in(dir, &markers));
            } else if dir.file_name().is_some_and(|n| n == ".sorite") {
                changed.extend(own_files(dir));
            }
        }
        changed.retain(|f| crate::exclusions::stamp(f).is_some_and(|(at, _)| at > began));
        if !changed.is_empty() {
            self.watch.pending.extend(changed);
            self.watch.deadline = Some(Instant::now());
        }
    }

    /// Folders to watch, most important first, each with whether it may
    /// be watched natively (`false`: poll it).
    fn wanted_folders(&self) -> Vec<(PathBuf, bool)> {
        let mut wanted = Vec::new();
        let inside_roots = |path: &Path| self.roots.iter().any(|r| path.starts_with(r.root()));
        // Version control metadata: of every known repository once version
        // control is on, else the providers' folders at each root (ignore
        // rules read `info/exclude` and the index from there).
        let metadata = self.vcs_watch_folders();
        for root in &self.roots {
            wanted.push((root.root().to_path_buf(), true));
            if metadata.is_empty() {
                for name in self.vcs_metadata_names() {
                    let dir = root.root().join(name);
                    if dir.is_dir() {
                        wanted.push((dir.join("info"), true));
                        wanted.push((dir, true));
                    }
                }
            }
        }
        for dir in metadata {
            wanted.push((dir.join("info"), true));
            wanted.push((dir, true));
        }
        // Toolchain override files, once discovery is on (bounded by the
        // number of folders and projects; at most one stat each).
        if !self.toolchains_active().is_empty() {
            for dir in self.toolchain_override_folders() {
                let dir = dir.join(".sorite");
                if dir.is_dir() {
                    wanted.push((dir, true));
                }
            }
        }
        // Run configuration files (one stat per folder).
        for root in &self.roots {
            let dir = root.root().join(".sorite");
            if dir.is_dir() {
                wanted.push((dir, true));
            }
        }
        let containers = self.setup_container_folders();
        wanted.extend(containers.into_iter().map(|d| (d, true)));
        for doc in self.documents.values() {
            if let Some(dir) = doc.path.parent() {
                wanted.push((dir.to_path_buf(), true));
            }
        }
        if let super::ProjectsState::Ready(report) = &self.projects {
            for project in &report.projects {
                if inside_roots(&project.root) {
                    wanted.push((project.root.clone(), true));
                }
            }
        }
        // The packages of a workspace have manifests in folders that nobody
        // may have opened, and a terminal edits them.
        if let super::ProjectsState::Ready(report) = &self.projects {
            let folders = report.manifest_folders.iter().filter(|d| inside_roots(d));
            wanted.extend(folders.map(|d| (d.clone(), true)));
        }
        // The folders of files that evaluated project models read (P4-008):
        // their change makes the result stale (bounded by
        // MAX_WATCHED_INPUTS).
        let (_, evaluated) = self.project_model_watched_inputs();
        let mut input_dirs: Vec<PathBuf> = evaluated
            .iter()
            .filter_map(|p| p.parent())
            .filter(|d| inside_roots(d))
            .map(Path::to_path_buf)
            .collect();
        input_dirs.sort();
        input_dirs.dedup();
        wanted.extend(input_dirs.into_iter().map(|d| (d, true)));
        // Loaded explorer folders, shallow first. Ignored or excluded
        // folders (build output, dependencies) are polled, never watched
        // natively; folders reached through a link out of the workspace
        // are not watched at all.
        let mut folders: Vec<(usize, PathBuf, bool)> = Vec::new();
        for root in &self.roots {
            // Links leading out of the workspace, from the tree's own
            // records (no file system calls except for the links).
            let outward: Vec<&Path> = root
                .tree
                .loaded_folders()
                .map(|(_, n)| n)
                .filter(|n| n.is_symlink)
                .filter(|n| {
                    !crate::workspace::canonicalize(&n.path).is_ok_and(|r| inside_roots(&r))
                })
                .map(|n| n.path.as_path())
                .collect();
            for (_, node) in root.tree.loaded_folders() {
                if outward.iter().any(|link| node.path.starts_with(link)) {
                    continue;
                }
                let status = self.exclusions.status(&node.path, true);
                let generated = status.excluded || status.ignored();
                folders.push((node.depth, node.path.clone(), !generated));
            }
        }
        folders.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        wanted.extend(folders.into_iter().map(|(_, p, n)| (p, n)));
        // Files that describe services, while those are shown (DS-011).
        wanted.extend(self.services_watch_folders().into_iter().map(|d| (d, true)));
        // Agent files, while their page is open (bounded by the scan).
        wanted.extend(self.guidance_watch_folders().map(|d| (d.clone(), true)));
        // The SVG files that the lines on the screen name (P4E-032).
        wanted.extend(self.pictures.folders().into_iter().map(|d| (d, true)));
        wanted.extend(
            self.localization_folders()
                .iter()
                .map(|d| (d.clone(), true)),
        );
        wanted
    }

    /// Check polled folders for changes by modification time.
    fn poll_folders(&mut self) {
        self.watch.status.polls += 1;
        let dirs: Vec<PathBuf> = self.watch.polled.keys().cloned().collect();
        let mut new = BTreeSet::new();
        // The open documents of each polled folder.
        let mut docs: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
        for doc in self.documents.values() {
            if let Some(dir) = doc.path.parent()
                && self.watch.polled.contains_key(dir)
            {
                let of = docs.entry(dir.to_path_buf()).or_default();
                of.push(doc.path.clone());
            }
        }
        // Project roots: a manifest edited in place changes no folder time,
        // so their manifests are stamped too (P4-010 metadata detection).
        let markers = self.manifest_markers();
        let model = self.project_model();
        let mut project_roots: HashSet<PathBuf> =
            (model.projects.iter().map(|p| p.root().to_path_buf())).collect();
        if let super::ProjectsState::Ready(report) = &self.projects {
            project_roots.extend(report.manifest_folders.iter().cloned());
        }
        // Evaluated inputs edited in place change no folder time either.
        let (_, evaluated) = self.project_model_watched_inputs();
        for dir in dirs {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            let docs = docs.remove(&dir).unwrap_or_default();
            for doc in &docs {
                crate::exclusions::stamp(doc).hash(&mut h);
            }
            let mut manifests = if project_roots.contains(dir.as_path()) {
                manifests_in(&dir, &markers)
            } else {
                Vec::new()
            };
            for input in evaluated
                .iter()
                .filter(|p| p.parent() == Some(dir.as_path()))
            {
                if !manifests.contains(input) {
                    manifests.push(input.clone());
                }
            }
            // Sorite's own folder files (run configurations, inspection
            // profiles, toolchain overrides) are edited in place too; at
            // most 32 stamps.
            if dir.file_name().is_some_and(|n| n == ".sorite") {
                for file in own_files(&dir) {
                    if !manifests.contains(&file) {
                        manifests.push(file);
                    }
                }
            }
            let mut set = std::collections::hash_map::DefaultHasher::new();
            for m in &manifests {
                crate::exclusions::stamp(m).hash(&mut h);
                m.hash(&mut set);
            }
            let stamp = (
                std::fs::symlink_metadata(&dir)
                    .ok()
                    .and_then(|m| m.modified().ok()),
                h.finish(),
                set.finish(),
            );
            let previous = self.watch.polled.insert(dir.clone(), Some(stamp));
            if previous.flatten().is_none() {
                new.insert(dir.clone());
            }
            // A folder just moved to polling may have changed between its
            // last listing (or native event) and this baseline: read it
            // once more.
            if previous.flatten().is_none_or(|p| p != stamp) {
                let changed = previous.flatten().is_some_and(|p| p.0 != stamp.0);
                if self.watch.pending.insert(dir.clone()) && !changed {
                    self.watch.rechecked.insert(dir.clone());
                } else if changed {
                    self.watch.rechecked.remove(&dir);
                }
                for doc in &docs {
                    if self.watch.pending.insert(doc.clone()) {
                        self.watch.rechecked.insert(doc.clone());
                    }
                }
                // Only a change, never the first baseline, counts as a
                // manifest edit.
                if previous.flatten().is_some_and(|p| p.2 == stamp.2) {
                    self.watch.pending.extend(manifests);
                }
                self.watch.deadline = Some(Instant::now());
            }
        }
        if !new.is_empty() {
            self.manifests_before_watch(&new);
        }
    }

    /// Apply a batch: rules and caches first, then folders, documents,
    /// manifests and versions.
    fn apply_watch_batch(&mut self, events: &mut Vec<IdeEvent>) {
        let rescan = std::mem::take(&mut self.watch.rescan);
        let paths = std::mem::take(&mut self.watch.pending);
        let rechecked = std::mem::take(&mut self.watch.rechecked);
        if !rescan && paths.is_empty() {
            return;
        }
        self.watch.status.batches += 1;
        // The indexing coordinator reconciles what changed (P4-004).
        if rescan {
            self.indexing_rescan();
        } else {
            let changed: Vec<PathBuf> = paths.iter().cloned().collect();
            self.indexing_files_changed(&changed);
        }
        // A stopped source may have changed on disk.
        self.debug_document_touched();
        let metadata = self.vcs_metadata_names();
        let manifest_markers = self.manifest_markers();
        let mut refresh: Vec<(RootId, crate::workspace::NodeId)> = Vec::new();
        let mut docs: HashSet<DocumentId> = HashSet::new();
        let mut rules = false;
        let mut manifests = false;
        if rescan {
            self.watch.status.rescans += 1;
            self.exclusions.invalidate_all();
            rules = true;
            manifests = true;
            self.watch.status.vcs_version += 1;
            self.watch.status.config_version += 1;
            for root in &self.roots {
                for (id, _) in root.tree.loaded_folders() {
                    refresh.push((root.id(), id));
                }
            }
            docs.extend(self.documents.keys().copied());
        } else {
            docs.extend(
                self.documents
                    .values()
                    .filter(|d| paths.contains(&d.path))
                    .map(|d| d.id),
            );
            for path in &paths {
                rules |= self.exclusions.file_changed(path);
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if metadata
                    .iter()
                    .any(|m| name == m || path.components().any(|c| c.as_os_str() == m.as_str()))
                {
                    self.watch.status.vcs_version += 1;
                }
                if name == ".editorconfig" || name.ends_with(".schema.json") {
                    self.watch.status.config_version += 1;
                }
                manifests |= is_manifest(name, &manifest_markers);
                for root in &self.roots {
                    for candidate in [Some(path.as_path()), path.parent()].into_iter().flatten() {
                        if let Some(id) = root.tree.find(candidate)
                            && root.tree.node(id).children.is_some()
                        {
                            refresh.push((root.id(), id));
                        }
                    }
                }
            }
        }
        let changed: Vec<PathBuf> = paths.iter().cloned().collect();
        self.vcs_paths_changed(&changed, rescan);
        self.agents_disk_changed(&changed, rescan);
        self.toolchains_paths_changed(&changed);
        self.requirements_paths_changed(&changed);
        self.pictures.changed(&changed, rescan);
        self.run_configs_paths_changed(&changed, rescan);
        self.inspection_paths_changed(&changed, rescan);
        self.architecture_paths_changed(&changed, rescan);
        self.guidance_paths_changed(&changed, rescan);
        self.suggestions_paths_changed(&changed, rescan);
        self.services_paths_changed(&changed, rescan);
        self.workspace_analysis_paths_changed(&changed);
        self.project_model_paths_changed(&changed);
        self.search_paths_changed(&changed, &rechecked, rescan);
        self.markers_paths_changed(&changed, &rechecked, rescan);
        for path in &changed {
            self.coverage_file_changed(path);
            self.dependency_file_changed(path, true);
        }
        self.gherkin_paths_changed(&changed, rescan);
        self.localization_paths_changed(&changed, rescan);
        self.continuous_paths_changed(&changed);
        if rules {
            for root in &mut self.roots {
                root.tree.remark_ignored();
            }
            // Newly ignored files leave the index and newly visible ones
            // join it; unchanged files cost a stamp comparison.
            if !rescan {
                self.indexing_rescan();
            }
        }
        if rules || !refresh.is_empty() {
            self.refresh_file_list();
        }
        if manifests && !matches!(self.projects, super::ProjectsState::NotRequested) {
            // Consumers ask again (the tasks view does on `Changed`).
            self.rediscover_projects();
        }
        refresh.sort();
        refresh.dedup();
        for (root, node) in refresh {
            self.refresh_folder(root, node);
        }
        if !docs.is_empty() {
            self.check_documents_async(&docs);
        }
        // Ignore decisions decide native versus polled.
        if rules {
            self.watch.invalidate();
            self.reconcile_watches();
        }
        events.push(IdeEvent::Changed);
    }

    /// Re-read one loaded folder in the background.
    pub(crate) fn refresh_folder(&mut self, root: RootId, node: crate::workspace::NodeId) {
        let Some(workspace) = self.roots.iter_mut().find(|r| r.id() == root) else {
            return;
        };
        let Some(job) = workspace.tree.begin_refresh(node) else {
            return;
        };
        match self.background.submit(Job::List(job.clone())) {
            Ok(id) => {
                self.jobs.insert(id, PendingJob::List { root, job });
            }
            Err(_) => {
                // Busy: the next batch or focus check catches up.
                self.watch.rescan = true;
                self.watch.deadline = Some(Instant::now() + self.watch.limits.debounce);
            }
        }
    }
}

/// Manifests of ecosystems that have no provider crate yet (JavaScript,
/// Go, C and C++); they move to their providers with tasks 014 to 016.
const OTHER_MANIFESTS: &[RootMarker] = &[
    RootMarker::File("package.json"),
    RootMarker::File("go.mod"),
    RootMarker::File("CMakeLists.txt"),
    RootMarker::File("Makefile"),
];

impl Ide {
    /// Every registered provider's manifest files
    /// ([`ide_languages::provider::LanguageProvider::manifest_files`]),
    /// whether or not its language is active yet.
    pub(crate) fn manifest_markers(&self) -> Vec<RootMarker> {
        let mut markers: Vec<RootMarker> = OTHER_MANIFESTS.to_vec();
        for provider in self.providers.iter() {
            markers.extend_from_slice(provider.manifest_files());
        }
        markers
    }
}

/// Most entries of one project root read when looking for its manifests.
const MAX_MANIFEST_SCAN: usize = 512;

/// The manifest files directly in `dir` (bounded).
fn manifests_in(dir: &Path, markers: &[RootMarker]) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .take(MAX_MANIFEST_SCAN)
        .filter_map(Result::ok)
        .filter(|e| is_manifest(&e.file_name().to_string_lossy(), markers))
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

/// The files of a `.sorite` folder, at most 32.
fn own_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = (entries.flatten().take(32))
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    files
}

/// Now, as the file system would write it. Linux gives files the time of
/// its last tick, which is up to 10 ms behind the clock.
pub(super) fn file_time() -> SystemTime {
    #[cfg(target_os = "linux")]
    {
        let now = rustix::time::clock_gettime(rustix::time::ClockId::RealtimeCoarse);
        let seconds = u64::try_from(now.tv_sec).unwrap_or(0);
        let nanos = u32::try_from(now.tv_nsec).unwrap_or(0);
        SystemTime::UNIX_EPOCH + Duration::new(seconds, nanos)
    }
    #[cfg(not(target_os = "linux"))]
    SystemTime::now()
}

/// Files whose change can change discovered projects and tasks.
fn is_manifest(name: &str, markers: &[RootMarker]) -> bool {
    markers.iter().any(|m| m.matches(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifests_are_recognised() {
        let mut markers = OTHER_MANIFESTS.to_vec();
        for provider in ide_languages::provider::bundled_providers() {
            markers.extend_from_slice(provider.manifest_files());
        }
        for name in [
            "Cargo.toml",
            "Cargo.lock",
            "package.json",
            "App.csproj",
            "x.sln",
            "pyproject.toml",
            "global.json",
        ] {
            assert!(is_manifest(name, &markers), "{name}");
        }
        for name in ["main.rs", "Cargo.toml.bak", "csproj", ".csproj"] {
            assert!(!is_manifest(name, &markers), "{name}");
        }
    }

    #[test]
    fn subscriptions_respect_both_budgets() {
        let limits = WatchLimits {
            native: false,
            max_polled_dirs: 2,
            ..WatchLimits::default()
        };
        let mut state = WatchState::new(limits, Arc::new(|| {}));
        let dir = tempfile::tempdir().unwrap();
        let wanted: Vec<(PathBuf, bool)> = (0..5)
            .map(|n| {
                let d = dir.path().join(format!("d{n}"));
                std::fs::create_dir(&d).unwrap();
                (d, true)
            })
            .collect();
        state.subscribe(wanted);
        assert_eq!(state.status.native, 0);
        assert_eq!(state.status.polled, 2);
        assert_eq!(state.status.unwatched, 3);
        assert_eq!(state.status.native_error.as_deref(), Some("turned off"));
        assert!(state.next_deadline().is_some(), "polling is scheduled");
        state.subscribe(Vec::new());
        assert_eq!(state.status.polled, 0);
        assert!(
            state.next_deadline().is_none(),
            "nothing to poll, no wakeups"
        );
    }

    #[test]
    fn a_batch_waits_for_quiet_but_not_for_ever() {
        let limits = WatchLimits::default();
        let mut state = WatchState::new(limits.clone(), Arc::new(|| {}));
        let (tx, rx) = crossbeam_channel::unbounded();
        state.events = Some(rx);
        let start = Instant::now();
        let ms = Duration::from_millis;
        let event = |state: &mut WatchState, at: Duration| {
            let event = notify::Event::new(notify::EventKind::Any).add_path("/w/run.log".into());
            tx.send(Ok(event)).unwrap();
            assert!(state.drain(start + at));
            state.deadline.unwrap() - start
        };
        // One event: after the quiet time. Events all the time: a second.
        assert_eq!(event(&mut state, ms(0)), limits.debounce);
        assert_eq!(event(&mut state, ms(50)), ms(150));
        assert_eq!(event(&mut state, ms(980)), ms(1000));
        // It goes on: the next batches wait longer, four times at most.
        for (restless, longest) in [(1, 2000), (2, 4000), (9, 4000)] {
            state.restless = restless;
            state.first_event = None;
            event(&mut state, ms(5000));
            assert_eq!(event(&mut state, ms(4990 + longest)), ms(5000 + longest));
        }
    }

    /// P4H-009: 512 folders in one turn held the window for 18 ms.
    #[test]
    fn many_folders_are_watched_a_few_in_each_turn() {
        let mut state = WatchState::new(WatchLimits::default(), Arc::new(|| {}));
        let dir = tempfile::tempdir().unwrap();
        let wanted: Vec<(PathBuf, bool)> = (0..200)
            .map(|n| {
                let d = dir.path().join(format!("d{n:03}"));
                std::fs::create_dir(&d).unwrap();
                (d, true)
            })
            .collect();
        state.subscribe(wanted.clone());
        assert_eq!(state.status.native, WATCHES_PER_TURN);
        assert!(state.watched.contains(&wanted[0].0), "the first ones first");
        assert!(state.next_deadline().is_some(), "the next turn is due");
        let mut turns = 1;
        while !state.adding.is_empty() {
            state.add_some();
            turns += 1;
        }
        assert_eq!((state.status.native, turns), (200, 4));
        assert_eq!(state.relist.len(), 200, "each is read once more");
        assert!(state.next_deadline().is_none());
        // Asked for again: nothing is set up twice.
        state.relist.clear();
        state.subscribe(wanted);
        assert!(state.adding.is_empty() && state.relist.is_empty());
        state.subscribe(Vec::new());
        assert_eq!(state.status.native, 0);
    }
}
