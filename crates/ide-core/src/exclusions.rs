//! The shared ignore and exclusion service.
//!
//! One answer, shared by every consumer (explorer, search, quick open,
//! agent scans, the file watcher), to "what is this path?":
//!
//! - **Git ignore.** Decided as Git does, inside a Git repository only:
//!   `.gitignore` files from the repository root down to the path's folder
//!   (deeper files win), then `.git/info/exclude`, then the user's global
//!   excludes file. The last matching pattern of a file wins and `!`
//!   re-includes, but nothing below an ignored folder can be re-included.
//!   A nested repository (submodule, nested clone) is its own boundary: the
//!   outer rules stop there. Patterns are matched by the `ignore` crate's
//!   gitignore matcher; rule files are read here, bounded, without
//!   following links.
//! - **Tracked status.** A path in the repository's index stays tracked
//!   even when a pattern matches it, as in Git.
//! - **Indexing exclusions.** Folder names never walked for search, quick
//!   open or scans (`.git`, `node_modules`, configured names). The explorer
//!   still hides them, as before.
//!
//! AI privacy is a separate decision (`[ai]` exclusions and sharing
//! permissions) and is not made here. None of this is a security boundary:
//! an ignored file can still be opened by the user, and trust decisions do
//! not look at ignore rules.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

/// Rule files larger than this are ignored (with a warning in the log).
pub const MAX_RULE_FILE_BYTES: u64 = 1024 * 1024;
/// Index files larger than this are not read: tracked status is unknown.
pub const MAX_INDEX_BYTES: u64 = 256 * 1024 * 1024;
/// Index entries kept per repository.
pub const MAX_INDEX_ENTRIES: usize = 2_000_000;
/// Folder decisions and parsed rule files kept in the cache.
const MAX_CACHED_DIRS: usize = 16_384;
/// How far above a workspace root a repository is looked for.
const MAX_REPO_SEARCH_DEPTH: usize = 64;

/// What the service knows about one path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PathStatus {
    /// A Git ignore rule matches the path or one of its folders.
    pub git_ignored: bool,
    /// The repository's index lists the path (or, for a folder, a file
    /// below it).
    pub tracked: bool,
    /// An indexing exclusion (a folder name such as `node_modules`)
    /// matches the path or one of its folders.
    pub excluded: bool,
}

impl PathStatus {
    /// Ignored in Git's sense: matched and not tracked.
    pub fn ignored(&self) -> bool {
        self.git_ignored && !self.tracked
    }
}

/// Who asks, and therefore what they skip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consumer {
    /// Shows everything it lists; ignored entries are marked.
    Explorer,
    /// Find in files and quick open; `include_ignored` searches ignored
    /// files too (indexing exclusions still apply).
    Search { include_ignored: bool },
    /// Background scans for AI context and the agent.
    Scan,
}

impl Consumer {
    /// Whether this consumer visits a path with this status.
    pub fn visits(self, status: PathStatus) -> bool {
        match self {
            Consumer::Explorer => true,
            Consumer::Search { include_ignored } => {
                !status.excluded && (include_ignored || !status.ignored())
            }
            Consumer::Scan => !status.excluded && !status.ignored(),
        }
    }
}

/// Where the user's global excludes come from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum GlobalExcludes {
    /// `core.excludesFile` from the user's Git configuration, else
    /// `$XDG_CONFIG_HOME/git/ignore` (Git's default).
    #[default]
    Git,
    /// This file (tests, or a configured path).
    File(PathBuf),
    None,
}

/// A Git repository (or worktree) that contains workspace paths.
#[derive(Debug)]
struct Repo {
    /// The working tree's root.
    root: PathBuf,
    /// `.git/info/exclude` (from the common directory for worktrees).
    info_exclude: Option<Arc<Gitignore>>,
    /// Tracked paths, `/`-separated and relative to `root`; `None` when
    /// the index could not be read.
    index: Option<Arc<TrackedIndex>>,
    case_insensitive: bool,
}

