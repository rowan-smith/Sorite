//! What an output folder held when Sorite last looked (ADR 0118, "results
//! that a build takes over").
//!
//! A build tool takes what an earlier build left for its own work: compiled
//! build scripts, which it then runs, and libraries, which it links. It
//! goes by times, so it does not notice what something else put there. A
//! [`Seal`] says which files a folder had and that they are still those.
//!
//! Kept in memory only: a seal beside the files could be exchanged with
//! them. Reads the disk; never used on the owner thread.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::SystemTime;

use crate::build_fingerprint::{FileMark, Stamp};

/// Files one folder may have; past it nothing is said about it.
const MAX_FILES: usize = 100_000;
/// What a folder may hold in all. Larger ones are emptied after the build.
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

/// The files of a folder at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Seal {
    files: BTreeMap<PathBuf, Mark>,
    bytes: u64,
}

impl Seal {
    /// Look at every file below `folder`. An error means that nothing can
    /// be said about it, and what is in it must not be used again.
    pub(crate) fn of(folder: &Path) -> Result<Self, String> {
        Self::within(folder, MAX_FILES, MAX_BYTES)
    }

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
                    let stamp = Stamp::of(&path)
                        .filter(|_| kind.is_file())
                        .ok_or_else(|| unreadable(&path))?;
                    found.bytes = found.bytes.saturating_add(stamp.len());
                    if found.bytes > max_bytes {
                        return Err("the build's results are larger than Sorite keeps".into());
                    }
                    if cfg!(unix) {
                        Mark::Stamp(stamp)
                    } else {
                        let mark = FileMark::read(&path, stamp.len());
                        if mark.stamp.is_none() || mark.content.is_none() {
                            return Err(unreadable(&path));
                        }
                        Mark::Content(mark)
                    }
                };
                found.files.insert(path, mark);
                if found.files.len() > max_files {
                    return Err("the build made more files than Sorite compares".into());
                }
            }
        }
        Ok(found)
    }

    /// The first file that is not as `self` says, is missing or is new.
    pub(crate) fn differs(&self, now: &Self) -> Option<PathBuf> {
        self.files
            .iter()
            .find(|(path, mark)| now.files.get(*path) != Some(mark))
            .or_else(|| {
                now.files
                    .iter()
                    .find(|(path, _)| !self.files.contains_key(*path))
            })
            .map(|(path, _)| path.clone())
    }

    /// The first of `paths` that is not the file it was, for those a build
    /// said it did not have to make.
    pub(crate) fn differs_at<'p>(&self, now: &Self, paths: &'p [PathBuf]) -> Option<&'p Path> {
        paths
            .iter()
            .find(|p| {
                let was = self.files.get(*p);
                was.is_none() || was != now.files.get(*p)
            })
            .map(PathBuf::as_path)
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
/// that it is a cache (`CACHEDIR.TAG`) is passed over too.
const TOOL_FOLDERS: [&str; 6] = [
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    ".venv",
    "__pycache__",
];

/// The files of a project at one moment. Code that runs in a build can read
/// or start any of them without the build tool knowing.
#[derive(Debug, Clone, Default)]
struct Inputs(BTreeMap<PathBuf, FileMark>);

