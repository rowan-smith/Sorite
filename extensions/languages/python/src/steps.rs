//! Step definitions of behave and pytest-bdd (P4E-060): functions with
//! `@given`, `@when`, `@then` or `@step`.

use ide_language_api::steps::{
    Definition, Dialect, Extent, Parameter, Pattern, Skeleton, StepKind, StepReader, Steps,
    free_name, unescaped, words,
};
use tree_sitter::Node;

use crate::frameworks::syntax::{
    call, decorated_functions, descendants, keyword, last_part, parse, positional, string_value,
    text,
};

const MAX_NODES: usize = 20_000;

#[derive(Debug)]
pub struct Behave;

fn kind_of(name: &str) -> Option<StepKind> {
    match name {
        "given" | "Given" => Some(StepKind::Given),
        "when" | "When" => Some(StepKind::When),
        "then" | "Then" => Some(StepKind::Then),
        "step" | "Step" => Some(StepKind::Any),
        _ => None,
    }
}

fn string(node: Node<'_>, source: &str) -> Option<String> {
    let said = string_value(node, source)?;
    let prefix = text(node, source).split(['"', '\'']).next()?;
    let raw = prefix.contains(['r', 'R']);
    Some(if raw {
        said
    } else {
        unescaped(&said, Dialect::Python)
    })
}

fn regex(source: String, extent: Extent) -> Pattern {
    Pattern::Regex {
        source,
        dialect: Dialect::Python,
        extent,
        ignore_case: false,
    }
}

/// pytest-bdd: a text is these very words, and a parser says it if not.
fn of_pytest(node: Node<'_>, source: &str) -> Option<Pattern> {
    if let Some(said) = string(node, source) {
        return Some(Pattern::Words(said));
    }
    let (name, list) = call(node, source)?;
    let said = string(*positional(list).first()?, source)?;
    match last_part(&name) {
        "parse" | "cfparse" => Some(Pattern::Parse {
            source: said,
            ignore_case: true,
        }),
        "re" => Some(regex(said, Extent::Whole)),
        "string" => Some(Pattern::Words(said)),
        _ => None,
    }
}

/// behave: what `use_step_matcher` said last counts.
fn of_behave(node: Node<'_>, source: &str, matcher: &str) -> Option<Pattern> {
    by_matcher(string(node, source)?, matcher)
}

fn by_matcher(said: String, matcher: &str) -> Option<Pattern> {
    match matcher {
        "parse" | "cfparse" => Some(Pattern::Parse {
            source: said,
            ignore_case: false,
        }),
        "re" => Some(regex(said, Extent::Whole)),
        "re0" => Some(regex(said, Extent::Start)),
        "cucumber_expressions" => Some(Pattern::Expression(said)),
        _ => None,
    }
}

