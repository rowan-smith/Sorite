//! The session owner: one thread that holds the [`Ide`] and runs every
//! request in arrival order.
//!
//! `Ide` has a single-owner `&mut` API. Tauri runs commands on a thread
//! pool, so commands never touch the session directly: they send a job to
//! this thread through a bounded channel and wait for its reply. A full
//! channel answers [`BridgeError::Busy`] instead of queueing without limit.
//! Background work in the core wakes the thread through `IdeOptions::waker`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use ide_core::config::{ConfigPaths, WorkbenchState};
use ide_core::documents::DocumentId;
use ide_core::invalidations::Invalidation;
use ide_core::trust::Permission;
use ide_core::{Ide, IdeEvent, IdeOptions, Notice};
use serde::{Deserialize, Serialize};

use crate::protocol::{BridgeError, Event, NoticeLevel};

/// Requests that may wait for the owner at once. Each in-flight frontend
/// call holds one slot; the frontend keeps at most one sync per document.
pub const CHANNEL_CAPACITY: usize = 256;

type Job = Box<dyn FnOnce(&mut Owner) + Send>;

/// Answers a request later (after background work), from the owner thread.
pub type Responder<T> = Box<dyn FnOnce(Result<T, BridgeError>) + Send>;

/// Documents that may be opening in the background at once.
pub const MAX_PENDING_OPENS: usize = 16;

pub(crate) struct PendingOpen {
    pub(crate) path: PathBuf,
    pub(crate) relative: String,
    /// Client request id, for `cancel_request`.
    pub(crate) request: Option<String>,
    /// `None` once answered (cancelled): the read still finishes in the
    /// core, and the document is then closed unless something else uses it.
    pub(crate) reply: Option<Responder<crate::documents::OpenedDocument>>,
    /// Started by the host for the file given on the command line, before
    /// the page asks (H07): the page's open takes it over, and it stays
    /// open if it finishes first.
    pub(crate) prefetch: bool,
}

/// Bytes of request payload (document edits) that may wait for the owner
/// at once, across every queued request. The per-request limit of the core
/// ([`ide_core::replica::ReplicaLimits`]) bounds one request; this bounds
/// their sum, so a flood of large requests from the page cannot hold the
/// whole queue's worth of payloads in memory. Beyond it, requests answer
/// [`BridgeError::Busy`] and the frontend retries with backoff.
pub const MAX_QUEUED_PAYLOAD_BYTES: usize = 64 * 1024 * 1024;

/// Shown when the owner thread stops after an internal error.
pub const SESSION_FAILED_NOTICE: &str = "Sorite stopped this session after an internal error. \
Unsaved changes are kept for recovery: restart Sorite to restore them.";

/// Longest client request id accepted.
pub const MAX_REQUEST_ID: usize = 64;

/// Events delivered per owner turn. Beyond it, notices are summarised; state
/// events (`changed`, `documentChanged`) are coalesced before the limit
/// applies and save results are never dropped.
pub const MAX_EVENTS_PER_TURN: usize = 64;

enum Message {
    Job(Job),
    /// Background work finished: run [`Ide::poll`].
    Wake,
}

/// Where events for the frontend go. The Tauri app sends them over an IPC
/// channel; tests collect them.
pub type EventSink = Box<dyn Fn(Event) + Send>;

/// Cloneable handle used by command handlers.
#[derive(Clone)]
pub struct OwnerHandle {
    tx: SyncSender<Message>,
    generation: String,
    /// Payload bytes reserved by queued and running requests.
    payload: Arc<AtomicUsize>,
    payload_limit: usize,
}

/// A reservation of queued payload bytes ([`OwnerHandle::reserve_payload`]).
/// Released exactly once, when dropped: move it into the job so that it is
/// released when the job has run, or when the job is dropped unrun (queue
/// full, session ended).
#[derive(Debug)]
#[must_use = "the reservation is released when dropped"]
pub struct PayloadPermit {
    bytes: usize,
    pool: Arc<AtomicUsize>,
}

