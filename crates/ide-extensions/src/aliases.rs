//! Old identifiers (PF-013).
//!
//! Sorite's own extensions, providers and tools moved from the `axiom.*`
//! namespace to `sorite.*`. The old ids stay accepted as aliases for one
//! manifest format (they are refused from format 5) so saved settings and
//! user manifests keep working; each use is reported as a diagnostic.

/// Built-in names that moved, as the part after `axiom.` / `sorite.`.
pub const RENAMED: &[&str] = &[
    "todo-highlights",
    "solarized",
    "rust",
    "csharp",
    "python",
    "java",
    "javascript",
    "cpp",
    "generic",
    // AI tools (capability ids).
    "read_range",
    "search_text",
    "list_files",
    "project_info",
    "diagnostics",
    "definitions",
    "references",
    "task_results",
    "debugger_snapshot",
    "propose_edit",
    "run_task",
];

/// The current spelling of an old id: `axiom.rust` → `sorite.rust`,
/// `axiom.rust/project` → `sorite.rust/project`. `None` when `id` is not
/// an old built-in id.
pub fn current(id: &str) -> Option<String> {
    let rest = id.strip_prefix("axiom.")?;
    let name = rest.split(['/', '@']).next().unwrap_or(rest);
    RENAMED.contains(&name).then(|| format!("sorite.{rest}"))
}

/// `id` in its current spelling, and whether it was an old one.
pub fn resolve(id: &str) -> (String, bool) {
    match current(id) {
        Some(new) => (new, true),
        None => (id.to_owned(), false),
    }
}

/// The diagnostic for one old id.
pub fn note(old: &str, new: &str) -> String {
    format!("`{old}` is an old id; use `{new}` (old ids are refused from manifest format 5)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_built_in_ids_map_and_others_do_not() {
        assert_eq!(current("axiom.rust").as_deref(), Some("sorite.rust"));
        assert_eq!(
            current("axiom.rust/rust-analyzer").as_deref(),
            Some("sorite.rust/rust-analyzer")
        );
        assert_eq!(
            current("axiom.read_range").as_deref(),
            Some("sorite.read_range")
        );
        assert_eq!(current("axiom.go"), None);
        assert_eq!(current("acme.rust"), None);
        assert_eq!(current("sorite.rust"), None);
        assert_eq!(resolve("acme.x"), ("acme.x".into(), false));
    }
}
