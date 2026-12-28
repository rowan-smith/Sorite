//! The folder an agent's build writes to, and what can be said about what is
//! in it (ADR 0118, "every build starts from nothing").
//!
//! A build tool takes what an earlier build left for its own work: compiled
//! build scripts, which it then runs, and libraries, which it links. It goes
//! by times and by its own notes, so it does not notice what something else
//! put there, nor every reason to make a thing again. So nothing is left for
//! it. A [`Seal`] says which files the build ended with, and that they are
//! still those when the program is started.
//!
//! Kept in memory only: a seal beside the files could be exchanged with
//! them. Reads the disk; never used on the owner thread.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use ide_languages::provider::BuildResults;

use crate::build_fingerprint::{FileMark, Stamp};
use crate::tool_runs::{LOCK, lock_of, remove_folder};

/// Files one folder may have; past it nothing is said about it.
const MAX_FILES: usize = 100_000;
/// What a folder may hold in all. A build that makes more is stopped.
pub(crate) const MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mark {
    /// On Unix the system's own time of the last change, which a program
    /// cannot set: a file that was exchanged and put back shows.
    Stamp(Stamp),
    /// Where a program can set every time, the content.
    Content(FileMark),
    /// A link is what it leads to, never the file behind it.
    Link(PathBuf),
}

impl Mark {
    /// Of a file; `None` when it cannot be read as one.
    fn of(path: &Path) -> Option<Self> {
        let stamp = Stamp::of(path)?;
        if cfg!(unix) {
            return Some(Self::Stamp(stamp));
        }
        let mark = FileMark::read(path, stamp.len());
        (mark.stamp.is_some() && mark.content.is_some()).then_some(Self::Content(mark))
    }

    fn stamp(&self) -> Option<Stamp> {
        match self {
            Self::Stamp(stamp) => Some(*stamp),
            Self::Content(mark) => mark.stamp,
            Self::Link(_) => None,
        }
    }
}

/// Which folder this is, and when something was last put into it or taken
/// out, or it was moved itself. Files that are exchanged together with
/// their folder and put back look untouched; the folder does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FolderMark {
    #[cfg(unix)]
    unix: (u64, u64, i64, i64),
    #[cfg(not(unix))]
    times: (Option<std::time::SystemTime>, Option<std::time::SystemTime>),
}

impl FolderMark {
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok().filter(|m| m.is_dir())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Some(Self {
                unix: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
            })
        }
        #[cfg(not(unix))]
        Some(Self {
            times: (meta.created().ok(), meta.modified().ok()),
        })
    }

    /// When something was last put into it or taken out.
    fn changed(&self) -> Option<std::time::SystemTime> {
        #[cfg(unix)]
        return unix_time(self.unix.2, self.unix.3);
        #[cfg(not(unix))]
        self.times.1
    }

    fn same_folder(&self, other: &Self) -> bool {
        #[cfg(unix)]
        return (self.unix.0, self.unix.1) == (other.unix.0, other.unix.1);
        #[cfg(not(unix))]
        return self.times.0 == other.times.0;
    }
}

/// The files of a folder at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Seal {
    files: BTreeMap<PathBuf, Mark>,
    bytes: u64,
}

impl Seal {
    #[cfg(test)]
    fn of(folder: &Path) -> Result<Self, String> {
        Self::within(folder, MAX_FILES, MAX_BYTES)
    }

    /// Look at every file below `folder`. An error means that nothing can
    /// be said about it, and what is in it must not be used again.
    fn within(folder: &Path, max_files: usize, max_bytes: u64) -> Result<Self, String> {
        let unreadable = |path: &Path| format!("{} cannot be read", path.display());
        let mut found = Self::default();
        let mut waiting = vec![folder.to_path_buf()];
        while let Some(folder) = waiting.pop() {
            for entry in std::fs::read_dir(&folder).map_err(|_| unreadable(&folder))? {
                let entry = entry.map_err(|_| unreadable(&folder))?;
                let path = entry.path();
                let kind = entry.file_type().map_err(|_| unreadable(&path))?;
                if kind.is_dir() {
                    waiting.push(path);
                    continue;
                }
                let mark = if kind.is_symlink() {
                    Mark::Link(std::fs::read_link(&path).map_err(|_| unreadable(&path))?)
                } else {
                    // Neither a file nor a folder: opening it could wait
                    // for ever.
                    let mark = kind.is_file().then(|| Mark::of(&path)).flatten();
                    let mark = mark.ok_or_else(|| unreadable(&path))?;
                    let len = mark.stamp().map_or(0, |s| s.len());
                    found.bytes = found.bytes.saturating_add(len);
                    if found.bytes > max_bytes {
                        return Err("the build's results are larger than Sorite keeps".into());
                    }
                    mark
                };
                found.files.insert(path, mark);
                if found.files.len() > max_files {
                    return Err("the build made more files than Sorite compares".into());
                }
            }
        }
        Ok(found)
    }

    fn stamp(&self, path: &Path) -> Option<Stamp> {
        self.files.get(path)?.stamp()
    }

    /// The files that are not as `self` says, are missing or are new.
    fn changes(&self, now: &Self) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = self
            .files
            .iter()
            .filter(|(path, mark)| now.files.get(*path) != Some(mark))
            .map(|(path, _)| path.clone())
            .collect();
        let new = now.files.keys().filter(|p| !self.files.contains_key(*p));
        found.extend(new.cloned());
        found
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.files.len()
    }

    #[cfg(test)]
    fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// Files of the project that one build is compared with, and what is read
/// of them at most.
const MAX_INPUTS: usize = 50_000;
const MAX_INPUT_BYTES: u64 = 1024 * 1024 * 1024;
/// Folders that tools fill, whatever the project. One that says of itself
/// that it is a cache ([`is_cache`]) is passed over too.
const TOOL_FOLDERS: [&str; 6] = [
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    ".venv",
    "__pycache__",
];

/// Whether `folder` has the mark of a cache, whose text is agreed
/// (<https://bford.info/cachedir/>). The name of the file alone says
/// nothing.
pub(crate) fn is_cache(folder: &Path) -> bool {
    const MARK: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";
    let mut begin = [0; MARK.len()];
    let path = folder.join("CACHEDIR.TAG");
    path.is_file()
        && std::fs::File::open(path)
            .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut begin))
            .is_ok()
        && begin == MARK
}

/// Where `link` leads, also when nothing is there yet; `None` when it is no
/// link.
fn leads_to(link: &Path) -> Option<PathBuf> {
    let to = std::fs::read_link(link).ok()?;
    if let Ok(real) = crate::workspace::canonicalize(link) {
        return Some(real);
    }
    let from = crate::workspace::canonicalize(link.parent()?).ok()?;
    Some(ide_toolchains::discover::normalize(&from.join(to)))
}

/// What of a project is compared.
#[derive(Debug, Clone, Default)]
pub(crate) struct Folders {
    /// The project and its packages elsewhere.
    pub(crate) compared: BTreeSet<PathBuf>,
    /// Folders below them that the person's own builds fill.
    pub(crate) passed_over: BTreeSet<PathBuf>,
}

