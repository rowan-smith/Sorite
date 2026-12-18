//! The HTTP development client (Phase 3 034).
//!
//! An `.http` file holds requests the person writes and sends one at a
//! time ([`parse`]). Values come from file variables and from the
//! selected environment, which registered providers supply ([`env`]);
//! values from a private environment file are secrets. [`resolve`] turns
//! a request block into a request, refusing anything undefined, and
//! remembers which values were secrets so that [`Redactor`] can mask them
//! wherever the request or its response is shown or kept. [`send`] sends
//! it through the IDE's one outbound client:
//!
//! - nothing is sent unless the person asks; opening or parsing a file
//!   never sends anything;
//! - only `https://`, and plain `http://` to a loopback host;
//! - redirects are followed only within the same origin (scheme, host,
//!   port), at most [`send::MAX_REDIRECTS`]; a redirect that leaves the
//!   origin is shown, not followed, so no header or body is forwarded to
//!   a host the person did not write;
//! - response bodies are read up to [`send::MAX_RESPONSE_BYTES`];
//! - a request can be cancelled at any point, including a stalled body;
//! - response handler scripts (`> {% ... %}`) are never run, and file
//!   includes (`< path`) are not read.

pub mod body;
pub mod env;
pub mod parse;
pub mod resolve;
pub mod send;

pub use env::{Environment, EnvironmentProvider, EnvironmentQuery, Registry, Variable};
pub use parse::{HttpFile, RequestBlock, parse};
pub use resolve::{MASK, Redactor, Resolved, resolve};
pub use send::{Cancel, Exchange, Outcome, ResponseData, send};

/// Whether `path` names an HTTP request file (`.http` or `.rest`).
pub fn is_request_file(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("http") || e.eq_ignore_ascii_case("rest"))
}
