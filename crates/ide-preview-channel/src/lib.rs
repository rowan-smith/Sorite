//! The channel between the native workbench and an isolated preview host
//! (ADR 0044 section 5), and the page the host serves.
//!
//! A preview host is a separate process that owns one WebView. It has no
//! access to the core: everything it shows arrives over this channel, and
//! everything it may say is listed in [`FromHost`]. The channel is:
//!
//! * **typed**: two closed enums, unknown fields refused;
//! * **versioned**: the host's first message is [`FromHost::Hello`] with
//!   [`VERSION`]; any other version ends the host;
//! * **bounded**: every line, string and number has a stated limit
//!   ([`Limits`]), and the workbench limits how often the host may speak
//!   ([`RateLimit`]). A host that breaks a limit is ended, not trusted again.
//!
//! The wire is JSON, one message per line, over the host's standard input
//! and output. Nothing here depends on a toolkit or a browser engine, so
//! the rules are tested and fuzzed with the workspace.
//!
//! [`page`] holds the preview page: its content policy, its theme and the
//! small first-party script that reports clicks and links. [`panel`]
//! holds the same host's second use: an extension's web panel (NF-022),
//! one host process per extension, never shared.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

pub mod page;
pub mod panel;

/// The channel version both sides must speak.
pub const VERSION: u32 = 2;

/// The limits of the channel. Every one is enforced on decode.
#[derive(Debug)]
pub struct Limits;

impl Limits {
    /// The largest page body the workbench sends (the core's rendered
    /// Markdown; the core itself cuts large documents first).
    pub const MAX_HTML: usize = 2 * 1024 * 1024;
    /// The longest line to the host: a page body JSON-escaped, plus the
    /// theme. Escaping can at most double plain text.
    pub const MAX_TO_HOST_LINE: usize = 2 * Self::MAX_HTML + 64 * 1024;
    /// The longest line from the host.
    pub const MAX_FROM_HOST_LINE: usize = 4 * 1024;
    /// The longest link destination or anchor the host may report.
    pub const MAX_LINK: usize = 2 * 1024;
    /// The longest explanation the host may give (sandbox state, failure).
    pub const MAX_REASON: usize = 1024;
    /// The largest window side, in physical pixels.
    pub const MAX_SIDE: u32 = 16_384;
    /// Messages a second the host may send, on average.
    pub const MESSAGES_PER_SECOND: u32 = 60;
    /// Messages the host may send at once before the average applies.
    pub const BURST: u32 = 120;
    /// Messages to the host waiting to be written: at most one of each
    /// kind ([`Outbox`]).
    pub const QUEUE: usize = 9;
    /// The largest message the workbench gives a panel's page.
    pub const MAX_TO_PANEL: usize = 64 * 1024;
    /// The largest message a panel's page may send; the rest of a host's
    /// line is the envelope. A longer one is dropped by the host.
    pub const MAX_FROM_PANEL: usize = 3 * 1024;
}

