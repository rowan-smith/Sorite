//! Small helpers over the JavaScript and TypeScript Tree-sitter trees for
//! framework modules.

use std::collections::HashMap;

use ide_language_api::relations::utf16_column;
use tree_sitter::{Node, Parser, Tree};

/// Largest script read for facts.
pub const MAX_SOURCE: usize = 1024 * 1024;

/// The grammar for a file by its extension (`tsx`, `ts`, `js`…).
pub fn parse(rel: &str, text: &str) -> Option<Tree> {
    if text.len() > MAX_SOURCE {
        return None;
    }
    let ext = rel.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())?;
    let language: tree_sitter::Language = match ext.as_str() {
        "ts" | "mts" | "cts" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        "tsx" => tree_sitter_typescript::LANGUAGE_TSX.into(),
        "js" | "jsx" | "mjs" | "cjs" => tree_sitter_javascript::LANGUAGE.into(),
        _ => return None,
    };
    let mut parser = Parser::new();
    parser.set_language(&language).ok()?;
    parser.parse(text, None)
}

pub fn text<'a>(node: Node<'_>, src: &'a str) -> &'a str {
    src.get(node.byte_range()).unwrap_or("")
}

/// Zero-based line and UTF-16 column of `node`'s start.
pub fn position(node: Node<'_>, src: &str) -> (u32, u32) {
    let p = node.start_position();
    let line_start = node.start_byte() - p.column;
    (p.row as u32, utf16_column(&src[line_start..], p.column))
}

/// Every node of `kinds` under `root`, in document order (iterative,
/// bounded).
pub fn descendants<'t>(root: Node<'t>, kinds: &[&str], limit: usize) -> Vec<Node<'t>> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if kinds.contains(&node.kind()) {
            out.push(node);
            if out.len() >= limit {
                break;
            }
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'t>> = node.named_children(&mut cursor).collect();
        stack.extend(children.into_iter().rev());
    }
    out
}

/// Whether any node of `kinds` is under `root` (bounded walk).
pub fn contains(root: Node<'_>, kinds: &[&str]) -> bool {
    !descendants(root, kinds, 1).is_empty()
}

/// The value of a string literal, or of a template string without
/// substitutions.
pub fn string_value(node: Node<'_>, src: &str) -> Option<String> {
    match node.kind() {
        "string" => {
            let t = text(node, src);
            Some(t.get(1..t.len().saturating_sub(1))?.to_owned())
        }
        "template_string" => {
            let mut cursor = node.walk();
            if node
                .named_children(&mut cursor)
                .any(|c| c.kind() == "template_substitution")
            {
                return None;
            }
            let t = text(node, src);
            Some(t.get(1..t.len().saturating_sub(1))?.to_owned())
        }
        _ => None,
    }
}

/// The pairs of an object literal: key text and value node.
pub fn pairs<'t>(object: Node<'t>, src: &str) -> Vec<(String, Node<'t>)> {
    let mut cursor = object.walk();
    object
        .named_children(&mut cursor)
        .filter(|c| c.kind() == "pair")
        .filter_map(|p| {
            let key = p.child_by_field_name("key")?;
            let value = p.child_by_field_name("value")?;
            let key = string_value(key, src).unwrap_or_else(|| text(key, src).to_owned());
            Some((key, value))
        })
        .collect()
}

pub fn pair<'t>(object: Node<'t>, key: &str, src: &str) -> Option<Node<'t>> {
    pairs(object, src)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

/// The file's relative imports: local name → module specifier as written
/// (`import Orders from "./Orders.vue"`, `import { A as B } from "./a"`).
pub fn imports(root: Node<'_>, src: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut cursor = root.walk();
    for statement in root
        .named_children(&mut cursor)
        .filter(|c| c.kind() == "import_statement")
    {
        let Some(source) = statement
            .child_by_field_name("source")
            .and_then(|s| string_value(s, src))
        else {
            continue;
        };
        for id in descendants(statement, &["identifier"], 64) {
            // In `{ A as B }` the local name is the last identifier.
            if let Some(parent) = id.parent()
                && parent.kind() == "import_specifier"
                && parent.child_by_field_name("alias").is_some_and(|a| a != id)
            {
                continue;
            }
            out.insert(text(id, src).to_owned(), source.clone());
        }
    }
    out
}

/// The function name and receiver of a call (`app.get(…)` → (`get`,
/// `app`), `express()` → (`express`, none)).
pub fn call<'t>(node: Node<'t>, src: &str) -> Option<(String, Option<Node<'t>>)> {
    if node.kind() != "call_expression" {
        return None;
    }
    let function = node.child_by_field_name("function")?;
    match function.kind() {
        "identifier" => Some((text(function, src).to_owned(), None)),
        "member_expression" => Some((
            text(function.child_by_field_name("property")?, src).to_owned(),
            function.child_by_field_name("object"),
        )),
        _ => None,
    }
}

pub fn arguments<'t>(call: Node<'t>) -> Vec<Node<'t>> {
    let Some(args) = call.child_by_field_name("arguments") else {
        return Vec::new();
    };
    let mut cursor = args.walk();
    args.named_children(&mut cursor)
        .filter(|c| c.kind() != "comment")
        .collect()
}

/// The first `import("…")` specifier under `node`, as written.
pub fn dynamic_import(node: Node<'_>, src: &str) -> Option<String> {
    descendants(node, &["call_expression"], 16)
        .into_iter()
        .find(|c| {
            c.child_by_field_name("function")
                .is_some_and(|f| f.kind() == "import")
        })
        .and_then(|c| arguments(c).first().and_then(|a| string_value(*a, src)))
}

/// Joins nested route paths (`/` + `orders` → `/orders`); an absolute
/// child path stands alone.
pub fn join_route(parent: &str, path: &str) -> String {
    let joined = if path.starts_with('/') || parent.is_empty() {
        path.to_owned()
    } else {
        format!("{}/{}", parent.trim_end_matches('/'), path)
    };
    let joined = if joined.len() > 1 {
        joined.trim_end_matches('/').to_owned()
    } else {
        joined
    };
    if joined.starts_with('/') {
        joined
    } else {
        format!("/{joined}")
    }
}

/// Route objects (`{ path: "orders", component: X }`) under `root` whose
/// path is a string, with their path joined to the paths of the route
/// objects they are nested in (`children` arrays).
pub fn route_objects<'t>(root: Node<'t>, src: &str, limit: usize) -> Vec<(String, Node<'t>)> {
    let mut out = Vec::new();
    for object in descendants(root, &["object"], limit) {
        let Some(path) = pair(object, "path", src).and_then(|v| string_value(v, src)) else {
            continue;
        };
        // Walk up through `children: [ … ]` to the enclosing routes.
        let mut full = path;
        let mut at = object;
        for _ in 0..32 {
            let Some(array) = at.parent().filter(|p| p.kind() == "array") else {
                break;
            };
            let Some(pair_node) = array.parent().filter(|p| p.kind() == "pair") else {
                break;
            };
            let Some(parent) = pair_node.parent().filter(|p| p.kind() == "object") else {
                break;
            };
            let Some(parent_path) = pair(parent, "path", src).and_then(|v| string_value(v, src))
            else {
                break;
            };
            full = join_route(&parent_path, &full);
            at = parent;
        }
        out.push((join_route("", &full), object));
    }
    out
}
