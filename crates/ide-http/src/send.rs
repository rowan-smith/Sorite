//! Sending a resolved request through the IDE's one outbound client.

use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use ide_process::outbound::{self, Canceller, Method, OutboundError, Purpose, Timeouts};

use crate::resolve::{Redactor, Resolved, is_credential_header};

/// Largest response body read, in bytes; the rest is not read.
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
/// Same-origin redirects followed for one request.
pub const MAX_REDIRECTS: usize = 5;
/// Waiting for the response, and between two reads of its body, unless
/// the request says `# @timeout`.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
/// Connecting.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Request body bytes kept for showing what was sent.
pub const MAX_SHOWN_REQUEST_BODY: usize = 64 * 1024;
/// The caller named in the outbound log.
pub const CALLER: &str = "sorite.http";

/// Cancels a request from another thread, at any point.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<Mutex<CancelState>>);

#[derive(Debug, Default)]
struct CancelState {
    cancelled: bool,
    canceller: Option<Canceller>,
    /// Wakes [`send`] waiting for its connection thread.
    waiting: Option<Sender<Done>>,
}

impl Cancel {
    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.cancelled = true;
        if let Some(canceller) = state.canceller.take() {
            canceller.cancel();
        }
        if let Some(waiting) = state.waiting.take() {
            let _ = waiting.send(Done::Cancelled);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .cancelled
    }

    /// Arm with the current call's canceller, so that cancelling shuts
    /// its connection down; false when already cancelled (do not send).
    pub fn arm(&self, canceller: Canceller) -> bool {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if state.cancelled {
            return false;
        }
        state.canceller = Some(canceller);
        true
    }

    /// Wake `waiting` when cancelled; false when already cancelled.
    fn wake_on_cancel(&self, waiting: Sender<Done>) -> bool {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if state.cancelled {
            return false;
        }
        state.waiting = Some(waiting);
        true
    }
}

enum Done {
    Finished(Outcome),
    Cancelled,
}

/// Connection threads whose request was cancelled but whose connection
/// the operating system has not let go yet.
static LINGERING: AtomicUsize = AtomicUsize::new(0);

/// Connection threads of cancelled requests that are still waiting for
/// their connection to end. Shutting a connection down wakes a blocked
/// read at once on Linux and macOS, but Windows only ends it when the
/// server closes or a timeout passes, so [`send`] returns as soon as it is
/// cancelled and leaves the thread to end there. Callers that bound their
/// requests count these as still running.
pub fn lingering() -> usize {
    LINGERING.load(Ordering::SeqCst)
}

#[derive(Default)]
struct Slot {
    finished: bool,
    abandoned: bool,
}

/// What was sent, as shown and kept: secrets masked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentRequest {
    pub name: Option<String>,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// At most [`MAX_SHOWN_REQUEST_BODY`] bytes.
    pub body: Option<String>,
    pub body_bytes: usize,
}

/// A redirect that was followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub status: u16,
    /// Where it led (secrets masked).
    pub to: String,
}

/// A response, secrets masked in its headers and body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseData {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The body was longer than [`MAX_RESPONSE_BYTES`]; the rest was not
    /// read.
    pub truncated: bool,
    /// Until the (last) response's headers arrived.
    pub headers_after: Duration,
    pub redirects: Vec<Redirect>,
    /// A redirect shown rather than followed, and why.
    pub not_followed: Option<String>,
}

impl ResponseData {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Response(Box<ResponseData>),
    Failed(String),
    Cancelled,
}

/// One request and what came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exchange {
    pub sent: SentRequest,
    pub outcome: Outcome,
    pub started: SystemTime,
    pub elapsed: Duration,
}

/// The origin of a URL: scheme, host and port, lower case.
pub fn origin(url: &str) -> Option<(String, String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = outbound::host_of(url).to_ascii_lowercase();
    let port = match authority.rsplit_once(':') {
        Some((_, p)) if !p.contains(']') => p.parse().ok()?,
        _ => match scheme.as_str() {
            "https" => 443,
            "http" => 80,
            _ => return None,
        },
    };
    Some((scheme, host, port))
}

