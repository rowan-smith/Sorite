//! Step definitions of Cucumber in Java (P4E-060): methods with an
//! annotation in any language, and the functions of `io.cucumber.java8`.

use ide_language_api::steps::{
    Definition, Dialect, Extent, Parameter, Pattern, Skeleton, StepKind, StepReader, Steps, camel,
    free_name, unescaped, words,
};
use tree_sitter::Node;

use crate::frameworks::syntax::{
    Annotation, annotation_element, annotation_strings, annotations, descendants, parse,
    string_value, text,
};

const MAX_NODES: usize = 20_000;
/// Annotations of the same packages that are no steps.
const OTHERS: [&str; 11] = [
    "Before",
    "After",
    "BeforeStep",
    "AfterStep",
    "BeforeAll",
    "AfterAll",
    "ParameterType",
    "DataTableType",
    "DocStringType",
    "DefaultDataTableEntryTransformer",
    "Override",
];

#[derive(Debug)]
pub struct CucumberJvm;

/// Java: an expression unless it looks like a regular one.
fn pattern(said: &str) -> Pattern {
    let regex = |source: &str| Pattern::Regex {
        source: source.to_owned(),
        dialect: Dialect::Java,
        extent: Extent::Anywhere,
        ignore_case: false,
    };
    if said.starts_with('^') || said.ends_with('$') {
        return regex(said);
    }
    match said.strip_prefix('/').and_then(|s| s.strip_suffix('/')) {
        Some(inner) => regex(inner),
        None => Pattern::Expression(said.to_owned()),
    }
}

fn kind_of(name: &str) -> StepKind {
    match name {
        "Given" => StepKind::Given,
        "When" => StepKind::When,
        "Then" => StepKind::Then,
        _ => StepKind::Any,
    }
}

/// The names that the file imports as steps, and whether it imports a whole
/// language: the words of `io.cucumber.java.de` are German.
fn imported(source: &str) -> (Vec<&str>, bool) {
    let (mut names, mut all) = (Vec::new(), false);
    for line in source.lines() {
        let Some(path) = line.trim().strip_prefix("import io.cucumber.java.") else {
            continue;
        };
        let path = path.trim_end_matches(|c: char| c == ';' || c.is_whitespace());
        match path.split_once('.') {
            Some((_, "*")) => all = true,
            Some((_, name)) => names.push(name),
            None => {}
        }
    }
    (names, all)
}

/// The value of an annotation: where it is written, and what it says.
fn value<'t>(annotation: &Annotation<'t>) -> Option<Node<'t>> {
    let list = annotation.node.child_by_field_name("arguments")?;
    let mut cursor = list.walk();
    let first = list.named_children(&mut cursor).next()?;
    if first.kind() == "element_value_pair" {
        return first.child_by_field_name("value");
    }
    Some(first)
}

fn said(node: Node<'_>, source: &str) -> Pattern {
    match string_value(node, source) {
        Some(inner) => pattern(&unescaped(&inner, Dialect::Java)),
        None => Pattern::Unread(text(node, source).to_owned()),
    }
}

