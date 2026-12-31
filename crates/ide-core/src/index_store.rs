//! The workspace's persistent index store (P4-003, ADR 0100).
//!
//! One store per workspace (its set of root folders), in the user's cache
//! folder, never inside the workspace ([`ide_index_store`]). This subsystem
//! only locates, opens, reports and clears it; index families and what
//! fills them come with P4-004 onward.
//!
//! - **Off the startup path.** Opening a workspace checks only whether the
//!   store file exists (one `stat`). The store is opened on a worker thread
//!   the first time an index asks for it ([`Ide::request_index_store`]).
//! - **One job at a time.** Opening and clearing run on one short-lived
//!   worker each, never two at once; the owner thread only takes the
//!   result ([`Ide::index_store_tick`]).
//! - **Released on close.** When the workspace's folders change, the open
//!   store is dropped (its cache memory goes with it) and the next request
//!   opens the new workspace's store.
//! - **Visible recovery.** What the store reports on open or later (a
//!   damaged store replaced, a family of another schema discarded, a
//!   folder that cannot be used, another window writing) becomes a
//!   notification.
//! - **Trimmed on request.** [`Trim`] takes the text index out of the
//!   store, or only gives free pages back, once nobody uses the store; the
//!   other indexes stay. The same happens while a store is opened in a
//!   workspace whose text index was turned off meanwhile.
//! - **Invalidate Caches.** The application menu's action, after the
//!   person confirms, deletes the workspace's store; indexes rebuild when
//!   next needed. It is refused while another window holds the store.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ide_index_store::{IndexStore, Mode, Options, StoreError, StoreNotice};

use crate::Ide;
use crate::indexing::text::{self, Trim};
use crate::notifications as n;
use crate::subsystem::{Cx, Subsystem};

/// How long closing waits for a running open or clear.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

/// How long a trim waits for searches that still read the store. After it
/// the text index goes all the same, and the next session gives the space
/// back.
const READERS_WAIT: Duration = Duration::from_secs(10);

/// What the indexes take on disk ([`Ide::index_usage`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexUsage {
    /// This workspace's store: the file, and what of it the text index,
    /// the other indexes and nothing at all take.
    pub here: u64,
    pub text: u64,
    pub others: u64,
    pub unused: u64,
    /// The stores of other workspaces, together.
    pub elsewhere: u64,
    pub elsewhere_stores: usize,
}

fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

enum Work {
    Open,
    Clear,
    Trim {
        why: Trim,
        store: Option<Arc<IndexStore>>,
        /// Coordinators that still hold the store.
        previous: Vec<JoinHandle<()>>,
    },
}

enum Outcome {
    Opened(Arc<IndexStore>),
    /// The store again, whether the text index went, and the bytes given
    /// back.
    Trimmed(Arc<IndexStore>, Trim, bool, u64),
    /// Bytes freed, or why not.
    Cleared(Result<u64, String>),
}

struct Job {
    /// The store folder the job works on; a result for another one (the
    /// workspace changed meanwhile) is dropped.
    dir: PathBuf,
    rx: Receiver<Outcome>,
    /// The clear's notification.
    notification: Option<n::NotificationId>,
}

/// What [`Ide::index_store_status`] reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexStoreStatus {
    /// The workspace's store folder; `None` without a folder open.
    pub dir: Option<PathBuf>,
    /// A store file exists for this workspace.
    pub exists: bool,
    /// Open in this window, and how.
    pub mode: Option<Mode>,
    /// An open or a clear is running.
    pub busy: bool,
}

pub(crate) struct IndexStores {
    /// The user's cache folder for Sorite.
    cache_base: PathBuf,
    options: Options,
    dir: Option<PathBuf>,
    exists: bool,
    store: Option<Arc<IndexStore>>,
    job: Option<Job>,
    usage: Option<IndexUsage>,
    measuring: Option<Receiver<IndexUsage>>,
    /// The removal of other workspaces' text indexes: its result, and what
    /// stops it.
    elsewhere: Option<(Receiver<String>, n::NotificationId, Arc<AtomicBool>)>,
    waker: Arc<dyn Fn() + Send + Sync>,
}