/// The service. Cheap to clone; safe to use from background threads.
#[derive(Debug, Clone)]
pub struct Exclusions {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    excluded_names: BTreeSet<String>,
    global: GlobalExcludes,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Bumped whenever rules or the index may have changed.
    version: u64,
    /// The global excludes file, parsed per repository root (its
    /// patterns are relative to the working tree).
    global: HashMap<PathBuf, Option<Arc<Gitignore>>>,
    /// Repository of a folder (`None`: not in a repository).
    repos: HashMap<PathBuf, Option<Arc<Repo>>>,
    /// Parsed `.gitignore` of a folder (`None`: it has none).
    gitignores: HashMap<PathBuf, Option<Arc<Gitignore>>>,
    /// Whether a folder is ignored by Git rules (before tracked status).
    dir_ignored: HashMap<PathBuf, bool>,
}

impl Exclusions {
    pub fn new(excluded_names: impl IntoIterator<Item = String>, global: GlobalExcludes) -> Self {
        Self {
            inner: Arc::new(Inner {
                excluded_names: excluded_names.into_iter().collect(),
                global,
                state: Mutex::new(State::default()),
            }),
        }
    }

    /// Folder names excluded from indexing.
    pub fn excluded_names(&self) -> &BTreeSet<String> {
        &self.inner.excluded_names
    }

    /// Changes whenever a decision may have changed.
    pub fn version(&self) -> u64 {
        self.lock().version
    }

    /// Forget everything cached (rules or the index changed somewhere).
    pub fn invalidate_all(&self) {
        let mut state = self.lock();
        let version = state.version + 1;
        *state = State {
            version,
            ..State::default()
        };
    }

    /// A file changed on disk: drop what depends on it. Returns whether it
    /// was a rule or index file (decisions may have changed).
    pub fn file_changed(&self, path: &Path) -> bool {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let in_git_dir = path.components().any(|c| c.as_os_str() == ".git");
        let relevant = name == ".gitignore"
            || (in_git_dir && matches!(name, "index" | "exclude" | "config" | "HEAD"))
            || name == ".git";
        if relevant {
            self.invalidate_all();
        }
        relevant
    }

    /// Whether a folder name is excluded from indexing.
    pub fn is_excluded_name(&self, name: &str) -> bool {
        self.inner.excluded_names.contains(name)
    }

    /// The status of a canonical path. `is_dir` is the caller's knowledge
    /// of the entry's kind (no extra `stat` here).
    pub fn status(&self, path: &Path, is_dir: bool) -> PathStatus {
        let excluded = path
            .iter()
            .filter_map(|c| c.to_str())
            .any(|c| self.inner.excluded_names.contains(c));
        let mut state = self.lock();
        let Some(repo) = self.repo_for(&mut state, path, is_dir) else {
            return PathStatus {
                excluded,
                ..PathStatus::default()
            };
        };
        if path == repo.root {
            return PathStatus {
                excluded,
                tracked: true,
                ..PathStatus::default()
            };
        }
        let relative = relative_slash(&repo.root, path);
        let tracked = repo.index.as_ref().is_some_and(|index| {
            if is_dir {
                index.contains_dir(&relative, repo.case_insensitive)
            } else {
                index.contains(&relative, repo.case_insensitive)
            }
        });
        let git_ignored = self.ignored_in(&mut state, &repo, path, is_dir);
        PathStatus {
            git_ignored,
            tracked,
            excluded,
        }
    }

