//! LINQ queries as C# syntax shows them (ADR 0108 stage 2): a preliminary
//! reading for the LINQ Inspector, at once and without a server.
//!
//! Syntax cannot tell `Enumerable.Where` from any other method named
//! `Where`, nor a list from a database table. So a call counts when its
//! name is a standard query operator's, no type or symbol is given, and
//! what a step does is only what the standard operator of that name does.
//! The compiler's answer (`roslyn/`) replaces this one when there is one.

use std::collections::HashSet;

use ide_language_api::queries::{
    At, MAX_QUERIES, MAX_QUERY_STEPS, QueryEvidence, QueryExecution, QueryForm, QuerySupport,
    ReadQuery, ReadSource, ReadStep,
};
use tree_sitter::Node;

use crate::frameworks::syntax::{descendants, parse, position, text};

/// Reads LINQ from C# syntax.
#[derive(Debug)]
pub struct Linq;

impl QuerySupport for Linq {
    fn preliminary(&self, source: &str) -> Option<Vec<ReadQuery>> {
        let tree = parse(source)?;
        Some(read(tree.root_node(), source))
    }

    /// The target framework of the selected variant (`Shop net10.0`).
    fn context(&self, selected: &[(String, String)]) -> Option<String> {
        let (_, variant) = selected.iter().find(|(key, _)| key == "project.variant")?;
        let framework = variant.rsplit(' ').next()?;
        framework.starts_with("net").then(|| framework.to_owned())
    }
}

/// Deferred operators, by the names of `System.Linq`. Not all: names that
/// are everyday words of other types are in [`COMMON`].
const DEFERRED: &[&str] = &[
    "AggregateBy",
    "AsEnumerable",
    "AsParallel",
    "AsQueryable",
    "Cast",
    "Chunk",
    "CountBy",
    "DefaultIfEmpty",
    "Distinct",
    "DistinctBy",
    "ExceptBy",
    "GroupBy",
    "GroupJoin",
    "IntersectBy",
    "OfType",
    "OrderBy",
    "OrderByDescending",
    "OrderDescending",
    "Select",
    "SelectMany",
    "SkipLast",
    "SkipWhile",
    "TakeLast",
    "TakeWhile",
    "ThenBy",
    "ThenByDescending",
    "UnionBy",
    "Where",
    "Zip",
];
/// Operators that collect the elements.
const COLLECTS: &[&str] = &["ToArray", "ToDictionary", "ToHashSet", "ToList", "ToLookup"];
/// Operators that return one value.
const REDUCES: &[&str] = &[
    "Aggregate",
    "ElementAtOrDefault",
    "FirstOrDefault",
    "LastOrDefault",
    "LongCount",
    "MaxBy",
    "MinBy",
    "SequenceEqual",
    "SingleOrDefault",
];
/// Operators whose names many other types use: alone they are not taken
/// for a query, unless given a lambda. (name, deferred)
const COMMON: &[(&str, bool)] = &[
    ("All", false),
    ("Any", false),
    ("Append", true),
    ("Average", false),
    ("Concat", true),
    ("Contains", false),
    ("Count", false),
    ("ElementAt", false),
    ("Except", true),
    ("First", false),
    ("Index", true),
    ("Intersect", true),
    ("Join", true),
    ("Last", false),
    ("Max", false),
    ("Min", false),
    ("Order", true),
    ("Prepend", true),
    ("Reverse", true),
    ("Single", false),
    ("Skip", true),
    ("Sum", false),
    ("Take", true),
    ("Union", true),
];

/// What the standard operator `name` does, and whether the name alone
/// suggests a query.
fn operator(name: &str) -> Option<(QueryExecution, bool)> {
    let plain = |name: &str| {
        if DEFERRED.contains(&name) {
            Some((QueryExecution::Deferred, true))
        } else if COLLECTS.contains(&name) {
            Some((QueryExecution::Collects, false))
        } else if REDUCES.contains(&name) {
            Some((QueryExecution::Reduces, true))
        } else {
            let (_, deferred) = COMMON.iter().find(|(n, _)| *n == name)?;
            let execution = if *deferred {
                QueryExecution::Deferred
            } else {
                QueryExecution::Reduces
            };
            Some((execution, false))
        }
    };
    plain(name).or_else(|| {
        // `CountAsync` runs at once, as `Count` does.
        plain(name.strip_suffix("Async")?).filter(|(e, _)| *e != QueryExecution::Deferred)
    })
}

/// The method an invocation names, its name's node and the receiver.
fn called<'t>(call: Node<'t>, src: &str) -> Option<(String, Node<'t>, Node<'t>)> {
    let function = call.child_by_field_name("function")?;
    let (name, receiver) = match function.kind() {
        "member_access_expression" => (
            function.child_by_field_name("name")?,
            function.child_by_field_name("expression")?,
        ),
        // `a?.B()`
        "conditional_access_expression" => {
            let mut cursor = function.walk();
            let binding = function
                .named_children(&mut cursor)
                .find(|c| c.kind() == "member_binding_expression")?;
            (
                binding.child_by_field_name("name")?,
                function.child_by_field_name("condition")?,
            )
        }
        _ => return None,
    };
    let name = if name.kind() == "generic_name" {
        name.named_child(0)?
    } else {
        name
    };
    Some((text(name, src).to_owned(), name, receiver))
}

