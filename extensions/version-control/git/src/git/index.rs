//! Git index parsing: tracked path names only.

use std::collections::HashSet;

/// Index files larger than this are not read: tracked status is unknown.
pub const MAX_INDEX_BYTES: u64 = 256 * 1024 * 1024;
/// Index entries kept per repository.
pub const MAX_INDEX_ENTRIES: usize = 2_000_000;

/// Paths listed in a Git index (`.git/index`, versions 2 to 4), names only.
#[derive(Debug, Default)]
pub struct TrackedIndex {
    files: HashSet<String>,
    /// Every folder that contains a listed path.
    dirs: HashSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IndexError {
    #[error("not a Git index")]
    NotIndex,
    #[error("unsupported index version {0}")]
    Version(u32),
    #[error("the index is damaged")]
    Damaged,
    #[error("the index lists more than {MAX_INDEX_ENTRIES} entries")]
    TooLarge,
}

impl TrackedIndex {
    /// Parse index bytes. `hash_len` is 20 (SHA-1) or 32 (SHA-256).
    /// Names are folded to lower case when `case_insensitive`.
    pub fn parse(
        bytes: &[u8],
        hash_len: usize,
        case_insensitive: bool,
    ) -> Result<Self, IndexError> {
        let u32_at = |at: usize| -> Result<u32, IndexError> {
            bytes
                .get(at..at + 4)
                .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
                .ok_or(IndexError::Damaged)
        };
        if bytes.get(0..4) != Some(b"DIRC") {
            return Err(IndexError::NotIndex);
        }
        let version = u32_at(4)?;
        if !(2..=4).contains(&version) {
            return Err(IndexError::Version(version));
        }
        let count = u32_at(8)? as usize;
        if count > MAX_INDEX_ENTRIES {
            return Err(IndexError::TooLarge);
        }
        let mut index = TrackedIndex::default();
        let mut at = 12;
        let mut previous: Vec<u8> = Vec::new();
        // ctime, mtime (8 each), dev, ino, mode, uid, gid, size (4 each).
        let fixed = 40 + hash_len;
        for _ in 0..count {
            let start = at;
            at += fixed;
            let flags = bytes
                .get(at..at + 2)
                .map(|b| u16::from_be_bytes([b[0], b[1]]))
                .ok_or(IndexError::Damaged)?;
            at += 2;
            if version >= 3 && flags & 0x4000 != 0 {
                at += 2;
            }
            let name = if version == 4 {
                let (strip, used) = varint(bytes.get(at..).ok_or(IndexError::Damaged)?)?;
                at += used;
                let end = memchr0(bytes, at)?;
                let keep = previous
                    .len()
                    .checked_sub(strip)
                    .ok_or(IndexError::Damaged)?;
                let mut name = previous[..keep].to_vec();
                name.extend_from_slice(&bytes[at..end]);
                at = end + 1;
                name
            } else {
                let end = memchr0(bytes, at)?;
                let name = bytes[at..end].to_vec();
                // Entries are padded with 1 to 8 NULs to a multiple of 8.
                let len = end - start;
                at = start + (len + 8) / 8 * 8;
                name
            };
            if at > bytes.len() {
                return Err(IndexError::Damaged);
            }
            index.insert(&name, case_insensitive);
            previous = name;
        }
        Ok(index)
    }

