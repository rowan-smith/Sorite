//! Git's ignore rules, decided in-process as Git decides them.
//!
//! Inside a Git repository only: `.gitignore` files from the repository
//! root down to the path's folder (deeper files win), then `info/exclude`,
//! then the user's global excludes file. The last matching pattern of a
//! file wins and `!` re-includes, but nothing below an ignored folder can
//! be re-included. A nested repository is its own boundary. A path in the
//! index stays tracked even when a pattern matches it. Patterns are matched
//! by the `ignore` crate's gitignore matcher; rule files are read here,
//! bounded, without following links. No process is started.
//!
//! The same matcher answers one attribute, `linguist-generated`, from
//! `.gitattributes` files (deeper files win, the last matching line of a
//! file wins) and `info/attributes` (which wins over them all), for
//! appearance classification. Attribute macros and quoted patterns are
//! not read.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

use super::files::{
    MAX_RULE_FILE_BYTES, canonicalize, common_dir, config_bool, config_value,
    git_global_excludes_file, pointer_target, read_bounded,
};
use super::index::{MAX_INDEX_BYTES, TrackedIndex};
use crate::model::{IgnoreExplanation, IgnoreProposal, IgnoreStatus};
use crate::provider::IgnoreRules;

/// Folder decisions and parsed rule files kept in the cache.
const MAX_CACHED_DIRS: usize = 16_384;
/// How far above a path a repository is looked for.
const MAX_REPO_SEARCH_DEPTH: usize = 64;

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

/// A parsed rule file and its lines (to name the deciding line).
#[derive(Debug)]
struct Rules {
    matcher: Gitignore,
    file: PathBuf,
    lines: Vec<String>,
}

/// A Git repository (or worktree) that contains workspace paths.
#[derive(Debug)]
struct Repo {
    /// The working tree's root.
    root: PathBuf,
    /// `info/exclude` (from the common directory for worktrees).
    info_exclude: Option<Arc<Rules>>,
    /// `linguist-generated` lines of `info/attributes`.
    info_generated: Option<Arc<Gitignore>>,
    /// Tracked paths, `/`-separated and relative to `root`; `None` when
    /// the index could not be read.
    index: Option<Arc<TrackedIndex>>,
    case_insensitive: bool,
}

/// One decision with the rule that made it.
#[derive(Debug, Clone)]
struct Decision {
    ignored: bool,
    rule: Option<(Arc<Rules>, String, bool)>,
}

/// Git's ignore rules. Cheap to clone; safe to use from background
/// threads.
#[derive(Debug, Clone)]
pub struct GitIgnore {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    global: GlobalExcludes,
    /// Rule files that are taken to have this text, whatever the disk says.
    supposed: HashMap<PathBuf, String>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// The global excludes file, parsed per repository root (its
    /// patterns are relative to the working tree).
    global: HashMap<PathBuf, Option<Arc<Rules>>>,
    /// Repository of a folder (`None`: not in a repository).
    repos: HashMap<PathBuf, Option<Arc<Repo>>>,
    /// Parsed `.gitignore` of a folder (`None`: it has none).
    gitignores: HashMap<PathBuf, Option<Arc<Rules>>>,
    /// Whether a folder is ignored by Git rules (before tracked status).
    dir_ignored: HashMap<PathBuf, Decision>,
    /// `linguist-generated` lines of a folder's `.gitattributes` (`None`:
    /// it has none).
    generated: HashMap<PathBuf, Option<Arc<Gitignore>>>,
}

