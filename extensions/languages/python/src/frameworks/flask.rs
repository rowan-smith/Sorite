//! Flask: routes declared with `@app.route` or the verb shortcuts
//! (`@bp.get`) on applications (`Flask(__name__)`) and blueprints (with
//! their `url_prefix`), blueprint registrations, configuration keys and
//! the `flask run` entry point, read from syntax. A blueprint's prefix
//! given only at `register_blueprint` in another file is listed there as
//! a mount, not joined to its routes.

use std::collections::HashMap;

use ide_language_api::frameworks::{
    Detected, FactKind, FileInput, FrameworkFact, FrameworkFinding, FrameworkModule, FrameworkRun,
    FrameworkSpec, MAX_FACTS_PER_FILE, ProjectInput,
};
use tree_sitter::Node;

use super::syntax::{
    call, decorated_functions, descendants, join_route, keyword, last_part, parse, positional,
    string_value, strings, text,
};
use super::{fact, here, receivers};

pub const ID: &str = "sorite.python.flask";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Flask",
    versions: &["3"],
    kinds: &[
        FactKind::Endpoint,
        FactKind::ConfigBinding,
        FactKind::LaunchProfile,
    ],
    extensions: &["py"],
    file_names: &[],
    project_files: super::BUILD_FILES,
    rules: &["flask/duplicate-route"],
};

const VERBS: &[&str] = &["get", "post", "put", "delete", "patch"];

#[derive(Debug)]
pub struct Flask;

impl FrameworkModule for Flask {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        super::detect_requirement(project, &["flask"])
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        if !input.text.contains("flask") && !input.text.contains("Flask") {
            return;
        }
        let Some(tree) = parse(input.text) else {
            return;
        };
        let src = input.text;
        let root = tree.root_node();
        // Receivers and their prefixes.
        let mut prefixes: HashMap<String, String> = HashMap::new();
        for (name, args, at) in receivers(root, src, &["Flask", "Blueprint"]) {
            let prefix = keyword(args, "url_prefix", src)
                .and_then(|p| string_value(p, src))
                .unwrap_or_default();
            if call(at, src).is_some_and(|(f, _)| last_part(&f) == "Flask") {
                out.push(fact(
                    ID,
                    FactKind::LaunchProfile,
                    format!("flask --app {} run", super::module_of(input.rel)),
                    format!("development server for {name}"),
                    at,
                    src,
                    Some(here(at, &name, src)),
                ));
            }
            prefixes.insert(name, prefix);
        }
        for (decorators, function) in decorated_functions(root) {
            let Some(name_node) = function.child_by_field_name("name") else {
                continue;
            };
            let handler = text(name_node, src).to_owned();
            for decorator in decorators {
                if out.len() >= MAX_FACTS_PER_FILE {
                    return;
                }
                let Some((callee, args)) = call(decorator, src) else {
                    continue;
                };
                let Some((receiver, method)) = callee.rsplit_once('.') else {
                    continue;
                };
                let known = prefixes.contains_key(receiver)
                    || matches!(receiver, "app" | "bp" | "blueprint")
                    || receiver.ends_with("_bp");
                if !known {
                    continue;
                }
                let methods = match method {
                    "route" => {
                        let listed = keyword(args, "methods", src)
                            .map(|m| strings(m, src))
                            .unwrap_or_default();
                        if listed.is_empty() {
                            vec!["GET".to_owned()]
                        } else {
                            listed.iter().map(|m| m.to_ascii_uppercase()).collect()
                        }
                    }
                    m if VERBS.contains(&m) => vec![m.to_ascii_uppercase()],
                    _ => continue,
                };
                let Some(path) = positional(args).first().and_then(|p| string_value(*p, src))
                else {
                    continue;
                };
                let prefix = prefixes.get(receiver).cloned().unwrap_or_default();
                let route = join_route(&prefix, &path);
                out.push(fact(
                    ID,
                    FactKind::Endpoint,
                    format!("{} {route}", methods.join(", ")),
                    format!("view {handler} on {receiver}"),
                    decorator,
                    src,
                    Some(here(name_node, &handler, src)),
                ));
                if let Some(last) = out.last_mut() {
                    last.group = Some({
                        // A rule for another host or subdomain is
                        // another route.
                        let mut scope = receiver.to_owned();
                        for key in ["subdomain", "host"] {
                            if let Some(v) = keyword(args, key, src) {
                                scope.push_str(&format!(" {key}={}", text(v, src)));
                            }
                        }
                        super::syntax::group(input.rel, function, src, &scope)
                    });
                }
            }
        }
        mounts_and_config(root, src, out);
        out.truncate(MAX_FACTS_PER_FILE);
    }

    fn run(&self, _rel: &str, fact: &FrameworkFact) -> Option<FrameworkRun> {
        let app = fact
            .name
            .strip_prefix("flask --app ")?
            .strip_suffix(" run")?;
        Some(super::module_run(
            &fact.name,
            "flask",
            &["--app", app, "run"],
            None,
        ))
    }

    fn inspect(&self, facts: &[FrameworkFact]) -> Vec<FrameworkFinding> {
        super::duplicate_routes(
            facts,
            ID,
            "flask/duplicate-route",
            "Flask dispatches to the first registered rule",
        )
    }
}

fn mounts_and_config(root: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    for node in descendants(root, &["call", "assignment"], 100_000) {
        if out.len() >= MAX_FACTS_PER_FILE {
            return;
        }
        if node.kind() == "assignment" {
            // `app.config["SECRET_KEY"] = …`
            if let Some(left) = node.child_by_field_name("left")
                && left.kind() == "subscript"
                && left
                    .child_by_field_name("value")
                    .is_some_and(|v| text(v, src).ends_with(".config"))
                && let Some(key) = left
                    .child_by_field_name("subscript")
                    .and_then(|k| string_value(k, src))
            {
                out.push(fact(
                    ID,
                    FactKind::ConfigBinding,
                    key,
                    "set in code".into(),
                    node,
                    src,
                    None,
                ));
            }
            continue;
        }
        let Some((function, args)) = call(node, src) else {
            continue;
        };
        if function.ends_with(".register_blueprint") {
            let blueprint = positional(args)
                .first()
                .map(|b| text(*b, src).to_owned())
                .unwrap_or_default();
            let prefix = keyword(args, "url_prefix", src)
                .and_then(|p| string_value(p, src))
                .unwrap_or_else(|| "/".into());
            out.push(fact(
                ID,
                FactKind::Endpoint,
                prefix,
                format!("mounts blueprint {blueprint}"),
                node,
                src,
                None,
            ));
        } else if [
            ".config.from_object",
            ".config.from_pyfile",
            ".config.from_prefixed_env",
        ]
        .iter()
        .any(|s| function.ends_with(s))
        {
            let method = last_part(&function).to_owned();
            let argument = positional(args)
                .first()
                .map(|a| string_value(*a, src).unwrap_or_else(|| text(*a, src).to_owned()))
                .unwrap_or_else(|| "FLASK_".into());
            out.push(fact(
                ID,
                FactKind::ConfigBinding,
                format!("config.{method}"),
                argument,
                node,
                src,
                None,
            ));
        }
    }
}
