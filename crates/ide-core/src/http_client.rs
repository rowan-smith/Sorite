//! The HTTP development client (Phase 3 034).
//!
//! Requests are written in `.http` files, which are ordinary documents;
//! this subsystem reads their request blocks, lists environments from the
//! registered providers ([`ide_http::env`]), sends one request when the
//! person asks ([`Ide::send_http_request`]) and keeps a bounded history of
//! what was sent and received for this session.
//!
//! - **Nothing is sent on open.** Parsing and listing never send.
//! - **Secrets.** Values from private environment files are secrets. They
//!   are read only for trusted folders, and masked in everything kept or
//!   shown: the request as sent, the response headers and body, errors,
//!   history and the copied `curl` command. Credential headers are always
//!   masked.
//! - **Destinations.** Only the URL the person wrote: plain HTTP only to a
//!   loopback host, redirects followed only within the same origin
//!   ([`ide_http::send`]).
//! - **Storage.** History lives in memory for the session, at most
//!   [`MAX_HISTORY`] exchanges, response bodies of older ones cut to
//!   [`MAX_KEPT_BODY`]. It is written nowhere unless the person exports
//!   one exchange to a file they choose.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, SystemTime};

use ide_http::body::BodyView;
use ide_http::env::{Environment, EnvironmentQuery, Registration, Registry};
use ide_http::resolve::{Context, Resolved, as_curl};
use ide_http::send::{Cancel, Exchange, Outcome, SentRequest};

use crate::Ide;
use crate::documents::DocumentId;
use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};
use crate::trust::Permission;

/// Exchanges kept in the history; the oldest finished one goes first.
pub const MAX_HISTORY: usize = 50;
/// Requests in flight at once.
pub const MAX_IN_FLIGHT: usize = 4;
/// Response body bytes kept for exchanges other than the newest
/// [`FULL_BODIES`].
pub const MAX_KEPT_BODY: usize = 1024 * 1024;
/// Newest exchanges whose bodies are kept whole (up to
/// [`ide_http::send::MAX_RESPONSE_BYTES`]).
pub const FULL_BODIES: usize = 4;
/// Bytes the whole history may hold (bodies, headers, URLs). Without it
/// the per-exchange limits allow about 80 MiB; this leaves room for the
/// [`FULL_BODIES`] newest at their largest and some older ones cut to
/// [`MAX_KEPT_BODY`]. Past it the oldest finished exchanges go first, and
/// the newest always stays.
pub const MAX_HISTORY_BYTES: usize = 48 * 1024 * 1024;

/// Bytes an exchange holds in the history (its kept text and bodies).
fn exchange_bytes(exchange: &Exchange) -> usize {
    let headers = |h: &[(String, String)]| h.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>();
    let sent = &exchange.sent;
    let mut total = sent.method.len()
        + sent.url.len()
        + headers(&sent.headers)
        + sent.body.as_ref().map_or(0, String::len);
    match &exchange.outcome {
        Outcome::Response(r) => {
            total += r.body.len()
                + headers(&r.headers)
                + r.redirects.iter().map(|d| d.to.len()).sum::<usize>();
        }
        Outcome::Failed(reason) => total += reason.len(),
        Outcome::Cancelled => {}
    }
    total
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HttpExchangeId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpState {
    Sending,
    /// A response arrived (any status).
    Done,
    Failed(String),
    Cancelled,
}

/// An exchange as listed in the history. Secrets are masked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpHistoryEntry {
    pub id: HttpExchangeId,
    /// The `.http` file it was sent from.
    pub file: PathBuf,
    /// The request's name, when it has one.
    pub name: Option<String>,
    pub method: String,
    pub url: String,
    pub environment: Option<String>,
    pub started: SystemTime,
    pub state: HttpState,
    pub status: Option<u16>,
    pub elapsed: Option<Duration>,
    /// Response body bytes read.
    pub size: Option<usize>,
}

