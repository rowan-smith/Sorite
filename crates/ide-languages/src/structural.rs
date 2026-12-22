//! Structural search by syntax (P4-019): a code-like pattern with `$name`
//! placeholders, parsed by the grammar itself, compiled to a Tree-sitter
//! query that selects candidate nodes by kind, and confirmed by comparing
//! each candidate's tree with the pattern's.
//!
//! The pattern language is deliberately small: code as written, where
//! `$name` stands for any one syntax node. A name used twice must match
//! the same text both times. Comments and whitespace are ignored; every
//! other token must be the same. There is no parser of its own: a pattern
//! that the grammar cannot read is refused.
//!
//! Results are **syntactic**: they show the shape of the code, not what
//! its names resolve to. Consumers label them so.
//!
//! Work is bounded: patterns over [`MAX_PATTERN_BYTES`] or deeper than
//! [`MAX_PATTERN_DEPTH`] are refused, sources over
//! [`StructuralLimits::max_bytes`] are skipped, a parse stops at its
//! deadline and at most [`StructuralLimits::max_matches`] are kept.

use std::collections::HashMap;
use std::ops::{ControlFlow, Range};
use std::time::{Duration, Instant};

use tree_sitter::{Node, ParseOptions, Parser, Query, QueryCursor, StreamingIterator, Tree};

use crate::syntax::GrammarId;

/// Longest pattern or replacement template, in bytes.
pub const MAX_PATTERN_BYTES: usize = 4096;
/// Deepest pattern tree.
pub const MAX_PATTERN_DEPTH: usize = 64;
/// Placeholders in one pattern.
pub const MAX_PLACEHOLDERS: usize = 32;

/// Bounds of one file's search.
#[derive(Debug, Clone, Copy)]
pub struct StructuralLimits {
    pub max_bytes: usize,
    pub max_matches: usize,
    pub deadline: Duration,
}

impl Default for StructuralLimits {
    fn default() -> Self {
        Self {
            max_bytes: 1024 * 1024,
            max_matches: 2000,
            deadline: Duration::from_millis(500),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PatternError {
    #[error("the pattern is empty")]
    Empty,
    #[error("the pattern is longer than {MAX_PATTERN_BYTES} bytes")]
    TooLong,
    #[error("structural search does not support this language")]
    Unsupported,
    #[error("the pattern is not code this language can read: {0}")]
    Unreadable(String),
    #[error("the pattern nests deeper than {MAX_PATTERN_DEPTH} levels")]
    TooDeep,
    #[error("at most {MAX_PLACEHOLDERS} placeholders")]
    TooManyPlaceholders,
    #[error("the replacement uses ${0}, which the pattern does not")]
    UnknownPlaceholder(String),
    #[error("{0}")]
    Query(String),
}

/// A compiled pattern.
pub struct Pattern {
    grammar: GrammarId,
    /// The pattern as parsed (placeholders replaced by identifiers), and
    /// the parse.
    text: String,
    tree: Tree,
    /// Byte range of the pattern's node in `text`.
    node: Range<usize>,
    /// Placeholder identifiers in `text` and their names.
    placeholders: Vec<(String, String)>,
    /// The candidate query: nodes of the pattern's kind.
    query: Query,
    /// The query, as Tree-sitter source (for the record).
    pub query_source: String,
}

impl std::fmt::Debug for Pattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pattern")
            .field("grammar", &self.grammar)
            .field("query", &self.query_source)
            .finish_non_exhaustive()
    }
}

/// One match: the node's byte range, and each placeholder's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuralMatch {
    pub range: Range<usize>,
    pub captures: Vec<(String, Range<usize>)>,
}

