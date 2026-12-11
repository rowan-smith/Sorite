//! A bounded, traversal-safe archive unpacker (tar.gz and zip). Archives
//! are unpacked, never run. Entry paths are checked component by
//! component; links may only point inside the destination and are made
//! after every regular file, so nothing is written through one; hard
//! links, devices and FIFOs are refused; set-user-ID, set-group-ID and
//! sticky bits are dropped. Phase 3 task 021 reuses it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use super::catalogue::Archive;
use super::store::FileRecord;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnpackLimits {
    pub max_entries: u64,
    /// Unpacked bytes in total.
    pub max_total_bytes: u64,
    pub max_entry_bytes: u64,
    /// Unpacked bytes per archive byte.
    pub max_ratio: u64,
    /// Bytes of one entry's path.
    pub max_path_len: usize,
    pub max_depth: usize,
}

impl Default for UnpackLimits {
    fn default() -> Self {
        Self {
            max_entries: 200_000,
            max_total_bytes: 8 << 30,
            max_entry_bytes: 2 << 30,
            max_ratio: 64,
            max_path_len: 1024,
            max_depth: 64,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnpackError {
    /// The archive breaks a rule (traversal, link escape, bomb…).
    Refused(String),
    Damaged(String),
    Io(String),
    Cancelled,
}

impl std::fmt::Display for UnpackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) => write!(f, "archive refused: {why}"),
            Self::Damaged(why) => write!(f, "archive damaged: {why}"),
            Self::Io(why) => write!(f, "could not unpack: {why}"),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

fn io_err(e: io::Error) -> UnpackError {
    UnpackError::Io(e.to_string())
}

#[derive(Debug, Default)]
pub struct Unpacked {
    pub files: Vec<FileRecord>,
    pub links: u64,
    pub bytes: u64,
}

struct Sink<'a> {
    dest: &'a Path,
    strip: usize,
    limits: UnpackLimits,
    archive_bytes: u64,
    cancel: &'a AtomicBool,
    entries: u64,
    out: Unpacked,
    links: Vec<(PathBuf, String)>,
    /// The links' paths below the destination, in the same order.
    link_rels: Vec<String>,
}

/// Unpack `archive` into the empty folder `dest`, dropping `strip`
/// leading path components.
pub fn unpack(
    archive: &Path,
    kind: Archive,
    strip: usize,
    dest: &Path,
    limits: UnpackLimits,
    cancel: &AtomicBool,
) -> Result<Unpacked, UnpackError> {
    let archive_bytes = fs::metadata(archive).map_err(io_err)?.len().max(1);
    fs::create_dir_all(dest).map_err(io_err)?;
    let mut sink = Sink {
        dest,
        strip,
        limits,
        archive_bytes,
        cancel,
        entries: 0,
        out: Unpacked::default(),
        links: Vec::new(),
        link_rels: Vec::new(),
    };
    match kind {
        Archive::TarGz => sink.tar(File::open(archive).map_err(io_err)?)?,
        Archive::Zip => sink.zip(File::open(archive).map_err(io_err)?)?,
    }
    sink.make_links()?;
    Ok(sink.out)
}

impl Sink<'_> {
    fn tar(&mut self, file: File) -> Result<(), UnpackError> {
        let gz = flate2::read::GzDecoder::new(io::BufReader::new(file));
        let mut tar = tar::Archive::new(gz);
        let entries = tar
            .entries()
            .map_err(|e| UnpackError::Damaged(e.to_string()))?;
        for entry in entries {
            let mut entry = entry.map_err(|e| UnpackError::Damaged(e.to_string()))?;
            let raw = entry.path_bytes().into_owned();
            let name = String::from_utf8(raw)
                .map_err(|_| UnpackError::Refused("a path is not UTF-8".into()))?;
            let mode = entry.header().mode().unwrap_or(0o644);
            let kind = entry.header().entry_type();
            use tar::EntryType as T;
            match kind {
                T::Regular | T::Continuous => {
                    let size = entry.header().size().unwrap_or(0);
                    self.file(&name, mode, size, &mut entry)?;
                }
                T::Directory => self.dir(&name)?,
                T::Symlink => {
                    let target = entry
                        .link_name_bytes()
                        .map(|b| String::from_utf8_lossy(&b).into_owned())
                        .ok_or_else(|| UnpackError::Damaged("link without target".into()))?;
                    self.link(&name, &target)?;
                }
                // PAX and GNU long-name headers are read by the tar crate.
                T::XGlobalHeader | T::XHeader | T::GNULongName | T::GNULongLink => {}
                T::Link => return Err(UnpackError::Refused(format!("{name}: hard links"))),
                _ => {
                    return Err(UnpackError::Refused(format!(
                        "{name}: special files (devices, FIFOs)"
                    )));
                }
            }
        }
        Ok(())
    }