/// The files of a project at one moment. Code that runs in a build can read
/// or start any of them without the build tool knowing.
#[derive(Debug, Clone, Default)]
struct Inputs {
    files: BTreeMap<PathBuf, FileMark>,
    folders: BTreeMap<PathBuf, ProjectFolder>,
    /// Those in its folders, but for those to what is passed over.
    links: Vec<PathBuf>,
}

/// A folder of the project, with those in it that are passed over. A
/// language server that starts meanwhile makes the person's output folder,
/// and that is not a change of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProjectFolder {
    mark: FolderMark,
    passed_over: BTreeMap<PathBuf, Option<(u64, u64)>>,
    /// The folder around it.
    above: Option<FolderMark>,
}

impl ProjectFolder {
    /// A folder that came or went and is not compared explains a new time,
    /// but not where the folder itself may have been moved as well: that
    /// gives the one around it a new time too.
    fn untouched(&self, now: &Self) -> bool {
        self.mark == now.mark
            || self.passed_over != now.passed_over
                && self.mark.same_folder(&now.mark)
                && self.above == now.above
    }
}

impl Inputs {
    /// Read the files below `folders`; those that are still as `before`
    /// says are not read again.
    fn of(folders: &Folders, before: Option<&Self>) -> Result<Self, String> {
        let mut found = BTreeMap::new();
        let mut marks = BTreeMap::new();
        let mut links = Vec::new();
        let mut left = MAX_INPUT_BYTES;
        let mut waiting: Vec<PathBuf> = folders.compared.iter().cloned().collect();
        let mut seen = BTreeSet::new();
        let output: Vec<PathBuf> = folders
            .passed_over
            .iter()
            .filter_map(|path| crate::workspace::canonicalize(path).ok())
            .collect();
        while let Some(folder) = waiting.pop() {
            // By its real place, so that a link to a folder ends.
            let real = crate::workspace::canonicalize(&folder).unwrap_or_else(|_| folder.clone());
            if !seen.insert(real.clone()) {
                continue;
            }
            let unreadable = |path: &Path| format!("{} cannot be read", path.display());
            // Before its files are: a change after this shows.
            let mark = FolderMark::of(&folder).ok_or_else(|| unreadable(&folder))?;
            let above = real.parent().and_then(FolderMark::of);
            let mut passed_over = BTreeMap::new();
            for entry in std::fs::read_dir(&folder).map_err(|_| unreadable(&folder))? {
                let entry = entry.map_err(|_| unreadable(&folder))?;
                let path = entry.path();
                // A link into what is passed over is no other place.
                let to = leads_to(&path);
                if let Some(to) = &to
                    && output.iter().any(|o| to.starts_with(o))
                {
                    passed_over.insert(path, None);
                    continue;
                }
                // Through a link too: what it leads to can be read.
                if path.is_dir() {
                    let tools = TOOL_FOLDERS.iter().any(|t| entry.file_name() == *t);
                    // A project or package is never a cache.
                    let package = folders.compared.contains(&path);
                    let cache = !package && is_cache(&path);
                    if tools || cache || folders.passed_over.contains(&path) {
                        let which = identity(&path);
                        passed_over.insert(path, which);
                        continue;
                    }
                    waiting.push(path.clone());
                }
                if to.is_some() {
                    links.push(path.clone());
                    if links.len() > MAX_INPUTS {
                        return Err("the project has more links than Sorite compares".into());
                    }
                }
                if path.is_dir() {
                    continue;
                }
                let known = before
                    .and_then(|b| b.files.get(&path))
                    .filter(|m| cfg!(unix) && m.stamp.is_some() && m.stamp == Stamp::of(&path));
                let mark = match known {
                    Some(mark) => mark.clone(),
                    None => FileMark::read(&path, left),
                };
                // There, and yet not read: it was being written.
                if mark.stamp.is_none() && path.is_file() {
                    return Err(format!("{} changed while it was read", path.display()));
                }
                left -= mark.stamp.map_or(0, |s| s.len()).min(left);
                found.insert(path, mark);
                if found.len() > MAX_INPUTS || left == 0 {
                    return Err("the project has more files than Sorite compares".into());
                }
            }
            let of = ProjectFolder {
                mark,
                passed_over,
                above,
            };
            marks.insert(folder, of);
        }
        Ok(Self {
            files: found,
            folders: marks,
            links,
        })
    }

    /// The files that are not as `self` says, by their content.
    fn changed(&self, now: &Self) -> Vec<PathBuf> {
        self.differing(now, |a, b| match (&a.content, &b.content) {
            (Some(a), Some(b)) => a == b,
            _ => a.stamp == b.stamp,
        })
    }

    /// The first file something wrote since `self`, also when it has the
    /// same content again: what ran in between can have read another. A
    /// folder that was exchanged for a while counts too.
    fn touched(&self, now: &Self) -> Option<PathBuf> {
        let file = self.differing(now, |a, b| a == b).into_iter().next();
        file.or_else(|| {
            let mut all = self.folders.iter();
            all.find(|(path, was)| !now.folders.get(*path).is_some_and(|is| was.untouched(is)))
                .map(|(path, _)| path.clone())
        })
    }

    fn differing(&self, now: &Self, same: impl Fn(&FileMark, &FileMark) -> bool) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = self
            .files
            .iter()
            .filter(|(path, was)| now.files.get(*path).is_none_or(|is| !same(was, is)))
            .map(|(path, _)| path.clone())
            .collect();
        let new = now
            .files
            .keys()
            .filter(|path| !self.files.contains_key(*path));
        found.extend(new.cloned());
        found
    }
}

/// What changed after `when` on the way to `path`, which nobody compared
/// then: a link that leads there, or the folder that one of them or the
/// file is in, or would be in. What was exchanged as a whole has new times
/// itself, whatever the files in it say. One that was exchanged further up
/// does not show.
pub(crate) fn exchanged(path: &Path, when: Option<std::time::SystemTime>) -> Option<PathBuf> {
    match way(path, when) {
        Err(link) => Some(link),
        Ok(places) => places
            .iter()
            .find_map(|place| exchanged_folder(place, None, when)),
    }
}

/// The folder on the way to `real`, a place without links, that may have
/// been another for a while after `when`. Looked at are all up to `top`, or
/// without one the nearest.
///
/// A new time says that a folder was moved, or that something came or went
/// in it. On Unix what stands on both sides tells the two apart: what was
/// moved has a new time itself, and so has the folder it was moved in. So a
/// lock that Git makes for a moment does no harm to the files beside it.
fn exchanged_folder(
    real: &Path,
    top: Option<&Path>,
    when: Option<std::time::SystemTime>,
) -> Option<PathBuf> {
    let mut inner_stood = is_there(real);
    for folder in real.ancestors().skip(1).filter(|p| p.is_dir()) {
        let stood = !folder_changed(folder, when);
        let same = || {
            cfg!(unix)
                && inner_stood
                && folder
                    .parent()
                    .is_none_or(|above| !folder_changed(above, when))
        };
        if !stood && !same() {
            return Some(folder.to_owned());
        }
        if top.is_none_or(|top| folder == top) {
            break;
        }
        inner_stood = stood;
    }
    None
}

