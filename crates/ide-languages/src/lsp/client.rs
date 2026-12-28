//! A single language-server process and its JSON-RPC transport.
//!
//! Threading model: one writer thread (owns stdin), one reader thread (owns
//! stdout), one stderr drain thread. Nothing here blocks the caller: requests
//! return immediately and responses arrive as [`TransportEvent`]s through
//! the sink supplied at spawn time. Server-to-client requests that the IDE
//! does not implement are answered by the reader thread so the server never
//! waits on us.

use std::collections::HashMap;
use std::io::BufReader;
use std::path::Path;
use std::process::ChildStdin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use ide_process::framing::{
    FrameLimits, encode_frame, read_frame_body, read_frame_header, write_frame,
};
use lsp_server::{ErrorCode, Message, Notification, Request, RequestId, Response, ResponseError};
use lsp_types::PublishDiagnosticsParams;
use serde_json::Value;

use ide_process::{EnvPolicy, Input, OutputMode, Owner, ProcessHandle, ProcessSpec, Supervisor};

use super::ServerConfig;
use super::inbox::{Inbox, Refused, Terminal, message_cost};
use super::semantic::{SemanticOp, SemanticResponse, decode};

const STDERR_TAIL_LINES: usize = 40;

/// Resource limits of one language-server connection. Defaults are
/// generous for real servers; tests use tiny values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportLimits {
    pub frame: FrameLimits,
    /// Messages waiting to be written to the server.
    pub max_outbound_messages: usize,
    /// Bytes waiting to be written to the server.
    pub max_outbound_bytes: usize,
    /// Requests sent and not yet answered.
    pub max_pending_requests: usize,
    /// Events read from the server and not yet consumed by the UI. When
    /// full, reading pauses (back-pressure on this server only).
    pub max_queued_events: usize,
    /// Memory for inbound messages of this connection (queued and being
    /// read), estimated with [`super::inbox::message_cost`]. Must exceed the
    /// cost of the largest allowed frame.
    pub max_inbound_bytes: usize,
}

impl Default for TransportLimits {
    fn default() -> Self {
        Self {
            frame: FrameLimits::default(),
            max_outbound_messages: 1024,
            max_outbound_bytes: 64 * 1024 * 1024,
            max_pending_requests: 64,
            max_queued_events: 1024,
            max_inbound_bytes: 128 * 1024 * 1024,
        }
    }
}
/// How long the reader waits for the exit status after end of stream.
const EXIT_STATUS_WAIT: Duration = Duration::from_millis(500);

/// Why a request was sent, so its response can be routed without callbacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingKind {
    Initialize,
    Shutdown,
    /// A semantic request issued by the UI; `tag` correlates the answer.
    Semantic {
        tag: u64,
        op: SemanticOp,
    },
    /// `workspace/executeCommand` issued by the host (for example to have
    /// a language server start a debug adapter); `tag` correlates the
    /// answer.
    Command {
        tag: u64,
    },
    /// `textDocument/diagnostic` sent by the manager itself for a server
    /// that reports diagnostics only when asked (P4-022); `tag` finds the
    /// document and version it asked for.
    PullDiagnostics {
        tag: u64,
    },
    /// Loading Sorite's extension into the server, or asking its versions
    /// (sent by the manager itself).
    Extension(super::extension::Step),
    /// The builds of a document ([`super::DocumentContexts`]), asked by the
    /// manager itself; `tag` finds the document.
    Contexts {
        tag: u64,
    },
}

/// A message from the server. Payloads the UI applies are decoded into
/// typed values on the reader thread, so the UI thread only applies them.
/// How the connection ends is reported separately ([`Terminal`]).
#[derive(Debug)]
pub enum TransportEvent {
    /// Answer to a lifecycle request (`initialize`, `shutdown`).
    Response {
        id: RequestId,
        kind: PendingKind,
        result: Result<Value, ResponseError>,
    },
    /// The server sent an edit (`workspace/applyEdit`); it was answered
    /// `applied: false` and is passed on for the host to review or drop.
    ApplyEdit(lsp_types::ApplyWorkspaceEditParams),
    /// Answer to a semantic request, already decoded.
    Semantic {
        tag: u64,
        op: SemanticOp,
        result: Result<SemanticResponse, String>,
    },
    /// `textDocument/publishDiagnostics`, already decoded.
    Diagnostics(PublishDiagnosticsParams),
    Notification(Notification),
    /// The server asked the client to refresh results of one kind
    /// (`workspace/*/refresh`); it has already been answered.
    Refresh(RefreshKind),
}

