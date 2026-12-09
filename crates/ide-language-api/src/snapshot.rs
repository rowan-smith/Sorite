//! A bounded, read-only listing of a workspace for project discovery.

use std::fs;
use std::path::{Path, PathBuf};

use crate::provider::{CancelToken, ProviderError};

/// Limits for [`WorkspaceSnapshot::scan`].
#[derive(Debug, Clone)]
pub struct SnapshotLimits {
    /// Directory levels below the root that are listed.
    pub max_depth: usize,
    /// Total entries kept.
    pub max_entries: usize,
    /// Directory names never entered (build output, VCS data, caches).
    pub skip_dirs: Vec<String>,
}

impl Default for SnapshotLimits {
    fn default() -> Self {
        Self {
            max_depth: 4,
            max_entries: 20_000,
            skip_dirs: [
                ".git",
                "target",
                "node_modules",
                "bin",
                "obj",
                ".venv",
                "venv",
                "__pycache__",
                ".mypy_cache",
                ".pytest_cache",
                "dist",
                "build",
            ]
            .map(String::from)
            .to_vec(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotEntry {
    /// Relative to the snapshot root, `/`-separated.
    pub path: String,
    pub is_dir: bool,
}

impl SnapshotEntry {
    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// The containing folder, relative (`""` for the root).
    pub fn folder(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |(dir, _)| dir)
    }
}

/// File and folder names under a root. Symbolic links are listed but never
/// followed, and file contents are never read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceSnapshot {
    pub root: PathBuf,
    pub entries: Vec<SnapshotEntry>,
    /// A limit was reached; some entries are missing.
    pub truncated: bool,
}

impl WorkspaceSnapshot {
    /// Breadth-first listing within `limits`. Unreadable folders are skipped.
    pub fn scan(
        root: &Path,
        limits: &SnapshotLimits,
        cancel: &CancelToken,
    ) -> Result<Self, ProviderError> {
        let mut snapshot = Self {
            root: root.to_path_buf(),
            ..Self::default()
        };
        let mut queue = std::collections::VecDeque::from([(String::new(), 0usize)]);
        while let Some((relative, depth)) = queue.pop_front() {
            cancel.check()?;
            let dir = if relative.is_empty() {
                root.to_path_buf()
            } else {
                root.join(&relative)
            };
            let Ok(read) = fs::read_dir(&dir) else {
                continue;
            };
            let mut children: Vec<(String, bool)> = Vec::new();
            for entry in read.flatten() {
                // `file_type` does not follow links: a link is never a dir.
                let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                children.push((name, is_dir));
                if children.len() > limits.max_entries {
                    break;
                }
            }
            children.sort();
            for (name, is_dir) in children {
                if snapshot.entries.len() >= limits.max_entries {
                    snapshot.truncated = true;
                    return Ok(snapshot);
                }
                let path = if relative.is_empty() {
                    name.clone()
                } else {
                    format!("{relative}/{name}")
                };
                if is_dir && depth < limits.max_depth && !limits.skip_dirs.contains(&name) {
                    queue.push_back((path.clone(), depth + 1));
                } else if is_dir && depth >= limits.max_depth {
                    snapshot.truncated = true;
                }
                snapshot.entries.push(SnapshotEntry { path, is_dir });
            }
        }
        Ok(snapshot)
    }

    /// Build a snapshot from relative paths (tests and callers that already
    /// hold a listing).
    pub fn from_paths(root: &Path, files: &[&str]) -> Self {
        Self {
            root: root.to_path_buf(),
            entries: files
                .iter()
                .map(|p| SnapshotEntry {
                    path: (*p).to_owned(),
                    is_dir: false,
                })
                .collect(),
            truncated: false,
        }
    }

    pub fn files(&self) -> impl Iterator<Item = &SnapshotEntry> {
        self.entries.iter().filter(|e| !e.is_dir)
    }

    pub fn absolute(&self, relative: &str) -> PathBuf {
        if relative.is_empty() {
            self.root.clone()
        } else {
            self.root.join(relative)
        }
    }
}
