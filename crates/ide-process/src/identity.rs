//! The identity of a program file, recorded when the user approves a
//! program a manifest declared (PF-014) and compared before each start.
//!
//! A program of at most [`DIGEST_LIMIT`] bytes is identified by the
//! SHA-256 of its content. A larger one is identified by its size and
//! modification time, because hashing it on every start would cost too
//! much; the text says which was recorded. Both change when the file is
//! replaced by an ordinary copy or install; a deliberate same-size
//! rewrite that restores the modification time defeats the second form,
//! which the documentation states.

use std::fmt;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

/// Programs up to this size are hashed.
pub const DIGEST_LIMIT: u64 = 4 * 1024 * 1024;

/// How a program was identified.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExecutableIdentity {
    /// `sha256:<hex>`.
    Digest(String),
    /// `stamp:<size>:<modified, nanoseconds since the epoch>`.
    Stamp { size: u64, modified_ns: u128 },
}

impl ExecutableIdentity {
    /// Identify the regular file at `path` (links followed).
    pub fn of(path: &Path) -> std::io::Result<Self> {
        let meta = std::fs::metadata(path)?;
        if !meta.is_file() {
            return Err(std::io::Error::other("not a regular file"));
        }
        if meta.len() <= DIGEST_LIMIT {
            let mut file = std::fs::File::open(path)?;
            let mut hasher = Sha256::new();
            let mut buffer = [0u8; 64 * 1024];
            let mut read_total = 0u64;
            loop {
                let n = file.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                read_total += n as u64;
                if read_total > DIGEST_LIMIT {
                    // Grew while being read: identify it as it is now.
                    return Self::of(path);
                }
                hasher.update(&buffer[..n]);
            }
            let hex: String = hasher
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            return Ok(Self::Digest(hex));
        }
        let modified_ns = meta
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Ok(Self::Stamp {
            size: meta.len(),
            modified_ns,
        })
    }

    /// Parse the text form ([`fmt::Display`]).
    pub fn parse(text: &str) -> Option<Self> {
        if let Some(hex) = text.strip_prefix("sha256:") {
            let ok = hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit());
            return ok.then(|| Self::Digest(hex.to_ascii_lowercase()));
        }
        let rest = text.strip_prefix("stamp:")?;
        let (size, modified) = rest.split_once(':')?;
        Some(Self::Stamp {
            size: size.parse().ok()?,
            modified_ns: modified.parse().ok()?,
        })
    }

    /// What was recorded, for the consent text and the ledger.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Digest(_) => "SHA-256 of the program",
            Self::Stamp { .. } => {
                "size and modification time (the program is too large to hash at every start)"
            }
        }
    }
}

impl fmt::Display for ExecutableIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Digest(hex) => write!(f, "sha256:{hex}"),
            Self::Stamp { size, modified_ns } => write!(f, "stamp:{size}:{modified_ns}"),
        }
    }
}

/// Whether the program at `path` still has the identity `approved` (its
/// text form). A missing or unreadable program does not.
pub fn still_approved(path: &Path, approved: &str) -> bool {
    ExecutableIdentity::of(path).is_ok_and(|now| now.to_string() == approved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_programs_are_hashed_and_a_change_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tool");
        std::fs::write(&path, b"one").unwrap();
        let first = ExecutableIdentity::of(&path).unwrap();
        assert!(matches!(first, ExecutableIdentity::Digest(_)));
        assert_eq!(
            ExecutableIdentity::parse(&first.to_string()),
            Some(first.clone())
        );
        assert!(still_approved(&path, &first.to_string()));
        std::fs::write(&path, b"two").unwrap();
        assert!(!still_approved(&path, &first.to_string()));
        assert!(!still_approved(
            &dir.path().join("missing"),
            &first.to_string()
        ));
    }

    #[test]
    fn large_programs_use_size_and_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big");
        std::fs::write(&path, vec![0u8; (DIGEST_LIMIT + 1) as usize]).unwrap();
        let identity = ExecutableIdentity::of(&path).unwrap();
        assert!(matches!(identity, ExecutableIdentity::Stamp { .. }));
        assert_eq!(
            ExecutableIdentity::parse(&identity.to_string()),
            Some(identity.clone())
        );
        std::fs::write(&path, vec![0u8; (DIGEST_LIMIT + 2) as usize]).unwrap();
        assert!(!still_approved(&path, &identity.to_string()));
        assert!(
            ExecutableIdentity::of(dir.path()).is_err(),
            "a folder is not a program"
        );
    }
}
