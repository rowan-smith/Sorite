//! Tools are found only through the toolchain service (Phase 3 task 013D):
//! no crate outside `ide-toolchains` (discovery) and `ide-process` (the
//! supervisor that builds a child's environment) reads `PATH` or searches
//! it. Each exception below says why it is not a tool lookup.

use std::fs;
use std::path::{Path, PathBuf};

/// Code that searches or reads `PATH` directly.
const PATTERNS: &[&str] = &[
    "var_os(\"PATH\")",
    "var(\"PATH\")",
    "find_on_path(",
    "find_versioned_on_path(",
    "which::",
];

/// Folders whose code may read `PATH`.
const ALLOWED_DIRS: &[&str] = &["crates/ide-toolchains/", "crates/ide-process/"];

/// Single files allowed, with the reason.
const ALLOWED_FILES: &[(&str, &str)] = &[
    (
        "apps/desktop-web/src-tauri/src/sandbox.rs",
        "the shared WebKit sandbox preflight checks system prerequisites before either host starts",
    ),
    (
        "crates/ide-core/src/tool_runs.rs",
        "a task's or provider's own command is looked up on the PATH the service built for it \
         (moved here from tasks.rs, independent review RC-4)",
    ),
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .to_path_buf()
}

fn is_test_code(rel: &str) -> bool {
    rel.contains("/tests/")
        || rel.contains("/examples/")
        || rel.contains("/benches/")
        || rel.ends_with("tests.rs")
        || rel.ends_with("_tests.rs")
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if name == "target" || name == "node_modules" || name.starts_with('.') {
                continue;
            }
            walk(&path, out);
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

#[test]
fn tools_are_found_only_through_the_toolchain_service() {
    let root = workspace_root();
    let mut files = Vec::new();
    for top in ["crates", "apps", "tools"] {
        walk(&root.join(top), &mut files);
    }
    assert!(files.len() > 100, "scanned only {} files", files.len());
    let mut found = Vec::new();
    for file in files {
        let rel = file
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if is_test_code(&rel)
            || ALLOWED_DIRS.iter().any(|d| rel.starts_with(d))
            || ALLOWED_FILES.iter().any(|(f, _)| rel == *f)
        {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap_or_default();
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            if PATTERNS.iter().any(|p| line.contains(p)) {
                found.push(format!("{rel}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "resolve tools through the toolchain service (ResolvedTools, \
         TaskEnvironment, find_tool) instead of PATH:\n{}",
        found.join("\n")
    );
}

#[test]
fn every_exception_still_exists() {
    let root = workspace_root();
    for (file, reason) in ALLOWED_FILES {
        let text = fs::read_to_string(root.join(file)).unwrap();
        assert!(
            PATTERNS.iter().any(|p| text.contains(p)),
            "{file} no longer reads PATH; remove its exception ({reason})"
        );
    }
}
