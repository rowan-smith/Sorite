//! Small helpers over the Python Tree-sitter tree for framework modules.

use ide_language_api::relations::utf16_column;
use tree_sitter::{Node, Parser, Tree};

/// Largest source read for facts.
pub const MAX_SOURCE: usize = 1024 * 1024;

pub fn parse(text: &str) -> Option<Tree> {
    if text.len() > MAX_SOURCE {
        return None;
    }
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .ok()?;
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

/// The value of a plain string literal (no interpolation, no implicit
/// concatenation).
pub fn string_value(node: Node<'_>, src: &str) -> Option<String> {
    if node.kind() != "string" {
        return None;
    }
    let mut cursor = node.walk();
    let mut value = String::new();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "string_start" | "string_end" => {}
            "string_content" => value.push_str(text(child, src)),
            // An f-string's `{…}`: not a constant.
            _ => return None,
        }
    }
    Some(value)
}

/// The dotted name a call calls (`app.route`, `path`), and the call's
/// argument list.
pub fn call<'t>(node: Node<'t>, src: &str) -> Option<(String, Node<'t>)> {
    if node.kind() != "call" {
        return None;
    }
    let function = node.child_by_field_name("function")?;
    let args = node.child_by_field_name("arguments")?;
    Some((text(function, src).to_owned(), args))
}

/// Positional arguments of an argument list.
pub fn positional<'t>(args: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = args.walk();
    args.named_children(&mut cursor)
        .filter(|c| !matches!(c.kind(), "keyword_argument" | "comment"))
        .collect()
}

/// A keyword argument's value.
pub fn keyword<'t>(args: Node<'t>, name: &str, src: &str) -> Option<Node<'t>> {
    let mut cursor = args.walk();
    args.named_children(&mut cursor)
        .filter(|c| c.kind() == "keyword_argument")
        .find(|c| {
            c.child_by_field_name("name")
                .is_some_and(|n| text(n, src) == name)
        })
        .and_then(|c| c.child_by_field_name("value"))
}

/// The last part of a dotted name (`views.order_list` → `order_list`).
pub fn last_part(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// The string items of a list or tuple literal.
pub fn strings(node: Node<'_>, src: &str) -> Vec<String> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter_map(|c| string_value(c, src))
        .collect()
}

/// The base classes of a class definition, as written.
pub fn bases(class: Node<'_>, src: &str) -> Vec<String> {
    let Some(list) = class.child_by_field_name("superclasses") else {
        return Vec::new();
    };
    let mut cursor = list.walk();
    list.named_children(&mut cursor)
        .filter(|c| c.kind() != "keyword_argument")
        .map(|c| text(c, src).to_owned())
        .collect()
}

/// A class's keyword arguments (`class Order(SQLModel, table=True)`).
pub fn class_keyword<'t>(class: Node<'t>, name: &str, src: &str) -> Option<Node<'t>> {
    keyword(class.child_by_field_name("superclasses")?, name, src)
}

/// The statements of a class body: (target name, value) of each plain or
/// annotated assignment, with the annotation.
pub fn class_assignments<'t>(
    class: Node<'t>,
    src: &str,
) -> Vec<(String, Option<Node<'t>>, Option<Node<'t>>, Node<'t>)> {
    let Some(body) = class.child_by_field_name("body") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut cursor = body.walk();
    for statement in body.named_children(&mut cursor) {
        if statement.kind() != "expression_statement" {
            continue;
        }
        let Some(assignment) = statement.named_child(0) else {
            continue;
        };
        if assignment.kind() != "assignment" {
            continue;
        }
        let Some(left) = assignment.child_by_field_name("left") else {
            continue;
        };
        if left.kind() != "identifier" {
            continue;
        }
        out.push((
            text(left, src).to_owned(),
            assignment.child_by_field_name("type"),
            assignment.child_by_field_name("right"),
            assignment,
        ));
    }
    out
}

/// Module-level assignments: (name, value, node).
pub fn module_assignments<'t>(root: Node<'t>, src: &str) -> Vec<(String, Node<'t>, Node<'t>)> {
    let mut out = Vec::new();
    let mut cursor = root.walk();
    for statement in root.named_children(&mut cursor) {
        if statement.kind() != "expression_statement" {
            continue;
        }
        let Some(assignment) = statement.named_child(0) else {
            continue;
        };
        if assignment.kind() != "assignment" {
            continue;
        }
        if let (Some(left), Some(right)) = (
            assignment.child_by_field_name("left"),
            assignment.child_by_field_name("right"),
        ) && left.kind() == "identifier"
        {
            out.push((text(left, src).to_owned(), right, assignment));
        }
    }
    out
}

/// A decorated function: (decorator expressions, function name node,
/// function definition).
pub fn decorated_functions<'t>(root: Node<'t>) -> Vec<(Vec<Node<'t>>, Node<'t>)> {
    let mut out = Vec::new();
    for node in descendants(root, &["decorated_definition"], 100_000) {
        let Some(definition) = node.child_by_field_name("definition") else {
            continue;
        };
        if definition.kind() != "function_definition" {
            continue;
        }
        let mut cursor = node.walk();
        let decorators: Vec<Node<'t>> = node
            .named_children(&mut cursor)
            .filter(|c| c.kind() == "decorator")
            .filter_map(|d| d.named_child(0))
            .collect();
        out.push((decorators, definition));
    }
    out
}

/// Join a blueprint's `url_prefix` and a rule as Flask does: an empty
/// rule is the prefix itself, otherwise one `/` between them
/// (`/orders` + `/` → `/orders/`, `/orders` + `/{id}` → `/orders/{id}`).
pub fn join_route(prefix: &str, path: &str) -> String {
    if prefix.is_empty() {
        return if path.is_empty() {
            "/".into()
        } else {
            path.to_owned()
        };
    }
    if path.is_empty() {
        return prefix.to_owned();
    }
    format!(
        "{}/{}",
        prefix.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

/// The group of an endpoint declared at `node` (ADR 0109 `group`): the
/// file, the functions around it and the receiver (`app`, a blueprint or
/// router). Routes declared inside a function (a test, an application
/// factory) belong to that function's application, and a blueprint or
/// router is mounted with a prefix only its registration knows, so routes
/// of different groups never conflict.
pub fn group(rel: &str, node: Node<'_>, src: &str, receiver: &str) -> String {
    let mut names = Vec::new();
    let mut current = node.parent();
    while let Some(n) = current {
        if n.kind() == "function_definition"
            && let Some(name) = n.child_by_field_name("name")
        {
            names.push(text(name, src).to_owned());
        }
        current = n.parent();
    }
    names.reverse();
    format!("{rel}:{}:{receiver}", names.join("."))
}