impl GitIgnore {
    pub fn new(global: GlobalExcludes) -> Self {
        Self {
            inner: Arc::new(Inner {
                global,
                supposed: HashMap::new(),
                state: Mutex::new(State::default()),
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Git rules alone (no tracked status): an ignored folder above, or a
    /// rule for the path itself. Returns the decision and, when a parent
    /// decided, that parent.
    fn ignored_in(
        &self,
        state: &mut State,
        repo: &Repo,
        path: &Path,
        is_dir: bool,
    ) -> (Decision, Option<PathBuf>) {
        let Ok(relative) = path.strip_prefix(&repo.root) else {
            return (
                Decision {
                    ignored: false,
                    rule: None,
                },
                None,
            );
        };
        // Folders between the repository root and the path, top down.
        let mut dir = repo.root.clone();
        let components: Vec<_> = relative.iter().collect();
        for part in &components[..components.len().saturating_sub(1)] {
            dir.push(part);
            let decision = self.dir_ignored(state, repo, &dir);
            if decision.ignored {
                return (decision, Some(dir));
            }
        }
        if is_dir {
            (self.dir_ignored(state, repo, path), None)
        } else {
            (self.decide(state, repo, path, false), None)
        }
    }

    fn dir_ignored(&self, state: &mut State, repo: &Repo, dir: &Path) -> Decision {
        if let Some(known) = state.dir_ignored.get(dir) {
            return known.clone();
        }
        let decision = self.decide(state, repo, dir, true);
        if state.dir_ignored.len() >= MAX_CACHED_DIRS {
            state.dir_ignored.clear();
        }
        state
            .dir_ignored
            .insert(dir.to_path_buf(), decision.clone());
        decision
    }

    /// One path's own decision: the deepest `.gitignore` with a match,
    /// then `info/exclude`, then the global file.
    fn decide(&self, state: &mut State, repo: &Repo, path: &Path, is_dir: bool) -> Decision {
        let decided = |rules: &Arc<Rules>| -> Option<Decision> {
            match rules.matcher.matched(path, is_dir) {
                Match::Ignore(glob) => Some(Decision {
                    ignored: true,
                    rule: Some((rules.clone(), glob.original().to_owned(), false)),
                }),
                Match::Whitelist(glob) => Some(Decision {
                    ignored: false,
                    rule: Some((rules.clone(), glob.original().to_owned(), true)),
                }),
                Match::None => None,
            }
        };
        let mut folder = path.parent();
        while let Some(dir) = folder {
            if !dir.starts_with(&repo.root) {
                break;
            }
            if let Some(rules) = self.gitignore(state, repo, dir)
                && let Some(decision) = decided(&rules)
            {
                return decision;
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
            if let Some(decision) = decided(&rules) {
                return decision;
            }
        }
        Decision {
            ignored: false,
            rule: None,
        }
    }

    fn gitignore(&self, state: &mut State, repo: &Repo, dir: &Path) -> Option<Arc<Rules>> {
        if let Some(known) = state.gitignores.get(dir) {
            return known.clone();
        }
        // Never read rules through a link: a folder reached through one
        // (its canonical path differs) is beyond Git's reach too.
        let real = canonicalize(dir).is_ok_and(|c| c == dir);
        let file = dir.join(".gitignore");
        let rules = real
            .then(|| match self.inner.supposed.get(&file) {
                Some(text) => parse_rules(dir, &file, text, repo.case_insensitive),
                None => read_rules(dir, &file, repo.case_insensitive),
            })
            .flatten()
            .map(Arc::new);
        if state.gitignores.len() >= MAX_CACHED_DIRS {
            state.gitignores.clear();
        }
        state.gitignores.insert(dir.to_path_buf(), rules.clone());
        rules
    }

    fn generated_rules(
        &self,
        state: &mut State,
        repo: &Repo,
        dir: &Path,
    ) -> Option<Arc<Gitignore>> {
        if let Some(known) = state.generated.get(dir) {
            return known.clone();
        }
        let real = canonicalize(dir).is_ok_and(|c| c == dir);
        let rules = real
            .then(|| read_generated(dir, &dir.join(".gitattributes"), repo.case_insensitive))
            .flatten()
            .map(Arc::new);
        if state.generated.len() >= MAX_CACHED_DIRS {
            state.generated.clear();
        }
        state.generated.insert(dir.to_path_buf(), rules.clone());
        rules
    }

    fn global(&self, state: &mut State, repo: &Repo) -> Option<Arc<Rules>> {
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

    fn tracked(repo: &Repo, path: &Path, is_dir: bool) -> bool {
        if path == repo.root {
            return true;
        }
        let relative = relative_slash(&repo.root, path);
        repo.index.as_ref().is_some_and(|index| {
            if is_dir {
                index.contains_dir(&relative, repo.case_insensitive)
            } else {
                index.contains(&relative, repo.case_insensitive)
            }
        })
    }
}

impl IgnoreRules for GitIgnore {
    fn status(&self, path: &Path, is_dir: bool) -> Option<IgnoreStatus> {
        let mut state = self.lock();
        let repo = self.repo_for(&mut state, path, is_dir)?;
        if path == repo.root {
            return Some(IgnoreStatus {
                repo_root: repo.root.clone(),
                ignored_by_rule: false,
                tracked: true,
            });
        }
        let tracked = Self::tracked(&repo, path, is_dir);
        let (decision, _) = self.ignored_in(&mut state, &repo, path, is_dir);
        Some(IgnoreStatus {
            repo_root: repo.root.clone(),
            ignored_by_rule: decision.ignored,
            tracked,
        })
    }

    fn explain(&self, path: &Path, is_dir: bool) -> Option<IgnoreExplanation> {
        let mut state = self.lock();
        let repo = self.repo_for(&mut state, path, is_dir)?;
        if path == repo.root {
            return None;
        }
        let (decision, parent) = self.ignored_in(&mut state, &repo, path, is_dir);
        let (rules, pattern, negated) = decision.rule?;
        let line = rules
            .lines
            .iter()
            .rposition(|l| trim_trailing_unescaped_spaces(l) == pattern)
            .map_or(0, |i| i + 1);
        Some(IgnoreExplanation {
            source: rules.file.clone(),
            line,
            pattern,
            negated,
            via_parent: parent,
        })
    }

    fn propose(&self, path: &Path, is_dir: bool) -> Option<IgnoreProposal> {
        let mut state = self.lock();
        let repo = self.repo_for(&mut state, path, is_dir)?;
        if path == repo.root {
            return None;
        }
        let relative = relative_slash(&repo.root, path);
        let mut line = String::from("/");
        for (i, ch) in relative.chars().enumerate() {
            let special =
                matches!(ch, '*' | '?' | '[' | ']' | '\\') || (i == 0 && matches!(ch, '!' | '#'));
            if special {
                line.push('\\');
            }
            line.push(ch);
        }
        if line.ends_with(' ') {
            line.pop();
            line.push_str("\\ ");
        }
        if is_dir {
            line.push('/');
        }
        Some(IgnoreProposal {
            file: repo.root.join(".gitignore"),
            line,
        })
    }

    fn supposing(&self, file: &Path, text: &str) -> Option<Arc<dyn IgnoreRules>> {
        if file.file_name()? != ".gitignore" || text.len() as u64 > MAX_RULE_FILE_BYTES {
            return None;
        }
        let mut supposed = self.inner.supposed.clone();
        supposed.insert(file.to_path_buf(), text.to_owned());
        // What a rule file does not change, an index above all, is not read
        // again.
        let known = self.lock();
        let state = State {
            global: known.global.clone(),
            repos: known.repos.clone(),
            ..State::default()
        };
        Some(Arc::new(Self {
            inner: Arc::new(Inner {
                global: self.inner.global.clone(),
                supposed,
                state: Mutex::new(state),
            }),
        }))
    }

    fn generated(&self, path: &Path) -> Option<bool> {
        let mut state = self.lock();
        let repo = self.repo_for(&mut state, path, false)?;
        if path == repo.root {
            return None;
        }
        let answer = |m: &Gitignore| match m.matched(path, false) {
            Match::Ignore(_) => Some(true),
            Match::Whitelist(_) => Some(false),
            Match::None => None,
        };
        if let Some(answer) = repo.info_generated.as_deref().and_then(answer) {
            return Some(answer);
        }
        let mut folder = path.parent();
        while let Some(dir) = folder {
            if !dir.starts_with(&repo.root) {
                break;
            }
            if let Some(rules) = self.generated_rules(&mut state, &repo, dir)
                && let Some(answer) = answer(&rules)
            {
                return Some(answer);
            }
            if dir == repo.root {
                break;
            }
            folder = dir.parent();
        }
        None
    }

    fn file_changed(&self, path: &Path) -> bool {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let in_git_dir = path.components().any(|c| c.as_os_str() == ".git");
        let relevant = name == ".gitignore"
            || name == ".gitattributes"
            || (in_git_dir
                && matches!(name, "index" | "exclude" | "attributes" | "config" | "HEAD"))
            || name == ".git";
        if relevant {
            self.invalidate();
        }
        relevant
    }

    fn invalidate(&self) {
        *self.lock() = State::default();
    }
}

/// Open a repository whose working tree is `root` and whose `.git` entry
/// is `dot_git` (a folder, or a file naming the git directory for
/// worktrees and submodules).
fn open_repo(root: &Path, dot_git: &Path) -> Option<Repo> {
    let git_dir = if dot_git.is_dir() {
        dot_git.to_path_buf()
    } else {
        pointer_target(dot_git)?
    };
    // Worktrees share `info/exclude` and configuration with the main
    // repository (`commondir`).
    let common = common_dir(&git_dir);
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
    let info_generated = read_generated(
        root,
        &common.join("info").join("attributes"),
        case_insensitive,
    )
    .map(Arc::new);
    let index = read_bounded(&git_dir.join("index"), MAX_INDEX_BYTES)
        .and_then(|bytes| TrackedIndex::parse(&bytes, hash_len, case_insensitive).ok())
        .map(Arc::new);
    Some(Repo {
        root: root.to_path_buf(),
        info_exclude,
        info_generated,
        index,
        case_insensitive,
    })
}

/// Parse a rule file rooted at `root` (`None` if it is missing, a link,
/// too large or unreadable).
fn read_rules(root: &Path, file: &Path, case_insensitive: bool) -> Option<Rules> {
    let bytes = read_bounded(file, MAX_RULE_FILE_BYTES)?;
    let text = String::from_utf8_lossy(&bytes);
    parse_rules(root, file, &text, case_insensitive)
}

fn parse_rules(root: &Path, file: &Path, text: &str, case_insensitive: bool) -> Option<Rules> {
    let mut builder = GitignoreBuilder::new(root);
    builder.case_insensitive(case_insensitive).ok()?;
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    for line in &lines {
        // A bad pattern is skipped, like Git does.
        let _ = builder.add_line(Some(file.to_path_buf()), line);
    }
    Some(Rules {
        matcher: builder.build().ok()?,
        file: file.to_path_buf(),
        lines,
    })
}

/// The `linguist-generated` lines of an attributes file rooted at `root`,
/// as a matcher whose `Ignore` means generated and `Whitelist` means not
/// (`-linguist-generated`, `linguist-generated=false` or `!` unset).
/// `None` when the file is missing, unreadable or has no such line.
fn read_generated(root: &Path, file: &Path, case_insensitive: bool) -> Option<Gitignore> {
    let bytes = read_bounded(file, MAX_RULE_FILE_BYTES)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut builder = GitignoreBuilder::new(root);
    builder.case_insensitive(case_insensitive).ok()?;
    let mut any = false;
    for line in text.lines() {
        let line = line.trim();
        // Comments, macros, quoted patterns and negative patterns (which
        // Git forbids in attributes files) are skipped.
        if line.is_empty() || line.starts_with(['#', '[', '"', '!']) {
            continue;
        }
        let mut parts = line.split_ascii_whitespace();
        let Some(pattern) = parts.next() else {
            continue;
        };
        let mut value = None;
        for attr in parts {
            value = match attr {
                "linguist-generated" | "linguist-generated=true" => Some(true),
                "-linguist-generated" | "!linguist-generated" | "linguist-generated=false" => {
                    Some(false)
                }
                _ => value,
            };
        }
        let Some(generated) = value else {
            continue;
        };
        let rule = if generated {
            pattern.to_owned()
        } else {
            format!("!{pattern}")
        };
        if builder.add_line(Some(file.to_path_buf()), &rule).is_ok() {
            any = true;
        }
    }
    if !any {
        return None;
    }
    builder.build().ok()
}

/// Trailing spaces are dropped unless escaped with a backslash (as the
/// matcher does), so a rule's text can be found again in its file.
fn trim_trailing_unescaped_spaces(line: &str) -> &str {
    let mut end = line.len();
    let bytes = line.as_bytes();
    while end > 0 && bytes[end - 1] == b' ' {
        if end >= 2 && bytes[end - 2] == b'\\' {
            break;
        }
        end -= 1;
    }
    &line[..end]
}

fn relative_slash(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<_> = relative.iter().map(|c| c.to_string_lossy()).collect();
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_remembered_of_folders_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonicalize(dir.path()).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".gitignore"), "f7/\n").unwrap();
        let rules = GitIgnore::new(GlobalExcludes::None);
        let ignored = |i: usize| {
            let status = rules
                .status(&root.join(format!("f{i}/a.rs")), false)
                .unwrap();
            status.ignored_by_rule
        };
        assert!(ignored(7));
        for i in 8..MAX_CACHED_DIRS + 100 {
            assert!(!ignored(i));
        }
        let state = rules.lock();
        for kept in [
            state.repos.len(),
            state.gitignores.len(),
            state.dir_ignored.len(),
            state.generated.len(),
        ] {
            assert!(kept <= MAX_CACHED_DIRS, "{kept}");
        }
        drop(state);
        // Forgotten and read again: the same answer.
        assert!(ignored(7));
    }

    #[test]
    fn trailing_spaces_follow_the_matcher() {
        assert_eq!(trim_trailing_unescaped_spaces("a.txt   "), "a.txt");
        assert_eq!(trim_trailing_unescaped_spaces("a\\ "), "a\\ ");
        assert_eq!(trim_trailing_unescaped_spaces("a\\  "), "a\\ ");
    }
}