    /// Whether `consumer` visits `path`.
    pub fn visits(&self, consumer: Consumer, path: &Path, is_dir: bool) -> bool {
        // Cheap checks first: most consumers skip excluded names without
        // reading any rule.
        if consumer != Consumer::Explorer
            && is_dir
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| self.is_excluded_name(n))
        {
            return false;
        }
        consumer.visits(self.status(path, is_dir))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Git rules alone (no tracked status): an ignored folder above, or a
    /// rule for the path itself.
    fn ignored_in(&self, state: &mut State, repo: &Repo, path: &Path, is_dir: bool) -> bool {
        let Ok(relative) = path.strip_prefix(&repo.root) else {
            return false;
        };
        // Folders between the repository root and the path, top down.
        let mut dir = repo.root.clone();
        let components: Vec<_> = relative.iter().collect();
        for part in &components[..components.len().saturating_sub(1)] {
            dir.push(part);
            if self.dir_ignored(state, repo, &dir) {
                return true;
            }
        }
        if is_dir {
            self.dir_ignored(state, repo, path)
        } else {
            self.decide(state, repo, path, false)
        }
    }

    fn dir_ignored(&self, state: &mut State, repo: &Repo, dir: &Path) -> bool {
        if let Some(known) = state.dir_ignored.get(dir) {
            return *known;
        }
        let ignored = self.decide(state, repo, dir, true);
        if state.dir_ignored.len() >= MAX_CACHED_DIRS {
            state.dir_ignored.clear();
        }
        state.dir_ignored.insert(dir.to_path_buf(), ignored);
        ignored
    }

    /// One path's own decision: the deepest `.gitignore` with a match,
    /// then `info/exclude`, then the global file.
    fn decide(&self, state: &mut State, repo: &Repo, path: &Path, is_dir: bool) -> bool {
        let mut folder = path.parent();
        while let Some(dir) = folder {
            if !dir.starts_with(&repo.root) {
                break;
            }
            if let Some(rules) = self.gitignore(state, repo, dir) {
                match rules.matched(path, is_dir) {
                    Match::Ignore(_) => return true,
                    Match::Whitelist(_) => return false,
                    Match::None => {}
                }
            }
            if dir == repo.root {
                break;
            }
            folder = dir.parent();
        }
        for rules in [repo.info_exclude.clone(), self.global(state, repo)]
            .into_iter()
            .flatten()
        {
            match rules.matched(path, is_dir) {
                Match::Ignore(_) => return true,
                Match::Whitelist(_) => return false,
                Match::None => {}
            }
        }
        false
    }

    fn gitignore(&self, state: &mut State, repo: &Repo, dir: &Path) -> Option<Arc<Gitignore>> {
        if let Some(known) = state.gitignores.get(dir) {
            return known.clone();
        }
        // Never read rules through a link: a folder reached through one
        // (its canonical path differs) is beyond Git's reach too.
        // (`workspace::canonicalize`: on Windows `fs::canonicalize` gives the
        // `\\?\` form, which never equals the drive form the roots use.)
        let real = crate::workspace::canonicalize(dir).is_ok_and(|c| c == dir);
        let rules = real
            .then(|| read_rules(dir, &dir.join(".gitignore"), repo.case_insensitive))
            .flatten()
            .map(Arc::new);
        if state.gitignores.len() >= MAX_CACHED_DIRS {
            state.gitignores.clear();
        }
        state.gitignores.insert(dir.to_path_buf(), rules.clone());
        rules
    }

    fn global(&self, state: &mut State, repo: &Repo) -> Option<Arc<Gitignore>> {
        if let Some(known) = state.global.get(&repo.root) {
            return known.clone();
        }
        let file = match &self.inner.global {
            GlobalExcludes::None => None,
            GlobalExcludes::File(file) => Some(file.clone()),
            GlobalExcludes::Git => git_global_excludes_file(),
        };
        let rules = file
            .and_then(|f| read_rules(&repo.root, &f, repo.case_insensitive))
            .map(Arc::new);
        state.global.insert(repo.root.clone(), rules.clone());
        rules
    }

