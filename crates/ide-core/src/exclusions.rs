//! The shared ignore and exclusion service.
//!
//! One answer, shared by every consumer (explorer, search, quick open,
//! agent scans, the file watcher), to "what is this path?":
//!
//! - **Version control ignore rules.** Asked of the ignore rules of every
//!   enabled version control provider (`ide_vcs::IgnoreRules`; Git's are
//!   `ide_vcs_git::GitIgnore`). The repository with the deepest root
//!   decides, across providers: once the repository registry is known
//!   ([`Exclusions::set_boundaries`]), a nested repository of another
//!   provider is its own boundary, and one whose provider has no ignore
//!   rules ignores nothing.
//! - **Tracked status.** A path the repository tracks stays tracked even
//!   when a rule matches it, as in Git.
//! - **Indexing exclusions.** Folder names never walked for search, quick
//!   open or scans (`.git`, `node_modules`, configured names). The explorer
//!   still hides them, as before.
//!
//! AI privacy is a separate decision (`[ai]` exclusions and sharing
//! permissions) made in the AI host; since Phase 3 036 it also asks this
//! service, so an ignored file is not shared unless `[ai]
//! include_ignored` names it. None of this is a security boundary:
//! an ignored file can still be opened by the user, and trust decisions do
//! not look at ignore rules.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::SystemTime;

use ide_vcs::{IgnoreExplanation, IgnoreProposal, IgnoreRules, IgnoreStatus};

pub use ide_vcs_git::GlobalExcludes;

/// What the service knows about one path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PathStatus {
    /// A version control ignore rule matches the path or one of its folders.
    pub vcs_ignored: bool,
    /// The repository's index lists the path (or, for a folder, a file
    /// below it).
    pub tracked: bool,
    /// An indexing exclusion (a folder name such as `node_modules`)
    /// matches the path or one of its folders.
    pub excluded: bool,
}