fn shown(request: &Resolved, redactor: &Redactor) -> SentRequest {
    SentRequest {
        name: request.name.clone(),
        method: request.method.as_str().to_owned(),
        url: redactor.text(&request.url),
        headers: request
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), redactor.header(k, v)))
            .collect(),
        body: request.body.as_ref().map(|b| {
            let mut end = b.len().min(MAX_SHOWN_REQUEST_BODY);
            while !b.is_char_boundary(end) {
                end -= 1;
            }
            redactor.text(&b[..end])
        }),
        body_bytes: request.body.as_ref().map_or(0, String::len),
    }
}

fn failure(error: &OutboundError, redactor: &Redactor) -> String {
    redactor.text(&error.to_string())
}

/// Send `request`, following same-origin redirects, and read the body up
/// to [`MAX_RESPONSE_BYTES`]. Blocks; run it off the owner thread.
pub fn send(request: &Resolved, cancel: &Cancel) -> Exchange {
    let redactor = request.redactor();
    let sent = shown(request, &redactor);
    let started = SystemTime::now();
    let clock = Instant::now();
    let outcome = cancellable(request, cancel, redactor, clock);
    Exchange {
        sent,
        outcome,
        started,
        elapsed: clock.elapsed(),
    }
}

/// Run the exchange on its own thread so that cancelling returns at once,
/// whatever the operating system does with the blocked connection.
fn cancellable(request: &Resolved, cancel: &Cancel, redactor: Redactor, clock: Instant) -> Outcome {
    let (tx, rx) = mpsc::channel();
    if !cancel.wake_on_cancel(tx.clone()) {
        return Outcome::Cancelled;
    }
    let slot = Arc::new(Mutex::new(Slot::default()));
    let worker_slot = Arc::clone(&slot);
    let (request_copy, worker_cancel) = (request.clone(), cancel.clone());
    let spawned = std::thread::Builder::new()
        .name("http-connection".into())
        .spawn(move || {
            let outcome = exchange(&request_copy, &worker_cancel, &redactor, clock);
            let mut slot = worker_slot.lock().unwrap_or_else(PoisonError::into_inner);
            slot.finished = true;
            if slot.abandoned {
                LINGERING.fetch_sub(1, Ordering::SeqCst);
            }
            drop(slot);
            let _ = tx.send(Done::Finished(outcome));
        });
    if let Err(e) = spawned {
        return Outcome::Failed(format!("could not start the connection: {e}"));
    }
    match rx.recv() {
        Ok(Done::Finished(outcome)) => outcome,
        Ok(Done::Cancelled) | Err(_) => {
            let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
            if !slot.finished {
                slot.abandoned = true;
                LINGERING.fetch_add(1, Ordering::SeqCst);
            }
            Outcome::Cancelled
        }
    }
}

