//! Putting a package's files in the user's extension folder and taking
//! them out, so that a failure or a crash leaves either the old files or
//! the new ones.
//!
//! New files are written beside the extension folder and moved in with one
//! rename. The files they replace are moved out first, with a note of
//! where they belong; [`recover`] reads that note after a crash. Files that
//! are not exactly what a package held (a folder a person made or edited)
//! are never deleted: they are kept in [`Folders::removed`].

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use super::format::{Package, PackageError, folder_unchanged, load, portable};

/// The folders an installation uses, all in the user's configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    /// Installed extensions, one folder each.
    pub extensions: PathBuf,
    /// Files being written or moved. Same file system as `extensions`.
    pub work: PathBuf,
    /// Folders taken out that no package can bring back.
    pub removed: PathBuf,
}

/// What happened to files that were taken out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    /// Exactly what a package held, or a link: nothing to keep.
    Deleted,
    /// Moved here, because no package holds them.
    At(PathBuf),
    /// They could not be deleted or moved further; still here.
    Left(PathBuf),
}

/// What [`install`] did.
#[derive(Debug, Clone, PartialEq)]
pub struct Installed {
    pub location: PathBuf,
    pub package: Package,
    /// What became of the files it replaced.
    pub replaced: Option<Kept>,
}

const LOCK: &str = "lock";
const NEW: &str = "new";
const OLD: &str = "old";
const NOTE: &str = "belongs-at";
/// Numbered names tried before giving up.
const MAX_NAMES: u32 = 10_000;

/// One piece of work's own folder, and the lock that keeps other running
/// Sorites from cleaning it up.
struct Work {
    dir: PathBuf,
    _lock: Locked,
}

/// The locked file. Unlocked by hand when dropped: a program started at the
/// same moment has a copy of it until it runs, which would keep the lock.
struct Locked(File);

impl Drop for Locked {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn lock(folders: &Folders) -> Result<Locked, PackageError> {
    fs::create_dir_all(&folders.work)
        .map_err(|e| PackageError::io("could not create the work folder", &e))?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folders.work.join(LOCK))
        .map_err(|e| PackageError::io("could not lock the extension folder", &e))?;
    match file.try_lock() {
        Ok(()) => Ok(Locked(file)),
        Err(fs::TryLockError::WouldBlock) => Err(PackageError::Refused(
            "another Sorite window is changing extensions; try again when it has finished".into(),
        )),
        Err(fs::TryLockError::Error(e)) => {
            Err(PackageError::io("could not lock the extension folder", &e))
        }
    }
}