/// What the workbench tells a preview host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", deny_unknown_fields)]
pub enum ToHost {
    /// Show this page body (inert HTML from the core) with this theme.
    /// `generation` comes back in [`FromHost::Ready`].
    Show {
        generation: u64,
        html: String,
        theme: page::Theme,
        /// The block to bring into view once shown.
        reveal: Option<u64>,
    },
    /// Bring a block (by the source offset in its `data-src`) or a heading
    /// (by its anchor) into view, and mark a block as the caret's.
    Reveal { target: Target },
    /// Where the preview goes: inside the workbench window `parent` (an
    /// X11 window id) at this rectangle, or in a window of its own beside
    /// the workbench when `parent` is `None`. Physical pixels.
    Place {
        parent: Option<u64>,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    /// Show or hide the preview without ending the host.
    Visible { shown: bool },
    /// Take the keyboard focus (the workbench handed it over).
    Focus,
    /// Answer with [`FromHost::Pong`]; a host that does not is hung.
    Ping { n: u64 },
    /// A panel host (started with `--panel`): show this document, the
    /// extension's own, under the panel's content policy
    /// ([`panel::POLICY`]). Ignored by a preview host.
    Panel { generation: u64, html: String },
    /// A panel host: hand this text to the page's `message` listeners.
    /// The newest waiting one replaces an older one ([`Outbox`]).
    PanelMessage { data: String },
}

/// Something a page can be asked to bring into view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "k", deny_unknown_fields)]
pub enum Target {
    Block { src: u64 },
    Anchor { id: String },
}

/// What a preview host may tell the workbench. Nothing else is accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", deny_unknown_fields)]
pub enum FromHost {
    /// The first message: the channel version and whether the page's
    /// processes run under an enforced sandbox. With [`Sandbox::Refused`]
    /// the host loads nothing and waits to be ended.
    Hello { version: u32, sandbox: Sandbox },
    /// The page of this generation is shown.
    Ready { generation: u64 },
    /// A block was clicked: move the caret to its source offset.
    Clicked { src: u64 },
    /// A link was activated: the destination as written in the document.
    Link { dest: String },
    /// The page has no heading with this anchor.
    NoAnchor { id: String },
    /// The person pressed Escape in the preview: give the focus back.
    FocusReturn,
    /// The answer to [`ToHost::Ping`].
    Pong { n: u64 },
    /// A panel's page said this (at most [`Limits::MAX_FROM_PANEL`]
    /// bytes). Opaque to the workbench: it is handed to the panel's
    /// owner, never shown, run or parsed as anything but data.
    PanelMessage { data: String },
}

/// Whether the page's processes are sandboxed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "s", deny_unknown_fields)]
pub enum Sandbox {
    /// Enforced, and how (for the record and the ledger).
    Enforced { how: String },
    /// It could not be established: why, and how to fix it.
    Refused { reason: String },
}

/// Why a message was not accepted. Any of these ends the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Violation {
    TooLong { limit: usize, got: usize },
    Malformed(String),
    OutOfBounds(&'static str),
    WrongVersion(u32),
    TooFrequent,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLong { limit, got } => write!(f, "a message of {got} bytes (limit {limit})"),
            Self::Malformed(e) => write!(f, "a malformed message ({e})"),
            Self::OutOfBounds(what) => write!(f, "{what} out of bounds"),
            Self::WrongVersion(v) => write!(f, "channel version {v} (expected {VERSION})"),
            Self::TooFrequent => write!(f, "more messages than the rate limit allows"),
        }
    }
}

/// Whether a short text a host reports is acceptable: bounded and free of
/// control characters (it may be shown or logged).
fn plain(text: &str, limit: usize) -> bool {
    text.len() <= limit && !text.chars().any(char::is_control)
}

impl FromHost {
    /// Read one line from a host. Refuses anything over
    /// [`Limits::MAX_FROM_HOST_LINE`], any unknown message or field, and
    /// any value out of its bounds.
    pub fn decode(line: &str) -> Result<Self, Violation> {
        let line = line.strip_suffix('\n').unwrap_or(line);
        if line.len() > Limits::MAX_FROM_HOST_LINE {
            return Err(Violation::TooLong {
                limit: Limits::MAX_FROM_HOST_LINE,
                got: line.len(),
            });
        }
        let message: Self =
            serde_json::from_str(line).map_err(|e| Violation::Malformed(e.to_string()))?;
        message.check()?;
        Ok(message)
    }

    fn check(&self) -> Result<(), Violation> {
        match self {
            Self::Hello {
                sandbox: Sandbox::Enforced { how: text } | Sandbox::Refused { reason: text },
                ..
            } => {
                if !plain_lines(text, Limits::MAX_REASON) {
                    return Err(Violation::OutOfBounds("the sandbox explanation"));
                }
            }
            Self::Link { dest } if !plain(dest, Limits::MAX_LINK) || dest.is_empty() => {
                return Err(Violation::OutOfBounds("the link"));
            }
            Self::NoAnchor { id } if !plain(id, Limits::MAX_LINK) => {
                return Err(Violation::OutOfBounds("the anchor"));
            }
            Self::PanelMessage { data } if data.len() > Limits::MAX_FROM_PANEL => {
                return Err(Violation::TooLong {
                    limit: Limits::MAX_FROM_PANEL,
                    got: data.len(),
                });
            }
            _ => {}
        }
        Ok(())
    }

