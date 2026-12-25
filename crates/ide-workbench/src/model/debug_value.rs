//! One paused value, laid out for reading (P4-037): a list of objects as a
//! table, a list, an object's fields, or text that holds JSON or XML.
//!
//! Everything shown was reported by the debugger for the current stop;
//! nothing here is inferred. A debugger may run the program's code to list
//! a value (a `repr`, a property getter), so the rows of a table are read
//! on their own only from debuggers known not to. With any other, the
//! person asks for them first. A value the debugger marks lazy is never
//! read here.

use ide_core::debug::{Children, Variable};

/// Rows whose fields are read at a time.
pub const ROWS_AT_ONCE: usize = 40;
/// Columns of a table; the others are counted.
const MAX_COLUMNS: usize = 20;
/// Lines of a formatted text.
const MAX_LINES: usize = 2_000;

/// How a value is laid out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// The debugger has not answered yet.
    Loading,
    Failed(String),
    /// Text, by lines. `format` names what it was recognised as.
    Text {
        format: &'static str,
        lines: Vec<String>,
    },
    /// Rows of cells below `columns`; the first column is the position or
    /// the name.
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    /// Neither text nor parts: the value itself.
    Single,
}

/// A value as the Value tab shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueView {
    /// The name, and the type when the debugger gives one.
    pub title: String,
    /// What the debugger shows for the whole value.
    pub value: String,
    pub shape: Shape,
    /// What is not shown, and why.
    pub notes: Vec<String>,
    /// References of the next rows to read, in order.
    pub unread: Vec<i64>,
    /// Those rows need the person's word: reading them can run code.
    pub ask: bool,
}

/// Lay out `variable`, whose parts the debugger answered with (`children`).
/// `of` gives the parts of one of them, once read; `pure` says that this
/// debugger lists values without running code.
pub fn layout<'a>(
    variable: &Variable,
    children: Option<&Children>,
    of: impl Fn(i64) -> Option<&'a Children>,
    pure: bool,
) -> ValueView {
    let mut view = ValueView {
        title: match &variable.type_name {
            Some(t) => format!("{}: {t}", variable.name),
            None => variable.name.clone(),
        },
        value: variable.value.clone(),
        shape: Shape::Single,
        notes: Vec::new(),
        unread: Vec::new(),
        ask: false,
    };
    if let Some(shape) = text(&variable.value, &mut view.notes) {
        view.shape = shape;
        return view;
    }
    if variable.reference <= 0 {
        return view;
    }
    if variable.lazy {
        view.notes
            .push("Opening this value runs code in the program. Open it in Variables.".into());
        return view;
    }
    let (items, truncated) = match children {
        None | Some(Children::Loading) => {
            view.shape = Shape::Loading;
            return view;
        }
        Some(Children::Failed(e)) => {
            view.shape = Shape::Failed(e.clone());
            return view;
        }
        Some(Children::Loaded { items, truncated }) => (items, *truncated),
    };
    let elements: Vec<&Variable> = items.iter().filter(|v| is_position(&v.name)).collect();
    if elements.is_empty() {
        let shown: Vec<&Variable> = items.iter().filter(|v| !is_group(&v.name)).collect();
        view.shape = fields(&shown);
        if truncated {
            view.notes
                .push(format!("Only the first {} parts are shown.", items.len()));
        }
        return view;
    }
    if truncated {
        view.notes.push(format!(
            "Only the first {} elements are shown.",
            elements.len()
        ));
    }
    let structured = elements.iter().any(|v| v.reference > 0 && !v.lazy);
    if !structured {
        view.shape = Shape::Table {
            columns: vec!["#".into(), "Value".into()],
            rows: elements
                .iter()
                .map(|v| vec![position(&v.name), v.value.clone()])
                .collect(),
        };
        return view;
    }
    view.shape = table(&elements, &of, &mut view.notes);
    view.unread = elements
        .iter()
        .filter(|v| v.reference > 0 && !v.lazy && of(v.reference).is_none())
        .map(|v| v.reference)
        .take(ROWS_AT_ONCE)
        .collect();
    view.ask = !pure && !view.unread.is_empty();
    view
}

/// The parts of an object: name, value, type.
fn fields(items: &[&Variable]) -> Shape {
    let typed = items.iter().any(|v| v.type_name.is_some());
    let mut columns = vec!["Name".to_owned(), "Value".to_owned()];
    if typed {
        columns.push("Type".into());
    }
    let rows = items
        .iter()
        .map(|v| {
            let value = if v.lazy {
                "(reading it runs code)".to_owned()
            } else {
                v.value.clone()
            };
            let mut row = vec![v.name.clone(), value];
            if typed {
                row.push(v.type_name.clone().unwrap_or_default());
            }
            row
        })
        .collect();
    Shape::Table { columns, rows }
}

