//! Declarations by syntax alone (P4-006): names, kinds, containers and
//! places of what a source file declares, read with each grammar's
//! declaration query.
//!
//! The queries are data that belongs to the grammar
//! (`queries/declarations/<grammar>.scm`), next to the grammar in the
//! grammar table; a language contribution that names a grammar gets its
//! declarations. A query captures `@definition.<kind>` on a declaration
//! and `@name` on its name; `@scope` marks a block that only names the
//! container of what it holds (a Rust `impl`).
//!
//! Everything here is **approximate**: the syntax shows the shape, not
//! what names resolve to, and declarations that macros or generators
//! produce are missing. Consumers label results accordingly.
//!
//! Work is bounded: sources over [`DeclarationLimits::max_bytes`] are
//! skipped, a parse stops at its deadline, and at most
//! [`DeclarationLimits::max_declarations`] are kept.

use std::collections::HashSet;
use std::ops::ControlFlow;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use tree_sitter::{Node, ParseOptions, Parser, Query, QueryCursor, StreamingIterator};

use crate::syntax::GrammarId;
use crate::syntax_service::SyntaxTrees;

/// What a declaration is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DeclarationKind {
    Module,
    Class,
    Struct,
    Enum,
    Interface,
    Type,
    Function,
    Method,
    Constructor,
    Field,
    Property,
    Constant,
    Variable,
    Variant,
    Macro,
}

impl DeclarationKind {
    pub const ALL: [DeclarationKind; 15] = [
        Self::Module,
        Self::Class,
        Self::Struct,
        Self::Enum,
        Self::Interface,
        Self::Type,
        Self::Function,
        Self::Method,
        Self::Constructor,
        Self::Field,
        Self::Property,
        Self::Constant,
        Self::Variable,
        Self::Variant,
        Self::Macro,
    ];

    /// The label symbol lists show (the same words as for language
    /// server symbols).
    pub fn label(self) -> &'static str {
        match self {
            Self::Module => "module",
            Self::Class => "class",
            Self::Struct => "struct",
            Self::Enum => "enum",
            Self::Interface => "interface",
            Self::Type => "type",
            Self::Function => "function",
            Self::Method => "method",
            Self::Constructor => "constructor",
            Self::Field => "field",
            Self::Property => "property",
            Self::Constant => "constant",
            Self::Variable => "variable",
            Self::Variant => "variant",
            Self::Macro => "macro",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.label() == label)
    }

    /// A type (class, struct, enum, interface, alias): what the Classes
    /// category of Search Everywhere lists.
    pub fn is_type(self) -> bool {
        matches!(
            self,
            Self::Class | Self::Struct | Self::Enum | Self::Interface | Self::Type
        )
    }

    /// Stable byte for storage.
    pub fn code(self) -> u8 {
        Self::ALL.iter().position(|k| *k == self).unwrap_or(0) as u8
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).copied()
    }
}

/// Visibility, only where the syntax states it (a `pub`, `public` or
/// `export`); `None` when the declaration carries no modifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Visibility {
    Public,
    /// Visible beyond the declaring scope but not everywhere
    /// (`pub(crate)`, `internal`, `protected`).
    Restricted,
    Private,
}

impl Visibility {
    pub fn label(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Restricted => "restricted",
            Self::Private => "private",
        }
    }

    pub fn code(self) -> u8 {
        match self {
            Self::Public => 1,
            Self::Restricted => 2,
            Self::Private => 3,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Public),
            2 => Some(Self::Restricted),
            3 => Some(Self::Private),
            _ => None,
        }
    }
}

/// One declaration found in a source.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Declaration {
    pub name: String,
    pub kind: DeclarationKind,
    /// The name of the enclosing declaration (type, module, impl), if any.
    pub container: Option<String>,
    /// Zero-based line of the name.
    pub line: u32,
    /// Zero-based UTF-16 column of the name.
    pub character: u32,
    pub visibility: Option<Visibility>,
}

/// Bounds of one extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclarationLimits {
    pub max_bytes: usize,
    pub max_declarations: usize,
    /// Longest name kept, in bytes; longer names are cut at a character
    /// boundary.
    pub max_name: usize,
    pub deadline: Duration,
}

impl Default for DeclarationLimits {
    fn default() -> Self {
        Self {
            max_bytes: 1024 * 1024,
            max_declarations: 20_000,
            max_name: 256,
            deadline: Duration::from_millis(500),
        }
    }
}

/// Why no declarations came out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeclarationError {
    #[error("the grammar has no declaration query")]
    NoQuery,
    #[error("the source is over the size limit")]
    TooLarge,
    #[error("parsing took longer than the limit")]
    Timeout,
    #[error("the source could not be parsed")]
    Unparsable,
}

/// The extraction result: declarations in source order, and whether the
/// limit cut them short.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Declarations {
    pub items: Vec<Declaration>,
    pub truncated: bool,
}

