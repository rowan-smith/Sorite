//! The C# side of the differential harness: the reviewed expectations
//! written in the fixture's comments, Sorite's own readings, and what
//! counts as the same.
#![allow(dead_code)]
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use ide_core::contracts::{Confidence, QueryEvidence, QueryFlow};
use ide_core::languages::declarations::{DeclarationLimits, declarations};
use ide_core::languages::provider::bundled_providers;
use ide_core::languages::queries::ReadQuery;
use ide_core::languages::{GrammarId, SyntaxEdit, SyntaxTree};
use ide_core::text::{ByteTextPosition, Rope};

use super::differential::*;

pub const DECLARATIONS: &str = "declarations";
pub const DEFINITIONS: &str = "definitions";
pub const REFERENCES: &str = "references";
pub const DIAGNOSTICS: &str = "diagnostics";
pub const QUERIES: &str = "queries";

/// The files with expectations for `capability`.
pub fn files(capability: &str) -> &'static [&'static str] {
    match capability {
        QUERIES => &["App/Queries.cs", "App/Broken.cs", "Model/Operators.cs"],
        DECLARATIONS | DIAGNOSTICS => &["App/Shapes.cs", "App/Broken.cs"],
        _ => &["App/Shapes.cs"],
    }
}

pub fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/languages/dotnet/tests/fixtures/intelligence")
}

/// A fixture file with the line endings of the repository, on Windows too.
pub fn fixture_text(file: &str) -> String {
    std::fs::read_to_string(fixture().join(file))
        .unwrap()
        .replace("\r\n", "\n")
}

/// The preprocessor symbols the fixture tests: whether `line`'s
/// surroundings are compiled for `framework`.
fn compiled_lines(text: &str, framework: &str) -> Vec<bool> {
    let mut on = true;
    text.lines()
        .map(|line| {
            let line = line.trim_start();
            if line.starts_with("#if NETSTANDARD2_0") {
                on = framework == "netstandard2.0";
            } else if line.starts_with("#if NET10_0_OR_GREATER") {
                on = framework == "net10.0";
            } else if line.starts_with("#else") {
                on = !on;
            } else if line.starts_with("#endif") {
                on = true;
            }
            on
        })
        .collect()
}

/// Each `mark` comment of `text`: the byte its line starts at, the code
/// before the first comment marker, and what the marker says.
fn markers<'t>(text: &'t str, mark: &'t str) -> Vec<(usize, &'t str, &'t str)> {
    let mut found = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let first = ["//:", "//>", "//!"]
            .iter()
            .filter_map(|m| line.find(m))
            .min();
        // The header explains the markers; it is all comment.
        if let Some(first) = first.filter(|_| !line.starts_with("//")) {
            for part in line[first..].split("//").skip(1) {
                if let Some(says) = part.strip_prefix(&mark[2..]) {
                    found.push((start, &line[..first], says.trim()));
                }
            }
        }
        start += line.len();
    }
    found
}

/// The first whole-word `name` of `code`.
pub fn word(code: &str, name: &str) -> Option<usize> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    code.match_indices(name).map(|(i, _)| i).find(|&i| {
        !name.starts_with(is_word)
            || (!code[..i].ends_with(is_word) && !code[i + name.len()..].starts_with(is_word))
    })
}

