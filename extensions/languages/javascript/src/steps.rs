//! Step definitions of Cucumber in JavaScript and TypeScript (P4E-060):
//! cucumber-js, the preprocessor for Cypress, and playwright-bdd.

use ide_language_api::steps::{
    Definition, Dialect, Extent, Parameter, Pattern, Skeleton, StepKind, StepReader, Steps,
    unescaped,
};
use tree_sitter::Node;

use crate::frameworks::syntax::{arguments, call, descendants, pair, parse, string_value, text};

const MAX_CALLS: usize = 20_000;
const WORDS: [(&str, StepKind); 7] = [
    ("Given", StepKind::Given),
    ("When", StepKind::When),
    ("Then", StepKind::Then),
    ("And", StepKind::Any),
    ("But", StepKind::Any),
    ("Step", StepKind::Any),
    ("defineStep", StepKind::Any),
];

#[derive(Debug)]
pub struct CucumberJs;

fn kind_of(name: &str) -> Option<StepKind> {
    let found = WORDS.iter().find(|(word, _)| *word == name);
    found.map(|(_, kind)| *kind)
}

fn string(node: Node<'_>, source: &str) -> Option<String> {
    string_value(node, source).map(|s| unescaped(&s, Dialect::JavaScript))
}

/// The source of a regular expression, and whether it ignores case.
fn regex(node: Node<'_>, source: &str) -> Option<(String, bool)> {
    if node.kind() != "regex" {
        return None;
    }
    let pattern = text(node.child_by_field_name("pattern")?, source);
    let flags = node.child_by_field_name("flags");
    let ignore_case = flags.is_some_and(|f| text(f, source).contains('i'));
    Some((pattern.to_owned(), ignore_case))
}

fn pattern(node: Node<'_>, source: &str) -> Pattern {
    if let Some(said) = string(node, source) {
        return Pattern::Expression(said);
    }
    match regex(node, source) {
        Some((source, ignore_case)) => Pattern::Regex {
            source,
            dialect: Dialect::JavaScript,
            extent: Extent::Anywhere,
            ignore_case,
        },
        None => Pattern::Unread(text(node, source).to_owned()),
    }
}

/// `{ name: 'flight', regexp: /…/ }`.
fn parameter(object: Node<'_>, source: &str) -> Option<Parameter> {
    let named = pair(object, "name", source)?;
    let one = |n: Node<'_>| regex(n, source).map(|r| r.0).or_else(|| string(n, source));
    let expressions = pair(object, "regexp", source).and_then(|value| {
        if value.kind() != "array" {
            return one(value).map(|e| vec![e]);
        }
        let mut cursor = value.walk();
        value.named_children(&mut cursor).map(one).collect()
    });
    Some(Parameter {
        name: string(named, source)?,
        expressions,
        dialect: Dialect::JavaScript,
        at: named.byte_range(),
    })
}