    /// The repository containing `path` (cached per folder).
    fn repo_for(&self, state: &mut State, path: &Path, is_dir: bool) -> Option<Arc<Repo>> {
        let start = if is_dir { path } else { path.parent()? };
        if let Some(known) = state.repos.get(start) {
            return known.clone();
        }
        let mut found = None;
        for (depth, dir) in start.ancestors().enumerate() {
            if depth > MAX_REPO_SEARCH_DEPTH {
                break;
            }
            if let Some(known) = state.repos.get(dir) {
                found = known.clone();
                break;
            }
            let dot_git = dir.join(".git");
            match fs::symlink_metadata(&dot_git) {
                Ok(meta) if meta.is_dir() || meta.is_file() => {
                    found = open_repo(dir, &dot_git).map(Arc::new);
                    if state.repos.len() >= MAX_CACHED_DIRS {
                        state.repos.clear();
                    }
                    state.repos.insert(dir.to_path_buf(), found.clone());
                    break;
                }
                _ => {}
            }
        }
        if state.repos.len() >= MAX_CACHED_DIRS {
            state.repos.clear();
        }
        state.repos.insert(start.to_path_buf(), found.clone());
        found
    }
}

/// Open a repository whose working tree is `root` and whose `.git` entry
/// is `dot_git` (a folder, or a file naming the git directory for
/// worktrees and submodules).
fn open_repo(root: &Path, dot_git: &Path) -> Option<Repo> {
    let git_dir = if dot_git.is_dir() {
        dot_git.to_path_buf()
    } else {
        let text = read_bounded(dot_git, 64 * 1024)?;
        let target = String::from_utf8_lossy(&text)
            .lines()
            .find_map(|l| l.strip_prefix("gitdir:").map(|p| p.trim().to_owned()))?;
        let target = PathBuf::from(target);
        if target.is_absolute() {
            target
        } else {
            root.join(target)
        }
    };
    // Worktrees share `info/exclude` and configuration with the main
    // repository (`commondir`).
    let common = read_bounded(&git_dir.join("commondir"), 64 * 1024)
        .map(|t| {
            let rel = PathBuf::from(String::from_utf8_lossy(&t).trim());
            if rel.is_absolute() {
                rel
            } else {
                git_dir.join(rel)
            }
        })
        .unwrap_or_else(|| git_dir.clone());
    let config = read_bounded(&common.join("config"), MAX_RULE_FILE_BYTES)
        .map(|t| String::from_utf8_lossy(&t).into_owned())
        .unwrap_or_default();
    let case_insensitive = config_bool(&config, "core", "ignorecase").unwrap_or(false);
    let hash_len = if config_value(&config, "extensions", "objectformat")
        .is_some_and(|v| v.eq_ignore_ascii_case("sha256"))
    {
        32
    } else {
        20
    };
    let info_exclude =
        read_rules(root, &common.join("info").join("exclude"), case_insensitive).map(Arc::new);
    let index = read_bounded(&git_dir.join("index"), MAX_INDEX_BYTES)
        .and_then(|bytes| TrackedIndex::parse(&bytes, hash_len, case_insensitive).ok())
        .map(Arc::new);
    Some(Repo {
        root: root.to_path_buf(),
        info_exclude,
        index,
        case_insensitive,
    })
}

/// Parse a rule file rooted at `root` (`None` if it is missing, a link,
/// too large or unreadable).
fn read_rules(root: &Path, file: &Path, case_insensitive: bool) -> Option<Gitignore> {
    let bytes = read_bounded(file, MAX_RULE_FILE_BYTES)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut builder = GitignoreBuilder::new(root);
    builder.case_insensitive(case_insensitive).ok()?;
    for line in text.lines() {
        // A bad pattern is skipped, like Git does.
        let _ = builder.add_line(Some(file.to_path_buf()), line);
    }
    builder.build().ok()
}

