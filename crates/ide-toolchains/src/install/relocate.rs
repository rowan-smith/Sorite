//! Installations of an earlier folder (P4-037): Sorite once kept them
//! beside its settings, which roam on Windows and are backed up
//! elsewhere. Each is moved with one rename, so at every moment it is in
//! exactly one place, complete. One that cannot be moved (in use, on
//! another disk) stays where it is and keeps working: every operation
//! looks in both folders. Nothing is copied, unpacked or fetched for it.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::store::{self, InstallLock, Journal, Key, Layout, LockAttempt, Manifest};
use super::{InstallError, recover_key};

/// Files looked at in a download folder.
const MAX_DOWNLOADS: usize = 1024;
/// A partial download written to this recently belongs to someone.
const FRESH: Duration = Duration::from_secs(10 * 60);

/// What [`relocate`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Relocation {
    /// From where to where.
    pub moved: Vec<(PathBuf, PathBuf)>,
    /// Installations that stay in the earlier folder for now, and why.
    pub kept: Vec<(PathBuf, String)>,
}

/// Move what the earlier folder holds. Runs once per start; without an
/// earlier folder it costs one look at the disk.
pub fn relocate(layout: &Layout) -> Relocation {
    let mut report = Relocation::default();
    let Some(former) = layout.former() else {
        return report;
    };
    for (dir, manifest) in super::installed_in(&former) {
        match move_one(layout, &former, &manifest.key(), &dir) {
            Ok(to) => report.moved.push((dir, to)),
            Err(why) => report.kept.push((dir, why)),
        }
    }
    report
}

fn move_one(layout: &Layout, former: &Layout, key: &Key, dir: &Path) -> Result<PathBuf, String> {
    let busy = || "it is being changed by another window".to_owned();
    let lock = |l: &Layout| match store::try_lock(l, &key.file_stem()) {
        Ok(LockAttempt::Held(lock)) => Ok(lock),
        Ok(LockAttempt::Busy) => Err(busy()),
        Err(e) => Err(e.to_string()),
    };
    let _here = lock(layout)?;
    let _there = lock(former)?;
    move_locked(layout, former, key, dir)
}

/// Both locks are held.
fn move_locked(layout: &Layout, former: &Layout, key: &Key, dir: &Path) -> Result<PathBuf, String> {
    // The person may keep the folder elsewhere through a link: theirs to
    // arrange, so nothing is moved out of it.
    let linked = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink());
    if linked(&former.root) || linked(dir) {
        return Err("its folder is a link".into());
    }
    recover_key(former, key);
    if !key.is_safe() || dir != former.install_dir(key) || Manifest::read(dir).is_none() {
        return Err("its folder does not match what was installed".into());
    }
    let to = layout.install_dir(key);
    if to.exists() {
        return Err("the same version is installed in the new folder too".into());
    }
    let users = programs_in(dir);
    if !users.is_empty() {
        return Err(format!("in use by {}", users.join(", ")));
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // One attempt: on Windows this fails while a program of it runs.
    std::fs::rename(dir, &to).map_err(|e| match e.kind() {
        io::ErrorKind::CrossesDevices => "the new folder is on another disk".to_owned(),
        io::ErrorKind::PermissionDenied => format!("in use by a running program ({e})"),
        _ => e.to_string(),
    })?;
    for parent in [to.parent(), dir.parent()].into_iter().flatten() {
        store::sync_dir(parent);
    }
    // Only when nothing else is in it.
    if let Some(tool) = dir.parent() {
        let _ = std::fs::remove_dir(tool);
    }
    Ok(to)
}

/// The layout an operation on `key` works in, with the lock of `layout`
/// held: the earlier one (locked too) while the installation is there and
/// cannot be moved.
pub(super) fn home(
    layout: &Layout,
    key: &Key,
) -> Result<Option<(Layout, InstallLock)>, InstallError> {
    let Some(former) = layout.former() else {
        return Ok(None);
    };
    let dir = former.install_dir(key);
    let interrupted = store::journal_path(&former, key).is_file();
    if !interrupted && Manifest::read(&dir).is_none() {
        return Ok(None);
    }
    let lock = match store::try_lock(&former, &key.file_stem()).map_err(super::io)? {
        LockAttempt::Held(l) => l,
        LockAttempt::Busy => return Err(InstallError::Busy),
    };
    recover_key(&former, key);
    if Manifest::read(&dir).is_none() || layout.install_dir(key).exists() {
        return Ok(None);
    }
    match move_locked(layout, &former, key, &dir) {
        Ok(_) => Ok(None),
        Err(why) => {
            log::info!("toolchains: {} stays: {why}", dir.display());
            Ok(Some((former, lock)))
        }
    }
}

/// Where a path of the earlier folder is now, when it moved: a choice the
/// person saved keeps naming the same tool.
pub fn moved_to(layout: &Layout, path: &Path) -> Option<PathBuf> {
    let former = layout.former()?;
    let rest = path.strip_prefix(&former.root).ok()?;
    let to = layout.root.join(rest);
    (!path.exists() && to.exists()).then_some(to)
}