/// What a server's `workspace/*/refresh` request asks to fetch again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefreshKind {
    SemanticTokens,
    InlayHints,
    CodeLenses,
    /// Pulled diagnostics (`workspace/diagnostic/refresh`).
    Diagnostics,
}

impl RefreshKind {
    /// The kind a server request method asks to refresh.
    pub fn of_method(method: &str) -> Option<RefreshKind> {
        match method {
            "workspace/semanticTokens/refresh" => Some(RefreshKind::SemanticTokens),
            "workspace/inlayHint/refresh" => Some(RefreshKind::InlayHints),
            "workspace/codeLens/refresh" => Some(RefreshKind::CodeLenses),
            "workspace/diagnostic/refresh" => Some(RefreshKind::Diagnostics),
            _ => None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("language server `{command}` was not found on PATH")]
    NotFound { command: String },
    #[error("failed to start language server `{command}`: {source}")]
    Spawn {
        command: String,
        source: std::io::Error,
    },
    #[error("could not start language server `{command}` safely: {message}")]
    Containment { command: String, message: String },
    #[error("language server connection is closed")]
    Disconnected,
    /// A queue limit was reached; the message was not sent.
    #[error("language server is not keeping up ({0})")]
    Overloaded(&'static str),
}

/// Bounded queue of encoded frames for the writer thread.
#[derive(Debug, Clone)]
struct Outbound {
    tx: Sender<Vec<u8>>,
    bytes: Arc<AtomicUsize>,
    max_bytes: usize,
    /// Set once a message was refused: ordered document sync is lost.
    lost: Arc<AtomicBool>,
}

/// A message as JSON-RPC 2.0 requires it, with `"jsonrpc": "2.0"`.
/// `lsp_server::Message` adds that member only in its own writer, and
/// strict servers (such as csharp-ls) refuse messages without it.
pub(crate) fn to_json_rpc(message: &Message) -> Option<Vec<u8>> {
    let mut value = serde_json::to_value(message).ok()?;
    value
        .as_object_mut()?
        .insert("jsonrpc".into(), serde_json::Value::from("2.0"));
    serde_json::to_vec(&value).ok()
}

impl Outbound {
    fn send(&self, message: &Message) -> Result<(), ClientError> {
        let body = to_json_rpc(message).ok_or(ClientError::Disconnected)?;
        let frame = encode_frame(&body);
        let len = frame.len();
        let before = self.bytes.fetch_add(len, Ordering::SeqCst);
        if before + len > self.max_bytes {
            self.bytes.fetch_sub(len, Ordering::SeqCst);
            self.lost.store(true, Ordering::SeqCst);
            return Err(ClientError::Overloaded("outbound bytes"));
        }
        match self.tx.try_send(frame) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.bytes.fetch_sub(len, Ordering::SeqCst);
                self.lost.store(true, Ordering::SeqCst);
                Err(ClientError::Overloaded("outbound messages"))
            }
            Err(TrySendError::Disconnected(_)) => {
                self.bytes.fetch_sub(len, Ordering::SeqCst);
                Err(ClientError::Disconnected)
            }
        }
    }
}

type Pending = Arc<Mutex<HashMap<RequestId, (PendingKind, Instant)>>>;

enum SlotState {
    Starting { killed: bool },
    Running(ProcessHandle),
    Failed,
}

/// The server process, which appears once the connection thread started it.
struct ProcessSlot {
    state: Mutex<SlotState>,
    changed: Condvar,
}

impl Default for ProcessSlot {
    fn default() -> Self {
        Self {
            state: Mutex::new(SlotState::Starting { killed: false }),
            changed: Condvar::new(),
        }
    }
}