/// Read a regular file (not through a link) of at most `limit` bytes.
fn read_bounded(file: &Path, limit: u64) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(file).ok()?;
    if !meta.is_file() {
        return None;
    }
    if meta.len() > limit {
        log::warn!("{} is larger than {limit} bytes; not read", file.display());
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(file)
        .ok()?
        .take(limit)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

/// The global excludes file Git would use: `core.excludesFile` in the
/// user's configuration, else `$XDG_CONFIG_HOME/git/ignore`.
fn git_global_excludes_file() -> Option<PathBuf> {
    let home = dirs::home_dir();
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.as_ref().map(|h| h.join(".config")));
    let configs = [
        xdg.as_ref().map(|x| x.join("git").join("config")),
        home.as_ref().map(|h| h.join(".gitconfig")),
    ];
    let mut configured = None;
    // Later files win, as in Git (~/.gitconfig after the XDG file).
    for config in configs.into_iter().flatten() {
        if let Some(text) = read_bounded(&config, MAX_RULE_FILE_BYTES)
            && let Some(value) =
                config_value(&String::from_utf8_lossy(&text), "core", "excludesfile")
        {
            configured = Some(value);
        }
    }
    match configured {
        Some(value) => {
            let value = value.trim_matches('"');
            let path = match value.strip_prefix("~/") {
                Some(rest) => home?.join(rest),
                None => PathBuf::from(value),
            };
            path.is_absolute().then_some(path)
        }
        None => xdg.map(|x| x.join("git").join("ignore")),
    }
}

/// `key` in `[section]` of a Git configuration file (last one wins; no
/// includes, no subsections).
fn config_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut current = String::new();
    let mut value = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with(';') || line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            current = rest
                .split([']', ' ', '"'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            continue;
        }
        if current != section {
            continue;
        }
        let (k, v) = match line.split_once('=') {
            Some((k, v)) => (k.trim(), v.trim()),
            None => (line, "true"),
        };
        if k.eq_ignore_ascii_case(key) {
            let v = v.split(['#', ';']).next().unwrap_or("").trim();
            value = Some(v.to_owned());
        }
    }
    value
}

fn config_bool(text: &str, section: &str, key: &str) -> Option<bool> {
    config_value(text, section, key)
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "yes" | "on" | "1"))
}

fn relative_slash(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<_> = relative.iter().map(|c| c.to_string_lossy()).collect();
    parts.join("/")
}

/// Paths listed in a Git index (`.git/index`, versions 2 to 4), names only.
#[derive(Debug, Default)]
pub struct TrackedIndex {
    files: HashSet<String>,
    /// Every folder that contains a listed path.
    dirs: HashSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IndexError {
    #[error("not a Git index")]
    NotIndex,
    #[error("unsupported index version {0}")]
    Version(u32),
    #[error("the index is damaged")]
    Damaged,
    #[error("the index lists more than {MAX_INDEX_ENTRIES} entries")]
    TooLarge,
}

impl TrackedIndex {
    /// Parse index bytes. `hash_len` is 20 (SHA-1) or 32 (SHA-256).
    /// Names are folded to lower case when `case_insensitive`.
    pub fn parse(
        bytes: &[u8],
        hash_len: usize,
        case_insensitive: bool,
    ) -> Result<Self, IndexError> {
        let u32_at = |at: usize| -> Result<u32, IndexError> {
            bytes
                .get(at..at + 4)
                .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
                .ok_or(IndexError::Damaged)
        };
        if bytes.get(0..4) != Some(b"DIRC") {
            return Err(IndexError::NotIndex);
        }
        let version = u32_at(4)?;
        if !(2..=4).contains(&version) {
            return Err(IndexError::Version(version));
        }
        let count = u32_at(8)? as usize;
        if count > MAX_INDEX_ENTRIES {
            return Err(IndexError::TooLarge);
        }
        let mut index = TrackedIndex::default();
        let mut at = 12;
        let mut previous: Vec<u8> = Vec::new();
        // ctime, mtime (8 each), dev, ino, mode, uid, gid, size (4 each).
        let fixed = 40 + hash_len;
        for _ in 0..count {
            let start = at;
            at += fixed;
            let flags = bytes
                .get(at..at + 2)
                .map(|b| u16::from_be_bytes([b[0], b[1]]))
                .ok_or(IndexError::Damaged)?;
            at += 2;
            if version >= 3 && flags & 0x4000 != 0 {
                at += 2;
            }
            let name = if version == 4 {
                let (strip, used) = varint(bytes.get(at..).ok_or(IndexError::Damaged)?)?;
                at += used;
                let end = memchr0(bytes, at)?;
                let keep = previous
                    .len()
                    .checked_sub(strip)
                    .ok_or(IndexError::Damaged)?;
                let mut name = previous[..keep].to_vec();
                name.extend_from_slice(&bytes[at..end]);
                at = end + 1;
                name
            } else {
                let end = memchr0(bytes, at)?;
                let name = bytes[at..end].to_vec();
                // Entries are padded with 1 to 8 NULs to a multiple of 8.
                let len = end - start;
                at = start + (len + 8) / 8 * 8;
                name
            };
            if at > bytes.len() {
                return Err(IndexError::Damaged);
            }
            index.insert(&name, case_insensitive);
            previous = name;
        }
        Ok(index)
    }

