//! Quick Open from the index: the coordinator's folder listings, read
//! instead of walking the tree once every root's listings are marked
//! complete (P4-005).

use std::path::{Path, PathBuf};

use ide_index_store::IndexStore;

use super::worker::{FILES_FAMILY, complete_key, decode_listing, root_id};

/// Every file the listings name under `roots`, admitted by `visits`
/// (path, is folder), at most `max`. `None` when a root's listings are
/// not marked complete or the store cannot be read: the caller walks.
/// The second value says why the list stopped early.
pub fn indexed_files(
    store: &IndexStore,
    roots: &[PathBuf],
    visits: &dyn Fn(&Path, bool) -> bool,
    max: usize,
    cancelled: &dyn Fn() -> bool,
) -> Option<(Vec<PathBuf>, Option<String>)> {
    let snap = store.read(&FILES_FAMILY).ok()?;
    let ids: Vec<[u8; 8]> = roots.iter().map(|r| root_id(r)).collect();
    for id in &ids {
        snap.get(&complete_key(id)).ok()??;
    }
    let mut files = Vec::new();
    for (root, id) in roots.iter().zip(&ids) {
        // Folders still to read, as root-relative paths.
        let mut pending = vec![String::new()];
        while let Some(rel) = pending.pop() {
            if cancelled() {
                return None;
            }
            let mut k = id.to_vec();
            k.push(b'D');
            k.extend_from_slice(rel.as_bytes());
            let Some(v) = snap.get(&k).ok()? else {
                // Not listed: excluded when reconciled, or another root.
                continue;
            };
            let (names, dirs) = decode_listing(&v);
            for name in names {
                let path = join(root, &rel, &name);
                if visits(&path, false) {
                    if files.len() >= max {
                        return Some((files, Some(format!("stopped after {max} files"))));
                    }
                    files.push(path);
                }
            }
            for dir in dirs.into_iter().rev() {
                let path = join(root, &rel, &dir);
                if roots.contains(&path) || !visits(&path, true) {
                    continue;
                }
                pending.push(if rel.is_empty() {
                    dir
                } else {
                    format!("{rel}/{dir}")
                });
            }
        }
    }
    files.sort();
    Some((files, None))
}

fn join(root: &Path, rel: &str, name: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for part in rel.split('/').filter(|s| !s.is_empty()) {
        p.push(part);
    }
    p.push(name);
    p
}