    fn zip(&mut self, file: File) -> Result<(), UnpackError> {
        let mut zip = zip::ZipArchive::new(io::BufReader::new(file))
            .map_err(|e| UnpackError::Damaged(e.to_string()))?;
        if zip.len() as u64 > self.limits.max_entries {
            return Err(UnpackError::Refused("too many entries".into()));
        }
        for i in 0..zip.len() {
            let mut entry = zip
                .by_index(i)
                .map_err(|e| UnpackError::Damaged(e.to_string()))?;
            let name = entry
                .name()
                .map_err(|e| UnpackError::Damaged(e.to_string()))?
                .into_owned();
            let mode = entry.unix_mode().unwrap_or(0o644);
            if entry.is_dir() {
                self.dir(&name)?;
            } else if mode & 0o170000 == 0o120000 {
                let mut target = String::new();
                (&mut entry)
                    .take(4096)
                    .read_to_string(&mut target)
                    .map_err(|e| UnpackError::Damaged(e.to_string()))?;
                self.link(&name, &target)?;
            } else if mode & 0o170000 == 0 || mode & 0o170000 == 0o100000 {
                let size = entry.size();
                self.file(&name, mode, size, &mut entry)?;
            } else {
                return Err(UnpackError::Refused(format!("{name}: special files")));
            }
        }
        Ok(())
    }

