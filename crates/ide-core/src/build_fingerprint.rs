//! What a build would run, as something that can be compared (ADR 0118).
//!
//! The person approves one resolved build. This is what that approval is
//! bound to: the command, the variables, the content of the files that
//! decide what runs and the identity of the programs. It is taken again
//! right before the process starts, right after, and when it ended:
//! nothing can keep another program from changing a file in between, but
//! no such change goes unnoticed.
//!
//! Values and file reads only; no state. Never used on the owner thread.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ide_languages::provider::BuildDefinition;
use ide_process::ProcessSpec;
use sha2::{Digest, Sha256};

/// All files of one definition together.
pub const MAX_DEFINITION_BYTES: u64 = 16 * 1024 * 1024;
/// Changes named one by one; the rest are counted.
const MAX_NAMED: usize = 8;

/// A file as it was: its content, and what the system says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileMark {
    /// `None` when it was not read: missing, or not asked for.
    pub(crate) content: Option<[u8; 32]>,
    pub(crate) stamp: Option<Stamp>,
}

/// When a file changed, and which one it is. On Unix the time of the last
/// change cannot be set by a program, so equal stamps mean an unchanged
/// file; on Windows a program can set the time of the last write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    /// Device, file and time of the last change.
    unix: Option<(u64, u64, i64, i64)>,
}

impl Stamp {
    pub(crate) fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        #[cfg(unix)]
        let unix = {
            use std::os::unix::fs::MetadataExt;
            Some((meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()))
        };
        #[cfg(not(unix))]
        let unix = None;
        meta.is_file().then_some(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            unix,
        })
    }

    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    pub(crate) fn modified(&self) -> Option<SystemTime> {
        self.modified
    }

    /// The last time the file is known to have changed.
    pub(crate) fn changed(&self) -> Option<SystemTime> {
        let unix = self.unix.and_then(|(_, _, s, ns)| {
            let since = std::time::Duration::new(u64::try_from(s).ok()?, u32::try_from(ns).ok()?);
            SystemTime::UNIX_EPOCH.checked_add(since)
        });
        unix.max(self.modified)
    }
}

impl FileMark {
    /// Read `path`, whose content is at most `limit` bytes.
    pub(crate) fn read(path: &Path, limit: u64) -> Self {
        let stamp = Stamp::of(path);
        let content = stamp
            .filter(|s| s.len <= limit)
            .and_then(|_| hash_file(path, limit));
        // A change while reading shows as another stamp.
        let stamp = Stamp::of(path).filter(|now| stamp == Some(*now));
        Self { content, stamp }
    }
}

fn hash_file(path: &Path, limit: u64) -> Option<[u8; 32]> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?.take(limit + 1);
    let mut hash = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut total = 0;
    loop {
        let n = file.read(&mut buffer).ok()?;
        if n == 0 {
            break;
        }
        total += n as u64;
        hash.update(&buffer[..n]);
    }
    (total <= limit).then(|| hash.finalize().into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProgramMark {
    path: PathBuf,
    /// Read only inside the workspace: tools outside it are large, and
    /// their stamp says whether they changed.
    file: FileMark,
}

/// How much of two fingerprints is compared.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Compared<'a> {
    /// Everything: a build is one command.
    Whole,
    /// What decides which code runs. The command of a test run depends on
    /// the tests chosen; `own` are the variables that command sets.
    Definition { own: &'a BTreeSet<String> },
}

/// What a build would run.
#[derive(Clone)]
pub struct Fingerprint {
    program: PathBuf,
    args: Vec<OsString>,
    cwd: PathBuf,
    /// Name and keyed digest of each variable: a value can be secret.
    variables: BTreeMap<String, u64>,
    files: BTreeMap<PathBuf, FileMark>,
    programs: BTreeMap<String, ProgramMark>,
    /// Files that would count and were not there.
    absent: BTreeSet<PathBuf>,
    /// The settings folders (`.cargo`) such a file would be in, below the
    /// root: their own time also shows a file that came and went.
    settings: BTreeMap<PathBuf, FolderTime>,
    root: PathBuf,
}

/// When something in a folder was last added, removed or renamed; `None`
/// without the folder.
type FolderTime = Option<(Option<SystemTime>, Option<(i64, i64)>)>;

fn folder_time(path: &Path) -> FolderTime {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_dir())?;
    #[cfg(unix)]
    let changed = {
        use std::os::unix::fs::MetadataExt;
        Some((meta.ctime(), meta.ctime_nsec()))
    };
    #[cfg(not(unix))]
    let changed = None;
    Some((meta.modified().ok(), changed))
}

