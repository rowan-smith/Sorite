//! On-disk state of managed installations: the layout, install
//! manifests, per-file records, the journal and the per tool-version
//! locks. Everything lives under the Sorite data and cache folders.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::model::{Arch, Os};

/// Manifest file inside each installation; written into the staging
/// folder before the atomic rename, so a folder without it was never
/// completed.
pub const MANIFEST: &str = ".sorite-install.toml";
/// Size and SHA-256 of every unpacked file, for repair.
pub const FILES: &str = ".sorite-files";
pub const MANIFEST_FORMAT: u32 = 1;
/// Largest manifest or journal entry read.
const MAX_RECORD_BYTES: u64 = 64 * 1024;
/// Largest file list read (about 200 000 files).
const MAX_FILES_BYTES: u64 = 32 * 1024 * 1024;

/// Where managed tools, their staging folders, locks, journal and the
/// download cache live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// `<data>/toolchains`: one folder per tool, then `<version>-<arch>`.
    pub root: PathBuf,
    /// Content-addressed downloads (`<sha256>`, `<sha256>.part`).
    pub cache: PathBuf,
    /// Folders an earlier Sorite used, when they are others: what is still
    /// there counts too (see [`super::relocate`]).
    pub(crate) former_root: Option<PathBuf>,
    pub(crate) former_cache: Option<PathBuf>,
}

impl Layout {
    pub fn new(root: impl Into<PathBuf>, cache: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            cache: cache.into(),
            former_root: None,
            former_cache: None,
        }
    }

    /// With the folders an earlier Sorite used.
    pub fn with_former(mut self, root: PathBuf, cache: PathBuf) -> Self {
        self.former_root = (root != self.root).then_some(root);
        self.former_cache = (cache != self.cache).then_some(cache);
        self
    }

    /// The earlier installations, as a layout of their own.
    pub fn former(&self) -> Option<Self> {
        let root = self.former_root.clone()?;
        root.is_dir().then(|| Self {
            root,
            cache: self.cache.clone(),
            former_root: None,
            former_cache: self.former_cache.clone(),
        })
    }

    pub fn install_dir(&self, key: &Key) -> PathBuf {
        self.root.join(&key.tool).join(key.folder())
    }

    pub(crate) fn staging(&self) -> PathBuf {
        self.root.join(".staging")
    }

    pub(crate) fn trash(&self) -> PathBuf {
        self.root.join(".trash")
    }

    pub(crate) fn journal(&self) -> PathBuf {
        self.root.join(".journal")
    }

    pub(crate) fn locks(&self) -> PathBuf {
        self.root.join(".locks")
    }

    pub fn cached(&self, sha256: &str) -> PathBuf {
        self.cache.join(sha256)
    }

    pub fn partial(&self, sha256: &str) -> PathBuf {
        self.cache.join(format!("{sha256}.part"))
    }
}

/// One installation's identity.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Key {
    pub tool: String,
    pub version: String,
    pub arch: Arch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub libc: Option<String>,
}

impl Key {
    /// `<version>-<arch>[-<libc>]`.
    pub fn folder(&self) -> String {
        match &self.libc {
            Some(l) => format!("{}-{}-{l}", self.version, self.arch.label()),
            None => format!("{}-{}", self.version, self.arch.label()),
        }
    }

    /// A file name for locks and journal entries.
    pub fn file_stem(&self) -> String {
        format!("{}-{}", self.tool, self.folder())
    }

    /// Tool ids, versions and libc names are catalogue data; still, a
    /// key never names a path outside its folder.
    pub fn is_safe(&self) -> bool {
        let ok = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
                && s != "."
                && s != ".."
        };
        ok(&self.tool) && ok(&self.version) && self.libc.as_deref().is_none_or(ok)
    }
}

/// Provenance of one installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub tool: String,
    pub version: String,
    pub os: Os,
    pub arch: Arch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub libc: Option<String>,
    /// Catalogue source id and the URL fetched.
    pub source: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub licence: String,
    /// What protected the download, as shown in the plan.
    pub verification: String,
    /// Seconds since the Unix epoch.
    pub installed_at: u64,
    /// The executables' folder, relative to the installation.
    pub bin: String,
    pub files: u64,
    pub bytes: u64,
}

impl Manifest {
    pub fn key(&self) -> Key {
        Key {
            tool: self.tool.clone(),
            version: self.version.clone(),
            arch: self.arch,
            libc: self.libc.clone(),
        }
    }

    pub fn read(install: &Path) -> Option<Self> {
        let text = read_bounded(&install.join(MANIFEST), MAX_RECORD_BYTES).ok()?;
        let m: Self = toml::from_str(&text).ok()?;
        (m.format == MANIFEST_FORMAT).then_some(m)
    }

    pub(crate) fn write(&self, install: &Path) -> io::Result<()> {
        let text = toml::to_string(self).map_err(io::Error::other)?;
        write_durably(&install.join(MANIFEST), text.as_bytes())
    }
}

/// One unpacked file: path relative to the installation (`/`), size, hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRecord {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

pub(crate) fn write_files(install: &Path, files: &[FileRecord]) -> io::Result<()> {
    let mut text = String::with_capacity(files.len() * 96);
    for f in files {
        text.push_str(&format!("{} {} {}\n", f.sha256, f.size, f.path));
    }
    write_durably(&install.join(FILES), text.as_bytes())
}

