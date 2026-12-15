//! From a request block to a request: `{{variables}}` replaced, method
//! and headers checked, secrets remembered for masking.

use std::time::Duration;

use ide_process::outbound::Method;

use crate::env::Environment;
use crate::parse::{FileVariable, RequestBlock};

/// What a secret is shown as.
pub const MASK: &str = "••••";
/// How deep variables may refer to other variables.
pub const MAX_DEPTH: usize = 8;
/// Largest resolved request (URL, headers and body), in bytes.
pub const MAX_RESOLVED_BYTES: usize = 16 * 1024 * 1024;

/// Headers whose values are credentials: always masked when shown or
/// kept, whatever their source.
pub const CREDENTIAL_HEADERS: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-api-key",
    "api-key",
];

/// Whether header `name` carries credentials.
pub fn is_credential_header(name: &str) -> bool {
    CREDENTIAL_HEADERS.contains(&name.to_ascii_lowercase().as_str())
}

/// A request ready to send.
#[derive(Clone)]
pub struct Resolved {
    pub name: Option<String>,
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub no_redirect: bool,
    pub timeout: Option<Duration>,
    /// The secret values used, for [`Redactor`].
    pub secrets: Vec<String>,
}

impl std::fmt::Debug for Resolved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Only what the redactor lets through.
        let r = self.redactor();
        f.debug_struct("Resolved")
            .field("method", &self.method)
            .field("url", &r.text(&self.url))
            .field(
                "headers",
                &self
                    .headers
                    .iter()
                    .map(|(k, v)| (k.clone(), r.header(k, v)))
                    .collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

impl Resolved {
    pub fn redactor(&self) -> Redactor {
        Redactor::new(self.secrets.clone())
    }
}

/// Masks secret values in text that is shown or kept.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    /// Longest first, so a secret containing another is masked whole.
    secrets: Vec<String>,
}

impl Redactor {
    pub fn new(mut secrets: Vec<String>) -> Self {
        secrets.retain(|s| !s.is_empty());
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        secrets.dedup();
        Self { secrets }
    }

    /// `text` with every secret value masked.
    pub fn text(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for secret in &self.secrets {
            if out.contains(secret.as_str()) {
                out = out.replace(secret.as_str(), MASK);
            }
        }
        out
    }

    /// A header value as shown: credential headers are masked whole.
    pub fn header(&self, name: &str, value: &str) -> String {
        if is_credential_header(name) {
            // Keep the scheme word (`Bearer`, `Basic`) when there is one.
            match value.split_once(' ') {
                Some((scheme, _)) if scheme.bytes().all(|b| b.is_ascii_alphabetic()) => {
                    format!("{scheme} {MASK}")
                }
                _ => MASK.to_owned(),
            }
        } else {
            self.text(value)
        }
    }

    /// Bytes with every secret masked (lossy for non-UTF-8 bytes only when
    /// a secret is found in them).
    pub fn bytes(&self, bytes: &[u8]) -> Vec<u8> {
        if self.secrets.is_empty() {
            return bytes.to_vec();
        }
        let found = self
            .secrets
            .iter()
            .any(|s| bytes.windows(s.len()).any(|w| w == s.as_bytes()));
        if !found {
            return bytes.to_vec();
        }
        self.text(&String::from_utf8_lossy(bytes)).into_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.secrets.is_empty()
    }
}

/// Where values come from.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub file: &'a [FileVariable],
    pub environment: Option<&'a Environment>,
}

struct Expander<'a> {
    cx: Context<'a>,
    secrets: Vec<String>,
}

