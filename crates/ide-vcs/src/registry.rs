//! The repository registry: which repositories exist in a workspace, found
//! through every enabled provider, and which one owns each path.
//!
//! Ownership is decided across providers: the repository with the deepest
//! working tree root containing a path owns it, whatever its provider. A
//! Git repository inside another provider's repository (or the reverse) is
//! its own boundary. Discovery reads files only and is bounded.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_contracts::{ContractId, ExecutionTarget, Origin, ProviderHeader, QualifiedId};

use crate::model::{BUILT_IN_EXTENSION, CONTRACT_ID, CONTRACT_VERSION, Repository};
use crate::provider::{Cancel, VcsProvider};

/// The header of a built-in provider: `sorite.vcs/<id>`, compiled in, run
/// on this machine.
fn built_in_header(
    id: &str,
    version: ide_contracts::ContractVersion,
) -> Result<ProviderHeader, ide_contracts::ContractError> {
    Ok(ProviderHeader {
        id: QualifiedId::parse(&format!("{BUILT_IN_EXTENSION}/{id}"))?,
        contract: ContractId::parse(CONTRACT_ID)?,
        version,
        origin: Origin::BuiltIn,
        target: ExecutionTarget::Local,
    })
}

/// Bounds of one discovery.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Folders looked at per workspace root.
    pub max_dirs: usize,
    /// Folder depth below a workspace root.
    pub max_depth: usize,
    /// Repositories kept in total.
    pub max_repositories: usize,
    /// How far above a workspace root an enclosing repository is looked
    /// for.
    pub max_ancestors: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_dirs: 20_000,
            max_depth: 24,
            max_repositories: 512,
            max_ancestors: 64,
        }
    }
}

/// A provider that was not enabled, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub provider: String,
    pub reason: String,
    /// The typed reason, when the registration itself was refused.
    pub error: Option<ide_contracts::ContractError>,
}

/// What one discovery found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Discovery {
    pub repositories: Vec<Repository>,
    /// A limit was reached: nested repositories may be missing.
    pub truncated: bool,
    /// Cancelled before it finished; nothing should be applied.
    pub cancelled: bool,
}

/// Enabled providers and the repositories they found.
#[derive(Debug, Default, Clone)]
pub struct Registry {
    providers: Vec<Arc<dyn VcsProvider>>,
    /// The shared provider header of each enabled provider, in order.
    headers: Vec<ProviderHeader>,
    refused: Vec<Refusal>,
    /// Deepest root first, so the first match owns a path.
    repositories: Vec<Repository>,
    truncated: bool,
}

impl Registry {
    /// Enable the providers whose contract version this build supports.
    /// Order decides between two providers claiming the same root.
    pub fn new(providers: Vec<Arc<dyn VcsProvider>>) -> Self {
        let mut enabled: Vec<Arc<dyn VcsProvider>> = Vec::new();
        let mut headers = Vec::new();
        let mut refused = Vec::new();
        for provider in providers {
            let offer = provider.offer();
            let header = built_in_header(provider.id(), offer.contract).and_then(|header| {
                header.admit(&ContractId::parse(CONTRACT_ID)?, CONTRACT_VERSION)?;
                Ok(header)
            });
            if let Err(err) = &header {
                let reason = match err {
                    ide_contracts::ContractError::Version { offered, .. } => format!(
                        "{} needs version control contract version {offered}; this build implements version {CONTRACT_VERSION}",
                        provider.label(),
                    ),
                    err => format!("{} has an invalid id: {err}", provider.label()),
                };
                refused.push(Refusal {
                    provider: provider.id().to_owned(),
                    reason,
                    error: Some(err.clone()),
                });
            } else if enabled.iter().any(|p| p.id() == provider.id()) {
                refused.push(Refusal {
                    provider: provider.id().to_owned(),
                    reason: format!("another provider already has the id `{}`", provider.id()),
                    error: None,
                });
            } else if let Ok(header) = header {
                headers.push(header);
                enabled.push(provider);
            }
        }
        Self {
            providers: enabled,
            headers,
            refused,
            repositories: Vec::new(),
            truncated: false,
        }
    }

    pub fn providers(&self) -> &[Arc<dyn VcsProvider>] {
        &self.providers
    }

    /// The provider header of each enabled provider, in the order of
    /// [`Registry::providers`].
    pub fn headers(&self) -> &[ProviderHeader] {
        &self.headers
    }

    pub fn provider(&self, id: &str) -> Option<&Arc<dyn VcsProvider>> {
        self.providers.iter().find(|p| p.id() == id)
    }

    pub fn refused(&self) -> &[Refusal] {
        &self.refused
    }