pub fn read_files(install: &Path) -> io::Result<Vec<FileRecord>> {
    let text = read_bounded(&install.join(FILES), MAX_FILES_BYTES)?;
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, ' ');
        let (Some(sha), Some(size), Some(path)) = (parts.next(), parts.next(), parts.next()) else {
            return Err(io::Error::other("damaged file list"));
        };
        out.push(FileRecord {
            path: path.to_owned(),
            size: size.parse().map_err(io::Error::other)?,
            sha256: sha.to_owned(),
        });
    }
    Ok(out)
}

/// What an operation was doing when it stopped; recovery reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "kebab-case")]
pub enum Journal {
    /// Downloading or verifying: the partial download is kept for resume.
    Fetching { sha256: String },
    /// Unpacking into a staging folder.
    Unpacking { staging: PathBuf },
    /// Moving the staging folder into place; a replaced installation
    /// was first moved to `previous`.
    Placing {
        staging: PathBuf,
        target: PathBuf,
        #[serde(default)]
        previous: Option<PathBuf>,
    },
    /// Removing: the installation was moved to `trash`.
    Removing { target: PathBuf, trash: PathBuf },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct JournalEntry {
    pub key: Key,
    #[serde(flatten)]
    pub stage: Journal,
}

pub(crate) fn journal_path(layout: &Layout, key: &Key) -> PathBuf {
    layout.journal().join(format!("{}.toml", key.file_stem()))
}

pub(crate) fn record(layout: &Layout, key: &Key, stage: Journal) -> io::Result<()> {
    fs::create_dir_all(layout.journal())?;
    let entry = JournalEntry {
        key: key.clone(),
        stage,
    };
    let text = toml::to_string(&entry).map_err(io::Error::other)?;
    write_durably(&journal_path(layout, key), text.as_bytes())
}

pub(crate) fn clear(layout: &Layout, key: &Key) {
    let _ = fs::remove_file(journal_path(layout, key));
    sync_dir(&layout.journal());
}

pub(crate) fn entries(layout: &Layout) -> Vec<(PathBuf, Option<JournalEntry>)> {
    let Ok(dir) = fs::read_dir(layout.journal()) else {
        return Vec::new();
    };
    dir.flatten()
        .take(4096)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .map(|p| {
            let entry = read_bounded(&p, MAX_RECORD_BYTES)
                .ok()
                .and_then(|t| toml::from_str(&t).ok());
            (p, entry)
        })
        .collect()
}

/// The lock of one tool-version, held for a whole operation, across
/// windows and processes (an OS file lock, released when dropped or
/// when the process dies).
#[derive(Debug)]
pub struct InstallLock {
    file: File,
}

/// Closing the file is not enough on Unix: a program started at the same
/// moment has a copy of it until it runs, and would keep the lock so long.
impl Drop for InstallLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

pub(crate) enum LockAttempt {
    Held(InstallLock),
    Busy,
}

pub(crate) fn try_lock(layout: &Layout, stem: &str) -> io::Result<LockAttempt> {
    fs::create_dir_all(layout.locks())?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(layout.locks().join(format!("{stem}.lock")))?;
    match file.try_lock() {
        Ok(()) => Ok(LockAttempt::Held(InstallLock { file })),
        Err(fs::TryLockError::WouldBlock) => Ok(LockAttempt::Busy),
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}

/// Wait for the lock, checking `stop` every 100 ms.
pub(crate) fn lock(
    layout: &Layout,
    stem: &str,
    stop: &dyn Fn() -> bool,
) -> io::Result<Option<InstallLock>> {
    loop {
        match try_lock(layout, stem)? {
            LockAttempt::Held(l) => return Ok(Some(l)),
            LockAttempt::Busy if stop() => return Ok(None),
            LockAttempt::Busy => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// Read a small text file (at most `max` bytes).
pub fn read_text(path: &Path, max: u64) -> io::Result<String> {
    read_bounded(path, max)
}

/// Write a small file durably (temporary file, flush, rename).
pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    write_durably(path, text.as_bytes())
}

pub(crate) fn read_bounded(path: &Path, max: u64) -> io::Result<String> {
    let file = File::open(path)?;
    let mut text = String::new();
    file.take(max + 1).read_to_string(&mut text)?;
    if text.len() as u64 > max {
        return Err(io::Error::other("file too large"));
    }
    Ok(text)
}

/// Write to a temporary file, flush it to disk, rename over `path`.
pub(crate) fn write_durably(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = unique_sibling(path, "tmp");
    let result = (|| {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    if let Some(parent) = path.parent() {
        sync_dir(parent);
    }
    result
}

/// `<path>.<pid>-<n>.<suffix>`: unique within and across processes.
pub(crate) fn unique_sibling(path: &Path, suffix: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{n}.{suffix}", std::process::id()));
    path.with_file_name(name)
}

/// Make a rename or removal inside `dir` durable (Unix; Windows has no
/// directory handles to flush).
pub(crate) fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Remove a folder tree; on Windows a scanner or indexer may hold a file
/// for a moment, so retry briefly.
pub(crate) fn remove_tree(path: &Path) -> io::Result<()> {
    let mut last = Ok(());
    for attempt in 0..5 {
        match fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => last = Err(e),
        }
        if !cfg!(windows) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100 << attempt));
    }
    last
}

/// Rename, retrying briefly on Windows (antivirus and indexers hold
/// freshly written files).
pub(crate) fn rename_retrying(from: &Path, to: &Path) -> io::Result<()> {
    let mut last = Ok(());
    for attempt in 0..6 {
        match fs::rename(from, to) {
            Ok(()) => {
                if let Some(p) = to.parent() {
                    sync_dir(p);
                }
                return Ok(());
            }
            Err(e) => last = Err(e),
        }
        if !cfg!(windows) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100 << attempt));
    }
    last
}
