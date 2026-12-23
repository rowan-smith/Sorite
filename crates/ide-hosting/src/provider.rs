//! The provider contract: describe requests, read answers.

use std::fmt;

use ide_contracts::ContractVersion;

use crate::model::{
    Action, ActionKind, ActionOutcome, Answer, HostedRepo, Instance, Query, QueryKind,
};

/// The methods a provider's requests use. Reading is `Get`; only an
/// [`Action`] may use `Post` or `Put`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    Get,
    Post,
    Put,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
        }
    }
}

/// A request a provider describes. The core adds the token, sends it and
/// reads at most a bounded answer.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiRequest {
    pub method: Method,
    /// Path and query below the instance's API base, starting with `/`.
    pub path: String,
    /// Plain headers (`accept`, an API version). A credential header is
    /// refused by the core.
    pub headers: Vec<(String, String)>,
    /// A JSON body (actions only).
    pub body: Option<String>,
}

impl fmt::Debug for ApiRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiRequest")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("body_bytes", &self.body.as_ref().map(String::len))
            .finish_non_exhaustive()
    }
}

impl ApiRequest {
    pub fn get(path: impl Into<String>) -> Self {
        Self {
            method: Method::Get,
            path: path.into(),
            headers: Vec::new(),
            body: None,
        }
    }

    pub fn post(path: impl Into<String>, body: &serde_json::Value) -> Self {
        Self {
            method: Method::Post,
            path: path.into(),
            headers: vec![("content-type".into(), "application/json".into())],
            body: Some(body.to_string()),
        }
    }

    pub fn put(path: impl Into<String>, body: &serde_json::Value) -> Self {
        Self {
            method: Method::Put,
            ..Self::post(path, body)
        }
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

/// An answer as the core read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The body was longer than the core reads; the rest was not read.
    pub truncated: bool,
}

impl ApiResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// The body as JSON; a cut or unreadable body is an error.
    pub fn json(&self) -> Result<serde_json::Value, HostingError> {
        if self.truncated {
            return Err(HostingError::Invalid(
                "the answer was larger than Sorite reads".into(),
            ));
        }
        serde_json::from_slice(&self.body)
            .map_err(|e| HostingError::Invalid(format!("the answer is not JSON: {e}")))
    }
}

/// Why a request did not give an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostingError {
    /// 401: the token is missing, expired or revoked.
    SignInNeeded,
    /// 403 for a reason other than a rate limit, with the service's
    /// message.
    Forbidden(String),
    /// 404: no such item, or a private one the token cannot see.
    NotFound,
    /// The service's rate limit; `reset` as it sent it, when it did.
    RateLimited { reset: Option<String> },
    /// The answer could not be read.
    Invalid(String),
    /// The provider does not offer this.
    Unsupported(String),
    /// Any other status, with the service's message.
    Status(u16, String),
}

impl fmt::Display for HostingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SignInNeeded => f.write_str("sign in to this service to see it"),
            Self::Forbidden(why) => write!(f, "refused by the service: {why}"),
            Self::NotFound => {
                f.write_str("not found (or private, and not visible without signing in)")
            }
            Self::RateLimited { reset: Some(at) } => {
                write!(f, "the service's rate limit was reached; it resets at {at}")
            }
            Self::RateLimited { reset: None } => {
                f.write_str("the service's rate limit was reached")
            }
            Self::Invalid(why) => write!(f, "unexpected answer: {why}"),
            Self::Unsupported(what) => f.write_str(what),
            Self::Status(code, why) if why.is_empty() => write!(f, "HTTP {code}"),
            Self::Status(code, why) => write!(f, "HTTP {code}: {why}"),
        }
    }
}

/// The error a non-success status means, with the service's `message`
/// (at most 300 characters) and the rate-limit headers both services use.
pub fn status_error(response: &ApiResponse) -> HostingError {
    let message = serde_json::from_slice::<serde_json::Value>(&response.body)
        .ok()
        .and_then(|v| match v.get("message") {
            Some(serde_json::Value::String(s)) => Some(s.clone()),
            Some(other) if !other.is_null() => Some(other.to_string()),
            _ => v.get("error").and_then(|e| e.as_str()).map(str::to_owned),
        })
        .map(|m| crate::cut(&m, 300))
        .unwrap_or_default();
    let exhausted = response
        .header("x-ratelimit-remaining")
        .or_else(|| response.header("ratelimit-remaining"))
        == Some("0");
    let reset = response
        .header("x-ratelimit-reset")
        .or_else(|| response.header("ratelimit-reset"))
        .or_else(|| response.header("retry-after"))
        .map(|r| crate::cut(r, 64));
    match response.status {
        401 => HostingError::SignInNeeded,
        429 => HostingError::RateLimited { reset },
        403 if exhausted => HostingError::RateLimited { reset },
        403 => HostingError::Forbidden(message),
        404 => HostingError::NotFound,
        code => HostingError::Status(code, message),
    }
}

/// The next page from a `Link` header (`<…&page=3>; rel="next"`), as
/// GitHub and GitLab send it.
pub fn next_page_from_link(response: &ApiResponse) -> Option<u32> {
    let link = response.header("link")?;
    link.split(',').find_map(|part| {
        let (url, params) = part.split_once(';')?;
        if !params.split(';').any(|p| p.trim() == "rel=\"next\"") {
            return None;
        }
        let url = url.trim().trim_start_matches('<').trim_end_matches('>');
        let query = url.split_once('?')?.1;
        query.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            (k == "page").then(|| v.parse().ok()).flatten()
        })
    })
}