impl StepReader for CucumberJvm {
    fn extensions(&self) -> &'static [&'static str] {
        &["java"]
    }

    fn likely(&self, text: &str) -> bool {
        text.contains("io.cucumber.java")
    }

    fn read(&self, _: &str, source: &str) -> Steps {
        let mut out = Steps::default();
        let Some(tree) = parse(source) else {
            return out;
        };
        let (names, all) = imported(source);
        let root = tree.root_node();
        for method in descendants(root, &["method_declaration"], MAX_NODES) {
            let name = method.child_by_field_name("name");
            let name = name.map(|n| text(n, source).to_owned());
            for annotation in annotations(method, source) {
                let word = annotation.name.as_str();
                if word == "ParameterType" {
                    let own = annotation_element(annotation.node, "name", source);
                    let own = own.map(|n| n.trim_matches('"').to_owned());
                    let strings = annotation_strings(annotation.node, &["value"], source);
                    let expressions: Vec<String> = strings
                        .iter()
                        .map(|s| unescaped(s, Dialect::Java))
                        .collect();
                    out.parameters
                        .extend(own.or_else(|| name.clone()).map(|name| Parameter {
                            name,
                            expressions: (!expressions.is_empty()).then_some(expressions),
                            dialect: Dialect::Java,
                            at: annotation.node.byte_range(),
                        }));
                    continue;
                }
                let full = annotation.node.child_by_field_name("name");
                let full = full.is_some_and(|n| text(n, source).starts_with("io.cucumber.java."));
                let step = names.contains(&word) || full || all && !OTHERS.contains(&word);
                let Some(value) = value(&annotation).filter(|_| step) else {
                    continue;
                };
                out.definitions.push(Definition {
                    kind: kind_of(word),
                    pattern: said(value, source),
                    at: value.byte_range(),
                    name: name.clone(),
                    scoped: false,
                    usual: false,
                });
            }
        }
        if source.contains("io.cucumber.java8") {
            for call in descendants(root, &["method_invocation"], MAX_NODES) {
                let word = call.child_by_field_name("name").map(|n| text(n, source));
                let list = call.child_by_field_name("arguments");
                let (Some(word), Some(list), None) =
                    (word, list, call.child_by_field_name("object"))
                else {
                    continue;
                };
                let mut cursor = list.walk();
                let list: Vec<Node<'_>> = list.named_children(&mut cursor).collect();
                let runs = list
                    .last()
                    .is_some_and(|n| matches!(n.kind(), "lambda_expression" | "method_reference"));
                if !runs || list.len() < 2 || !word.starts_with(char::is_uppercase) {
                    continue;
                }
                if OTHERS.contains(&word) || word.ends_with("Type") {
                    continue;
                }
                out.definitions.push(Definition {
                    kind: kind_of(word),
                    pattern: said(list[0], source),
                    at: list[0].byte_range(),
                    name: None,
                    scoped: false,
                    usual: false,
                });
            }
        }
        out
    }

    fn kinds_matter(&self) -> bool {
        false
    }

    fn refuses_several(&self) -> bool {
        true
    }

    fn add(&self, _: &str, source: &str, new: &[Skeleton]) -> Option<Vec<(usize, String)>> {
        let tree = parse(source)?;
        let root = tree.root_node();
        let class = descendants(root, &["class_declaration"], 1).pop()?;
        let body = class.child_by_field_name("body")?;
        let (names, _) = imported(source);
        let (mut out, mut imports, mut written) = (Vec::new(), Vec::new(), String::new());
        let mut taken = Vec::new();
        for step in new {
            let word = match step.kind {
                StepKind::When => "When",
                StepKind::Then => "Then",
                StepKind::Given | StepKind::Any => "Given",
            };
            let whole = source.contains("import io.cucumber.java.en.*");
            if !names.contains(&word) && !whole && !imports.contains(&word) {
                imports.push(word);
            }
            let name = camel(&words(&step.expression), false);
            let name = if name.starts_with(|c: char| c.is_alphabetic()) {
                name
            } else {
                format!("step{name}")
            };
            let name = free_name(&name, source, &taken);
            taken.push(name.clone());
            let mut list: Vec<String> = Vec::new();
            for (n, kind) in step.parameters.iter().enumerate() {
                let kind = match kind.as_str() {
                    "int" => "int",
                    "float" => "double",
                    _ => "String",
                };
                list.push(format!("{kind} value{}", n + 1));
            }
            list.extend(
                step.table
                    .then(|| "io.cucumber.datatable.DataTable table".to_owned()),
            );
            list.extend(step.text.then(|| "String document".to_owned()));
            let said = step.expression.replace('\\', "\\\\").replace('"', "\\\"");
            // `{float}` gives a Float, and a number like 2.5 is a double here.
            let said = said.replace("{float}", "{double}");
            written += &format!(
                "\n    @{word}(\"{said}\")\n    public void {name}({}) {{\n        throw new io.cucumber.java.PendingException();\n    }}\n",
                list.join(", ")
            );
        }
        if !imports.is_empty() {
            let last = descendants(
                root,
                &["import_declaration", "package_declaration"],
                MAX_NODES,
            )
            .into_iter()
            .next_back();
            let lines: Vec<String> = (imports.iter())
                .map(|w| format!("import io.cucumber.java.en.{w};"))
                .collect();
            out.push(match last {
                Some(last) => (last.end_byte(), format!("\n{}", lines.join("\n"))),
                None => (0, format!("{}\n", lines.join("\n"))),
            });
        }
        // Before the line of the last brace.
        let end = body.end_byte().checked_sub(1)?;
        let line = source[..end].rfind('\n').map_or(0, |n| n + 1);
        let alone = source[line..end].trim().is_empty();
        out.push((if alone { line } else { end }, written));
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "package shop;\n\nimport io.cucumber.java.ParameterType;\nimport io.cucumber.java.en.Given;\nimport io.cucumber.java.de.Dann;\nimport org.junit.Test;\n\npublic class Steps {\n    @ParameterType(\"red|blue\")\n    public String colour(String c) { return c; }\n\n    @Given(\"I have {int} \\\"cup(s)\\\"\")\n    public void have(int n) {}\n\n    @Dann(\"^es kostet (\\\\d+)$\")\n    public void kostet(int n) {}\n\n    @Given(TEXT)\n    public void other() {}\n\n    @Test(\"no\")\n    public void test() {}\n}\n";

    #[test]
    fn steps_are_read() {
        assert!(CucumberJvm.likely(FILE));
        let steps = CucumberJvm.read("Steps.java", FILE);
        let said: Vec<String> = (steps.definitions.iter())
            .map(|d| format!("{:?} {:?} {:?}", d.kind, d.pattern, d.name.as_deref()))
            .collect();
        assert_eq!(
            said,
            [
                "Given Expression(\"I have {int} \\\"cup(s)\\\"\") Some(\"have\")",
                "Any Regex { source: \"^es kostet (\\\\d+)$\", dialect: Java, extent: Anywhere, ignore_case: false } Some(\"kostet\")",
                "Given Unread(\"TEXT\") Some(\"other\")",
            ]
        );
        assert_eq!(steps.parameters[0].name, "colour");
        let eight = "import io.cucumber.java8.En;\nclass S implements En {\n  S() {\n    Given(\"a {word}\", (String w) -> {});\n    assertThat(\"a\", () -> 1);\n  }\n}\n";
        let steps = CucumberJvm.read("S.java", eight);
        assert_eq!(steps.definitions.len(), 1);
        assert_eq!(
            steps.definitions[0].pattern,
            Pattern::Expression("a {word}".into())
        );
    }

    #[test]
    fn a_step_is_written() {
        let new = [Skeleton {
            kind: StepKind::When,
            expression: "I have {int} at {float} \\(now)".into(),
            parameters: vec!["int".into(), "float".into()],
            table: false,
            text: true,
        }];
        let edits = CucumberJvm.add("Steps.java", FILE, &new).unwrap();
        let mut text = FILE.to_owned();
        for (at, put) in edits.into_iter().rev() {
            text.insert_str(at, &put);
        }
        assert!(text.contains("import org.junit.Test;\nimport io.cucumber.java.en.When;\n"));
        assert!(text.ends_with("public void test() {}\n\n    @When(\"I have {int} at {double} \\\\(now)\")\n    public void iHaveAtNow(int value1, double value2, String document) {\n        throw new io.cucumber.java.PendingException();\n    }\n}\n"), "{text}");
        let read = CucumberJvm.read("Steps.java", &text);
        assert_eq!(read.definitions.len(), 4);
    }
}