/// A row per element and a column per field any read element has.
fn table<'a>(
    elements: &[&Variable],
    of: &impl Fn(i64) -> Option<&'a Children>,
    notes: &mut Vec<String>,
) -> Shape {
    let mut names: Vec<&str> = Vec::new();
    let parts: Vec<&[Variable]> = elements
        .iter()
        .map(|v| match (v.reference > 0).then(|| of(v.reference)) {
            Some(Some(Children::Loaded { items, .. })) => items.as_slice(),
            _ => &[],
        })
        .collect();
    let mut dropped = 0;
    for part in parts.iter().flat_map(|p| p.iter()) {
        if is_group(&part.name) || names.contains(&part.name.as_str()) {
            continue;
        }
        if names.len() < MAX_COLUMNS {
            names.push(&part.name);
        } else {
            dropped += 1;
        }
    }
    if dropped > 0 {
        notes.push(format!("Only the first {MAX_COLUMNS} fields are shown."));
    }
    // The element as a whole, while it has no fields to show.
    let whole = names.is_empty() || parts.iter().any(|p| p.is_empty());
    let mut columns = vec!["#".to_owned()];
    if whole {
        columns.push("Value".into());
    }
    columns.extend(names.iter().map(|n| (*n).to_owned()));
    let rows = elements
        .iter()
        .zip(&parts)
        .map(|(element, parts)| {
            let mut row = vec![position(&element.name)];
            if whole {
                row.push(element.value.clone());
            }
            row.extend(names.iter().map(|name| {
                parts
                    .iter()
                    .find(|p| p.name == *name)
                    .map(|p| {
                        if p.lazy {
                            "(reading it runs code)".to_owned()
                        } else {
                            p.value.clone()
                        }
                    })
                    .unwrap_or_default()
            }));
            row
        })
        .collect();
    Shape::Table { columns, rows }
}

/// `[3]` and `3`, and debugpy's zero-padded `003`.
fn is_position(name: &str) -> bool {
    let inner = position(name);
    !inner.is_empty() && inner.len() < 20 && inner.bytes().all(|b| b.is_ascii_digit())
}

fn position(name: &str) -> String {
    name.strip_prefix('[')
        .and_then(|n| n.strip_suffix(']'))
        .unwrap_or(name)
        .to_owned()
}

/// What a debugger adds beside a value's own parts: debugpy's groups and
/// JavaScript's internal slots.
fn is_group(name: &str) -> bool {
    name.starts_with("[[")
        || matches!(
            name,
            "special variables" | "function variables" | "class variables" | "protected variables"
        )
}

/// A quoted value as lines, formatted when it holds JSON or XML.
fn text(value: &str, notes: &mut Vec<String>) -> Option<Shape> {
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let rest = &value[1..];
    let (inner, cut) = match rest.strip_suffix(quote) {
        Some(inner) => (inner, false),
        // Shortened by the debugger or by the session's limit.
        None => (rest.trim_end_matches('…').trim_end_matches("..."), true),
    };
    let plain = unescape(inner);
    if cut {
        notes.push("The debugger gave only the beginning of this text.".into());
    }
    let trimmed = plain.trim();
    let (format, laid_out) = if !cut && trimmed.starts_with(['{', '[']) {
        match serde_json::from_str::<serde_json::Value>(trimmed) {
            Ok(json) => (
                "JSON",
                serde_json::to_string_pretty(&json).unwrap_or_else(|_| plain.clone()),
            ),
            Err(_) => ("Text", plain.clone()),
        }
    } else if !cut && trimmed.starts_with('<') && trimmed.ends_with('>') {
        ("XML", indent_xml(trimmed))
    } else {
        ("Text", plain.clone())
    };
    let mut lines = laid_out.lines();
    let kept = lines.by_ref().take(MAX_LINES).map(str::to_owned).collect();
    if lines.next().is_some() {
        notes.push(format!("Only the first {MAX_LINES} lines are shown."));
    }
    Some(Shape::Text {
        format,
        lines: kept,
    })
}