impl Expander<'_> {
    fn expand(&mut self, template: &str, depth: usize) -> Result<String, String> {
        if depth > MAX_DEPTH {
            return Err("variables refer to each other in a loop".into());
        }
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(open) = rest.find("{{") {
            out.push_str(&rest[..open]);
            let after = &rest[open + 2..];
            let close = after.find("}}").ok_or("a `{{` has no closing `}}`")?;
            let name = after[..close].trim();
            out.push_str(&self.value(name, depth)?);
            if out.len() > MAX_RESOLVED_BYTES {
                return Err("the request is too large".into());
            }
            rest = &after[close + 2..];
        }
        out.push_str(rest);
        Ok(out)
    }

    fn value(&mut self, name: &str, depth: usize) -> Result<String, String> {
        if let Some(dynamic) = name.strip_prefix('$') {
            return match dynamic {
                "timestamp" => Ok(std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
                    .to_string()),
                _ => Err(format!(
                    "`{{{{{name}}}}}` is not supported; only {{{{$timestamp}}}} is (environment variables of the IDE process are never read)"
                )),
            };
        }
        // File variables first, then the environment.
        if let Some(v) = self.cx.file.iter().rev().find(|v| v.name == name) {
            let template = v.value.clone();
            return self.expand(&template, depth + 1);
        }
        if let Some(v) = self.cx.environment.and_then(|e| e.get(name)) {
            if v.secret {
                self.secrets.push(v.value.clone());
                return Ok(v.value.clone());
            }
            let template = v.value.clone();
            return self.expand(&template, depth + 1);
        }
        Err(match self.cx.environment {
            Some(env) => format!(
                "`{{{{{name}}}}}` is not defined in this file or in the environment `{}`",
                env.name
            ),
            None => format!(
                "`{{{{{name}}}}}` is not defined in this file, and no environment is selected"
            ),
        })
    }
}

fn check_header_value(name: &str, value: &str) -> Result<(), String> {
    if value.contains(['\r', '\n', '\0']) {
        return Err(format!("the value of {name} has a line break"));
    }
    Ok(())
}

/// Resolve `block`. Refused: undefined variables, unknown methods,
/// relative URLs, file includes, line breaks in header values, a `Host`
/// header naming another host than the URL.
pub fn resolve(block: &RequestBlock, cx: Context<'_>) -> Result<Resolved, String> {
    if block.file_include {
        return Err("this request includes a file (< path), which Sorite does not read".into());
    }
    let method = Method::parse(&block.method).ok_or_else(|| {
        format!(
            "{} is not a method Sorite sends (GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS)",
            block.method
        )
    })?;
    let mut x = Expander {
        cx,
        secrets: Vec::new(),
    };
    let url = x.expand(&block.url, 0)?;
    if !url.contains("://") {
        return Err(format!(
            "write the full URL, with https:// or http://: `{}`",
            Redactor::new(x.secrets.clone()).text(&url)
        ));
    }
    if url.contains(char::is_whitespace) {
        return Err("the URL has a space; encode it as %20".into());
    }
    let mut headers = Vec::with_capacity(block.headers.len());
    for (name, template) in &block.headers {
        let value = x.expand(template, 0)?;
        check_header_value(name, &value)?;
        let lower = name.to_ascii_lowercase();
        if lower == "content-length" || lower == "transfer-encoding" {
            // Computed by the client from the body.
            continue;
        }
        if lower == "host" {
            let host = ide_process::outbound::host_of(&url);
            let named = value.split(':').next().unwrap_or("");
            if !named.eq_ignore_ascii_case(host) {
                return Err(format!(
                    "the Host header names {named}, but the URL's host is {host}; requests go only to the URL's host"
                ));
            }
            continue;
        }
        headers.push((name.clone(), value));
    }
    let body = match &block.body {
        Some(body) => Some(x.expand(body, 0)?),
        None => None,
    };
    let size = url.len()
        + headers
            .iter()
            .map(|(k, v)| k.len() + v.len())
            .sum::<usize>()
        + body.as_ref().map_or(0, String::len);
    if size > MAX_RESOLVED_BYTES {
        return Err("the request is too large".into());
    }
    Ok(Resolved {
        name: block.name.clone(),
        method,
        url,
        headers,
        body,
        no_redirect: block.no_redirect,
        timeout: block.timeout,
        secrets: x.secrets,
    })
}

