//! Reading `.http` files: the format shared by common HTTP client tools.
//!
//! ```text
//! @host = http://localhost:8080
//!
//! ### Get a user
//! # @name user
//! # @no-redirect
//! # @timeout 5
//! GET {{host}}/users/1
//! Accept: application/json
//!
//! ### Create one
//! POST {{host}}/users
//! Content-Type: application/json
//! Authorization: Bearer {{token}}
//!
//! {"name": "Ada"}
//! ```
//!
//! Requests are separated by lines starting with `###` (the rest of the
//! line names the request). Before the request line come comments (`#`,
//! `//`), directives (`# @name`, `# @no-redirect`, `# @timeout`) and file
//! variables (`@name = value`, visible to every request of the file). The
//! request line is `METHOD URL [HTTP/version]`, or a bare URL for `GET`;
//! indented lines starting with `?` or `&` continue the URL. Headers
//! follow until a blank line, then the body until the next separator.
//!
//! What is never done: response handler scripts (`> {% ... %}`, `> file.js`)
//! are recognised and left out, never run; a body line `< path` (a file
//! include) is reported and the request refuses to send.

use std::ops::Range;
use std::time::Duration;

/// Largest file read, in bytes; the rest is ignored and reported.
pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
/// Requests read from one file.
pub const MAX_REQUESTS: usize = 1000;
/// Headers of one request.
pub const MAX_HEADERS: usize = 100;
/// File variables of one file.
pub const MAX_VARIABLES: usize = 1000;
/// Longest `# @timeout`, in seconds.
pub const MAX_TIMEOUT_SECS: u64 = 600;

/// A parsed `.http` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpFile {
    pub variables: Vec<FileVariable>,
    pub requests: Vec<RequestBlock>,
    pub problems: Vec<Problem>,
    /// The file was over [`MAX_FILE_BYTES`] or held more than
    /// [`MAX_REQUESTS`] requests: only its start was read.
    pub truncated: bool,
}

/// `@name = value`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileVariable {
    pub name: String,
    pub value: String,
    /// 0-based line.
    pub line: usize,
}

/// One request as written (templates not yet resolved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestBlock {
    /// From `# @name`, else the separator line's text.
    pub name: Option<String>,
    /// 0-based line of the request line.
    pub line: usize,
    /// The block's lines (0-based, end exclusive), separator included.
    pub lines: Range<usize>,
    /// As written, upper-cased (`GET` for a bare URL).
    pub method: String,
    pub url: String,
    /// `HTTP/1.1` when written; informational.
    pub version: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    /// `# @no-redirect`: show a redirect instead of following it.
    pub no_redirect: bool,
    /// `# @timeout N` (seconds).
    pub timeout: Option<Duration>,
    /// A response handler or output redirection was written and left out.
    pub handler_ignored: bool,
    /// The body includes a file (`< path`); such a request is not sent.
    pub file_include: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// 0-based line.
    pub line: usize,
    pub message: String,
}

impl HttpFile {
    /// The request whose block holds 0-based `line`.
    pub fn request_at_line(&self, line: usize) -> Option<usize> {
        self.requests.iter().position(|r| r.lines.contains(&line))
    }
}

fn is_separator(line: &str) -> bool {
    line.trim_start().starts_with("###")
}

fn is_comment(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with('#') || t.starts_with("//")
}

fn is_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn is_variable_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// A directive in a comment line: `# @name value`.
fn directive(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_start();
    let rest = t
        .strip_prefix("//")
        .or_else(|| t.strip_prefix('#'))?
        .trim_start();
    let rest = rest.strip_prefix('@')?;
    let (key, value) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    Some((key, value.trim()))
}

/// `@name = value`.
fn file_variable(line: &str) -> Option<(&str, &str)> {
    let rest = line.trim_start().strip_prefix('@')?;
    let (name, value) = rest.split_once('=')?;
    let name = name.trim();
    is_variable_name(name).then_some((name, value.trim()))
}

fn is_method(word: &str) -> bool {
    !word.is_empty() && word.len() <= 16 && word.bytes().all(|b| b.is_ascii_uppercase())
}

/// A response handler or output redirection, which ends the body.
fn is_handler(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("> ") || t.starts_with(">{%") || t.starts_with(">>") || t == ">"
}

