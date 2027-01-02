//! The endpoints found in code beside the operations of a description.
//!
//! What a framework module finds is not all there is: routes that are
//! made while the program runs are not seen. So "not found in code" is
//! said, never "not there".

use ide_contracts::api::{Api, Operation, Server};

use crate::compare::shape;

/// Which operation is where, as indexes into both lists of operations.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Implemented {
    /// Described, and in code.
    pub both: Vec<(usize, usize)>,
    /// Described, and not found in code.
    pub not_found: Vec<usize>,
    /// In code, and not described.
    pub undescribed: Vec<usize>,
}

/// The way a path is written in code (`/orders/:id`, `/orders/<int:id>`,
/// `/orders/{id:guid}`, `/orders/{*rest}`) as one of a description.
pub fn written(path: &str) -> String {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let mut out = String::new();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        out.push('/');
        if let Some(name) = part.strip_prefix([':', '*']) {
            // `:id?`, `:id(\d+)`.
            let end = name.find(|c: char| !c.is_alphanumeric() && c != '_');
            let (name, rest) = name.split_at(end.unwrap_or(name.len()));
            out.push_str(&format!("{{{name}}}"));
            if !rest.starts_with(['?', '(', '*', '+']) {
                out.push_str(rest);
            }
            continue;
        }
        let mut rest = part;
        while let Some(start) = rest.find(['{', '<']) {
            let close = if rest[start..].starts_with('{') {
                '}'
            } else {
                '>'
            };
            out.push_str(&rest[..start]);
            let inside = &rest[start + 1..];
            // `{id:regex(\d{2})}` holds the closing sign itself.
            let mut depth = 0usize;
            let end = inside.char_indices().find_map(|(i, c)| {
                if c == close && depth == 0 {
                    return Some(i);
                }
                match c {
                    '{' => depth += 1,
                    '}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                None
            });
            let Some(end) = end else {
                out.push_str(&rest[start..]);
                rest = "";
                break;
            };
            let name = &inside[..end];
            // Python writes `<int:id>`, the others `{id:int}`.
            let name = match close {
                '>' => name.rsplit(':').next().unwrap_or(name),
                _ => name.split([':', '=']).next().unwrap_or(name),
            };
            let name = name
                .trim_start_matches(['*', '.'])
                .trim_end_matches(['?', '*']);
            out.push_str(&format!("{{{name}}}"));
            rest = &inside[end + 1..];
        }
        out.push_str(rest);
    }
    match out.is_empty() {
        true => "/".into(),
        false => out,
    }
}

/// The path of an address: `/v1` of `https://api.example.com/v1/`.
fn base(server: &Server) -> String {
    let url = server.url.as_str();
    let path = match url.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("", |i| &rest[i..]),
        None => url,
    };
    path.trim_matches('/').to_owned()
}

fn same_method(described: &str, code: &str) -> bool {
    // A route without a method takes them all.
    code.is_empty() || code == "*" || code.eq_ignore_ascii_case(described)
}

/// The operation that an address is of, the one with the most words of
/// its own where several fit (`/orders/last` before `/orders/{id}`).
pub fn find(api: &Api, method: &str, url: &str) -> Option<usize> {
    let asked = base(&Server {
        url: url.split(['?', '#']).next().unwrap_or(url).to_owned(),
        ..Server::default()
    });
    let asked: Vec<&str> = asked.split('/').collect();
    let mut best: Option<(usize, usize)> = None;
    for (i, o) in api.operations.iter().enumerate() {
        if o.webhook || !o.method.eq_ignore_ascii_case(method) {
            continue;
        }
        let servers = match o.servers.is_empty() {
            true => &api.servers,
            false => &o.servers,
        };
        let bases = servers.iter().map(base).chain([String::new()]);
        for base in bases {
            let path = format!("{base}/{}", o.path.trim_matches('/'));
            let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
            let fits = parts.len() == asked.len()
                && (parts.iter().zip(&asked)).all(|(p, a)| p.contains('{') || p == a);
            let words = parts.iter().filter(|p| !p.contains('{')).count();
            if fits && best.is_none_or(|(_, w)| words > w) {
                best = Some((i, words));
            }
        }
    }
    best.map(|(i, _)| i)
}

/// Look for each operation of `described` in `code`.
pub fn implemented(described: &Api, code: &Api) -> Implemented {
    let found: Vec<(String, &Operation)> = (code.operations.iter())
        .map(|o| (shape(&written(&o.path)).to_ascii_lowercase(), o))
        .collect();
    let mut out = Implemented::default();
    let mut used = vec![false; found.len()];
    for (i, o) in described.operations.iter().enumerate() {
        if o.webhook {
            continue;
        }
        let path = shape(&written(&o.path)).to_ascii_lowercase();
        let servers = match o.servers.is_empty() {
            true => &described.servers,
            false => &o.servers,
        };
        let mut paths = vec![path.clone()];
        for s in servers {
            let base = base(s).to_ascii_lowercase();
            if !base.is_empty() {
                let more = format!("/{base}{}", path.trim_end_matches('/'));
                if !paths.contains(&more) {
                    paths.push(more);
                }
            }
        }
        let mut any = false;
        for (j, (written, c)) in found.iter().enumerate() {
            if paths.contains(written) && same_method(&o.method, &c.method) {
                out.both.push((i, j));
                used[j] = true;
                any = true;
            }
        }
        if !any {
            out.not_found.push(i);
        }
    }
    out.undescribed = (0..found.len()).filter(|j| !used[*j]).collect();
    out
}