impl Drop for PayloadPermit {
    fn drop(&mut self) {
        self.pool.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

impl std::fmt::Debug for OwnerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnerHandle")
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

/// Options for starting the owner.
#[derive(Debug, Default)]
pub struct OwnerOptions {
    pub config: Option<PathBuf>,
    pub workspace: Option<PathBuf>,
    pub capacity: Option<usize>,
    /// Queued payload budget instead of [`MAX_QUEUED_PAYLOAD_BYTES`] (tests).
    pub payload_limit: Option<usize>,
    /// Language server per language instead of the built-in choice (tests
    /// use the deterministic fake server).
    pub server_overrides: Vec<(
        ide_core::languages::LanguageId,
        Option<ide_core::languages::lsp::ServerConfig>,
    )>,
    /// Digest of the generated command contract (reported in `hello`).
    pub contract_digest: Option<String>,
    /// The machine toolchain discovery looks at instead of this one
    /// (tests use a synthetic home and `PATH`).
    pub toolchain_host: Option<ide_core::toolchains::Host>,
}

impl OwnerHandle {
    /// Start the owner thread. Returns once the session exists, so the
    /// first request never races construction.
    pub fn start(options: OwnerOptions) -> Self {
        let capacity = options.capacity.unwrap_or(CHANNEL_CAPACITY);
        let payload_limit = options.payload_limit.unwrap_or(MAX_QUEUED_PAYLOAD_BYTES);
        let (tx, rx) = mpsc::sync_channel::<Message>(capacity);
        let generation = new_generation();
        let waker_tx = tx.clone();
        let ai_waker = tx.clone();
        let server_overrides = options.server_overrides;
        let toolchain_host = options.toolchain_host;
        let contract_digest = options.contract_digest.clone();
        let config = options
            .config
            .clone()
            .map_or_else(ConfigPaths::discover, ConfigPaths::at);
        let generation_for_thread = generation.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        thread::Builder::new()
            .name("sorite-session".into())
            .spawn(move || {
                let workbench = WorkbenchState::load(&config.workbench_state());
                let mut ide_options = IdeOptions::new(config.clone());
                ide_options.server_overrides = server_overrides;
                ide_options.toolchain_host = toolchain_host;
                // A full channel already guarantees a wake-up; dropping the
                // signal then is harmless.
                ide_options.waker = Box::new(move || {
                    let _ = waker_tx.try_send(Message::Wake);
                });
                let ide = Ide::new(ide_options);
                let ai = crate::ai::new_session(move || {
                    let _ = ai_waker.try_send(Message::Wake);
                });
                let mut owner = Owner {
                    ide,
                    generation: generation_for_thread,
                    sink: None,
                    known: HashMap::new(),
                    paths: HashMap::new(),
                    tree_seen: 0,
                    history_seen: (0, 0),
                    vcs_seen: 0,
                    toolchains_seen: 0,
                    managed_seen: 0,
                    vcs_ops_seen: 0,
                    roots_seen: (0, 0),
                    search_seen: 0,
                    ai,
                    ai_seen: 0,
                    inline_doc: None,
                    disk_seen: HashMap::new(),
                    language_seen: HashMap::new(),
                    diagnostics_seen: 0,
                    semantic_seen: 0,
                    semantic_docs: Vec::new(),
                    nav: Default::default(),
                    quit: false,
                    shut_down: false,
                    initial_file: None,
                    notices: Vec::new(),
                    pending_opens: Vec::new(),
                    outbox: Vec::new(),
                    views: HashMap::new(),
                    config,
                    workbench,
                    contract_digest,
                };
                if let Some(path) = &options.workspace {
                    owner.open_path(path);
                }
                // The page reads the tree when it starts; only later
                // changes are announced.
                owner.tree_seen = owner.tree_version();
                owner.roots_seen = (owner.ide.workspace_epoch(), owner.ide.roots_generation());
                owner.search_seen = owner.search_fingerprint();
                // The same holds for what the core marked while opening.
                let _ = owner.ide.take_invalidations();
                let _ = ready_tx.send(());
                owner.run(rx);
            })
            .expect("spawn session owner thread");
        let _ = ready_rx.recv();
        Self {
            tx,
            generation,
            payload: Arc::new(AtomicUsize::new(0)),
            payload_limit,
        }
    }

    pub fn generation(&self) -> &str {
        &self.generation
    }

    /// Reserve `bytes` of the queued payload budget for one request.
    /// [`BridgeError::Busy`] when other requests hold too much of it (the
    /// caller retries); [`BridgeError::Invalid`] when the request alone is
    /// larger than the whole budget (retrying would never help).
    pub fn reserve_payload(&self, bytes: usize) -> Result<PayloadPermit, BridgeError> {
        if bytes > self.payload_limit {
            return Err(BridgeError::invalid("request too large"));
        }
        let mut current = self.payload.load(Ordering::Acquire);
        loop {
            if current + bytes > self.payload_limit {
                return Err(BridgeError::Busy);
            }
            match self.payload.compare_exchange_weak(
                current,
                current + bytes,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Ok(PayloadPermit {
                        bytes,
                        pool: self.payload.clone(),
                    });
                }
                Err(actual) => current = actual,
            }
        }
    }

    /// Payload bytes currently reserved (tests and diagnostics).
    pub fn queued_payload_bytes(&self) -> usize {
        self.payload.load(Ordering::Acquire)
    }

    /// Run `f` on the owner thread and wait for its result. Checks the
    /// session generation first.
    pub async fn call<T: Send + 'static>(
        &self,
        generation: &str,
        f: impl FnOnce(&mut Owner) -> Result<T, BridgeError> + Send + 'static,
    ) -> Result<T, BridgeError> {
        if generation != self.generation {
            return Err(BridgeError::StaleSession);
        }
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        let job: Job = Box::new(move |owner| {
            let _ = reply_tx.send(f(owner));
        });
        match self.tx.try_send(Message::Job(job)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(BridgeError::Busy),
            Err(TrySendError::Disconnected(_)) => return Err(BridgeError::SessionEnded),
        }
        reply_rx.await.unwrap_or(Err(BridgeError::SessionEnded))
    }

