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
//! - **Invalidate Caches.** The application menu's action, after the
//!   person confirms, deletes the workspace's store; indexes rebuild when
//!   next needed. It is refused while another window holds the store.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use ide_index_store::{IndexStore, Mode, Options, StoreError, StoreNotice};

use crate::Ide;
use crate::notifications as n;
use crate::subsystem::{Cx, Subsystem};

/// How long closing waits for a running open or clear.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

enum Outcome {
    Opened(Arc<IndexStore>),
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
            waker,
        }
    }

    fn locate(&mut self, roots: &[PathBuf]) {
        let dir = (!roots.is_empty()).then(|| ide_index_store::store_dir(&self.cache_base, roots));
        if dir != self.dir {
            // The previous workspace's store goes, and its memory with it.
            self.store = None;
            self.dir = dir;
        }
        self.exists = self
            .dir
            .as_deref()
            .is_some_and(|d| d.join(ide_index_store::STORE_FILE).is_file());
    }

    fn start(&mut self, dir: PathBuf, roots: Vec<PathBuf>, clear: bool) -> Receiver<Outcome> {
        let (tx, rx) = mpsc::sync_channel(1);
        let waker = Arc::clone(&self.waker);
        let options = self.options.clone();
        let fallback = options.clone();
        let work = dir.clone();
        let base = self.cache_base.clone();
        let spawned = std::thread::Builder::new()
            .name("index-store".into())
            .spawn(move || {
                let outcome = if clear {
                    Outcome::Cleared(delete(&work))
                } else {
                    let store = IndexStore::open(&work, &options);
                    if store.mode() == &Mode::Writer {
                        // Best effort: only names the folders for the
                        // "which workspace is this" listing.
                        let _ = ide_index_store::record_roots(&work, &roots);
                    }
                    Outcome::Opened(Arc::new(store))
                };
                let _ = tx.send(outcome);
                waker();
                // The window has its store; nobody waits for this.
                ide_index_store::delete_unused(&base, &work, std::time::SystemTime::now());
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
        let rx = self.index_stores.start(dir.clone(), roots, false);
        self.index_stores.job = Some(Job {
            dir,
            rx,
            notification: None,
        });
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
        let rx = self.index_stores.start(dir.clone(), Vec::new(), true);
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