/// The next page from a header holding only its number (GitLab's
/// `x-next-page`, empty on the last page).
pub fn next_page_from_header(response: &ApiResponse, name: &str) -> Option<u32> {
    response.header(name)?.trim().parse().ok()
}

/// A hosted service (GitHub, GitLab) over a VCS provider.
///
/// Every method is [`crate::PROVIDER_ACCESS`]: it computes a request or
/// reads an answer it was given; it never sends anything, reads a token
/// or touches the workspace.
pub trait HostingProvider: Send + Sync + fmt::Debug {
    /// Local id (`github`); qualified by its owner when registered.
    fn id(&self) -> &str;
    fn label(&self) -> &str;
    /// The contract version the provider was written for.
    fn contract_version(&self) -> ContractVersion {
        crate::CONTRACT_VERSION
    }
    /// The VCS provider whose remotes it reads (`git`).
    fn vcs_provider(&self) -> &str;
    /// What the service calls a change request (`pull request`).
    fn change_request_noun(&self) -> &str;
    /// The public instance(s) known without configuration.
    fn default_instances(&self) -> Vec<Instance>;
    /// The API base of a self-hosted instance at `web`.
    fn api_base(&self, web: &str) -> String;
    /// Whether `path` names a repository on this service.
    fn valid_path(&self, path: &str) -> bool;
    /// Which queries the service answers.
    fn supports(&self, kind: QueryKind) -> bool;
    /// Whether the provider describes actions of `kind`, and when it does
    /// not, why (shown to people). Comments by default; reviews and
    /// thread resolution only where the provider says so (contract 1.1).
    fn offers(&self, kind: ActionKind) -> Result<(), String> {
        match kind {
            ActionKind::Comment | ActionKind::LineComment => Ok(()),
            ActionKind::Review(_) | ActionKind::ResolveThread => {
                Err(format!("{} does not offer this", self.label()))
            }
        }
    }
    /// The header carrying a token; the value is never kept by the
    /// provider.
    fn auth_header(&self, token: &str) -> (String, String);
    fn request(&self, repo: &HostedRepo, query: &Query) -> Result<ApiRequest, HostingError>;
    fn parse(
        &self,
        repo: &HostedRepo,
        query: &Query,
        response: &ApiResponse,
    ) -> Result<Answer, HostingError>;
    fn action_request(
        &self,
        repo: &HostedRepo,
        action: &Action,
    ) -> Result<ApiRequest, HostingError>;
    fn parse_action(
        &self,
        repo: &HostedRepo,
        action: &Action,
        response: &ApiResponse,
    ) -> Result<ActionOutcome, HostingError>;
    /// The change requests a revision message names, as (label, web
    /// address), read from the text alone (contract 1.1, P4-032). Nothing
    /// is fetched; the address may lead to an issue of the same number.
    fn review_references(&self, _repo: &HostedRepo, _message: &str) -> Vec<(String, String)> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: u16, headers: &[(&str, &str)], body: &str) -> ApiResponse {
        ApiResponse {
            status,
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            body: body.as_bytes().to_vec(),
            truncated: false,
        }
    }

    #[test]
    fn statuses_become_errors_people_understand() {
        assert_eq!(
            status_error(&response(401, &[], "{}")),
            HostingError::SignInNeeded
        );
        assert_eq!(
            status_error(&response(404, &[], "")),
            HostingError::NotFound
        );
        assert_eq!(
            status_error(&response(
                403,
                &[
                    ("X-RateLimit-Remaining", "0"),
                    ("x-ratelimit-reset", "1700000000")
                ],
                "{\"message\":\"API rate limit exceeded\"}"
            )),
            HostingError::RateLimited {
                reset: Some("1700000000".into())
            }
        );
        assert_eq!(
            status_error(&response(
                403,
                &[],
                "{\"message\":\"Resource not accessible\"}"
            )),
            HostingError::Forbidden("Resource not accessible".into())
        );
        assert_eq!(
            status_error(&response(422, &[], "{\"message\":{\"base\":[\"bad\"]}}")),
            HostingError::Status(422, "{\"base\":[\"bad\"]}".into())
        );
    }

    #[test]
    fn next_pages_are_read_from_both_header_forms() {
        let r = response(
            200,
            &[(
                "Link",
                "<https://api.github.com/x?per_page=50&page=3>; rel=\"next\", <https://api.github.com/x?page=9>; rel=\"last\"",
            )],
            "[]",
        );
        assert_eq!(next_page_from_link(&r), Some(3));
        let last = response(200, &[("link", "<https://h/x?page=1>; rel=\"prev\"")], "[]");
        assert_eq!(next_page_from_link(&last), None);
        let gitlab = response(200, &[("X-Next-Page", "2")], "[]");
        assert_eq!(next_page_from_header(&gitlab, "x-next-page"), Some(2));
        let end = response(200, &[("x-next-page", "")], "[]");
        assert_eq!(next_page_from_header(&end, "x-next-page"), None);
    }

    #[test]
    fn a_cut_body_is_never_read_as_json() {
        let mut r = response(200, &[], "[]");
        r.truncated = true;
        assert!(matches!(r.json(), Err(HostingError::Invalid(_))));
    }
}