/// A request block of an `.http` document, as written (unresolved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequestItem {
    pub index: usize,
    pub name: Option<String>,
    pub method: String,
    pub url: String,
    /// 0-based line of the request line (a "Send" lens goes there).
    pub line: usize,
}

/// The requests of an `.http` document and what could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpFileView {
    pub requests: Vec<HttpRequestItem>,
    /// (0-based line, message).
    pub problems: Vec<(usize, String)>,
    pub truncated: bool,
}

/// An environment as listed: names, and which values are secret. Secret
/// values are never returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpEnvironmentInfo {
    pub name: String,
    pub providers: Vec<String>,
    /// (name, value or `None` for a secret).
    pub variables: Vec<(String, Option<String>)>,
}

/// What a request will send, secrets masked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpPreview {
    pub request: SentRequest,
    pub curl: String,
    /// Plain HTTP or another host than loopback, redirects, private
    /// values left out because the folder is not trusted.
    pub notes: Vec<String>,
}

struct Entry {
    view: HttpHistoryEntry,
    exchange: Option<Arc<Exchange>>,
    running: Option<(Cancel, Receiver<Exchange>)>,
}

/// The subsystem: the environment provider registry, the selected
/// environment, requests in flight and the history.
pub(crate) struct HttpClientState {
    registry: Registry,
    selected: Option<String>,
    history: VecDeque<Entry>,
    next: u64,
}

impl HttpClientState {
    pub(crate) fn new() -> Self {
        Self {
            registry: Registry::with_built_ins(),
            selected: None,
            history: VecDeque::new(),
            next: 1,
        }
    }

    fn entry(&self, id: HttpExchangeId) -> Option<&Entry> {
        self.history.iter().find(|e| e.view.id == id)
    }

    /// Requests being sent, and cancelled ones whose connection the
    /// operating system has not let go yet (Windows), so that the bound
    /// holds for connection threads too.
    fn in_flight(&self) -> usize {
        self.history.iter().filter(|e| e.running.is_some()).count() + ide_http::send::lingering()
    }

    /// Bound the history: drop the oldest finished exchanges and cut the
    /// bodies of all but the newest few.
    fn trim(&mut self) {
        while self.history.len() > MAX_HISTORY {
            let Some(i) = self.history.iter().position(|e| e.running.is_none()) else {
                break;
            };
            self.history.remove(i);
        }
        let keep_whole = self.history.len().saturating_sub(FULL_BODIES);
        for entry in self.history.iter_mut().take(keep_whole) {
            if let Some(exchange) = &mut entry.exchange
                && let Outcome::Response(r) = &exchange.outcome
                && r.body.len() > MAX_KEPT_BODY
            {
                let mut cut = (**exchange).clone();
                if let Outcome::Response(r) = &mut cut.outcome {
                    r.body.truncate(MAX_KEPT_BODY);
                    r.truncated = true;
                }
                *exchange = Arc::new(cut);
            }
        }
        // The aggregate budget: drop the oldest finished exchanges, never
        // the newest one.
        let mut total = self.history_bytes();
        while total > MAX_HISTORY_BYTES && self.history.len() > 1 {
            let last = self.history.len() - 1;
            let Some(i) = self
                .history
                .iter()
                .take(last)
                .position(|e| e.running.is_none())
            else {
                break;
            };
            if let Some(removed) = self.history.remove(i) {
                total -= removed.exchange.as_deref().map_or(0, exchange_bytes);
            }
        }
    }

    /// Bytes the history holds now.
    fn history_bytes(&self) -> usize {
        self.history
            .iter()
            .filter_map(|e| e.exchange.as_deref())
            .map(exchange_bytes)
            .sum()
    }
}