/// The real place of `path`, also when it is not there: build tools name
/// files by paths with `..` in them.
fn resolved(path: &Path) -> Option<PathBuf> {
    path.ancestors().find_map(|above| {
        let real = crate::workspace::canonicalize(above).ok()?;
        let rest = path.strip_prefix(above).ok()?;
        // Not `join` alone, which would leave a separator at the end.
        Some(if rest.as_os_str().is_empty() {
            real
        } else {
            real.join(rest)
        })
    })
}

/// Whether something was put into `folder` or taken out after `when`, or it
/// was moved itself.
fn folder_changed(folder: &Path, when: Option<std::time::SystemTime>) -> bool {
    let changed = FolderMark::of(folder).and_then(|mark| mark.changed());
    changed.is_none_or(|t| Some(t) > when)
}

/// Links followed on the way to one file; the system gives up earlier.
const MAX_LINKS: usize = 64;

/// Whether something is at `place`, also a link that leads nowhere.
fn is_there(place: &Path) -> bool {
    std::fs::symlink_metadata(place).is_ok()
}

/// The real places the system comes by on the way to `path`: each link, and
/// what is at the end. However `path` is written, with `..` or through other
/// links, these are the same. An error is a link that was made after `when`.
fn way(path: &Path, when: Option<std::time::SystemTime>) -> Result<Vec<PathBuf>, PathBuf> {
    let mut places: Vec<PathBuf> = resolved(path).into_iter().collect();
    let mut waiting = vec![path.to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(path) = waiting.pop() {
        // Without a separator or a dot at the end: with one, the system
        // answers for what the link leads to.
        let path: PathBuf = path.components().collect();
        for place in path.ancestors() {
            // The way goes into this folder, only to leave it again.
            if let (Some(std::path::Component::ParentDir), Some(folder)) =
                (place.components().next_back(), place.parent())
            {
                places.extend(resolved(folder).map(|folder| folder.join("..")));
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(place) else {
                continue;
            };
            if !meta.is_symlink() || !seen.insert(place.to_owned()) {
                continue;
            }
            if seen.len() > MAX_LINKS || link_changed(&meta).is_none_or(|t| Some(t) > when) {
                return Err(place.to_owned());
            }
            if let (Some(from), Some(name)) = (place.parent(), place.file_name()) {
                places.extend(resolved(from).map(|from| from.join(name)));
                if let Ok(to) = std::fs::read_link(place) {
                    let to = from.join(to);
                    // The end of the way is not known from `path` when
                    // nothing is there any more, or a file where a folder
                    // has to be: that is what the dot asks for.
                    if !is_there(&to) {
                        places.extend(resolved(&to).map(|to| to.join(".")));
                    }
                    waiting.push(to);
                }
            }
        }
    }
    Ok(places)
}

fn link_changed(meta: &std::fs::Metadata) -> Option<std::time::SystemTime> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        unix_time(meta.ctime(), meta.ctime_nsec())
    }
    #[cfg(not(unix))]
    meta.modified().ok()
}

#[cfg(unix)]
fn unix_time(seconds: i64, rest: i64) -> Option<std::time::SystemTime> {
    let seconds = std::time::Duration::from_secs(seconds.try_into().ok()?);
    let rest = std::time::Duration::from_nanos(rest.try_into().ok()?);
    std::time::UNIX_EPOCH.checked_add(seconds + rest)
}

/// Folders that a build tool named among what it read, with their files.
#[derive(Debug, Clone)]
pub(crate) struct Listed {
    folders: Folders,
    inputs: Inputs,
    /// Those that nobody compared while the build ran.
    elsewhere: BTreeSet<PathBuf>,
}

impl Listed {
    /// Of `named`; what the build of `project` passed over is passed over
    /// here too.
    pub(crate) fn of(named: Vec<PathBuf>, project: &ProjectFiles) -> Result<Self, String> {
        let folders = Folders {
            compared: named.into_iter().collect(),
            passed_over: project.folders.passed_over.clone(),
        };
        let inputs = Inputs::of(&folders, Some(&project.inputs))?;
        let known = |folder: &&PathBuf| !project.compared_at(folder);
        let elsewhere = inputs.folders.keys().filter(known).cloned().collect();
        Ok(Self {
            folders,
            inputs,
            elsewhere,
        })
    }

    pub(crate) fn files(&self) -> impl Iterator<Item = &PathBuf> {
        self.inputs.files.keys()
    }

    /// Links in folders that nobody compared. What they lead to is listed,
    /// and does not show that it was something else before.
    pub(crate) fn links(&self) -> impl Iterator<Item = &PathBuf> {
        let links = self.inputs.links.iter();
        links.filter(|link| link.parent().is_some_and(|f| self.elsewhere.contains(f)))
    }

    /// A file that was written after `when`, or a folder that lost or got
    /// one since.
    pub(crate) fn newer_than(&self, when: Option<std::time::SystemTime>) -> Option<&PathBuf> {
        let mut files = self.inputs.files.iter();
        let written = |mark: &FileMark| mark.stamp.and_then(|s| s.changed());
        let file = files.find(|(_, m)| written(m) > when).map(|(p, _)| p);
        file.or_else(|| {
            let changed = |f: &&PathBuf| {
                let folder = self.inputs.folders.get(*f);
                folder.is_none_or(|f| f.mark.changed() > when)
            };
            self.elsewhere.iter().find(changed)
        })
    }

    /// The first file that is another now, is gone or is new.
    pub(crate) fn changed(&self) -> Option<PathBuf> {
        match Inputs::of(&self.folders, Some(&self.inputs)) {
            Ok(now) => self.inputs.changed(&now).into_iter().next(),
            // One of them is gone, or something writes there now.
            Err(_) => self.folders.compared.first().cloned(),
        }
    }
}

/// The project's files as a build of it found them, all of which stood
/// still while it ran.
#[derive(Debug, Clone)]
pub(crate) struct ProjectFiles {
    folders: Folders,
    inputs: Inputs,
    /// The real places of its folders.
    compared: BTreeSet<PathBuf>,
    /// The real places of what was passed over before the build or after it,
    /// and whether it is the same folder still.
    passed_over: BTreeMap<PathBuf, bool>,
    /// Where the build wrote, and what it ended with there.
    output: PathBuf,
    results: Seal,
}

impl ProjectFiles {
    /// Whether `path` is among what the build made.
    pub(crate) fn wrote_to(&self, path: &Path) -> bool {
        path.starts_with(&self.output)
    }

    /// Whether the folder that `path` is or would be in was compared while
    /// the build ran, so that a file that came or went there was seen.
    fn compared_at(&self, path: &Path) -> bool {
        let folder = path.ancestors().find(|p| p.is_dir());
        let real = folder.and_then(|f| crate::workspace::canonicalize(f).ok());
        real.is_some_and(|real| self.compared.contains(&real))
    }

    /// What was exchanged after `when`, so that the build may have read
    /// something else at `path` than what is there now. A file with a time
    /// of its own that is newer is not looked for.
    pub(crate) fn exchanged(
        &self,
        path: &Path,
        when: Option<std::time::SystemTime>,
    ) -> Option<PathBuf> {
        match way(path, when) {
            Err(link) => Some(link),
            Ok(places) => places
                .iter()
                .find_map(|place| self.exchanged_at(place, when)),
        }
    }

