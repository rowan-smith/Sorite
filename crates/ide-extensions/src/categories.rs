//! The closed, versioned category vocabulary (ADR 0070; `editor` approved
//! with ADR 0073). Categories are for discovery only: they never grant or
//! restrict a capability.

/// Every category id, in display order. Versioned with the host API.
pub const CATEGORIES: &[&str] = &[
    "languages",
    "services",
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
