//! Safe file reads and writes for documents and configuration.
//!
//! Policy (see `docs/docs/architecture/security.md`):
//! - Reads open the path without following a final symbolic link, check
//!   that the opened handle is a regular file, read at most `limit + 1`
//!   bytes and fail if the file changed or was replaced during the read.
//! - Saves go to a pinned, already resolved path. A target or parent that
//!   became a symbolic link is refused. Data is written to an exclusively
//!   created, randomly named temporary file in the same directory, flushed
//!   and published by an atomic rename. There is no remove-then-rename
//!   fallback.
//! - The version on disk is checked against the versions the caller allows
//!   immediately before publishing. On Linux, the publish itself is an
//!   atomic exchange, and the displaced file is verified afterwards; a
//!   mismatch is exchanged back. Elsewhere a portable rename is not a
//!   compare-and-swap: a non-cooperating writer can still slip in between
//!   the final check and the rename.

use std::fs::{self, File, Metadata};
use std::hash::Hasher;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::SystemTime;

/// What we know about one version of a file on disk.
///
/// Equality of content is decided by length and a 64-bit content hash; the
/// metadata fields make cheap polling possible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint {
    pub len: u64,
    pub modified: Option<SystemTime>,
    /// Status-change time (Unix `ctime`): cannot be set by ordinary writers,
    /// so restoring `mtime` after an edit is still noticed.
    changed: Option<(i64, i64)>,
    /// Device and inode (Unix only).
    identity: Option<(u64, u64)>,
    content: u64,
    /// When this version was read. A file modified shortly before can be
    /// changed again within the same timestamp tick, so metadata alone
    /// cannot prove it unchanged ("racily clean").
    observed: SystemTime,
}

/// How long after a modification metadata is not trusted on its own.
/// Covers coarse timestamp granularity (FAT: 2 s; NTFS updates are often
/// clock-tick based).
const RACY_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

impl Fingerprint {
    fn from_metadata(meta: &Metadata, bytes: &[u8]) -> Self {
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            changed: status_changed(meta),
            identity: identity(meta),
            content: content_hash(bytes),
            observed: SystemTime::now(),
        }
    }

    /// Whether this version was read so soon after its last modification
    /// that a further same-size write could share its timestamp.
    fn racy(&self) -> bool {
        match self.modified {
            Some(modified) => self
                .observed
                .duration_since(modified)
                .map_or(true, |age| age < RACY_WINDOW),
            None => true,
        }
    }

    /// Length and content hash: identifies the bytes, not the file.
    pub(crate) fn content_id(&self) -> (u64, u64) {
        (self.len, self.content)
    }

    /// Same bytes, regardless of where or when they were written.
    pub fn same_content(&self, other: &Self) -> bool {
        self.len == other.len && self.content == other.content
    }

    /// Cheap check used while polling: unchanged metadata means unchanged
    /// file for cooperating writers.
    fn same_metadata(&self, meta: &Metadata) -> bool {
        self.len == meta.len()
            && self.modified == meta.modified().ok()
            && self.changed == status_changed(meta)
            && self.identity == identity(meta)
    }
}

/// A version of a path on disk that a save may replace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalVersion {
    Present(Fingerprint),
    Missing,
}

