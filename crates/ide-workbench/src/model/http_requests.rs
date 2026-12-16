//! The HTTP Requests tool window (Phase 3 034): the requests of the
//! active `.http` file, the environment they use, what a request would
//! send, and the session's exchanges with their responses.
//!
//! The core parses, resolves, masks and sends; this model reads its
//! answers after an `Invalidation::HttpClient` or when the active document
//! changes, and keeps what the window shows. Nothing is sent unless the
//! person asks (Send, or `http.sendRequest`); reading never sends. Every
//! value shown comes from the core already masked.

use std::sync::Arc;
use std::time::Duration;

use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_core::http_client::{
    HttpEnvironmentInfo, HttpExchangeId, HttpFileView, HttpHistoryEntry, HttpPreview, HttpState,
};
use ide_http::body::BodyView;
pub use ide_http::send::{Exchange, Outcome};

/// What the lower half of the window shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pane {
    /// The selected exchange's response.
    #[default]
    Response,
    /// What the selected exchange sent (masked).
    Request,
    /// What the selected request of the file would send (masked).
    Preview,
}

impl Pane {
    pub const ALL: [Pane; 3] = [Pane::Response, Pane::Request, Pane::Preview];

    pub fn title(self) -> &'static str {
        match self {
            Pane::Response => "Response",
            Pane::Request => "Sent",
            Pane::Preview => "Preview",
        }
    }
}

/// The window's state over the core's HTTP client.
#[derive(Debug, Default)]
pub struct HttpRequestsView {
    /// The active `.http` document and its requests; `None` when the
    /// active document is not one.
    pub file: Option<(DocumentId, HttpFileView)>,
    pub environments: Vec<HttpEnvironmentInfo>,
    /// Providers' errors (an unreadable environment file).
    pub environment_errors: Vec<String>,
    pub selected_environment: Option<String>,
    /// Newest first.
    pub history: Vec<HttpHistoryEntry>,
    /// The exchange shown below, and its read data.
    pub exchange: Option<HttpExchangeId>,
    pub exchange_data: Option<Arc<Exchange>>,
    pub body: Option<BodyView>,
    /// Where each line of the body's text starts and ends.
    pub body_lines: Vec<std::ops::Range<usize>>,
    /// The request of the file the preview is for, and what it would send.
    pub request: Option<usize>,
    pub preview: Option<Result<HttpPreview, String>>,
    pub pane: Pane,
    pub error: Option<String>,
    /// The document and revision last read.
    read_for: Option<(DocumentId, u64)>,
    stale: bool,
    visible: bool,
    /// Reads, for tests: nothing is read while hidden.
    pub reads: u64,
}

impl HttpRequestsView {
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Follow the window's visibility and the active document. Reads only
    /// while shown, and only when something changed.
    pub fn follow(&mut self, ide: &Ide, shown: bool, active: Option<DocumentId>) {
        if shown && !self.visible {
            self.stale = true;
        }
        self.visible = shown;
        if !shown {
            return;
        }
        let now = active.and_then(|d| Some((d, ide.document(d)?.revision().0)));
        if now != self.read_for {
            self.stale = true;
        }
        if self.stale {
            self.stale = false;
            self.read_for = now;
            self.read(ide, active);
        }
    }

    fn read(&mut self, ide: &Ide, active: Option<DocumentId>) {
        // Keep the last `.http` file while another kind of document is
        // active (the window is often used beside the response).
        if let Some(doc) = active {
            match ide.http_requests(doc) {
                Some(view) => self.file = Some((doc, view)),
                None if self.file.as_ref().is_some_and(|(d, _)| *d == doc) => self.file = None,
                None => {}
            }
        }
        if let Some((doc, _)) = &self.file
            && ide.document(*doc).is_none()
        {
            self.file = None;
        }
        if self.request.is_some_and(|i| {
            self.file
                .as_ref()
                .is_none_or(|(_, f)| i >= f.requests.len())
        }) {
            self.request = None;
            self.preview = None;
        }
        let (envs, errors) = ide.http_environments(self.file.as_ref().map(|(d, _)| *d));
        self.environments = envs;
        self.environment_errors = errors;
        self.selected_environment = ide.selected_http_environment().map(str::to_owned);
        let mut history = ide.http_history();
        history.reverse();
        self.history = history;
        // Show the newest exchange when none is chosen (or it was
        // cleared); the chosen one again when it finished.
        let keep = self
            .exchange
            .filter(|id| self.history.iter().any(|e| e.id == *id))
            .or_else(|| self.history.first().map(|e| e.id));
        self.exchange = keep;
        self.exchange_data = keep.and_then(|id| ide.http_exchange(id));
        self.body = keep.and_then(|id| ide.http_response_view(id));
        self.body_lines = self
            .body
            .as_ref()
            .map_or_else(Vec::new, |b| line_ranges(&b.text));
        if let Some(i) = self.request {
            self.preview = self
                .file
                .as_ref()
                .map(|(d, _)| ide.http_request_preview(*d, i));
        }
        self.reads += 1;
    }

