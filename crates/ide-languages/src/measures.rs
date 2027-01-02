//! Measures of source by syntax alone (P4E-004): how many decisions each
//! function takes, and the tokens of a file, so that copies can be found.
//!
//! **Decisions.** One for the function itself, and one for each `if`, loop,
//! handler of an error, conditional expression, `&&`, `||` and guard. This
//! is cyclomatic complexity as far as the syntax shows it, with one known
//! variation: a `switch` or `match` counts once, however many cases it has.
//! A table of cases is long and easy to read, and would hide the rest.
//! Closures count for the function that they are in; a named function inside
//! another counts for itself. Macros are not expanded, so the count is
//! **approximate** and is shown as that.
//!
//! **Tokens** are the leaves of the tree, without comments and without the
//! lines that only bring names in (`use`, `import`, `#include`).
//!
//! Each grammar has its table of node kinds here, beside its other tables.

use std::ops::Range;
use std::time::{Duration, Instant};

use tree_sitter::{Node, TreeCursor};

use crate::declarations::{DeclarationError, parse};
use crate::syntax::GrammarId;

/// Limits of one file.
#[derive(Debug, Clone, Copy)]
pub struct MeasureLimits {
    pub max_bytes: usize,
    pub deadline: Duration,
    pub max_functions: usize,
}

impl Default for MeasureLimits {
    fn default() -> Self {
        Self {
            max_bytes: 1024 * 1024,
            deadline: Duration::from_millis(500),
            max_functions: 5_000,
        }
    }
}

/// A function, method or constructor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    /// With the type it is in, as `Basket.total`.
    pub name: String,
    /// Zero-based, of its name or first word.
    pub line: u32,
    /// Lines from the first to the last.
    pub lines: u32,
    /// What the function takes in decisions, and one for itself.
    pub decisions: u32,
}

/// A leaf of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub bytes: Range<u32>,
    /// Zero-based.
    pub line: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Measures {
    pub functions: Vec<Function>,
    pub tokens: Vec<Token>,
}

struct Kinds {
    functions: &'static [&'static str],
    /// Functions without a name of their own. They count for the one around
    /// them, unless they are what a name is set to or stand alone.
    closures: &'static [&'static str],
    types: &'static [&'static str],
    decisions: &'static [&'static str],
    imports: &'static [&'static str],
}

const SCRIPT: Kinds = Kinds {
    functions: &[
        "function_declaration",
        "generator_function_declaration",
        "method_definition",
    ],
    closures: &[
        "arrow_function",
        "function_expression",
        "generator_function",
    ],
    types: &[
        "class_declaration",
        "abstract_class_declaration",
        "class",
        "internal_module",
    ],
    decisions: &[
        "if_statement",
        "for_statement",
        "for_in_statement",
        "while_statement",
        "do_statement",
        "switch_statement",
        "catch_clause",
        "ternary_expression",
    ],
    imports: &["import_statement"],
};

