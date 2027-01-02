//! The closed, versioned category vocabulary (ADR 0070; `editor` approved
//! with ADR 0073). Categories are for discovery only: they never grant or
//! restrict a capability.

/// Every category id, in display order. Versioned with the host API.
pub const CATEGORIES: &[&str] = &[
    "languages",
    "services",
    "api",
    "version-control",
    "themes",
    "icon-packs",
    "databases",
    "frameworks",
    "build-tools",
    "debuggers",
    "testing",
    "code-quality",
    "formatters",
    "ai",
    "remote-development",
    "productivity",
    "keymaps",
    "editor",
    "other",
];

/// Whether `id` is in the vocabulary.
pub fn is_known(id: &str) -> bool {
    CATEGORIES.contains(&id)
}

use crate::manifest::Manifest;

/// The categories to list an extension under: the declared ones (format
/// 5), else derived from what it contributes, else `other`. Discovery only.
pub fn effective(manifest: &Manifest) -> Vec<&'static str> {
    let declared: Vec<&'static str> = manifest
        .metadata
        .categories
        .iter()
        .filter_map(|id| CATEGORIES.iter().find(|c| **c == id.as_str()).copied())
        .collect();
    if !declared.is_empty() {
        return declared;
    }
    derived(manifest)
}

/// Categories derived from contributions, in vocabulary order.
pub fn derived(manifest: &Manifest) -> Vec<&'static str> {
    let c = &manifest.contributes;
    let bindings = manifest.capability_bindings();
    let bound = |prefix: &str| bindings.iter().any(|b| b.contract.starts_with(prefix));
    let mut found: Vec<&'static str> = Vec::new();
    let mut add = |id: &'static str, when: bool| {
        if when && !found.contains(&id) {
            found.push(id);
        }
    };
    add("languages", !c.languages.is_empty());
    add("version-control", bound("sorite.vcs."));
    add(
        "themes",
        !c.themes.is_empty()
            || !c.color_themes.is_empty()
            || !c.typography.is_empty()
            || !c.appearance_bundles.is_empty(),
    );
    add("icon-packs", !c.icon_packs.is_empty());
    add(
        "debuggers",
        bound("sorite.language.debug")
            || c.adapters
                .iter()
                .any(|a| a.kind == crate::adapters::AdapterKind::DebugAdapter),
    );
    add("testing", bound("sorite.testing."));
    add("formatters", bound("sorite.files.format"));
    add("ai", bound("sorite.ai."));
    add("keymaps", !c.keymaps.is_empty());
    add("editor", !c.decorations.is_empty());
    if found.is_empty() {
        found.push("other");
    }
    found.sort_by_key(|id| CATEGORIES.iter().position(|c| c == id));
    found
}