    /// The same for one place without links on the way.
    fn exchanged_at(&self, place: &Path, when: Option<std::time::SystemTime>) -> Option<PathBuf> {
        let above = place.ancestors().skip(1);
        let below: Vec<_> = above
            .filter_map(|f| Some((f, *self.passed_over.get(f)?)))
            .collect();
        if let Some((folder, _)) = below.iter().find(|(_, stayed)| !stayed) {
            return Some((*folder).to_owned());
        }
        if below.is_empty() {
            let folder = place.ancestors().skip(1).find(|f| f.is_dir())?;
            if self.compared.contains(folder) {
                // A file that is not there can have been there meanwhile.
                // The comparison takes a new time of the folder for that of
                // an output folder that came beside it.
                return (!is_there(place) && folder_changed(folder, when))
                    .then(|| folder.to_owned());
            }
            // A folder is listed itself, with its own time. One that the way
            // only goes through is not.
            let through = place.ends_with("..");
            if place.is_dir() && !place.is_symlink() && !through {
                return None;
            }
        }
        exchanged_folder(place, below.last().map(|(top, _)| *top), when)
    }

    /// A link of the project, and what changed after `when` where it leads:
    /// another link, or a folder that nobody compared.
    pub(crate) fn led_elsewhere(
        &self,
        when: Option<std::time::SystemTime>,
    ) -> Option<(&Path, PathBuf)> {
        let mut links = self.inputs.links.iter();
        links.find_map(|link| Some((link.as_path(), self.exchanged(link, when)?)))
    }

    /// Whether `path` is the file the build left, going by `stamp`.
    pub(crate) fn left(&self, path: &Path, stamp: Option<Stamp>) -> bool {
        stamp.is_some() && self.results.stamp(path) == stamp
    }

    /// Why the program that was built from them may not be what a build
    /// would make now. The build tool does not say what code that ran in
    /// the build read, so any file counts. So does any that the build made:
    /// a program can load libraries of its own when it starts.
    pub(crate) fn moved(&self) -> Option<String> {
        match Seal::within(&self.output, MAX_FILES, MAX_BYTES) {
            Err(why) => return Some(why),
            Ok(now) => {
                if let Some(path) = self.results.changes(&now).first() {
                    let name = path.strip_prefix(&self.output).unwrap_or(path);
                    return Some(format!(
                        "{} changed since the program was built, and the program may use it",
                        name.display()
                    ));
                }
            }
        }
        match Inputs::of(&self.folders, Some(&self.inputs)) {
            Err(why) => Some(why),
            Ok(now) => self.inputs.changed(&now).first().map(|path| {
                format!(
                    "{} changed since the program was built, and Sorite cannot tell whether the build used it",
                    in_project(path, &self.folders)
                )
            }),
        }
    }
}

/// Files a build tool said were done, as they were when it said so. No
/// later step of the build has a reason to change them.
#[derive(Debug, Default)]
pub(crate) struct Done {
    files: BTreeMap<PathBuf, Mark>,
    folders: BTreeMap<PathBuf, FolderMark>,
}

impl Done {
    /// Take note of `paths`, which are done now; a folder with all in it.
    /// Past the limit they are not noted, and the whole folder's own limit
    /// says that nothing can be told.
    pub(crate) fn note(&mut self, paths: &[PathBuf]) {
        let mut waiting: Vec<PathBuf> = paths.to_vec();
        while let Some(path) = waiting.pop() {
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                let mark = FolderMark::of(&path);
                let entries = std::fs::read_dir(&path).into_iter().flatten().flatten();
                waiting.extend(entries.map(|e| e.path()));
                if let Some(mark) = mark
                    && self.folders.len() < MAX_FILES
                {
                    self.folders.insert(path, mark);
                }
            } else if self.files.len() < MAX_FILES
                && meta.is_file()
                && let Some(mark) = Mark::of(&path)
            {
                self.files.insert(path, mark);
            }
        }
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn has(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }

    /// The first file that is another in `now`, or folder that is another
    /// on the disk.
    fn differs(&self, now: &Seal) -> Option<PathBuf> {
        self.files
            .iter()
            .find(|(path, mark)| now.files.get(*path) != Some(mark))
            .map(|(path, _)| path.clone())
            .or_else(|| {
                let new = |path: &&PathBuf| {
                    now.stamp(path).is_some()
                        && !self.files.contains_key(*path)
                        && self.folders.keys().any(|f| path.starts_with(f))
                };
                now.files.keys().find(new).cloned()
            })
            .or_else(|| {
                let mut all = self.folders.iter();
                all.find(|(path, was)| FolderMark::of(path) != Some(**was))
                    .map(|(path, _)| path.clone())
            })
    }
}

/// What can be said about a build that ended.
#[derive(Debug, Default)]
pub(crate) struct Finished {
    /// Why nothing can be said about what it made.
    pub(crate) doubt: Option<String>,
    /// What it was made from.
    pub(crate) files: Option<ProjectFiles>,
}

/// Later than the clock's last step, so that a file that is changed after
/// this has another time than one that was written before.
fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(20));
}

/// Folders one Sorite has at once, over every agent run.
pub(crate) const MAX_FOLDERS: usize = 2;
const PREFIX: &str = "sorite-build-";

/// A folder of Sorite's own that one agent run builds one project in.
/// Removed when it is dropped.
#[derive(Debug)]
pub(crate) struct AgentOutput {
    dir: Option<tempfile::TempDir>,
    /// Held as long as the folder is used; the system lets go of it when
    /// Sorite ends in any way.
    lock: Option<std::fs::File>,
    path: PathBuf,
    made_at: Instant,
    /// Which folder `dir` and `path` are, where the system says so.
    identity: [Option<(u64, u64)>; 2],
    max_bytes: AtomicU64,
    /// The project when the build that runs began.
    inputs: Mutex<Option<Inputs>>,
}

/// The device and file number of a folder itself, never of what a link
/// leads to.
fn identity(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    Some((0, 0))
}

/// Remove folders whose Sorite is gone: it was ended before it could.
fn remove_abandoned(runs: &Path) {
    for entry in std::fs::read_dir(runs).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(PREFIX)
            && lock_of(&entry.path()) == Some(false)
        {
            let _ = remove_folder(&entry.path());
        }
    }
}