/// The tables of `grammar`; `None` for one that has no functions.
fn kinds(grammar: GrammarId) -> Option<&'static Kinds> {
    Some(match grammar {
        GrammarId::Rust => &Kinds {
            functions: &["function_item"],
            closures: &["closure_expression"],
            types: &["impl_item", "trait_item"],
            decisions: &[
                "if_expression",
                "match_expression",
                "while_expression",
                "for_expression",
                "loop_expression",
            ],
            imports: &["use_declaration"],
        },
        GrammarId::TypeScript | GrammarId::Tsx | GrammarId::JavaScript => &SCRIPT,
        GrammarId::CSharp => &Kinds {
            functions: &[
                "method_declaration",
                "constructor_declaration",
                "destructor_declaration",
                "operator_declaration",
                "conversion_operator_declaration",
                "local_function_statement",
                "accessor_declaration",
            ],
            closures: &["lambda_expression", "anonymous_method_expression"],
            types: &[
                "class_declaration",
                "struct_declaration",
                "record_declaration",
                "interface_declaration",
                "property_declaration",
            ],
            decisions: &[
                "if_statement",
                "for_statement",
                "foreach_statement",
                "while_statement",
                "do_statement",
                "switch_statement",
                "switch_expression",
                "catch_clause",
                "conditional_expression",
                "when_clause",
            ],
            imports: &["using_directive"],
        },
        GrammarId::Python => &Kinds {
            functions: &["function_definition"],
            closures: &["lambda"],
            types: &["class_definition"],
            decisions: &[
                "if_statement",
                "elif_clause",
                "for_statement",
                "while_statement",
                "match_statement",
                "except_clause",
                "conditional_expression",
                "if_clause",
            ],
            imports: &[
                "import_statement",
                "import_from_statement",
                "future_import_statement",
            ],
        },
        GrammarId::Java => &Kinds {
            functions: &[
                "method_declaration",
                "constructor_declaration",
                "compact_constructor_declaration",
            ],
            closures: &["lambda_expression"],
            types: &[
                "class_declaration",
                "record_declaration",
                "interface_declaration",
                "enum_declaration",
            ],
            decisions: &[
                "if_statement",
                "for_statement",
                "enhanced_for_statement",
                "while_statement",
                "do_statement",
                "switch_expression",
                "catch_clause",
                "ternary_expression",
                "guard",
            ],
            imports: &["import_declaration", "package_declaration"],
        },
        GrammarId::C | GrammarId::Cpp => &Kinds {
            functions: &["function_definition"],
            closures: &["lambda_expression"],
            types: &["class_specifier", "struct_specifier"],
            decisions: &[
                "if_statement",
                "for_statement",
                "for_range_loop",
                "while_statement",
                "do_statement",
                "switch_statement",
                "catch_clause",
                "seh_except_clause",
                "conditional_expression",
            ],
            imports: &["preproc_include", "using_declaration"],
        },
        GrammarId::Json | GrammarId::Yaml | GrammarId::Toml | GrammarId::Markdown => return None,
    })
}

/// Whether files of `grammar` can be measured.
pub fn measured(grammar: GrammarId) -> bool {
    kinds(grammar).is_some()
}

/// The functions and tokens of `source`. Without `tests`, what Rust marks as
/// a test inside the file (`#[test]`, `#[cfg(test)]`) is left out.
pub fn measure(
    grammar: GrammarId,
    source: &str,
    tests: bool,
    limits: &MeasureLimits,
) -> Result<Measures, DeclarationError> {
    let kinds = kinds(grammar).ok_or(DeclarationError::NoQuery)?;
    if source.len() > limits.max_bytes {
        return Err(DeclarationError::TooLarge);
    }
    let deadline = Instant::now() + limits.deadline;
    let tree = parse(grammar, source, deadline)?;
    let mut walk = Walk {
        source,
        kinds,
        tests: tests || grammar != GrammarId::Rust,
        out: Measures::default(),
        open: Vec::new(),
        types: Vec::new(),
        max: limits.max_functions,
    };
    let mut cursor = tree.walk();
    let mut seen = 0_u32;
    // Down to the first child, else on to the next, else up: no recursion,
    // so that deeply nested source cannot use up the stack.
    loop {
        seen = seen.wrapping_add(1);
        if seen.is_multiple_of(4096) && Instant::now() >= deadline {
            return Err(DeclarationError::Timeout);
        }
        if walk.enter(&cursor) && cursor.goto_first_child() {
            continue;
        }
        loop {
            walk.leave(cursor.node());
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                walk.out.functions.sort_by_key(|f| f.line);
                return Ok(walk.out);
            }
        }
    }
}

struct Walk<'s> {
    source: &'s str,
    kinds: &'static Kinds,
    tests: bool,
    out: Measures,
    /// The functions around the place, with their nodes.
    open: Vec<(usize, Function)>,
    types: Vec<(usize, String)>,
    max: usize,
}

