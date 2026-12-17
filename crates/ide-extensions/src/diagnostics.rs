//! `validate`: every problem of a manifest, with positions (PF-013).
//!
//! The entry point for the editor (manifests are also checked against the
//! bundled JSON Schema there) and for a future `sorite-ext validate`
//! command. Positions come from the TOML parser for syntax errors and from
//! a span-preserving parse for the key path of every other problem.

use std::ops::Range;

use toml_edit::{Document, Item, Value};

use crate::manifest::{Problem, check};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

/// One problem, for people and tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    /// Key path, such as `contributes.commands.2.icon`; empty for the file.
    pub path: String,
    /// Byte range in the manifest text.
    pub range: Range<usize>,
    /// 1-based line and column (in characters) of the range's start.
    pub line: usize,
    pub column: usize,
}

/// Every problem of a manifest, in the order found. Empty when it is valid
/// and uses no old ids.
pub fn validate(text: &str) -> Vec<Diagnostic> {
    let (_, problems) = check(text);
    let document = if problems.iter().any(|p| p.span.is_none()) {
        Document::parse(text).ok()
    } else {
        None
    };
    problems
        .into_iter()
        .map(|problem| {
            let Problem {
                path,
                error,
                warning,
                span,
            } = problem;
            let range = span
                .or_else(|| document.as_ref().and_then(|d| locate(d, &path)))
                .unwrap_or(0..0);
            let (line, column) = line_column(text, range.start);
            Diagnostic {
                severity: if warning {
                    Severity::Warning
                } else {
                    Severity::Error
                },
                message: error.to_string(),
                path,
                range,
                line,
                column,
            }
        })
        .collect()
}

/// The span of the deepest item of `path` that exists.
fn locate(document: &Document<&str>, path: &str) -> Option<Range<usize>> {
    if path.is_empty() {
        return None;
    }
    let mut node = Node::Table(document.as_table());
    let mut found = None;
    for segment in path.split('.') {
        let index = segment.parse::<usize>().ok();
        let next = match (node, index) {
            (Node::Table(table), _) => table.get_key_value(segment).map(|(key, item)| {
                found = key.span().or(found.clone());
                Node::of(item)
            }),
            (Node::Tables(array), Some(i)) => array.get(i).map(Node::Table),
            (Node::Value(Value::Array(array)), Some(i)) => array.get(i).map(Node::Value),
            (Node::Value(Value::InlineTable(table)), None) => {
                if let Some(key) = table.key(segment) {
                    found = key.span().or(found.clone());
                }
                table.get(segment).map(Node::Value)
            }
            _ => None,
        };
        let Some(next) = next else { break };
        found = next.span().or(found);
        node = next;
    }
    found
}

#[derive(Clone, Copy)]
enum Node<'a> {
    Table(&'a toml_edit::Table),
    Tables(&'a toml_edit::ArrayOfTables),
    Value(&'a Value),
    Empty,
}

impl<'a> Node<'a> {
    fn of(item: &'a Item) -> Self {
        match item {
            Item::Table(table) => Node::Table(table),
            Item::ArrayOfTables(array) => Node::Tables(array),
            Item::Value(value) => Node::Value(value),
            Item::None => Node::Empty,
        }
    }

    fn span(self) -> Option<Range<usize>> {
        match self {
            Node::Table(table) => table.span(),
            Node::Tables(array) => array.span(),
            Node::Value(value) => value.span(),
            Node::Empty => None,
        }
    }
}

fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, column)
}

#[cfg(test)]
mod tests {
    use super::*;

    const V4: &str = r#"manifest_version = 4
id = "example.go"
name = "Go"
version = "1.0.0"
activation = ["onLanguage:go", "onTimer:5"]
permissions = [{ name = "workspace.read", reason = "" }]

[host]
api = "^0.1"

[[contributes.commands]]
id = "run"
title = "Run"
action = { insert_text = "x" }
icon = "skull"
"#;

    #[test]
    fn every_problem_is_reported_with_its_position() {
        let found = validate(V4);
        let at = |path: &str| {
            found
                .iter()
                .find(|d| d.path == path)
                .unwrap_or_else(|| panic!("{path}: {found:#?}"))
        };
        assert_eq!(found.len(), 3, "{found:#?}");
        let event = at("activation.1");
        assert_eq!((event.line, event.column), (5, 32));
        assert_eq!(&V4[event.range.clone()], "\"onTimer:5\"");
        let reason = at("permissions.0.reason");
        assert_eq!(&V4[reason.range.clone()], "\"\"");
        let icon = at("contributes.commands.0.icon");
        assert_eq!(&V4[icon.range.clone()], "\"skull\"");
        assert!(found.iter().all(|d| d.severity == Severity::Error));
    }

    #[test]
    fn syntax_errors_have_positions_and_old_ids_are_not_rewritten() {
        let broken = validate("manifest_version = 4\nid = \n");
        assert_eq!(broken.len(), 1);
        assert_eq!(broken[0].line, 2);
        // The `axiom.*` ids of the working name are not aliases any more
        // (2026-12-17 rename): nothing rewrites them or points at the new id.
        let old = V4
            .replace(", \"onTimer:5\"", "")
            .replace("reason = \"\"", "reason = \"Lists packages\"")
            .replace("icon = \"skull\"", "")
            + "\n[[contributes.capabilities]]\ncontract = \"sorite.testing\"\nversion = 1\nprovider = \"axiom.rust/cargo\"\n";
        assert!(
            validate(&old)
                .iter()
                .all(|d| !d.message.contains("sorite.rust/cargo")),
            "{:#?}",
            validate(&old)
        );
    }
}