impl IndexStores {
    pub(crate) fn new(cache_base: PathBuf, waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            cache_base,
            options: Options::default(),
            dir: None,
            exists: false,
            store: None,
            job: None,
            usage: None,
            measuring: None,
            elsewhere: None,
            waker,
        }
    }

    fn locate(&mut self, roots: &[PathBuf]) {
        let dir = (!roots.is_empty()).then(|| ide_index_store::store_dir(&self.cache_base, roots));
        if dir != self.dir {
            // The previous workspace's store goes, and its memory with it.
            self.store = None;
            self.usage = None;
            self.dir = dir;
        }
        self.exists = self
            .dir
            .as_deref()
            .is_some_and(|d| d.join(ide_index_store::STORE_FILE).is_file());
    }

    /// `text`: whether this workspace keeps its text index.
    fn start(
        &mut self,
        dir: PathBuf,
        roots: Vec<PathBuf>,
        work: Work,
        text: bool,
    ) -> Receiver<Outcome> {
        let (tx, rx) = mpsc::sync_channel(1);
        let waker = Arc::clone(&self.waker);
        let options = self.options.clone();
        let fallback = options.clone();
        let base = self.cache_base.clone();
        let clear = matches!(work, Work::Clear);
        let spawned = std::thread::Builder::new()
            .name("index-store".into())
            .spawn(move || {
                let outcome = match work {
                    Work::Clear => Outcome::Cleared(delete(&dir)),
                    Work::Open => {
                        let mut store = IndexStore::open(&dir, &options);
                        if store.mode() == &Mode::Writer {
                            // Best effort: only names the folders for the
                            // "which workspace is this" listing.
                            let _ = ide_index_store::record_roots(&dir, &roots);
                            // Left from before it was turned off.
                            if !text && text::remove(&store) == Ok(true) {
                                let _ = store.compact();
                            }
                        }
                        Outcome::Opened(Arc::new(store))
                    }
                    Work::Trim {
                        why,
                        store,
                        previous,
                    } => {
                        for p in previous {
                            let _ = p.join();
                        }
                        trim(&dir, &options, why, store)
                    }
                };
                let _ = tx.send(outcome);
                waker();
                // The window has its store; nobody waits for this.
                ide_index_store::delete_unused(&base, &dir, std::time::SystemTime::now());
            });
        if spawned.is_err() {
            let (tx, rx) = mpsc::sync_channel(1);
            let _ = tx.send(if clear {
                Outcome::Cleared(Err("no worker thread could be started".into()))
            } else {
                Outcome::Opened(Arc::new(IndexStore::in_memory(
                    "no worker thread could be started",
                    &fallback,
                )))
            });
            return rx;
        }
        rx
    }
}

/// Take the store for this thread alone, do what `why` asks, and hand it
/// back.
fn trim(dir: &Path, options: &Options, why: Trim, store: Option<Arc<IndexStore>>) -> Outcome {
    let remove = matches!(why, Trim::TurnedOff | Trim::NoRoom);
    let mut shared = store.unwrap_or_else(|| Arc::new(IndexStore::open(dir, options)));
    let before = shared.file_bytes();
    let deadline = Instant::now() + READERS_WAIT;
    while Arc::strong_count(&shared) > 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut store = match Arc::try_unwrap(shared) {
        Ok(store) => store,
        Err(busy) => {
            // A long search reads it: the index goes, the space later.
            let removed = remove && text::remove(&busy) == Ok(true);
            return Outcome::Trimmed(busy, why, removed, 0);
        }
    };
    if matches!(why, Trim::NoRoom | Trim::Reopen) {
        // After a failed write the engine refuses everything until the
        // file is opened again.
        drop(store);
        store = IndexStore::open(dir, options);
    }
    let mut removed = false;
    if remove && store.mode() == &Mode::Writer {
        match text::remove(&store) {
            Ok(there) => removed = there,
            // Not even that has room: the whole store goes. The other
            // indexes are made again when there is some.
            Err(_) => {
                drop(store);
                let _ = delete(dir);
                store = IndexStore::open(dir, options);
                removed = true;
            }
        }
    }
    if removed || why == Trim::Asked {
        let _ = store.compact();
    }
    let freed = before.saturating_sub(store.file_bytes());
    shared = Arc::new(store);
    Outcome::Trimmed(shared, why, removed, freed)
}

