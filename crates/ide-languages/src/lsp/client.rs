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
use ide_process::framing::{FrameLimits, encode_frame, read_frame, write_frame};
use lsp_server::{ErrorCode, Message, Notification, Request, RequestId, Response, ResponseError};
use serde_json::Value;

use ide_process::{EnvPolicy, Input, OutputMode, Owner, ProcessHandle, ProcessSpec, Supervisor};

use super::ServerConfig;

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
}

impl Default for TransportLimits {
    fn default() -> Self {
        Self {
            frame: FrameLimits::default(),
            max_outbound_messages: 1024,
            max_outbound_bytes: 64 * 1024 * 1024,
            max_pending_requests: 64,
            max_queued_events: 1024,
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
    /// Go-to-definition issued by the UI; `tag` correlates the answer.
    Definition {
        tag: u64,
    },
}

#[derive(Debug)]
pub enum TransportEvent {
    Response {
        id: RequestId,
        kind: PendingKind,
        result: Result<Value, ResponseError>,
    },
    Notification(Notification),
    /// stdout closed: the server exited or crashed, or sent something that
    /// broke the protocol (`error`). `status` describes the exit, if it was
    /// known shortly after.
    Closed {
        status: Option<String>,
        error: Option<String>,
    },
    /// The process could not be started (for example, not installed).
    /// Not retried automatically.
    StartFailed {
        message: String,
    },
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

impl Outbound {
    fn send(&self, message: &Message) -> Result<(), ClientError> {
        let body = serde_json::to_vec(message).map_err(|_| ClientError::Disconnected)?;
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
        supervisor: &Supervisor,
        generation: u64,
        limits: TransportLimits,
        sink: impl Fn(TransportEvent) -> bool + Send + 'static,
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
        spec.env_policy = EnvPolicy::Minimal;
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
        thread::Builder::new()
            .name(format!("lsp-write-{name}"))
            .spawn(move || {
                let mut handle = match supervisor.spawn(spec, None) {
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
                        sink(TransportEvent::StartFailed {
                            message: error.to_string(),
                        });
                        return;
                    }
                };
                let stdin = handle.take_stdin().expect("stdin is piped");
                let stdout = handle.take_stdout().expect("stdout is piped");
                let watcher = handle.watcher();
                if !slot.set(SlotState::Running(handle)) {
                    return; // killed while starting; the handle was killed
                }
                let reader = thread::Builder::new()
                    .name(format!("lsp-read-{reader_name}"))
                    .spawn(move || {
                        let mut reader = BufReader::new(stdout);
                        let error =
                            read_loop(&mut reader, &limits.frame, &reader_pending, &reply, &sink);
                        if let Some(error) = &error {
                            log::warn!("closing language server connection: {error}");
                        }
                        // Off the UI thread: wait briefly for the exit status.
                        let status = watcher.wait_timeout(EXIT_STATUS_WAIT).map(|r| r.status);
                        sink(TransportEvent::Closed { status, error });
                    });
                if let Err(err) = reader {
                    log::error!("could not start the language server reader: {err}");
                    slot.kill();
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
    pub fn cancel(&self, id: &RequestId) {
        if lock(&self.pending).remove(id).is_some() {
            let id_value = serde_json::to_value(id).unwrap_or(Value::Null);
            let _ = self.notify("$/cancelRequest", serde_json::json!({ "id": id_value }));
        }
    }

    /// Cancel the outstanding request(s) of `kind`.
    pub fn cancel_kind(&self, kind: PendingKind) {
        let ids: Vec<RequestId> = lock(&self.pending)
            .iter()
            .filter(|(_, (k, _))| *k == kind)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.cancel(&id);
        }
    }

    /// Remove and return requests older than `timeout`, telling the server
    /// to cancel them. Each request times out at most once; a late
    /// response is ignored.
    pub fn take_expired(&self, now: Instant, timeout: Duration) -> Vec<(RequestId, PendingKind)> {
        let expired: Vec<_> = {
            let mut pending = lock(&self.pending);
            let expired: Vec<_> = pending
                .iter()
                .filter(|(_, (_, sent))| now.duration_since(*sent) > timeout)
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
}

fn write_loop(mut stdin: ChildStdin, outgoing: &Receiver<Vec<u8>>, bytes: &AtomicUsize) {
    for frame in outgoing {
        bytes.fetch_sub(frame.len(), Ordering::SeqCst);
        if write_frame(&mut stdin, &frame).is_err() {
            break;
        }
    }
}

/// Read frames until end of stream or a protocol error (returned).
fn read_loop(
    reader: &mut impl std::io::BufRead,
    limits: &FrameLimits,
    pending: &Pending,
    reply: &Outbound,
    sink: &impl Fn(TransportEvent) -> bool,
) -> Option<String> {
    loop {
        let body = match read_frame(reader, limits) {
            Ok(Some(body)) => body,
            Ok(None) => return None,
            Err(err) => return Some(format!("invalid message framing: {err}")),
        };
        let message: Message = match serde_json::from_slice(&body) {
            Ok(message) => message,
            Err(err) => return Some(format!("invalid JSON-RPC message: {err}")),
        };
        let delivered = match message {
            Message::Response(response) => {
                let entry = lock(pending).remove(&response.id);
                match entry {
                    Some((kind, _)) => sink(TransportEvent::Response {
                        id: response.id,
                        kind,
                        result: response.response_result,
                    }),
                    None => {
                        // Unknown, cancelled or timed-out request.
                        log::debug!("ignoring response to unknown request {}", response.id);
                        true
                    }
                }
            }
            Message::Notification(notification) => sink(TransportEvent::Notification(notification)),
            Message::Request(request) => {
                if let Err(err) = reply.send(&Message::Response(answer_server_request(&request))) {
                    return Some(format!("could not answer a server request: {err}"));
                }
                true
            }
        };
        if !delivered {
            return None; // nobody is listening any more
        }
    }
}

/// Answer requests the server sends to the client. The IDE offers no
/// workspace configuration yet, so configuration items resolve to `null`
/// (server defaults).
fn answer_server_request(request: &Request) -> Response {
    match request.method.as_str() {
        "workspace/configuration" => {
            let items = request
                .params
                .get("items")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Response::new_ok(request.id.clone(), vec![Value::Null; items])
        }
        "client/registerCapability"
        | "client/unregisterCapability"
        | "window/workDoneProgress/create"
        | "workspace/diagnostic/refresh"
        | "workspace/semanticTokens/refresh"
        | "workspace/inlayHint/refresh"
        | "workspace/codeLens/refresh" => Response::new_ok(request.id.clone(), Value::Null),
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