impl ProcessSlot {
    /// Store the outcome of starting. Returns `false` (after killing the
    /// new process) if the client was killed while it started.
    fn set(&self, new: SlotState) -> bool {
        let mut state = lock(&self.state);
        let killed = matches!(*state, SlotState::Starting { killed: true });
        if killed && let SlotState::Running(handle) = &new {
            handle.kill();
        }
        *state = new;
        self.changed.notify_all();
        !killed
    }

    fn with<T>(&self, f: impl FnOnce(&ProcessHandle) -> T) -> Option<T> {
        match &*lock(&self.state) {
            SlotState::Running(handle) => Some(f(handle)),
            _ => None,
        }
    }

    fn is_done(&self) -> bool {
        matches!(
            *lock(&self.state),
            SlotState::Failed | SlotState::Starting { killed: true }
        )
    }

    fn kill(&self) {
        let mut state = lock(&self.state);
        match &mut *state {
            SlotState::Starting { killed } => *killed = true,
            SlotState::Running(handle) => handle.kill(),
            SlotState::Failed => {}
        }
    }

    fn wait_timeout(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = lock(&self.state);
        while matches!(*state, SlotState::Starting { .. }) {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            state = self
                .changed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        let watcher = match &*state {
            SlotState::Running(handle) => handle.watcher(),
            _ => return true,
        };
        drop(state);
        watcher
            .wait_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_some()
    }
}

pub struct LspClient {
    process: Arc<ProcessSlot>,
    outgoing: Outbound,
    next_id: i32,
    pending: Pending,
    limits: TransportLimits,
}

impl std::fmt::Debug for LspClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LspClient")
            .field("pid", &self.pid())
            .finish()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // A panic in a transport thread must not cascade into the UI.
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl LspClient {
    /// Start the server process in `root` under `supervisor`, which owns
    /// its process tree. `generation` identifies this start. `sink`
    /// receives every transport event; it is called from a background
    /// thread; it may block (back-pressure) and returns `false` when no
    /// one listens any more. The caller must have checked workspace trust.
    pub fn spawn(
        config: &ServerConfig,
        root: &Path,
        target: &ide_process::ExecutionTarget,
        supervisor: &Supervisor,
        generation: u64,
        limits: TransportLimits,
        inbox: Arc<Inbox>,
    ) -> Result<Self, ClientError> {
        let command = config.command.display().to_string();
        let mut spec = ProcessSpec::new(
            &config.command,
            root,
            Owner {
                workspace: root.to_path_buf(),
                provider: config.id.clone(),
                operation: generation,
            },
        )
        .args(&config.args);
        spec.target = target.clone();
        spec.env_policy = EnvPolicy::Minimal;
        spec.inherit_prefixes = config.inherit_env.clone();
        spec.env = config
            .env
            .iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        spec.stdin = Input::Piped;
        spec.stdout = OutputMode::Piped;
        spec.stderr_lines = STDERR_TAIL_LINES;

        let (tx, outgoing_rx) = bounded::<Vec<u8>>(limits.max_outbound_messages.max(1));
        let outgoing = Outbound {
            tx,
            bytes: Arc::default(),
            max_bytes: limits.max_outbound_bytes,
            lost: Arc::default(),
        };
        let pending: Pending = Arc::default();
        let process = Arc::new(ProcessSlot::default());

        // Starting a process can be slow (antivirus scanners, network
        // file systems), so it happens on the connection thread, which then
        // becomes the writer. Messages sent meanwhile wait in the bounded
        // outbound queue.
        let name = config.id.clone();
        let reader_pending = Arc::clone(&pending);
        let reply = outgoing.clone();
        let bytes = Arc::clone(&outgoing.bytes);
        let slot = Arc::clone(&process);
        let supervisor = supervisor.clone();
        let reader_name = name.clone();
        let settings = config.settings.clone();
        thread::Builder::new()
            .name(format!("lsp-write-{name}"))
            .spawn(move || {
                // The process ending is reported out of band too, so it is
                // seen even while the reader waits for queue room.
                let exit_watch: Arc<std::sync::OnceLock<ide_process::ExitWatcher>> = Arc::default();
                let on_exit: Arc<dyn Fn() + Send + Sync> = {
                    let inbox = Arc::clone(&inbox);
                    let exit_watch = Arc::clone(&exit_watch);
                    Arc::new(move || {
                        let status = exit_watch
                            .get()
                            .and_then(|w| w.wait_timeout(Duration::ZERO))
                            .map(|r| r.status);
                        inbox.set_terminal(Terminal::Closed {
                            status,
                            error: None,
                        });
                    })
                };
                let mut handle = match supervisor.spawn(spec, Some(on_exit)) {
                    Ok(handle) => handle,
                    Err(err) => {
                        let error = match err {
                            ide_process::SpawnError::NotFound { .. } => {
                                ClientError::NotFound { command }
                            }
                            ide_process::SpawnError::Spawn { source, .. } => {
                                ClientError::Spawn { command, source }
                            }
                            other => ClientError::Containment {
                                command,
                                message: other.to_string(),
                            },
                        };
                        slot.set(SlotState::Failed);
                        inbox.set_terminal(Terminal::StartFailed {
                            message: error.to_string(),
                        });
                        return;
                    }
                };
                let stdin = handle.take_stdin().expect("stdin is piped");
                let stdout = handle.take_stdout().expect("stdout is piped");
                let watcher = handle.watcher();
                let _ = exit_watch.set(handle.watcher());
                if !slot.set(SlotState::Running(handle)) {
                    return; // killed while starting; the handle was killed
                }
                let reader_inbox = Arc::clone(&inbox);
                let reader = thread::Builder::new()
                    .name(format!("lsp-read-{reader_name}"))
                    .spawn(move || {
                        let mut reader = BufReader::new(stdout);
                        let error = read_loop(
                            &mut reader,
                            &limits.frame,
                            &reader_pending,
                            &reply,
                            &reader_inbox,
                            settings.as_ref(),
                        );
                        if let Some(error) = &error {
                            log::warn!("closing language server connection: {error}");
                        }
                        if reader_inbox.is_cancelled() {
                            return; // the manager already retired this connection
                        }
                        // Off the UI thread: wait briefly for the exit status.
                        let status = watcher.wait_timeout(EXIT_STATUS_WAIT).map(|r| r.status);
                        reader_inbox.set_terminal(Terminal::Closed { status, error });
                    });
                if let Err(err) = reader {
                    log::error!("could not start the language server reader: {err}");
                    slot.kill();
                    inbox.set_terminal(Terminal::Closed {
                        status: None,
                        error: Some(format!("could not start the reader: {err}")),
                    });
                    return;
                }
                write_loop(stdin, &outgoing_rx, &bytes);
            })
            .map_err(|source| ClientError::Spawn {
                command: config.command.display().to_string(),
                source,
            })?;

        Ok(Self {
            process,
            outgoing,
            next_id: 0,
            pending,
            limits,
        })
    }

    /// The server's process id, once it has started.
    pub fn pid(&self) -> Option<u32> {
        self.process.with(|h| h.pid())
    }

    /// Requests sent and not yet answered. A service with outstanding
    /// requests holds a lease and is not evicted as idle.
    pub fn pending_count(&self) -> usize {
        lock(&self.pending).len()
    }

    /// Send a request; its response arrives as [`TransportEvent::Response`].
    pub fn request(
        &mut self,
        method: &str,
        params: impl serde::Serialize,
        kind: PendingKind,
    ) -> Result<RequestId, ClientError> {
        {
            let pending = lock(&self.pending);
            if pending.len() >= self.limits.max_pending_requests {
                return Err(ClientError::Overloaded("pending requests"));
            }
        }
        self.next_id = self.next_id.wrapping_add(1);
        let id = RequestId::from(self.next_id);
        lock(&self.pending).insert(id.clone(), (kind, Instant::now()));
        let request = Request::new(id.clone(), method.to_owned(), params);
        if let Err(err) = self.outgoing.send(&Message::Request(request)) {
            lock(&self.pending).remove(&id);
            return Err(err);
        }
        Ok(id)
    }

    pub fn notify(&self, method: &str, params: impl serde::Serialize) -> Result<(), ClientError> {
        self.outgoing.send(&Message::Notification(Notification::new(
            method.to_owned(),
            params,
        )))
    }

    /// Whether a message was refused because a queue was full. Ordered
    /// document sync can no longer be trusted; the owner must restart the
    /// connection and reopen documents from current snapshots.
    pub fn sync_lost(&self) -> bool {
        self.outgoing.lost.load(Ordering::SeqCst)
    }

    /// Cancel an outstanding request (`$/cancelRequest`). Any late response
    /// is dropped.
    pub fn cancel(&self, id: &RequestId) -> bool {
        if lock(&self.pending).remove(id).is_some() {
            let id_value = serde_json::to_value(id).unwrap_or(Value::Null);
            let _ = self.notify("$/cancelRequest", serde_json::json!({ "id": id_value }));
            return true;
        }
        false
    }

    /// Cancel the outstanding request(s) of `kind`. Returns how many were
    /// still outstanding (and so are completed by this call).
    pub fn cancel_kind(&self, kind: PendingKind) -> usize {
        let ids: Vec<RequestId> = lock(&self.pending)
            .iter()
            .filter(|(_, (k, _))| *k == kind)
            .map(|(id, _)| id.clone())
            .collect();
        ids.iter().filter(|id| self.cancel(id)).count()
    }

    /// Cancel the outstanding semantic request(s) tagged `tag`; returns the
    /// operations that were still outstanding (completed by this call).
    pub fn cancel_semantic(&self, tag: u64) -> Vec<SemanticOp> {
        let found: Vec<(RequestId, SemanticOp)> = lock(&self.pending)
            .iter()
            .filter_map(|(id, (kind, _))| match kind {
                PendingKind::Semantic { tag: t, op } if *t == tag => Some((id.clone(), *op)),
                _ => None,
            })
            .collect();
        found
            .into_iter()
            .filter(|(id, _)| self.cancel(id))
            .map(|(_, op)| op)
            .collect()
    }

    /// How many searches ([`SemanticOp::is_search`]) the server works on.
    pub fn searches(&self) -> usize {
        lock(&self.pending)
            .values()
            .filter(|(kind, _)| matches!(kind, PendingKind::Semantic { op, .. } if op.is_search()))
            .count()
    }

    /// Remove every outstanding request (the connection is being retired),
    /// so each can be completed exactly once by the caller.
    pub fn take_all_pending(&self) -> Vec<PendingKind> {
        lock(&self.pending)
            .drain()
            .map(|(_, (kind, _))| kind)
            .collect()
    }

    /// When the oldest outstanding request was sent.
    pub fn oldest_pending(&self) -> Option<Instant> {
        lock(&self.pending).values().map(|(_, sent)| *sent).min()
    }

    /// When the next pending request expires, given each kind's timeout.
    pub fn next_expiry(
        &self,
        timeout: impl Fn(&PendingKind) -> Option<Duration>,
    ) -> Option<Instant> {
        lock(&self.pending)
            .values()
            .filter_map(|(kind, sent)| Some(*sent + timeout(kind)?))
            .min()
    }

    /// Remove and return requests older than their kind's `timeout`,
    /// telling the server to cancel them. Each request times out at most
    /// once; a late response is ignored.
    pub fn take_expired(
        &self,
        now: Instant,
        timeout: impl Fn(&PendingKind) -> Option<Duration>,
    ) -> Vec<(RequestId, PendingKind)> {
        let expired: Vec<_> = {
            let mut pending = lock(&self.pending);
            let expired: Vec<_> = pending
                .iter()
                .filter(|(_, (kind, sent))| {
                    timeout(kind).is_some_and(|t| now.duration_since(*sent) >= t)
                })
                .map(|(id, (kind, _))| (id.clone(), *kind))
                .collect();
            for (id, _) in &expired {
                pending.remove(id);
            }
            expired
        };
        for (id, kind) in &expired {
            if !matches!(kind, PendingKind::Initialize | PendingKind::Shutdown) {
                let id_value = serde_json::to_value(id).unwrap_or(Value::Null);
                let _ = self.notify("$/cancelRequest", serde_json::json!({ "id": id_value }));
            }
        }
        expired
    }

    pub fn has_exited(&self) -> bool {
        self.process
            .with(ProcessHandle::is_finished)
            .unwrap_or_else(|| self.process.is_done())
    }

    /// Wait up to `timeout` for the process to be reaped. Not for UI
    /// threads; used during application shutdown.
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        self.process.wait_timeout(timeout)
    }

