//! Rust framework modules (P4-022): Axum routes, read from syntax
//! (Tree-sitter) by Axum's conventions. Nothing is expanded or compiled,
//! so every fact is [`Basis::Convention`]; macro-generated routers and
//! routers built in loops are not seen.
//!
//! [`Basis::Convention`]: ide_language_api::frameworks::Basis::Convention

pub mod axum;

use std::sync::Arc;

use ide_language_api::frameworks::FrameworkModule;

/// The modules this language contributes.
pub fn modules() -> Vec<Arc<dyn FrameworkModule>> {
    vec![Arc::new(axum::Axum)]
}

/// The version of dependency `name` in a `Cargo.toml`: `Some(None)` when
/// it is named without one (a path, git or workspace dependency).
pub(crate) fn cargo_dependency(text: &str, name: &str) -> Option<Option<String>> {
    let manifest: toml::Table = text.parse().ok()?;
    let tables = ["dependencies", "dev-dependencies", "build-dependencies"];
    let found = tables
        .iter()
        .find_map(|t| manifest.get(*t)?.as_table()?.get(name))
        .or_else(|| {
            // `[workspace.dependencies]` of a workspace root.
            manifest
                .get("workspace")?
                .get("dependencies")?
                .as_table()?
                .get(name)
        })?;
    Some(match found {
        toml::Value::String(v) => Some(v.clone()),
        toml::Value::Table(t) => t.get("version").and_then(|v| v.as_str()).map(str::to_owned),
        _ => None,
    })
}

/// A Cargo requirement as modules state it: `0.minor` before 1.0, else
/// the major (`^0.8.4` → `0.8`).
pub(crate) fn release(requirement: &str) -> Option<String> {
    let start = requirement.find(|c: char| c.is_ascii_digit())?;
    let mut parts = requirement[start..].split(|c: char| !c.is_ascii_digit());
    let major = parts.next()?;
    if major == "0" {
        return parts
            .next()
            .filter(|m| !m.is_empty())
            .map(|m| format!("0.{m}"));
    }
    Some(major.to_owned())
}
