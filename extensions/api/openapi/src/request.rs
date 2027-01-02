//! An operation as a request in a `.http` file, which the HTTP client of
//! the editor sends when the person says so.
//!
//! Secrets are variables to be filled in (`{{token}}`), never values. What
//! a document says cannot name a variable of the person: `{{` of an
//! example is written so that it stays text.

use ide_contracts::api::{Api, Media, Operation, Parameter, ParameterPlace, Schema, SignInKind};
use ide_contracts::tree::{Node, Value};

use crate::example::{Way, example, json};

/// A request and what the person has to know about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub text: String,
    pub notes: Vec<String>,
}

/// The servers to choose from for an operation.
pub fn servers<'a>(api: &'a Api, operation: &'a Operation) -> &'a [ide_contracts::api::Server] {
    match operation.servers.is_empty() {
        true => &api.servers,
        false => &operation.servers,
    }
}

/// One line without signs that would end it.
fn line(text: &str) -> String {
    let text: String = (text.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A name of a variable: letters, digits, `_` and `-`.
fn variable(name: &str) -> String {
    let name: String = (name.chars())
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    match name.is_empty() {
        true => "value".into(),
        false => name,
    }
}

/// For an address: everything but plain letters as `%XX`.
fn encoded(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(char::from(b));
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn plain(node: &Node) -> String {
    match &node.value {
        Value::Text(t) | Value::Number(t) | Value::DateTime(t) => t.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Null => String::new(),
        Value::List(items) => items.iter().map(plain).collect::<Vec<_>>().join(","),
        Value::Map(_) => json(node),
    }
}

fn value_of(api: &Api, p: &Parameter) -> String {
    let fallback = Schema::default();
    let node = (p.example.clone())
        .unwrap_or_else(|| example(api, p.schema.as_ref().unwrap_or(&fallback), Way::Sent));
    plain(&node)
}

/// The request of an operation. `server` is the address before the path;
/// what is not required is written as a comment, or left out of the
/// address.
pub fn request(api: &Api, operation: &Operation, server: &str) -> Request {
    let mut notes = Vec::new();
    let mut head = String::new();
    let title = match operation.summary.is_empty() {
        true => operation.name(),
        false => operation.summary.clone(),
    };
    let server = line(server).replace(' ', "%20");
    let server = server.trim_end_matches('/');
    let mut variables = vec![("baseUrl".to_owned(), neutral(server))];
    if !server.contains("://") {
        notes.push("The document gives no whole address of a server: fill in @baseUrl.".to_owned());
    }
    let mut path = String::new();
    let mut rest = operation.path.as_str();
    while let Some((before, after)) = rest.split_once('{') {
        path.push_str(before);
        let (name, after) = after.split_once('}').unwrap_or((after, ""));
        let known = (operation.parameters.iter())
            .find(|p| p.within == ParameterPlace::Path && p.name == name);
        let value = known.map_or_else(String::new, |p| encoded(&value_of(api, p)));
        let name = variable(name);
        path.push_str(&format!("{{{{{name}}}}}"));
        if !variables.iter().any(|(n, _)| *n == name) {
            variables.push((name, value));
        }
        rest = after;
    }
    path.push_str(rest);
    let path = line(&path).replace(' ', "%20");
    let mut query = Vec::new();
    let mut headers = Vec::new();
    let mut cookies = Vec::new();
    let mut optional = Vec::new();
    for p in &operation.parameters {
        let value = value_of(api, p);
        let (name, label) = (line(&p.name), p.within.label());
        if !p.required {
            let value = neutral(&line(&value));
            optional.push(format!("# {label} {name}: {value}"));
            continue;
        }
        match p.within {
            ParameterPlace::Path => {}
            ParameterPlace::Query => {
                query.push(format!("{}={}", encoded(&p.name), encoded(&value)))
            }
            ParameterPlace::QueryString => query.push(encoded(&value)),
            ParameterPlace::Header => headers.push((name, neutral(&line(&value)))),
            ParameterPlace::Cookie => cookies.push(format!("{name}={}", encoded(&value))),
        }
    }
    sign_in(
        api,
        operation,
        &mut headers,
        &mut query,
        &mut cookies,
        &mut notes,
    );
    if !cookies.is_empty() {
        headers.push(("Cookie".into(), cookies.join("; ")));
    }
    let answers = operation
        .answers
        .iter()
        .filter(|a| a.status.starts_with('2'));
    if let Some(media) = answers.flat_map(|a| &a.content).next() {
        headers.push(("Accept".into(), line(&media.kind)));
    }
    let mut body = String::new();
    if let Some(given) = &operation.body
        && let Some(media) = preferred(&given.content)
    {
        headers.push(("Content-Type".into(), line(&media.kind)));
        body = body_of(api, media, &mut notes);
        if !given.required {
            notes.push("The body is not required.".to_owned());
        }
    }
    for (name, value) in variables {
        head.push_str(&format!("@{name} = {value}\n"));
    }
    head.push_str(&format!("\n### {}\n", line(&title)));
    if let Some(id) = &operation.id {
        head.push_str(&format!("# @name {}\n", variable(id)));
    }
    for o in optional {
        head.push_str(&o);
        head.push('\n');
    }
    let query = match query.is_empty() {
        true => String::new(),
        false => format!("?{}", query.join("&")),
    };
    head.push_str(&format!(
        "{} {{{{baseUrl}}}}{path}{query}\n",
        operation.method
    ));
    for (name, value) in headers {
        // A name that is none of HTTP could begin something else.
        let fine = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
        if !name.is_empty() && name.chars().all(fine) && !name.starts_with('#') {
            head.push_str(&format!("{name}: {value}\n"));
        }
    }
    if !body.is_empty() {
        head.push('\n');
        head.push_str(&body);
        head.push('\n');
    }
    Request { text: head, notes }
}

/// Text that names no variable.
fn neutral(text: &str) -> String {
    text.replace("{{", "%7B%7B")
}

/// The first sign-in that the operation takes, as headers with variables.
fn sign_in(
    api: &Api,
    operation: &Operation,
    headers: &mut Vec<(String, String)>,
    query: &mut Vec<String>,
    cookies: &mut Vec<String>,
    notes: &mut Vec<String>,
) {
    let Some(ways) = &operation.sign_in else {
        return;
    };
    let Some(way) = ways.first().filter(|w| !w.is_empty()) else {
        return;
    };
    for (name, scopes) in way {
        let secret = |fallback: &str| format!("{{{{{}}}}}", variable(fallback));
        match api.sign_in.get(name).map(|s| &s.kind) {
            Some(SignInKind::Key { name: key, place }) => {
                let value = secret(name);
                match place {
                    ParameterPlace::Header => headers.push((line(key), value)),
                    ParameterPlace::Cookie => cookies.push(format!("{}={value}", line(key))),
                    _ => query.push(format!("{}={value}", encoded(key))),
                }
            }
            Some(SignInKind::Http { scheme }) if scheme == "basic" => {
                headers.push(("Authorization".into(), format!("Basic {}", secret("basic"))));
                notes.push("{{basic}} is name:password in Base64.".to_owned());
            }
            Some(SignInKind::Http { scheme }) if scheme == "bearer" => {
                headers.push((
                    "Authorization".into(),
                    format!("Bearer {}", secret("token")),
                ));
            }
            Some(SignInKind::OAuth2 | SignInKind::OpenId) => {
                headers.push((
                    "Authorization".into(),
                    format!("Bearer {}", secret("token")),
                ));
                if !scopes.is_empty() {
                    let scopes = line(&scopes.join(", "));
                    notes.push(format!("The token needs these scopes: {scopes}."));
                }
            }
            _ => notes.push(format!(
                "How to sign in with `{}` is for you to add.",
                line(name)
            )),
        }
    }
    if ways.len() > 1 {
        notes.push(format!(
            "There are {} ways to sign in; this is the first.",
            ways.len()
        ));
    }
}

/// JSON before others.
fn preferred(content: &[Media]) -> Option<&Media> {
    (content.iter())
        .find(|m| is_json(&m.kind))
        .or_else(|| content.iter().find(|m| is_form(&m.kind)))
        .or_else(|| content.first())
}

fn is_json(kind: &str) -> bool {
    let kind = kind
        .split(';')
        .next()
        .unwrap_or(kind)
        .trim()
        .to_ascii_lowercase();
    kind == "application/json" || kind.ends_with("+json")
}

fn is_form(kind: &str) -> bool {
    kind.starts_with("application/x-www-form-urlencoded")
}

fn body_of(api: &Api, media: &Media, notes: &mut Vec<String>) -> String {
    let value = (media.example.clone()).or_else(|| {
        let schema = media.schema.as_ref()?;
        Some(example(api, schema, Way::Sent))
    });
    let Some(value) = value else {
        notes.push(format!(
            "The document does not say what a body of {} holds.",
            line(&media.kind)
        ));
        return String::new();
    };
    if is_json(&media.kind) {
        return json(&value).replace("{{", "\\u007b{");
    }
    if is_form(&media.kind) {
        let pairs = value.value.members().iter();
        let pairs = pairs.map(|(k, v)| format!("{}={}", encoded(k), encoded(&plain(v))));
        return pairs.collect::<Vec<_>>().join("&");
    }
    match &value.value {
        // Lines that mean something in a `.http` file are not taken over.
        Value::Text(t)
            if !t.contains("{{")
                && !t
                    .lines()
                    .any(|l| l.trim_start().starts_with(['#', '<', '>', '@'])) =>
        {
            t.trim_end().to_owned()
        }
        _ => {
            notes.push(format!(
                "The body of {} is for you to add.",
                line(&media.kind)
            ));
            String::new()
        }
    }
}