impl Subsystem for HttpClientState {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        let mut changed = false;
        for entry in &mut self.history {
            let Some((_, rx)) = &entry.running else {
                continue;
            };
            let exchange = match rx.try_recv() {
                Ok(exchange) => exchange,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => Exchange {
                    sent: SentRequest {
                        name: entry.view.name.clone(),
                        method: entry.view.method.clone(),
                        url: entry.view.url.clone(),
                        headers: Vec::new(),
                        body: None,
                        body_bytes: 0,
                    },
                    outcome: Outcome::Failed("the request stopped unexpectedly".into()),
                    started: entry.view.started,
                    elapsed: Duration::ZERO,
                },
            };
            entry.running = None;
            entry.view.elapsed = Some(exchange.elapsed);
            match &exchange.outcome {
                Outcome::Response(r) => {
                    entry.view.state = HttpState::Done;
                    entry.view.status = Some(r.status);
                    entry.view.size = Some(r.body.len());
                }
                Outcome::Failed(why) => entry.view.state = HttpState::Failed(why.clone()),
                Outcome::Cancelled => entry.view.state = HttpState::Cancelled,
            }
            entry.exchange = Some(Arc::new(exchange));
            changed = true;
        }
        if changed {
            self.trim();
            cx.mark(Invalidation::HttpClient);
        }
    }

    fn shutdown(&mut self) {
        for entry in &mut self.history {
            if let Some((cancel, _)) = entry.running.take() {
                cancel.cancel();
            }
        }
    }
}

/// Whether `path` is an HTTP request file.
pub fn is_request_file(path: &Path) -> bool {
    ide_http::is_request_file(path)
}

impl Ide {
    /// Register an environment provider (an extension's, or a test's);
    /// false when refused (see [`Ide::http_environment_refusals`]).
    pub fn register_http_environment_provider(&mut self, registration: Registration) -> bool {
        let admitted = self.http.registry.register(registration);
        self.mark(Invalidation::HttpClient);
        admitted
    }

    /// Providers that were not admitted, and why.
    pub fn http_environment_refusals(&self) -> Vec<(String, String)> {
        self.http
            .registry
            .refused()
            .iter()
            .map(|r| (r.provider.clone(), r.reason.clone()))
            .collect()
    }

    fn http_document(&self, id: DocumentId) -> Option<(PathBuf, ide_http::HttpFile)> {
        let doc = self.documents.get(&id)?;
        if !is_request_file(&doc.path) {
            return None;
        }
        Some((doc.path.clone(), ide_http::parse(&doc.text.text())))
    }

    /// The requests of an `.http` document; `None` for other documents.
    /// Reading never sends anything.
    pub fn http_requests(&self, id: DocumentId) -> Option<HttpFileView> {
        let (_, file) = self.http_document(id)?;
        Some(HttpFileView {
            requests: file
                .requests
                .iter()
                .enumerate()
                .map(|(index, r)| HttpRequestItem {
                    index,
                    name: r.name.clone(),
                    method: r.method.clone(),
                    url: r.url.clone(),
                    line: r.line,
                })
                .collect(),
            problems: file
                .problems
                .into_iter()
                .map(|p| (p.line, p.message))
                .collect(),
            truncated: file.truncated,
        })
    }

    /// The request whose block holds 0-based `line` of document `id`.
    pub fn http_request_at_line(&self, id: DocumentId, line: usize) -> Option<usize> {
        self.http_document(id)?.1.request_at_line(line)
    }

    /// The folder whose environment files apply to `path`: the open
    /// folder holding it, else the first one.
    fn http_root(&self, path: Option<&Path>) -> Option<PathBuf> {
        path.and_then(|p| self.owner_root(p))
            .or_else(|| self.roots.first())
            .map(|w| w.root().to_path_buf())
    }

    fn http_environment_list(&self, path: Option<&Path>) -> (Vec<Environment>, Vec<String>, bool) {
        let Some(root) = self.http_root(path) else {
            return (Vec::new(), Vec::new(), false);
        };
        // Private values only where workspace code may run: a cloned
        // folder's files are not trusted to hold the person's secrets, and
        // its requests are not trusted with them.
        let trusted = self
            .authorize_scope(Permission::WorkspaceExecution, &root)
            .is_ok();
        let (envs, errors) = self.http.registry.environments(&EnvironmentQuery {
            root: &root,
            include_private: trusted,
        });
        (envs, errors, trusted)
    }

