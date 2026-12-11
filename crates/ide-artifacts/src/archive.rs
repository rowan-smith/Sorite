//! Bounded reading of ZIP archives (JAR, NuGet, wheel, VSIX, …) from
//! memory. Nothing is extracted to disk: entry names are only checked and
//! shown, so a name that climbs out of its folder can do no harm, and is
//! flagged. The entry count is read from the end record before the
//! directory is parsed; every expansion is counted against the entry, the
//! ratio and the whole-inspection limits as it is read.

use std::io::{Cursor, Read};

use crate::model::{ArtifactError, Budget};

/// One archive member, as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub index: usize,
    /// The stored name, decoded leniently (shown, never used as a path).
    pub raw_name: String,
    /// The name as a safe relative path with `/` separators, or `None`
    /// when it is absolute, climbs out (`..`), or has control characters.
    pub path: Option<String>,
    pub is_dir: bool,
    /// Size the archive declares (not trusted).
    pub size: u64,
    pub compressed: u64,
    /// Why the entry cannot be opened, when it cannot.
    pub problem: Option<String>,
}

/// Separator of nested archive keys (`lib/a.jar!/META-INF/MANIFEST.MF`).
pub const NESTED: &str = "!/";

/// The number of entries the end-of-central-directory record declares,
/// following the ZIP64 locator when there is one. Read before the
/// directory is parsed, so a huge count is refused without allocating.
pub fn declared_entries(bytes: &[u8]) -> Result<u64, ArtifactError> {
    const EOCD: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
    const LOCATOR: [u8; 4] = [0x50, 0x4b, 0x06, 0x07];
    const ZIP64: [u8; 4] = [0x50, 0x4b, 0x06, 0x06];
    let malformed = || ArtifactError::Malformed("no ZIP end record".into());
    if bytes.len() < 22 {
        return Err(malformed());
    }
    // The end record is the last 22 bytes plus a comment of up to 64 KiB.
    let floor = bytes.len().saturating_sub(22 + 0xFFFF);
    let at = (floor..=bytes.len() - 22)
        .rev()
        .find(|&i| bytes[i..i + 4] == EOCD)
        .ok_or_else(malformed)?;
    let u16_at = |i: usize| {
        bytes
            .get(i..i + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    let total = u16_at(at + 10).ok_or_else(malformed)?;
    if total != 0xFFFF {
        return Ok(u64::from(total));
    }
    // ZIP64: the locator sits just before the end record.
    let locator = at.checked_sub(20).ok_or_else(malformed)?;
    if bytes[locator..locator + 4] != LOCATOR {
        return Ok(u64::from(total));
    }
    let offset = bytes
        .get(locator + 8..locator + 16)
        .map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")))
        .ok_or_else(malformed)?;
    let offset = usize::try_from(offset).map_err(|_| malformed())?;
    if bytes.get(offset..offset + 4) != Some(&ZIP64[..]) {
        return Err(ArtifactError::Malformed("damaged ZIP64 end record".into()));
    }
    bytes
        .get(offset + 32..offset + 40)
        .map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")))
        .ok_or_else(|| ArtifactError::Malformed("damaged ZIP64 end record".into()))
}

/// The safe relative form of an entry name, or why there is none.
pub fn safe_path(name: &str) -> Result<String, &'static str> {
    if name.is_empty() {
        return Err("empty name");
    }
    if name.chars().any(|c| c.is_control()) {
        return Err("control characters in the name");
    }
    if name.contains('\\') {
        return Err("backslashes in the name");
    }
    if name.starts_with('/') || name.as_bytes().get(1) == Some(&b':') {
        return Err("an absolute path");
    }
    if name.contains(NESTED) {
        return Err("`!/` in the name");
    }
    let mut parts = Vec::new();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err("a path that climbs out of the archive (`..`)"),
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return Err("empty name");
    }
    Ok(parts.join("/"))
}

/// An archive opened from memory, with its entries listed.
pub struct Archive<'a> {
    zip: zip::ZipArchive<Cursor<&'a [u8]>>,
    pub entries: Vec<Entry>,
}

impl std::fmt::Debug for Archive<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Archive")
            .field("entries", &self.entries.len())
            .finish()
    }
}

