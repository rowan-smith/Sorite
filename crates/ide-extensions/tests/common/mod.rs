//! The bundled manifests under `/extensions`, found by walking the tree
//! (ADR 0078: `extensions/<category>/<name>/…/extension.toml`).

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// Every `extension.toml` under `/extensions`, sorted by path.
pub fn bundled_manifests() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if name != "target" && !name.starts_with('.') {
                    walk(&path, out);
                }
            } else if name == "extension.toml" {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions"),
        &mut out,
    );
    out.sort();
    out
}

/// The bundled manifest whose id is `id`.
pub fn bundled_manifest_with_id(id: &str) -> PathBuf {
    bundled_manifests()
        .into_iter()
        .find(|p| {
            ide_extensions::Manifest::parse(&std::fs::read_to_string(p).unwrap())
                .is_ok_and(|m| m.id == id)
        })
        .unwrap_or_else(|| panic!("no bundled manifest has id {id}"))
}
