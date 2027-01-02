//! Step definitions of Reqnroll and SpecFlow (P4E-060): methods with
//! `[Given]`, `[When]`, `[Then]` or `[StepDefinition]`.

use ide_language_api::steps::{
    Definition, Dialect, Extent, Parameter, Pattern, Skeleton, StepKind, StepReader, Steps, camel,
    free_name, words,
};

use crate::frameworks::syntax::{
    attribute_string, attributes, descendants, last_named, name_of, parse, text,
};

const MAX_NODES: usize = 20_000;

#[derive(Debug)]
pub struct Reqnroll;

/// Whether Reqnroll takes it for a Cucumber expression. These are its own
/// rules for telling the two apart.
fn is_expression(said: &str) -> bool {
    if said.starts_with('^') || said.ends_with('$') {
        return false;
    }
    let placeholder = said.match_indices('{').any(|(at, _)| {
        let inner = said[at + 1..].split('}').next().unwrap_or("");
        said[at + 1..].contains('}') && inner.chars().all(|c| c.is_alphanumeric() || c == '_')
    });
    if placeholder {
        return true;
    }
    let repeated = said.match_indices('(').any(|(at, _)| {
        let end = said[at..].find(')').map_or(0, |n| at + n);
        end > at + 2 && said[..end].ends_with(['*', '+'])
    });
    !(repeated || said.contains(".*") || said.contains("\\.") || said.contains("\\d+"))
}

/// Whether a method, or the class it is in, has a `[Scope(…)]`.
fn scoped(method: tree_sitter::Node<'_>, source: &str) -> bool {
    let mut at = Some(method);
    while let Some(node) = at {
        let declares = matches!(node.kind(), "method_declaration" | "class_declaration");
        if declares && attributes(node, source).iter().any(|(w, _)| w == "Scope") {
            return true;
        }
        at = node.parent();
    }
    false
}

impl StepReader for Reqnroll {
    fn extensions(&self) -> &'static [&'static str] {
        &["cs"]
    }

    fn likely(&self, text: &str) -> bool {
        [
            "[Given",
            "[When",
            "[Then",
            "[StepDefinition",
            "[StepArgumentTransformation",
        ]
        .iter()
        .any(|w| text.contains(w))
    }

    fn read(&self, _: &str, source: &str) -> Steps {
        let mut out = Steps::default();
        let Some(tree) = parse(source) else {
            return out;
        };
        // SpecFlow before version 4 knows regular expressions only.
        let old = source.contains("TechTalk.SpecFlow");
        for method in descendants(tree.root_node(), &["method_declaration"], MAX_NODES) {
            let name = name_of(method).map(|n| text(n, source).to_owned());
            for (word, attribute) in attributes(method, source) {
                let found = attribute_string(attribute, source);
                if word == "StepArgumentTransformation" {
                    let gives = method.child_by_field_name("returns");
                    let gives = gives.or_else(|| method.child_by_field_name("type"));
                    out.parameters.extend(gives.map(|t| Parameter {
                        name: text(t, source).to_owned(),
                        expressions: found.map(|(said, _)| vec![said]),
                        dialect: Dialect::DotNet,
                        at: attribute.byte_range(),
                    }));
                    continue;
                }
                let kind = match word.as_str() {
                    "Given" => StepKind::Given,
                    "When" => StepKind::When,
                    "Then" => StepKind::Then,
                    "StepDefinition" => StepKind::Any,
                    _ => continue,
                };
                let (pattern, at) = match found {
                    Some((said, node)) if !old && is_expression(&said) => {
                        (Pattern::Expression(said), node.byte_range())
                    }
                    Some((source, node)) => {
                        let pattern = Pattern::Regex {
                            source,
                            dialect: Dialect::DotNet,
                            extent: Extent::Whole,
                            ignore_case: false,
                        };
                        (pattern, node.byte_range())
                    }
                    // Without a text the name of the method says it.
                    None => {
                        let said = last_named(attribute).filter(|n| n.kind() != "identifier");
                        let said = said.map(|n| text(n, source).to_owned());
                        let said = said.or_else(|| name.clone()).unwrap_or_default();
                        (Pattern::Unread(said), attribute.byte_range())
                    }
                };
                out.definitions.push(Definition {
                    kind,
                    pattern,
                    at,
                    name: name.clone(),
                    scoped: scoped(method, source),
                    usual: false,
                });
            }
        }
        out
    }

    fn kinds_matter(&self) -> bool {
        true
    }

    fn refuses_several(&self) -> bool {
        true
    }

    fn add(&self, _: &str, source: &str, new: &[Skeleton]) -> Option<Vec<(usize, String)>> {
        if !source.contains("Reqnroll") && !source.contains("TechTalk.SpecFlow") {
            return None;
        }
        let old = source.contains("TechTalk.SpecFlow");
        let tree = parse(source)?;
        let class = descendants(tree.root_node(), &["class_declaration"], 1).pop()?;
        let body = class.child_by_field_name("body")?;
        let end = body.end_byte().checked_sub(1)?;
        let line = source[..end].rfind('\n').map_or(0, |n| n + 1);
        let alone = source[line..end].trim().is_empty();
        let outer = if alone { &source[line..end] } else { "" };
        let indent = format!("{outer}    ");
        let (mut written, mut taken) = (String::new(), Vec::new());
        for step in new {
            let word = match step.kind {
                StepKind::When => "When",
                StepKind::Then => "Then",
                StepKind::Given | StepKind::Any => "Given",
            };
            let name = format!("{word}{}", camel(&words(&step.expression), true));
            let name = free_name(&name, source, &taken);
            taken.push(name.clone());
            let mut list: Vec<String> = Vec::new();
            for (n, kind) in step.parameters.iter().enumerate() {
                let kind = match kind.as_str() {
                    "int" => "int",
                    "float" => "double",
                    _ => "string",
                };
                list.push(format!("{kind} value{}", n + 1));
            }
            list.extend(step.table.then(|| "DataTable table".to_owned()));
            list.extend(step.text.then(|| "string document".to_owned()));
            let (said, table, pending) = if old {
                (
                    regex_of(&step.expression),
                    "Table table",
                    "ScenarioContext.StepIsPending();",
                )
            } else {
                let said = step.expression.replace("{float}", "{double}");
                (said, "DataTable table", "throw new PendingStepException();")
            };
            let list = list.join(", ").replace("DataTable table", table);
            let said = said.replace('"', "\"\"");
            written += &format!(
                "\n{indent}[{word}(@\"{said}\")]\n{indent}public void {name}({list})\n{indent}{{\n{indent}    {pending}\n{indent}}}\n"
            );
        }
        Some(vec![(if alone { line } else { end }, written)])
    }
}