    /// Kill the server's whole process tree, or prevent it from starting.
    /// Does not wait; the supervisor reaps it in the background.
    pub fn kill(&self) {
        self.process.kill();
    }

    /// Last lines the server wrote to stderr (redacted), for crash reports.
    pub fn stderr_tail(&self) -> Vec<String> {
        self.process
            .with(ProcessHandle::stderr_tail)
            .unwrap_or_default()
    }

    /// Stderr lines after the first `seen`, and the new count.
    pub fn stderr_since(&self, seen: u64) -> (Vec<String>, u64) {
        self.process
            .with(|p| p.stderr_since(seen))
            .unwrap_or((Vec::new(), seen))
    }
}

fn write_loop(mut stdin: ChildStdin, outgoing: &Receiver<Vec<u8>>, bytes: &AtomicUsize) {
    for frame in outgoing {
        bytes.fetch_sub(frame.len(), Ordering::SeqCst);
        if write_frame(&mut stdin, &frame).is_err() {
            break;
        }
    }
}

/// Read frames until end of stream or a protocol error (returned). Memory
/// for each message is reserved before its body is read.
fn read_loop(
    reader: &mut impl std::io::BufRead,
    limits: &FrameLimits,
    pending: &Pending,
    reply: &Outbound,
    inbox: &Arc<Inbox>,
    settings: Option<&Value>,
) -> Option<String> {
    loop {
        let length = match read_frame_header(reader, limits) {
            Ok(Some(length)) => length,
            Ok(None) => return None,
            Err(err) => return Some(format!("invalid message framing: {err}")),
        };
        let reservation = match inbox.reserve(message_cost(length)) {
            Ok(reservation) => reservation,
            Err(Refused::Cancelled) => return None,
            Err(Refused::TooLarge { cost, limit }) => {
                return Some(format!(
                    "a {length} byte message needs {cost} bytes of buffer, over the {limit} byte budget"
                ));
            }
        };
        let body = match read_frame_body(reader, length) {
            Ok(body) => body,
            Err(err) => return Some(format!("invalid message framing: {err}")),
        };
        let message: Message = match serde_json::from_slice(&body) {
            Ok(message) => message,
            Err(err) => return Some(format!("invalid JSON-RPC message: {err}")),
        };
        drop(body);
        let event = match message {
            Message::Response(response) => {
                // Removing the entry is the single point that completes a
                // request: whoever removes it reports the outcome.
                match lock(pending).remove(&response.id) {
                    Some((PendingKind::Semantic { tag, op }, _)) => {
                        let result = response
                            .response_result
                            .map_err(|e| e.message)
                            .and_then(|value| decode(op, value));
                        Some(TransportEvent::Semantic { tag, op, result })
                    }
                    Some((kind, _)) => Some(TransportEvent::Response {
                        id: response.id,
                        kind,
                        result: response.response_result,
                    }),
                    None => {
                        // Unknown, cancelled or timed-out request.
                        log::debug!("ignoring response to unknown request {}", response.id);
                        None
                    }
                }
            }
            Message::Notification(notification)
                if notification.method == "textDocument/publishDiagnostics" =>
            {
                serde_json::from_value::<PublishDiagnosticsParams>(notification.params)
                    .map_err(|err| log::debug!("ignoring malformed diagnostics: {err}"))
                    .ok()
                    .map(TransportEvent::Diagnostics)
            }
            Message::Notification(notification) => Some(TransportEvent::Notification(notification)),
            Message::Request(request) => {
                if let Err(err) = reply.send(&Message::Response(answer_server_request(
                    &request, settings,
                ))) {
                    return Some(format!("could not answer a server request: {err}"));
                }
                if request.method == "workspace/applyEdit" {
                    serde_json::from_value(request.params)
                        .ok()
                        .map(TransportEvent::ApplyEdit)
                } else {
                    RefreshKind::of_method(&request.method).map(TransportEvent::Refresh)
                }
            }
        };
        // Events not published release their reservation here.
        if let Some(event) = event
            && !inbox.publish(event, reservation)
        {
            return None; // cancelled: nobody is listening any more
        }
    }
}

