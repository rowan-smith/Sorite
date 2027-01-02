//! React: function components (a capitalised function or constant whose
//! body returns JSX, also wrapped in `memo` or `forwardRef`) and React
//! Router routes (`<Route path element>` elements and route objects).
//! Props navigation itself is the TypeScript server's (go to the props
//! type from the component).

use std::collections::HashMap;

use ide_language_api::frameworks::{
    Detected, FactKind, FileInput, FrameworkFact, FrameworkModule, FrameworkSpec,
    MAX_FACTS_PER_FILE, ProjectInput,
};
use tree_sitter::Node;

use super::syntax::{
    arguments, call, contains, descendants, imports, join_route, pair, parse, route_objects,
    string_value, text,
};
use super::{fact, here, link_to, pascal_case};

pub const ID: &str = "sorite.javascript.react";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "React",
    versions: &["19"],
    kinds: &[FactKind::Component, FactKind::Endpoint],
    extensions: &["jsx", "tsx", "js"],
    file_names: &[],
    project_files: super::PACKAGE_FILES,
    rules: &[],
};

pub(super) const JSX: &[&str] = &["jsx_element", "jsx_self_closing_element", "jsx_fragment"];

#[derive(Debug)]
pub struct React;

impl FrameworkModule for React {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn components(&self) -> Option<&dyn ide_language_api::components::ComponentReader> {
        Some(&super::react_components::Reader)
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        super::detect_dependency(project, &["react"])
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        let Some(tree) = parse(input.rel, input.text) else {
            return;
        };
        let src = input.text;
        let root = tree.root_node();
        if !contains(root, JSX) {
            return;
        }
        let imported = imports(root, src);
        components(root, src, out);
        jsx_routes(root, input.rel, &imported, src, out);
        for (path, object) in route_objects(root, src, 10_000) {
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
            let (target, lazy) = route_target(object, src);
            let (detail, link) = match (target, lazy) {
                (Some(name), _) => (
                    format!("React Router route to {name}"),
                    Some(link_to(&name, input.rel, &imported)),
                ),
                (None, Some(spec)) => (
                    format!("React Router route, lazy {spec}"),
                    super::module_link(input.rel, &spec),
                ),
                (None, None) => continue,
            };
            out.push(fact(
                ID,
                FactKind::Endpoint,
                path,
                detail,
                object,
                src,
                link,
            ));
        }
    }
}

/// What a route object shows: a component's name, or a module that is
/// loaded later.
pub(super) fn route_target(object: Node<'_>, src: &str) -> (Option<String>, Option<String>) {
    let target = pair(object, "element", src)
        .and_then(|e| jsx_name(e, src))
        .or_else(|| {
            pair(object, "Component", src)
                .filter(|c| c.kind() == "identifier")
                .map(|c| text(c, src).to_owned())
        });
    let lazy = pair(object, "lazy", src).and_then(|l| super::syntax::dynamic_import(l, src));
    (target, lazy)
}

fn components(root: Node<'_>, src: &str, out: &mut Vec<FrameworkFact>) {
    for node in descendants(
        root,
        &["function_declaration", "variable_declarator"],
        10_000,
    ) {
        if out.len() >= MAX_FACTS_PER_FILE {
            return;
        }
        let Some(name_node) = node.child_by_field_name("name") else {
            continue;
        };
        let name = text(name_node, src);
        if !pascal_case(name) {
            continue;
        }
        let function = if node.kind() == "function_declaration" {
            Some(node)
        } else {
            node.child_by_field_name("value")
                .and_then(|v| unwrap_function(v, src))
        };
        let Some(function) = function else {
            continue;
        };
        let Some(body) = function.child_by_field_name("body") else {
            continue;
        };
        if !contains(body, JSX) {
            continue;
        }
        let props = function
            .child_by_field_name("parameters")
            .or_else(|| function.child_by_field_name("parameter"))
            .and_then(|p| descendants(p, &["type_annotation"], 1).into_iter().next())
            .map(|t| text(t, src).trim_start_matches(':').trim().to_owned());
        let detail = match props {
            Some(p) => format!("function component, props {p}"),
            None => "function component".into(),
        };
        out.push(fact(
            ID,
            FactKind::Component,
            name.to_owned(),
            detail,
            name_node,
            src,
            Some(here(name_node, name, src)),
        ));
    }
}