    /// One line for the wire.
    pub fn encode(&self) -> String {
        let mut line = serde_json::to_string(self).unwrap_or_default();
        line.push('\n');
        line
    }
}

/// Like [`plain`], but line breaks are allowed (instructions).
fn plain_lines(text: &str, limit: usize) -> bool {
    text.len() <= limit && !text.chars().any(|c| c.is_control() && c != '\n')
}

impl ToHost {
    /// One line for the wire, refusing a page over [`Limits::MAX_HTML`]
    /// or a placement out of bounds (the workbench's own mistake, caught
    /// before it reaches the host).
    pub fn encode(&self) -> Result<String, Violation> {
        self.check()?;
        let mut line =
            serde_json::to_string(self).map_err(|e| Violation::Malformed(e.to_string()))?;
        line.push('\n');
        Ok(line)
    }

    /// Read one line in the host. The same limits as [`ToHost::encode`].
    pub fn decode(line: &str) -> Result<Self, Violation> {
        let line = line.strip_suffix('\n').unwrap_or(line);
        if line.len() > Limits::MAX_TO_HOST_LINE {
            return Err(Violation::TooLong {
                limit: Limits::MAX_TO_HOST_LINE,
                got: line.len(),
            });
        }
        let message: Self =
            serde_json::from_str(line).map_err(|e| Violation::Malformed(e.to_string()))?;
        message.check()?;
        Ok(message)
    }

