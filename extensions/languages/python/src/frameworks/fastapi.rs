//! FastAPI: path operations declared with `@app.get` and the other verbs
//! on applications (`FastAPI()`) and routers (`APIRouter(prefix=…)`),
//! router inclusions, dependencies (`Depends`, `Security`) as injection
//! points, Pydantic settings classes and the `fastapi dev` entry point,
//! read from syntax. A router's prefix given only at `include_router` in
//! another file is listed there as a mount, not joined to its routes.

use std::collections::HashMap;

use ide_language_api::frameworks::{
    Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkFinding, FrameworkModule,
    FrameworkRun, FrameworkSpec, MAX_FACTS_PER_FILE, ProjectInput,
};
use ide_language_api::injection::{Asked, InjectionRules, Wiring};
use tree_sitter::Node;

use super::syntax::{
    bases, call, class_assignments, decorated_functions, descendants, keyword, last_part, parse,
    positional, string_value, text,
};
use super::{fact, here, receivers};

pub const ID: &str = "sorite.python.fastapi";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "FastAPI",
    versions: &["0.168"],
    kinds: &[
        FactKind::Endpoint,
        FactKind::Injection,
        FactKind::ConfigBinding,
        FactKind::LaunchProfile,
    ],
    extensions: &["py"],
    file_names: &[],
    project_files: super::BUILD_FILES,
    rules: &["fastapi/duplicate-route"],
};

const VERBS: &[&str] = &[
    "get", "post", "put", "delete", "patch", "options", "head", "trace",
];

#[derive(Debug)]
pub struct FastApi;

impl FrameworkModule for FastApi {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        super::detect_requirement(project, &["fastapi"])
    }

    fn injection(&self) -> Option<&'static InjectionRules> {
        Some(&RULES)
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        if !input.text.contains("fastapi") && !input.text.contains("pydantic") {
            return;
        }
        let Some(tree) = parse(input.text) else {
            return;
        };
        let src = input.text;
        let root = tree.root_node();
        let mut prefixes: HashMap<String, String> = HashMap::new();
        for (name, args, at) in receivers(root, src, &["FastAPI", "APIRouter"]) {
            let prefix = keyword(args, "prefix", src)
                .and_then(|p| string_value(p, src))
                .unwrap_or_default();
            if call(at, src).is_some_and(|(f, _)| last_part(&f) == "FastAPI") {
                out.push(fact(
                    ID,
                    FactKind::LaunchProfile,
                    format!("fastapi dev {}", input.rel),
                    format!("development server for {name}"),
                    at,
                    src,
                    Some(here(at, &name, src)),
                ));
            }
            prefixes.insert(name, prefix);
        }
        let mut done = std::collections::HashSet::new();
        for (decorators, function) in decorated_functions(root) {
            let Some(name_node) = function.child_by_field_name("name") else {
                continue;
            };
            let handler = text(name_node, src).to_owned();
            let mut routed = false;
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
                    || matches!(receiver, "app" | "router")
                    || receiver.ends_with("_router");
                let verb = match method {
                    m if VERBS.contains(&m) => m.to_ascii_uppercase(),
                    "websocket" => "WEBSOCKET".to_owned(),
                    _ => continue,
                };
                if !known {
                    continue;
                }
                let Some(path) = positional(args)
                    .first()
                    .and_then(|p| string_value(*p, src))
                    .or_else(|| keyword(args, "path", src).and_then(|p| string_value(p, src)))
                else {
                    continue;
                };
                // FastAPI concatenates the router's prefix and the path
                // (`/orders` + `/` is `/orders/`).
                let mut route = format!(
                    "{}{path}",
                    prefixes
                        .get(receiver)
                        .map(String::as_str)
                        .unwrap_or_default()
                );
                if route.is_empty() {
                    route.push('/');
                }
                let model = keyword(args, "response_model", src)
                    .map(|m| format!(", response model {}", text(m, src)))
                    .unwrap_or_default();
                out.push(fact(
                    ID,
                    FactKind::Endpoint,
                    format!("{verb} {route}"),
                    format!("handler {handler}{model}"),
                    decorator,
                    src,
                    Some(here(name_node, &handler, src)),
                ));
                if let Some(last) = out.last_mut() {
                    last.group = Some(super::syntax::group(input.rel, function, src, receiver));
                }
                routed = true;
            }
            if routed {
                dependencies(function, &handler, src, out);
                done.insert(function.id());
            }
        }
        // What a dependency depends on.
        for function in descendants(root, &["function_definition"], 10_000) {
            let name = function.child_by_field_name("name");
            if let Some(name) = name.filter(|_| !done.contains(&function.id())) {
                dependencies(function, text(name, src), src, out);
            }
        }
        mounts(root, src, out);
        settings(root, src, out);
        out.truncate(MAX_FACTS_PER_FILE);
    }

    fn run(&self, _rel: &str, fact: &FrameworkFact) -> Option<FrameworkRun> {
        let file = fact.name.strip_prefix("fastapi dev ")?;
        Some(super::module_run(
            &fact.name,
            "fastapi",
            &["dev", file],
            None,
        ))
    }

    fn inspect(&self, facts: &[FrameworkFact]) -> Vec<FrameworkFinding> {
        super::duplicate_routes(
            facts,
            ID,
            "fastapi/duplicate-route",
            "FastAPI answers with the first one registered",
        )
    }
}