    /// Every known repository, deepest root first.
    pub fn repositories(&self) -> &[Repository] {
        &self.repositories
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Metadata folder names of every enabled provider.
    pub fn metadata_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .providers
            .iter()
            .flat_map(|p| p.metadata_names().iter().map(|n| (*n).to_owned()))
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// Find repositories for `roots`. Reads files only; call it on a
    /// background thread. `skip` names folders not to walk into (indexing
    /// exclusions such as `node_modules`).
    pub fn discover(
        &self,
        roots: &[PathBuf],
        limits: Limits,
        skip: &dyn Fn(&Path) -> bool,
        cancel: &Cancel,
    ) -> Discovery {
        let metadata: HashSet<String> = self.metadata_names().into_iter().collect();
        let mut found: Vec<Repository> = Vec::new();
        let mut seen: HashSet<(String, PathBuf)> = HashSet::new();
        let mut truncated = false;
        let mut push = |repo: Repository, found: &mut Vec<Repository>, truncated: &mut bool| {
            if seen.insert((repo.provider.clone(), repo.root.clone())) {
                if found.len() >= limits.max_repositories {
                    *truncated = true;
                } else {
                    found.push(repo);
                }
            }
        };
        for root in roots {
            // A repository that encloses the root: the deepest one wins.
            for dir in root.ancestors().skip(1).take(limits.max_ancestors) {
                if cancel.is_cancelled() {
                    return cancelled();
                }
                let enclosing: Vec<Repository> = self
                    .providers
                    .iter()
                    .flat_map(|p| p.probe(dir))
                    .filter(|r| r.working_tree && root.starts_with(&r.root))
                    .collect();
                if !enclosing.is_empty() {
                    for repo in enclosing {
                        push(repo, &mut found, &mut truncated);
                    }
                    break;
                }
            }
            // The root and everything below it, breadth first.
            let mut queue = VecDeque::from([(root.clone(), 0usize)]);
            let mut visited = 0usize;
            while let Some((dir, depth)) = queue.pop_front() {
                if cancel.is_cancelled() {
                    return cancelled();
                }
                visited += 1;
                if visited > limits.max_dirs {
                    truncated = true;
                    break;
                }
                let mut is_storage = false;
                for provider in &self.providers {
                    for repo in provider.probe(&dir) {
                        is_storage |= repo.storage == dir;
                        push(repo, &mut found, &mut truncated);
                    }
                }
                if is_storage || depth >= limits.max_depth {
                    truncated |= depth >= limits.max_depth && !is_storage;
                    continue;
                }
                let Ok(entries) = fs::read_dir(&dir) else {
                    continue;
                };
                let mut children: Vec<PathBuf> = entries
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .filter(|e| !metadata.contains(e.file_name().to_string_lossy().as_ref()))
                    .map(|e| e.path())
                    .filter(|p| !skip(p))
                    .collect();
                children.sort();
                queue.extend(children.into_iter().map(|c| (c, depth + 1)));
            }
        }
        Discovery {
            repositories: found,
            truncated,
            cancelled: false,
        }
    }

    /// Replace the known repositories with a discovery's.
    pub fn apply(&mut self, discovery: Discovery) {
        if discovery.cancelled {
            return;
        }
        let order: Vec<String> = self.providers.iter().map(|p| p.id().to_owned()).collect();
        let mut repositories: Vec<Repository> = discovery
            .repositories
            .into_iter()
            .filter(|r| order.contains(&r.provider))
            .collect();
        repositories.sort_by(|a, b| {
            b.root
                .components()
                .count()
                .cmp(&a.root.components().count())
                .then_with(|| {
                    let rank = |p: &str| order.iter().position(|o| o == p);
                    rank(&a.provider).cmp(&rank(&b.provider))
                })
                .then_with(|| a.root.cmp(&b.root))
        });
        self.repositories = repositories;
        self.truncated = discovery.truncated;
    }

    /// Forget every repository (the workspace closed or the subsystem was
    /// turned off).
    pub fn clear(&mut self) {
        self.repositories.clear();
        self.truncated = false;
    }

    /// Forget repositories that no remaining workspace root needs: those
    /// inside a removed root and enclosing ones no other root is in.
    pub fn retain_roots(&mut self, roots: &[PathBuf]) {
        self.repositories.retain(|r| {
            roots
                .iter()
                .any(|root| r.root.starts_with(root) || root.starts_with(&r.root))
        });
    }

    /// The repository that owns `path`: the deepest working tree root
    /// containing it, across providers.
    pub fn owner(&self, path: &Path) -> Option<&Repository> {
        self.repositories
            .iter()
            .find(|r| r.working_tree && path.starts_with(&r.root))
    }

    /// The repository with this provider and root.
    pub fn repository(&self, provider: &str, root: &Path) -> Option<&Repository> {
        self.repositories
            .iter()
            .find(|r| r.provider == provider && r.root == root)
    }

    /// Whether `path` is owned by `repo` (and not by a repository nested
    /// in it).
    pub fn owns(&self, repo: &Repository, path: &Path) -> bool {
        self.owner(path)
            .is_some_and(|o| o.provider == repo.provider && o.root == repo.root)
    }
}

fn cancelled() -> Discovery {
    Discovery {
        cancelled: true,
        ..Discovery::default()
    }
}