/// How a fragment is wrapped so the grammar reads it, per grammar: as
/// written first, then inside a function body, then inside a type.
fn contexts(grammar: GrammarId) -> &'static [(&'static str, &'static str)] {
    match grammar {
        GrammarId::Rust => &[
            ("", ""),
            ("fn __sorite_wrap() {\n", "\n}"),
            ("impl __SoriteWrap {\n", "\n}"),
        ],
        GrammarId::Java => &[
            ("", ""),
            ("class __SoriteWrap { void __soriteWrap() {\n", "\n} }"),
            // An expression: the statement it would be needs a `;`.
            ("class __SoriteWrap { void __soriteWrap() {\n", ";\n} }"),
            // Any expression, as a value.
            (
                "class __SoriteWrap { void __soriteWrap() {\nvar __soriteV =\n",
                ";\n} }",
            ),
            ("class __SoriteWrap {\n", "\n}"),
        ],
        GrammarId::CSharp => &[
            ("", ""),
            ("class __SoriteWrap { void __SoriteWrapM() {\n", "\n} }"),
            ("class __SoriteWrap { void __SoriteWrapM() {\n", ";\n} }"),
            (
                "class __SoriteWrap { void __SoriteWrapM() {\nvar __soriteV =\n",
                ";\n} }",
            ),
            ("class __SoriteWrap {\n", "\n}"),
        ],
        GrammarId::C | GrammarId::Cpp => &[
            ("", ""),
            ("void __sorite_wrap() {\n", "\n}"),
            ("void __sorite_wrap() {\n", ";\n}"),
            ("void __sorite_wrap() {\nint __sorite_v =\n", ";\n}"),
        ],
        GrammarId::TypeScript | GrammarId::Tsx | GrammarId::JavaScript => &[
            ("", ""),
            ("function __soriteWrap() {\n", "\n}"),
            ("class __SoriteWrap {\n", "\n}"),
        ],
        GrammarId::Python => &[("", ""), ("def __sorite_wrap():\n    ", "\n")],
        GrammarId::Json | GrammarId::Yaml | GrammarId::Toml | GrammarId::Markdown => &[],
    }
}

/// The grammars structural search supports.
pub fn grammars() -> impl Iterator<Item = GrammarId> {
    GrammarId::ALL
        .into_iter()
        .filter(|g| !contexts(*g).is_empty())
}

/// `$name` placeholders of `text`: (byte range, name), in order.
fn placeholders_in(text: &str) -> Vec<(Range<usize>, String)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$'
            && let Some(&first) = bytes.get(i + 1)
            && (first.is_ascii_alphabetic() || first == b'_')
        {
            let mut end = i + 2;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            out.push((i..end, text[i + 1..end].to_owned()));
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

fn parse(grammar: GrammarId, text: &str, deadline: Instant) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(&grammar.language()).ok()?;
    let mut over = |_: &tree_sitter::ParseState| {
        if Instant::now() >= deadline {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let bytes = text.as_bytes();
    let mut read =
        |byte: usize, _: tree_sitter::Point| -> &[u8] { bytes.get(byte..).unwrap_or(&[]) };
    parser.parse_with_options(
        &mut read,
        None,
        Some(ParseOptions::new().progress_callback(&mut over)),
    )
}

fn depth(node: Node<'_>) -> usize {
    let mut deepest = 0;
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        deepest = deepest.max(depth(child));
        if deepest > MAX_PATTERN_DEPTH {
            break;
        }
    }
    deepest + 1
}

/// Compile `pattern` for `grammar`.
pub fn compile(grammar: GrammarId, pattern: &str) -> Result<Pattern, PatternError> {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return Err(PatternError::Empty);
    }
    if pattern.len() > MAX_PATTERN_BYTES {
        return Err(PatternError::TooLong);
    }
    let contexts = contexts(grammar);
    if contexts.is_empty() {
        return Err(PatternError::Unsupported);
    }
    // Placeholders become identifiers the grammar reads anywhere a name
    // can stand.
    let found = placeholders_in(pattern);
    let mut placeholders: Vec<(String, String)> = Vec::new();
    let mut code = String::with_capacity(pattern.len() + 16);
    let mut at = 0;
    for (range, name) in &found {
        code.push_str(&pattern[at..range.start]);
        let id = match placeholders.iter().find(|(_, n)| n == name) {
            Some((id, _)) => id.clone(),
            None => {
                let id = format!("__sorite_ph{}", placeholders.len());
                placeholders.push((id.clone(), name.clone()));
                id
            }
        };
        code.push_str(&id);
        at = range.end;
    }
    code.push_str(&pattern[at..]);
    if placeholders.len() > MAX_PLACEHOLDERS {
        return Err(PatternError::TooManyPlaceholders);
    }
    let deadline = Instant::now() + Duration::from_millis(200);
    let mut why = String::from("it has a syntax error");
    for (before, after) in contexts {
        let text = format!("{before}{code}{after}");
        let Some(tree) = parse(grammar, &text, deadline) else {
            why = "it took too long to read".into();
            continue;
        };
        if tree.root_node().has_error() {
            continue;
        }
        let range = before.len()..before.len() + code.len();
        let Some(node) = tree
            .root_node()
            .descendant_for_byte_range(range.start, range.end)
        else {
            continue;
        };
        if node.byte_range() != range {
            why = "it is not one complete piece of code".into();
            continue;
        }
        if depth(node) > MAX_PATTERN_DEPTH {
            return Err(PatternError::TooDeep);
        }
        let is_placeholder = placeholders
            .iter()
            .any(|(id, _)| &text[node.byte_range()] == id.as_str());
        let query_source = if is_placeholder {
            return Err(PatternError::Unreadable(
                "a placeholder alone matches everything".into(),
            ));
        } else {
            format!("({}) @match", node.kind())
        };
        let query = Query::new(&grammar.language(), &query_source)
            .map_err(|e| PatternError::Query(e.to_string()))?;
        let node = node.byte_range();
        return Ok(Pattern {
            grammar,
            text,
            tree,
            node,
            placeholders,
            query,
            query_source,
        });
    }
    Err(PatternError::Unreadable(why))
}