    /// Check an entry name; `None` when stripping removes it entirely.
    fn target(&mut self, name: &str) -> Result<Option<(PathBuf, String)>, UnpackError> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(UnpackError::Cancelled);
        }
        self.entries += 1;
        if self.entries > self.limits.max_entries {
            return Err(UnpackError::Refused("too many entries".into()));
        }
        if name.len() > self.limits.max_path_len {
            return Err(UnpackError::Refused("a path is too long".into()));
        }
        if name.contains('\0') || name.contains('\\') || name.starts_with('/') {
            return Err(UnpackError::Refused(format!("{name}: not a relative path")));
        }
        let mut parts = Vec::new();
        for part in name.split('/') {
            match part {
                "" | "." => {}
                ".." => return Err(UnpackError::Refused(format!("{name}: leaves the folder"))),
                p if p.contains(':') => {
                    return Err(UnpackError::Refused(format!(
                        "{name}: drive or stream name"
                    )));
                }
                p => parts.push(p),
            }
        }
        if parts.len() > self.limits.max_depth {
            return Err(UnpackError::Refused(format!("{name}: too deep")));
        }
        if parts.len() <= self.strip {
            return Ok(None);
        }
        let rel = parts[self.strip..].join("/");
        let mut path = self.dest.to_path_buf();
        for p in &parts[self.strip..] {
            path.push(p);
        }
        // `Path` agrees that nothing leaves the destination.
        if path.strip_prefix(self.dest).map_or(true, |r| {
            r.components().any(|c| !matches!(c, Component::Normal(_)))
        }) {
            return Err(UnpackError::Refused(format!("{name}: leaves the folder")));
        }
        Ok(Some((path, rel)))
    }

    fn dir(&mut self, name: &str) -> Result<(), UnpackError> {
        if let Some((path, _)) = self.target(name)? {
            fs::create_dir_all(path).map_err(io_err)?;
        }
        Ok(())
    }

    fn file(
        &mut self,
        name: &str,
        mode: u32,
        size: u64,
        reader: &mut dyn Read,
    ) -> Result<(), UnpackError> {
        let Some((path, rel)) = self.target(name)? else {
            return Ok(());
        };
        if size > self.limits.max_entry_bytes {
            return Err(UnpackError::Refused(format!("{name}: entry too large")));
        }
        let budget = self
            .limits
            .max_total_bytes
            .min(self.archive_bytes.saturating_mul(self.limits.max_ratio));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_err)?;
        }
        if fs::symlink_metadata(&path).is_ok() {
            return Err(UnpackError::Refused(format!("{name}: appears twice")));
        }
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(io_err)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut written = 0u64;
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(UnpackError::Cancelled);
            }
            let n = reader
                .read(&mut buf)
                .map_err(|e| UnpackError::Damaged(e.to_string()))?;
            if n == 0 {
                break;
            }
            written += n as u64;
            // The header's size is not trusted: count what comes out.
            if written > self.limits.max_entry_bytes {
                return Err(UnpackError::Refused(format!("{name}: entry too large")));
            }
            if self.out.bytes + written > budget {
                return Err(UnpackError::Refused(
                    "expands beyond the allowed size (archive bomb?)".into(),
                ));
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(io_err)?;
        }
        out.flush().map_err(io_err)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Owner read/write; execute bits as archived; no set-ID,
            // sticky or group/other write bits.
            let perm = 0o644 | (mode & 0o111);
            out.set_permissions(fs::Permissions::from_mode(perm))
                .map_err(io_err)?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        self.out.bytes += written;
        self.out.files.push(FileRecord {
            path: rel,
            size: written,
            sha256: format!("{:x}", hash.finalize()),
        });
        Ok(())
    }

    fn link(&mut self, name: &str, target: &str) -> Result<(), UnpackError> {
        let Some((path, rel)) = self.target(name)? else {
            return Ok(());
        };
        if target.is_empty() || target.starts_with('/') || target.contains(['\\', '\0', ':']) {
            return Err(UnpackError::Refused(format!(
                "{name}: link leaves the folder"
            )));
        }
        // Resolve lexically from the link's folder; never above the root.
        let mut depth: Vec<&str> = rel.split('/').collect();
        depth.pop();
        for part in target.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if depth.pop().is_none() {
                        return Err(UnpackError::Refused(format!(
                            "{name}: link leaves the folder"
                        )));
                    }
                }
                p => depth.push(p),
            }
        }
        self.out.links += 1;
        self.links.push((path, target.to_owned()));
        self.link_rels.push(rel);
        Ok(())
    }

    /// Each link was checked on its own, lexically. Chains can still leave
    /// the folder (`a -> .`, then `a/l -> ..`; or `l1 -> ..` inside `x`,
    /// then `x/l2 -> l1/../..`), so a link may neither sit below another
    /// link nor resolve through one. Checked before any link is made.
    fn check_link_chains(&self) -> Result<(), UnpackError> {
        let links: std::collections::HashSet<&str> =
            self.link_rels.iter().map(String::as_str).collect();
        for (rel, (_, target)) in self.link_rels.iter().zip(&self.links) {
            let mut at: Vec<&str> = rel.split('/').collect();
            at.pop();
            for i in 1..=at.len() {
                if links.contains(at[..i].join("/").as_str()) {
                    return Err(UnpackError::Refused(format!("{rel}: link below a link")));
                }
            }
            for part in target.split('/') {
                match part {
                    "" | "." => {}
                    ".." => {
                        at.pop();
                    }
                    p => {
                        at.push(p);
                        if links.contains(at.join("/").as_str()) {
                            return Err(UnpackError::Refused(format!(
                                "{rel}: link through another link"
                            )));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Links are made last: no file was written through one.
    fn make_links(&mut self) -> Result<(), UnpackError> {
        self.check_link_chains()?;
        #[cfg(not(unix))]
        if !self.links.is_empty() {
            return Err(UnpackError::Refused(
                "symbolic links are not unpacked on Windows".into(),
            ));
        }
        for (path, target) in std::mem::take(&mut self.links) {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(io_err)?;
            }
            if fs::symlink_metadata(&path).is_ok() {
                return Err(UnpackError::Refused(format!(
                    "{}: appears twice",
                    path.display()
                )));
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &path).map_err(io_err)?;
            #[cfg(not(unix))]
            let _ = target;
        }
        // A link may sit above a later entry's folder (`a -> b`, then
        // `a/x`): every unpacked path must still be inside without links.
        for f in &self.out.files {
            let mut at = self.dest.to_path_buf();
            let parts: Vec<&str> = f.path.split('/').collect();
            for p in &parts[..parts.len() - 1] {
                at.push(p);
                if fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
                    return Err(UnpackError::Refused(format!(
                        "{}: written below a link",
                        f.path
                    )));
                }
            }
        }
        Ok(())
    }
}