impl PathStatus {
    /// Ignored: matched by a rule and not tracked.
    pub fn ignored(&self) -> bool {
        self.vcs_ignored && !self.tracked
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

/// A repository root and the provider that owns it, from the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boundary {
    pub root: PathBuf,
    pub provider: String,
}

/// The service. Cheap to clone; safe to use from background threads.
#[derive(Debug, Clone)]
pub struct Exclusions {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    excluded_names: BTreeSet<String>,
    /// Ignore rules per provider id.
    rules: Vec<(String, Arc<dyn IgnoreRules>)>,
    /// Repository roots, deepest first (empty until the registry is known).
    boundaries: RwLock<Vec<Boundary>>,
    /// Providers left out (their extension is off, EM-009): their rules
    /// answer nothing and keep no cache.
    left_out: RwLock<BTreeSet<String>>,
    /// Bumped whenever a decision may have changed.
    version: AtomicU64,
}

impl Exclusions {
    /// `rules`: each enabled provider's id and ignore rules.
    pub fn new(
        excluded_names: impl IntoIterator<Item = String>,
        rules: Vec<(String, Arc<dyn IgnoreRules>)>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                excluded_names: excluded_names.into_iter().collect(),
                rules,
                boundaries: RwLock::new(Vec::new()),
                left_out: RwLock::new(BTreeSet::new()),
                version: AtomicU64::new(0),
            }),
        }
    }

    /// Only Git's rules (tests and tools).
    pub fn with_git(
        excluded_names: impl IntoIterator<Item = String>,
        global: GlobalExcludes,
    ) -> Self {
        Self::new(
            excluded_names,
            vec![(
                ide_vcs_git::ID.to_owned(),
                Arc::new(ide_vcs_git::GitIgnore::new(global)) as Arc<dyn IgnoreRules>,
            )],
        )
    }

    /// Folder names excluded from indexing.
    pub fn excluded_names(&self) -> &BTreeSet<String> {
        &self.inner.excluded_names
    }

    /// Changes whenever a decision may have changed.
    pub fn version(&self) -> u64 {
        self.inner.version.load(Ordering::SeqCst)
    }

    fn bump(&self) {
        self.inner.version.fetch_add(1, Ordering::SeqCst);
    }

    /// Forget everything cached (rules or the index changed somewhere).
    pub fn invalidate_all(&self) {
        for (_, rules) in &self.inner.rules {
            rules.invalidate();
        }
        self.bump();
    }

    /// Leave out the rules of these providers (their extension was
    /// disabled, EM-009); what they cached is dropped.
    pub fn set_left_out(&self, providers: BTreeSet<String>) {
        let mut current = self
            .inner
            .left_out
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if *current == providers {
            return;
        }
        for (id, rules) in &self.inner.rules {
            if providers.contains(id) {
                rules.invalidate();
            }
        }
        *current = providers;
        drop(current);
        self.bump();
    }

    /// The repositories the registry found: a nested repository of another
    /// provider stops the outer rules.
    pub fn set_boundaries(&self, mut boundaries: Vec<Boundary>) {
        boundaries.sort_by(|a, b| {
            b.root
                .components()
                .count()
                .cmp(&a.root.components().count())
        });
        let mut current = self
            .inner
            .boundaries
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if *current != boundaries {
            *current = boundaries;
            drop(current);
            self.bump();
        }
    }

    /// A file changed on disk: drop what depends on it. Returns whether it
    /// was a rule or metadata file (decisions may have changed).
    pub fn file_changed(&self, path: &Path) -> bool {
        let mut relevant = false;
        for (_, rules) in &self.inner.rules {
            relevant |= rules.file_changed(path);
        }
        if relevant {
            self.bump();
        }
        relevant
    }

    /// Whether a folder name is excluded from indexing.
    pub fn is_excluded_name(&self, name: &str) -> bool {
        self.inner.excluded_names.contains(name)
    }

    /// The rules that decide for `path`, with their answer: the deepest
    /// repository across providers, unless a deeper repository of a
    /// provider without an answer owns the path.
    fn deciding(&self, path: &Path, is_dir: bool) -> Option<(&Arc<dyn IgnoreRules>, IgnoreStatus)> {
        let left_out = self
            .inner
            .left_out
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let best = self
            .inner
            .rules
            .iter()
            .filter(|(id, _)| !left_out.contains(id))
            .filter_map(|(id, rules)| rules.status(path, is_dir).map(|s| (id, rules, s)))
            .max_by_key(|(_, _, s)| s.repo_root.components().count())?;
        let boundaries = self
            .inner
            .boundaries
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let owner = boundaries.iter().find(|b| path.starts_with(&b.root));
        if let Some(owner) = owner
            && owner.root != best.2.repo_root
            && owner.root.starts_with(&best.2.repo_root)
        {
            // A repository nested in the deciding one, of a provider whose
            // rules did not answer: the outer rules stop at its boundary.
            return None;
        }
        Some((best.1, best.2))
    }

    /// The status of a canonical path. `is_dir` is the caller's knowledge
    /// of the entry's kind (no extra `stat` here).
    pub fn status(&self, path: &Path, is_dir: bool) -> PathStatus {
        let excluded = path
            .iter()
            .filter_map(|c| c.to_str())
            .any(|c| self.inner.excluded_names.contains(c));
        match self.deciding(path, is_dir) {
            Some((_, status)) => PathStatus {
                vcs_ignored: status.ignored_by_rule,
                tracked: status.tracked,
                excluded,
            },
            None => PathStatus {
                excluded,
                ..PathStatus::default()
            },
        }
    }

    /// Whether the deciding provider's attributes mark the file at `path`
    /// as generated (Git's `linguist-generated`), for appearance
    /// classification.
    pub fn generated(&self, path: &Path) -> bool {
        self.deciding(path, false)
            .and_then(|(rules, _)| rules.generated(path))
            .unwrap_or(false)
    }

    /// The rule that decides whether `path` is ignored, if any.
    pub fn explain(&self, path: &Path, is_dir: bool) -> Option<IgnoreExplanation> {
        let (rules, _) = self.deciding(path, is_dir)?;
        rules.explain(path, is_dir)
    }

    /// A rule that would ignore `path`, from the provider that decides.
    pub fn propose(&self, path: &Path, is_dir: bool) -> Option<IgnoreProposal> {
        let (rules, _) = self.deciding(path, is_dir)?;
        rules.propose(path, is_dir)
    }

    /// The rules that decide below the folder of `file`, as they would be
    /// if that rule file had `text`. `None` when no provider decides there
    /// or it cannot say.
    pub fn supposing(&self, file: &Path, text: &str) -> Option<Arc<dyn IgnoreRules>> {
        let (rules, _) = self.deciding(file, false)?;
        rules.supposing(file, text)
    }

    /// The rules that decide for `path`.
    pub fn deciding_rules(&self, path: &Path) -> Option<Arc<dyn IgnoreRules>> {
        self.deciding(path, false).map(|(rules, _)| rules.clone())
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
}

/// Modification stamp of a file, for callers that cache by it.
pub fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consumers_have_their_own_policies() {
        let ignored = PathStatus {
            vcs_ignored: true,
            ..PathStatus::default()
        };
        let tracked = PathStatus {
            vcs_ignored: true,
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
