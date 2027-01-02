//! JavaScript and TypeScript framework modules (P4-021): Node.js package
//! scripts and entry points, Express routes, React components and
//! routes, Angular components, services and routes, and Vue single-file
//! components and routes. Facts are read from syntax (Tree-sitter) and
//! `package.json` by the frameworks' conventions, never resolved by the
//! TypeScript compiler, so every fact is [`Basis::Convention`].
//!
//! Template intelligence for Angular and Vue (completion and diagnostics
//! inside templates) is not provided here: it belongs to their language
//! servers; see the Frameworks guide.
//!
//! [`Basis::Convention`]: ide_language_api::frameworks::Basis::Convention

pub mod angular;
pub mod express;
pub mod node;
pub mod react;
mod react_components;
pub(crate) mod syntax;
pub mod vue;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;

use ide_language_api::frameworks::{
    Basis, Detected, FactKind, FactLink, FrameworkFact, FrameworkModule, ProjectInput, clip,
    major_of, relative_import,
};
use tree_sitter::Node;

/// The modules this language contributes.
pub fn modules() -> Vec<Arc<dyn FrameworkModule>> {
    vec![
        Arc::new(node::Node),
        Arc::new(express::Express),
        Arc::new(react::React),
        Arc::new(angular::Angular),
        Arc::new(vue::Vue),
    ]
}

/// The build file detection reads in a package folder.
pub(crate) const PACKAGE_FILES: &[&str] = &["package.json"];

/// Script extensions the modules read.
pub(crate) const SCRIPTS: &[&str] = &["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts"];

/// The parsed `package.json`, when read and valid.
pub(crate) fn package_json(project: &ProjectInput<'_>) -> Option<serde_json::Value> {
    let (name, text) = project.file?;
    if !name.eq_ignore_ascii_case("package.json") {
        return None;
    }
    serde_json::from_str(text).ok()
}

/// The version range of a dependency of any kind, as written.
pub(crate) fn dependency(package: &serde_json::Value, name: &str) -> Option<String> {
    for field in [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ] {
        if let Some(v) = package.get(field).and_then(|d| d.get(name)) {
            return Some(v.as_str().unwrap_or_default().to_owned());
        }
    }
    None
}

/// Detection from a dependency in `package.json`: version is its major
/// (`^19.1.0` → `19`; ranges such as `workspace:*` give none).
pub(crate) fn detect_dependency(project: &ProjectInput<'_>, names: &[&str]) -> Option<Detected> {
    let package = package_json(project)?;
    names.iter().find_map(|name| {
        dependency(&package, name).map(|range| Detected {
            version: major_of(&range),
            evidence: format!("{name} {range} in package.json"),
            needs_facts: false,
        })
    })
}

pub(crate) fn fact(
    module: &'static str,
    kind: FactKind,
    name: String,
    detail: String,
    at: Node<'_>,
    src: &str,
    link: Option<FactLink>,
) -> FrameworkFact {
    let (line, character) = syntax::position(at, src);
    FrameworkFact {
        kind,
        name: clip(&name),
        detail: clip(&detail),
        line,
        character,
        link,
        basis: Basis::Convention,
        module,
        group: None,
        wiring: None,
    }
}

pub(crate) fn here(node: Node<'_>, name: &str, src: &str) -> FactLink {
    let (line, character) = syntax::position(node, src);
    FactLink::Here {
        name: name.to_owned(),
        line,
        character,
    }
}

/// Where a component or handler named `name` leads: the imported file
/// when it is a non-script file imported by relative path (`./A.vue`),
/// else the declaration of that name in the project.
pub(crate) fn link_to(name: &str, rel: &str, imports: &HashMap<String, String>) -> FactLink {
    // A script's declaration is found by name (TypeScript imports name
    // `./orders.js` for `orders.ts`); other files (`.vue`) by path.
    if let Some(spec) = imports.get(name)
        && let Some(path) = file_import(rel, spec)
        && !SCRIPTS.iter().any(|e| path.ends_with(&format!(".{e}")))
    {
        return FactLink::File { path };
    }
    FactLink::Symbol {
        name: name.to_owned(),
    }
}

/// Extensions an import names a file by (`./Orders.vue`); without one
/// (`./orders.component`) the module resolver picks the file.
const FILE_EXTENSIONS: &[&str] = &[
    "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "vue", "html", "json",
];

/// A relative import with a file extension resolved against `rel`.
pub(crate) fn file_import(rel: &str, spec: &str) -> Option<String> {
    let path = relative_import(rel, spec)?;
    let name = path.rsplit('/').next().unwrap_or(&path);
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())?;
    FILE_EXTENSIONS.contains(&ext.as_str()).then_some(path)
}

/// Where a lazily imported module (`import('./pages/home')`) leads: the
/// file by path, with or without an extension (the host finds the file a
/// specifier names); a bare package name leads nowhere.
pub(crate) fn module_link(rel: &str, spec: &str) -> Option<FactLink> {
    let path = relative_import(rel, spec)?;
    let last = path.rsplit('/').next().unwrap_or(&path);
    // TypeScript names `./home.js` for `home.ts`: drop a script extension.
    let path = match last.rsplit_once('.') {
        Some((_, ext)) if SCRIPTS.contains(&ext) => path[..path.len() - ext.len() - 1].to_owned(),
        _ => path,
    };
    Some(FactLink::File { path })
}

pub(crate) fn pascal_case(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}