/// The escapes C, C#, Java, JavaScript, Python and Rust share. Anything
/// else stays as the debugger wrote it.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(c @ ('"' | '\'' | '\\')) => out.push(c),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// A line per tag, indented by nesting. Only the space between tags
/// changes; text stays beside the tag that holds it.
fn indent_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let mut depth = 0usize;
    let mut rest = text;
    // Whether the open element holds text, so its end tag stays beside it.
    let mut inline = false;
    while let Some(start) = rest.find('<') {
        let held = rest[..start].trim();
        if !held.is_empty() {
            out.push_str(held);
            inline = true;
        }
        rest = &rest[start..];
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map(|i| i + 3)
        } else if rest.starts_with("<![CDATA[") {
            rest.find("]]>").map(|i| i + 3)
        } else {
            rest.find('>').map(|i| i + 1)
        };
        let Some(end) = end else { break };
        let tag = &rest[..end];
        let closes = tag.starts_with("</");
        if closes {
            depth = depth.saturating_sub(1);
        }
        if !(out.is_empty() || closes && inline) {
            out.push('\n');
            out.push_str(&"  ".repeat(depth));
        }
        out.push_str(tag);
        inline = false;
        if !closes && !tag.ends_with("/>") && !tag[1..].starts_with(['!', '?']) {
            depth += 1;
            // `<a></a>` stays on one line.
            inline = rest[end..].starts_with("</");
        }
        rest = &rest[end..];
    }
    out.push_str(rest.trim());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var(name: &str, value: &str, reference: i64) -> Variable {
        Variable {
            name: name.into(),
            value: value.into(),
            type_name: None,
            reference,
            lazy: false,
            memory_reference: None,
        }
    }

    fn loaded(items: Vec<Variable>) -> Children {
        Children::Loaded {
            items,
            truncated: false,
        }
    }

    fn none<'a>(_: i64) -> Option<&'a Children> {
        None
    }

    fn lines(value: &str) -> (&'static str, String) {
        match layout(&var("s", value, 0), None, none, true).shape {
            Shape::Text { format, lines } => (format, lines.join("\n")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn objects_become_a_table_with_a_column_per_field() {
        let list = loaded(vec![
            var("[0]", "Item", 11),
            var("[1]", "Item", 12),
            var("[2]", "null", 0),
            var("special variables", "", 13),
        ]);
        let first = loaded(vec![var("id", "1", 0), var("name", "\"tea\"", 0)]);
        let mut getter = var("total", "", 20);
        getter.lazy = true;
        let second = loaded(vec![var("id", "2", 0), getter]);
        let of = |r: i64| match r {
            11 => Some(&first),
            12 => Some(&second),
            _ => None,
        };
        let view = layout(&var("items", "size=3", 1), Some(&list), of, true);
        let Shape::Table { columns, rows } = view.shape else {
            panic!("{view:?}")
        };
        assert_eq!(columns, ["#", "Value", "id", "name", "total"]);
        assert_eq!(rows[0], ["0", "Item", "1", "\"tea\"", ""]);
        assert_eq!(rows[1], ["1", "Item", "2", "", "(reading it runs code)"]);
        assert_eq!(rows[2], ["2", "null", "", "", ""]);
        assert!(view.unread.is_empty() && !view.ask);
    }

    #[test]
    fn rows_are_read_on_their_own_only_when_that_runs_no_code() {
        let list = loaded(
            (0..100)
                .map(|i| var(&i.to_string(), "Item", 100 + i))
                .collect(),
        );
        let ask = |pure| {
            let v = layout(&var("items", "list", 1), Some(&list), none, pure);
            (v.unread.len(), v.unread[0], v.ask)
        };
        assert_eq!(ask(true), (ROWS_AT_ONCE, 100, false));
        assert_eq!(ask(false), (ROWS_AT_ONCE, 100, true));
        // A value the debugger marks lazy is never read, whoever asks.
        let mut lazy = var("total", "", 9);
        lazy.lazy = true;
        let view = layout(&lazy, None, none, true);
        assert_eq!(view.shape, Shape::Single);
        assert!(view.unread.is_empty() && view.notes[0].contains("runs code"));
    }

    #[test]
    fn plain_lists_and_objects_need_no_more_reading() {
        let list = loaded(vec![
            var("0", "5", 0),
            var("1", "6", 0),
            var("length", "2", 0),
        ]);
        let view = layout(&var("a", "(2) [5, 6]", 1), Some(&list), none, false);
        assert!(view.unread.is_empty());
        assert_eq!(
            view.shape,
            Shape::Table {
                columns: vec!["#".into(), "Value".into()],
                rows: vec![vec!["0".into(), "5".into()], vec!["1".into(), "6".into()]],
            }
        );
        let object = loaded(vec![var("x", "1", 0), var("[[Prototype]]", "Object", 3)]);
        let view = layout(&var("p", "{x: 1}", 1), Some(&object), none, false);
        assert_eq!(
            view.shape,
            Shape::Table {
                columns: vec!["Name".into(), "Value".into()],
                rows: vec![vec!["x".into(), "1".into()]],
            }
        );
    }

    #[test]
    fn json_and_xml_text_is_laid_out_and_other_text_unescaped() {
        assert_eq!(
            lines(r#""{\"id\":1,\"tags\":[]}""#),
            ("JSON", "{\n  \"id\": 1,\n  \"tags\": []\n}".into())
        );
        assert_eq!(
            lines("'<a x=\"1\"><b>tea &amp; milk</b><c/><d></d></a>'"),
            (
                "XML",
                "<a x=\"1\">\n  <b>tea &amp; milk</b>\n  <c/>\n  <d></d>\n</a>".into()
            )
        );
        assert_eq!(lines(r#""one\ntwo\q""#), ("Text", "one\ntwo\\q".into()));
        assert_eq!(lines("'{not json}'"), ("Text", "{not json}".into()));
        // Cut text is shown as it is and said to be incomplete.
        let view = layout(&var("s", "\"{\\\"a\\\":…", 0), None, none, true);
        assert_eq!(
            view.shape,
            Shape::Text {
                format: "Text",
                lines: vec!["{\"a\":".into()],
            }
        );
        assert!(view.notes[0].contains("only the beginning"));
    }
}