impl ExternalVersion {
    fn matches(&self, other: &ExternalVersion) -> bool {
        match (self, other) {
            (Self::Missing, Self::Missing) => true,
            (Self::Present(a), Self::Present(b)) => a.same_content(b),
            _ => false,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ReadError {
    #[error("file not found")]
    NotFound,
    #[error("permission denied")]
    PermissionDenied,
    #[error("is a symbolic link")]
    Symlink,
    #[error("is a {0}, not a regular file")]
    NotRegular(&'static str),
    #[error("is larger than the {limit} byte limit")]
    TooLarge { size: u64, limit: usize },
    #[error("changed while it was being read; try again")]
    ChangedDuringRead,
    #[error("{0}")]
    Io(io::Error),
}

impl From<io::Error> for ReadError {
    fn from(err: io::Error) -> Self {
        match err.kind() {
            io::ErrorKind::NotFound => Self::NotFound,
            io::ErrorKind::PermissionDenied => Self::PermissionDenied,
            _ => Self::Io(err),
        }
    }
}

/// Read a regular file of at most `limit` bytes.
pub(crate) fn read_bounded(path: &Path, limit: usize) -> Result<(Vec<u8>, Fingerprint), ReadError> {
    read_bounded_with(path, limit, || {})
}

/// `after_open` runs between opening the handle and reading it, so tests
/// can change the file at the worst moment.
fn read_bounded_with(
    path: &Path,
    limit: usize,
    after_open: impl FnOnce(),
) -> Result<(Vec<u8>, Fingerprint), ReadError> {
    let file = open_no_follow(path)?;
    let before = file.metadata()?;
    check_regular(&before)?;
    let limit_u64 = u64::try_from(limit).unwrap_or(u64::MAX);
    if before.len() > limit_u64 {
        return Err(ReadError::TooLarge {
            size: before.len(),
            limit,
        });
    }
    after_open();
    let capacity = usize::try_from(before.len()).unwrap_or(limit).min(limit);
    let mut bytes = Vec::with_capacity(capacity.saturating_add(1));
    (&file)
        .take(limit_u64.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(ReadError::TooLarge {
            size: bytes.len() as u64,
            limit,
        });
    }
    let after = file.metadata()?;
    if bytes.len() as u64 != after.len()
        || before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
        || status_changed(&before) != status_changed(&after)
    {
        return Err(ReadError::ChangedDuringRead);
    }
    // The path must still name the file we read.
    match fs::symlink_metadata(path) {
        Ok(at_path) if identity(&at_path) == identity(&after) && at_path.is_file() => {}
        Ok(_) => return Err(ReadError::ChangedDuringRead),
        Err(err) => return Err(err.into()),
    }
    let fingerprint = Fingerprint::from_metadata(&after, &bytes);
    Ok((bytes, fingerprint))
}

/// The version currently at `path`, compared by full content.
pub(crate) fn observe(path: &Path, limit: usize) -> Result<ExternalVersion, ReadError> {
    match read_bounded(path, limit) {
        Ok((_, fingerprint)) => Ok(ExternalVersion::Present(fingerprint)),
        Err(ReadError::NotFound) => Ok(ExternalVersion::Missing),
        Err(err) => Err(err),
    }
}

/// Result of polling a path against the last known version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Probe {
    Unchanged,
    /// Metadata changed but the content did not (e.g. `touch`).
    Refreshed(Fingerprint),
    Modified(Option<Fingerprint>),
    Deleted,
    /// Now a symbolic link, directory or special file.
    Replaced,
    Inaccessible(String),
}

/// Poll `path`. Reads content only when metadata changed.
pub(crate) fn probe(path: &Path, known: &Fingerprint, limit: usize) -> Probe {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Probe::Deleted,
        Err(err) => return Probe::Inaccessible(describe(&err)),
        Ok(meta) if !meta.is_file() => return Probe::Replaced,
        Ok(meta) if known.same_metadata(&meta) && !known.racy() => return Probe::Unchanged,
        Ok(_) => {}
    }
    match read_bounded(path, limit) {
        // Equal content: record the newer metadata, unless it is itself
        // too recent to rely on (then keep checking content).
        Ok((_, current)) if current.same_content(known) => {
            if current.racy() && known.racy() {
                Probe::Unchanged
            } else {
                Probe::Refreshed(current)
            }
        }
        Ok((_, current)) => Probe::Modified(Some(current)),
        Err(ReadError::NotFound) => Probe::Deleted,
        Err(ReadError::Symlink | ReadError::NotRegular(_)) => Probe::Replaced,
        Err(ReadError::TooLarge { .. }) => Probe::Modified(None),
        // Try again on the next poll.
        Err(ReadError::ChangedDuringRead) => Probe::Unchanged,
        Err(err @ (ReadError::PermissionDenied | ReadError::Io(_))) => {
            Probe::Inaccessible(err.to_string())
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum WriteError {
    /// The file on disk is not a version the caller allowed.
    #[error("changed on disk")]
    Conflict(Option<ExternalVersion>),
    /// Saving would follow a link or change ownership; refused.
    #[error("{0}")]
    Unsafe(String),
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// Atomically replace (or create) the resolved file `path` with `bytes`,
/// provided the version on disk matches one of `allowed`.
pub(crate) fn save_checked(
    path: &Path,
    bytes: &[u8],
    allowed: &[ExternalVersion],
    limit: usize,
) -> Result<Fingerprint, WriteError> {
    save_checked_with(path, bytes, allowed, limit, |_| Ok(()))
}

/// `before_publish` runs after the temporary file is complete and before it
/// replaces the target, so tests can inject failures and races.
fn save_checked_with(
    path: &Path,
    bytes: &[u8],
    allowed: &[ExternalVersion],
    limit: usize,
    before_publish: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<Fingerprint, WriteError> {
    let parent = check_parent(path)?;
    let current = match observe(path, limit) {
        Ok(version) => version,
        Err(ReadError::Symlink) => {
            return Err(WriteError::Unsafe(
                "the file is now a symbolic link; refusing to write through it".into(),
            ));
        }
        Err(ReadError::NotRegular(kind)) => {
            return Err(WriteError::Unsafe(format!(
                "the path is now a {kind}; refusing to replace it"
            )));
        }
        Err(ReadError::TooLarge { .. } | ReadError::ChangedDuringRead) => {
            return Err(WriteError::Conflict(None));
        }
        Err(ReadError::NotFound) => ExternalVersion::Missing,
        Err(ReadError::PermissionDenied) => {
            return Err(WriteError::Io(io::Error::from(
                io::ErrorKind::PermissionDenied,
            )));
        }
        Err(ReadError::Io(err)) => return Err(WriteError::Io(err)),
    };
    if !allowed.iter().any(|a| a.matches(&current)) {
        return Err(WriteError::Conflict(Some(current)));
    }

    let name = path
        .file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
    // Exclusive creation (O_EXCL / CREATE_NEW) with a random name and
    // owner-only permissions: never follows or reuses an existing entry.
    let mut temp = tempfile::Builder::new()
        .prefix(&format!(".{name}."))
        .suffix(".axiom-save")
        .rand_bytes(12)
        .tempfile_in(parent)?;
    temp.as_file_mut().write_all(bytes)?;
    if let ExternalVersion::Present(_) = current {
        let target_meta = fs::symlink_metadata(path)?;
        preserve_metadata(temp.as_file(), &target_meta)?;
    }
    temp.as_file().sync_all()?;
    before_publish(path)?;

    let file = match current {
        ExternalVersion::Missing => {
            // Never clobber a file created since the check.
            temp.persist_noclobber(path).map_err(|err| {
                if err.error.kind() == io::ErrorKind::AlreadyExists {
                    WriteError::Conflict(observe(path, limit).ok())
                } else {
                    WriteError::Io(err.error)
                }
            })?
        }
        ExternalVersion::Present(expected) => publish_replace(temp, path, &expected, limit)?,
    };
    sync_dir(parent);
    let meta = file.metadata()?;
    Ok(Fingerprint::from_metadata(&meta, bytes))
}

/// Linux: swap the files atomically, then verify what was displaced.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn publish_replace(
    temp: tempfile::NamedTempFile,
    path: &Path,
    expected: &Fingerprint,
    limit: usize,
) -> Result<File, WriteError> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;
    // Handle to our new file; after the exchange it lives at `path`.
    let published = temp.as_file().try_clone()?;
    match renameat_with(CWD, temp.path(), CWD, path, RenameFlags::EXCHANGE) {
        Ok(()) => {}
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => {
            // Filesystem without exchange support: portable path.
            return publish_rename(temp, path, expected);
        }
        Err(err) => return Err(WriteError::Io(err.into())),
    }
    // `temp.path()` now holds the file that was at `path`.
    let displaced = match read_bounded(temp.path(), limit) {
        Ok((_, fingerprint)) => Some(fingerprint),
        Err(_) => None,
    };
    if displaced.is_some_and(|d| d.same_content(expected)) {
        // Dropping `temp` removes the displaced old version.
        drop(temp);
        return Ok(published);
    }
    // Someone wrote in between: put their version back.
    if let Err(err) = renameat_with(CWD, temp.path(), CWD, path, RenameFlags::EXCHANGE) {
        let kept = temp.into_temp_path().keep().ok();
        return Err(WriteError::Io(io::Error::other(format!(
            "a concurrent change was detected and could not be restored ({err}); \
             the other version is at {}",
            kept.map_or_else(|| "an unknown path".into(), |p| p.display().to_string())
        ))));
    }
    Err(WriteError::Conflict(
        displaced.map(ExternalVersion::Present),
    ))
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn publish_replace(
    temp: tempfile::NamedTempFile,
    path: &Path,
    expected: &Fingerprint,
    _limit: usize,
) -> Result<File, WriteError> {
    publish_rename(temp, path, expected)
}

/// Portable publish: recheck metadata, then rename over the target.
fn publish_rename(
    temp: tempfile::NamedTempFile,
    path: &Path,
    expected: &Fingerprint,
) -> Result<File, WriteError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && expected.same_metadata(&meta) => {}
        _ => return Err(WriteError::Conflict(None)),
    }
    temp.persist(path).map_err(|err| WriteError::Io(err.error))
}

/// Replace a file the application owns (configuration, trust store) with
/// an exclusively created temporary file and an atomic rename.
pub(crate) fn replace_owned_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::Builder::new()
        .prefix(".axiom-")
        .suffix(".tmp")
        .tempfile_in(parent)?;
    temp.as_file_mut().write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|err| err.error)?;
    sync_dir(parent);
    Ok(())
}

fn check_parent(path: &Path) -> Result<&Path, WriteError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| WriteError::Unsafe("path has no parent directory".into()))?;
    let resolved = crate::workspace::canonicalize(parent)?;
    if resolved != parent {
        return Err(WriteError::Unsafe(format!(
            "the folder now resolves to {}; refusing to follow a changed link",
            resolved.display()
        )));
    }
    Ok(parent)
}

