//! The workspace boundary check (NF-008): the workbench model and the
//! views reach files, processes and paths only through the core and
//! [`crate::model::resources`], so a workspace on another target needs no
//! change in them. This scans source text for the APIs that would bypass
//! that; each crate that holds views runs it as a fast test.

/// Text that means a direct file system, process or path-separator use.
pub const FORBIDDEN: &[&str] = &[
    "std::fs",
    "{fs",
    " fs::",
    "(fs::",
    "process::Command",
    "canonicalize",
    "MAIN_SEPARATOR",
    "is_separator",
    "replace('\\\\'",
    "split('\\\\'",
    ", '\\\\']",
];

/// A known exception: a file, the text it may use, why, and the package
/// that removes it.
#[derive(Debug, Clone, Copy)]
pub struct Allowed {
    pub file: &'static str,
    pub token: &'static str,
    pub reason: &'static str,
    pub removed_by: &'static str,
}

/// Forbidden uses in one file's source, as (line number, token). Comment
/// lines and everything from the first `#[cfg(test)]` on are skipped:
/// tests set up real folders.
pub fn scan(source: &str) -> Vec<(usize, &'static str)> {
    let mut found = Vec::new();
    for (n, line) in source.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[cfg(test)]") {
            break;
        }
        if trimmed.starts_with("//") {
            continue;
        }
        let code = line.split(" // ").next().unwrap_or(line);
        for token in FORBIDDEN {
            if code.contains(token) {
                found.push((n + 1, *token));
            }
        }
    }
    found
}

/// Check every `.rs` file directly in `dir` (not `skip`ped), allowing
/// `allowed`. Returns one line per violation, and one per allowance that
/// no longer matches anything (so stale exceptions are removed).
pub fn check(dir: &std::path::Path, skip: &[&str], allowed: &[Allowed]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut used = vec![false; allowed.len()];
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("source folder")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    files.sort();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if skip.contains(&name.as_str()) {
            continue;
        }
        let source = std::fs::read_to_string(&path).expect("readable source");
        for (line, token) in scan(&source) {
            match allowed
                .iter()
                .position(|a| a.file == name && a.token == token)
            {
                Some(i) => used[i] = true,
                None => problems.push(format!("{name}:{line}: `{token}`")),
            }
        }
    }
    for (a, used) in allowed.iter().zip(used) {
        if !used {
            problems.push(format!("stale allowance: {} `{}`", a.file, a.token));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_direct_uses_and_skips_comments_and_tests() {
        let source = r#"use std::fs;
// std::fs in a comment
let p = x.canonicalize(); // why
let s = p.replace('\\', "/");
#[cfg(test)]
mod tests { use std::fs; }
"#;
        assert_eq!(
            scan(source),
            [(1, "std::fs"), (3, "canonicalize"), (4, "replace('\\\\'")]
        );
        assert!(
            scan("use ide_core::workspace_fs::Entry;\nlet x = ide.fsio();\nlet k = Char('\\\\');")
                .is_empty()
        );
    }
}