/// Folders kept for settings, by their name. A project's own folders change
/// for many reasons, and Cargo writes into the one of the home folder.
fn settings_folders(absent: &BTreeSet<PathBuf>, root: &Path) -> BTreeMap<PathBuf, FolderTime> {
    absent
        .iter()
        .filter_map(|path| path.parent())
        .filter(|folder| folder.starts_with(root) && *folder != root)
        .filter(|folder| {
            folder
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."))
        })
        .map(|folder| (folder.to_path_buf(), folder_time(folder)))
        .collect()
}

impl std::fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fingerprint")
            .field("program", &self.program)
            .field("files", &self.files.len())
            .field("programs", &self.programs.len())
            .finish_non_exhaustive()
    }
}

impl Fingerprint {
    /// Of the process `spec` would start in the workspace folder `root`,
    /// whose build `definition` describes. `key` is the session's own, so
    /// that digests of variables say nothing to anyone else.
    pub(crate) fn take(
        spec: &ProcessSpec,
        definition: &BuildDefinition,
        root: &Path,
        key: &RandomState,
    ) -> Result<Self, String> {
        let variables = ide_process::child_environment(spec)
            .into_iter()
            .map(|(name, value)| (name.to_string_lossy().into_owned(), key.hash_one(value)))
            .collect();
        // Before the files are read.
        let settings = settings_folders(&definition.absent, root);
        let mut left = MAX_DEFINITION_BYTES;
        let mut files = BTreeMap::new();
        for path in &definition.files {
            let mark = FileMark::read(path, left);
            let len = mark.stamp.map_or(0, |s| s.len);
            if mark.content.is_none() {
                return Err(if len > left || Stamp::of(path).is_some() {
                    format!(
                        "the files that decide what this build runs are larger than {} MiB, or changed while they were read",
                        MAX_DEFINITION_BYTES / (1024 * 1024)
                    )
                } else if path.is_symlink() {
                    format!(
                        "{} decides what this build runs, and is a link, which Sorite does not follow there",
                        path.display()
                    )
                } else {
                    format!("{} cannot be read", path.display())
                });
            }
            left -= len;
            files.insert(path.clone(), mark);
        }
        let programs = definition
            .programs
            .iter()
            .map(|(role, path)| (role.clone(), program_mark(path, root)))
            .collect();
        Ok(Self {
            program: spec.program.clone(),
            args: spec.args.clone(),
            cwd: spec.cwd.clone(),
            variables,
            files,
            programs,
            absent: definition.absent.clone(),
            settings,
            root: root.to_path_buf(),
        })
    }

    /// A short name of it, for the record of a run.
    pub fn id(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(self.program.as_os_str().as_encoded_bytes());
        for arg in &self.args {
            hash.update([0]);
            hash.update(arg.as_encoded_bytes());
        }
        hash.update(self.cwd.as_os_str().as_encoded_bytes());
        for (name, value) in &self.variables {
            hash.update(name);
            hash.update(value.to_le_bytes());
        }
        for (path, mark) in &self.files {
            hash.update(path.as_os_str().as_encoded_bytes());
            hash.update(mark.content.unwrap_or_default());
        }
        for (role, mark) in &self.programs {
            hash.update(role);
            hash.update(mark.path.as_os_str().as_encoded_bytes());
            hash.update(mark.file.content.unwrap_or_default());
            hash.update(format!("{:?}", mark.file.stamp));
        }
        let mut id = String::new();
        for byte in &hash.finalize()[..8] {
            use std::fmt::Write;
            let _ = write!(id, "{byte:02x}");
        }
        id
    }