    fn insert(&mut self, name: &[u8], case_insensitive: bool) {
        let mut name = String::from_utf8_lossy(name).into_owned();
        if case_insensitive {
            name = name.to_lowercase();
        }
        let mut dir = name.as_str();
        while let Some((parent, _)) = dir.rsplit_once('/') {
            if !self.dirs.insert(parent.to_owned()) {
                break;
            }
            dir = parent;
        }
        self.files.insert(name);
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn contains(&self, relative: &str, case_insensitive: bool) -> bool {
        if case_insensitive {
            self.files.contains(&relative.to_lowercase())
        } else {
            self.files.contains(relative)
        }
    }

    /// Whether a tracked path lies below this folder (or it is itself a
    /// tracked gitlink, such as a submodule).
    pub fn contains_dir(&self, relative: &str, case_insensitive: bool) -> bool {
        let key = if case_insensitive {
            relative.to_lowercase()
        } else {
            relative.to_owned()
        };
        self.dirs.contains(&key) || self.files.contains(&key)
    }
}

/// The NUL ending a name that starts at `at`.
fn memchr0(bytes: &[u8], at: usize) -> Result<usize, IndexError> {
    bytes
        .get(at..)
        .and_then(|rest| rest.iter().position(|b| *b == 0))
        .map(|i| at + i)
        .ok_or(IndexError::Damaged)
}

/// Git's offset varint (index v4 name prefix lengths).
fn varint(bytes: &[u8]) -> Result<(usize, usize), IndexError> {
    let mut iter = bytes.iter();
    let mut used = 0;
    let mut c = *iter.next().ok_or(IndexError::Damaged)?;
    used += 1;
    let mut value = usize::from(c & 0x7f);
    while c & 0x80 != 0 {
        if used >= 8 {
            return Err(IndexError::Damaged);
        }
        c = *iter.next().ok_or(IndexError::Damaged)?;
        used += 1;
        value = value
            .checked_add(1)
            .and_then(|v| v.checked_mul(128))
            .and_then(|v| v.checked_add(usize::from(c & 0x7f)))
            .ok_or(IndexError::Damaged)?;
    }
    Ok((value, used))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, version: u32, previous: &str) -> Vec<u8> {
        let mut e = vec![0u8; 40 + 20];
        let flags = name.len().min(0xfff) as u16;
        e.extend_from_slice(&flags.to_be_bytes());
        if version == 4 {
            let common = previous
                .bytes()
                .zip(name.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let strip = previous.len() - common;
            assert!(strip < 128);
            e.push(strip as u8);
            e.extend_from_slice(&name.as_bytes()[common..]);
            e.push(0);
        } else {
            e.extend_from_slice(name.as_bytes());
            let len = e.len();
            e.resize((len + 8) / 8 * 8, 0);
        }
        e
    }

    fn index(names: &[&str], version: u32) -> Vec<u8> {
        let mut bytes = b"DIRC".to_vec();
        bytes.extend_from_slice(&version.to_be_bytes());
        bytes.extend_from_slice(&(names.len() as u32).to_be_bytes());
        let mut previous = "";
        for name in names {
            bytes.extend(entry(name, version, previous));
            previous = name;
        }
        bytes.extend_from_slice(&[0u8; 20]);
        bytes
    }

    #[test]
    fn index_versions_list_the_same_paths() {
        let names = ["a.txt", "src/lib.rs", "src/main.rs", "src/sub/x.rs"];
        for version in [2, 3, 4] {
            let parsed = TrackedIndex::parse(&index(&names, version), 20, false).unwrap();
            assert_eq!(parsed.len(), 4, "v{version}");
            assert!(parsed.contains("src/sub/x.rs", false));
            assert!(parsed.contains_dir("src", false));
            assert!(parsed.contains_dir("src/sub", false));
            assert!(!parsed.contains_dir("sr", false));
            assert!(!parsed.contains("SRC/main.rs", false));
        }
        let folded = TrackedIndex::parse(&index(&names, 2), 20, true).unwrap();
        assert!(folded.contains("SRC/Main.rs", true));
    }

    #[test]
    fn damaged_indexes_are_refused_not_trusted() {
        let good = index(&["a", "b/c"], 2);
        assert_eq!(
            TrackedIndex::parse(b"nope", 20, false).unwrap_err(),
            IndexError::NotIndex
        );
        let mut v9 = good.clone();
        v9[7] = 9;
        assert_eq!(
            TrackedIndex::parse(&v9, 20, false).unwrap_err(),
            IndexError::Version(9)
        );
        for cut in [13, 40, 70, good.len() - 30] {
            assert!(
                TrackedIndex::parse(&good[..cut], 20, false).is_err(),
                "{cut}"
            );
        }
        let mut many = good.clone();
        many[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(
            TrackedIndex::parse(&many, 20, false).unwrap_err(),
            IndexError::TooLarge
        );
    }

    #[test]
    fn varints_follow_git() {
        assert_eq!(varint(&[0x05]).unwrap(), (5, 1));
        // 0x80 0x00 encodes 128 in Git's offset encoding.
        assert_eq!(varint(&[0x80, 0x00]).unwrap(), (128, 2));
        assert!(varint(&[0x80]).is_err());
        assert!(varint(&[0xff; 12]).is_err());
    }
}