#[cfg(unix)]
fn preserve_metadata(temp: &File, target: &Metadata) -> Result<(), WriteError> {
    use std::os::unix::fs::MetadataExt;
    let ours = temp.metadata()?;
    if ours.uid() != target.uid() || ours.gid() != target.gid() {
        // Changing the owner needs privileges; changing the group needs
        // membership. Fail closed rather than silently change ownership.
        std::os::unix::fs::fchown(temp, Some(target.uid()), Some(target.gid())).map_err(|err| {
            WriteError::Unsafe(format!(
                "cannot keep the file's owner and group ({err}); save a copy instead"
            ))
        })?;
    }
    // After chown, which may clear set-id bits.
    temp.set_permissions(target.permissions())?;
    Ok(())
}

#[cfg(not(unix))]
fn preserve_metadata(temp: &File, target: &Metadata) -> Result<(), WriteError> {
    temp.set_permissions(target.permissions())?;
    Ok(())
}

#[cfg(unix)]
fn sync_dir(dir: &Path) {
    if let Err(err) = File::open(dir).and_then(|d| d.sync_all()) {
        log::warn!("could not flush directory {}: {err}", dir.display());
    }
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) {}

#[cfg(unix)]
fn open_no_follow(path: &Path) -> Result<File, ReadError> {
    use rustix::fs::{Mode, OFlags};
    use rustix::io::Errno;
    // NONBLOCK: opening a FIFO must not wait for a writer.
    let flags =
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY;
    match rustix::fs::open(path, flags, Mode::empty()) {
        Ok(fd) => Ok(File::from(fd)),
        // Linux/macOS report ELOOP, FreeBSD EMLINK.
        Err(Errno::LOOP | Errno::MLINK) => Err(ReadError::Symlink),
        Err(err) => Err(io::Error::from(err).into()),
    }
}