    /// Like [`OwnerHandle::call`], for work that finishes later: `f` gets
    /// a responder to call (now or from a later poll) instead of returning.
    pub async fn call_deferred<T: Send + 'static>(
        &self,
        generation: &str,
        f: impl FnOnce(&mut Owner, Responder<T>) + Send + 'static,
    ) -> Result<T, BridgeError> {
        if generation != self.generation {
            return Err(BridgeError::StaleSession);
        }
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        let job: Job = Box::new(move |owner| {
            f(
                owner,
                Box::new(move |result| {
                    let _ = reply_tx.send(result);
                }),
            );
        });
        match self.tx.try_send(Message::Job(job)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(BridgeError::Busy),
            Err(TrySendError::Disconnected(_)) => return Err(BridgeError::SessionEnded),
        }
        reply_rx.await.unwrap_or(Err(BridgeError::SessionEnded))
    }

    /// Blocking variant of [`OwnerHandle::call_deferred`] for tests.
    pub fn call_deferred_blocking<T: Send + 'static>(
        &self,
        generation: &str,
        f: impl FnOnce(&mut Owner, Responder<T>) + Send + 'static,
    ) -> Result<T, BridgeError> {
        if generation != self.generation {
            return Err(BridgeError::StaleSession);
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        let job: Job = Box::new(move |owner| {
            f(
                owner,
                Box::new(move |result| {
                    let _ = reply_tx.send(result);
                }),
            );
        });
        match self.tx.try_send(Message::Job(job)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(BridgeError::Busy),
            Err(TrySendError::Disconnected(_)) => return Err(BridgeError::SessionEnded),
        }
        reply_rx.recv().unwrap_or(Err(BridgeError::SessionEnded))
    }

    /// Blocking variant for tests and shutdown paths outside an async
    /// runtime.
    pub fn call_blocking<T: Send + 'static>(
        &self,
        generation: &str,
        f: impl FnOnce(&mut Owner) -> Result<T, BridgeError> + Send + 'static,
    ) -> Result<T, BridgeError> {
        if generation != self.generation {
            return Err(BridgeError::StaleSession);
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        let job: Job = Box::new(move |owner| {
            let _ = reply_tx.send(f(owner));
        });
        match self.tx.try_send(Message::Job(job)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(BridgeError::Busy),
            Err(TrySendError::Disconnected(_)) => return Err(BridgeError::SessionEnded),
        }
        reply_rx.recv().unwrap_or(Err(BridgeError::SessionEnded))
    }
}

/// State owned by the session thread.
pub struct Owner {
    pub ide: Ide,
    generation: String,
    sink: Option<EventSink>,
    /// Revision of each open document as last reported to the frontend,
    /// to notice backend-originated changes after [`Ide::poll`].
    pub(crate) known: HashMap<DocumentId, u64>,
    /// Path of each open document as last reported, to notice the core
    /// moving (rename) or closing (delete) it (`files`).
    pub(crate) paths: HashMap<DocumentId, std::path::PathBuf>,
    /// Explorer tree version last reported (`explorerChanged`).
    pub(crate) tree_seen: u64,
    /// Digest of the generated command contract, for `hello`.
    contract_digest: Option<String>,
    /// Local history and resource transaction versions last reported
    /// (`historyChanged`).
    pub(crate) history_seen: (u64, u64),
    /// The version control version last reported.
    pub(crate) vcs_seen: u64,
    /// The toolchain snapshot version last reported.
    pub(crate) toolchains_seen: u64,
    pub(crate) managed_seen: u64,
    pub(crate) vcs_ops_seen: u64,
    /// Workspace epoch and roots generation last reported.
    pub(crate) roots_seen: (u64, u64),
    /// Search and quick-open state last reported (`searchChanged`).
    pub(crate) search_seen: u64,
    /// Chat, previews, inline suggestions and the agent (`aiChanged`).
    pub(crate) ai: ide_core::ai_session::AiSession,
    pub(crate) ai_seen: u64,
    /// The document automatic inline suggestions follow.
    pub(crate) inline_doc: Option<DocumentId>,
    /// Disk state of each open document as last reported (`diskChanged`).
    pub(crate) disk_seen: HashMap<DocumentId, Option<crate::disk::WireDiskState>>,
    /// Last language status announced per open document.
    pub(crate) language_seen: HashMap<DocumentId, crate::languages::WireLanguageStatus>,
    quit: bool,
    shut_down: bool,
    notices: Vec<String>,
    initial_file: Option<String>,
    /// Opens running in the background, answered from [`Owner::pump`].
    pub(crate) pending_opens: Vec<PendingOpen>,
    /// Events of the current turn, coalesced and sent by
    /// [`Owner::flush_events`].
    outbox: Vec<Event>,
    /// Open views (answered opens not yet closed) per document.
    pub(crate) views: HashMap<DocumentId, usize>,
    pub(crate) config: ConfigPaths,
    /// Layout and recent folders (`workbench.toml`).
    pub(crate) workbench: WorkbenchState,
    /// What the frontend was last told about diagnostics (see
    /// [`Owner::diagnostics_fingerprint`]).
    diagnostics_seen: u64,
    /// The same for completion, hover and signature help.
    semantic_seen: u64,
    /// Documents with a popup at the last `semanticChanged`.
    semantic_docs: Vec<DocumentId>,
    /// Location list and pending review (`navigation`).
    pub(crate) nav: crate::navigation::NavState,
}

