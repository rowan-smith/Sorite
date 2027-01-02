//! Small helpers over the C# Tree-sitter tree for framework modules.

use ide_language_api::injection::type_key;
use std::cell::RefCell;

use ide_language_api::relations::utf16_column;
use tree_sitter::{Node, Parser, Tree};

/// Largest C# file read for facts.
pub const MAX_SOURCE: usize = 1024 * 1024;

thread_local! {
    /// The last text and its tree. The modules read one file after the
    /// other, each for itself, and the thread ends with the scan.
    static LAST: RefCell<Option<(String, Tree)>> = const { RefCell::new(None) };
}

/// The tree of a C# file, read once for all modules.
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
    let language: tree_sitter::Language = tree_sitter_c_sharp::LANGUAGE.into();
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
    let line = &src[line_start..];
    (p.row as u32, utf16_column(line, p.column))
}

/// Every node of `kinds` under `root` and `root` itself, in order
/// (iterative, bounded).
pub fn descendants<'t>(root: Node<'t>, kinds: &[&str], limit: usize) -> Vec<Node<'t>> {
    // Numbers compare faster than names, and this visits every node.
    let language = root.language();
    let ids: Vec<u16> = (kinds.iter())
        .map(|k| language.id_for_node_kind(k, true))
        .collect();
    let mut out = Vec::new();
    let mut cursor = root.walk();
    loop {
        let node = cursor.node();
        if ids.contains(&node.kind_id()) {
            out.push(node);
            if out.len() >= limit {
                return out;
            }
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return out;
            }
        }
    }
}

/// The classes of a file and its calls, from one walk.
pub fn classes_and_calls<'t>(root: Node<'t>) -> (Vec<Node<'t>>, Vec<Node<'t>>) {
    let kinds = ["class_declaration", "invocation_expression"];
    (descendants(root, &kinds, 100_000).into_iter()).partition(|n| n.kind() == kinds[0])
}

/// The value of a C# string literal node (regular or verbatim; `None`
/// for interpolated strings, whose value is not known statically).
pub fn string_value(node: Node<'_>, src: &str) -> Option<String> {
    match node.kind() {
        "string_literal" => {
            let raw = text(node, src);
            let inner = raw.strip_prefix('"')?.strip_suffix('"')?;
            Some(inner.replace("\\\"", "\"").replace("\\\\", "\\"))
        }
        "verbatim_string_literal" => {
            let raw = text(node, src);
            let inner = raw.strip_prefix("@\"")?.strip_suffix('"')?;
            Some(inner.replace("\"\"", "\""))
        }
        "raw_string_literal" => {
            let raw = text(node, src).trim_matches('"');
            Some(raw.to_owned())
        }
        _ => None,
    }
}

/// The string value of the first argument of an argument list.
pub fn first_string_argument(args: Node<'_>, src: &str) -> Option<String> {
    let mut cursor = args.walk();
    let first = args.named_children(&mut cursor).next()?;
    let expr = last_named(first)?;
    string_value(expr, src)
}

/// The `n`th argument's expression.
pub fn argument(args: Node<'_>, n: usize) -> Option<Node<'_>> {
    let mut cursor = args.walk();
    let arg = args
        .named_children(&mut cursor)
        .filter(|c| c.kind() == "argument")
        .nth(n)?;
    last_named(arg)
}

/// Attributes on a declaration: (name without `Attribute`, its node).
pub fn attributes<'t>(decl: Node<'t>, src: &str) -> Vec<(String, Node<'t>)> {
    let mut out = Vec::new();
    let mut cursor = decl.walk();
    for list in decl
        .named_children(&mut cursor)
        .filter(|c| c.kind() == "attribute_list")
    {
        let mut c2 = list.walk();
        for attr in list
            .named_children(&mut c2)
            .filter(|c| c.kind() == "attribute")
        {
            if let Some(name) = attr.child_by_field_name("name") {
                let full = text(name, src);
                let simple = full.rsplit('.').next().unwrap_or(full);
                let simple = simple.strip_suffix("Attribute").unwrap_or(simple);
                out.push((simple.to_owned(), attr));
            }
        }
    }
    out
}