    /// Show exchange `id` below.
    pub fn select_exchange(&mut self, ide: &Ide, id: HttpExchangeId) {
        self.exchange = Some(id);
        self.exchange_data = ide.http_exchange(id);
        self.body = ide.http_response_view(id);
        self.body_lines = self
            .body
            .as_ref()
            .map_or_else(Vec::new, |b| line_ranges(&b.text));
        if self.pane == Pane::Preview {
            self.pane = Pane::Response;
        }
    }

    /// Show what request `index` of the file would send. Sends nothing.
    pub fn preview(&mut self, ide: &Ide, index: usize) {
        self.request = Some(index);
        self.preview = self
            .file
            .as_ref()
            .map(|(d, _)| ide.http_request_preview(*d, index));
        self.pane = Pane::Preview;
    }

    /// Send request `index` of the file (the person asked).
    pub fn send(&mut self, ide: &mut Ide, index: usize) {
        let Some((doc, _)) = &self.file else {
            self.error = Some("Open an .http file to send its requests.".into());
            return;
        };
        match ide.send_http_request(*doc, index) {
            Ok(id) => {
                self.error = None;
                self.exchange = Some(id);
                self.pane = Pane::Response;
            }
            Err(e) => self.error = Some(e),
        }
        self.stale = true;
    }

    pub fn cancel(&mut self, ide: &mut Ide, id: HttpExchangeId) {
        self.error = ide.cancel_http_request(id).err();
        self.stale = true;
    }

    pub fn select_environment(&mut self, ide: &mut Ide, name: Option<&str>) {
        ide.select_http_environment(name);
        self.stale = true;
    }

    pub fn clear_history(&mut self, ide: &mut Ide) {
        ide.clear_http_history();
        self.exchange = None;
        self.stale = true;
    }

    /// The `curl` command for request `index`, secrets masked.
    pub fn curl(&self, ide: &Ide, index: usize) -> Result<String, String> {
        let (doc, _) = self.file.as_ref().ok_or("no .http file is open")?;
        ide.http_request_preview(*doc, index).map(|p| p.curl)
    }

    pub fn export(&mut self, ide: &Ide, id: HttpExchangeId, dest: &std::path::Path) {
        self.error = ide.export_http_exchange(id, dest).err();
    }
}

/// The lines of `text`: byte ranges without their line ends.
pub fn line_ranges(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            let end = if i > start && text.as_bytes()[i - 1] == b'\r' {
                i - 1
            } else {
                i
            };
            out.push(start..end);
            start = i + 1;
        }
    }
    if start < text.len() || out.is_empty() {
        out.push(start..text.len());
    }
    out
}

/// The request of `file` whose block holds 0-based `line`: the last one
/// starting at or before it.
pub fn request_at(file: &HttpFileView, line: usize) -> Option<usize> {
    file.requests
        .iter()
        .rev()
        .find(|r| r.line <= line)
        .map(|r| r.index)
}

/// A request's label: its name, else method and URL.
pub fn request_label(name: Option<&str>, method: &str, url: &str) -> String {
    match name {
        Some(n) if !n.trim().is_empty() => format!("{n} · {method} {url}"),
        _ => format!("{method} {url}"),
    }
}

/// A byte count as people read it.
pub fn size_text(bytes: usize) -> String {
    const KIB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KIB {
        format!("{bytes} B")
    } else if b < KIB * KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{:.1} MiB", b / (KIB * KIB))
    }
}