impl Pattern {
    pub fn grammar(&self) -> GrammarId {
        self.grammar
    }

    /// The placeholder names, in order of first use.
    pub fn placeholder_names(&self) -> impl Iterator<Item = &str> {
        self.placeholders.iter().map(|(_, n)| n.as_str())
    }

    fn root(&self) -> Node<'_> {
        self.tree
            .root_node()
            .descendant_for_byte_range(self.node.start, self.node.end)
            .unwrap_or_else(|| self.tree.root_node())
    }

    /// Check a replacement template: every `$name` must be a placeholder
    /// of the pattern.
    pub fn check_template(&self, template: &str) -> Result<(), PatternError> {
        if template.len() > MAX_PATTERN_BYTES {
            return Err(PatternError::TooLong);
        }
        for (_, name) in placeholders_in(template) {
            if !self.placeholders.iter().any(|(_, n)| *n == name) {
                return Err(PatternError::UnknownPlaceholder(name));
            }
        }
        Ok(())
    }

    /// The matches in `source`, in order. `None` when the source is too
    /// large or could not be read in time.
    pub fn find(&self, source: &str, limits: &StructuralLimits) -> Option<Vec<StructuralMatch>> {
        if source.len() > limits.max_bytes {
            return None;
        }
        let deadline = Instant::now() + limits.deadline;
        let tree = parse(self.grammar, source, deadline)?;
        let bytes = source.as_bytes();
        let pattern = self.root();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(&self.query, tree.root_node(), bytes);
        let mut out = Vec::new();
        while let Some(m) = matches.next() {
            if out.len() >= limits.max_matches || Instant::now() >= deadline {
                break;
            }
            for capture in m.captures() {
                let mut bound: HashMap<&str, Range<usize>> = HashMap::new();
                if self.same(pattern, capture.node, source, &mut bound) {
                    let mut captures: Vec<(String, Range<usize>)> = self
                        .placeholders
                        .iter()
                        .filter_map(|(id, name)| {
                            bound.get(id.as_str()).map(|r| (name.clone(), r.clone()))
                        })
                        .collect();
                    captures.sort_by_key(|(_, r)| r.start);
                    out.push(StructuralMatch {
                        range: capture.node.byte_range(),
                        captures,
                    });
                }
            }
        }
        Some(out)
    }

    /// Whether `candidate` has the pattern node `p`'s shape.
    fn same<'a>(
        &'a self,
        p: Node<'_>,
        candidate: Node<'_>,
        source: &str,
        bound: &mut HashMap<&'a str, Range<usize>>,
    ) -> bool {
        let p_text = &self.text[p.byte_range()];
        if let Some((id, _)) = self.placeholders.iter().find(|(id, _)| p_text == id) {
            let range = candidate.byte_range();
            return match bound.get(id.as_str()) {
                Some(seen) => source[seen.clone()] == source[range],
                None => {
                    bound.insert(id.as_str(), range);
                    true
                }
            };
        }
        if p.kind_id() != candidate.kind_id() || p.is_named() != candidate.is_named() {
            return false;
        }
        let pc = significant(p);
        let cc = significant(candidate);
        if pc.is_empty() {
            return cc.is_empty() && p_text == &source[candidate.byte_range()];
        }
        pc.len() == cc.len()
            && pc
                .iter()
                .zip(&cc)
                .all(|(a, b)| self.same(*a, *b, source, bound))
    }
}