    /// The environments for document `id` (or the first open folder), with
    /// providers' errors. Secret values are not returned.
    pub fn http_environments(
        &self,
        id: Option<DocumentId>,
    ) -> (Vec<HttpEnvironmentInfo>, Vec<String>) {
        let path = id
            .and_then(|id| self.documents.get(&id))
            .map(|d| d.path.clone());
        let (envs, errors, _) = self.http_environment_list(path.as_deref());
        let infos = envs
            .into_iter()
            .map(|e| HttpEnvironmentInfo {
                name: e.name,
                providers: e.providers,
                variables: e
                    .variables
                    .into_iter()
                    .map(|v| (v.name, (!v.secret).then_some(v.value)))
                    .collect(),
            })
            .collect();
        (infos, errors)
    }

    pub fn selected_http_environment(&self) -> Option<&str> {
        self.http.selected.as_deref()
    }

    /// Select the environment whose values requests use (`None`: file
    /// variables only).
    pub fn select_http_environment(&mut self, name: Option<&str>) {
        let name = name.map(str::to_owned);
        if self.http.selected != name {
            self.http.selected = name;
            self.mark(Invalidation::HttpClient);
        }
    }

    fn resolve_http(
        &self,
        id: DocumentId,
        index: usize,
    ) -> Result<(PathBuf, Resolved, Vec<String>), String> {
        let (path, file) = self.http_document(id).ok_or("not an .http document")?;
        let (resolved, notes) = self.resolve_http_in(&path, &file, index)?;
        Ok((path, resolved, notes))
    }

    /// Resolve request `index` of `file` (the text of the `.http` file at
    /// `path`) with the selected environment.
    pub(crate) fn resolve_http_in(
        &self,
        path: &Path,
        file: &ide_http::HttpFile,
        index: usize,
    ) -> Result<(Resolved, Vec<String>), String> {
        let block = file
            .requests
            .get(index)
            .ok_or("no such request in the file")?;
        let (envs, _, trusted) = self.http_environment_list(Some(path));
        let environment = match &self.http.selected {
            Some(name) => Some(
                envs.iter()
                    .find(|e| &e.name == name)
                    .ok_or_else(|| format!("the environment `{name}` is not defined here"))?,
            ),
            None => None,
        };
        let resolved = ide_http::resolve(
            block,
            Context {
                file: &file.variables,
                environment,
            },
        )
        .map_err(|e| {
            if !trusted && e.contains("is not defined") {
                format!("{e} (private environment values are used only in trusted folders)")
            } else {
                e
            }
        })?;
        let mut notes = Vec::new();
        if !trusted {
            notes.push(
                "This folder is not trusted: private environment values are not used.".to_owned(),
            );
        }
        if block.handler_ignored {
            notes.push("The response handler of this request is not run.".to_owned());
        }
        Ok((resolved, notes))
    }

    /// What request `index` of document `id` would send, secrets masked,
    /// and a `curl` command for it. Sends nothing.
    pub fn http_request_preview(
        &self,
        id: DocumentId,
        index: usize,
    ) -> Result<HttpPreview, String> {
        let (_, resolved, notes) = self.resolve_http(id, index)?;
        let r = resolved.redactor();
        Ok(HttpPreview {
            request: SentRequest {
                name: resolved.name.clone(),
                method: resolved.method.as_str().to_owned(),
                url: r.text(&resolved.url),
                headers: resolved
                    .headers
                    .iter()
                    .map(|(k, v)| (k.clone(), r.header(k, v)))
                    .collect(),
                body: resolved.body.as_deref().map(|b| r.text(b)),
                body_bytes: resolved.body.as_ref().map_or(0, String::len),
            },
            curl: as_curl(&resolved),
            notes,
        })
    }