fn item(path: &str, byte: usize, name: &str, values: &[(&'static str, &str)]) -> Item {
    Item {
        key: Key {
            path: path.into(),
            byte,
            name: name.into(),
        },
        values: values.iter().map(|(k, v)| (*k, (*v).to_owned())).collect(),
    }
}

/// The use `name => text` marks, and the byte of its declaration's name.
pub fn definitions(text: &str) -> Vec<(usize, String, String)> {
    markers(text, "//>")
        .into_iter()
        .map(|(line, code, says)| {
            let (name, target) = says.split_once(" => ").unwrap();
            // The last use on the line (`new Circle(1).Area`) unless `#1`.
            let (name, first) = match name.strip_suffix("#1") {
                Some(name) => (name, word(code, name)),
                None => (name, None),
            };
            let last = code
                .char_indices()
                .rev()
                .find_map(|(i, _)| (word(&code[i..], name) == Some(0)).then_some(i))
                .unwrap_or_else(|| panic!("no {name} in {code}"));
            let at = first.unwrap_or(last);
            (line + at, name.to_owned(), target.to_owned())
        })
        .collect()
}

/// Where the declaration of `name` is, on the line of `texts` with `target`.
pub fn declared_at(texts: &[(&str, String)], name: &str, target: &str) -> (String, usize) {
    for (file, text) in texts {
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            let code = line.split("//").next().unwrap();
            if let Some(from) = code.find(target) {
                let at = from + word(&code[from..], name).unwrap();
                return ((*file).to_owned(), start + at);
            }
            start += line.len();
        }
    }
    panic!("no line has `{target}`");
}

/// The reviewed facts of `file`.
pub fn expected(capability: &str, file: &str, text: &str, framework: &str) -> Vec<Item> {
    let compiled = compiled_lines(text, framework);
    let is_compiled = |byte: usize| compiled[text[..byte].matches('\n').count()];
    let mut items = Vec::new();
    match capability {
        DECLARATIONS => {
            for (line, code, says) in markers(text, "//:") {
                if !is_compiled(line) {
                    continue;
                }
                for one in says.split(" ; ") {
                    let [kind, name, container] = one.split(' ').collect::<Vec<_>>()[..] else {
                        panic!("{one}");
                    };
                    let written = name.trim_end_matches("[]");
                    let at = word(code, written).unwrap_or_else(|| panic!("{one}"));
                    let mut values = vec![("kind", kind)];
                    if container != "-" {
                        values.push(("container", container));
                    }
                    items.push(item(file, line + at, written, &values));
                }
            }
        }
        DIAGNOSTICS => {
            for (line, _, says) in markers(text, "//!") {
                items.push(item(file, line, says, &[]));
            }
        }
        QUERIES => {
            for (place, chain, says) in query_markers(text, framework) {
                items.extend(expected_chain(file, place, chain, &says));
            }
        }
        other => panic!("{other} has no expectations by file"),
    }
    items
}

/// The `//=` markers: the byte of the block's first line, the marker's
/// number in the block, and what it says.
fn query_markers(text: &str, framework: &str) -> Vec<(usize, usize, String)> {
    let mut found = Vec::new();
    let (mut start, mut block, mut n) = (0, None, 0);
    for line in text.split_inclusive('\n') {
        let marker = line
            .split_once("//=")
            .filter(|_| !line.starts_with("//"))
            .map(|(_, m)| m.trim());
        if let Some(says) = marker {
            let says = match says.strip_prefix('[').and_then(|s| s.split_once("] ")) {
                Some((only, rest)) => (only == framework).then_some(rest),
                None => Some(says),
            };
            let place = *block.get_or_insert(start);
            if let Some(says) = says {
                found.push((place, n, says.to_owned()));
            }
            n += 1;
        } else {
            (block, n) = (None, 0);
        }
        start += line.len();
    }
    found
}

fn chain_name(chain: usize, step: usize, name: &str) -> String {
    format!("{chain}.{step} {name}")
}

fn expected_chain(file: &str, place: usize, chain: usize, says: &str) -> Vec<Item> {
    let (says, flags) = says.split_once(" ; ").unwrap_or((says, ""));
    let mut parts = says.split(" | ");
    let head: Vec<&str> = parts.next().unwrap().splitn(3, ' ').collect();
    let mut items = vec![item(
        file,
        place,
        &chain_name(chain, 0, "source"),
        &[
            ("form", head[0]),
            ("flow", head[1]),
            ("element", head[2]),
            ("iterated", &flags.contains("iterated").to_string()),
            ("quoted", &flags.contains("quoted").to_string()),
        ],
    )];
    for (i, step) in parts.enumerate() {
        let part: Vec<&str> = step.splitn(4, ' ').collect();
        let (execution, evidence) = match part[1].split_once("(iterator)") {
            Some((e, _)) => (e, "iterator"),
            None if part[1] == "unresolved" => (part[1], "none"),
            None => (part[1], "operator"),
        };
        items.push(item(
            file,
            place,
            &chain_name(chain, i + 1, part[0]),
            &[
                ("execution", execution),
                ("evidence", evidence),
                ("flow", part[2]),
                ("element", part[3]),
                ("written", part[0]),
            ],
        ));
    }
    items
}

/// A symbol kind of the language server protocol in the harness's words.
pub fn kind(lsp: u32) -> &'static str {
    match lsp {
        2..=4 => "module",
        5 => "class",
        6 => "method",
        7 => "property",
        8 => "field",
        9 => "constructor",
        10 => "enum",
        11 => "interface",
        12 => "function",
        13 => "variable",
        14 => "constant",
        22 => "variant",
        23 => "struct",
        24 => "event",
        25 => "operator",
        _ => "other",
    }
}