/// The first string argument of an attribute (`[Route("api/x")]`).
pub fn attribute_string<'t>(attr: Node<'t>, src: &str) -> Option<(String, Node<'t>)> {
    let mut cursor = attr.walk();
    let args = attr
        .named_children(&mut cursor)
        .find(|c| c.kind() == "attribute_argument_list")?;
    let mut c2 = args.walk();
    let arg = args.named_children(&mut c2).next()?;
    let expr = last_named(arg)?;
    Some((string_value(expr, src)?, expr))
}

/// Simple names in a class's base list (`ControllerBase`, `DbContext`).
pub fn base_names(class: Node<'_>, src: &str) -> Vec<String> {
    let mut cursor = class.walk();
    let Some(bases) = class
        .named_children(&mut cursor)
        .find(|c| c.kind() == "base_list")
    else {
        return Vec::new();
    };
    let mut c2 = bases.walk();
    bases
        .named_children(&mut c2)
        .map(|b| simple_type_name(text(b, src)))
        .collect()
}

/// A type as written, without namespace, generic arguments or
/// nullability (`global::App.Orders<T>?` → `Orders`).
pub fn simple_type_name(written: &str) -> String {
    let no_generic = written.split('<').next().unwrap_or(written);
    let no_null = no_generic.trim().trim_end_matches('?');
    no_null
        .rsplit(['.', ':'])
        .next()
        .unwrap_or(no_null)
        .to_owned()
}

/// The called name of an invocation and its generic type arguments:
/// `services.AddScoped<IA, A>()` → (`AddScoped`, [`IA`, `A`], receiver).
pub fn call<'t>(inv: Node<'t>, src: &str) -> Option<(String, Vec<String>, Option<Node<'t>>)> {
    let function = inv.child_by_field_name("function")?;
    let (name_node, receiver) = match function.kind() {
        "member_access_expression" => (
            function.child_by_field_name("name")?,
            function.child_by_field_name("expression"),
        ),
        "identifier" | "generic_name" => (function, None),
        _ => return None,
    };
    match name_node.kind() {
        "identifier" => Some((text(name_node, src).to_owned(), Vec::new(), receiver)),
        "generic_name" => {
            let mut cursor = name_node.walk();
            let children: Vec<Node<'t>> = name_node.named_children(&mut cursor).collect();
            let name = children
                .iter()
                .find(|c| c.kind() == "identifier")
                .map(|c| text(*c, src).to_owned())?;
            let types = children
                .iter()
                .find(|c| c.kind() == "type_argument_list")
                .map(|list| {
                    let mut c2 = list.walk();
                    list.named_children(&mut c2)
                        .map(|t| simple_type_name(text(t, src)))
                        .collect()
                })
                .unwrap_or_default();
            Some((name, types, receiver))
        }
        _ => None,
    }
}

/// The type arguments of a call, as types are compared
/// ([`ide_language_api::injection::type_key`]).
pub fn type_keys(inv: Node<'_>, src: &str) -> Vec<String> {
    let function = inv.child_by_field_name("function");
    let name = function.and_then(|f| f.child_by_field_name("name").or(Some(f)));
    let Some(name) = name.filter(|n| n.kind() == "generic_name") else {
        return Vec::new();
    };
    let mut cursor = name.walk();
    let list = name
        .named_children(&mut cursor)
        .find(|c| c.kind() == "type_argument_list");
    let Some(list) = list else {
        return Vec::new();
    };
    let mut c2 = list.walk();
    list.named_children(&mut c2)
        .map(|t| type_key(text(t, src)))
        .collect()
}

/// The argument list of an invocation.
pub fn arguments(inv: Node<'_>) -> Option<Node<'_>> {
    inv.child_by_field_name("arguments")
}

/// The declaration name of a class, method or property node.
pub fn name_of<'t>(decl: Node<'t>) -> Option<Node<'t>> {
    decl.child_by_field_name("name")
}

/// The last named child (an argument's expression after its name).
pub fn last_named(node: Node<'_>) -> Option<Node<'_>> {
    let count = node.named_child_count();
    node.named_child(u32::try_from(count.checked_sub(1)?).ok()?)
}