impl Walk<'_> {
    fn text(&self, node: Node<'_>) -> String {
        let text = self.source.get(node.byte_range()).unwrap_or_default();
        text.chars().take(120).filter(|c| !c.is_control()).collect()
    }

    /// Whether to go into the node.
    fn enter(&mut self, cursor: &TreeCursor<'_>) -> bool {
        let node = cursor.node();
        let kind = node.kind();
        if kind.contains("comment") || self.kinds.imports.contains(&kind) {
            return false;
        }
        if !self.tests && matches!(kind, "mod_item" | "function_item") && self.is_test(node) {
            return false;
        }
        if node.child_count() == 0 {
            let bytes = node.byte_range();
            if !bytes.is_empty() {
                self.out.tokens.push(Token {
                    bytes: bytes.start as u32..bytes.end as u32,
                    line: node.start_position().row as u32,
                });
            }
            return false;
        }
        if self.kinds.types.contains(&kind) {
            let name = ["name", "type"]
                .iter()
                .find_map(|f| node.child_by_field_name(f));
            let name = name.map(|n| self.text(n)).unwrap_or_default();
            // `Basket<T>` and `Basket` are one type to a reader.
            let name = name.split('<').next().unwrap_or_default().to_owned();
            self.types.push((node.id(), name));
        } else if self.kinds.functions.contains(&kind) {
            self.function(node, None);
        } else if self.kinds.closures.contains(&kind) {
            let set = node.parent().and_then(|p| {
                let at = match p.kind() {
                    "variable_declarator" | "public_field_definition" => "name",
                    "field_definition" => "property",
                    "pair" => "key",
                    "assignment_expression" => "left",
                    _ => return None,
                };
                p.child_by_field_name(at)
            });
            if set.is_some() || self.open.is_empty() {
                self.function(node, set);
            }
        } else if self.decides(node)
            && let Some((_, f)) = self.open.last_mut()
        {
            f.decisions += 1;
        }
        true
    }

    fn leave(&mut self, node: Node<'_>) {
        if self.open.last().is_some_and(|(id, _)| *id == node.id())
            && let Some((_, f)) = self.open.pop()
            && self.out.functions.len() < self.max
        {
            self.out.functions.push(f);
        }
        if self.types.last().is_some_and(|(id, _)| *id == node.id()) {
            self.types.pop();
        }
    }

    fn function(&mut self, node: Node<'_>, named: Option<Node<'_>>) {
        let mut name = named.or_else(|| node.child_by_field_name("name"));
        // C and C++ put the name at the end of the declarators.
        let mut at = node;
        while name.is_none() {
            match at.child_by_field_name("declarator") {
                Some(inner) => at = inner,
                None if at.id() != node.id() => name = Some(at),
                None => break,
            }
        }
        let own = name.map_or_else(|| "a function without a name".into(), |n| self.text(n));
        let mut full: Vec<&str> = Vec::new();
        full.extend(self.types.iter().map(|(_, n)| n.as_str()));
        full.retain(|n| !n.is_empty());
        full.push(&own);
        let start = node.start_position().row as u32;
        self.open.push((
            node.id(),
            Function {
                name: full.join("."),
                line: name.map_or(start, |n| n.start_position().row as u32),
                lines: node.end_position().row as u32 - start + 1,
                decisions: 1,
            },
        ));
    }

    fn decides(&self, node: Node<'_>) -> bool {
        let kind = node.kind();
        if matches!(kind, "binary_expression" | "boolean_operator") {
            let by = node.child_by_field_name("operator");
            return by.is_some_and(|o| matches!(o.kind(), "&&" | "||" | "and" | "or"));
        }
        // A guard of a Rust arm: `Some(n) if n > 1 =>`.
        (kind == "match_pattern" && node.child_by_field_name("condition").is_some())
            || self.kinds.decisions.contains(&kind)
    }

    /// Whether Rust marks the item as a test.
    fn is_test(&self, node: Node<'_>) -> bool {
        let mut before = node.prev_named_sibling();
        while let Some(n) = before {
            if n.kind() == "attribute_item" {
                let text = self.text(n);
                if text.contains("cfg(test") || text.ends_with("test]") {
                    return true;
                }
            } else if !n.kind().contains("comment") {
                return false;
            }
            before = n.prev_named_sibling();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(grammar: GrammarId, source: &str) -> Vec<(String, u32)> {
        let m = measure(grammar, source, false, &MeasureLimits::default()).unwrap();
        let named = |f: Function| (f.name, f.decisions);
        m.functions.into_iter().map(named).collect()
    }

    fn is(found: &[(String, u32)], expected: &[(&str, u32)]) {
        let found: Vec<_> = found.iter().map(|(n, d)| (n.as_str(), *d)).collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn decisions_of_rust() {
        let source = "impl<T> Cart<T> {\n fn sum(&self) -> u32 {\n  if a && b || c { 1 } else if d { 2 } else { 3 };\n  for x in y { while z { loop {} } }\n  match n { 1 => 1, 2 => 2, k if k > 3 => 3, _ => 4 };\n  y.iter().map(|x| if *x { 1 } else { 0 });\n  fn inner() { if a {} }\n  a?;\n }\n}\nfn flat() {}\n#[test]\nfn checks() { if a {} }\n#[cfg(test)]\nmod tests { fn helps() { if a {} } }\n";
        is(
            &of(GrammarId::Rust, source),
            &[("Cart.sum", 11), ("Cart.inner", 2), ("flat", 1)],
        );
        let all = measure(GrammarId::Rust, source, true, &MeasureLimits::default()).unwrap();
        assert_eq!(all.functions.len(), 5);
    }

    #[test]
    fn decisions_of_scripts() {
        let source = "class Cart { total(a) { if (a) {} for (const x of a) {} return a ? 1 : 2 } \n go = () => a || b }\nconst sum = (a) => { switch (a) { case 1: case 2: } try {} catch (e) {} };\nfunction f() { a.map((x) => x && y); do {} while (1) }\ndescribe('x', () => { if (a) {} });";
        let expected = [
            ("Cart.total", 4),
            ("Cart.go", 2),
            ("sum", 3),
            ("f", 3),
            ("a function without a name", 2),
        ];
        is(&of(GrammarId::JavaScript, source), &expected);
        is(&of(GrammarId::TypeScript, source), &expected);
    }

    #[test]
    fn decisions_of_the_others() {
        let cs = "class Cart { int Total { get { return a ? 1 : 2; } }\n Cart() { if (a) {} }\n int Sum(int a) { foreach (var x in y) { } try { } catch (E e) when (e.A) { }\n return a switch { 1 => 1, > 2 => 3, _ => 0 }; } }";
        is(
            &of(GrammarId::CSharp, cs),
            &[("Cart.Total.get", 2), ("Cart.Cart", 2), ("Cart.Sum", 4)],
        );
        let py = "class Cart:\n def total(self):\n  if a and b or c:\n   pass\n  elif d:\n   pass\n  return [x for x in y if x]\ndef f():\n  try:\n   pass\n  except E:\n   pass\n";
        is(&of(GrammarId::Python, py), &[("Cart.total", 6), ("f", 2)]);
        let java = "class Cart { int total(int a) { for (int x : y) { if (x > 1 && a < 2) {} }\n switch (a) { case 1: break; case 2: break; } return a > 1 ? 1 : 2; } Cart() {} }";
        is(
            &of(GrammarId::Java, java),
            &[("Cart.total", 6), ("Cart.Cart", 1)],
        );
        let cpp = "#include <a>\nint Cart::total(int a) { for (auto x : y) {} auto f = [&] { return a && b; }; return 1; }\nstatic char *name(void) { while (1) {} }";
        is(&of(GrammarId::Cpp, cpp), &[("Cart::total", 3), ("name", 2)]);
    }

    #[test]
    fn tokens_are_the_code_alone() {
        let source = "use a::b;\n// words\nfn f() { /* more */ g(1) }\n";
        let m = measure(GrammarId::Rust, source, false, &MeasureLimits::default()).unwrap();
        let text = |t: &Token| &source[t.bytes.start as usize..t.bytes.end as usize];
        let words: Vec<&str> = m.tokens.iter().map(text).collect();
        assert_eq!(words, ["fn", "f", "(", ")", "{", "g", "(", "1", ")", "}"]);
        assert!(m.tokens.iter().all(|t| t.line == 2));
    }

    #[test]
    fn hard_sources_end() {
        let deep = format!("fn f() {{ {}{} }}", "(".repeat(20_000), ")".repeat(20_000));
        let _ = measure(GrammarId::Rust, &deep, false, &MeasureLimits::default());
        for grammar in GrammarId::ALL.into_iter().filter(|g| measured(*g)) {
            for source in ["", "}}}}", "fn (", "class {", "\u{0}\u{fffd}", "if if if"] {
                let _ = measure(grammar, source, false, &MeasureLimits::default());
            }
        }
        let large = MeasureLimits {
            max_bytes: 3,
            ..MeasureLimits::default()
        };
        assert!(measure(GrammarId::Rust, "fn f() {}", false, &large).is_err());
    }
}