impl<'a> Archive<'a> {
    pub fn open(bytes: &'a [u8], budget: &Budget) -> Result<Self, ArtifactError> {
        budget.check()?;
        let declared = declared_entries(bytes)?;
        if declared > budget.limits.max_entries {
            return Err(ArtifactError::Limit(format!(
                "the archive declares {declared} entries; at most {} are read",
                budget.limits.max_entries
            )));
        }
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| ArtifactError::Malformed(e.to_string()))?;
        if zip.len() as u64 > budget.limits.max_entries {
            return Err(ArtifactError::Limit(format!(
                "the archive has {} entries; at most {} are read",
                zip.len(),
                budget.limits.max_entries
            )));
        }
        let mut entries = Vec::with_capacity(zip.len());
        let mut seen = std::collections::HashSet::new();
        for index in 0..zip.len() {
            if index % 256 == 0 {
                budget.check()?;
            }
            let file = match zip.by_index_raw(index) {
                Ok(f) => f,
                Err(e) => {
                    entries.push(Entry {
                        index,
                        raw_name: format!("#{index}"),
                        path: None,
                        is_dir: false,
                        size: 0,
                        compressed: 0,
                        problem: Some(format!("unreadable entry: {e}")),
                    });
                    continue;
                }
            };
            let raw_name = String::from_utf8_lossy(file.name_raw()).into_owned();
            let is_dir = file.is_dir();
            let (path, mut problem) = match safe_path(&raw_name) {
                Ok(p) => (Some(p), None),
                Err(why) => (None, Some(format!("not opened: {why}"))),
            };
            if let Some(p) = &path
                && !is_dir
                && !seen.insert(p.clone())
            {
                problem = Some("not opened: another entry has the same name".into());
            }
            if file.encrypted() {
                problem = Some("not opened: encrypted".into());
            }
            entries.push(Entry {
                index,
                raw_name,
                path,
                is_dir,
                size: file.size(),
                compressed: file.compressed_size(),
                problem,
            });
        }
        Ok(Self { zip, entries })
    }

    /// The entry with this safe path (not a folder, not refused).
    pub fn find(&self, path: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| !e.is_dir && e.problem.is_none() && e.path.as_deref() == Some(path))
    }

    /// Read one entry's expanded bytes, counting them against the entry,
    /// ratio and total limits (`expanded` accumulates over a call).
    pub fn read(
        &mut self,
        index: usize,
        budget: &Budget,
        expanded: &mut u64,
    ) -> Result<Vec<u8>, ArtifactError> {
        let entry = self
            .entries
            .get(index)
            .ok_or_else(|| ArtifactError::NotFound(format!("entry {index}")))?;
        if let Some(problem) = &entry.problem {
            return Err(ArtifactError::Unsupported(problem.clone()));
        }
        let compressed = entry.compressed.max(1);
        let limits = budget.limits;
        let mut file = self.zip.by_index(index).map_err(|e| match e {
            zip::result::ZipError::UnsupportedArchive(why) => {
                ArtifactError::Unsupported(why.to_string())
            }
            e => ArtifactError::Malformed(e.to_string()),
        })?;
        let mut out = Vec::new();
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            budget.check()?;
            let n = file
                .read(&mut chunk)
                .map_err(|e| ArtifactError::Malformed(e.to_string()))?;
            if n == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..n]);
            *expanded += n as u64;
            let len = out.len() as u64;
            if len > limits.max_entry_bytes {
                return Err(ArtifactError::Limit(format!(
                    "an entry expands past {} bytes",
                    limits.max_entry_bytes
                )));
            }
            // Small entries may compress very well; the ratio applies past
            // 1 MiB.
            if len > 1024 * 1024 && len / compressed > limits.max_ratio {
                return Err(ArtifactError::Limit(format!(
                    "an entry expands more than {} times its stored size",
                    limits.max_ratio
                )));
            }
            if *expanded > limits.max_expanded_bytes {
                return Err(ArtifactError::Limit(format!(
                    "the archive expands past {} bytes in total",
                    limits.max_expanded_bytes
                )));
            }
        }
        Ok(out)
    }
}