impl AgentOutput {
    pub(crate) fn new(cache: &Path) -> Result<Self, String> {
        let failed = |e: std::io::Error| format!("no folder for the build: {e}");
        let dir = crate::tool_runs::private_folder(cache, PREFIX).map_err(failed)?;
        if let Some(runs) = dir.path().parent() {
            remove_abandoned(runs);
        }
        // Under its name only once it is held: another Sorite that starts a
        // build in between would take this folder for an abandoned one.
        let new = dir.path().join("new");
        let lock = std::fs::File::create_new(&new).map_err(failed)?;
        lock.try_lock()
            .map_err(|_| "no folder for the build: it is in use".to_owned())?;
        std::fs::rename(&new, dir.path().join(LOCK)).map_err(failed)?;
        let path = dir.path().join("out");
        std::fs::create_dir(&path).map_err(failed)?;
        // Named to the build tool as the system names it, so that what the
        // tool reports can be found again.
        let path = crate::workspace::canonicalize(&path).map_err(failed)?;
        Ok(Self {
            identity: [identity(dir.path()), identity(&path)],
            dir: Some(dir),
            lock: Some(lock),
            path,
            made_at: Instant::now(),
            max_bytes: AtomicU64::new(MAX_BYTES),
            inputs: Mutex::default(),
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn made_at(&self) -> Instant {
        self.made_at
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn limit_for_test(&self, bytes: u64) {
        self.max_bytes.store(bytes, Ordering::Relaxed);
    }

    fn inputs(&self) -> MutexGuard<'_, Option<Inputs>> {
        self.inputs.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Refuse a folder that is not the one that was made here: through a
    /// link in its place, files elsewhere would be removed.
    fn in_place(&self) -> Result<(), String> {
        let same = identity(&self.path).is_some_and(|now| Some(now) == self.identity[1])
            && crate::workspace::canonicalize(&self.path).is_ok_and(|p| p == self.path);
        same.then_some(())
            .ok_or_else(|| "something else is in the place of the build's folder".to_owned())
    }

    fn seal(&self) -> Result<Seal, String> {
        self.in_place()?;
        Seal::within(
            &self.path,
            MAX_FILES,
            self.max_bytes.load(Ordering::Relaxed),
        )
    }

    /// Whether the folder holds more than it may, for a build that runs.
    pub(crate) fn too_large(&self) -> bool {
        let mut left = self.max_bytes.load(Ordering::Relaxed);
        let mut waiting = vec![self.path.clone()];
        while let Some(folder) = waiting.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                // Of the entry itself; files come and go meanwhile.
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_dir() {
                    waiting.push(entry.path());
                } else if meta.len() > left {
                    return true;
                } else {
                    left -= meta.len();
                }
            }
        }
        false
    }

    /// Right before a build: remove what the last one made, and look at the
    /// project below `folders`.
    pub(crate) fn begin(&self, folders: &Folders) -> Result<(), String> {
        self.inputs().take();
        self.in_place()?;
        self.empty()?;
        settle();
        let found = Inputs::of(folders, None)?;
        *self.inputs() = Some(found);
        Ok(())
    }

    /// After a build that made its program. `made`: what the tool says it
    /// made; `done`: what was done before the end.
    pub(crate) fn finish(
        &self,
        folders: &Folders,
        results: &dyn BuildResults,
        made: &[PathBuf],
        done: &Done,
    ) -> Finished {
        self.look(folders, results, made, done).map_or_else(
            |why| Finished {
                doubt: Some(why),
                files: None,
            },
            |files| Finished {
                doubt: None,
                files: Some(files),
            },
        )
    }

    fn look(
        &self,
        folders: &Folders,
        results: &dyn BuildResults,
        made: &[PathBuf],
        done: &Done,
    ) -> Result<ProjectFiles, String> {
        let inputs = self.inputs().take().ok_or("the build was not compared")?;
        if let Some(why) = results.doubt() {
            return Err(why);
        }
        settle();
        let now = self.seal().inspect_err(|_| self.discard())?;
        if let Some(path) = done.differs(&now) {
            return Err(format!(
                "{} changed after the build had made it, while the program was built",
                self.name(&path)
            ));
        }
        let files: Vec<PathBuf> = now.files.keys().cloned().collect();
        if let Some(path) = results.unexplained(&self.path, &files, made) {
            return Err(format!(
                "{} is among the build's results, and not from a step of the build that Sorite knows",
                self.name(&path)
            ));
        }
        let is = Inputs::of(folders, Some(&inputs))?;
        if let Some(path) = inputs.touched(&is) {
            return Err(format!(
                "{} changed while the program was built",
                in_project(&path, folders)
            ));
        }
        let real = |folder: &PathBuf| crate::workspace::canonicalize(folder).ok();
        let all = |of: &Inputs| -> BTreeMap<PathBuf, Option<(u64, u64)>> {
            let found = of.folders.values().flat_map(|f| f.passed_over.clone());
            found.collect()
        };
        let (before, after) = (all(&inputs), all(&is));
        let both: BTreeSet<&PathBuf> = before.keys().chain(after.keys()).collect();
        // Without an identity, only the folder around it says that nothing
        // was moved there.
        let around = |of: &Inputs, path: &Path| Some(of.folders.get(path.parent()?)?.mark);
        let stayed = |path: &&PathBuf| {
            before.get(*path) == after.get(*path)
                && (cfg!(unix) || around(&inputs, path) == around(&is, path))
        };
        let mut passed_over = BTreeMap::new();
        for path in &both {
            let place = resolved(path).unwrap_or_else(|| (*path).clone());
            *passed_over.entry(place).or_insert(true) &= stayed(path);
        }
        Ok(ProjectFiles {
            compared: is.folders.keys().filter_map(real).collect(),
            passed_over,
            folders: folders.clone(),
            inputs: is,
            output: self.path.clone(),
            results: now,
        })
    }

    fn name(&self, path: &Path) -> String {
        let rel = path.strip_prefix(&self.path).unwrap_or(path);
        rel.display().to_string()
    }

    /// Remove what is here now, and not when the next build starts.
    pub(crate) fn discard(&self) {
        if let Err(why) = self.in_place().and_then(|()| self.empty()) {
            log::warn!("{why}");
        }
    }

    fn empty(&self) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("what the last build made cannot be removed: {e}");
        for entry in std::fs::read_dir(&self.path).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            if entry.file_type().map_err(failed)?.is_dir() {
                remove_folder(&entry.path()).map_err(failed)?;
            } else {
                std::fs::remove_file(entry.path()).map_err(failed)?;
            }
        }
        Ok(())
    }
}

impl Drop for AgentOutput {
    fn drop(&mut self) {
        let mut dir = self.dir.take();
        let lock = self.lock.take();
        // Something else in its place is not Sorite's to remove.
        let same = |d: &tempfile::TempDir| {
            self.identity[0].is_some() && identity(d.path()) == self.identity[0]
        };
        if !dir.as_ref().is_some_and(same)
            && let Some(dir) = dir.take()
        {
            // On its own: a message nobody reads is not put together.
            let kept = dir.keep();
            log::warn!("{} is not removed: it was exchanged", kept.display());
        }
        // Gigabytes take a while to remove. Without a thread it is done here.
        let _ = std::thread::Builder::new()
            .name("agent-build-folder".into())
            .spawn(move || {
                // Windows removes no file that is open.
                drop(lock);
                if let Some(dir) = dir
                    && let Err(why) = remove_folder(&dir.keep())
                {
                    log::warn!("the folder of an agent's build stays: {why}");
                }
            });
    }
}