    /// Send request `index` of document `id` (the person asked). The
    /// exchange runs on a worker thread; [`crate::contracts::Invalidation::HttpClient`]
    /// is marked when it ends.
    pub fn send_http_request(
        &mut self,
        id: DocumentId,
        index: usize,
    ) -> Result<HttpExchangeId, String> {
        if self.http.in_flight() >= MAX_IN_FLIGHT {
            return Err(format!(
                "{MAX_IN_FLIGHT} requests are already being sent; wait or cancel one"
            ));
        }
        let (path, resolved, _) = self.resolve_http(id, index)?;
        self.send_resolved_http(path, resolved)
    }

    /// Send a resolved request from the `.http` file at `path`; listed in
    /// the history like the person's own.
    pub(crate) fn send_resolved_http(
        &mut self,
        path: PathBuf,
        resolved: Resolved,
    ) -> Result<HttpExchangeId, String> {
        if self.http.in_flight() >= MAX_IN_FLIGHT {
            return Err(format!(
                "{MAX_IN_FLIGHT} requests are already being sent; wait or cancel one"
            ));
        }
        let redactor = resolved.redactor();
        let xid = HttpExchangeId(self.http.next);
        self.http.next += 1;
        let cancel = Cancel::default();
        let (tx, rx) = mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let worker_cancel = cancel.clone();
        let view = HttpHistoryEntry {
            id: xid,
            file: path,
            name: resolved.name.clone(),
            method: resolved.method.as_str().to_owned(),
            url: redactor.text(&resolved.url),
            environment: self.http.selected.clone(),
            started: SystemTime::now(),
            state: HttpState::Sending,
            status: None,
            elapsed: None,
            size: None,
        };
        std::thread::Builder::new()
            .name("http-request".into())
            .spawn(move || {
                let exchange = ide_http::send(&resolved, &worker_cancel);
                let _ = tx.send(exchange);
                waker();
            })
            .map_err(|e| format!("could not start the request: {e}"))?;
        self.http.history.push_back(Entry {
            view,
            exchange: None,
            running: Some((cancel, rx)),
        });
        self.http.trim();
        self.mark(Invalidation::HttpClient);
        Ok(xid)
    }

    /// Cancel a request being sent; what arrived is not kept.
    pub fn cancel_http_request(&mut self, id: HttpExchangeId) -> Result<(), String> {
        let entry = self.http.entry(id).ok_or("no such request")?;
        let (cancel, _) = entry.running.as_ref().ok_or("the request has finished")?;
        cancel.cancel();
        Ok(())
    }

    /// Requests sent this session, oldest first. Secrets are masked.
    pub fn http_history(&self) -> Vec<HttpHistoryEntry> {
        self.http.history.iter().map(|e| e.view.clone()).collect()
    }

    /// A finished exchange: the request as sent and the response, secrets
    /// masked.
    pub fn http_exchange(&self, id: HttpExchangeId) -> Option<Arc<Exchange>> {
        self.http.entry(id)?.exchange.clone()
    }

    /// How the response body of exchange `id` is shown.
    pub fn http_response_view(&self, id: HttpExchangeId) -> Option<BodyView> {
        match &self.http.entry(id)?.exchange.as_ref()?.outcome {
            Outcome::Response(r) => Some(ide_http::body::view(r)),
            _ => None,
        }
    }

    /// Forget finished exchanges (those being sent stay).
    pub fn clear_http_history(&mut self) {
        let before = self.http.history.len();
        self.http.history.retain(|e| e.running.is_some());
        if self.http.history.len() != before {
            self.mark(Invalidation::HttpClient);
        }
    }