    /// What is different in `now`, in words; empty when nothing is.
    pub(crate) fn changes(&self, now: &Self, compared: Compared<'_>) -> Vec<String> {
        let mut found = Vec::new();
        let own: &BTreeSet<String> = match compared {
            Compared::Whole => &BTreeSet::new(),
            Compared::Definition { own } => own,
        };
        if matches!(compared, Compared::Whole) {
            if self.program != now.program {
                found.push(format!("it would start {}", now.program.display()));
            }
            if self.cwd != now.cwd {
                found.push(format!("it would run in {}", now.cwd.display()));
            }
            if self.args != now.args {
                found.push("its arguments".to_owned());
            }
        }
        compare(&self.variables, &now.variables, PartialEq::eq, |name| {
            if !own.contains(name) {
                found.push(format!("the variable {name}"));
            }
        });
        compare(
            &self.files,
            &now.files,
            |a, b| a.content == b.content,
            |path| found.push(self.name(path)),
        );
        compare(&self.programs, &now.programs, PartialEq::eq, |role| {
            found.push(format!("the program for {role}"));
        });
        shorten(found)
    }

    /// Files and programs that changed since this was taken, also when
    /// they were changed back (on Unix), and files that appeared where one
    /// counts. Quick: nothing is read but what the system says about them.
    pub(crate) fn moved(&self) -> Vec<String> {
        let mut found: Vec<String> = self
            .absent
            .iter()
            .filter(|path| std::fs::symlink_metadata(path).is_ok())
            .map(|path| self.name(path))
            .collect();
        for (path, mark) in &self.files {
            if Stamp::of(path) != mark.stamp {
                found.push(self.name(path));
            }
        }
        // Named only when none of its files is.
        for (folder, time) in &self.settings {
            if folder_time(folder) != *time
                && !self
                    .files
                    .keys()
                    .chain(&self.absent)
                    .filter(|p| p.parent() == Some(folder))
                    .any(|p| found.contains(&self.name(p)))
            {
                found.push(self.name(folder));
            }
        }
        for (role, mark) in &self.programs {
            if Stamp::of(&mark.path) != mark.file.stamp {
                found.push(format!("the program for {role}"));
            }
        }
        shorten(found)
    }

    fn name(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .display()
            .to_string()
    }
}

fn program_mark(path: &Path, root: &Path) -> ProgramMark {
    let file = if path.starts_with(root) {
        FileMark::read(path, MAX_DEFINITION_BYTES)
    } else {
        FileMark {
            content: None,
            stamp: Stamp::of(path),
        }
    };
    ProgramMark {
        path: path.to_path_buf(),
        file,
    }
}

fn compare<K: Ord, V>(
    was: &BTreeMap<K, V>,
    now: &BTreeMap<K, V>,
    same: impl Fn(&V, &V) -> bool,
    mut differs: impl FnMut(&K),
) {
    for (key, value) in was {
        if !now.get(key).is_some_and(|n| same(value, n)) {
            differs(key);
        }
    }
    for key in now.keys().filter(|k| !was.contains_key(k)) {
        differs(key);
    }
}

