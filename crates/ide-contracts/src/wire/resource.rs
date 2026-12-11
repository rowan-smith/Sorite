use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{ContractError, TargetId};

/// Longest relative path, in bytes.
pub const MAX_REL_PATH: usize = 4096;

/// A workspace root's identity within one session (the core assigns it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RootId(pub u64);

/// An open document for its lifetime. Survives rename, move and
/// reconnection; never encodes a path or a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DocumentId(pub u64);

/// A file the user opened outside every root (command line, file dialog,
/// drop). The host that owns the file keeps its real path; the token is
/// valid for the session and names nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LooseFileId(pub u64);

/// Where work runs and where files live.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum ExecutionTarget {
    /// This machine.
    #[default]
    Local,
    /// A named, user-configured target (WSL distribution, SSH host,
    /// container).
    Named { id: TargetId },
}

/// A path relative to a workspace root: `/`-separated, never absolute, no
/// empty, `.` or `..` part, no backslash, no NUL, no drive prefix, at most
/// 4096 bytes. The empty path is the root itself.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RelPath(Arc<str>);

impl RelPath {
    pub fn parse(text: &str) -> Result<Self, ContractError> {
        let bad = |reason: &str| Err(ContractError::invalid("relative path", reason));
        if text.len() > MAX_REL_PATH {
            return bad("longer than 4096 bytes");
        }
        if text.is_empty() {
            return Ok(Self(Arc::from("")));
        }
        if text.contains(['\\', '\0']) {
            return bad("contains a backslash or NUL");
        }
        for part in text.split('/') {
            match part {
                "" => return bad("is absolute or has an empty part"),
                "." | ".." => return bad("has a `.` or `..` part"),
                _ => {}
            }
        }
        // `C:` alone or `C:x`: a drive prefix on Windows.
        let first = text.split('/').next().unwrap_or("");
        let bytes = first.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return bad("starts with a drive prefix");
        }
        Ok(Self(Arc::from(text)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The parts, outermost first (none for the root).
    pub fn parts(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|p| !p.is_empty())
    }
}

impl fmt::Debug for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RelPath({:?})", &*self.0)
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for RelPath {
    type Error = ContractError;
    fn try_from(text: String) -> Result<Self, ContractError> {
        Self::parse(&text)
    }
}

impl From<RelPath> for String {
    fn from(path: RelPath) -> String {
        path.0.to_string()
    }
}

/// Files Sorite owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum AppFileKind {
    Settings,
    Keybindings,
    Recovery,
}

/// Where a workspace resource is. Never an absolute path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Place {
    /// A file inside a workspace root.
    Workspace { root: RootId, path: RelPath },
    /// A file outside every root that the user opened explicitly.
    Loose { id: LooseFileId },
    /// A file Sorite owns: user settings, keybindings, a recovery copy.
    Application { file: AppFileKind, name: String },
}

/// A resource on a target. Opaque to frontends, which show a display name
/// the host provides.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceId {
    pub target: ExecutionTarget,
    pub place: Place,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths() {
        for good in ["", "a", "src/main.rs", "a b/c.d", "x/..y", ".hidden/f"] {
            assert!(RelPath::parse(good).is_ok(), "{good:?}");
        }
        for bad in [
            "/etc", "a//b", "a/", "../x", "a/./b", "a/..", "a\\b", "C:", "c:/x", "a\0b",
        ] {
            assert!(RelPath::parse(bad).is_err(), "{bad:?}");
        }
        assert!(RelPath::parse(&"a".repeat(4097)).is_err());
        assert_eq!(
            RelPath::parse("a/b").unwrap().parts().collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert!(RelPath::parse("").unwrap().is_root());
    }
}
