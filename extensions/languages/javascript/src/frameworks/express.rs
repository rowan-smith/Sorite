//! Express routes: `app.get("/orders/:id", handler)`, routers and
//! `route()` chains, read from syntax. Receivers are the variables a file
//! assigns from `express()`, `express.Router()` or `Router()`, and, as a
//! convention, variables named `app`, `router` or `…Router`. A router's
//! mount path from another file is not followed.

use std::collections::{HashMap, HashSet};

use ide_language_api::frameworks::{
    Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, FrameworkSpec,
    MAX_FACTS_PER_FILE, ProjectInput,
};
use tree_sitter::Node;

use super::syntax::{arguments, call, descendants, imports, parse, string_value, text};
use super::{fact, here, link_to};

pub const ID: &str = "sorite.javascript.express";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Express",
    versions: &["5"],
    kinds: &[FactKind::Endpoint],
    extensions: super::SCRIPTS,
    file_names: &[],
    project_files: super::PACKAGE_FILES,
    rules: &[],
};

const VERBS: &[(&str, &str)] = &[
    ("get", "GET"),
    ("post", "POST"),
    ("put", "PUT"),
    ("delete", "DELETE"),
    ("patch", "PATCH"),
    ("options", "OPTIONS"),
    ("head", "HEAD"),
    ("all", "ALL"),
    ("use", "USE"),
];

#[derive(Debug)]
pub struct Express;

impl FrameworkModule for Express {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        super::detect_dependency(project, &["express"])
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        // A file that never mentions Express has no routes of it.
        if !input.text.contains("express") && !input.text.contains("Router") {
            return;
        }
        let Some(tree) = parse(input.rel, input.text) else {
            return;
        };
        let src = input.text;
        let root = tree.root_node();
        let imported = imports(root, src);
        let receivers = receivers(root, src);
        for node in descendants(root, &["call_expression"], 100_000) {
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
            let Some((method, receiver)) = call(node, src) else {
                continue;
            };
            let Some((_, verb)) = VERBS.iter().find(|(m, _)| *m == method) else {
                continue;
            };
            let Some(receiver) = receiver else {
                continue;
            };
            // `router.route("/x").get(h)`: the path is the route's.
            let (path, handlers) = match call(receiver, src) {
                Some((m, Some(base))) if m == "route" && is_receiver(base, &receivers, src) => {
                    let Some(path) = arguments(receiver)
                        .first()
                        .and_then(|a| string_value(*a, src))
                    else {
                        continue;
                    };
                    (path, arguments(node))
                }
                _ => {
                    if !is_receiver(receiver, &receivers, src) {
                        continue;
                    }
                    let args = arguments(node);
                    let Some(path) = args.first().and_then(|a| string_value(*a, src)) else {
                        continue; // `app.use(middleware)` without a path
                    };
                    (path, args[1..].to_vec())
                }
            };
            let Some(handler) = handlers.last().copied() else {
                continue;
            };
            let (detail, link) = describe(handler, input.rel, &imported, src);
            let detail = match (*verb, handlers.len()) {
                ("USE", _) => format!("mounts {detail}"),
                (_, n) if n > 1 => format!("{detail}, after {} middleware", n - 1),
                _ => detail,
            };
            out.push(fact(
                ID,
                FactKind::Endpoint,
                format!("{verb} {path}"),
                detail,
                node,
                src,
                link,
            ));
        }
    }
}

/// Variables assigned from `express()`, `express.Router()` or `Router()`.
fn receivers(root: Node<'_>, src: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for declarator in descendants(root, &["variable_declarator"], 10_000) {
        let (Some(name), Some(value)) = (
            declarator.child_by_field_name("name"),
            declarator.child_by_field_name("value"),
        ) else {
            continue;
        };
        if let Some((f, _)) = call(value, src)
            && (f == "express" || f == "Router")
        {
            out.insert(text(name, src).to_owned());
        }
    }
    out
}

fn is_receiver(node: Node<'_>, receivers: &HashSet<String>, src: &str) -> bool {
    if node.kind() != "identifier" {
        return false;
    }
    let name = text(node, src);
    receivers.contains(name) || name == "app" || name == "router" || name.ends_with("Router")
}

fn describe(
    handler: Node<'_>,
    rel: &str,
    imported: &HashMap<String, String>,
    src: &str,
) -> (String, Option<FactLink>) {
    match handler.kind() {
        "arrow_function" | "function_expression" | "function" => {
            ("inline handler".into(), Some(here(handler, "handler", src)))
        }
        "identifier" => {
            let name = text(handler, src).to_owned();
            let link = link_to(&name, rel, imported);
            (name, Some(link))
        }
        "member_expression" => {
            let name = handler
                .child_by_field_name("property")
                .map(|p| text(p, src).to_owned())
                .unwrap_or_default();
            (
                text(handler, src).to_owned(),
                Some(FactLink::Member { owner: None, name }),
            )
        }
        _ => ("handler not recognised".into(), None),
    }
}
