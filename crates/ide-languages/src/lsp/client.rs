//! A single language-server process and its JSON-RPC transport.
//!
//! Threading model: one writer thread (owns stdin), one reader thread (owns
//! stdout), one stderr drain thread. Nothing here blocks the caller: requests
//! return immediately and responses arrive as [`TransportEvent`]s through
//! the sink supplied at spawn time. Server-to-client requests that the IDE
//! does not implement are answered by the reader thread so the server never
//! waits on us.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Sender, unbounded};
use lsp_server::{ErrorCode, Message, Notification, Request, RequestId, Response, ResponseError};
use serde_json::Value;

use super::ServerConfig;

const STDERR_TAIL_LINES: usize = 40;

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
    /// stdout closed: the server exited or crashed.
    Closed,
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
    #[error("language server connection is closed")]
    Disconnected,
}

type Pending = Arc<Mutex<HashMap<RequestId, (PendingKind, Instant)>>>;

pub struct LspClient {
    child: Child,
    outgoing: Sender<Message>,
    next_id: i32,
    pending: Pending,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

impl std::fmt::Debug for LspClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LspClient")
            .field("pid", &self.child.id())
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
    /// Start the server process in `root`. `sink` receives every transport
    /// event; it is called from a background thread and must not block.
    pub fn spawn(
        config: &ServerConfig,
        root: &Path,
        sink: impl Fn(TransportEvent) + Send + 'static,
    ) -> Result<Self, ClientError> {
        let command = config.command.display().to_string();
        let mut child = Command::new(&config.command)
            .args(&config.args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| {
                if source.kind() == std::io::ErrorKind::NotFound {
                    ClientError::NotFound {
                        command: command.clone(),
                    }
                } else {
                    ClientError::Spawn {
                        command: command.clone(),
                        source,
                    }
                }
            })?;

        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        let (outgoing, outgoing_rx) = unbounded::<Message>();
        let pending: Pending = Arc::default();
        let stderr_tail = Arc::new(Mutex::new(VecDeque::new()));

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
                sink(TransportEvent::Closed);
            })
            .map_err(|source| ClientError::Spawn {
                command: command.clone(),
                source,
            })?;

        let tail = Arc::clone(&stderr_tail);
        thread::Builder::new()
            .name(format!("lsp-stderr-{name}"))
            .spawn(move || {
                for line in BufReader::new(stderr).lines() {
                    let Ok(line) = line else { break };
                    log::debug!(target: "lsp-stderr", "{line}");
                    let mut tail = lock(&tail);
                    if tail.len() == STDERR_TAIL_LINES {
                        tail.pop_front();
                    }
                    tail.push_back(line);
                }
            })
            .map_err(|source| ClientError::Spawn { command, source })?;

        Ok(Self {
            child,
            outgoing,
            next_id: 0,
            pending,
            stderr_tail,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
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

    pub fn try_wait(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// Forcefully terminate the process and reap it.
    pub fn kill(&mut self) {
        if self.try_wait().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// Last lines the server wrote to stderr, for crash reports.
    pub fn stderr_tail(&self) -> Vec<String> {
        lock(&self.stderr_tail).iter().cloned().collect()
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        self.kill();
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