/// `path` for a person, from the outermost of `folders` it is in.
fn in_project(path: &Path, folders: &Folders) -> String {
    let outer = folders
        .compared
        .iter()
        .filter(|f| path.starts_with(f))
        .min_by_key(|f| f.components().count());
    let rel = outer
        .and_then(|f| path.strip_prefix(f).ok())
        // The project's own folder is called by its name.
        .filter(|rel| !rel.as_os_str().is_empty())
        .or_else(|| path.file_name().map(Path::new));
    rel.unwrap_or(path).display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn folder() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("debug/deps")).unwrap();
        fs::write(dir.path().join("debug/app"), "app").unwrap();
        fs::write(dir.path().join("debug/deps/lib"), "good").unwrap();
        dir
    }

    /// Exchange `path` for something of the same length and give it back
    /// the time of its last write.
    fn exchange(path: &Path, text: &str) {
        let before = fs::metadata(path).unwrap();
        assert_eq!(before.len(), text.len() as u64);
        fs::write(path, text).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(before.modified().unwrap()).unwrap();
    }

    #[test]
    fn an_exchanged_file_shows_although_its_length_and_time_are_the_same() {
        let dir = folder();
        let lib = dir.path().join("debug/deps/lib");
        let seal = Seal::of(dir.path()).unwrap();
        assert!(seal.changes(&Seal::of(dir.path()).unwrap()).is_empty());
        assert_eq!((seal.len(), seal.bytes()), (2, 7));
        // Later than the clock's last step.
        std::thread::sleep(std::time::Duration::from_millis(20));
        exchange(&lib, "evil");
        let now = Seal::of(dir.path()).unwrap();
        assert_eq!(seal.changes(&now), [lib]);
    }

    /// Content alone would say that nothing happened, and the build may
    /// have read the other one meanwhile.
    #[cfg(unix)]
    #[test]
    fn a_file_that_was_exchanged_and_put_back_shows() {
        let dir = folder();
        let lib = dir.path().join("debug/deps/lib");
        let seal = Seal::of(dir.path()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        exchange(&lib, "evil");
        exchange(&lib, "good");
        assert_eq!(seal.changes(&Seal::of(dir.path()).unwrap()), [lib]);
    }

    /// The person's own builds ask this of files that are not there.
    #[cfg(unix)]
    #[test]
    fn where_a_link_led_shows_however_the_link_is_written() {
        let dir = folder();
        let base = crate::workspace::canonicalize(dir.path()).unwrap();
        for (n, to) in ["../deep/v1", "../deep/v1/", "../deep/v1/."]
            .into_iter()
            .enumerate()
        {
            let base = base.join(n.to_string());
            std::fs::create_dir_all(base.join("deep/v1")).unwrap();
            std::fs::create_dir(base.join("data")).unwrap();
            std::os::unix::fs::symlink(to, base.join("data/current")).unwrap();
            settle();
            let when = Some(std::time::SystemTime::now());
            settle();
            let named = base.join("data/current/text");
            assert_eq!(exchanged(&named, when), None, "{to}");
            std::fs::remove_dir(base.join("deep/v1")).unwrap();
            assert_eq!(exchanged(&named, when), Some(base.join("deep")), "{to}");
        }
    }

    #[cfg(unix)]
    struct Steps(u64);

    #[cfg(unix)]
    impl Steps {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }

        fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
            of[self.below(of.len())]
        }
    }

    /// Which file is at `path`, and for a folder what is in it, also through
    /// links.
    #[cfg(unix)]
    fn what_is_at(path: &Path, depth: usize) -> Vec<(u64, u64)> {
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = fs::metadata(path) else {
            return vec![(0, 0)];
        };
        let mut found = vec![(meta.dev(), meta.ino())];
        if depth > 0 && meta.is_dir() {
            for name in PLACES {
                found.extend(what_is_at(&path.join(name), depth - 1));
            }
        }
        found
    }

    #[cfg(unix)]
    const PLACES: [&str; 3] = ["x", "y", "f"];

    /// Random folders with files and links to each other, written in every
    /// way, and random changes, some of them undone. Whenever at any time
    /// something else was at a place than at the end, `shows` has to say so.
    /// It gets the time before the changes and what `begin` returned, and
    /// returns nothing when everything is in doubt anyway. Most changes are
    /// in `changing`.
    #[cfg(unix)]
    fn change_at_random<T>(
        rounds: usize,
        folders: &[&str],
        changing: &[&str],
        begin: impl Fn(&Path) -> T,
        shows: impl Fn(&mut T, &Path, Option<std::time::SystemTime>) -> Option<bool>,
    ) {
        use std::os::unix::fs::symlink;
        let mut steps = Steps(0x2545_f491_4f6c_dd1d);
        let dir = folder();
        let base = crate::workspace::canonicalize(dir.path()).unwrap();
        let (mut shown, mut quiet) = (0, 0);
        for round in 0..rounds {
            let base = base.join(round.to_string());
            let spare = base.join("spare");
            fs::create_dir_all(&spare).unwrap();
            let put = |folder: &str, name: &str, steps: &mut Steps| {
                let at = base.join(folder).join(name);
                let _ = fs::remove_file(&at);
                let up = "../".repeat(Path::new(folder).components().count());
                let mut to = match steps.below(3) {
                    0 => format!("{up}{}", steps.one(folders)),
                    1 => {
                        let next = Path::new(steps.one(folders)).file_name().unwrap();
                        format!("{up}{}/../{}", steps.one(folders), next.display())
                    }
                    _ => base.join(steps.one(folders)).display().to_string(),
                };
                if steps.below(2) == 0 {
                    to = format!("{to}/{}", steps.one(&PLACES));
                }
                // A link of the project alone puts everything in doubt.
                let links = changing.contains(&folder) || steps.below(12) == 0;
                match steps.below(6) {
                    0 => {}
                    1..=3 if links => symlink(to + steps.one(&["", "/", "/."]), at).unwrap(),
                    _ => fs::write(at, "x").unwrap(),
                }
            };
            for folder in folders {
                fs::create_dir_all(base.join(folder)).unwrap();
                for name in PLACES {
                    put(folder, name, &mut steps);
                }
            }
            let mut ways = Vec::new();
            for _ in 0..12 {
                let mut way = base.join(steps.one(folders)).join(steps.one(&["x", "y"]));
                if steps.below(3) > 0 {
                    way = way.join(steps.one(&PLACES));
                }
                if steps.below(3) == 0 {
                    way = way.join("..").join(steps.one(&PLACES));
                }
                ways.push(way);
            }
            let see = || -> Vec<_> { ways.iter().map(|way| what_is_at(way, 2)).collect() };
            settle();
            let mut began = begin(&base);
            let when = Some(std::time::SystemTime::now());
            settle();
            let mut seen = vec![see()];
            for _ in 0..1 + steps.below(4) {
                let of = if steps.below(8) == 0 {
                    folders
                } else {
                    changing
                };
                let (name, place) = (steps.one(of), steps.one(&PLACES));
                let folder = base.join(name);
                let entry = folder.join(place);
                if !folder.is_dir() {
                    continue;
                }
                let away = |what: &Path, seen: &mut Vec<_>| {
                    fs::rename(what, spare.join("away")).unwrap();
                    seen.push(see());
                    fs::rename(spare.join("away"), what).unwrap();
                };
                // Outside the project a folder further up than the nearest is
                // not judged (ADR 0118, what stays open).
                let holds = |f: &&str| f.strip_prefix(name).is_some_and(|f| f.starts_with('/'));
                let open = !name.starts_with('p') && folders.iter().any(holds);
                match steps.below(5) {
                    0 => put(name, place, &mut steps),
                    // Something else beside it, which is no change.
                    1 => fs::write(folder.join("beside"), "").unwrap(),
                    2 if is_there(&entry) => away(&entry, &mut seen),
                    3 if !open => away(&folder, &mut seen),
                    4 => fs::remove_dir_all(&folder).unwrap(),
                    _ => {}
                }
                seen.push(see());
            }
            let last = see();
            for (n, way) in ways.iter().enumerate() {
                let another = seen.iter().any(|s| s[n] != last[n]);
                let Some(shows) = shows(&mut began, way, when) else {
                    continue;
                };
                assert!(shows || !another, "round {round}: {}", way.display());
                shown += usize::from(another);
                quiet += usize::from(!shows);
            }
        }
        // Both happen, or the test shows nothing.
        assert!(shown.min(quiet) > rounds / 4, "{shown} {quiet}");
    }

    /// The time of a file itself is looked at elsewhere.
    #[cfg(unix)]
    fn is_newer(file: &Path, when: Option<std::time::SystemTime>) -> bool {
        fs::metadata(file).is_ok_and(|m| m.is_file() && Stamp::of(file).unwrap().changed() > when)
    }

    /// For the person's builds, which say nothing about folders.
    #[cfg(unix)]
    #[test]
    fn whatever_else_was_at_a_place_for_a_while_shows() {
        let begin = |_: &Path| ();
        let places = ["a", "a/e", "b", "b/e"];
        change_at_random(80, &places, &places, begin, |(), way, when| {
            Some(way.is_dir() || is_newer(way, when) || exchanged(way, when).is_some())
        });
    }

    /// For the builds of an agent: a project, packages in it that are not
    /// compared, and what lies beside it.
    #[cfg(unix)]
    #[test]
    fn whatever_else_a_build_of_the_project_could_read_shows() {
        type Began = (AgentOutput, Folders, Option<Finished>);
        let begin = |base: &Path| -> Began {
            let out = AgentOutput::new(&base.join("cache")).unwrap();
            let folders = Folders {
                passed_over: BTreeSet::from([base.join("p/target")]),
                compared: BTreeSet::from([base.join("p")]),
            };
            out.begin(&folders).unwrap();
            (out, folders, None)
        };
        let elsewhere = ["p/node_modules", "p/node_modules/q", "d", "d/e"];
        let places = ["p", "p/s"].into_iter().chain(elsewhere);
        let places: Vec<_> = places.collect();
        let shows = |(out, folders, end): &mut Began, way: &Path, when| {
            let end = end.get_or_insert_with(|| out.finish(folders, &Tool, &[], &Done::default()));
            let files = end.files.as_ref()?;
            if files.led_elsewhere(when).is_some() {
                return None;
            }
            if files.exchanged(way, when).is_some() {
                return Some(true);
            }
            if !way.is_dir() {
                return Some(is_newer(way, when));
            }
            let shows = Listed::of(vec![way.to_owned()], files).map_or(true, |listed| {
                let mut links = listed.links();
                listed.newer_than(when).is_some()
                    || links.any(|link| files.exchanged(link, when).is_some())
            });
            Some(shows)
        };
        change_at_random(80, &places, &elsewhere, begin, shows);
    }

    #[test]
    fn new_and_missing_files_show() {
        let dir = folder();
        let seal = Seal::of(dir.path()).unwrap();
        let new = dir.path().join("debug/deps/new");
        fs::write(&new, "").unwrap();
        assert_eq!(seal.changes(&Seal::of(dir.path()).unwrap()), [&*new]);
        fs::remove_file(new).unwrap();
        fs::remove_file(dir.path().join("debug/app")).unwrap();
        assert_eq!(
            seal.changes(&Seal::of(dir.path()).unwrap()),
            [dir.path().join("debug/app")]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_where_it_leads_and_is_not_followed() {
        let dir = folder();
        let elsewhere = tempfile::tempdir().unwrap();
        fs::write(elsewhere.path().join("far"), "far").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(elsewhere.path(), &link).unwrap();
        let seal = Seal::of(dir.path()).unwrap();
        assert_eq!(seal.len(), 3);
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        assert_eq!(seal.changes(&Seal::of(dir.path()).unwrap()), [link]);
    }

    /// A tool that names what it made.
    #[derive(Debug)]
    struct Tool;

    impl BuildResults for Tool {
        fn unexplained(&self, _: &Path, files: &[PathBuf], made: &[PathBuf]) -> Option<PathBuf> {
            files.iter().find(|p| !made.contains(p)).cloned()
        }
    }

    struct Case {
        dir: tempfile::TempDir,
        out: AgentOutput,
        folders: Folders,
    }

    impl Case {
        /// A project beside a folder in which a build of it began and made
        /// `lib` and `own`.
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let project = dir.path().join("project");
            fs::create_dir_all(project.join("tools")).unwrap();
            fs::write(project.join("tools/gen.sh"), "one").unwrap();
            fs::write(project.join("lib.rs"), "one").unwrap();
            let out = AgentOutput::new(&dir.path().join("cache")).unwrap();
            let case = Self {
                dir,
                out,
                folders: Folders {
                    passed_over: BTreeSet::from([project.join("target")]),
                    compared: BTreeSet::from([project]),
                },
            };
            case.build();
            case
        }

        fn build(&self) {
            assert_eq!(self.begin(), Ok(()));
            fs::write(self.made("lib"), "good").unwrap();
            fs::write(self.made("own"), "mine").unwrap();
        }

        fn made(&self, name: &str) -> PathBuf {
            self.out.path().join(name)
        }

        fn source(&self, name: &str) -> PathBuf {
            self.dir.path().join("project").join(name)
        }

        fn begin(&self) -> Result<(), String> {
            self.out.begin(&self.folders)
        }

        fn finish(&self, made: &[&str]) -> Finished {
            let made: Vec<_> = made.iter().map(|n| self.made(n)).collect();
            let done = Done::default();
            self.out.finish(&self.folders, &Tool, &made, &done)
        }

        fn files(&self) -> ProjectFiles {
            let end = self.finish(&["lib", "own"]);
            assert_eq!(end.doubt, None);
            end.files.unwrap()
        }
    }

    #[test]
    fn a_build_finds_nothing_of_the_one_before_it() {
        let case = Case::new();
        assert_eq!(case.files().moved(), None);
        assert_eq!(case.begin(), Ok(()));
        assert_eq!(fs::read_dir(case.out.path()).unwrap().count(), 0);
    }

    #[test]
    fn what_no_step_of_the_build_made_leaves_it_in_doubt() {
        let case = Case::new();
        assert_eq!(case.finish(&["lib", "own"]).doubt, None);
        // Said once: it is not asked about without another build.
        assert!(case.finish(&["lib", "own"]).doubt.is_some());
        case.build();
        fs::write(case.made("new"), "").unwrap();
        let end = case.finish(&["lib", "own"]);
        assert!(end.doubt.is_some_and(|why| why.contains("new")) && end.files.is_none());
    }

    /// Even though the build made them: it did so before.
    #[test]
    fn what_changes_after_the_tool_said_it_was_done_leaves_it_in_doubt() {
        let changes: &[Option<fn(&Case)>] = &[
            None,
            Some(|case| exchange(&case.made("own"), "evil")),
            Some(|case| exchange(&case.made("out/text"), "evil")),
            Some(|case| fs::write(case.made("out/new"), "").unwrap()),
            // The whole folder, for a while. On Windows only the folder
            // above it shows that, where the build goes on.
            #[cfg(unix)]
            Some(|case| swap_for_a_while(&case.made("out"))),
        ];
        for change in changes {
            let case = Case::new();
            fs::create_dir(case.made("out")).unwrap();
            fs::write(case.made("out/text"), "good").unwrap();
            let mut done = Done::default();
            done.note(&[case.made("own"), case.made("out")]);
            settle();
            if let Some(change) = change {
                change(&case);
            }
            let made = ["lib", "own", "out/text", "out/new"].map(|n| case.made(n));
            let end = case.out.finish(&case.folders, &Tool, &made, &done);
            assert_eq!(end.doubt.is_some(), change.is_some(), "{end:?}");
        }
    }

    /// Put another folder in the place of `path`, and then the old one again.
    fn swap_for_a_while(path: &Path) {
        let aside = path.with_extension("aside");
        fs::rename(path, &aside).unwrap();
        fs::create_dir(path).unwrap();
        fs::remove_dir(path).unwrap();
        fs::rename(&aside, path).unwrap();
    }

    /// Also one that is as it was again when the build ends.
    #[test]
    fn a_project_file_written_during_the_build_leaves_it_in_doubt() {
        let case = Case::new();
        fs::write(case.source("tools/gen.sh"), "two").unwrap();
        fs::write(case.source("tools/gen.sh"), "one").unwrap();
        let end = case.finish(&["lib", "own"]);
        assert!(end.doubt.is_some_and(|why| why.contains("gen.sh")));
        // With its folder.
        case.build();
        swap_for_a_while(&case.source("tools"));
        let end = case.finish(&["lib", "own"]);
        assert!(end.doubt.is_some_and(|why| why.contains("changed while")));
        // Where the person's own builds write, from the first one on.
        case.build();
        fs::create_dir(case.source("target")).unwrap();
        fs::write(case.source("target/made"), "x").unwrap();
        assert_eq!(case.finish(&["lib", "own"]).doubt, None);
        case.build();
        fs::write(case.source("target/made"), "y").unwrap();
        assert_eq!(case.finish(&["lib", "own"]).doubt, None);
    }

    #[test]
    fn a_file_that_changes_after_the_build_shows() {
        let case = Case::new();
        let files = case.files();
        exchange(&case.source("tools/gen.sh"), "two");
        assert!(files.moved().is_some_and(|why| why.contains("gen.sh")));
        exchange(&case.source("tools/gen.sh"), "one");
        assert_eq!(files.moved(), None);
        fs::write(case.source("new"), "").unwrap();
        assert!(files.moved().is_some_and(|why| why.contains("new")));
        fs::remove_file(case.source("new")).unwrap();
        // A program can load a library that the build made.
        exchange(&case.made("lib"), "evil");
        assert!(files.moved().is_some_and(|why| why.contains("lib")));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_or_another_folder_in_its_place_is_not_touched() {
        let case = Case::new();
        let own = case.out.path().to_path_buf();
        let elsewhere = case.dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join("mine"), "mine").unwrap();
        fs::rename(&own, case.dir.path().join("moved")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &own).unwrap();
        assert!(case.begin().is_err());
        assert!(elsewhere.join("mine").exists());
        fs::remove_file(&own).unwrap();
        fs::rename(&elsewhere, &own).unwrap();
        assert!(case.begin().is_err());
        assert!(own.join("mine").exists());
        // Nor when Sorite is done with it.
        let whole = own.parent().unwrap().to_path_buf();
        fs::rename(&whole, case.dir.path().join("whole")).unwrap();
        fs::create_dir(&whole).unwrap();
        fs::write(whole.join("mine"), "mine").unwrap();
        let Case { dir: _dir, out, .. } = case;
        drop(out);
        // Longer than the thread that removes the right one takes.
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(whole.join("mine").exists());
    }

    #[cfg(unix)]
    #[test]
    fn files_behind_a_link_to_a_folder_count_and_a_circle_ends() {
        let case = Case::new();
        let elsewhere = case.dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join("far"), "one").unwrap();
        std::os::unix::fs::symlink(&elsewhere, case.source("link")).unwrap();
        std::os::unix::fs::symlink(case.source(""), case.source("circle")).unwrap();
        std::os::unix::fs::symlink("nowhere", case.source("broken")).unwrap();
        case.build();
        let files = case.files();
        assert_eq!(files.moved(), None);
        fs::write(elsewhere.join("far"), "two").unwrap();
        assert!(files.moved().is_some_and(|why| why.contains("far")));
    }

    #[test]
    fn a_folder_that_grew_too_large_is_emptied() {
        let case = Case::new();
        assert!(!case.out.too_large());
        case.out.limit_for_test(10);
        fs::write(case.made("own"), "far too much").unwrap();
        assert!(case.out.too_large());
        assert!(case.finish(&["lib", "own"]).doubt.is_some());
        assert_eq!(fs::read_dir(case.out.path()).unwrap().count(), 0);
    }

    /// One that a Sorite which was ended left behind goes, and one that is
    /// used stays.
    #[test]
    fn folders_nobody_uses_are_removed_by_the_next_one() {
        let case = Case::new();
        let cache = case.dir.path().join("cache");
        let left = cache.join("runs/sorite-build-left");
        fs::create_dir_all(left.join("out")).unwrap();
        fs::write(left.join(LOCK), "").unwrap();
        let _other = AgentOutput::new(&cache).unwrap();
        assert!(!left.exists());
        assert!(case.made("lib").exists());
        // However long ago it was made: anyone who wants a folder looks for
        // old ones.
        let runs = cache.join("runs");
        let own = case.out.path().parent().unwrap();
        let long_ago =
            std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 24 * 3600);
        let old = runs.join("sorite-other");
        fs::create_dir(&old).unwrap();
        for folder in [own, &old] {
            let mut options = fs::OpenOptions::new();
            options.read(true);
            // Windows opens a folder only when asked to, and to write its
            // times only when that is asked for too.
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
                const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
                options
                    .access_mode(FILE_WRITE_ATTRIBUTES)
                    .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
            }
            let opened = options.open(folder).unwrap();
            opened.set_modified(long_ago).unwrap();
        }
        drop(crate::tool_runs::private_folder(&cache, "sorite-x-").unwrap());
        assert!(!old.exists());
        assert!(case.made("lib").exists());
    }

    #[test]
    fn the_folder_goes_with_its_owner() {
        let Case { dir: _dir, out, .. } = Case::new();
        let path = out.path().parent().unwrap().to_path_buf();
        drop(out);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while path.exists() {
            assert!(std::time::Instant::now() < until, "still there");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn too_much_or_nothing_readable_is_not_vouched_for() {
        let dir = folder();
        assert!(Seal::within(dir.path(), 2, 7).is_ok());
        assert!(Seal::within(dir.path(), 1, 7).is_err());
        assert!(Seal::within(dir.path(), 2, 6).is_err());
        assert!(Seal::of(&dir.path().join("none")).is_err());
    }
}