/// The name written at `byte`, when the server's label starts with it;
/// otherwise the label, so a place that is not the name's shows.
pub fn name_at(text: &str, byte: usize, label: &str) -> String {
    let written: String = text[byte..]
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '+')
        .collect();
    if !written.is_empty() && label.contains(&written) {
        written
    } else {
        label.to_owned()
    }
}

fn flow(f: QueryFlow) -> Option<&'static str> {
    Some(match f {
        QueryFlow::Sequence => "sequence",
        QueryFlow::Queryable => "queryable",
        QueryFlow::Async => "async",
        QueryFlow::Parallel => "parallel",
        QueryFlow::Value => "value",
        QueryFlow::Unknown => return None,
    })
}

/// Queries as items, each tied to the marker its statement follows. A
/// field the reader leaves open is absent.
pub fn query_items(file: &str, text: &str, framework: &str, queries: &[ReadQuery]) -> Vec<Item> {
    let mut blocks: Vec<usize> = query_markers(text, framework).iter().map(|m| m.0).collect();
    blocks.dedup();
    let mut in_block: BTreeMap<usize, usize> = BTreeMap::new();
    let mut items = Vec::new();
    for q in queries {
        let at = byte_at(text, q.start.line, q.start.character);
        // Code after a marker on the same line belongs to it, too.
        let place = blocks
            .iter()
            .rev()
            .find(|b| **b <= at)
            .copied()
            .unwrap_or(0);
        let chain = in_block.entry(place).or_default();
        let mut values = BTreeMap::from([
            ("form", format!("{:?}", q.form).to_lowercase()),
            ("iterated", q.iterated.to_string()),
        ]);
        if let Some(quoted) = q.quoted {
            values.insert("quoted", quoted.to_string());
        }
        let known = |values: &mut BTreeMap<_, _>, f, element: &Option<String>| {
            if let Some(f) = flow(f) {
                values.insert("flow", f.to_owned());
                values.insert("element", element.clone().unwrap_or("-".into()));
            }
        };
        known(&mut values, q.source.flow, &q.source.element);
        items.push(Item {
            key: Key {
                path: file.into(),
                byte: place,
                name: chain_name(*chain, 0, "source"),
            },
            values,
        });
        for (i, s) in q.steps.iter().enumerate() {
            let at = byte_at(text, s.start.line, s.start.character);
            let written: String = text[at..]
                .chars()
                .take_while(|c| c.is_alphanumeric())
                .collect();
            let mut values = BTreeMap::from([("written", written)]);
            values.insert("execution", format!("{:?}", s.execution).to_lowercase());
            match s.evidence {
                // Less than the expectations state, and not against them.
                QueryEvidence::Name => {}
                e => {
                    values.insert("evidence", format!("{e:?}").to_lowercase());
                }
            }
            known(&mut values, s.flow, &s.element);
            items.push(Item {
                key: Key {
                    path: file.into(),
                    byte: place,
                    name: chain_name(*chain, i + 1, &s.name),
                },
                values,
            });
        }
        *chain += 1;
    }
    items
}