    fn insert(&mut self, name: &[u8], case_insensitive: bool) {
        let mut name = String::from_utf8_lossy(name).into_owned();
        if case_insensitive {
            name = name.to_lowercase();
        }
        let mut dir = name.as_str();
        while let Some((parent, _)) = dir.rsplit_once('/') {
            if !self.dirs.insert(parent.to_owned()) {
                break;
            }
            dir = parent;
        }
        self.files.insert(name);
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn contains(&self, relative: &str, case_insensitive: bool) -> bool {
        if case_insensitive {
            self.files.contains(&relative.to_lowercase())
        } else {
            self.files.contains(relative)
        }
    }

    /// Whether a tracked path lies below this folder (or it is itself a
    /// tracked gitlink, such as a submodule).
    pub fn contains_dir(&self, relative: &str, case_insensitive: bool) -> bool {
        let key = if case_insensitive {
            relative.to_lowercase()
        } else {
            relative.to_owned()
        };
        self.dirs.contains(&key) || self.files.contains(&key)
    }
}

/// The NUL ending a name that starts at `at`.
fn memchr0(bytes: &[u8], at: usize) -> Result<usize, IndexError> {
    bytes
        .get(at..)
        .and_then(|rest| rest.iter().position(|b| *b == 0))
        .map(|i| at + i)
        .ok_or(IndexError::Damaged)
}

/// Git's offset varint (index v4 name prefix lengths).
fn varint(bytes: &[u8]) -> Result<(usize, usize), IndexError> {
    let mut iter = bytes.iter();
    let mut used = 0;
    let mut c = *iter.next().ok_or(IndexError::Damaged)?;
    used += 1;
    let mut value = usize::from(c & 0x7f);
    while c & 0x80 != 0 {
        if used >= 8 {
            return Err(IndexError::Damaged);
        }
        c = *iter.next().ok_or(IndexError::Damaged)?;
        used += 1;
        value = value
            .checked_add(1)
            .and_then(|v| v.checked_mul(128))
            .and_then(|v| v.checked_add(usize::from(c & 0x7f)))
            .ok_or(IndexError::Damaged)?;
    }
    Ok((value, used))
}

/// Modification stamp of a file, for callers that cache by it.
pub fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, version: u32, previous: &str) -> Vec<u8> {
        let mut e = vec![0u8; 40 + 20];
        let flags = name.len().min(0xfff) as u16;
        e.extend_from_slice(&flags.to_be_bytes());
        if version == 4 {
            let common = previous
                .bytes()
                .zip(name.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let strip = previous.len() - common;
            assert!(strip < 128);
            e.push(strip as u8);
            e.extend_from_slice(&name.as_bytes()[common..]);
            e.push(0);
        } else {
            e.extend_from_slice(name.as_bytes());
            let len = e.len();
            e.resize((len + 8) / 8 * 8, 0);
        }
        e
    }

    fn index(names: &[&str], version: u32) -> Vec<u8> {
        let mut bytes = b"DIRC".to_vec();
        bytes.extend_from_slice(&version.to_be_bytes());
        bytes.extend_from_slice(&(names.len() as u32).to_be_bytes());
        let mut previous = "";
        for name in names {
            bytes.extend(entry(name, version, previous));
            previous = name;
        }
        bytes.extend_from_slice(&[0u8; 20]);
        bytes
    }

    #[test]
    fn index_versions_list_the_same_paths() {
        let names = ["a.txt", "src/lib.rs", "src/main.rs", "src/sub/x.rs"];
        for version in [2, 3, 4] {
            let parsed = TrackedIndex::parse(&index(&names, version), 20, false).unwrap();
            assert_eq!(parsed.len(), 4, "v{version}");
            assert!(parsed.contains("src/sub/x.rs", false));
            assert!(parsed.contains_dir("src", false));
            assert!(parsed.contains_dir("src/sub", false));
            assert!(!parsed.contains_dir("sr", false));
            assert!(!parsed.contains("SRC/main.rs", false));
        }
        let folded = TrackedIndex::parse(&index(&names, 2), 20, true).unwrap();
        assert!(folded.contains("SRC/Main.rs", true));
    }

    #[test]
    fn damaged_indexes_are_refused_not_trusted() {
        let good = index(&["a", "b/c"], 2);
        assert_eq!(
            TrackedIndex::parse(b"nope", 20, false).unwrap_err(),
            IndexError::NotIndex
        );
        let mut v9 = good.clone();
        v9[7] = 9;
        assert_eq!(
            TrackedIndex::parse(&v9, 20, false).unwrap_err(),
            IndexError::Version(9)
        );
        for cut in [13, 40, 70, good.len() - 30] {
            assert!(
                TrackedIndex::parse(&good[..cut], 20, false).is_err(),
                "{cut}"
            );
        }
        let mut many = good.clone();
        many[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(
            TrackedIndex::parse(&many, 20, false).unwrap_err(),
            IndexError::TooLarge
        );
    }

    #[test]
    fn varints_follow_git() {
        assert_eq!(varint(&[0x05]).unwrap(), (5, 1));
        // 0x80 0x00 encodes 128 in Git's offset encoding.
        assert_eq!(varint(&[0x80, 0x00]).unwrap(), (128, 2));
        assert!(varint(&[0x80]).is_err());
        assert!(varint(&[0xff; 12]).is_err());
    }

    #[test]
    fn config_values_are_read_per_section() {
        let text = "[core]\n\tignorecase = true ; note\n[extensions]\n\tobjectFormat = sha256\n[other]\nignorecase = false\n";
        assert_eq!(config_bool(text, "core", "ignorecase"), Some(true));
        assert_eq!(
            config_value(text, "extensions", "objectformat").as_deref(),
            Some("sha256")
        );
        assert_eq!(config_value(text, "core", "excludesfile"), None);
    }

    #[test]
    fn consumers_have_their_own_policies() {
        let ignored = PathStatus {
            git_ignored: true,
            ..PathStatus::default()
        };
        let tracked = PathStatus {
            git_ignored: true,
            tracked: true,
            ..PathStatus::default()
        };
        let excluded = PathStatus {
            excluded: true,
            ..PathStatus::default()
        };
        assert!(Consumer::Explorer.visits(ignored));
        assert!(Consumer::Explorer.visits(excluded));
        assert!(
            !Consumer::Search {
                include_ignored: false
            }
            .visits(ignored)
        );
        assert!(
            Consumer::Search {
                include_ignored: true
            }
            .visits(ignored)
        );
        assert!(
            !Consumer::Search {
                include_ignored: true
            }
            .visits(excluded)
        );
        assert!(
            Consumer::Search {
                include_ignored: false
            }
            .visits(tracked)
        );
        assert!(!Consumer::Scan.visits(ignored));
        assert!(Consumer::Scan.visits(tracked));
    }
}