fn delete(dir: &Path) -> Result<u64, String> {
    if !dir.exists() {
        return Ok(0);
    }
    let bytes: u64 = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0);
    ide_index_store::delete_store(dir)
        .map(|()| bytes)
        .map_err(|e| match e {
            StoreError::InUse => {
                "Another Sorite window is using this workspace's index. Close it and try again."
                    .into()
            }
            other => other.to_string(),
        })
}

impl Subsystem for IndexStores {
    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        self.locate(&cx.root_paths());
    }

    fn shutdown(&mut self) {
        if let Some((_, _, stop)) = self.elsewhere.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(job) = self.job.take() {
            let _ = job.rx.recv_timeout(SHUTDOWN_WAIT);
        }
        // Dropping the last handle closes the store cleanly.
        self.store = None;
    }
}

fn notice_level(notice: &StoreNotice) -> n::NotificationLevel {
    match notice {
        StoreNotice::Checked | StoreNotice::ReadOnly => n::NotificationLevel::Info,
        StoreNotice::Replaced(_)
        | StoreNotice::FamilyReset { .. }
        | StoreNotice::NotPersistent(_) => n::NotificationLevel::Warning,
    }
}

impl Ide {
    /// The workspace's index store: where it is, whether it exists, and
    /// whether this window has it open.
    pub fn index_store_status(&self) -> IndexStoreStatus {
        let s = &self.index_stores;
        IndexStoreStatus {
            dir: s.dir.clone(),
            exists: s.exists || s.store.as_ref().is_some_and(|st| st.dir().is_some()),
            mode: s.store.as_ref().map(|st| st.mode().clone()),
            busy: s.job.is_some(),
        }
    }

    /// Use `store` in place of the workspace's own (a full disk).
    #[cfg(any(test, feature = "testing"))]
    pub fn set_index_store_for_test(&mut self, store: Arc<IndexStore>) {
        self.index_stores.store = Some(store);
    }

    /// Whether this workspace has an index store on disk (the application
    /// menu shows Invalidate Caches only then).
    pub fn index_store_exists(&self) -> bool {
        self.index_store_status().exists
    }

    /// The open store, once [`Ide::request_index_store`] has opened it.
    pub fn index_store(&self) -> Option<Arc<IndexStore>> {
        self.index_stores.store.clone()
    }

    /// Open the workspace's store on a worker thread unless it is open or
    /// being opened; [`Ide::index_store`] has it afterwards. Nothing
    /// happens without a folder open.
    pub fn request_index_store(&mut self) {
        let s = &mut self.index_stores;
        if s.store.is_some() || s.job.is_some() {
            return;
        }
        let Some(dir) = s.dir.clone() else {
            return;
        };
        let roots: Vec<PathBuf> = self
            .roots()
            .iter()
            .map(|r| r.root().to_path_buf())
            .collect();
        let text = self.text_index_wanted();
        let rx = self
            .index_stores
            .start(dir.clone(), roots, Work::Open, text);
        self.index_stores.job = Some(Job {
            dir,
            rx,
            notification: None,
        });
    }