impl Inputs {
    /// Read the files below `folders`; those that are still as `before`
    /// says are not read again.
    fn of(folders: &BTreeSet<PathBuf>, before: Option<&Self>) -> Result<Self, String> {
        let mut found = BTreeMap::new();
        let mut left = MAX_INPUT_BYTES;
        let mut waiting: Vec<PathBuf> = folders.iter().cloned().collect();
        let mut seen = BTreeSet::new();
        while let Some(folder) = waiting.pop() {
            if !seen.insert(folder.clone()) || folder.join("CACHEDIR.TAG").is_file() {
                continue;
            }
            let entries = std::fs::read_dir(&folder)
                .map_err(|_| format!("{} cannot be read", folder.display()))?;
            for entry in entries.flatten() {
                let path = entry.path();
                if entry.file_type().is_ok_and(|k| k.is_dir()) {
                    let tools = TOOL_FOLDERS.iter().any(|t| entry.file_name() == *t);
                    if !tools {
                        waiting.push(path);
                    }
                    continue;
                }
                let known = before
                    .and_then(|b| b.0.get(&path))
                    .filter(|m| cfg!(unix) && m.stamp.is_some() && m.stamp == Stamp::of(&path));
                let mark = match known {
                    Some(mark) => mark.clone(),
                    None => FileMark::read(&path, left),
                };
                left -= mark.stamp.map_or(0, |s| s.len()).min(left);
                found.insert(path, mark);
                if found.len() > MAX_INPUTS || left == 0 {
                    return Err("the project has more files than Sorite compares".into());
                }
            }
        }
        Ok(Self(found))
    }

    /// The first file that changed since `self` without the build tool
    /// surely noticing: it goes by the times of its own sources, and
    /// `ended` is when it last looked.
    fn unnoticed(&self, now: &Self, sources: &[&str], ended: SystemTime) -> Option<PathBuf> {
        let same = |a: &FileMark, b: &FileMark| match (&a.content, &b.content) {
            (Some(a), Some(b)) => a == b,
            _ => a.stamp.is_some() && a.stamp == b.stamp,
        };
        let source = |path: &Path| {
            let ending = path.extension().and_then(OsStr::to_str);
            ending.is_some_and(|e| sources.contains(&e))
        };
        self.0
            .keys()
            .chain(now.0.keys())
            .find(|path| match (self.0.get(*path), now.0.get(*path)) {
                (Some(was), Some(is)) if same(was, is) => false,
                (_, Some(is)) if source(path) => is
                    .stamp
                    .and_then(|s| s.modified())
                    .is_none_or(|t| t <= ended),
                _ => true,
            })
            .cloned()
    }
}

/// What a build found of earlier ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reuse {
    /// Nothing: the first build here.
    First,
    /// Results of an earlier one, every file as it left it.
    Kept,
    /// They were removed, for this reason, and everything is built again.
    Emptied(String),
}

/// What code that runs in the build can read.
#[derive(Debug, Clone, Default)]
pub(crate) struct Readable {
    /// The project and its packages elsewhere; none when the build runs no
    /// code of the project.
    pub(crate) folders: BTreeSet<PathBuf>,
    /// Endings whose changes the build tool notices by itself.
    pub(crate) sources: &'static [&'static str],
}

#[derive(Debug, Default)]
struct Known {
    /// After the last build, if everything about it was seen.
    after: Option<(Seal, SystemTime)>,
    inputs: Option<Inputs>,
    /// Before the one that runs.
    before: Option<Seal>,
    /// Something was built here.
    used: bool,
}

/// A folder of Sorite's own that one agent run builds one project in.
/// Removed when it is dropped.
#[derive(Debug)]
pub(crate) struct AgentOutput {
    dir: Option<tempfile::TempDir>,
    path: PathBuf,
    known: Mutex<Known>,
}

