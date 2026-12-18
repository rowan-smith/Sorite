//! Hosted version control services (Phase 3 037): pull requests on
//! GitHub, merge requests on GitLab, and the services like them.
//!
//! A hosted service is a **layer above a VCS provider**, not part of the
//! provider contract (`sorite.vcs.provider`): GitHub and GitLab sit on the
//! Git provider, which supplies the repository's remotes. This crate holds
//! the contract `sorite.vcs.hosting` ([`HostingProvider`]), its
//! [`Registry`], the neutral model of change requests, changed files,
//! comments and checks, the matching of a remote address to a service
//! instance ([`remote`]) and a unified patch reader ([`patch`]).
//!
//! Providers never touch the network, a credential or the workspace. They
//! **describe** each request ([`ApiRequest`]: method, path, plain headers,
//! JSON body) and **read** each answer ([`ApiResponse`]). The core sends
//! the request through the one outbound client, adds the person's token
//! from the credential store when they signed in, bounds the answer,
//! never follows a redirect, and masks the token in anything it shows.
//!
//! Reading is all a provider offers on its own. The only remote changes
//! are the [`Action`]s, and the core runs one only after the person saw
//! and confirmed exactly what will be sent. There is no action that
//! pushes, merges, closes, approves, deletes or publishes anything.

pub mod model;
pub mod patch;
pub mod provider;
pub mod registry;
pub mod remote;

pub use model::*;
pub use provider::{
    ApiRequest, ApiResponse, HostingError, HostingProvider, Method, next_page_from_header,
    next_page_from_link, status_error,
};
pub use registry::{Refusal, Registration, Registry};

use ide_contracts::{AccessClass, ContractVersion, Privilege, Sensitivity};

/// The hosting contract.
pub const CONTRACT_ID: &str = "sorite.vcs.hosting";
/// Version of [`HostingProvider`] this build implements.
pub const CONTRACT_VERSION: ContractVersion = ContractVersion::new(1, 0);
/// The owner part of first-party provider ids (`sorite.hosting/github`).
pub const BUILT_IN_EXTENSION: &str = "sorite.hosting";

/// Every provider method: it computes a request or reads an answer it
/// was given, and reads nothing else.
pub const PROVIDER_ACCESS: AccessClass = AccessClass::Query(Sensitivity::History);
/// What the core needs to send a provider's request: the network.
pub const NETWORK_ACCESS: AccessClass = AccessClass::Privileged(Privilege::Network);

/// Change requests kept from one page.
pub const MAX_PAGE_ITEMS: usize = 100;
/// Pages followed for one list.
pub const MAX_PAGES: u32 = 20;
/// Characters of a title, name, branch or label kept.
pub const MAX_SHORT: usize = 512;
/// Bytes of a description or comment kept.
pub const MAX_TEXT: usize = 64 * 1024;
/// Bytes of a comment the person may send.
pub const MAX_SENT_COMMENT: usize = 64 * 1024;
/// Lines of one file's patch kept.
pub const MAX_PATCH_LINES: usize = 20_000;
/// Labels kept on one change request.
pub const MAX_LABELS: usize = 32;

/// `text` cut to at most `max` bytes on a character boundary.
pub fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Reading fields of a service's JSON answer, bounded.
pub mod json {
    use serde_json::Value;

    /// The string at `path` (`["user", "login"]`), at most `max` bytes;
    /// empty when absent or not a string.
    pub fn text(v: &Value, path: &[&str], max: usize) -> String {
        opt_text(v, path, max).unwrap_or_default()
    }

    pub fn opt_text(v: &Value, path: &[&str], max: usize) -> Option<String> {
        at(v, path)?.as_str().map(|s| crate::cut(s, max))
    }

    pub fn number(v: &Value, path: &[&str]) -> Option<u64> {
        at(v, path)?.as_u64()
    }

    pub fn flag(v: &Value, path: &[&str]) -> bool {
        at(v, path).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
        let mut v = v;
        for key in path {
            v = v.get(key)?;
        }
        (!v.is_null()).then_some(v)
    }

    /// The array at the top or at `key`, at most `max` items.
    pub fn items<'a>(v: &'a Value, key: Option<&str>, max: usize) -> Option<&'a [Value]> {
        let array = match key {
            Some(k) => v.get(k)?.as_array()?,
            None => v.as_array()?,
        };
        Some(&array[..array.len().min(max)])
    }

    /// A commit id at `path` when it looks like one.
    pub fn commit(v: &Value, path: &[&str]) -> Option<String> {
        opt_text(v, path, 64).filter(|c| crate::model::is_commit_id(c))
    }
}