impl std::fmt::Debug for Owner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Owner")
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    /// Wire protocol version; a client refuses a version it does not know.
    pub protocol: u32,
    /// Optional features this session host offers (see [`CAPABILITIES`]).
    #[cfg_attr(feature = "ts", ts(type = "string[]"))]
    pub capabilities: &'static [&'static str],
    pub generation: String,
    /// File given on the command line, relative to the workspace.
    pub initial_file: Option<String>,
    pub workspace: Option<WorkspaceInfo>,
    pub notices: Vec<String>,
    /// Digest of the generated command contract the host was built with;
    /// a page built from another contract refuses to run (version skew).
    /// `None` when the transport does not know it.
    pub contract: Option<String>,
    /// Capability contracts this build knows, with their versions.
    pub contracts: Vec<WireContract>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireContract {
    pub id: String,
    pub version: u32,
    /// Why it is not available in this build, if it is not.
    pub unsupported: Option<String>,
}

/// Version of the frontend <-> session host protocol. Bump on any
/// incompatible change to commands, replies or events.
pub const PROTOCOL_VERSION: u32 = 1;

/// Features a client may rely on only if listed in `hello`. Every transport
/// (Tauri IPC today, a local or remote socket later) reports the same list,
/// because it comes from the shared session host, not from the transport.
pub const CAPABILITIES: &[&str] = &[
    "documents",
    "syntaxSpans",
    "transactionProbe",
    "contentDigest",
    "saveAs",
    "reload",
    "switchWorkspace",
    "recovery",
    "permissions",
    "commands",
    "workbenchState",
    "find",
    "diagnostics",
    "semantics",
    "navigation",
    "compare",
    "appearance",
    "decorations",
    "breakpoints",
    "explorer",
    "fileOps",
    "localHistory",
    "markdownPreview",
    "versionControl",
    "versionControlDiff",
    "versionControlOperations",
    "versionControlHistory",
    "versionControlMerge",
    "toolchains",
    "managedToolchains",
    "developmentEnvironment",
    "fileTransactions",
    "quickOpen",
    "workspaceSymbols",
    "searchFiles",
    "externalChanges",
    "languageStatus",
    "tasks",
    "terminal",
    "debugger",
    "ai",
    "extensions",
    "workspaceRoots",
];

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceInfo {
    pub name: String,
    pub trusted: bool,
    /// Whether the folder's content may be sent to external services.
    pub sharing: bool,
    /// Every folder of the workspace, in order; `trusted` and `sharing`
    /// above are the first one's.
    pub roots: Vec<crate::roots::RootInfo>,
    /// File name of the saved workspace file it was opened from or saved
    /// to.
    pub definition: Option<String>,
    /// Folders are being added or a workspace file is loading.
    pub pending: bool,
}