fn exchange(request: &Resolved, cancel: &Cancel, redactor: &Redactor, clock: Instant) -> Outcome {
    let wait = request.timeout.unwrap_or(DEFAULT_TIMEOUT);
    let timeouts = Timeouts {
        connect: Some(CONNECT_TIMEOUT.min(wait)),
        response: Some(wait),
        per_read: Some(wait),
        body: None,
        global: None,
    };
    let mut url = request.url.clone();
    let mut method = request.method;
    let mut body = request.body.clone();
    let mut headers = request.headers.clone();
    let mut redirects = Vec::new();
    loop {
        if cancel.is_cancelled() {
            return Outcome::Cancelled;
        }
        let mut next = outbound::Request::new(Purpose::HttpClient, CALLER, method, &url)
            .loopback_http(true)
            .timeouts(timeouts)
            .user_agent(concat!("Sorite/", env!("CARGO_PKG_VERSION")));
        for (k, v) in &headers {
            next = next.header(k, v.clone());
        }
        let call = match outbound::prepare(next) {
            Ok(call) => call,
            Err(e) => return Outcome::Failed(failure(&e, redactor)),
        };
        if !cancel.arm(call.canceller()) {
            return Outcome::Cancelled;
        }
        let response = match call.send(body.as_deref().map(str::as_bytes)) {
            Ok(r) => r,
            Err(_) if cancel.is_cancelled() => return Outcome::Cancelled,
            Err(e) => return Outcome::Failed(failure(&e, redactor)),
        };
        let headers_after = clock.elapsed();
        let status = response.status();
        let mut not_followed = None;
        if matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some(location) = response.location()
        {
            let target = outbound::join(&url, location);
            if request.no_redirect {
                not_followed = Some(format!(
                    "Redirect to {} not followed (@no-redirect).",
                    redactor.text(&target)
                ));
            } else if origin(&target).is_none() || origin(&target) != origin(&url) {
                not_followed = Some(format!(
                    "Redirect to {} not followed: it leaves {}. Send a request to it explicitly if you trust it.",
                    redactor.text(&target),
                    origin(&url).map_or_else(String::new, |(s, h, p)| format!("{s}://{h}:{p}"))
                ));
            } else if redirects.len() >= MAX_REDIRECTS {
                not_followed = Some(format!(
                    "Redirect to {} not followed: more than {MAX_REDIRECTS} redirects.",
                    redactor.text(&target)
                ));
            } else {
                drop(response);
                redirects.push(Redirect {
                    status,
                    to: redactor.text(&target),
                });
                // 303, and 301/302 after anything but GET or HEAD, become
                // a GET without body, as browsers do.
                if status == 303
                    || (matches!(status, 301 | 302)
                        && !matches!(method, Method::Get | Method::Head))
                {
                    method = Method::Get;
                    body = None;
                    headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
                }
                url = target;
                continue;
            }
        }
        let response_headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(k, v)| {
                let value = if is_credential_header(k) {
                    redactor.header(k, v)
                } else {
                    redactor.text(v)
                };
                (k.clone(), value)
            })
            .collect();
        let mut reader = response.into_reader();
        let mut bytes = Vec::new();
        let mut chunk = vec![0u8; 64 * 1024];
        let mut truncated = false;
        loop {
            if cancel.is_cancelled() {
                return Outcome::Cancelled;
            }
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let room = MAX_RESPONSE_BYTES - bytes.len();
                    if n > room {
                        bytes.extend_from_slice(&chunk[..room]);
                        truncated = true;
                        break;
                    }
                    bytes.extend_from_slice(&chunk[..n]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) if cancel.is_cancelled() => return Outcome::Cancelled,
                Err(e) => {
                    let why = if e.kind() == std::io::ErrorKind::TimedOut
                        || e.to_string().to_ascii_lowercase().contains("timeout")
                    {
                        format!("the body stalled for {} s", wait.as_secs())
                    } else {
                        redactor.text(&e.to_string())
                    };
                    return Outcome::Failed(format!(
                        "HTTP {status}: reading the body failed after {} bytes: {why}",
                        bytes.len()
                    ));
                }
            }
        }
        return Outcome::Response(Box::new(ResponseData {
            status,
            headers: response_headers,
            body: redactor.bytes(&bytes),
            truncated,
            headers_after,
            redirects,
            not_followed,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_compare_scheme_host_and_port() {
        assert_eq!(
            origin("http://LocalHost:8080/a?b"),
            Some(("http".into(), "localhost".into(), 8080))
        );
        assert_eq!(origin("https://x.test/a"), origin("https://x.test:443/b"));
        assert_ne!(origin("http://x.test/a"), origin("https://x.test/a"));
        assert_eq!(origin("https://[::1]:9/x").map(|o| o.2), Some(9));
        assert_eq!(origin("ftp://x.test/"), None);
    }
}