impl StepReader for Behave {
    fn extensions(&self) -> &'static [&'static str] {
        &["py"]
    }

    fn likely(&self, text: &str) -> bool {
        text.contains("behave") || text.contains("pytest_bdd")
    }

    fn read(&self, rel: &str, source: &str) -> Steps {
        let mut out = Steps::default();
        let Some(tree) = parse(source) else {
            return out;
        };
        let root = tree.root_node();
        let pytest = source.contains("pytest_bdd");
        let mut matchers: Vec<(usize, String)> = Vec::new();
        for node in descendants(root, &["call"], MAX_NODES) {
            let Some((name, list)) = call(node, source) else {
                continue;
            };
            match last_part(&name) {
                "use_step_matcher_for_cucumber_expressions" => {
                    matchers.push((node.start_byte(), "cucumber_expressions".to_owned()));
                }
                "use_step_matcher" | "step_matcher" | "use_default_step_matcher" => {
                    let said = positional(list).first().and_then(|n| string(*n, source));
                    matchers.push((node.start_byte(), said.unwrap_or_default()));
                }
                // `define_parameter_type(ParameterType(name="colour", …))`.
                "ParameterType" | "define_parameter_type_with" => {
                    let all = positional(list);
                    let of = |n: usize, name| {
                        all.get(n).copied().or_else(|| keyword(list, name, source))
                    };
                    let (Some(at), regexp) = (of(0, "name"), of(1, "regexp")) else {
                        continue;
                    };
                    let Some(name) = string(at, source) else {
                        continue;
                    };
                    out.parameters.push(Parameter {
                        name,
                        expressions: regexp.and_then(|n| string(n, source)).map(|r| vec![r]),
                        dialect: Dialect::Python,
                        at: at.byte_range(),
                    });
                }
                // `register_type(Number=parse_number)`.
                "register_type" => {
                    let mut cursor = list.walk();
                    for named in list.named_children(&mut cursor) {
                        let name = named.child_by_field_name("name");
                        out.parameters.extend(name.map(|n| Parameter {
                            name: text(n, source).to_owned(),
                            expressions: None,
                            dialect: Dialect::Python,
                            at: n.byte_range(),
                        }));
                    }
                }
                _ => {}
            }
        }
        if !pytest && rel.rsplit(['/', '\\']).next() == Some("environment.py") {
            out.matcher = matchers.last().map(|(_, m)| m.clone());
        }
        for (decorators, function) in decorated_functions(root) {
            let name = function.child_by_field_name("name");
            let name = name.map(|n| text(n, source).to_owned());
            for decorator in decorators {
                let Some((word, list)) = call(decorator, source) else {
                    continue;
                };
                let Some(kind) = kind_of(last_part(&word)) else {
                    continue;
                };
                let first = positional(list).first().copied();
                let first = first.or_else(|| keyword(list, "name", source));
                let Some(said) = first else { continue };
                let before = matchers
                    .iter()
                    .rfind(|(at, _)| *at < decorator.start_byte());
                let matcher = before.map_or("parse", |(_, m)| m);
                let pattern = if pytest {
                    of_pytest(said, source)
                } else {
                    of_behave(said, source, matcher)
                };
                out.definitions.push(Definition {
                    kind,
                    pattern: pattern
                        .unwrap_or_else(|| Pattern::Unread(text(said, source).to_owned())),
                    at: said.byte_range(),
                    name: name.clone(),
                    scoped: false,
                    usual: !pytest && before.is_none(),
                });
            }
        }
        out
    }

    fn as_set(&self, pattern: &Pattern, matcher: &str) -> Pattern {
        match pattern {
            Pattern::Parse { source, .. } => by_matcher(source.clone(), matcher)
                .unwrap_or_else(|| Pattern::Unread(source.clone())),
            other => other.clone(),
        }
    }

    fn kinds_matter(&self) -> bool {
        true
    }

    fn refuses_several(&self) -> bool {
        false
    }

    fn add(&self, _: &str, source: &str, new: &[Skeleton]) -> Option<Vec<(usize, String)>> {
        let pytest = source.contains("pytest_bdd");
        // Where the names come from.
        let tree = parse(source)?;
        let from = descendants(tree.root_node(), &["import_from_statement"], MAX_NODES);
        let import = from.into_iter().find(|n| {
            let module = n.child_by_field_name("module_name");
            module.is_some_and(|m| matches!(text(m, source), "behave" | "pytest_bdd"))
        })?;
        let mut cursor = import.walk();
        let names: Vec<Node<'_>> = import.children_by_field_name("name", &mut cursor).collect();
        let known: Vec<&str> = names.iter().map(|n| text(*n, source)).collect();
        let all = text(import, source).trim_end().ends_with('*');
        let (mut missing, mut taken): (Vec<&str>, Vec<String>) = (Vec::new(), Vec::new());
        let mut need = |word: &'static str| {
            if !all && !known.contains(&word) && !missing.contains(&word) {
                missing.push(word);
            }
        };
        let mut written = String::new();
        for step in new {
            let word = match step.kind {
                StepKind::When => "when",
                StepKind::Then => "then",
                StepKind::Given | StepKind::Any => "given",
            };
            need(word);
            let (said, values) = parse_of(&step.expression);
            let pattern = format!("\"{}\"", said.replace('\\', "\\\\").replace('"', "\\\""));
            let pattern = if pytest && !values.is_empty() {
                need("parsers");
                format!("parsers.parse({pattern})")
            } else if pytest {
                let plain = said.replace("{{", "{").replace("}}", "}");
                format!("\"{}\"", plain.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                pattern
            };
            let name = words(&step.expression).join("_").to_lowercase();
            let name = free_name(&format!("step_{name}"), source, &taken);
            taken.push(name.clone());
            let mut list = values;
            if pytest {
                list.extend(step.table.then(|| "datatable".to_owned()));
                list.extend(step.text.then(|| "docstring".to_owned()));
            } else {
                list.insert(0, "context".to_owned());
            }
            written += &format!(
                "\n\n@{word}({pattern})\ndef {name}({}):\n    raise NotImplementedError\n",
                list.join(", ")
            );
        }
        let mut out = Vec::new();
        if !missing.is_empty() {
            out.push((
                names.last()?.end_byte(),
                format!(", {}", missing.join(", ")),
            ));
        }
        if !source.ends_with('\n') {
            written.insert(0, '\n');
        }
        out.push((source.len(), written));
        Some(out)
    }
}

