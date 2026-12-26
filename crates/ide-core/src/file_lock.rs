//! A lock beside a settings file, so that several Sorite windows merge
//! their changes instead of overwriting each other's. A holder releases
//! only its own lock, and one left by a window that died is taken over.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A lock older than this was left by a window that died.
const STALE_LOCK: Duration = Duration::from_secs(10);
/// How long a writer waits for another window's lock before giving up.
const LOCK_WAIT: Duration = Duration::from_secs(2);

/// Held while a window changes the file. The lock file holds this
/// holder's token, so a holder can tell whether the lock is still its own.
pub(crate) struct Lock {
    pub(crate) path: PathBuf,
    token: String,
}

impl Lock {
    /// The lock file still holds this holder's token.
    pub(crate) fn held(&self) -> bool {
        std::fs::read_to_string(&self.path).is_ok_and(|t| t == self.token)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // Never remove a lock another window holds now.
        if self.held() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// A token no other holder (in this or another process) has.
fn lock_token() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "{} {nanos} {}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

/// Remove a lock left by a window that died, without ever removing a
/// fresh one: the stale lock is moved aside under a name only this caller
/// uses, and checked there. If another window's fresh lock was moved by
/// mistake (it replaced the stale one in between), it is put back with a
/// hard link, which never replaces a file. `true` when the caller may try
/// to lock again at once.
pub(crate) fn take_over_stale(path: &Path, token: &str) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        // Gone in the meantime: try again.
        return true;
    };
    let stale = meta
        .modified()
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age > STALE_LOCK);
    if !stale {
        return false;
    }
    let Ok(seen) = std::fs::read_to_string(path) else {
        return true;
    };
    let aside = path.with_extension(format!(
        "lock-stale-{}",
        token.replace(|c: char| !c.is_ascii_alphanumeric(), "-")
    ));
    if std::fs::rename(path, &aside).is_err() {
        return true;
    }
    let moved = std::fs::read_to_string(&aside).ok();
    let moved_age = std::fs::metadata(&aside)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok());
    let still_stale =
        moved.as_deref() == Some(seen.as_str()) && moved_age.is_some_and(|age| age > STALE_LOCK);
    if !still_stale && std::fs::hard_link(&aside, path).is_err() && !path.exists() {
        // No hard links on this file system: put it back by renaming.
        let _ = std::fs::rename(&aside, path);
    }
    let _ = std::fs::remove_file(&aside);
    true
}

/// Hold the lock of the file at `of` (`what` it is, for messages) while
/// it is read, changed and written.
pub(crate) fn lock(of: &Path, what: &str) -> Result<Lock, String> {
    let path = of.with_extension("lock");
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let token = lock_token();
    let start = Instant::now();
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                use std::io::Write;
                if let Err(e) = file.write_all(token.as_bytes()) {
                    // A full disk: without its token nobody owns the lock,
                    // and everybody would wait until it is stale.
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(format!("could not lock {what}: {e}"));
                }
                return Ok(Lock { path, token });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if take_over_stale(&path, &token) {
                    continue;
                }
                if start.elapsed() > LOCK_WAIT {
                    return Err(format!(
                        "another Sorite window is changing {what}; try again"
                    ));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            // Windows refuses the name of a file that is just being deleted:
            // the last holder is letting go.
            Err(e)
                if cfg!(windows)
                    && e.kind() == std::io::ErrorKind::PermissionDenied
                    && start.elapsed() <= LOCK_WAIT =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(format!("could not lock {what}: {e}")),
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    /// A lock file that is deleted while somebody still has it open keeps
    /// its name, refused to everybody, until that one closes it.
    #[test]
    fn a_lock_that_is_being_deleted_is_waited_for() {
        const DELETE_AND_READ: u32 = 0x0001_0000 | 0x8000_0000;
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.toml");
        let path = file.with_extension("lock");
        std::fs::write(&path, "somebody").unwrap();
        let reader = std::fs::File::open(&path).unwrap();
        let deleting = std::fs::OpenOptions::new()
            .access_mode(DELETE_AND_READ)
            .custom_flags(DELETE_ON_CLOSE)
            .open(&path)
            .unwrap();
        drop(deleting);
        let refused = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap_err();
        assert_eq!(refused.kind(), std::io::ErrorKind::PermissionDenied);
        std::thread::scope(|s| {
            let waiting = s.spawn(|| lock(&file, "the settings").map(|l| l.held()));
            std::thread::sleep(Duration::from_millis(100));
            drop(reader);
            assert_eq!(waiting.join().unwrap(), Ok(true));
        });
    }
}