/// A new folder `<parent>/<name>` or `<parent>/<name>-<n>`.
fn numbered(parent: &Path, name: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(parent)?;
    for n in 1..MAX_NAMES {
        let path = parent.join(format!("{name}-{n}"));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many folders with this name"))
}

impl Work {
    fn start(folders: &Folders) -> Result<Self, PackageError> {
        let lock = lock(folders)?;
        clean(folders);
        let dir = numbered(&folders.work, "change")
            .map_err(|e| PackageError::io("could not create the work folder", &e))?;
        Ok(Self { dir, _lock: lock })
    }

    /// Move `location` in here, noting first where it belongs.
    fn take(&self, location: &Path) -> Result<(), PackageError> {
        fs::write(self.dir.join(NOTE), location.as_os_str().as_encoded_bytes())
            .and_then(|()| fs::rename(location, self.dir.join(OLD)))
            .map_err(|e| PackageError::io(&format!("could not move {}", location.display()), &e))
    }
}

fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Delete or keep the files at `old`, taken from a folder named `name`.
fn dispose(folders: &Folders, old: &Path, name: &str) -> Kept {
    let link = fs::symlink_metadata(old).is_ok_and(|m| m.is_symlink());
    if link {
        // The folder it points to belongs to the person.
        return match fs::remove_file(old).or_else(|_| fs::remove_dir(old)) {
            Ok(()) => Kept::Deleted,
            Err(_) => Kept::Left(old.to_owned()),
        };
    }
    if folder_unchanged(old) {
        return match fs::remove_dir_all(old) {
            Ok(()) => Kept::Deleted,
            Err(_) => Kept::Left(old.to_owned()),
        };
    }
    let place = numbered(&folders.removed, name).and_then(|place| {
        let to = place.join(name);
        fs::rename(old, &to).map(|()| to)
    });
    match place {
        Ok(to) => Kept::At(to),
        Err(err) => {
            log::warn!(
                "{}: not moved to {}: {err}",
                old.display(),
                folders.removed.display()
            );
            Kept::Left(old.to_owned())
        }
    }
}

fn folder_name(location: &Path) -> String {
    location
        .file_name()
        .map_or_else(|| "extension".into(), |n| n.to_string_lossy().into_owned())
}

/// Install the package at `path`, which must still be the one checked
/// (`digest`), taking out the installation at `replace` first.
pub fn install(
    path: &Path,
    digest: &str,
    replace: Option<&Path>,
    folders: &Folders,
) -> Result<Installed, PackageError> {
    let (package, contents) = load(path)?;
    if package.digest != digest {
        return Err(PackageError::Refused(
            "the package file changed after it was checked; open it again".into(),
        ));
    }
    let id = &package.manifest.id;
    if !portable(id) {
        return Err(PackageError::Refused(format!(
            "{id} cannot be a folder name on Windows"
        )));
    }
    let dest = folders.extensions.join(id);
    if replace != Some(dest.as_path()) && exists(&dest) {
        return Err(PackageError::Refused(format!(
            "{} already exists and is not {id}; move it away first",
            dest.display()
        )));
    }
    let work = Work::start(folders)?;
    let new = work.dir.join(NEW);
    let written = (|| -> io::Result<()> {
        fs::create_dir_all(&folders.extensions)?;
        for (name, content) in &contents {
            // Checked by the reader: plain components below `new`.
            let to = name.split('/').fold(new.clone(), |p, part| p.join(part));
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(to, content)?;
        }
        Ok(())
    })();
    if let Err(err) = written {
        let _ = fs::remove_dir_all(&work.dir);
        return Err(PackageError::io("could not write the extension", &err));
    }
    if let Some(location) = replace
        && let Err(err) = work.take(location)
    {
        let _ = fs::remove_dir_all(&work.dir);
        return Err(err);
    }
    if let Err(err) = fs::rename(&new, &dest) {
        if let Some(location) = replace {
            let _ = fs::rename(work.dir.join(OLD), location);
        }
        put_back(&work.dir);
        return Err(PackageError::io("could not install the extension", &err));
    }
    let kept = replace.map(|l| dispose(folders, &work.dir.join(OLD), &folder_name(l)));
    finish(&work.dir, kept.as_ref());
    Ok(Installed {
        location: dest,
        package,
        replaced: kept,
    })
}

/// Take the installation at `location` out.
pub fn remove(location: &Path, folders: &Folders) -> Result<Kept, PackageError> {
    if location.parent() != Some(folders.extensions.as_path()) {
        return Err(PackageError::Refused(format!(
            "{} is not in the extension folder",
            location.display()
        )));
    }
    let work = Work::start(folders)?;
    if let Err(err) = work.take(location) {
        let _ = fs::remove_dir_all(&work.dir);
        return Err(err);
    }
    // Taken out for good: a crash from here must not bring it back.
    let _ = fs::remove_file(work.dir.join(NOTE));
    let kept = dispose(folders, &work.dir.join(OLD), &folder_name(location));
    finish(&work.dir, Some(&kept));
    Ok(kept)
}

fn finish(dir: &Path, kept: Option<&Kept>) {
    if !matches!(kept, Some(Kept::Left(_))) {
        let _ = fs::remove_dir_all(dir);
    }
}

/// Move `<dir>/old` back to where its note says, if nothing is there now.
/// Clears `dir` when nothing in it is needed any more.
fn put_back(dir: &Path) {
    let old = dir.join(OLD);
    if exists(&old) {
        let Some(location) = noted(dir) else { return };
        if exists(&location) || fs::rename(&old, &location).is_err() {
            return;
        }
    }
    let _ = fs::remove_dir_all(dir);
}

fn noted(dir: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(dir.join(NOTE)).ok()?;
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// Finish what an earlier change left (the lock is held).
fn clean(folders: &Folders) {
    let Ok(entries) = fs::read_dir(&folders.work) else {
        return;
    };
    for dir in entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .take(256)
    {
        put_back(&dir);
        let old = dir.join(OLD);
        if exists(&old) {
            // Its place is taken by the new files, or it was removed.
            let name = noted(&dir).map_or_else(|| "extension".into(), |l| folder_name(&l));
            let kept = dispose(folders, &old, &name);
            finish(&dir, Some(&kept));
        }
    }
}

/// Before extensions are read: put back what a crash left half done. Does
/// nothing when no change ever ran or another Sorite is changing them now.
pub fn recover(folders: &Folders) {
    if !folders.work.is_dir() {
        return;
    }
    match lock(folders) {
        Ok(_lock) => clean(folders),
        Err(err) => log::info!("extension changes not checked: {err}"),
    }
}