/// Take a finished or partial download over from the earlier folder.
pub(super) fn adopt_download(layout: &Layout, sha256: &str) {
    let Some(former) = &layout.former_cache else {
        return;
    };
    let former = Layout::new(&layout.root, former);
    if layout.cached(sha256).exists() || layout.partial(sha256).exists() {
        return;
    }
    let pairs = [
        (former.cached(sha256), layout.cached(sha256)),
        (former.partial(sha256), layout.partial(sha256)),
    ];
    for (from, to) in pairs {
        if from.is_file() && !fresh(&from) && std::fs::create_dir_all(&layout.cache).is_ok() {
            // Checked against its hash like any download; one that cannot
            // be moved is fetched again.
            let _ = std::fs::rename(&from, &to);
        }
    }
}

/// A partial download somebody may be writing.
fn fresh(path: &Path) -> bool {
    let changed = std::fs::metadata(path).and_then(|m| m.modified());
    path.extension().is_some_and(|x| x == "part")
        && changed.is_ok_and(|at| {
            SystemTime::now()
                .duration_since(at)
                .is_ok_and(|age| age < FRESH)
        })
}

/// Kept downloads that no installation in progress uses, with sizes.
fn downloads(layout: &Layout) -> Vec<(PathBuf, u64)> {
    let mut used: Vec<String> = Vec::new();
    for l in std::iter::once(layout.clone()).chain(layout.former()) {
        for (_, entry) in store::entries(&l) {
            if let Some(entry) = entry
                && let Journal::Fetching { sha256 } = entry.stage
                && !matches!(
                    store::try_lock(&l, &entry.key.file_stem()),
                    Ok(LockAttempt::Held(_))
                )
            {
                used.push(sha256);
            }
        }
    }
    let ours = |name: &str| {
        let sha = name.strip_suffix(".part").unwrap_or(name);
        sha.len() == 64
            && sha.bytes().all(|b| b.is_ascii_hexdigit())
            && !used.iter().any(|u| u == sha)
    };
    let caches = std::iter::once(&layout.cache).chain(&layout.former_cache);
    let files = caches
        .filter_map(|c| std::fs::read_dir(c).ok())
        .flat_map(|dir| dir.flatten().take(MAX_DOWNLOADS));
    files
        .filter(|e| ours(&e.file_name().to_string_lossy()) && !fresh(&e.path()))
        .filter_map(|e| Some((e.path(), e.metadata().ok().filter(|m| m.is_file())?.len())))
        .collect()
}

/// Bytes [`clear_downloads`] would free.
pub fn downloads_size(layout: &Layout) -> u64 {
    downloads(layout).iter().map(|(_, size)| size).sum()
}

/// Delete kept downloads. Installed tools are not touched; repairing one
/// then needs the network. Returns the bytes freed.
pub fn clear_downloads(layout: &Layout) -> u64 {
    downloads(layout)
        .into_iter()
        .filter(|(path, _)| std::fs::remove_file(path).is_ok())
        .map(|(_, size)| size)
        .sum()
}

/// How long a download stays that no installed tool came from: long enough
/// to resume it or to install the tool again.
pub const KEPT_WITHOUT_TOOL: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Delete downloads older than [`KEPT_WITHOUT_TOOL`] at `now` that belong
/// to no installed tool. Those of installed tools stay for repairs. Runs
/// after a tool was installed or removed. Returns the bytes freed.
pub fn drop_old_downloads(layout: &Layout, now: SystemTime) -> u64 {
    let installed = super::installed(layout);
    let of_a_tool = |path: &Path| {
        path.file_stem()
            .and_then(|n| n.to_str())
            .is_some_and(|sha| installed.iter().any(|(_, m)| m.sha256 == sha))
    };
    let old = |path: &Path| {
        std::fs::metadata(path)
            .and_then(|m| m.modified())
            .is_ok_and(|at| {
                now.duration_since(at)
                    .is_ok_and(|age| age > KEPT_WITHOUT_TOOL)
            })
    };
    downloads(layout)
        .into_iter()
        .filter(|(path, _)| old(path) && !of_a_tool(path))
        .filter(|(path, _)| std::fs::remove_file(path).is_ok())
        .map(|(_, size)| size)
        .sum()
}

/// Running programs with files of `dir` mapped, whichever window or
/// terminal started them (`node (1234)`). Linux tells through `/proc`; on
/// Windows moving the folder fails instead; elsewhere nothing is known.
#[cfg(target_os = "linux")]
pub fn programs_in(dir: &Path) -> Vec<String> {
    use std::io::{BufRead, BufReader};
    /// Named at most.
    const MAX_NAMED: usize = 4;
    /// Mappings read of one process.
    const MAX_LINES: usize = 20_000;
    let Ok(dir) = std::fs::canonicalize(dir) else {
        return Vec::new();
    };
    let inside = format!("{}/", dir.display());
    let maps_it = |pid: &Path| {
        // Processes of other people cannot be read, and are not asked about.
        let Ok(maps) = std::fs::File::open(pid.join("maps")) else {
            return false;
        };
        let mut lines = BufReader::new(maps).lines().take(MAX_LINES);
        lines.any(|l| l.is_ok_and(|l| l.contains(&inside)))
    };
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let is_pid = |name: &str| name.bytes().all(|b| b.is_ascii_digit());
    processes
        .flatten()
        .filter(|e| is_pid(&e.file_name().to_string_lossy()))
        .filter(|e| maps_it(&e.path()))
        .take(MAX_NAMED)
        .map(|e| {
            let name = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default();
            format!("{} ({})", name.trim(), e.file_name().to_string_lossy())
        })
        .collect()
}

#[cfg(not(target_os = "linux"))]
pub fn programs_in(_dir: &Path) -> Vec<String> {
    Vec::new()
}