    /// Trim the workspace's store on a worker, after `previous` have let go
    /// of it. Until then there is no store: searches read the files and no
    /// coordinator runs.
    pub(crate) fn trim_index_store(&mut self, why: Trim, previous: Vec<JoinHandle<()>>) {
        let s = &mut self.index_stores;
        let Some(dir) = s.dir.clone() else {
            return;
        };
        let store = s.store.take();
        let work = Work::Trim {
            why,
            store,
            previous,
        };
        let rx = s.start(dir.clone(), Vec::new(), work, true);
        let notification = (why == Trim::Asked).then(|| {
            let mut spec = n::NotificationSpec::new(
                n::NotificationLevel::Info,
                n::NotificationSource::Subsystem("index"),
                "Index space",
                "Giving unused space back",
            );
            spec.progress = Some(n::NotificationProgress {
                fraction: None,
                cancellable: false,
                steps: Vec::new(),
            });
            spec.awaited = true;
            spec.key = Some("index:reclaim".into());
            self.notify(spec)
        });
        self.index_stores.job = Some(Job {
            dir,
            rx,
            notification,
        });
    }

    /// Whether the store is being opened, cleared or trimmed.
    pub(crate) fn index_store_busy(&self) -> bool {
        self.index_stores.job.is_some()
    }

    /// Give the unused space in this workspace's store back to the disk.
    /// Every index stays; searches read the files for the moment it takes.
    pub fn reclaim_index_space(&mut self) -> Result<(), String> {
        if self.index_stores.job.is_some() {
            return Err("The index store is busy; try again in a moment.".into());
        }
        if !self.index_store_exists() {
            return Err("This workspace has no index on the disk.".into());
        }
        if self.index_store_status().mode == Some(Mode::Reader) {
            return Err(
                "Another Sorite window keeps this workspace's index. Do it there, or close it."
                    .into(),
            );
        }
        self.indexing_trim(Trim::Asked);
        Ok(())
    }

    /// Take the text index out of the stores of every other workspace. One
    /// that another window uses is left out and named in the result.
    pub fn remove_text_indexes_elsewhere(&mut self) -> Result<(), String> {
        if self.index_stores.elsewhere.is_some() {
            return Err("The other text indexes are being removed already.".into());
        }
        let mut spec = n::NotificationSpec::new(
            n::NotificationLevel::Info,
            n::NotificationSource::Subsystem("index"),
            "Text indexes of other workspaces",
            "Removing them",
        );
        spec.progress = Some(n::NotificationProgress {
            fraction: None,
            cancellable: false,
            steps: Vec::new(),
        });
        spec.awaited = true;
        spec.key = Some("index:elsewhere".into());
        let id = self.notify(spec);
        let s = &mut self.index_stores;
        let (base, mine) = (s.cache_base.clone(), s.dir.clone());
        let options = s.options.clone();
        let waker = Arc::clone(&s.waker);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let (tx, rx) = mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name("index-elsewhere".into())
            .spawn(move || {
                let (mut freed, mut done, mut left) = (0, 0, 0);
                for info in ide_index_store::list_stores(&base) {
                    if stopped.load(Ordering::Relaxed) {
                        break;
                    }
                    let known = info.dir.join(ide_index_store::STORE_FILE).is_file();
                    if Some(&info.dir) == mine.as_ref() || !known {
                        continue;
                    }
                    let mut store = IndexStore::open(&info.dir, &options);
                    if store.mode() != &Mode::Writer {
                        left += 1;
                        continue;
                    }
                    let before = store.file_bytes();
                    if text::remove(&store) == Ok(true) {
                        let _ = store.compact();
                        freed += before.saturating_sub(store.file_bytes());
                        done += 1;
                    }
                }
                let mut said = match done {
                    0 => "No other workspace had one.".to_owned(),
                    1 => format!("Removed 1 text index, {} given back.", mib(freed)),
                    n => format!("Removed {n} text indexes, {} given back.", mib(freed)),
                };
                if left > 0 {
                    said.push_str(&format!(" {left} in use by another window stayed."));
                }
                let _ = tx.send(said);
                waker();
            });
        if spawned.is_err() {
            self.finish_notification(
                id,
                n::NotificationLevel::Error,
                "No worker thread could be started.",
            );
            return Ok(());
        }
        self.index_stores.elsewhere = Some((rx, id, stop));
        Ok(())
    }