impl AgentOutput {
    pub(crate) fn new(cache: &Path) -> Result<Self, String> {
        let failed = |e: std::io::Error| format!("no folder for the build: {e}");
        let dir = crate::tool_runs::private_folder(cache, "sorite-build-").map_err(failed)?;
        // Named to the build tool as the system names it, so that what the
        // tool reports can be found again.
        let path = crate::workspace::canonicalize(dir.path()).map_err(failed)?;
        Ok(Self {
            dir: Some(dir),
            path,
            known: Mutex::default(),
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Right before a build: see whether what is here is what the last one
    /// left and whether the build tool would notice what changed since.
    /// Empties the folder if not.
    pub(crate) fn begin(&self, readable: &Readable) -> Result<Reuse, String> {
        let mut known = self.known();
        let used = std::mem::replace(&mut known.used, true);
        // Taken out: a build that is stopped leaves nothing to rely on.
        let after = known.after.take();
        let old = known.inputs.take();
        let inputs = Inputs::of(&readable.folders, old.as_ref());
        let why = match (&after, &old, &inputs) {
            _ if !used => None,
            (Some((seal, ended)), Some(old), Ok(now)) => match Seal::of(&self.path) {
                Err(why) => Some(why),
                Ok(is) => seal
                    .differs(&is)
                    .map(|p| format!("{} was changed by something else", self.name(&p)))
                    .or_else(|| {
                        old.unnoticed(now, readable.sources, *ended).map(|p| {
                            format!(
                                "{} changed, which the build tool may not notice",
                                self.name(&p)
                            )
                        })
                    }),
            },
            (_, _, Err(why)) => Some(why.clone()),
            _ => Some("the build before it was stopped or could not be compared".into()),
        };
        let reuse = match why {
            None if used => Reuse::Kept,
            None => Reuse::First,
            Some(why) => {
                self.empty()?;
                Reuse::Emptied(why)
            }
        };
        known.before = Some(match (&reuse, after) {
            (Reuse::Kept, Some((seal, _))) => seal,
            _ => Seal::default(),
        });
        known.inputs = inputs.ok();
        Ok(reuse)
    }

    /// After a build that ended well. `reused`: what the tool says it took
    /// as it was. An answer is why nothing can be said about the result.
    pub(crate) fn finish(&self, reused: &[PathBuf]) -> Option<String> {
        let mut known = self.known();
        let before = known.before.take()?;
        let now = match Seal::of(&self.path) {
            Ok(now) => now,
            Err(why) => return Some(why),
        };
        if let Some(path) = before.differs_at(&now, reused) {
            return Some(format!(
                "{} was changed by something else while the program was built",
                self.name(path)
            ));
        }
        known.after = Some((now, SystemTime::now()));
        None
    }

    fn name(&self, path: &Path) -> String {
        match path.strip_prefix(&self.path) {
            Ok(rel) => rel.display().to_string(),
            Err(_) => path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
        }
    }

    fn empty(&self) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("the earlier results cannot be removed: {e}");
        for entry in std::fs::read_dir(&self.path).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            if entry.file_type().map_err(failed)?.is_dir() {
                std::fs::remove_dir_all(entry.path()).map_err(failed)?;
            } else {
                std::fs::remove_file(entry.path()).map_err(failed)?;
            }
        }
        Ok(())
    }
}

impl Drop for AgentOutput {
    fn drop(&mut self) {
        let dir = self.dir.take();
        // Gigabytes take a while to remove. Without a thread it is done here.
        let _ = std::thread::Builder::new()
            .name("agent-build-folder".into())
            .spawn(move || drop(dir));
    }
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
        assert_eq!(seal.differs(&Seal::of(dir.path()).unwrap()), None);
        assert_eq!((seal.len(), seal.bytes()), (2, 7));
        // Later than the clock's last step.
        std::thread::sleep(std::time::Duration::from_millis(20));
        exchange(&lib, "evil");
        let now = Seal::of(dir.path()).unwrap();
        assert_eq!(seal.differs(&now), Some(lib.clone()));
        assert_eq!(
            seal.differs_at(&now, std::slice::from_ref(&lib)),
            Some(&*lib)
        );
        assert_eq!(seal.differs_at(&now, &[dir.path().join("debug/app")]), None);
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
        assert_eq!(seal.differs(&Seal::of(dir.path()).unwrap()), Some(lib));
    }