/// A Cucumber expression as one of `parse`, and the names of its values.
fn parse_of(expression: &str) -> (String, Vec<String>) {
    let (mut out, mut names) = (String::new(), Vec::new());
    let mut rest = expression;
    while let Some(c) = rest.chars().next() {
        let value = [
            ("{int}", "number", ":d}"),
            ("{float}", "number", ":g}"),
            ("{string}", "text", "}"),
        ]
        .into_iter()
        .find(|(kind, ..)| rest.starts_with(kind));
        if let Some((kind, name, end)) = value {
            let name = free_name(name, "", &names);
            let quote = if kind == "{string}" { "\"" } else { "" };
            out += &format!("{quote}{{{name}{end}{quote}");
            names.push(name);
            rest = &rest[kind.len()..];
            continue;
        }
        rest = &rest[c.len_utf8()..];
        let c = if c == '\\' {
            let next = rest.chars().next().unwrap_or(c);
            rest = rest.get(next.len_utf8()..).unwrap_or("");
            next
        } else {
            c
        };
        match c {
            '{' | '}' => out.extend([c, c]),
            c => out.push(c),
        }
    }
    (out, names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_environment_py_settles_is_said_for_other_files() {
        let text = "from behave import use_step_matcher\n\nuse_step_matcher('re')\ndefine_parameter_type(ParameterType(name='colour', regexp='red|blue', type=str))\n";
        let read = Behave.read("features/environment.py", text);
        assert_eq!(read.matcher.as_deref(), Some("re"));
        assert_eq!(read.parameters[0].name, "colour");
        let said = Some(vec!["red|blue".to_owned()]);
        assert_eq!(read.parameters[0].expressions, said);
        assert_eq!(Behave.read("features/steps/a.py", text).matcher, None);

        let steps = "from behave import given\n@given('a (.*)')\ndef a(c): pass\n";
        let definition = Behave.read("a.py", steps).definitions.remove(0);
        assert!(definition.usual);
        let set = Behave.as_set(&definition.pattern, "re");
        assert_eq!(set, regex("a (.*)".to_owned(), Extent::Whole));
        let own = format!("{text}{steps}");
        assert!(!Behave.read("a.py", &own).definitions[0].usual);
    }

    const BEHAVE: &str = "from behave import given, use_step_matcher, register_type\nimport behave\n\nregister_type(Number=number)\n\n@given(\"I have {n:d} cups\")\ndef have(context, n):\n    pass\n\nuse_step_matcher(\"re\")\n\n@behave.when(r\"I buy (\\d+)\")\n@behave.step(NAME)\ndef buy(context, n):\n    pass\n";

    fn said(source: &str) -> Vec<String> {
        let steps = Behave.read("steps.py", source);
        let all = steps.definitions.iter();
        all.map(|d| format!("{:?} {:?} {:?}", d.kind, d.pattern, d.name.as_deref()))
            .collect()
    }

    #[test]
    fn steps_of_behave_are_read() {
        assert_eq!(
            said(BEHAVE),
            [
                "Given Parse { source: \"I have {n:d} cups\", ignore_case: false } Some(\"have\")",
                "When Regex { source: \"I buy (\\\\d+)\", dialect: Python, extent: Whole, ignore_case: false } Some(\"buy\")",
                "Any Unread(\"NAME\") Some(\"buy\")",
            ]
        );
        assert_eq!(Behave.read("a.py", BEHAVE).parameters[0].name, "Number");
    }

    #[test]
    fn steps_of_pytest_are_read() {
        let source = "from pytest_bdd import given, parsers, when\n\n@given(\"a {cup}\", target_fixture=\"cup\")\ndef cup():\n    return 1\n\n@when(parsers.parse(\"I buy {n:d}\"))\ndef buy(n):\n    pass\n\n@when(parsers.re(r\"x(?P<n>\\d)\"))\ndef x(n):\n    pass\n";
        assert_eq!(
            said(source),
            [
                "Given Words(\"a {cup}\") Some(\"cup\")",
                "When Parse { source: \"I buy {n:d}\", ignore_case: true } Some(\"buy\")",
                "When Regex { source: \"x(?P<n>\\\\d)\", dialect: Python, extent: Whole, ignore_case: false } Some(\"x\")",
            ]
        );
    }

    fn with(source: &str, step: &Skeleton) -> String {
        let mut text = source.to_owned();
        let edits = Behave
            .add("a.py", source, std::slice::from_ref(step))
            .unwrap();
        for (at, put) in edits.into_iter().rev() {
            text.insert_str(at, &put);
        }
        text
    }

    #[test]
    fn a_step_is_written() {
        let mut step = Skeleton {
            kind: StepKind::Then,
            expression: "I say {string} {int} times \\(or {int})".into(),
            parameters: vec!["string".into(), "int".into(), "int".into()],
            table: true,
            text: false,
        };
        let text = with(BEHAVE, &step);
        assert!(
            text.starts_with("from behave import given, use_step_matcher, register_type, then\n")
        );
        assert!(text.ends_with("\n\n@then(\"I say \\\"{text}\\\" {number:d} times (or {number2:d})\")\ndef step_i_say_times_or(context, text, number, number2):\n    raise NotImplementedError\n"), "{text}");
        let pytest = "from pytest_bdd import given\n";
        let text = with(pytest, &step);
        assert!(
            text.starts_with("from pytest_bdd import given, then, parsers\n"),
            "{text}"
        );
        assert!(text.contains("@then(parsers.parse(\"I say"), "{text}");
        assert!(
            text.contains("(text, number, number2, datatable):"),
            "{text}"
        );
        step.expression = "plain".into();
        assert!(with(pytest, &step).contains("@then(\"plain\")\ndef step_plain("));
        assert!(Behave.add("a.py", "x = 1\n", &[step]).is_none());
    }
}