/// A `curl` command for `request`, secrets masked: for copying.
pub fn as_curl(request: &Resolved) -> String {
    fn quote(s: &str) -> String {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
    let r = request.redactor();
    let mut out = format!(
        "curl -X {} {}",
        request.method.as_str(),
        quote(&r.text(&request.url))
    );
    for (k, v) in &request.headers {
        out.push_str(" \\\n  -H ");
        out.push_str(&quote(&format!("{k}: {}", r.header(k, v))));
    }
    if let Some(body) = &request.body {
        out.push_str(" \\\n  --data-raw ");
        out.push_str(&quote(&r.text(body)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::Variable;
    use crate::parse::parse;

    fn env() -> Environment {
        Environment {
            name: "dev".into(),
            variables: vec![
                Variable {
                    name: "base".into(),
                    value: "http://127.0.0.1:1".into(),
                    secret: false,
                },
                Variable {
                    name: "token".into(),
                    value: "s3cr3t-value".into(),
                    secret: true,
                },
            ],
            providers: vec![],
        }
    }

    #[test]
    fn variables_resolve_and_secrets_are_masked() {
        let file = parse(
            "@path = /v1/{{kind}}\n@kind = items\nPOST {{base}}{{path}}?t={{$timestamp}}\nAuthorization: Bearer {{token}}\nX-Echo: {{token}}\nContent-Length: 99\n\n{\"t\": \"{{token}}\"}\n",
        );
        let env = env();
        let cx = Context {
            file: &file.variables,
            environment: Some(&env),
        };
        let r = resolve(&file.requests[0], cx).unwrap();
        assert!(r.url.starts_with("http://127.0.0.1:1/v1/items?t="));
        assert_eq!(
            r.headers.len(),
            2,
            "Content-Length is computed, not sent as written"
        );
        assert_eq!(r.body.as_deref(), Some("{\"t\": \"s3cr3t-value\"}"));
        let shown = format!("{r:?}");
        assert!(!shown.contains("s3cr3t"), "{shown}");
        let red = r.redactor();
        assert_eq!(
            red.header("Authorization", "Bearer s3cr3t-value"),
            format!("Bearer {MASK}")
        );
        assert_eq!(red.header("X-Echo", "s3cr3t-value"), MASK);
        assert_eq!(
            red.text("got s3cr3t-value back"),
            format!("got {MASK} back")
        );
        let curl = as_curl(&r);
        assert!(!curl.contains("s3cr3t"), "{curl}");
        assert!(curl.contains("--data-raw"));
    }

    #[test]
    fn undefined_loops_bad_headers_and_hosts_are_refused() {
        let cx = |f: &'static str| parse(f);
        let none = |file: &crate::HttpFile| {
            resolve(
                &file.requests[0],
                Context {
                    file: &file.variables,
                    environment: None,
                },
            )
        };
        let f = cx("GET https://{{missing}}/\n");
        assert!(none(&f).unwrap_err().contains("no environment is selected"));
        let f = cx("@a = {{b}}\n@b = {{a}}\nGET https://x.test/{{a}}\n");
        assert!(none(&f).unwrap_err().contains("loop"));
        let f = cx("GET /relative\n");
        assert!(none(&f).is_err());
        let f = cx("@v = a\nGET https://x.test/\nX: {{$processEnv HOME}}\n");
        assert!(none(&f).unwrap_err().contains("never read"));
        let f = cx("GET https://x.test/\nHost: other.test\n");
        assert!(none(&f).unwrap_err().contains("Host header"));
        let f = cx("GET https://x.test/\nHost: x.test:443\n");
        assert!(none(&f).unwrap().headers.is_empty());
        let f = cx("TRACE https://x.test/\n");
        assert!(none(&f).is_err());
        let f = cx("GET https://x.test/{{ unclosed\n");
        assert!(none(&f).is_err());
    }
}
