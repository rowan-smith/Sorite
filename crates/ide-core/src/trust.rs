//! Workspace trust.
//!
//! An untrusted workspace is fully editable as text, but nothing it controls
//! is executed: no language servers (rust-analyzer, for example, runs build
//! scripts and procedural macros), and no workspace-provided tasks or
//! extensions. Trust is granted per directory by the user and stored in the
//! user's config directory, never in the workspace.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{ConfigError, write_config_file};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustState {
    Trusted,
    Restricted,
}

impl TrustState {
    pub fn is_trusted(self) -> bool {
        self == TrustState::Trusted
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrustFile {
    #[serde(default)]
    trusted: BTreeSet<PathBuf>,
}

#[derive(Debug)]
pub struct TrustStore {
    path: PathBuf,
    trusted: BTreeSet<PathBuf>,
}

impl TrustStore {
    /// Load the store. A missing file means nothing is trusted; an unreadable
    /// or invalid file is an error (and callers should treat every workspace
    /// as restricted).
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let trusted = match fs::read_to_string(path) {
            Ok(text) => {
                toml::from_str::<TrustFile>(&text)
                    .map_err(|err| ConfigError::Parse {
                        path: path.to_path_buf(),
                        message: err.to_string(),
                    })?
                    .trusted
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => BTreeSet::new(),
            Err(source) => {
                return Err(ConfigError::Read {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        Ok(Self {
            path: path.to_path_buf(),
            trusted,
        })
    }

    /// An in-memory store that trusts nothing and cannot persist.
    pub fn empty(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            trusted: BTreeSet::new(),
        }
    }

    /// `root` must be canonical. A workspace inside a trusted directory is
    /// trusted.
    pub fn state(&self, root: &Path) -> TrustState {
        if root.ancestors().any(|a| self.trusted.contains(a)) {
            TrustState::Trusted
        } else {
            TrustState::Restricted
        }
    }

    /// Grant or revoke trust for exactly `root` and persist the change.
    pub fn set(&mut self, root: &Path, trusted: bool) -> Result<(), ConfigError> {
        let changed = if trusted {
            self.trusted.insert(root.to_path_buf())
        } else {
            self.trusted.remove(root)
        };
        if changed {
            let file = TrustFile {
                trusted: self.trusted.clone(),
            };
            let text = toml::to_string_pretty(&file).map_err(|err| ConfigError::Parse {
                path: self.path.clone(),
                message: err.to_string(),
            })?;
            write_config_file(&self.path, &text)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_is_persisted_and_inherited_by_subdirectories() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trust.toml");
        let mut store = TrustStore::load(&path).unwrap();
        let root = Path::new("/projects/app");
        assert_eq!(store.state(root), TrustState::Restricted);
        store.set(root, true).unwrap();
        let reloaded = TrustStore::load(&path).unwrap();
        assert_eq!(reloaded.state(root), TrustState::Trusted);
        assert_eq!(reloaded.state(&root.join("crates/x")), TrustState::Trusted);
        assert_eq!(
            reloaded.state(Path::new("/projects")),
            TrustState::Restricted
        );
        store.set(root, false).unwrap();
        assert_eq!(
            TrustStore::load(&path).unwrap().state(root),
            TrustState::Restricted
        );
    }

    #[test]
    fn corrupt_trust_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trust.toml");
        fs::write(&path, "trusted = 5").unwrap();
        assert!(TrustStore::load(&path).is_err());
    }
}
