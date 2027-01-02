//! Small helpers over the Java Tree-sitter tree for framework modules.

use std::cell::RefCell;

use ide_language_api::relations::utf16_column;
use tree_sitter::{Node, Parser, Tree};

/// Largest Java file read for facts.
pub const MAX_SOURCE: usize = 1024 * 1024;

thread_local! {
    /// The last text and its tree. The modules read one file after the
    /// other, each for itself, and the thread ends with the scan.
    static LAST: RefCell<Option<(String, Tree)>> = const { RefCell::new(None) };
}

/// The tree of a Java file, read once for all modules.
pub fn parse(text: &str) -> Option<Tree> {
    if text.len() > MAX_SOURCE {
        return None;
    }
    LAST.with_borrow_mut(|last| {
        if let Some((_, tree)) = last.as_ref().filter(|(of, _)| of == text) {
            return Some(tree.clone());
        }
        let tree = read(text)?;
        *last = Some((text.to_owned(), tree.clone()));
        Some(tree)
    })
}

fn read(text: &str) -> Option<Tree> {
    let mut parser = Parser::new();
    let language: tree_sitter::Language = tree_sitter_java::LANGUAGE.into();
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

/// One annotation: its simple name and node.
pub struct Annotation<'t> {
    pub name: String,
    pub node: Node<'t>,
}

/// The annotations in the `modifiers` of a declaration.
pub fn annotations<'t>(decl: Node<'t>, src: &str) -> Vec<Annotation<'t>> {
    let mut cursor = decl.walk();
    let Some(modifiers) = decl
        .named_children(&mut cursor)
        .find(|c| c.kind() == "modifiers")
    else {
        return Vec::new();
    };
    let mut c2 = modifiers.walk();
    modifiers
        .named_children(&mut c2)
        .filter(|c| c.kind() == "annotation" || c.kind() == "marker_annotation")
        .filter_map(|a| {
            let name = a.child_by_field_name("name")?;
            let name = text(name, src);
            Some(Annotation {
                name: name.rsplit('.').next().unwrap_or(name).to_owned(),
                node: a,
            })
        })
        .collect()
}

pub fn has(annotations: &[Annotation<'_>], names: &[&str]) -> bool {
    annotations.iter().any(|a| names.contains(&a.name.as_str()))
}

/// The value of a string literal node (escapes left as written).
pub fn string_value(node: Node<'_>, src: &str) -> Option<String> {
    if node.kind() != "string_literal" {
        return None;
    }
    let t = text(node, src);
    let t = t.strip_prefix('"')?.strip_suffix('"')?;
    Some(t.to_owned())
}

/// The strings of an annotation element: the bare value
/// (`@X("a")`, `@X({"a", "b"})`) when `keys` contains `value`, or the
/// named elements in `keys` (`path = "/a"`).
pub fn annotation_strings(annotation: Node<'_>, keys: &[&str], src: &str) -> Vec<String> {
    let Some(args) = annotation.child_by_field_name("arguments") else {
        return Vec::new();
    };
    let strings = |value: Node<'_>| -> Vec<String> {
        match value.kind() {
            "string_literal" => string_value(value, src).into_iter().collect(),
            "element_value_array_initializer" => {
                let mut cursor = value.walk();
                value
                    .named_children(&mut cursor)
                    .filter_map(|v| string_value(v, src))
                    .collect()
            }
            _ => Vec::new(),
        }
    };
    let mut out = Vec::new();
    let mut cursor = args.walk();
    for child in args.named_children(&mut cursor) {
        if child.kind() == "element_value_pair" {
            let key = child
                .child_by_field_name("key")
                .map(|k| text(k, src))
                .unwrap_or_default();
            if keys.contains(&key)
                && let Some(value) = child.child_by_field_name("value")
            {
                out.extend(strings(value));
            }
        } else if keys.contains(&"value") {
            out.extend(strings(child));
        }
    }
    out
}

/// The text of a named annotation element (`method = RequestMethod.PUT`).
pub fn annotation_element<'a>(annotation: Node<'_>, key: &str, src: &'a str) -> Option<&'a str> {
    let args = annotation.child_by_field_name("arguments")?;
    let mut cursor = args.walk();
    let found = args.named_children(&mut cursor).find(|c| {
        c.kind() == "element_value_pair"
            && c.child_by_field_name("key").map(|k| text(k, src)) == Some(key)
    })?;
    found.child_by_field_name("value").map(|v| text(v, src))
}

/// A type's simple name without generic arguments, package or array
/// brackets (`java.util.List<Order>` → `List`).
pub fn simple_type(t: &str) -> String {
    let t = t.split('<').next().unwrap_or(t);
    let t = t.trim_end_matches("[]").trim();
    t.rsplit('.').next().unwrap_or(t).to_owned()
}

/// The element type of a collection type (`List<OrderItem>` →
/// `OrderItem`, `Map<K, V>` → `V`), or the type itself.
pub fn element_type(t: &str) -> String {
    match (t.find('<'), t.rfind('>')) {
        (Some(a), Some(b)) if a < b => {
            let inner = &t[a + 1..b];
            let last = inner.rsplit(',').next().unwrap_or(inner);
            simple_type(last.trim())
        }
        _ => simple_type(t),
    }
}

/// The type arguments of the first generic type in `t` as written.
pub fn type_arguments(t: &str) -> Vec<String> {
    match (t.find('<'), t.rfind('>')) {
        (Some(a), Some(b)) if a < b => t[a + 1..b]
            .split(',')
            .map(|s| simple_type(s.trim()))
            .collect(),
        _ => Vec::new(),
    }
}
