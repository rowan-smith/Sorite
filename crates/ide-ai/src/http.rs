//! HTTP and server-sent-events plumbing shared by the adapters.
//!
//! Requests go through the one outbound client (`ide_process::outbound`,
//! PF-012): one client per request (so cancelling shuts down exactly that
//! connection), no redirects, HTTPS unless loopback. Here: bounded lines
//! and bounded totals, and error classification into [`AiError`] variants
//! the UI can explain.

use std::io::{BufRead, BufReader, Read};

use ide_process::outbound;
use serde_json::Value;

use crate::endpoint::{Endpoint, Secret};
use crate::openai::Timeouts;
use crate::{AiError, CancelToken};

/// Longest single server-sent-events line accepted.
pub const MAX_EVENT_LINE_BYTES: usize = 64 * 1024;
/// Total bytes accepted from one streaming response, including framing.
pub const MAX_STREAM_BYTES: usize = 8 * 1024 * 1024;
/// Largest error or catalog body read.
pub const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

/// A provider request through the one outbound client
/// ([`ide_process::outbound`]): no redirects, HTTPS unless the configured
/// endpoint is a loopback server, the adapter's time limits.
pub(crate) fn request(
    method: outbound::Method,
    endpoint: &Endpoint,
    url: &str,
    timeouts: Timeouts,
) -> outbound::Request {
    outbound::Request::new(outbound::Purpose::AiProvider, "ai", method, url)
        .loopback_http(endpoint.is_loopback())
        .timeouts(outbound::Timeouts {
            connect: Some(timeouts.connect),
            response: Some(timeouts.response),
            per_read: Some(timeouts.per_read),
            ..outbound::Timeouts::default()
        })
}

/// Send `request`; `cancel` shuts its connection down, so a blocked
/// connect, header wait or body read returns at once.
pub(crate) fn send(
    request: outbound::Request,
    body: Option<&[u8]>,
    cancel: &CancelToken,
    secret: Option<&Secret>,
) -> Result<outbound::Response, AiError> {
    let call = outbound::prepare(request).map_err(|err| network_error(&err, cancel, secret))?;
    let canceller = call.canceller();
    cancel.on_cancel(move || canceller.cancel());
    call.send(body)
        .map_err(|err| network_error(&err, cancel, secret))
}

pub(crate) fn scrub(secret: Option<&Secret>, text: String) -> String {
    match secret {
        Some(secret) => secret.scrub(&text),
        None => text,
    }
}

/// Map a transport error. Cancellation wins over whatever the closed
/// socket reported.
pub(crate) fn network_error(
    err: &outbound::OutboundError,
    cancel: &CancelToken,
    secret: Option<&Secret>,
) -> AiError {
    if cancel.is_cancelled() {
        return AiError::Cancelled;
    }
    let text = scrub(secret, err.to_string());
    match err {
        outbound::OutboundError::Timeout(_) => AiError::Timeout(text),
        outbound::OutboundError::Refused(_) => AiError::NotConfigured(text),
        _ => AiError::Network(text),
    }
}

pub(crate) fn io_error(
    err: &std::io::Error,
    cancel: &CancelToken,
    secret: Option<&Secret>,
) -> AiError {
    if cancel.is_cancelled() {
        return AiError::Cancelled;
    }
    let text = scrub(secret, err.to_string());
    if matches!(
        err.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ) || text.to_ascii_lowercase().contains("timeout")
        || text.to_ascii_lowercase().contains("timed out")
    {
        AiError::Timeout(text)
    } else {
        AiError::Network(text)
    }
}

/// Read a non-streaming body, bounded.
pub(crate) fn read_body(reader: &mut dyn Read, limit: usize) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    reader.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(std::io::Error::other(format!(
            "response body exceeded {limit} bytes"
        )));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Read an error body, bounded, keeping whatever arrived before a read
/// failure (servers often close early or misstate the length).
pub(crate) fn read_error_body(reader: &mut dyn Read) -> String {
    let mut bytes = Vec::new();
    let _ = reader.take(16 * 1024).read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Turn a non-2xx status and its body into an error. Both OpenAI and
/// Anthropic put a human message at `error.message`; Anthropic adds
/// `error.type`.
pub(crate) fn status_error(status: u16, body: &str, secret: Option<&Secret>) -> AiError {
    if (300..400).contains(&status) {
        return AiError::Http {
            status,
            message: "the provider redirected the request; redirects are not followed".into(),
        };
    }
    let parsed = serde_json::from_str::<Value>(body).ok();
    let message = parsed
        .as_ref()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| body.chars().take(200).collect());
    let kind = parsed
        .as_ref()
        .and_then(|v| v["error"]["type"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let message = scrub(secret, message);
    classify(status, &kind, message)
}

/// Classify by status, refined by an Anthropic-style error type.
pub(crate) fn classify(status: u16, kind: &str, message: String) -> AiError {
    match (status, kind) {
        (401 | 403, _) | (_, "authentication_error" | "permission_error") => AiError::Auth(message),
        (429, _) | (_, "rate_limit_error") => AiError::RateLimited(message),
        (404, _) | (_, "not_found_error") => AiError::ModelUnavailable(message),
        (408 | 504, _) | (_, "timeout_error") => AiError::Timeout(message),
        (500 | 502 | 503 | 529, _) | (_, "overloaded_error" | "api_error") => {
            AiError::Unavailable(message)
        }
        _ => AiError::Http { status, message },
    }
}

/// A server-sent-events reader with bounded lines and total size.
pub(crate) struct SseReader<R: Read> {
    reader: BufReader<R>,
    total: usize,
    line: String,
}

/// One meaningful SSE line.
pub(crate) enum SseLine<'a> {
    Data(&'a str),
    /// Event names, comments, ids, retries and blank separators. Event
    /// names are not needed: both APIs repeat the kind in the data.
    Other,
}

impl<R: Read> SseReader<R> {
    pub(crate) fn new(reader: R) -> Self {
        Self {
            reader: BufReader::new(reader),
            total: 0,
            line: String::new(),
        }
    }

    /// The next line, or `None` at the end of the stream.
    pub(crate) fn next_line(
        &mut self,
        cancel: &CancelToken,
        secret: Option<&Secret>,
    ) -> Result<Option<SseLine<'_>>, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        self.line.clear();
        // Bounded: a server that never sends a newline cannot make us
        // buffer without limit.
        let read = (&mut self.reader)
            .take(MAX_EVENT_LINE_BYTES as u64 + 1)
            .read_line(&mut self.line)
            .map_err(|err| io_error(&err, cancel, secret))?;
        if read == 0 {
            return Ok(None);
        }
        if read > MAX_EVENT_LINE_BYTES
            || (read == MAX_EVENT_LINE_BYTES && !self.line.ends_with('\n'))
        {
            return Err(AiError::Protocol(format!(
                "event line too long (over {MAX_EVENT_LINE_BYTES} bytes)"
            )));
        }
        self.total = self.total.saturating_add(read);
        if self.total > MAX_STREAM_BYTES {
            return Err(AiError::Protocol(format!(
                "response stream exceeded {MAX_STREAM_BYTES} bytes"
            )));
        }
        let line = self.line.trim_end_matches(['\r', '\n']);
        Ok(Some(if let Some(data) = line.strip_prefix("data:") {
            SseLine::Data(data.trim())
        } else {
            SseLine::Other
        }))
    }
}

pub(crate) fn parse_event(data: &str) -> Result<Value, AiError> {
    serde_json::from_str(data).map_err(|err| AiError::Protocol(format!("invalid event: {err}")))
}
