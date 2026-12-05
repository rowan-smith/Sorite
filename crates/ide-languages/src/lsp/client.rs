//! A single language-server process and its JSON-RPC transport.
//!
//! Threading model: one writer thread (owns stdin), one reader thread (owns
//! stdout), one stderr drain thread. Nothing here blocks the caller: requests
//! return immediately and responses arrive as [`TransportEvent`]s through
//! the sink supplied at spawn time. Server-to-client requests that the IDE
//! does not implement are answered by the reader thread so the server never
//! waits on us.

use std::collections::HashMap;
use std::io::{BufReader, Write};
use std::path::Path;
use std::process::ChildStdin;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Sender, unbounded};
use lsp_server::{ErrorCode, Message, Notification, Request, RequestId, Response, ResponseError};
use serde_json::Value;

use ide_process::{EnvPolicy, Input, OutputMode, Owner, ProcessHandle, ProcessSpec, Supervisor};

use super::ServerConfig;

const STDERR_TAIL_LINES: usize = 40;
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
    /// stdout closed: the server exited or crashed. `status` describes the
    /// exit, if it was known shortly after.
    Closed {
        status: Option<String>,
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
}

type Pending = Arc<Mutex<HashMap<RequestId, (PendingKind, Instant)>>>;

pub struct LspClient {
    process: ProcessHandle,
    outgoing: Sender<Message>,
    next_id: i32,
    pending: Pending,
}

impl std::fmt::Debug for LspClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LspClient")
            .field("pid", &self.process.pid())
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
    /// thread and must not block. The caller must have checked workspace
    /// trust.
    pub fn spawn(
        config: &ServerConfig,
        root: &Path,
        supervisor: &Supervisor,
        generation: u64,
        sink: impl Fn(TransportEvent) + Send + 'static,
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
        let mut process = supervisor.spawn(spec, None).map_err(|err| match err {
            ide_process::SpawnError::NotFound { .. } => ClientError::NotFound {
                command: command.clone(),
            },
            ide_process::SpawnError::Spawn { source, .. } => ClientError::Spawn {
                command: command.clone(),
                source,
            },
            other => ClientError::Containment {
                command: command.clone(),
                message: other.to_string(),
            },
        })?;

        let stdin = process.take_stdin().expect("stdin is piped");
        let stdout = process.take_stdout().expect("stdout is piped");
        let watcher = process.watcher();
        let (outgoing, outgoing_rx) = unbounded::<Message>();
        let pending: Pending = Arc::default();

        let name = config.id.clone();
        thread::Builder::new()
            .name(format!("lsp-write-{name}"))
            .spawn(move || write_loop(stdin, outgoing_rx))
            .map_err(|source| ClientError::Spawn {
                command: command.clone(),
                source,
            })?;

        let reader_pending = Arc::clone(&pending);
        let reply = outgoing.clone();
        thread::Builder::new()
            .name(format!("lsp-read-{name}"))
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    match Message::read(&mut reader) {
                        Ok(Some(Message::Response(response))) => {
                            let entry = lock(&reader_pending).remove(&response.id);
                            if let Some((kind, _)) = entry {
                                sink(TransportEvent::Response {
                                    id: response.id,
                                    kind,
                                    result: response.response_result,
                                });
                            }
                        }
                        Ok(Some(Message::Notification(notification))) => {
                            sink(TransportEvent::Notification(notification));
                        }
                        Ok(Some(Message::Request(request))) => {
                            let _ = reply.send(Message::Response(answer_server_request(&request)));
                        }
                        Ok(None) => break,
                        Err(err) => {
                            log::warn!("language server sent an unreadable message: {err}");
                            break;
                        }
                    }
                }
                // Off the UI thread: wait briefly for the exit status.
                let status = watcher.wait_timeout(EXIT_STATUS_WAIT).map(|r| r.status);
                sink(TransportEvent::Closed { status });
            })
            .map_err(|source| ClientError::Spawn {
                command: command.clone(),
                source,
            })?;

        Ok(Self {
            process,
            outgoing,
            next_id: 0,
            pending,
        })
    }

    pub fn pid(&self) -> u32 {
        self.process.pid()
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
        self.next_id = self.next_id.wrapping_add(1);
        let id = RequestId::from(self.next_id);
        lock(&self.pending).insert(id.clone(), (kind, Instant::now()));
        let request = Request::new(id.clone(), method.to_owned(), params);
        if self.outgoing.send(Message::Request(request)).is_err() {
            lock(&self.pending).remove(&id);
            return Err(ClientError::Disconnected);
        }
        Ok(id)
    }

    pub fn notify(&self, method: &str, params: impl serde::Serialize) -> Result<(), ClientError> {
        self.outgoing
            .send(Message::Notification(Notification::new(
                method.to_owned(),
                params,
            )))
            .map_err(|_| ClientError::Disconnected)
    }

    /// Cancel an outstanding request (`$/cancelRequest`). Any late response
    /// is dropped.
    pub fn cancel(&self, id: &RequestId) {
        if lock(&self.pending).remove(id).is_some() {
            let id_value = serde_json::to_value(id).unwrap_or(Value::Null);
            let _ = self.notify("$/cancelRequest", serde_json::json!({ "id": id_value }));
        }
    }

    /// Remove and return requests older than `timeout`.
    pub fn take_expired(&self, now: Instant, timeout: Duration) -> Vec<(RequestId, PendingKind)> {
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
    }

    pub fn has_exited(&self) -> bool {
        self.process.is_finished()
    }

    /// Wait up to `timeout` for the process to be reaped. Not for UI
    /// threads; used during application shutdown.
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        self.process.wait_timeout(timeout).is_some()
    }

    /// Kill the server's whole process tree. Does not wait; the supervisor
    /// reaps it in the background.
    pub fn kill(&self) {
        self.process.kill();
    }

    /// Last lines the server wrote to stderr (redacted), for crash reports.
    pub fn stderr_tail(&self) -> Vec<String> {
        self.process.stderr_tail()
    }
}

fn write_loop(mut stdin: ChildStdin, outgoing: crossbeam_channel::Receiver<Message>) {
    for message in outgoing {
        if message.write(&mut stdin).is_err() || stdin.flush().is_err() {
            break;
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