impl StepReader for CucumberJs {
    fn extensions(&self) -> &'static [&'static str] {
        &["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx"]
    }

    fn likely(&self, text: &str) -> bool {
        let words = WORDS.iter().map(|(w, _)| *w);
        text.contains("arameterType(")
            || words
                .filter(|w| !matches!(*w, "And" | "But" | "Step"))
                .any(|w| text.contains(&format!("{w}(")) || text.contains(&format!("{w}<")))
    }

    fn read(&self, rel: &str, source: &str) -> Steps {
        let mut out = Steps::default();
        let Some(tree) = parse(rel, source) else {
            return out;
        };
        for node in descendants(tree.root_node(), &["call_expression"], MAX_CALLS) {
            let Some((name, None)) = call(node, source) else {
                continue;
            };
            let arguments = arguments(node);
            if name == "defineParameterType" || name == "ParameterType" {
                let object = arguments.first().filter(|a| a.kind() == "object");
                out.parameters
                    .extend(object.and_then(|o| parameter(*o, source)));
                continue;
            }
            // With less there is nothing to run: another function of that name.
            let [said, .., run] = arguments.as_slice() else {
                continue;
            };
            let runs = matches!(
                run.kind(),
                "arrow_function"
                    | "function_expression"
                    | "function"
                    | "generator_function"
                    | "identifier"
                    | "member_expression"
                    | "call_expression"
            );
            let Some(kind) = kind_of(&name).filter(|_| runs) else {
                continue;
            };
            let named = (run.kind() == "identifier").then_some(*run);
            let named = named.or_else(|| run.child_by_field_name("name"));
            out.definitions.push(Definition {
                kind,
                pattern: pattern(*said, source),
                at: said.byte_range(),
                name: named.map(|n| text(n, source).to_owned()),
                scoped: false,
                usual: false,
            });
        }
        out
    }

    fn kinds_matter(&self) -> bool {
        false
    }

    fn refuses_several(&self) -> bool {
        true
    }

    fn add(&self, rel: &str, source: &str, new: &[Skeleton]) -> Option<Vec<(usize, String)>> {
        let tree = parse(rel, source)?;
        // Where the words come from, and which of them are there.
        let lists = descendants(
            tree.root_node(),
            &["named_imports", "object_pattern"],
            MAX_CALLS,
        );
        let (list, known) = lists.into_iter().find_map(|list| {
            let mut cursor = list.walk();
            let names: Vec<Node<'_>> = list.named_children(&mut cursor).collect();
            let known: Vec<&str> = names.iter().map(|n| text(*n, source)).collect();
            known
                .iter()
                .any(|n| kind_of(n).is_some())
                .then(|| (names.last().map(tree_sitter::Node::end_byte), known))
        })?;
        let mut words: Vec<&str> = Vec::new();
        let mut written = String::new();
        for step in new {
            let word = match step.kind {
                StepKind::When => "When",
                StepKind::Then => "Then",
                StepKind::Given | StepKind::Any => "Given",
            };
            if !known.contains(&word) && !words.contains(&word) {
                words.push(word);
            }
            let mut names: Vec<String> = Vec::new();
            for kind in &step.parameters {
                let base = match kind.as_str() {
                    "string" | "word" => "text",
                    _ => "number",
                };
                names.push(ide_language_api::steps::free_name(base, "", &names));
            }
            names.extend(step.table.then(|| "table".to_owned()));
            names.extend(step.text.then(|| "document".to_owned()));
            let typed = matches!(rel.rsplit('.').next(), Some("ts" | "mts" | "cts" | "tsx"));
            let kind = |name: &str| match name.trim_end_matches(char::is_numeric) {
                "number" => "number",
                "table" => "any",
                _ => "string",
            };
            let list: Vec<String> = (names.iter())
                .map(|n| {
                    if typed {
                        format!("{n}: {}", kind(n))
                    } else {
                        n.clone()
                    }
                })
                .collect();
            let said = step.expression.replace('\\', "\\\\").replace('\'', "\\'");
            written += &format!(
                "\n{word}('{said}', function ({}) {{\n  return 'pending';\n}});\n",
                list.join(", ")
            );
        }
        let mut out = Vec::new();
        if !words.is_empty() {
            out.push((list?, format!(", {}", words.join(", "))));
        }
        if !source.ends_with('\n') {
            written.insert(0, '\n');
        }
        out.push((source.len(), written));
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "import { Given, When, defineParameterType } from '@cucumber/cucumber';\ndefineParameterType({ name: 'colour', regexp: [/red/, /blue|green/], transformer: (s) => s });\nGiven('I have {int} cup\\'s \\\\(big)', function have(n) {});\nWhen(/^I buy (\\d+)$/i, { timeout: 5 }, buy);\nWhen('a' + b, async () => {});\nThen('no function');\nexpect.Given('x', () => {});\n";

    #[test]
    fn steps_are_read() {
        assert!(CucumberJs.likely(FILE) && !CucumberJs.likely("given('x')"));
        let steps = CucumberJs.read("a.ts", FILE);
        let said: Vec<String> = (steps.definitions.iter())
            .map(|d| format!("{:?} {:?} {:?}", d.kind, d.pattern, d.name))
            .collect();
        assert_eq!(
            said,
            [
                "Given Expression(\"I have {int} cup's \\\\(big)\") Some(\"have\")",
                "When Regex { source: \"^I buy (\\\\d+)$\", dialect: JavaScript, extent: Anywhere, ignore_case: true } Some(\"buy\")",
                "When Unread(\"'a' + b\") None",
            ]
        );
        assert_eq!(&FILE[steps.definitions[1].at.clone()], "/^I buy (\\d+)$/i");
        let colour = &steps.parameters[0];
        assert_eq!(colour.name, "colour");
        let all = ["red".to_owned(), "blue|green".to_owned()];
        assert_eq!(colour.expressions.as_deref(), Some(&all[..]));
    }

    #[test]
    fn a_step_is_written() {
        let new = [Skeleton {
            kind: StepKind::Then,
            expression: "it's {int} or {int} \\(or)".into(),
            parameters: vec!["int".into(), "int".into()],
            table: true,
            text: false,
        }];
        let text = "import { Given } from '@cucumber/cucumber';\n";
        let edits = CucumberJs.add("a.ts", text, &new).unwrap();
        assert_eq!(edits[0], (text.find(" }").unwrap(), ", Then".to_owned()));
        assert_eq!(
            edits[1].1,
            "\nThen('it\\'s {int} or {int} \\\\(or)', function (number: number, number2: number, table: any) {\n  return 'pending';\n});\n"
        );
        assert!(CucumberJs.add("a.ts", "let a = 1;\n", &new).is_none());
    }
}