pub fn elapsed_text(d: Duration) -> String {
    if d < Duration::from_secs(1) {
        format!("{} ms", d.as_millis())
    } else {
        format!("{:.2} s", d.as_secs_f64())
    }
}

/// The reason phrase of a status code, for the common ones.
pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

/// How a status reads: success, redirect or client/server error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusClass {
    Success,
    Redirect,
    Error,
    Other,
}

pub fn status_class(status: u16) -> StatusClass {
    match status {
        200..=299 => StatusClass::Success,
        300..=399 => StatusClass::Redirect,
        400..=599 => StatusClass::Error,
        _ => StatusClass::Other,
    }
}

/// One history row: state, status, time and size after the request.
pub fn history_text(e: &HttpHistoryEntry) -> String {
    let what = request_label(e.name.as_deref(), &e.method, &e.url);
    let state = match &e.state {
        HttpState::Sending => "sending…".to_owned(),
        HttpState::Done => {
            let mut t = e
                .status
                .map(|s| format!("{s} {}", reason(s)).trim_end().to_owned())
                .unwrap_or_else(|| "done".into());
            if let Some(d) = e.elapsed {
                t.push_str(&format!(" · {}", elapsed_text(d)));
            }
            if let Some(n) = e.size {
                t.push_str(&format!(" · {}", size_text(n)));
            }
            t
        }
        HttpState::Failed(why) => format!("failed: {why}"),
        HttpState::Cancelled => "cancelled".to_owned(),
    };
    format!("{what}: {state}")
}

/// The response's first line and its notes (redirects followed or not,
/// a body cut by the bound).
pub fn outcome_lines(x: &Exchange) -> Vec<String> {
    match &x.outcome {
        Outcome::Response(r) => {
            let mut lines = vec![
                format!(
                    "{} {} · {} · {}",
                    r.status,
                    reason(r.status),
                    elapsed_text(x.elapsed),
                    size_text(r.body.len())
                )
                .replace("  ", " "),
            ];
            for redirect in &r.redirects {
                lines.push(format!(
                    "Redirected ({}) to {}",
                    redirect.status, redirect.to
                ));
            }
            if let Some(why) = &r.not_followed {
                lines.push(format!("Redirect not followed: {why}"));
            }
            if r.truncated {
                lines.push("Only the start of the body was read.".into());
            }
            lines
        }
        Outcome::Failed(why) => vec![format!("Failed: {why}")],
        Outcome::Cancelled => vec!["Cancelled".into()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::http_client::HttpRequestItem;

    fn item(index: usize, line: usize) -> HttpRequestItem {
        HttpRequestItem {
            index,
            name: None,
            method: "GET".into(),
            url: "https://example.com/".into(),
            line,
        }
    }

    #[test]
    fn the_request_at_a_line_is_the_last_one_starting_before_it() {
        let file = HttpFileView {
            requests: vec![item(0, 2), item(1, 8)],
            problems: Vec::new(),
            truncated: false,
        };
        assert_eq!(request_at(&file, 0), None);
        assert_eq!(request_at(&file, 2), Some(0));
        assert_eq!(request_at(&file, 7), Some(0));
        assert_eq!(request_at(&file, 30), Some(1));
    }

    #[test]
    fn body_lines_are_cut_at_line_ends() {
        let text = "a\r\nbc\n\nd";
        let lines: Vec<&str> = line_ranges(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(lines, ["a", "bc", "", "d"]);
        assert_eq!(line_ranges("").len(), 1);
    }

    #[test]
    fn sizes_times_and_statuses_read_as_people_say_them() {
        assert_eq!(size_text(12), "12 B");
        assert_eq!(size_text(2048), "2.0 KiB");
        assert_eq!(size_text(3 * 1024 * 1024), "3.0 MiB");
        assert_eq!(elapsed_text(Duration::from_millis(42)), "42 ms");
        assert_eq!(elapsed_text(Duration::from_millis(1500)), "1.50 s");
        assert_eq!(status_class(204), StatusClass::Success);
        assert_eq!(status_class(302), StatusClass::Redirect);
        assert_eq!(status_class(503), StatusClass::Error);
        assert_eq!(
            request_label(Some("Create"), "POST", "https://x/"),
            "Create · POST https://x/"
        );
        assert_eq!(request_label(None, "GET", "https://x/"), "GET https://x/");
    }
}