    /// An exchange as text (request, status, headers, body), secrets
    /// masked: for copying.
    pub fn http_exchange_text(&self, id: HttpExchangeId) -> Option<String> {
        let exchange = self.http_exchange(id)?;
        let mut out = format!("{} {}\n", exchange.sent.method, exchange.sent.url);
        for (k, v) in &exchange.sent.headers {
            out.push_str(&format!("{k}: {v}\n"));
        }
        if let Some(body) = &exchange.sent.body {
            out.push('\n');
            out.push_str(body);
            out.push('\n');
        }
        out.push('\n');
        match &exchange.outcome {
            Outcome::Response(r) => {
                out.push_str(&format!("HTTP {}\n", r.status));
                for (k, v) in &r.headers {
                    out.push_str(&format!("{k}: {v}\n"));
                }
                out.push('\n');
                out.push_str(&ide_http::body::view(r).text);
                if r.truncated {
                    out.push_str("\n[the rest of the body was not read]");
                }
            }
            Outcome::Failed(why) => out.push_str(&format!("Failed: {why}")),
            Outcome::Cancelled => out.push_str("Cancelled"),
        }
        out.push('\n');
        Some(out)
    }

    /// Write exchange `id` as text to `dest`, a file the person chose; an
    /// existing file is not replaced. Secrets stay masked.
    pub fn export_http_exchange(&self, id: HttpExchangeId, dest: &Path) -> Result<(), String> {
        let text = self
            .http_exchange_text(id)
            .ok_or("the request has not finished")?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => {
                    format!("{} exists; choose another name", dest.display())
                }
                _ => format!("could not write {}: {e}", dest.display()),
            })?;
        std::io::Write::write_all(&mut file, text.as_bytes())
            .map_err(|e| format!("could not write {}: {e}", dest.display()))
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;
    use ide_http::send::ResponseData;

    fn entry(id: u64, body: usize) -> Entry {
        Entry {
            view: HttpHistoryEntry {
                id: HttpExchangeId(id),
                file: PathBuf::from("a.http"),
                name: None,
                method: "GET".into(),
                url: "http://127.0.0.1/".into(),
                environment: None,
                started: SystemTime::UNIX_EPOCH,
                state: HttpState::Done,
                status: Some(200),
                elapsed: None,
                size: Some(body),
            },
            exchange: Some(Arc::new(Exchange {
                sent: SentRequest {
                    name: None,
                    method: "GET".into(),
                    url: "http://127.0.0.1/".into(),
                    headers: Vec::new(),
                    body: None,
                    body_bytes: 0,
                },
                outcome: Outcome::Response(Box::new(ResponseData {
                    status: 200,
                    headers: Vec::new(),
                    body: vec![b'x'; body],
                    truncated: false,
                    headers_after: Duration::ZERO,
                    redirects: Vec::new(),
                    not_followed: None,
                })),
                started: SystemTime::UNIX_EPOCH,
                elapsed: Duration::ZERO,
            })),
            running: None,
        }
    }

    #[test]
    fn the_whole_history_stays_within_its_byte_budget() {
        let mut state = HttpClientState::new();
        // Fifty of the largest responses would hold about 80 MiB without
        // the aggregate budget.
        for id in 0..MAX_HISTORY as u64 {
            state
                .history
                .push_back(entry(id, ide_http::send::MAX_RESPONSE_BYTES));
            state.trim();
            assert!(state.history_bytes() <= MAX_HISTORY_BYTES, "after {id}");
        }
        // The newest exchanges are kept, the oldest went first.
        let ids: Vec<u64> = state.history.iter().map(|e| e.view.id.0).collect();
        assert_eq!(*ids.last().unwrap(), MAX_HISTORY as u64 - 1);
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
        assert!(ids.len() > FULL_BODIES + 8, "{ids:?}");
        // One exchange alone is never dropped, even over budget.
        let mut state = HttpClientState::new();
        state
            .history
            .push_back(entry(1, ide_http::send::MAX_RESPONSE_BYTES));
        state.trim();
        assert_eq!(state.history.len(), 1);
    }
}