/// How FastAPI matches: what is depended on is the function itself.
static RULES: InjectionRules = InjectionRules {
    id: "fastapi",
    last_wins: false,
    answers_itself: true,
    holding_shorter_fails: false,
    cycles_fail: false,
    absence_fails: false,
    own: &[],
};

/// `Depends(get_db)` and `Security(user)` in a path operation's
/// parameters (also inside `Annotated[…]`).
fn dependencies(function: Node<'_>, handler: &str, src: &str, out: &mut Vec<FrameworkFact>) {
    let Some(parameters) = function.child_by_field_name("parameters") else {
        return;
    };
    for node in descendants(parameters, &["call"], 256) {
        let Some((callee, args)) = call(node, src) else {
            continue;
        };
        let kind = last_part(&callee);
        if kind != "Depends" && kind != "Security" {
            continue;
        }
        let Some(dependency) = positional(args).first().map(|d| text(*d, src).to_owned()) else {
            continue;
        };
        let service = last_part(&dependency).to_owned();
        let mut found = fact(
            ID,
            FactKind::Injection,
            dependency.clone(),
            format!("{kind} in {handler}"),
            node,
            src,
            Some(FactLink::Symbol {
                name: service.clone(),
            }),
        );
        found.wiring = Some(Box::new(Wiring::Asks(Asked {
            consumer: handler.to_owned(),
            service,
            ..Asked::default()
        })));
        out.push(found);
    }
}

fn mounts(root: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    for node in descendants(root, &["call"], 100_000) {
        let Some((function, args)) = call(node, src) else {
            continue;
        };
        if !function.ends_with(".include_router") {
            continue;
        }
        let router = positional(args)
            .first()
            .map(|r| text(*r, src).to_owned())
            .unwrap_or_default();
        let prefix = keyword(args, "prefix", src)
            .and_then(|p| string_value(p, src))
            .unwrap_or_else(|| "/".into());
        out.push(fact(
            ID,
            FactKind::Endpoint,
            prefix,
            format!("mounts router {router}"),
            node,
            src,
            None,
        ));
    }
}

/// `class Settings(BaseSettings)`: each field is read from the
/// environment variable of its name (with the class's `env_prefix`).
fn settings(root: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    for class in descendants(root, &["class_definition"], 10_000) {
        if !bases(class, src)
            .iter()
            .any(|b| last_part(b) == "BaseSettings")
        {
            continue;
        }
        let Some(name) = class.child_by_field_name("name").map(|n| text(n, src)) else {
            continue;
        };
        let assignments = class_assignments(class, src);
        let prefix = assignments
            .iter()
            .find(|(n, _, _, _)| n == "model_config")
            .and_then(|(_, _, v, _)| v.and_then(|v| call(v, src)))
            .and_then(|(_, args)| keyword(args, "env_prefix", src))
            .and_then(|p| string_value(p, src))
            .unwrap_or_default();
        for (field, annotation, _, at) in &assignments {
            if field == "model_config" || annotation.is_none() {
                continue;
            }
            out.push(fact(
                ID,
                FactKind::ConfigBinding,
                format!("{prefix}{}", field.to_ascii_uppercase()),
                format!("{name}.{field} from the environment"),
                *at,
                src,
                None,
            ));
        }
    }
}