    #[test]
    fn new_and_missing_files_show() {
        let dir = folder();
        let seal = Seal::of(dir.path()).unwrap();
        let new = dir.path().join("debug/deps/new");
        fs::write(&new, "").unwrap();
        assert_eq!(
            seal.differs(&Seal::of(dir.path()).unwrap()),
            Some(new.clone())
        );
        assert_eq!(
            seal.differs_at(&seal, std::slice::from_ref(&new)),
            Some(&*new)
        );
        fs::remove_file(new).unwrap();
        fs::remove_file(dir.path().join("debug/app")).unwrap();
        assert_eq!(
            seal.differs(&Seal::of(dir.path()).unwrap()),
            Some(dir.path().join("debug/app"))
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
        assert_eq!(seal.differs(&Seal::of(dir.path()).unwrap()), Some(link));
    }

    /// A project beside a folder that was built in once.
    fn built() -> (tempfile::TempDir, AgentOutput, Readable) {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        fs::create_dir_all(project.join("tools")).unwrap();
        fs::write(project.join("tools/gen.sh"), "one").unwrap();
        fs::write(project.join("lib.rs"), "one").unwrap();
        let readable = Readable {
            folders: BTreeSet::from([project]),
            sources: &["rs"],
        };
        let out = AgentOutput::new(&dir.path().join("cache")).unwrap();
        assert_eq!(out.begin(&readable), Ok(Reuse::First));
        fs::write(out.path().join("lib"), "good").unwrap();
        assert_eq!(out.finish(&[]), None);
        std::thread::sleep(std::time::Duration::from_millis(20));
        (dir, out, readable)
    }

    #[test]
    fn results_are_used_again_only_while_nothing_else_touched_them() {
        let (_dir, out, readable) = built();
        let lib = out.path().join("lib");
        assert_eq!(out.begin(&readable), Ok(Reuse::Kept));
        assert_eq!(out.finish(std::slice::from_ref(&lib)), None);
        exchange(&lib, "evil");
        assert!(matches!(out.begin(&readable), Ok(Reuse::Emptied(why)) if why.contains("lib")));
        assert!(!lib.exists());
    }

    #[test]
    fn a_result_exchanged_during_the_build_leaves_it_in_doubt() {
        let (_dir, out, readable) = built();
        let lib = out.path().join("lib");
        assert_eq!(out.begin(&readable), Ok(Reuse::Kept));
        exchange(&lib, "evil");
        assert!(out.finish(std::slice::from_ref(&lib)).is_some());
        // And what is there is not used again.
        assert!(matches!(out.begin(&readable), Ok(Reuse::Emptied(_))));
    }

    #[test]
    fn a_build_that_was_stopped_leaves_nothing_to_use() {
        let (_dir, out, readable) = built();
        assert_eq!(out.begin(&readable), Ok(Reuse::Kept));
        assert!(matches!(out.begin(&readable), Ok(Reuse::Emptied(_))));
    }

    #[test]
    fn what_the_build_tool_may_not_notice_builds_everything_again() {
        let (dir, out, readable) = built();
        let project = dir.path().join("project");
        // Source written now: the tool sees its time.
        fs::write(project.join("lib.rs"), "two").unwrap();
        assert_eq!(out.begin(&readable), Ok(Reuse::Kept));
        assert_eq!(out.finish(&[]), None);
        std::thread::sleep(std::time::Duration::from_millis(20));
        // The same with an old time.
        exchange(&project.join("lib.rs"), "six");
        assert!(matches!(out.begin(&readable), Ok(Reuse::Emptied(why)) if why.contains("lib.rs")));
        assert_eq!(out.finish(&[]), None);
        // Anything else that code in the build can read.
        fs::write(project.join("tools/gen.sh"), "two").unwrap();
        assert!(matches!(out.begin(&readable), Ok(Reuse::Emptied(why)) if why.contains("gen.sh")));
        assert_eq!(out.finish(&[]), None);
        // Written again as it was.
        fs::write(project.join("tools/gen.sh"), "two").unwrap();
        assert_eq!(out.begin(&readable), Ok(Reuse::Kept));
    }

    #[test]
    fn the_folder_goes_with_its_owner() {
        let (_dir, out, _) = built();
        let path = out.path().to_path_buf();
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
