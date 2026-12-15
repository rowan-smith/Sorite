//! Endpoint and secret policy for AI providers.
//!
//! - Remote endpoints must use HTTPS. Plain HTTP is accepted only for a
//!   loopback host (`localhost`, `127.0.0.0/8`, `::1`), for local servers the
//!   user configured.
//! - URLs with embedded credentials, queries or fragments are refused, so a
//!   key can never hide in a URL that is logged or shown.
//! - Redirects are never followed (see the adapters), so a request and its
//!   `Authorization` header can never move to another origin.
//! - Keys come from the environment, are wrapped in [`Secret`] (redacted in
//!   `Debug` and `Display`), and are scrubbed from error text.

use std::fmt;
use std::net::IpAddr;

use crate::AiError;

/// A validated provider base URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    url: String,
    loopback: bool,
}

impl Endpoint {
    pub fn parse(text: &str) -> Result<Self, AiError> {
        let refuse = |why: &str| {
            Err(AiError::NotConfigured(format!(
                "endpoint `{}`: {why}",
                shown(text)
            )))
        };
        let text = text.trim().trim_end_matches('/');
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
            None => return refuse("must start with https://"),
        };
        if rest.contains(['?', '#']) {
            return refuse("must not contain a query or fragment");
        }
        let authority = rest.split('/').next().unwrap_or("");
        if authority.contains('@') {
            return refuse("must not contain credentials; use api_key_env");
        }
        let host = host_of(authority);
        if host.is_empty() {
            return refuse("has no host");
        }
        let loopback = is_loopback(host);
        match scheme.as_str() {
            "https" => {}
            "http" if loopback => {}
            "http" => return refuse("plain HTTP is only allowed for a local (loopback) server"),
            _ => return refuse("must use https:// (or http:// for a local server)"),
        }
        Ok(Self {
            url: format!("{scheme}://{rest}"),
            loopback,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.url
    }

    pub fn is_loopback(&self) -> bool {
        self.loopback
    }

    /// `base/path` without doubled slashes.
    pub fn join(&self, path: &str) -> String {
        format!("{}/{}", self.url, path.trim_start_matches('/'))
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.url)
    }
}

/// Echo a rejected URL without any credentials it may contain.
fn shown(text: &str) -> String {
    match text.split_once("://") {
        Some((scheme, rest)) => {
            let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = authority.rsplit('@').next().unwrap_or(authority);
            let hidden = if authority.contains('@') {
                "<redacted>@"
            } else {
                ""
            };
            let path = path.split(['?', '#']).next().unwrap_or("");
            format!("{scheme}://{hidden}{host}/{path}")
        }
        None => "<invalid>".into(),
    }
}

fn host_of(authority: &str) -> &str {
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    authority.split(':').next().unwrap_or("")
}

fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// A credential. Never printed, never serialised.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// For building the request header only.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Remove every occurrence of the secret from `text`.
    pub fn scrub(&self, text: &str) -> String {
        if self.0.len() < 4 {
            return text.to_owned();
        }
        text.replace(&self.0, "<redacted>")
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Where a key comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretSource {
    /// An environment variable.
    Env(String),
    /// The host's credential store (the operating system's store), by
    /// account name (`ai/<provider>`). The lookup is asked for
    /// `credential:<account>`; an environment variable name never contains
    /// `:`, so the two cannot be confused.
    Store(String),
}

/// The lookup key prefix of a [`SecretSource::Store`] account.
pub const CREDENTIAL_PREFIX: &str = "credential:";

impl SecretSource {
    /// Read the secret through `lookup` (the process environment in
    /// production, a map in tests).
    pub fn resolve(&self, lookup: &dyn Fn(&str) -> Option<String>) -> Result<Secret, AiError> {
        match self {
            SecretSource::Env(name) => {
                let valid =
                    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if !valid {
                    return Err(AiError::NotConfigured(format!(
                        "`{name}` is not a valid environment variable name"
                    )));
                }
                lookup(name)
                    .filter(|v| !v.is_empty())
                    .map(Secret::new)
                    .ok_or_else(|| {
                        AiError::NotConfigured(format!("environment variable `{name}` is not set"))
                    })
            }
            SecretSource::Store(account) => lookup(&format!("{CREDENTIAL_PREFIX}{account}"))
                .filter(|v| !v.is_empty())
                .map(Secret::new)
                .ok_or_else(|| {
                    AiError::NotConfigured(format!(
                        "no key is saved for `{account}` in the credential store (or it is still loading); set it in the AI settings"
                    ))
                }),
        }
    }
}

/// The process environment, for [`SecretSource::resolve`].
pub fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_needs_https_and_loopback_may_use_http() {
        assert!(Endpoint::parse("https://api.example.com/v1/").is_ok());
        assert_eq!(
            Endpoint::parse("https://api.example.com/v1/")
                .unwrap()
                .as_str(),
            "https://api.example.com/v1"
        );
        for local in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:8080",
            "http://[::1]:9000/v1",
        ] {
            assert!(Endpoint::parse(local).unwrap().is_loopback(), "{local}");
        }
        for bad in [
            "http://api.example.com/v1",
            "http://10.0.0.5/v1",
            "ftp://example.com",
            "api.example.com",
            "https://",
            "http://localhost.evil.com/v1",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn credentials_queries_and_fragments_are_refused_without_echoing_them() {
        for bad in [
            "https://user:sk-secret@api.example.com/v1",
            "https://api.example.com/v1?key=sk-secret",
            "https://api.example.com/v1#sk-secret",
        ] {
            let err = Endpoint::parse(bad).unwrap_err().to_string();
            assert!(!err.contains("sk-secret"), "{err}");
        }
    }

    #[test]
    fn secrets_are_redacted_everywhere() {
        let secret = Secret::new("sk-live-123456".into());
        assert!(!format!("{secret:?} {secret}").contains("sk-live"));
        assert_eq!(
            secret.scrub("bad key sk-live-123456!"),
            "bad key <redacted>!"
        );
        let lookup = |name: &str| (name == "KEY").then(|| "sk-live-123456".to_owned());
        assert_eq!(
            SecretSource::Env("KEY".into()).resolve(&lookup).unwrap(),
            secret
        );
        assert!(
            SecretSource::Env("MISSING".into())
                .resolve(&lookup)
                .is_err()
        );
        assert!(SecretSource::Env("A B".into()).resolve(&lookup).is_err());
        // A stored key is asked for by its prefixed account, never as an
        // environment variable.
        let store = |name: &str| (name == "credential:ai/local").then(|| "s3cret".to_owned());
        assert_eq!(
            SecretSource::Store("ai/local".into())
                .resolve(&store)
                .unwrap()
                .expose(),
            "s3cret"
        );
        assert!(
            SecretSource::Store("ai/other".into())
                .resolve(&store)
                .is_err()
        );
        assert!(
            SecretSource::Env("ai/local".into())
                .resolve(&store)
                .is_err()
        );
    }
}