#[cfg(windows)]
fn open_no_follow(path: &Path) -> Result<File, ReadError> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => file,
        // Windows refuses to open a directory as a file ("access denied").
        // Report what the path is rather than a permission problem.
        Err(err) => match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_dir() => return Err(ReadError::NotRegular("directory")),
            _ => return Err(err.into()),
        },
    };
    if file.metadata()?.file_type().is_symlink() {
        return Err(ReadError::Symlink);
    }
    Ok(file)
}

/// Open a regular file without following a final link (non-Unix users of
/// [`crate::workspace_fs`]).
#[cfg(not(unix))]
pub(crate) fn open_no_follow_file(path: &Path) -> Result<File, ReadError> {
    let file = open_no_follow(path)?;
    check_regular(&file.metadata()?)?;
    Ok(file)
}

#[cfg(not(any(unix, windows)))]
fn open_no_follow(path: &Path) -> Result<File, ReadError> {
    Ok(File::open(path)?)
}

fn check_regular(meta: &Metadata) -> Result<(), ReadError> {
    let file_type = meta.file_type();
    if file_type.is_file() {
        return Ok(());
    }
    if file_type.is_symlink() {
        return Err(ReadError::Symlink);
    }
    if file_type.is_dir() {
        return Err(ReadError::NotRegular("directory"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        if file_type.is_fifo() {
            return Err(ReadError::NotRegular("named pipe"));
        }
        if file_type.is_socket() {
            return Err(ReadError::NotRegular("socket"));
        }
        if file_type.is_char_device() || file_type.is_block_device() {
            return Err(ReadError::NotRegular("device"));
        }
    }
    Err(ReadError::NotRegular("special file"))
}

#[cfg(unix)]
fn identity(meta: &Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn identity(_meta: &Metadata) -> Option<(u64, u64)> {
    None
}

#[cfg(unix)]
pub(crate) fn status_changed(meta: &Metadata) -> Option<(i64, i64)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.ctime(), meta.ctime_nsec()))
}

