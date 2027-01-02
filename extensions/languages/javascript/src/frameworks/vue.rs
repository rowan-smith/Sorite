//! Vue: single-file components (`.vue` files, with their props) and Vue
//! Router routes (`{ path, component }`, lazy `() => import(…)`), read by
//! convention. Template intelligence is the Vue language server's.

use std::collections::HashMap;

use ide_language_api::frameworks::{
    Basis, Detected, FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, FrameworkSpec,
    MAX_FACTS_PER_FILE, ProjectInput, clip,
};
use tree_sitter::Node;

use super::fact;
use super::syntax::{dynamic_import, imports, pair, parse, route_objects, text};

pub const ID: &str = "sorite.javascript.vue";

static SPEC: FrameworkSpec = FrameworkSpec {
    id: ID,
    name: "Vue",
    versions: &["3"],
    kinds: &[FactKind::Component, FactKind::Endpoint],
    extensions: &["vue", "ts", "js", "mjs"],
    file_names: &[],
    project_files: super::PACKAGE_FILES,
    rules: &[],
};

#[derive(Debug)]
pub struct Vue;

impl FrameworkModule for Vue {
    fn spec(&self) -> &FrameworkSpec {
        &SPEC
    }

    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected> {
        super::detect_dependency(project, &["vue"])
    }

    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>) {
        if input.rel.to_ascii_lowercase().ends_with(".vue") {
            out.push(single_file_component(input));
            return;
        }
        if !input.text.contains("path") || !input.text.contains("component") {
            return;
        }
        let Some(tree) = parse(input.rel, input.text) else {
            return;
        };
        let src = input.text;
        let root = tree.root_node();
        let imported = imports(root, src);
        for (path, object) in route_objects(root, src, 10_000) {
            if out.len() >= MAX_FACTS_PER_FILE {
                return;
            }
            if let Some((detail, link)) = route_target(object, input.rel, &imported, src) {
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
}

/// A `.vue` file: its name, whether it uses `<script setup>`, and its
/// props when `defineProps` names them.
fn single_file_component(input: &FileInput<'_>) -> FrameworkFact {
    let text = input.text;
    let name = input
        .rel
        .rsplit('/')
        .next()
        .and_then(|f| f.rsplit_once('.'))
        .map(|(stem, _)| stem.to_owned())
        .unwrap_or_default();
    let setup = text.contains("<script setup");
    let props = text.find("defineProps").map(|at| {
        let rest = &text[at + "defineProps".len()..];
        let end = rest.find(')').map_or(rest.len(), |e| e + 1);
        rest[..end.min(160)].trim().to_owned()
    });
    let mut detail = if setup {
        "single-file component, <script setup>".to_owned()
    } else {
        "single-file component".to_owned()
    };
    if let Some(p) = props {
        detail.push_str(&format!(", props {p}"));
    }
    let at = text.find("<template").unwrap_or(0);
    let line = text[..at].matches('\n').count() as u32;
    FrameworkFact {
        kind: FactKind::Component,
        name: clip(&name),
        detail: clip(&detail),
        line,
        character: 0,
        link: Some(FactLink::Here {
            name,
            line,
            character: 0,
        }),
        basis: Basis::Convention,
        module: ID,
        group: None,
        wiring: None,
    }
}

fn route_target(
    object: Node<'_>,
    rel: &str,
    imported: &HashMap<String, String>,
    src: &str,
) -> Option<(String, Option<FactLink>)> {
    let component = pair(object, "component", src)?;
    if component.kind() == "identifier" {
        let name = text(component, src).to_owned();
        let link = super::link_to(&name, rel, imported);
        return Some((format!("Vue Router route to {name}"), Some(link)));
    }
    // `component: () => import("../views/Orders.vue")`
    let spec = dynamic_import(component, src)?;
    let link = super::module_link(rel, &spec);
    Some((format!("Vue Router route, lazy {spec}"), link))
}