/// The declaration query source of `grammar`, if it has one.
pub fn query_source(grammar: GrammarId) -> Option<&'static str> {
    match grammar {
        GrammarId::Rust => Some(include_str!("../queries/declarations/rust.scm")),
        GrammarId::TypeScript | GrammarId::Tsx => {
            Some(include_str!("../queries/declarations/typescript.scm"))
        }
        GrammarId::JavaScript => Some(include_str!("../queries/declarations/javascript.scm")),
        GrammarId::CSharp => Some(include_str!("../queries/declarations/c_sharp.scm")),
        GrammarId::Python => Some(include_str!("../queries/declarations/python.scm")),
        GrammarId::Java => Some(include_str!("../queries/declarations/java.scm")),
        GrammarId::C => Some(include_str!("../queries/declarations/c.scm")),
        GrammarId::Cpp => Some(include_str!("../queries/declarations/cpp.scm")),
        GrammarId::Json | GrammarId::Yaml | GrammarId::Toml | GrammarId::Markdown => None,
    }
}

/// Grammars with a declaration query.
pub fn grammars() -> impl Iterator<Item = GrammarId> {
    GrammarId::ALL
        .into_iter()
        .filter(|g| query_source(*g).is_some())
}

struct Compiled {
    query: Query,
    name: u32,
    scope: Option<u32>,
    /// Capture index -> kind, for `@definition.<kind>` captures.
    kinds: Vec<Option<DeclarationKind>>,
}

fn compiled(grammar: GrammarId) -> Option<&'static Compiled> {
    static CACHE: [OnceLock<Option<Compiled>>; GrammarId::ALL.len()] =
        [const { OnceLock::new() }; GrammarId::ALL.len()];
    let slot = GrammarId::ALL.iter().position(|g| *g == grammar)?;
    CACHE[slot]
        .get_or_init(|| {
            let source = query_source(grammar)?;
            let query = Query::new(&grammar.language(), source)
                .unwrap_or_else(|e| panic!("declaration query for {}: {e}", grammar.name()));
            let names = query.capture_names();
            let name = names.iter().position(|n| *n == "name")? as u32;
            let scope = names.iter().position(|n| *n == "scope").map(|i| i as u32);
            let kinds = names
                .iter()
                .map(|n| {
                    n.strip_prefix("definition.").map(|k| {
                        DeclarationKind::from_label(k).unwrap_or_else(|| {
                            panic!(
                                "declaration query for {}: unknown kind `{k}`",
                                grammar.name()
                            )
                        })
                    })
                })
                .collect();
            Some(Compiled {
                query,
                name,
                scope,
                kinds,
            })
        })
        .as_ref()
}

/// One captured declaration or scope, before containers are worked out.
struct Found<'t> {
    node: Node<'t>,
    name: Node<'t>,
    /// `None` for a scope.
    kind: Option<DeclarationKind>,
}

/// Whether a declaration outside any container that carries no modifier is
/// private to its file (its module, in Rust) in this language. Not said of
/// JavaScript, where `module.exports` names things elsewhere in the file.
pub fn unmarked_is_private(grammar: GrammarId) -> bool {
    matches!(
        grammar,
        GrammarId::Rust | GrammarId::TypeScript | GrammarId::Tsx
    )
}

/// The declarations of `source`, parsed as `grammar`.
pub fn declarations(
    grammar: GrammarId,
    source: &str,
    limits: &DeclarationLimits,
) -> Result<Declarations, DeclarationError> {
    let compiled = compiled(grammar).ok_or(DeclarationError::NoQuery)?;
    if source.len() > limits.max_bytes {
        return Err(DeclarationError::TooLarge);
    }
    let deadline = Instant::now() + limits.deadline;
    let tree = parse(grammar, source, deadline)?;
    Ok(read(compiled, grammar, &tree, source, limits, deadline))
}

/// The same declarations, from the tree of an open document when one has
/// exactly this text, so that it is not parsed a second time.
pub fn declarations_with(
    trees: &SyntaxTrees,
    grammar: GrammarId,
    source: &str,
    limits: &DeclarationLimits,
) -> Result<Declarations, DeclarationError> {
    let compiled = compiled(grammar).ok_or(DeclarationError::NoQuery)?;
    if source.len() > limits.max_bytes {
        return Err(DeclarationError::TooLarge);
    }
    let Some(tree) = trees.of(grammar, source) else {
        return declarations(grammar, source, limits);
    };
    let deadline = Instant::now() + limits.deadline;
    Ok(read(compiled, grammar, &tree, source, limits, deadline))
}