#[cfg(not(unix))]
pub(crate) fn status_changed(_meta: &Metadata) -> Option<(i64, i64)> {
    None
}

fn content_hash(bytes: &[u8]) -> u64 {
    // SipHash with fixed keys: stable within a process, not cryptographic.
    #[allow(deprecated)]
    let mut hasher = std::hash::SipHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

pub(crate) fn describe(err: &io::Error) -> String {
    match err.kind() {
        io::ErrorKind::PermissionDenied => "permission denied".into(),
        io::ErrorKind::NotFound => "file not found".into(),
        _ => err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temporary folder addressed by its canonical path. Saves require
    /// pinned (canonical) paths, as the session passes them; on macOS the
    /// temp folder sits under the `/var` → `/private/var` link.
    struct CanonicalDir {
        _dir: tempfile::TempDir,
        path: std::path::PathBuf,
    }

    impl CanonicalDir {
        fn path(&self) -> &Path {
            &self.path
        }
    }

    fn canonical_tempdir() -> CanonicalDir {
        let dir = tempfile::tempdir().unwrap();
        let path = crate::workspace::canonicalize(dir.path()).unwrap();
        CanonicalDir { _dir: dir, path }
    }

    const LIMIT: usize = 1024;

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn present(path: &Path) -> ExternalVersion {
        observe(path, LIMIT).unwrap()
    }

    #[test]
    fn reads_regular_files_and_rejects_directories() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "hello").unwrap();
        let (bytes, fingerprint) = read_bounded(&path, LIMIT).unwrap();
        assert_eq!(bytes, b"hello");
        assert_eq!(fingerprint.len, 5);
        assert!(matches!(
            read_bounded(dir.path(), LIMIT),
            Err(ReadError::NotRegular("directory"))
        ));
        assert!(matches!(
            read_bounded(&dir.path().join("missing"), LIMIT),
            Err(ReadError::NotFound)
        ));
    }

    #[test]
    fn read_limit_is_enforced_with_a_tiny_limit() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "0123456789abc").unwrap();
        assert!(matches!(
            read_bounded(&path, 10),
            Err(ReadError::TooLarge {
                size: 13,
                limit: 10
            })
        ));
        assert!(read_bounded(&path, 13).is_ok());
    }

    #[test]
    fn file_growing_during_read_is_rejected() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "12345").unwrap();
        // Grows past the limit after the size check.
        let grow_big = || {
            let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
            f.write_all(&[b'x'; 20]).unwrap();
        };
        assert!(matches!(
            read_bounded_with(&path, 10, grow_big),
            Err(ReadError::TooLarge { .. })
        ));
        fs::write(&path, "12345").unwrap();
        // Grows within the limit: still a torn read.
        let grow_small = || {
            let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
            f.write_all(b"67").unwrap();
        };
        assert!(matches!(
            read_bounded_with(&path, 10, grow_small),
            Err(ReadError::ChangedDuringRead)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn file_replaced_during_read_is_rejected() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        let other = dir.path().join("b.txt");
        fs::write(&path, "12345").unwrap();
        fs::write(&other, "12345").unwrap();
        let replace = || fs::rename(&other, &path).unwrap();
        assert!(matches!(
            read_bounded_with(&path, LIMIT, replace),
            Err(ReadError::ChangedDuringRead)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn special_files_and_links_are_rejected_without_blocking() {
        let dir = canonical_tempdir();
        assert!(matches!(
            read_bounded(Path::new("/dev/null"), LIMIT),
            Err(ReadError::NotRegular("device"))
        ));
        let target = dir.path().join("real.txt");
        fs::write(&target, "x").unwrap();
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(matches!(
            read_bounded(&link, LIMIT),
            Err(ReadError::Symlink)
        ));
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            // A FIFO with no writer would block a plain open forever.
            let fifo = dir.path().join("pipe");
            rustix::fs::mknodat(
                rustix::fs::CWD,
                &fifo,
                rustix::fs::FileType::Fifo,
                rustix::fs::Mode::from_raw_mode(0o600),
                0,
            )
            .unwrap();
            assert!(matches!(
                read_bounded(&fifo, LIMIT),
                Err(ReadError::NotRegular("named pipe"))
            ));
        }
    }

    #[test]
    fn probe_distinguishes_states() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one").unwrap();
        let (_, known) = read_bounded(&path, LIMIT).unwrap();
        assert_eq!(probe(&path, &known, LIMIT), Probe::Unchanged);
        fs::write(&path, "two").unwrap();
        assert!(matches!(
            probe(&path, &known, LIMIT),
            Probe::Modified(Some(_))
        ));
        fs::write(&path, "one").unwrap();
        // Same content again: never reported as a change. Where the
        // timestamps differ the newer metadata is recorded; within one
        // timestamp tick (common on Windows) nothing changed at all.
        assert!(
            matches!(
                probe(&path, &known, LIMIT),
                Probe::Refreshed(_) | Probe::Unchanged
            ),
            "{:?}",
            probe(&path, &known, LIMIT)
        );
        fs::remove_file(&path).unwrap();
        assert_eq!(probe(&path, &known, LIMIT), Probe::Deleted);
        fs::create_dir(&path).unwrap();
        assert_eq!(probe(&path, &known, LIMIT), Probe::Replaced);
    }

    #[test]
    fn same_size_edit_with_restored_timestamp_right_after_reading_is_detected() {
        // Simulates a coarse clock: the second write keeps the first
        // write's modification time. Unix still sees ctime change, other
        // platforms rely on the racy-clean content check.
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one").unwrap();
        let (_, known) = read_bounded(&path, LIMIT).unwrap();
        let mtime = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, "two").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        assert!(matches!(
            probe(&path, &known, LIMIT),
            Probe::Modified(Some(_))
        ));
    }

    #[test]
    fn settled_files_are_polled_by_metadata_only() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one").unwrap();
        let old = SystemTime::now() - RACY_WINDOW * 5;
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let (_, known) = read_bounded(&path, LIMIT).unwrap();
        assert!(!known.racy());
        assert_eq!(probe(&path, &known, LIMIT), Probe::Unchanged);
    }

    #[test]
    fn probe_reports_inaccessible_paths() {
        let dir = canonical_tempdir();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let path = sub.join("a.txt");
        fs::write(&path, "one").unwrap();
        let (_, known) = read_bounded(&path, LIMIT).unwrap();
        // The folder is replaced by a file. Unix reports the path as
        // unreachable (ENOTDIR), not missing. Windows reports it as not
        // found, so it is treated as deleted there.
        fs::remove_dir_all(&sub).unwrap();
        fs::write(&sub, "not a folder").unwrap();
        let result = probe(&path, &known, LIMIT);
        if cfg!(windows) {
            assert_eq!(result, Probe::Deleted);
        } else {
            assert!(matches!(result, Probe::Inaccessible(_)), "{result:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn same_length_same_mtime_edit_is_detected() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "aaaa").unwrap();
        let (_, known) = read_bounded(&path, LIMIT).unwrap();
        let mtime = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, "bbbb").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), mtime);
        assert!(matches!(
            probe(&path, &known, LIMIT),
            Probe::Modified(Some(_))
        ));
        // A save that expected the old version is refused.
        assert!(matches!(
            save_checked(&path, b"mine", &[ExternalVersion::Present(known)], LIMIT),
            Err(WriteError::Conflict(Some(_)))
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "bbbb");
    }

    #[test]
    fn save_replaces_content_and_leaves_no_temp_files() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "old").unwrap();
        let known = present(&path);
        let fingerprint = save_checked(&path, b"new", &[known], LIMIT).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(entries(dir.path()), ["a.txt"]);
        assert_eq!(
            probe(&path, &fingerprint, LIMIT),
            Probe::Unchanged,
            "fingerprint describes the published file"
        );
    }

    #[test]
    fn save_creates_missing_files_but_never_clobbers() {
        let dir = canonical_tempdir();
        let path = dir.path().join("new.txt");
        save_checked(&path, b"created", &[ExternalVersion::Missing], LIMIT).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "created");
        // Appears between the check and the publish.
        let path2 = dir.path().join("race.txt");
        let result = save_checked_with(&path2, b"mine", &[ExternalVersion::Missing], LIMIT, |p| {
            fs::write(p, "theirs")
        });
        assert!(matches!(result, Err(WriteError::Conflict(_))), "{result:?}");
        assert_eq!(fs::read_to_string(&path2).unwrap(), "theirs");
        assert_eq!(entries(dir.path()), ["new.txt", "race.txt"]);
    }

    #[test]
    fn concurrent_change_before_publish_is_not_overwritten() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "base").unwrap();
        let known = present(&path);
        let result =
            save_checked_with(&path, b"mine", &[known], LIMIT, |p| fs::write(p, "theirs!"));
        assert!(matches!(result, Err(WriteError::Conflict(_))), "{result:?}");
        // On Linux the atomic exchange displaced and verified their version,
        // then swapped it back (ext4, tmpfs, btrfs and xfs support this).
        #[cfg(target_os = "linux")]
        assert!(
            matches!(result, Err(WriteError::Conflict(Some(_)))),
            "exchange path: {result:?}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "theirs!");
        assert_eq!(entries(dir.path()), ["a.txt"], "temp file cleaned up");
    }

    #[test]
    fn failed_publish_cleans_up_and_keeps_target() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "base").unwrap();
        let known = present(&path);
        let result = save_checked_with(&path, b"mine", &[known], LIMIT, |_| {
            Err(io::Error::other("injected failure"))
        });
        assert!(matches!(result, Err(WriteError::Io(_))));
        assert_eq!(fs::read_to_string(&path).unwrap(), "base");
        assert_eq!(entries(dir.path()), ["a.txt"]);
    }

    #[test]
    fn stale_allowed_version_is_a_conflict() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "v1").unwrap();
        let v1 = present(&path);
        fs::write(&path, "v2").unwrap();
        assert!(matches!(
            save_checked(&path, b"mine", &[v1], LIMIT),
            Err(WriteError::Conflict(Some(ExternalVersion::Present(_))))
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "v2");
    }

    #[cfg(unix)]
    #[test]
    fn predictable_temp_names_and_links_are_never_followed() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "base").unwrap();
        let sentinel = dir.path().join("sentinel");
        fs::write(&sentinel, "untouched").unwrap();
        // The old implementation's predictable temp name, pre-planted.
        let planted = dir
            .path()
            .join(format!(".a.txt.axiom-save-{}", std::process::id()));
        std::os::unix::fs::symlink(&sentinel, &planted).unwrap();
        save_checked(&path, b"mine", &[present(&path)], LIMIT).unwrap();
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "untouched");
        assert!(fs::symlink_metadata(&planted).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
    }

    #[cfg(unix)]
    #[test]
    fn target_swapped_for_a_link_is_refused() {
        let dir = canonical_tempdir();
        let path = dir.path().join("a.txt");
        fs::write(&path, "base").unwrap();
        let known = present(&path);
        let sentinel = dir.path().join("sentinel");
        fs::write(&sentinel, "base").unwrap();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&sentinel, &path).unwrap();
        assert!(matches!(
            save_checked(&path, b"mine", &[known], LIMIT),
            Err(WriteError::Unsafe(_))
        ));
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "base");
        assert!(fs::symlink_metadata(&path).unwrap().is_symlink());
    }

    #[cfg(unix)]
    #[test]
    fn parent_swapped_for_a_link_is_refused() {
        let root = canonical_tempdir();
        let root = crate::workspace::canonicalize(root.path()).unwrap();
        let project = root.join("project");
        fs::create_dir(&project).unwrap();
        let path = project.join("a.txt");
        fs::write(&path, "base").unwrap();
        let known = present(&path);
        let elsewhere = root.join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join("a.txt"), "base").unwrap();
        fs::rename(&project, root.join("moved")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &project).unwrap();
        assert!(matches!(
            save_checked(&path, b"mine", &[known], LIMIT),
            Err(WriteError::Unsafe(_))
        ));
        assert_eq!(fs::read_to_string(elsewhere.join("a.txt")).unwrap(), "base");
    }

    #[cfg(unix)]
    #[test]
    fn existing_permissions_are_preserved() {
        use std::os::unix::fs::PermissionsExt;
        let dir = canonical_tempdir();
        let path = dir.path().join("run.sh");
        fs::write(&path, "echo old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
        save_checked(&path, b"echo new", &[present(&path)], LIMIT).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o7777,
            0o750
        );
        // New files get the exclusive temp file's owner-only mode.
        let created = dir.path().join("new.txt");
        save_checked(&created, b"x", &[ExternalVersion::Missing], LIMIT).unwrap();
        assert_eq!(
            fs::metadata(&created).unwrap().permissions().mode() & 0o077,
            0
        );
    }

    #[test]
    fn owned_file_replacement_is_atomic_and_clean() {
        let dir = canonical_tempdir();
        let path = dir.path().join("nested/settings.toml");
        replace_owned_file(&path, b"a = 1").unwrap();
        replace_owned_file(&path, b"a = 2").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "a = 2");
        assert_eq!(entries(&dir.path().join("nested")), ["settings.toml"]);
    }
}