    fn check(&self) -> Result<(), Violation> {
        match self {
            Self::Show { html, theme, .. } => {
                if html.len() > Limits::MAX_HTML {
                    return Err(Violation::TooLong {
                        limit: Limits::MAX_HTML,
                        got: html.len(),
                    });
                }
                theme.check()?;
            }
            Self::Panel { html, .. } if html.len() > Limits::MAX_HTML => {
                return Err(Violation::TooLong {
                    limit: Limits::MAX_HTML,
                    got: html.len(),
                });
            }
            Self::PanelMessage { data } if data.len() > Limits::MAX_TO_PANEL => {
                return Err(Violation::TooLong {
                    limit: Limits::MAX_TO_PANEL,
                    got: data.len(),
                });
            }
            Self::Reveal {
                target: Target::Anchor { id },
            } if !plain(id, Limits::MAX_LINK) => {
                return Err(Violation::OutOfBounds("the anchor"));
            }
            Self::Place {
                width,
                height,
                x,
                y,
                ..
            } => {
                let side = i64::from(Limits::MAX_SIDE);
                if *width == 0
                    || *height == 0
                    || *width > Limits::MAX_SIDE
                    || *height > Limits::MAX_SIDE
                    || i64::from(*x).abs() > side
                    || i64::from(*y).abs() > side
                {
                    return Err(Violation::OutOfBounds("the placement"));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether a full queue may drop this message for a newer one.
    pub fn replaceable(&self) -> bool {
        matches!(
            self,
            Self::Place { .. } | Self::Reveal { .. } | Self::Ping { .. }
        )
    }
}

/// Read one line of at most `limit` bytes (newline included in the count
/// once). `Ok(None)` at the end of input; `Err` for a longer line, input
/// that ends inside a line, or bytes that are not UTF-8. Never buffers
/// more than `limit` bytes of one line.
pub fn read_line(
    input: &mut impl std::io::BufRead,
    limit: usize,
) -> Result<Option<String>, Violation> {
    let mut line = Vec::new();
    loop {
        let buf = input
            .fill_buf()
            .map_err(|e| Violation::Malformed(e.to_string()))?;
        if buf.is_empty() {
            return if line.is_empty() {
                Ok(None)
            } else {
                Err(Violation::Malformed("input ended inside a message".into()))
            };
        }
        let (take, done) = match buf.iter().position(|b| *b == b'\n') {
            Some(at) => (at + 1, true),
            None => (buf.len(), false),
        };
        let content = line.len() + take - usize::from(done);
        if content > limit {
            return Err(Violation::TooLong {
                limit,
                got: content,
            });
        }
        line.extend_from_slice(&buf[..take]);
        input.consume(take);
        if done {
            line.pop();
            return String::from_utf8(line)
                .map(Some)
                .map_err(|_| Violation::Malformed("a message that is not UTF-8".into()));
        }
    }
}

/// Messages waiting for the host. Bounded by coalescing: a newer message
/// of the same kind replaces a waiting one (only the latest page,
/// placement, scroll target and visibility matter), so at most one of
/// each kind waits and nothing a person did is lost to a slow host.
#[derive(Debug, Default)]
pub struct Outbox {
    waiting: std::collections::VecDeque<ToHost>,
}

impl Outbox {
    pub fn push(&mut self, message: ToHost) {
        let kind = std::mem::discriminant(&message);
        self.waiting.retain(|m| std::mem::discriminant(m) != kind);
        self.waiting.push_back(message);
        debug_assert!(self.waiting.len() <= Limits::QUEUE);
    }

    pub fn pop(&mut self) -> Option<ToHost> {
        self.waiting.pop_front()
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

/// How a host's scheme handler answers one request from its engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemeAnswer {
    /// 200 for the one served address, else 404.
    pub status: u16,
    /// Whether the body is the served page (else it is empty).
    pub page: bool,
    /// Headers on every answer, the 404 included: the page's content
    /// policy, no caching, HTML.
    pub headers: [(&'static str, &'static str); 3],
}

/// The scheme handler's decision (NF-025): the page is served only at the
/// exact address it was loaded from. Any other address on the scheme (a
/// different path, a query, a fragment, another case or an encoded form)
/// gets an empty 404 that still carries the content policy.
pub fn scheme_answer(asked: &str, serves: &str, policy: &'static str) -> SchemeAnswer {
    let page = asked == serves;
    SchemeAnswer {
        status: if page { 200 } else { 404 },
        page,
        headers: [
            ("Content-Type", "text/html; charset=utf-8"),
            ("Content-Security-Policy", policy),
            ("Cache-Control", "no-store"),
        ],
    }
}

/// Checks the first message of a host.
pub fn accept_hello(message: &FromHost) -> Result<&Sandbox, Violation> {
    match message {
        FromHost::Hello { version, sandbox } if *version == VERSION => Ok(sandbox),
        FromHost::Hello { version, .. } => Err(Violation::WrongVersion(*version)),
        _ => Err(Violation::Malformed(
            "the first message is not a greeting".into(),
        )),
    }
}

/// A token bucket: [`Limits::BURST`] messages at once, then
/// [`Limits::MESSAGES_PER_SECOND`] on average. The clock is passed in, so
/// it is tested without waiting.
#[derive(Debug, Clone)]
pub struct RateLimit {
    tokens: f64,
    last: Instant,
    per_second: f64,
    burst: f64,
}

impl RateLimit {
    pub fn new(now: Instant) -> Self {
        Self::with(now, Limits::MESSAGES_PER_SECOND, Limits::BURST)
    }

    pub fn with(now: Instant, per_second: u32, burst: u32) -> Self {
        Self {
            tokens: f64::from(burst),
            last: now,
            per_second: f64::from(per_second),
            burst: f64::from(burst),
        }
    }

    /// Take one message; `Err` when the host speaks faster than allowed.
    pub fn take(&mut self, now: Instant) -> Result<(), Violation> {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + elapsed * self.per_second).min(self.burst);
        if self.tokens < 1.0 {
            return Err(Violation::TooFrequent);
        }
        self.tokens -= 1.0;
        Ok(())
    }
}

/// How long the workbench waits for a host, and how long a hidden preview
/// keeps its host.
#[derive(Debug)]
pub struct Timing;

impl Timing {
    /// From start to [`FromHost::Hello`].
    pub const HELLO: Duration = Duration::from_secs(10);
    /// From a page sent to [`FromHost::Ready`].
    pub const READY: Duration = Duration::from_secs(15);
    /// Between pings while a preview is shown.
    pub const PING_EVERY: Duration = Duration::from_secs(2);
    /// A ping not answered within this is a hung host.
    pub const PONG: Duration = Duration::from_secs(5);
    /// A preview hidden this long ends its host (never kept warm).
    pub const HIDDEN: Duration = Duration::from_secs(60);
    /// Asked to end (its input closed), a host gets this long before it
    /// is killed.
    pub const END: Duration = Duration::from_millis(500);
}

#[cfg(test)]
mod tests;