/// The same as a regular expression.
fn regex_of(expression: &str) -> String {
    let mut out = String::new();
    let mut rest = expression;
    while let Some(c) = rest.chars().next() {
        let value = [
            ("{int}", r"(-?\d+)"),
            ("{float}", r"(-?\d+\.\d+)"),
            ("{string}", "\"(.*)\""),
        ]
        .into_iter()
        .find(|(name, _)| rest.starts_with(name));
        if let Some((name, regex)) = value {
            out += regex;
            rest = &rest[name.len()..];
            continue;
        }
        rest = &rest[c.len_utf8()..];
        // The escapes of an expression are those of a regular one here.
        let escaped = c == '\\' && rest.starts_with(['(', '{', '/', '\\']);
        if escaped {
            let next = rest.chars().next().unwrap_or_default();
            out.extend(if next == '/' {
                vec!['/']
            } else {
                vec!['\\', next]
            });
            rest = &rest[next.len_utf8()..];
        } else if ".*+?()[]|^$".contains(c) {
            out.extend(['\\', c]);
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "using Reqnroll;\n\nnamespace Shop\n{\n    [Binding]\n    public class Steps\n    {\n        [Given(\"I have {int} cups\")]\n        public void Have(int n) { }\n\n        [When(@\"I buy (\\d+) \"\"teas\"\"\"), StepDefinition(\"^x$\")]\n        public void Buy(int n) { }\n\n        [Then]\n        public void Then_it_is_mine() { }\n\n        [StepArgumentTransformation(@\"in (\\d+) days\")]\n        public DateTime Days(int n) => DateTime.Now;\n    }\n}\n";

    #[test]
    fn steps_are_read() {
        assert!(Reqnroll.likely(FILE));
        let steps = Reqnroll.read("Steps.cs", FILE);
        let said: Vec<String> = (steps.definitions.iter())
            .map(|d| format!("{:?} {:?} {:?}", d.kind, d.pattern, d.name.as_deref()))
            .collect();
        assert_eq!(
            said,
            [
                "Given Expression(\"I have {int} cups\") Some(\"Have\")",
                "When Regex { source: \"I buy (\\\\d+) \\\"teas\\\"\", dialect: DotNet, extent: Whole, ignore_case: false } Some(\"Buy\")",
                "Any Regex { source: \"^x$\", dialect: DotNet, extent: Whole, ignore_case: false } Some(\"Buy\")",
                "Then Unread(\"Then_it_is_mine\") Some(\"Then_it_is_mine\")",
            ]
        );
        assert_eq!(steps.parameters[0].name, "DateTime");
        let scoped = |text: &str| {
            let steps = Reqnroll.read("Steps.cs", text).definitions;
            steps.iter().filter(|d| d.scoped).count()
        };
        assert_eq!(scoped(FILE), 0);
        assert_eq!(
            scoped(&FILE.replace("[Given(", "[Scope(Tag = \"a\"), Given(")),
            1
        );
        assert_eq!(
            scoped(&FILE.replace("[Binding]", "[Binding, Scope(Tag = \"a\")]")),
            4
        );
        let old = FILE.replace("using Reqnroll", "using TechTalk.SpecFlow");
        let steps = Reqnroll.read("Steps.cs", &old);
        assert!(matches!(
            steps.definitions[0].pattern,
            Pattern::Regex { .. }
        ));
    }

    #[test]
    fn a_step_is_written() {
        let new = [Skeleton {
            kind: StepKind::When,
            expression: "I say {string} {int} times \\(now.)".into(),
            parameters: vec!["string".into(), "int".into()],
            table: true,
            text: false,
        }];
        let edits = Reqnroll.add("Steps.cs", FILE, &new).unwrap();
        let (at, put) = &edits[0];
        let mut text = FILE.to_owned();
        text.insert_str(*at, put);
        assert!(text.ends_with("DateTime.Now;\n\n        [When(@\"I say {string} {int} times \\(now.)\")]\n        public void WhenISayTimesNow(string value1, int value2, DataTable table)\n        {\n            throw new PendingStepException();\n        }\n    }\n}\n"), "{text}");
        assert_eq!(Reqnroll.read("Steps.cs", &text).definitions.len(), 5);
        assert_eq!(
            regex_of("I say {string} {int} times \\(now.)"),
            "I say \"(.*)\" (-?\\d+) times \\(now\\.\\)"
        );
        assert!(Reqnroll.add("a.cs", "class A { }", &new).is_none());
    }
}