    /// What the indexes take on disk, as last measured
    /// ([`Ide::request_index_usage`]).
    pub fn index_usage(&self) -> Option<&IndexUsage> {
        self.index_stores.usage.as_ref()
    }

    /// Measure what the indexes take, on a worker: asked for when a view
    /// shows it, never on a timer.
    pub fn request_index_usage(&mut self) {
        let s = &mut self.index_stores;
        if s.measuring.is_some() || s.job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let (base, dir, store) = (s.cache_base.clone(), s.dir.clone(), s.store.clone());
        let waker = Arc::clone(&s.waker);
        let spawned = std::thread::Builder::new()
            .name("index-usage".into())
            .spawn(move || {
                let mut usage = IndexUsage::default();
                for info in ide_index_store::list_stores(&base) {
                    if Some(&info.dir) == dir.as_ref() {
                        usage.here = info.bytes;
                    } else {
                        usage.elsewhere += info.bytes;
                        usage.elsewhere_stores += 1;
                    }
                }
                if let Some(families) = store.and_then(|s| s.family_bytes().ok()) {
                    let of_text = [text::TEXT_FAMILY.name, text::TEXT_POSTINGS.name];
                    for (name, bytes) in families {
                        if of_text.contains(&name.as_str()) {
                            usage.text += bytes;
                        } else {
                            usage.others += bytes;
                        }
                    }
                    usage.unused = usage.here.saturating_sub(usage.text + usage.others);
                }
                let _ = tx.send(usage);
                waker();
            });
        if spawned.is_ok() {
            self.index_stores.measuring = Some(rx);
        }
    }