pub(crate) fn parse(
    grammar: GrammarId,
    source: &str,
    deadline: Instant,
) -> Result<tree_sitter::Tree, DeclarationError> {
    let mut parser = Parser::new();
    parser
        .set_language(&grammar.language())
        .map_err(|_| DeclarationError::Unparsable)?;
    let mut timed_out = false;
    let mut over = |_: &tree_sitter::ParseState| {
        if Instant::now() >= deadline {
            timed_out = true;
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let bytes = source.as_bytes();
    let mut read =
        |byte: usize, _: tree_sitter::Point| -> &[u8] { bytes.get(byte..).unwrap_or(&[]) };
    let tree = parser.parse_with_options(
        &mut read,
        None,
        Some(ParseOptions::new().progress_callback(&mut over)),
    );
    tree.ok_or(if timed_out {
        DeclarationError::Timeout
    } else {
        DeclarationError::Unparsable
    })
}

/// The declarations of `source` in its `tree`.
fn read(
    compiled: &Compiled,
    grammar: GrammarId,
    tree: &tree_sitter::Tree,
    source: &str,
    limits: &DeclarationLimits,
    deadline: Instant,
) -> Declarations {
    let bytes = source.as_bytes();
    let mut found: Vec<Found<'_>> = Vec::new();
    let mut taken = HashSet::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&compiled.query, tree.root_node(), bytes);
    let mut truncated = false;
    while let Some(m) = matches.next() {
        if Instant::now() >= deadline {
            truncated = true;
            break;
        }
        let mut name = None;
        let mut decl = None;
        for c in m.captures() {
            if c.index == compiled.name {
                name = Some(c.node);
            } else if Some(c.index) == compiled.scope {
                decl = Some((c.node, None));
            } else if let Some(Some(kind)) = compiled.kinds.get(c.index as usize) {
                decl = Some((c.node, Some(*kind)));
            }
        }
        let (Some(name), Some((node, kind))) = (name, decl) else {
            continue;
        };
        // The first pattern to capture a node wins (patterns are ordered
        // from specific to general).
        if !taken.insert((node.id(), kind.is_some())) {
            continue;
        }
        found.push(Found { node, name, kind });
        if found.len() >= limits.max_declarations.saturating_mul(2) {
            truncated = true;
            break;
        }
    }
    // Outer declarations before inner ones, then in source order.
    found.sort_by_key(|f| (f.node.start_byte(), std::cmp::Reverse(f.node.end_byte())));

    let mut items = Vec::new();
    // Enclosing declarations and scopes: (end byte, name, kind).
    let mut stack: Vec<(usize, String, Option<DeclarationKind>)> = Vec::new();
    for f in &found {
        while stack
            .last()
            .is_some_and(|(end, _, _)| *end <= f.node.start_byte())
        {
            stack.pop();
        }
        let name = clip(&source[f.name.byte_range()], limits.max_name);
        let parent = stack.last().cloned();
        stack.push((f.node.end_byte(), name.clone(), f.kind));
        let Some(mut kind) = f.kind else {
            continue;
        };
        if kind == DeclarationKind::Function
            && parent
                .as_ref()
                .is_some_and(|(_, _, k)| k.is_none_or(DeclarationKind::is_type))
        {
            kind = DeclarationKind::Method;
        }
        if items.len() >= limits.max_declarations {
            truncated = true;
            break;
        }
        let start = f.name.start_position();
        let line_start = f.name.start_byte() - start.column;
        let character = source
            .get(line_start..f.name.start_byte())
            .map_or(0, |s| s.encode_utf16().count());
        items.push(Declaration {
            name,
            kind,
            container: parent.map(|(_, n, _)| n),
            line: u32::try_from(start.row).unwrap_or(u32::MAX),
            character: u32::try_from(character).unwrap_or(u32::MAX),
            visibility: visibility(grammar, f.node, bytes),
        });
    }
    Declarations { items, truncated }
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// The visibility the declaration's own modifiers state.
fn visibility(grammar: GrammarId, node: Node<'_>, source: &[u8]) -> Option<Visibility> {
    let text = |n: Node<'_>| std::str::from_utf8(&source[n.byte_range()]).unwrap_or("");
    let words = |n: Node<'_>| -> Option<Visibility> {
        let t = text(n);
        let has = |w: &str| t.split(|c: char| !c.is_alphanumeric()).any(|x| x == w);
        if has("public") {
            Some(Visibility::Public)
        } else if has("private") {
            Some(Visibility::Private)
        } else if has("protected") || has("internal") {
            Some(Visibility::Restricted)
        } else {
            None
        }
    };
    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
    match grammar {
        GrammarId::Rust => children
            .iter()
            .find(|c| c.kind() == "visibility_modifier")
            .map(|c| {
                if text(*c).trim() == "pub" {
                    Visibility::Public
                } else {
                    Visibility::Restricted
                }
            }),
        GrammarId::Java => children
            .iter()
            .find(|c| c.kind() == "modifiers")
            .and_then(|c| words(*c)),
        GrammarId::CSharp => children
            .iter()
            .filter(|c| c.kind() == "modifier")
            .find_map(|c| words(*c)),
        GrammarId::TypeScript | GrammarId::Tsx | GrammarId::JavaScript => {
            if let Some(m) = children
                .iter()
                .find(|c| c.kind() == "accessibility_modifier")
            {
                return words(*m);
            }
            let exported = |n: Node<'_>| n.kind() == "export_statement";
            let parent = node.parent()?;
            if exported(parent)
                || (parent.kind().ends_with("declaration") && parent.parent().is_some_and(exported))
            {
                Some(Visibility::Public)
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