/// Parse `text`. Never fails: what cannot be read is reported in
/// [`HttpFile::problems`].
pub fn parse(text: &str) -> HttpFile {
    let mut file = HttpFile::default();
    let text = if text.len() > MAX_FILE_BYTES {
        file.truncated = true;
        let mut end = MAX_FILE_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        &text[..end]
    } else {
        text
    };
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut start = 0;
    while start < lines.len() {
        let mut end = start + 1;
        while end < lines.len() && !is_separator(lines[end]) {
            end += 1;
        }
        // The first block starts at line 0 even without a separator.
        if start == 0 && !is_separator(lines[0]) {
            end = 0;
            while end < lines.len() && !is_separator(lines[end]) {
                end += 1;
            }
        }
        if file.requests.len() >= MAX_REQUESTS {
            file.truncated = true;
            break;
        }
        block(&lines, start..end, &mut file);
        start = end;
    }
    file
}

fn block(lines: &[&str], range: Range<usize>, file: &mut HttpFile) {
    let mut i = range.start;
    let mut name = None;
    if i < range.end && is_separator(lines[i]) {
        let title = lines[i].trim_start().trim_start_matches('#').trim();
        if !title.is_empty() {
            name = Some(title.to_owned());
        }
        i += 1;
    }
    let mut no_redirect = false;
    let mut timeout = None;
    // Preamble: comments, directives, variables, blank lines.
    let request_line = loop {
        if i >= range.end {
            return;
        }
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        if let Some((key, value)) = directive(line) {
            match key {
                "name" if !value.is_empty() => name = Some(value.to_owned()),
                "no-redirect" => no_redirect = true,
                "timeout" => match value.parse::<u64>() {
                    Ok(secs) if (1..=MAX_TIMEOUT_SECS).contains(&secs) => {
                        timeout = Some(Duration::from_secs(secs));
                    }
                    _ => file.problems.push(Problem {
                        line: i,
                        message: format!(
                            "@timeout takes whole seconds from 1 to {MAX_TIMEOUT_SECS}"
                        ),
                    }),
                },
                _ => {}
            }
            i += 1;
            continue;
        }
        if is_comment(line) {
            i += 1;
            continue;
        }
        if let Some((var, value)) = file_variable(line) {
            if file.variables.len() < MAX_VARIABLES {
                file.variables.push(FileVariable {
                    name: var.to_owned(),
                    value: value.to_owned(),
                    line: i,
                });
            } else {
                file.truncated = true;
            }
            i += 1;
            continue;
        }
        break i;
    };
    let words: Vec<&str> = lines[request_line].split_whitespace().collect();
    let (method, mut url, version) = match words.as_slice() {
        [m, u, rest @ ..] if is_method(m) => (
            (*m).to_owned(),
            (*u).to_owned(),
            rest.first()
                .filter(|v| v.starts_with("HTTP/"))
                .map(|v| (*v).to_owned()),
        ),
        [u, rest @ ..] if u.contains("://") || u.starts_with("{{") => (
            "GET".to_owned(),
            (*u).to_owned(),
            rest.first()
                .filter(|v| v.starts_with("HTTP/"))
                .map(|v| (*v).to_owned()),
        ),
        _ => {
            file.problems.push(Problem {
                line: request_line,
                message: "expected a request line: METHOD URL".into(),
            });
            return;
        }
    };
    i = request_line + 1;
    // Query continuation lines.
    while i < range.end {
        let line = lines[i];
        let t = line.trim_start();
        if line.len() > t.len() && (t.starts_with('?') || t.starts_with('&')) {
            url.push_str(t.trim_end());
            i += 1;
        } else {
            break;
        }
    }
    let mut headers = Vec::new();
    while i < range.end && !lines[i].trim().is_empty() {
        let line = lines[i];
        if is_comment(line) {
            i += 1;
            continue;
        }
        if is_handler(line) {
            break;
        }
        match line.split_once(':') {
            Some((k, v)) if is_token(k.trim()) && k.trim() == k.trim_start() => {
                if headers.len() < MAX_HEADERS {
                    headers.push((k.trim().to_owned(), v.trim().to_owned()));
                } else {
                    file.problems.push(Problem {
                        line: i,
                        message: format!("more than {MAX_HEADERS} headers; the rest are left out"),
                    });
                }
            }
            _ => file.problems.push(Problem {
                line: i,
                message: "expected a header: Name: value".into(),
            }),
        }
        i += 1;
    }
    // Skip the blank line(s) between headers and body.
    while i < range.end && lines[i].trim().is_empty() {
        i += 1;
    }
    let mut body_lines: Vec<&str> = Vec::new();
    let mut handler_ignored = false;
    let mut file_include = false;
    while i < range.end {
        let line = lines[i];
        if is_handler(line) {
            handler_ignored = true;
            break;
        }
        if line.trim_start().starts_with("<> ") {
            // A reference to an earlier response: informational.
            i += 1;
            continue;
        }
        if line.trim_start().starts_with("< ") {
            file_include = true;
            file.problems.push(Problem {
                line: i,
                message: "file includes (< path) are not read; paste the content into the body"
                    .into(),
            });
        }
        body_lines.push(line);
        i += 1;
    }
    if handler_ignored {
        file.problems.push(Problem {
            line: i,
            message: "response handlers and output redirection are not run".into(),
        });
    }
    while body_lines.last().is_some_and(|l| l.trim().is_empty()) {
        body_lines.pop();
    }
    let body = (!body_lines.is_empty()).then(|| body_lines.join("\n"));
    file.requests.push(RequestBlock {
        name,
        line: request_line,
        lines: range,
        method: method.to_ascii_uppercase(),
        url,
        version,
        headers,
        body,
        no_redirect,
        timeout,
        handler_ignored,
        file_include,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "@host = http://localhost:8080\n\
@token = abc\n\
\n\
### Get a user\n\
# @no-redirect\n\
# @timeout 5\n\
GET {{host}}/users/1 HTTP/1.1\n\
Accept: application/json\n\
\n\
### \n\
# @name create\n\
POST {{host}}/users\n\
\x20   ?tag=a\n\
\x20   &tag=b\n\
Content-Type: application/json\n\
// a comment\n\
\n\
{\"name\": \"Ada\"}\n\
\n\
> {% client.global.set(\"id\", response.body.id); %}\n\
\n\
###\n\
https://example.com/plain\n";

    #[test]
    fn requests_variables_directives_and_bodies() {
        let file = parse(SAMPLE);
        assert_eq!(file.variables.len(), 2);
        assert_eq!(file.variables[0].name, "host");
        assert_eq!(file.variables[0].value, "http://localhost:8080");
        assert_eq!(file.requests.len(), 3, "{file:?}");
        let get = &file.requests[0];
        assert_eq!(get.name.as_deref(), Some("Get a user"));
        assert_eq!(get.method, "GET");
        assert_eq!(get.url, "{{host}}/users/1");
        assert_eq!(get.version.as_deref(), Some("HTTP/1.1"));
        assert_eq!(
            get.headers,
            vec![("Accept".into(), "application/json".into())]
        );
        assert!(get.no_redirect);
        assert_eq!(get.timeout, Some(Duration::from_secs(5)));
        assert_eq!(get.body, None);
        let post = &file.requests[1];
        assert_eq!(post.name.as_deref(), Some("create"));
        assert_eq!(post.url, "{{host}}/users?tag=a&tag=b");
        assert_eq!(post.headers.len(), 1);
        assert_eq!(post.body.as_deref(), Some("{\"name\": \"Ada\"}"));
        assert!(
            post.handler_ignored,
            "the handler is recognised and left out"
        );
        assert!(!post.body.as_deref().unwrap().contains("client"));
        let plain = &file.requests[2];
        assert_eq!(
            (plain.method.as_str(), plain.url.as_str()),
            ("GET", "https://example.com/plain")
        );
        assert_eq!(file.request_at_line(post.line), Some(1));
        assert_eq!(file.request_at_line(0), None, "variables only: no request");
        assert!(file.problems.iter().any(|p| p.message.contains("not run")));
    }

    #[test]
    fn includes_bad_lines_and_bounds_are_reported() {
        let file = parse("POST https://x.test/a\n\n< ./secret.json\n");
        assert!(file.requests[0].file_include);
        assert!(file.problems[0].message.contains("file includes"));

        let file = parse("this is not a request\n###\nGET https://x.test\nnot a header\n");
        assert_eq!(file.requests.len(), 1);
        assert_eq!(file.problems.len(), 2);

        let file = parse("# @timeout 0\nGET https://x.test\n");
        assert_eq!(file.requests[0].timeout, None);
        assert_eq!(file.problems.len(), 1);

        let many: String = (0..MAX_REQUESTS + 5)
            .map(|i| format!("###\nGET https://x.test/{i}\n"))
            .collect();
        let file = parse(&many);
        assert_eq!(file.requests.len(), MAX_REQUESTS);
        assert!(file.truncated);

        let crlf = parse("GET https://x.test\r\nA: b\r\n\r\nbody\r\n");
        assert_eq!(crlf.requests[0].headers[0].1, "b");
        assert_eq!(crlf.requests[0].body.as_deref(), Some("body"));
    }
}