fn inner(mut node: Node<'_>) -> Node<'_> {
    while node.kind() == "parenthesized_expression" {
        match node.named_child(0) {
            Some(n) => node = n,
            None => break,
        }
    }
    node
}

fn end(node: Node<'_>, src: &str) -> At {
    let p = node.end_position();
    let line_start = node.end_byte() - p.column;
    At {
        line: p.row as u32,
        character: ide_language_api::relations::utf16_column(&src[line_start..], p.column),
    }
}

fn start(node: Node<'_>, src: &str) -> At {
    let (line, character) = position(node, src);
    At { line, character }
}

fn step(name: &str, node: Node<'_>, src: &str, execution: QueryExecution) -> ReadStep {
    ReadStep {
        name: name.to_owned(),
        start: start(node, src),
        end: end(node, src),
        execution,
        evidence: QueryEvidence::Name,
        ..Default::default()
    }
}

fn read(root: Node<'_>, src: &str) -> Vec<ReadQuery> {
    let mut seen: HashSet<usize> = HashSet::new();
    let mut out = Vec::new();
    // Outermost first, so a chain is read once, from its last call.
    for node in descendants(
        root,
        &["invocation_expression", "query_expression"],
        100_000,
    ) {
        if seen.contains(&node.id()) {
            continue;
        }
        let mut steps = Vec::new();
        let mut is_query = false;
        let mut suggested = false;
        let mut current = node;
        while current.kind() == "invocation_expression" && steps.len() < MAX_QUERY_STEPS {
            let Some((name, at, receiver)) = called(current, src) else {
                break;
            };
            let Some((execution, distinct)) = operator(&name) else {
                break;
            };
            let has_lambda = current.child_by_field_name("arguments").is_some_and(|a| {
                let mut cursor = a.walk();
                a.named_children(&mut cursor)
                    .filter_map(|a| a.named_child(0))
                    .any(|e| e.kind() == "lambda_expression")
            });
            suggested |= distinct || has_lambda;
            seen.insert(current.id());
            steps.push(step(&name, at, src, execution));
            current = inner(receiver);
        }
        // Collecting what another operator returned is what queries do, also
        // when each name alone is an everyday one: `a.Take(3).ToList()`.
        suggested |= steps.len() > 1
            && steps
                .iter()
                .any(|s| s.execution == QueryExecution::Collects);
        steps.reverse();
        if current.kind() == "query_expression" {
            seen.insert(current.id());
            is_query = current == node;
            suggested = true;
            let (source, mut clauses) = clauses(current, src);
            clauses.append(&mut steps);
            steps = clauses;
            current = source;
        }
        if steps.is_empty() || !suggested {
            continue;
        }
        steps.truncate(MAX_QUERY_STEPS);
        out.push(ReadQuery {
            start: start(node, src),
            end: end(node, src),
            form: if is_query {
                QueryForm::Query
            } else {
                QueryForm::Method
            },
            source: ReadSource {
                start: start(current, src),
                end: end(current, src),
                ..Default::default()
            },
            steps,
            iterated: node.parent().is_some_and(|p| {
                p.kind() == "foreach_statement" && p.child_by_field_name("right") == Some(node)
            }),
            quoted: (!inside_a_query(node)).then_some(false),
        });
        if out.len() == MAX_QUERIES {
            break;
        }
    }
    out.sort_by_key(|q| (q.start.line, q.start.character));
    out
}

/// Whether `node` is written in a lambda or a query expression, which may
/// be data for a query provider instead of code that runs: only the types
/// tell.
fn inside_a_query(node: Node<'_>) -> bool {
    std::iter::successors(node.parent(), Node::parent)
        .any(|n| matches!(n.kind(), "lambda_expression" | "query_expression"))
}

/// The operators a query expression stands for (C# specification, "Query
/// expression translation"), and the expression it starts from.
fn clauses<'t>(query: Node<'t>, src: &str) -> (Node<'t>, Vec<ReadStep>) {
    let mut cursor = query.walk();
    let parts: Vec<Node<'t>> = query.named_children(&mut cursor).collect();
    let mut source = query;
    let mut steps = Vec::new();
    // The range variable while it is the only one, for `select x`.
    let mut variable: Option<String> = None;
    let mut push = |name: &str, node: Node<'_>| {
        let deferred = QueryExecution::Deferred;
        steps.push(step(name, node, src, deferred));
    };
    let mut merged = false;
    for (i, part) in parts.iter().enumerate() {
        let last_select = parts
            .get(i + 1)
            .is_some_and(|n| n.kind() == "select_clause");
        match part.kind() {
            "from_clause" if i == 0 => {
                variable = part
                    .child_by_field_name("name")
                    .map(|n| text(n, src).to_owned());
                if let Some(e) = crate::frameworks::syntax::last_named(*part) {
                    source = e;
                }
                if part.child_by_field_name("type").is_some() {
                    push("Cast", *part);
                }
            }
            "from_clause" => {
                push("SelectMany", *part);
                merged = last_select;
                variable = None;
            }
            "join_clause" => {
                let mut c = part.walk();
                let into = part
                    .named_children(&mut c)
                    .any(|n| n.kind() == "join_into_clause");
                push(if into { "GroupJoin" } else { "Join" }, *part);
                merged = last_select;
                variable = None;
            }
            "let_clause" => {
                push("Select", *part);
                variable = None;
            }
            "where_clause" => push("Where", *part),
            "order_by_clause" => {
                let mut c = part.walk();
                let mut first = true;
                let children: Vec<Node<'_>> = part.children(&mut c).collect();
                for (j, key) in children.iter().enumerate() {
                    if !key.is_named() {
                        continue;
                    }
                    let descending = children
                        .get(j + 1)
                        .is_some_and(|n| n.kind() == "descending");
                    push(
                        match (first, descending) {
                            (true, false) => "OrderBy",
                            (true, true) => "OrderByDescending",
                            (false, false) => "ThenBy",
                            (false, true) => "ThenByDescending",
                        },
                        *key,
                    );
                    first = false;
                }
            }
            "group_clause" => push("GroupBy", *part),
            "select_clause" => {
                let same = part
                    .named_child(0)
                    .is_some_and(|e| Some(text(e, src)) == variable.as_deref());
                // `select x` adds nothing after another clause.
                if !merged && !(same && i > 1) {
                    push("Select", *part);
                }
                merged = false;
            }
            // `into x` starts again from the result.
            "identifier" => variable = Some(text(*part, src).to_owned()),
            _ => {}
        }
    }
    (source, steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(code: &str) -> Vec<String> {
        let source = format!("class C {{ void M() {{ {code} }} }}");
        Linq.preliminary(&source)
            .unwrap()
            .iter()
            .map(|q| {
                q.steps
                    .iter()
                    .map(|s| s.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }

    #[test]
    fn query_expressions_become_the_operators_the_specification_names() {
        for (query, operators) in [
            ("from x in a select x", "Select"),
            ("from x in a where x > 1 select x", "Where"),
            ("from x in a select x + 1", "Select"),
            (
                "from x in a orderby x.A, x.B descending select x",
                "OrderBy ThenByDescending",
            ),
            ("from x in a from y in x.L select y", "SelectMany"),
            (
                "from x in a from y in x.L where y > 1 select y",
                "SelectMany Where Select",
            ),
            ("from x in a let y = x.B select y", "Select Select"),
            ("from x in a join y in b on x equals y select y", "Join"),
            (
                "from x in a join y in b on x equals y into g select g",
                "GroupJoin",
            ),
            (
                "from x in a group x by x.K into g where g.Any() select g",
                "GroupBy Where",
            ),
            ("from string x in a select x.Length", "Cast Select"),
        ] {
            let found = names(&format!("var q = {query};"));
            assert_eq!(found[0], operators, "{query}");
        }
    }

    #[test]
    fn everyday_names_are_no_query_by_themselves() {
        assert!(names("s.Contains(\"a\"); list.Count(); parts.Reverse(); x.ToList();").is_empty());
        assert_eq!(names("a.Any(x => x > 1);"), ["Any"]);
        assert_eq!(names("a.Take(3).ToList();"), ["Take ToList"]);
        assert_eq!(names("a.Where(f).Count();"), ["Where Count"]);
        assert_eq!(names("Task.WhenAll(a.Select(f));"), ["Select"]);
        assert_eq!(names("a?.Where(f)?.ToList();"), ["Where ToList"]);
        assert_eq!(names("db.Where(f).ToListAsync();"), ["Where ToListAsync"]);
    }

    #[test]
    fn nothing_is_claimed_beyond_the_name() {
        let q = &Linq
            .preliminary("class C { object é = \"😀\" + a.Where(f).ToList(); }")
            .unwrap()[0];
        assert!(q.steps.iter().all(|s| s.symbol.is_none()
            && s.type_name.is_empty()
            && s.evidence == QueryEvidence::Name));
        // UTF-16: the emoji is two units.
        assert_eq!(q.source.start.character, 28);
        assert_eq!(q.steps[1].execution, QueryExecution::Collects);
    }

    #[test]
    fn a_query_inside_another_may_never_run_as_written() {
        let q = Linq
            .preliminary("class C { object x = db.Where(o => o.Lines.Any(l => l.Big)); }")
            .unwrap();
        assert_eq!(q[0].quoted, Some(false));
        assert_eq!(q[1].quoted, None);
    }

    #[test]
    fn broken_code_is_read_as_far_as_it_goes() {
        assert_eq!(names("var q = a.Where(x => x.).ToList(;"), ["Where"]);
    }

    #[test]
    fn the_selected_variant_names_the_framework() {
        let at = |v: &str| Linq.context(&[("project.variant".into(), v.into())]);
        assert_eq!(at("My App net10.0").as_deref(), Some("net10.0"));
        assert_eq!(at("default"), None);
        assert_eq!(Linq.context(&[]), None);
    }
}