/// Answer requests the server sends to the client. Configuration items
/// resolve from the server's settings by dotted section, else to `null`
/// (server defaults).
/// `settings` at a dotted `section` (`None`: all of it).
fn configuration_section(settings: Option<&Value>, section: Option<&str>) -> Value {
    let Some(mut value) = settings else {
        return Value::Null;
    };
    for part in section
        .into_iter()
        .flat_map(|s| s.split('.'))
        .filter(|p| !p.is_empty())
    {
        match value.get(part) {
            Some(next) => value = next,
            None => return Value::Null,
        }
    }
    value.clone()
}

pub(crate) fn answer_server_request(request: &Request, settings: Option<&Value>) -> Response {
    match request.method.as_str() {
        "workspace/configuration" => {
            let answers: Vec<Value> = request
                .params
                .get("items")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| {
                            let section = item.get("section").and_then(Value::as_str);
                            configuration_section(settings, section)
                        })
                        .collect()
                })
                .unwrap_or_default();
            Response::new_ok(request.id.clone(), answers)
        }
        "client/registerCapability"
        | "client/unregisterCapability"
        | "window/workDoneProgress/create"
        | "workspace/diagnostic/refresh"
        | "workspace/semanticTokens/refresh"
        | "workspace/inlayHint/refresh"
        | "workspace/codeLens/refresh" => Response::new_ok(request.id.clone(), Value::Null),
        // Never applied here: the host may show it for review (P4-014).
        "workspace/applyEdit" => Response::new_ok(
            request.id.clone(),
            lsp_types::ApplyWorkspaceEditResponse {
                applied: false,
                failure_reason: Some("Sorite shows changes for review before applying them".into()),
                failed_change: None,
            },
        ),
        _ => Response::new_err(
            request.id.clone(),
            ErrorCode::MethodNotFound as i32,
            format!(
                "method `{}` is not supported by this client",
                request.method
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_requests_are_answered_and_named() {
        for (method, kind) in [
            (
                "workspace/semanticTokens/refresh",
                RefreshKind::SemanticTokens,
            ),
            ("workspace/inlayHint/refresh", RefreshKind::InlayHints),
            ("workspace/codeLens/refresh", RefreshKind::CodeLenses),
            ("workspace/diagnostic/refresh", RefreshKind::Diagnostics),
        ] {
            assert_eq!(RefreshKind::of_method(method), Some(kind));
            let request = Request::new(RequestId::from(1), method.into(), Value::Null);
            let answer = answer_server_request(&request, None);
            assert!(answer.response_result.is_ok(), "{method}");
        }
        assert_eq!(RefreshKind::of_method("workspace/configuration"), None);
    }

    #[test]
    fn messages_carry_the_json_rpc_version() {
        let message = Message::Notification(Notification::new("initialized".into(), Value::Null));
        let body: Value = serde_json::from_slice(&to_json_rpc(&message).unwrap()).unwrap();
        assert_eq!(body["jsonrpc"], "2.0");
        assert_eq!(body["method"], "initialized");
    }

    #[test]
    fn configuration_answers_come_from_settings_by_section() {
        let settings = serde_json::json!({
            "python": { "pythonPath": "/venv/bin/python", "analysis": { "typeCheckingMode": "basic" } }
        });
        let request = Request::new(
            RequestId::from(7),
            "workspace/configuration".into(),
            serde_json::json!({ "items": [
                { "section": "python" },
                { "section": "python.analysis" },
                { "section": "python.missing" },
                { "scopeUri": "file:///w" }
            ]}),
        );
        let answer = answer_server_request(&request, Some(&settings));
        let result = answer.response_result.unwrap();
        assert_eq!(result[0]["pythonPath"], "/venv/bin/python");
        assert_eq!(result[1]["typeCheckingMode"], "basic");
        assert_eq!(result[2], Value::Null);
        assert_eq!(result[3], settings, "no section: everything");
        let none = answer_server_request(&request, None)
            .response_result
            .unwrap();
        assert_eq!(none, Value::Array(vec![Value::Null; 4]));
    }
}