/// What counts as the same, and why.
pub fn rules(capability: &str) -> &'static [Rule] {
    match capability {
        QUERIES => &[
            Rule {
                field: "execution",
                same: |want, got| got == "deferred" && matches!(want, "streaming" | "buffered"),
                why: "deferred leaves open how the input is read; it does not contradict either",
            },
            Rule {
                field: "written",
                same: |want, got| {
                    let clause = match want {
                        "Where" => "where",
                        "Select" => "select",
                        "SelectMany" | "Cast" => "from",
                        "GroupBy" => "group",
                        "Join" => "join",
                        _ => return false,
                    };
                    got == clause
                },
                why: "in a query expression the clause stands for the operator",
            },
            Rule {
                field: "written",
                same: |want, got| want.starts_with("OrderBy") && got == "o",
                why: "an `orderby` clause has one operator for each key, so the key stands for it",
            },
        ],
        DECLARATIONS => &[
            Rule {
                field: "kind",
                same: |want, got| want == "event" && got == "field",
                why: "a field-like event is declared as a field of a delegate type",
            },
            Rule {
                field: "kind",
                same: |want, got| want == "constant" && got == "field",
                why: "a constant is a field in C#'s own terms",
            },
        ],
        _ => &[],
    }
}

const PARAMETER: &str = "a record's positional property is written as a parameter, not as a member";
const ALIAS: &str = "a using alias is no member of the file";
const FIELD: &str = "the compiler's symbol for an enum member is a field";

const fn differs(
    provider: &'static str,
    name: &'static str,
    what: &'static str,
    why: &'static str,
) -> Accepted {
    Accepted {
        provider,
        name,
        what,
        why,
    }
}

const DECLARED_DIFFERENTLY: &[Accepted] = &[
    differs("csharp-ls", "Money", "missing", ALIAS),
    differs("roslyn", "Money", "missing", ALIAS),
    differs("csharp-ls", "X", "missing", PARAMETER),
    differs("csharp-ls", "Y", "missing", PARAMETER),
    differs("roslyn", "X", "missing", PARAMETER),
    differs("roslyn", "Y", "missing", PARAMETER),
    differs("csharp-ls", "None", "kind", FIELD),
    differs("csharp-ls", "Round", "kind", FIELD),
    differs(
        "csharp-ls",
        "Shapes.cs",
        "extra",
        "it lists the file itself",
    ),
    differs(
        "csharp-ls",
        "Broken.cs",
        "extra",
        "it lists the file itself",
    ),
    differs("roslyn", "Local", "extra", "it lists local functions"),
];

/// Reviewed differences of the compiler-backed providers.
pub fn accepted(capability: &str) -> &'static [Accepted] {
    match capability {
        DECLARATIONS => DECLARED_DIFFERENTLY,
        _ => &[],
    }
}

/// Findings about the compiler-backed providers that are known defects:
/// the provider, part of the finding, and what is wrong.
pub const KNOWN_REFERENCE: &[(&str, &str, &str)] = &[
    ("csharp-ls", "`Changed`: not given", "events are missing"),
    (
        "roslyn",
        "`Shape`: kind is `method`, expected `constructor`",
        "a constructor is listed as a method",
    ),
];

/// Findings about Sorite's own readings that are known, and why. Each one
/// bars the capability from being preferred over a compiler.
pub const KNOWN_NATIVE: &[(&str, &str)] = &[
    (
        "`OnlyElsewhere`",
        "names in inactive conditional code are read like any other",
    ),
    (
        "Model/Operators.cs@821 `1.",
        "a query in inactive conditional code is read like any other",
    ),
    (
        "App/Queries.cs@5080 `0.1 Select`",
        "an operator it does not know becomes part of the source, so the next one comes first",
    ),
    (
        "App/Queries.cs@5462",
        "the query pattern and the names on a type that is no sequence",
    ),
];

pub fn read_queries(text: &str) -> Vec<ReadQuery> {
    bundled_providers()
        .iter()
        .find_map(|p| p.queries())
        .expect("C# reads queries")
        .preliminary(text)
        .unwrap()
}