/// A node's children that are not comments or other extras.
fn significant(n: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = n.walk();
    n.children(&mut cursor).filter(|c| !c.is_extra()).collect()
}

/// `template` with each `$name` replaced by the text the match captured.
pub fn expand(template: &str, source: &str, m: &StructuralMatch) -> String {
    let mut out = String::with_capacity(template.len());
    let mut at = 0;
    for (range, name) in placeholders_in(template) {
        out.push_str(&template[at..range.start]);
        match m.captures.iter().find(|(n, _)| *n == name) {
            Some((_, r)) => out.push_str(&source[r.clone()]),
            None => out.push_str(&template[range.clone()]),
        }
        at = range.end;
    }
    out.push_str(&template[at..]);
    out
}

/// Matches that do not overlap an earlier (outer) one, for replacing.
pub fn outermost(matches: &[StructuralMatch]) -> Vec<&StructuralMatch> {
    let mut sorted: Vec<&StructuralMatch> = matches.iter().collect();
    sorted.sort_by(|a, b| {
        a.range
            .start
            .cmp(&b.range.start)
            .then(b.range.end.cmp(&a.range.end))
    });
    let mut out: Vec<&StructuralMatch> = Vec::new();
    for m in sorted {
        if out
            .last()
            .is_none_or(|last| m.range.start >= last.range.end)
        {
            out.push(m);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(grammar: GrammarId, pattern: &str, source: &str) -> Vec<String> {
        let p = compile(grammar, pattern).unwrap();
        p.find(source, &StructuralLimits::default())
            .unwrap()
            .into_iter()
            .map(|m| source[m.range].to_owned())
            .collect()
    }

    #[test]
    fn placeholders_match_any_node_and_repeat_as_the_same_text() {
        let src = "fn f() { foo(1); foo(a + b); bar(2); foo(x, y); }";
        assert_eq!(
            texts(GrammarId::Rust, "foo($a)", src),
            ["foo(1)", "foo(a + b)"]
        );
        let src = "fn f() { let s = x + x; let t = x + y; }";
        assert_eq!(texts(GrammarId::Rust, "$a + $a", src), ["x + x"]);
    }

    #[test]
    fn whitespace_and_comments_do_not_matter_but_tokens_do() {
        let src = "fn f() { foo( 1 /* one */ ); foo(-1); }";
        assert_eq!(
            texts(GrammarId::Rust, "foo(1)", src),
            ["foo( 1 /* one */ )"]
        );
        let src = "fn f() { a + b; a - b; }";
        assert_eq!(texts(GrammarId::Rust, "$x - $y", src), ["a - b"]);
    }

    #[test]
    fn replacements_expand_captures_and_skip_nested_matches() {
        let src = "fn f() { foo(foo(1)); }";
        let p = compile(GrammarId::Rust, "foo($a)").unwrap();
        let all = p.find(src, &StructuralLimits::default()).unwrap();
        assert_eq!(all.len(), 2);
        let outer = outermost(&all);
        assert_eq!(outer.len(), 1);
        assert_eq!(expand("bar($a)", src, outer[0]), "bar(foo(1))");
        assert!(p.check_template("bar($b)").is_err());
        assert!(p.check_template("bar($a, $a)").is_ok());
    }

    #[test]
    fn unreadable_patterns_are_refused() {
        assert!(matches!(
            compile(GrammarId::Rust, "foo(("),
            Err(PatternError::Unreadable(_))
        ));
        assert!(matches!(
            compile(GrammarId::Json, "{}"),
            Err(PatternError::Unsupported)
        ));
        assert!(matches!(
            compile(GrammarId::Rust, "$a"),
            Err(PatternError::Unreadable(_))
        ));
        assert!(matches!(
            compile(GrammarId::Rust, "  "),
            Err(PatternError::Empty)
        ));
    }
}