impl Owner {
    fn run(&mut self, rx: mpsc::Receiver<Message>) {
        loop {
            let now = Instant::now();
            let next = match (self.ide.next_wakeup(), self.ai.next_deadline(now)) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            let timeout = next.map_or(Duration::from_secs(3600), |t| {
                t.saturating_duration_since(now)
            });
            let turn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                match rx.recv_timeout(timeout) {
                    Ok(Message::Job(job)) => job(self),
                    Ok(Message::Wake) | Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return false,
                }
                self.pump();
                true
            }));
            match turn {
                Ok(true) => {}
                Ok(false) => break,
                Err(_) => {
                    // An internal error: the session's state can no longer
                    // be trusted, so it is not used again. Say so (the page
                    // would otherwise only see requests fail) and stop.
                    // Unsaved changes stay in the recovery store, which a
                    // stopping session never removes.
                    self.stop_after_panic();
                    return;
                }
            }
            self.flush_events();
            if self.quit {
                break;
            }
        }
        self.shutdown_now();
    }

    /// The owner thread is about to end after a panic: tell the frontend
    /// and stop child processes. The session is not polled again; a panic
    /// while stopping is contained, and dropping the session afterwards
    /// still kills its process trees.
    fn stop_after_panic(&mut self) {
        eprintln!("sorite: session owner stopped after an internal error");
        self.outbox.clear();
        let _ = self.emit(Event::Notice {
            level: NoticeLevel::Error,
            text: SESSION_FAILED_NOTICE.into(),
        });
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.flush_events()));
        self.shut_down = true;
        self.quit = true;
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.ide.shutdown()));
    }

    /// Poll the core and forward what the frontend needs.
    pub(crate) fn pump(&mut self) {
        let events = self.ide.poll(Instant::now());
        // Diagnostics arrive with `Changed`; compare only then.
        if events.contains(&IdeEvent::Changed) {
            let fingerprint = self.diagnostics_fingerprint();
            if fingerprint != self.diagnostics_seen {
                self.diagnostics_seen = fingerprint;
                self.emit(Event::DiagnosticsChanged);
            }
        }
        // Popups change after any job (typing, closing) or answer.
        let fingerprint = self.semantic_fingerprint();
        if fingerprint != self.semantic_seen {
            self.semantic_seen = fingerprint;
            self.emit_semantic_changed();
        }
        self.handle_ide_events(events);
        self.report_invalidations();
        self.check_locations();
        for notice in self.ide.take_notices() {
            self.emit_notice(&notice);
        }
        self.finish_opens();
        self.report_root_changes();
        self.report_file_changes();
        self.report_history_changes();
        self.report_vcs_changes();
        self.report_vcs_diff_changes();
        self.report_vcs_operation_changes();
        self.report_vcs_history_changes();
        self.report_vcs_merge_changes();
        self.report_toolchains_changes();
        self.report_managed_changes();
        self.report_search_changes();
        self.report_disk_changes();
        self.report_language_changes();
        self.report_ai_changes();
        self.report_backend_changes();
    }

    /// Forward what the core said changed (ADR 0052) as the page's
    /// events. `Resync` means more changed than the core's set holds: every
    /// converted area is announced.
    pub(crate) fn report_invalidations(&mut self) {
        for value in self.ide.take_invalidations() {
            match value {
                Invalidation::Tasks => {
                    self.emit(Event::TasksChanged);
                }
                Invalidation::Terminals => {
                    self.emit(Event::TerminalsChanged);
                }
                Invalidation::Terminal { id } => {
                    self.emit(Event::TerminalChanged { id: id.to_string() });
                }
                Invalidation::Debug => {
                    self.emit(Event::DebugChanged);
                }
                Invalidation::Resync { .. } => {
                    self.emit(Event::TasksChanged);
                    self.emit(Event::DebugChanged);
                    self.emit(Event::TerminalsChanged);
                    for (id, _) in self.ide.terminals() {
                        self.emit(Event::TerminalChanged {
                            id: id.0.to_string(),
                        });
                    }
                }
                _ => {}
            }
        }
    }

    /// Tell the frontend about documents whose revision moved without a
    /// sync request (reload, background completions).
    pub(crate) fn report_backend_changes(&mut self) {
        let mut changed = Vec::new();
        for (id, known) in &mut self.known {
            if let Some(doc) = self.ide.document(*id) {
                let revision = doc.revision().0;
                if revision != *known {
                    *known = revision;
                    changed.push((id.as_u64(), revision));
                }
            }
        }
        for (doc, revision) in changed {
            let _ = self.emit(Event::DocumentChanged {
                doc: doc.to_string(),
                revision: revision.to_string(),
            });
        }
    }

    fn emit_semantic_changed(&mut self) {
        let docs = [
            self.ide.completion().map(|c| c.doc),
            self.ide.hover().map(|h| h.doc),
            self.ide.signature_help().map(|s| s.doc),
            self.ide.code_actions_document(),
            self.ide.outline_document(),
            self.ide.occurrences_document(),
            self.ide.folds_document(),
            self.ide.hints_document(),
            self.ide.tokens_document(),
            self.ide.lenses_document(),
        ];
        let mut current = Vec::new();
        for id in docs.into_iter().flatten() {
            if !current.contains(&id) {
                current.push(id);
            }
        }
        // A popup that closed belongs to a document the frontend heard
        // about before: tell it too.
        let mut sent = std::mem::replace(&mut self.semantic_docs, current.clone());
        for id in current {
            if !sent.contains(&id) {
                sent.push(id);
            }
        }
        for id in sent {
            let _ = self.emit(Event::SemanticChanged {
                doc: id.as_u64().to_string(),
            });
        }
    }

    pub(crate) fn emit_notice(&mut self, notice: &Notice) {
        let (level, text) = match notice {
            Notice::Info(t) => (NoticeLevel::Info, t),
            Notice::Warning(t) => (NoticeLevel::Warning, t),
            Notice::Error(t) => (NoticeLevel::Error, t),
        };
        let _ = self.emit(Event::Notice {
            level,
            text: text.clone(),
        });
    }

    /// Queue an event for the frontend; it is sent, coalesced with the
    /// turn's other events, when the current job and poll finish. Returns
    /// whether a frontend is subscribed (without one, events are dropped).
    pub fn emit(&mut self, event: Event) -> bool {
        if self.sink.is_none() {
            return false;
        }
        match &event {
            // One `changed` per turn says everything.
            Event::Changed if self.outbox.contains(&Event::Changed) => {}
            Event::DiagnosticsChanged if self.outbox.contains(&Event::DiagnosticsChanged) => {}
            Event::LocationsChanged
            | Event::ReviewRequested
            | Event::AppearanceChanged
            | Event::ExplorerChanged
            | Event::HistoryChanged
            | Event::VcsChanged
            | Event::ToolchainsChanged
            | Event::ManagedToolchainsChanged
            | Event::SearchChanged
            | Event::LanguageChanged { .. }
            | Event::TasksChanged
            | Event::TerminalsChanged
            | Event::DebugChanged
            | Event::AiChanged
            | Event::TerminalChanged { .. }
            | Event::BreakpointsChanged { .. }
                if self.outbox.contains(&event) => {}
            Event::SemanticChanged { .. } if self.outbox.contains(&event) => {}
            // Only the latest revision of a document matters: the frontend
            // pulls every change since its own revision anyway.
            Event::DocumentChanged { doc, .. } => {
                self.outbox
                    .retain(|e| !matches!(e, Event::DocumentChanged { doc: d, .. } if d == doc));
                self.outbox.push(event);
            }
            _ => self.outbox.push(event),
        }
        true
    }

    /// Send the turn's events in order, at most [`MAX_EVENTS_PER_TURN`].
    /// Overload drops notices first (replaced by one summary notice), never
    /// save results or document changes.
    pub fn flush_events(&mut self) {
        let Some(sink) = &self.sink else {
            self.outbox.clear();
            return;
        };
        let events = std::mem::take(&mut self.outbox);
        let essential = events
            .iter()
            .filter(|e| !matches!(e, Event::Notice { .. }))
            .count();
        let mut notice_room = MAX_EVENTS_PER_TURN.saturating_sub(essential + 1);
        let mut dropped = 0usize;
        for event in events {
            if matches!(event, Event::Notice { .. }) {
                if notice_room == 0 {
                    dropped += 1;
                    continue;
                }
                notice_room -= 1;
            }
            sink(event);
        }
        if dropped > 0 {
            sink(Event::Notice {
                level: NoticeLevel::Warning,
                text: format!("{dropped} further messages were not shown (too many at once)."),
            });
        }
    }

    /// Cancel the client request `request` if it is still running. Returns
    /// whether one was found. Its caller gets [`BridgeError::Cancelled`].
    pub fn cancel_request(&mut self, request: &str) -> bool {
        let mut found = false;
        for open in &mut self.pending_opens {
            if open.request.as_deref() == Some(request)
                && let Some(reply) = open.reply.take()
            {
                reply(Err(BridgeError::Cancelled));
                found = true;
            }
        }
        found
    }

    pub fn set_sink(&mut self, sink: EventSink) {
        self.sink = Some(sink);
    }

    pub fn request_quit(&mut self) {
        self.quit = true;
    }

    /// Shut the core down now (process exit follows). Idempotent.
    pub fn shutdown_now(&mut self) {
        if !self.shut_down {
            self.shut_down = true;
            self.ide.shutdown();
        }
        self.quit = true;
    }

    /// Open a folder, or a file's project folder and remember the file
    /// for the frontend to open (as the egui app does).
    fn open_path(&mut self, path: &Path) {
        // A saved workspace opens in the background; `workspaceChanged`
        // follows (or a notice if it is damaged).
        if path.is_file()
            && path
                .to_str()
                .is_some_and(|p| p.ends_with(ide_core::workspace::DEFINITION_SUFFIX))
        {
            if let Err(err) = self.ide.open_workspace_definition(path) {
                self.notices
                    .push(format!("could not open {}: {err}", path.display()));
            }
            return;
        }
        let (folder, file) = if path.is_file() {
            (self.ide.project_root_for(path), Some(path.to_path_buf()))
        } else {
            (path.to_path_buf(), None)
        };
        if let Err(err) = self.ide.open_workspace(&folder) {
            self.notices
                .push(format!("could not open {}: {err}", folder.display()));
            return;
        }
        if let Some(root) = self.workspace_root() {
            self.remember_folder(&root);
        }
        if let (Some(file), Some(ws)) = (file, self.ide.workspace())
            && let Ok(canonical) = ide_core::workspace::canonicalize(&file)
            && let Ok(relative) = canonical.strip_prefix(ws.root())
        {
            let relative = slash_path(relative);
            // Read and parse it while the WebView starts (H07).
            if let Ok(ide_core::OpenRequest::Started) = self.ide.open_file_async(&canonical) {
                self.pending_opens.push(PendingOpen {
                    path: canonical.clone(),
                    relative: relative.clone(),
                    request: None,
                    reply: None,
                    prefetch: true,
                });
            }
            self.initial_file = Some(relative);
        }
    }

    pub(crate) fn workspace_info(&self) -> Option<WorkspaceInfo> {
        self.ide.workspace().map(|w| WorkspaceInfo {
            name: w.name().to_owned(),
            trusted: w.trust().is_trusted(),
            sharing: self
                .ide
                .workspace_permission(Permission::ExternalSharing)
                .is_some_and(|r| r.is_granted()),
            roots: self.root_infos(),
            definition: self
                .ide
                .workspace_definition()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned()),
            pending: self.ide.roots_pending(),
        })
    }

    /// Open another folder. With unsaved documents nothing happens and
    /// their paths come back, unless `force` (the user chose to discard
    /// them). Every document of the old folder closes; opens still
    /// reading answer `cancelled`; the frontend gets `workspaceChanged`.
    pub fn switch_workspace(
        &mut self,
        folder: &Path,
        force: bool,
    ) -> Result<WorkspaceSwitch, BridgeError> {
        let unsaved = self.ide.unsaved_paths();
        if !unsaved.is_empty() && !force {
            return Ok(WorkspaceSwitch::Unsaved {
                paths: unsaved.iter().map(|p| self.relative_of(p)).collect(),
            });
        }
        // Check the folder before discarding anything for it.
        std::fs::read_dir(folder)
            .map_err(|e| BridgeError::NotFound(format!("{}: {e}", folder.display())))?;
        if force {
            let dirty: Vec<DocumentId> = self
                .ide
                .documents()
                .filter(|d| d.is_dirty())
                .map(|d| d.id)
                .collect();
            for id in dirty {
                let _ = self.ide.close_document(id, true);
            }
        }
        self.ide
            .open_workspace(folder)
            .map_err(|e| BridgeError::Refused(e.to_string()))?;
        self.reset_workspace_state();
        self.roots_seen = (self.ide.workspace_epoch(), self.ide.roots_generation());
        let workspace = self.workspace_info().expect("just opened");
        if let Some(root) = self.workspace_root() {
            self.remember_folder(&root);
        }
        self.emit(Event::WorkspaceChanged {
            workspace: workspace.clone(),
        });
        Ok(WorkspaceSwitch::Opened { workspace })
    }

    /// Forget everything of the previous workspace (the core closed its
    /// documents): opens still reading answer `cancelled`, and the page
    /// re-reads everything on `workspaceChanged`.
    pub(crate) fn reset_workspace_state(&mut self) {
        for open in self.pending_opens.drain(..) {
            if let Some(reply) = open.reply {
                reply(Err(BridgeError::Cancelled));
            }
        }
        self.views.clear();
        self.known.clear();
        self.paths.clear();
        self.disk_seen.clear();
        self.language_seen.clear();
        self.tree_seen = self.tree_version();
        self.search_seen = self.search_fingerprint();
        // The page reads everything again after `workspaceChanged`.
        let _ = self.ide.take_invalidations();
        self.initial_file = None;
    }

    /// The open folder's root, for a confirmation the host shows.
    pub fn workspace_root(&self) -> Option<PathBuf> {
        self.ide.workspace().map(|w| w.root().to_path_buf())
    }

    /// Change a permission of the open folder. The caller (the app host)
    /// must have confirmed a grant with the user natively, for exactly
    /// `root`; if another folder is open by now nothing changes. A
    /// revocation needs no confirmation. Emits `permissionsChanged`.
    pub fn set_workspace_permission(
        &mut self,
        permission: WorkspacePermission,
        granted: bool,
        root: &Path,
    ) -> Result<WorkspaceInfo, BridgeError> {
        if self.workspace_root().as_deref() != Some(root) {
            return Err(BridgeError::Refused(
                "another folder was opened meanwhile".into(),
            ));
        }
        if let Some(reason) = self.ide.trust_unavailable_reason() {
            return Err(BridgeError::Refused(reason.to_owned()));
        }
        let result = match permission {
            WorkspacePermission::Trust => self.ide.set_workspace_trust(granted),
            WorkspacePermission::Sharing => self.ide.set_workspace_sharing(granted),
        };
        // A failed revocation still applies for this session; report both.
        let workspace = self.workspace_info().ok_or(BridgeError::NoWorkspace)?;
        self.emit(Event::PermissionsChanged {
            workspace: workspace.clone(),
        });
        result.map_err(BridgeError::Refused)?;
        Ok(workspace)
    }

    /// A document path as the frontend names it: relative to the workspace,
    /// or the file name for a buffer outside it; `/` on every platform.
    pub fn relative_of(&self, path: &Path) -> String {
        self.wire_path_of(path)
    }

    /// Resolve a workspace-relative path for a file that does not exist
    /// yet (Save As): its folder must exist inside the workspace.
    pub fn resolve_new(&self, relative: &str) -> Result<PathBuf, BridgeError> {
        if relative.is_empty() {
            return Err(BridgeError::invalid("path length"));
        }
        let (root, path) = self.split_wire(relative)?;
        let name = path
            .file_name()
            .ok_or_else(|| BridgeError::invalid("no file name"))?;
        let parent = root.root().join(path.parent().unwrap_or(Path::new("")));
        let parent = ide_core::workspace::canonicalize(&parent)
            .map_err(|e| BridgeError::NotFound(e.to_string()))?;
        if !parent.starts_with(root.root()) {
            return Err(BridgeError::invalid("path resolves outside the workspace"));
        }
        Ok(parent.join(name))
    }

    pub fn hello(&mut self) -> Hello {
        Hello {
            protocol: PROTOCOL_VERSION,
            capabilities: CAPABILITIES,
            initial_file: self.initial_file.clone(),
            generation: self.generation.clone(),
            workspace: self.workspace_info(),
            notices: std::mem::take(&mut self.notices),
            contract: self.contract_digest.clone(),
            contracts: ide_core::extensions::contracts::CONTRACTS
                .iter()
                .map(|c| WireContract {
                    id: c.id.to_owned(),
                    version: c.version,
                    unsupported: match c.status {
                        ide_core::extensions::contracts::ContractStatus::Implemented => None,
                        ide_core::extensions::contracts::ContractStatus::Unsupported(why) => {
                            Some(why.to_owned())
                        }
                    },
                })
                .collect(),
        }
    }

    /// Files directly in the workspace root (feasibility scope: no tree).
    pub fn list_files(&self) -> Result<Vec<String>, BridgeError> {
        let workspace = self.ide.workspace().ok_or(BridgeError::NoWorkspace)?;
        let tree = &workspace.tree;
        let root = tree.node(tree.root());
        let mut files: Vec<String> = root
            .children
            .iter()
            .flatten()
            .map(|id| tree.node(*id))
            .filter(|n| n.kind == ide_core::workspace::NodeKind::File && !n.is_symlink)
            .map(|n| n.name.clone())
            .collect();
        files.sort();
        Ok(files)
    }

    /// Resolve a workspace-relative path from the frontend. Absolute paths,
    /// `..`, and anything that resolves outside the workspace are refused.
    pub fn resolve_relative(&self, relative: &str) -> Result<PathBuf, BridgeError> {
        if relative.is_empty() {
            return Err(BridgeError::invalid("path length"));
        }
        let (root, path) = self.split_wire(relative)?;
        let canonical = ide_core::workspace::canonicalize(&root.root().join(path))
            .map_err(|e| BridgeError::NotFound(e.to_string()))?;
        if !canonical.starts_with(root.root()) {
            return Err(BridgeError::invalid("path resolves outside the workspace"));
        }
        Ok(canonical)
    }
}

/// A permission of the open folder the frontend may ask to change.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorkspacePermission {
    /// Run the folder's code (language servers, tasks, debuggers).
    Trust,
    /// Send the folder's content to external services (AI providers).
    Sharing,
}

/// Answer to a workspace switch.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WorkspaceSwitch {
    /// Nothing changed: these documents have unsaved changes. Ask the
    /// user, then switch again with `force` (or save first).
    Unsaved {
        paths: Vec<String>,
    },
    /// The user closed the folder chooser.
    Cancelled,
    Opened {
        workspace: WorkspaceInfo,
    },
}

/// A random 64-bit session generation as hex.
fn new_generation() -> String {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        // Fall back to time; uniqueness per process start is what matters.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        bytes = (nanos as u64 ^ u64::from(std::process::id())).to_le_bytes();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A relative path with `/` separators, as the frontend names files on
/// every platform.
pub(crate) fn slash_path(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