/// What Sorite itself says about `text`.
pub fn native(capability: &str, file: &str, text: &str, framework: &str) -> Observation {
    let answer = match capability {
        DECLARATIONS => {
            let limits = DeclarationLimits {
                deadline: Duration::from_secs(5),
                ..DeclarationLimits::default()
            };
            let found = declarations(GrammarId::CSharp, text, &limits).unwrap();
            let items = found
                .items
                .iter()
                .map(|d| {
                    let mut values = vec![("kind", d.kind.label())];
                    if let Some(c) = &d.container {
                        values.push(("container", c));
                    }
                    let at = byte_at(text, d.line, d.character);
                    item(file, at, &d.name, &values)
                })
                .collect();
            Answer::Items {
                items,
                partial: found.truncated.then(|| "truncated".to_owned()),
            }
        }
        QUERIES => Answer::Items {
            items: query_items(file, text, framework, &read_queries(text)),
            partial: None,
        },
        other => Answer::Unsupported(format!("Sorite has no {other} of its own for C#")),
    };
    Observation {
        provider: format!("sorite.syntax {}", env!("CARGO_PKG_VERSION")),
        native: true,
        confidence: Confidence::Approximate,
        context: Context {
            text: text.to_owned(),
            build: framework.to_owned(),
        },
        answer,
    }
}

/// Edit the text the way typing does, a break and its repair at a time,
/// and compare the syntax tree the editor keeps with one read afresh.
///
/// Only text without syntax errors is compared. How Tree-sitter recovers
/// from an error depends on what it could keep of the earlier tree, so
/// structure around an error is approximate and may differ from a fresh
/// reading until the error is gone.
pub fn incremental_equals_fresh(text: &str) {
    let point = |text: &str, byte: usize| ByteTextPosition {
        line: text[..byte].matches('\n').count(),
        byte_column: byte - text[..byte].rfind('\n').map_or(0, |i| i + 1),
    };
    let facts = |tree: &SyntaxTree, rope: &Rope| {
        let mut ranges = Vec::new();
        for byte in (0..rope.len_bytes()).step_by(97) {
            ranges.push(tree.enclosing_ranges(byte..byte, 32));
        }
        (format!("{:?}", tree.folds(rope)), ranges)
    };
    let mut now = text.to_owned();
    let mut tree = SyntaxTree::new(GrammarId::CSharp).unwrap();
    assert!(tree.parse_until(&Rope::from_str(&now), &|| false));
    let mut replace = |now: &mut String, start: usize, end: usize, with: &str| {
        let mut edit = SyntaxEdit {
            start_byte: start,
            old_end_byte: end,
            new_end_byte: start + with.len(),
            start_position: point(now, start),
            old_end_position: point(now, end),
            new_end_position: point(now, start),
        };
        now.replace_range(start..end, with);
        edit.new_end_position = point(now, start + with.len());
        tree.apply_edit(&edit);
        let rope = Rope::from_str(now);
        assert!(tree.parse_until(&rope, &|| false));
        facts(&tree, &rope)
    };
    let fresh = |now: &str| {
        let mut tree = SyntaxTree::new(GrammarId::CSharp).unwrap();
        let rope = Rope::from_str(now);
        assert!(tree.parse_until(&rope, &|| false));
        facts(&tree, &rope)
    };
    // A fixed sequence of places: the same run on every machine.
    let mut seed = 7_u64;
    let mut place = |now: &str, span: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let on_char = |mut byte: usize| {
            while !now.is_char_boundary(byte) {
                byte -= 1;
            }
            byte
        };
        let start = on_char((seed >> 33) as usize % now.len());
        let end = on_char((start + (seed >> 20) as usize % span).min(now.len()));
        (start, end.max(start))
    };
    for broken in [
        "x",
        "\n",
        "{",
        "}",
        "/* é 😀",
        "\"",
        "var q = a.Where(b => b.",
        "",
    ] {
        for _ in 0..6 {
            let (start, end) = place(&now, 12);
            let was = now[start..end].to_owned();
            replace(&mut now, start, end, broken);
            let repaired = replace(&mut now, start, start + broken.len(), &was);
            assert_eq!(repaired, fresh(&now), "{broken:?} at {start}, repaired");
        }
        // A new line that is right by itself stays.
        let (at, _) = place(&now, 1);
        let line = now[..at].rfind('\n').map_or(0, |i| i + 1);
        let added = replace(&mut now, line, line, "/* é 😀 */\n");
        assert_eq!(added, fresh(&now), "a comment at {line}");
    }
}