    fn index_usage_tick(&mut self) {
        let s = &mut self.index_stores;
        match s.measuring.as_ref().map(Receiver::try_recv) {
            Some(Ok(usage)) => {
                s.measuring = None;
                if s.usage.as_ref() != Some(&usage) {
                    s.usage = Some(usage);
                    self.mark(crate::invalidations::Invalidation::Indexing);
                }
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => s.measuring = None,
            _ => {}
        }
        let s = &mut self.index_stores;
        let said = match s.elsewhere.as_ref().map(|(rx, ..)| rx.try_recv()) {
            Some(Ok(said)) => Ok(said),
            Some(Err(mpsc::TryRecvError::Disconnected)) => Err("The worker stopped."),
            _ => return,
        };
        let Some((_, id, _)) = s.elsewhere.take() else {
            return;
        };
        match said {
            Ok(said) => self.finish_notification(id, n::NotificationLevel::Success, &said),
            Err(why) => self.finish_notification(id, n::NotificationLevel::Error, why),
        }
        self.request_index_usage();
    }

    /// Tell what a trim did.
    fn index_trimmed(
        &mut self,
        why: Trim,
        removed: bool,
        freed: u64,
        asked: Option<n::NotificationId>,
    ) {
        let (level, title, text) = match why {
            Trim::Asked => {
                let text = if freed == 0 {
                    "There was no unused space.".to_owned()
                } else {
                    format!("Gave {} back.", mib(freed))
                };
                if let Some(id) = asked {
                    self.finish_notification(id, n::NotificationLevel::Success, &text);
                }
                return;
            }
            Trim::TurnedOff if removed => (
                n::NotificationLevel::Info,
                "Text index removed",
                format!(
                    "{} given back. Find in Files reads every file now and finds the same.",
                    mib(freed)
                ),
            ),
            Trim::NoRoom => (
                n::NotificationLevel::Warning,
                "The disk is full",
                format!(
                    "Sorite removed this workspace's text index to make room ({}). Find in Files \
                     reads every file and finds the same. It is built again in the next session, \
                     or when you turn it on in Settings, Performance.",
                    mib(freed)
                ),
            ),
            Trim::TurnedOff | Trim::Reopen => return,
        };
        let mut spec = n::NotificationSpec::new(
            level,
            n::NotificationSource::Subsystem("index"),
            title,
            text,
        );
        spec.key = Some("index:trimmed".into());
        self.notify(spec);
    }

    /// Invalidate Caches: delete this workspace's index store (the person
    /// confirmed first). Progress and the outcome are a notification;
    /// indexes rebuild when next needed. Refused with nothing to clear,
    /// while an open or clear runs, or (in the notification) while another
    /// window holds the store.
    pub fn invalidate_caches(&mut self) -> Result<(), String> {
        if self.index_stores.job.is_some() {
            return Err("The index store is busy; try again in a moment.".into());
        }
        let Some(dir) = self.index_stores.dir.clone() else {
            return Err("Open a folder first.".into());
        };
        if !self.index_store_exists() {
            return Err("This workspace has no index caches to clear.".into());
        }
        // This window's handles go first so the store can be deleted: the
        // indexing coordinator's, then the window's own.
        self.indexing_release();
        self.index_stores.store = None;
        let mut spec = n::NotificationSpec::new(
            n::NotificationLevel::Info,
            n::NotificationSource::Subsystem("index"),
            "Invalidate caches",
            "Clearing this workspace's index",
        );
        spec.progress = Some(n::NotificationProgress {
            fraction: None,
            cancellable: false,
            steps: Vec::new(),
        });
        spec.awaited = true;
        spec.key = Some("index:invalidate".into());
        let id = self.notify(spec);
        let rx = self
            .index_stores
            .start(dir.clone(), Vec::new(), Work::Clear, true);
        self.index_stores.job = Some(Job {
            dir,
            rx,
            notification: Some(id),
        });
        Ok(())
    }

    /// Take a finished open or clear, and turn the store's notices into
    /// notifications. Bounded bookkeeping only.
    pub(crate) fn index_store_tick(&mut self) {
        self.index_usage_tick();
        let finished = match &self.index_stores.job {
            Some(job) => match job.rx.try_recv() {
                Ok(outcome) => Some(outcome),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Outcome::Cleared(Err("the index worker stopped".into())))
                }
            },
            None => None,
        };
        if let Some(outcome) = finished {
            let Some(job) = self.index_stores.job.take() else {
                return;
            };
            let current = self.index_stores.dir.as_ref() == Some(&job.dir);
            match outcome {
                Outcome::Opened(store) if current => {
                    self.index_stores.exists = store.dir().is_some();
                    self.index_stores.store = Some(store);
                }
                Outcome::Trimmed(store, why, removed, freed) => {
                    if current {
                        self.index_stores.exists = store.dir().is_some();
                        self.index_stores.store = Some(store);
                    }
                    self.index_trimmed(why, removed, freed, job.notification);
                    self.request_index_usage();
                }
                // The workspace changed meanwhile: dropped (and closed).
                Outcome::Opened(_) => {}
                Outcome::Cleared(result) => {
                    if current {
                        self.index_stores.exists =
                            job.dir.join(ide_index_store::STORE_FILE).is_file();
                    }
                    if let Some(id) = job.notification {
                        match result {
                            Ok(bytes) => self.finish_notification(
                                id,
                                n::NotificationLevel::Success,
                                &format!(
                                    "Cleared {:.1} MiB. Indexes are rebuilt when next needed.",
                                    bytes as f64 / (1024.0 * 1024.0)
                                ),
                            ),
                            Err(why) => {
                                self.finish_notification(id, n::NotificationLevel::Error, &why)
                            }
                        }
                    }
                }
            }
        }
        let notices = match &self.index_stores.store {
            Some(store) => store.take_notices(),
            None => return,
        };
        for notice in notices {
            if notice == StoreNotice::Checked {
                continue;
            }
            let mut spec = n::NotificationSpec::new(
                notice_level(&notice),
                n::NotificationSource::Subsystem("index"),
                "Index store",
                notice.to_string(),
            );
            spec.key = Some(format!("index:{notice}"));
            self.notify(spec);
        }
    }
}