fn shorten(mut found: Vec<String>) -> Vec<String> {
    if found.len() > MAX_NAMED {
        let more = found.len() - MAX_NAMED;
        found.truncate(MAX_NAMED);
        found.push(format!("{more} more"));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_process::Owner;

    fn spec(dir: &Path) -> ProcessSpec {
        let owner = Owner {
            workspace: dir.to_path_buf(),
            provider: "test".into(),
            operation: 1,
        };
        let mut spec = ProcessSpec::new(dir.join("tool"), dir, owner).args(["build"]);
        spec.env = vec![("SECRET_VALUE".into(), "hunter2".into())];
        spec
    }

    fn setup() -> (tempfile::TempDir, BuildDefinition, RandomState) {
        let dir = tempfile::tempdir().unwrap();
        for name in ["tool", "build.rs", "manifest"] {
            std::fs::write(dir.path().join(name), name).unwrap();
        }
        let mut definition = BuildDefinition::default();
        definition.files.insert(dir.path().join("build.rs"));
        definition.files.insert(dir.path().join("manifest"));
        definition
            .programs
            .insert("tool".into(), dir.path().join("tool"));
        (dir, definition, RandomState::new())
    }

    #[test]
    fn each_part_that_changes_is_named() {
        let (dir, mut definition, key) = setup();
        let take = |spec: &ProcessSpec, d: &BuildDefinition| {
            Fingerprint::take(spec, d, dir.path(), &key).unwrap()
        };
        let base = spec(dir.path());
        let approved = take(&base, &definition);
        assert!(
            approved
                .changes(&take(&base, &definition), Compared::Whole)
                .is_empty()
        );
        assert_eq!(approved.id(), take(&base, &definition).id());

        let mut other = base.clone();
        other.args.push("--release".into());
        let now = take(&other, &definition);
        assert_eq!(approved.changes(&now, Compared::Whole), ["its arguments"]);
        let own = BTreeSet::from(["SECRET_VALUE".to_owned()]);
        let definition_only = Compared::Definition { own: &own };
        assert!(approved.changes(&now, definition_only).is_empty());
        assert_ne!(approved.id(), now.id());

        let mut other = base.clone();
        other.env[0].1 = "other".into();
        other.env.push(("NEW".into(), "1".into()));
        let changes = approved.changes(&take(&other, &definition), Compared::Whole);
        assert_eq!(changes, ["the variable SECRET_VALUE", "the variable NEW"]);
        assert_eq!(
            approved.changes(&take(&other, &definition), definition_only),
            ["the variable NEW"]
        );

        std::fs::write(dir.path().join("build.rs"), "evil").unwrap();
        assert_eq!(
            approved.changes(&take(&base, &definition), Compared::Whole),
            ["build.rs"]
        );
        assert_eq!(approved.moved(), ["build.rs"]);
        std::fs::write(dir.path().join("tool"), "evil").unwrap();
        std::fs::write(dir.path().join("added"), "").unwrap();
        definition.files.insert(dir.path().join("added"));
        assert_eq!(
            approved.changes(&take(&base, &definition), Compared::Whole),
            ["build.rs", "added", "the program for tool"]
        );
        definition.files.insert(dir.path().join("gone"));
        assert!(Fingerprint::take(&base, &definition, dir.path(), &key).is_err());
    }

    #[test]
    fn a_file_that_appears_where_one_counts_is_noticed() {
        let (dir, mut definition, key) = setup();
        let settings = dir.path().join(".tool").join("settings");
        definition.absent.insert(settings.clone());
        let f = Fingerprint::take(&spec(dir.path()), &definition, dir.path(), &key).unwrap();
        assert!(f.moved().is_empty());
        std::fs::create_dir(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, "").unwrap();
        assert_eq!(f.moved().len(), 1);
    }

    #[test]
    fn no_value_of_a_variable_is_kept() {
        let (dir, definition, key) = setup();
        let f = Fingerprint::take(&spec(dir.path()), &definition, dir.path(), &key).unwrap();
        assert!(!format!("{f:?} {:?}", f.variables).contains("hunter2"));
        assert!(f.variables.contains_key("SECRET_VALUE"));
    }

    /// Changed and changed back between two looks: the content is the
    /// same, the system's record of the change is not.
    #[cfg(unix)]
    #[test]
    fn a_file_changed_and_changed_back_is_noticed() {
        let (dir, definition, key) = setup();
        let f = Fingerprint::take(&spec(dir.path()), &definition, dir.path(), &key).unwrap();
        assert!(f.moved().is_empty());
        let file = dir.path().join("build.rs");
        let was = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&file, "evil").unwrap();
        std::fs::write(&file, "build.rs").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(was)
            .unwrap();
        assert_eq!(f.moved(), ["build.rs"]);
    }

    #[test]
    fn too_much_to_read_is_refused() {
        let (dir, definition, key) = setup();
        let file = std::fs::File::create(dir.path().join("manifest")).unwrap();
        file.set_len(MAX_DEFINITION_BYTES + 1).unwrap();
        let why = Fingerprint::take(&spec(dir.path()), &definition, dir.path(), &key).unwrap_err();
        assert!(why.contains("16 MiB"), "{why}");
    }
}