/// The function a constant holds: an arrow or function expression, or
/// the first argument of `memo(…)` / `forwardRef(…)`.
fn unwrap_function<'t>(value: Node<'t>, src: &str) -> Option<Node<'t>> {
    match value.kind() {
        "arrow_function" | "function_expression" | "function" => Some(value),
        "call_expression" => {
            let (name, _) = call(value, src)?;
            if name == "memo" || name == "forwardRef" {
                arguments(value)
                    .first()
                    .and_then(|a| unwrap_function(*a, src))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The element name of `<Orders />` or `<Orders>…</Orders>` (inside a
/// `{…}` expression too).
fn jsx_name(node: Node<'_>, src: &str) -> Option<String> {
    let element = descendants(
        node,
        &["jsx_self_closing_element", "jsx_opening_element"],
        1,
    )
    .into_iter()
    .next()?;
    let name = element.child_by_field_name("name")?;
    Some(text(name, src).to_owned())
}

/// The `<Route path="orders" element={<Orders />}>` elements with the paths
/// of those around them: path, element and the component's name.
pub(super) fn route_elements<'t>(
    root: Node<'t>,
    src: &str,
) -> Vec<(String, Node<'t>, Option<String>)> {
    let named = |e: Node<'_>| e.child_by_field_name("name").map(|n| text(n, src)) == Some("Route");
    let all = descendants(
        root,
        &["jsx_self_closing_element", "jsx_opening_element"],
        10_000,
    );
    let mut out = Vec::new();
    for element in all.into_iter().filter(|e| named(*e)) {
        let Some(path) = attribute(element, "path", src).and_then(|v| string_value(v, src)) else {
            continue;
        };
        // Paths of enclosing <Route> elements.
        let mut full = path;
        let mut at = element;
        while let Some(parent) = at.parent() {
            if parent.kind() == "jsx_element"
                && let Some(open) = parent.child_by_field_name("open_tag")
                && open != element
                && named(open)
                && let Some(p) = attribute(open, "path", src).and_then(|v| string_value(v, src))
            {
                full = join_route(&p, &full);
            }
            at = parent;
        }
        let target = attribute(element, "element", src)
            .and_then(|e| jsx_name(e, src))
            .or_else(|| {
                attribute(element, "Component", src)
                    .and_then(|c| descendants(c, &["identifier"], 1).into_iter().next())
                    .map(|i| text(i, src).to_owned())
            });
        out.push((join_route("", &full), element, target));
    }
    out
}

fn jsx_routes(
    root: Node<'_>,
    rel: &str,
    imported: &HashMap<String, String>,
    src: &str,
    out: &mut Vec<FrameworkFact>,
) {
    for (path, element, target) in route_elements(root, src) {
        if out.len() >= MAX_FACTS_PER_FILE {
            return;
        }
        let (detail, link) = match target {
            Some(name) => (
                format!("React Router route to {name}"),
                Some(link_to(&name, rel, imported)),
            ),
            None => ("React Router route".into(), None),
        };
        out.push(fact(
            ID,
            FactKind::Endpoint,
            path,
            detail,
            element,
            src,
            link,
        ));
    }
}

/// The value node of a JSX attribute (`path="…"`, `element={…}`).
pub(super) fn attribute<'t>(element: Node<'t>, name: &str, src: &str) -> Option<Node<'t>> {
    let mut cursor = element.walk();
    let found = element
        .named_children(&mut cursor)
        .filter(|c| c.kind() == "jsx_attribute")
        .find(|a| a.named_child(0).is_some_and(|n| text(n, src) == name))?;
    found.named_child(1)
}
