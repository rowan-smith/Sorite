//! Version control (Phase 3 task 006): the core's provider-neutral
//! repositories and status, for the Explorer badges and the status bar.
//!
//! Nothing runs until the page first asks (`vcs_state`), which activates
//! the core's subsystem: repositories are discovered in the background and
//! their status read through each provider; `vcsChanged` says that either
//! changed. Explorer entries carry their badge in `list_folder`. Ignore
//! explanations name the deciding rule; ignoring a path is a reviewed edit
//! (`reviewRequested`), never a write. Git-only facts reach the page as
//! provider labels; the page shows provider capabilities only for the
//! provider that offers them.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use ide_core::vcs::{RepoStatus, VcsPathStatus, VcsRepositoryView};
use ide_vcs::{Change, Label};
use serde::Serialize;

use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Changes returned by one `vcs_changes` call.
const MAX_WIRE_CHANGES: usize = 5_000;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireLabel {
    pub id: String,
    pub label: String,
}

fn labels(list: &[Label]) -> Vec<WireLabel> {
    list.iter()
        .map(|l| WireLabel {
            id: l.id.clone(),
            label: l.label.clone(),
        })
        .collect()
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireVcsProvider {
    pub id: String,
    pub label: String,
    /// Shared capabilities (`status`, `ignore`).
    pub capabilities: Vec<String>,
    /// Provider-only capabilities (`git.index`).
    pub provider_capabilities: Vec<WireLabel>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireRepoStatus {
    Loading,
    Ready {
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        changes: usize,
        truncated: bool,
        details: Vec<WireLabel>,
    },
    Failed {
        message: String,
    },
    Unavailable {
        reason: String,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireRepository {
    /// Opaque; pass back to `vcs_changes`.
    pub id: String,
    pub provider: String,
    pub provider_label: String,
    /// Folder name, for people.
    pub name: String,
    /// Workspace-relative root; "" when the repository encloses a folder.
    pub path: String,
    pub labels: Vec<WireLabel>,
    pub revision: Option<String>,
    pub read_only: bool,
    pub initialised: bool,
    pub working_tree: bool,
    pub capabilities: Vec<String>,
    pub provider_capabilities: Vec<WireLabel>,
    pub status: WireRepoStatus,
    pub refreshing: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireVcsState {
    /// Repositories are being looked for.
    pub discovering: bool,
    pub providers: Vec<WireVcsProvider>,
    /// Providers not enabled, with the reason.
    pub refused: Vec<String>,
    /// Outermost first.
    pub repositories: Vec<WireRepository>,
}

/// A path's badge.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireVcsBadge {
    /// `modified`, `added`, `deleted`, `renamed`, `copied`,
    /// `typechanged`, `untracked`, `ignored`, `conflicted`.
    pub change: String,
    /// A folder showing the strongest change below it.
    pub inherited: bool,
    pub provider: String,
    /// Provider states, for the tooltip.
    pub states: Vec<WireLabel>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireVcsChange {
    /// Workspace-relative; "" when outside every folder.
    pub path: String,
    pub change: String,
    /// The old path of a rename or copy.
    pub from: Option<String>,
    pub states: Vec<WireLabel>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireIgnoreExplanation {
    /// Workspace-relative rule file, or None outside the workspace (then
    /// `display` names it).
    pub source: Option<String>,
    pub display: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub line: usize,
    pub pattern: String,
    /// A re-including rule: the path is not ignored.
    pub negated: bool,
    /// The rule matched this folder above the path.
    pub via_parent: Option<String>,
    /// The repository tracks the path, so no rule ignores it.
    pub tracked: bool,
}

pub(crate) fn badge(status: &VcsPathStatus) -> WireVcsBadge {
    WireVcsBadge {
        change: status.change.id().to_owned(),
        inherited: status.inherited,
        provider: status.provider.clone(),
        states: labels(&status.states),
    }
}

pub(crate) fn repo_id(provider: &str, root: &Path) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    provider.hash(&mut h);
    root.hash(&mut h);
    format!("{provider}-{:016x}", h.finish())
}

impl Owner {
    pub(crate) fn inside(&self, path: &Path) -> Option<String> {
        self.ide
            .owner_root(path)
            .is_some()
            .then(|| self.wire_path(path))
    }

    fn wire_repository(&self, repo: &VcsRepositoryView) -> WireRepository {
        let status = match &repo.status {
            RepoStatus::Loading => WireRepoStatus::Loading,
            RepoStatus::Ready(report) => WireRepoStatus::Ready {
                changes: repo.changes,
                truncated: report.truncated,
                details: labels(&report.details),
            },
            RepoStatus::Failed(message) => WireRepoStatus::Failed {
                message: message.clone(),
            },
            RepoStatus::Unavailable(reason) => WireRepoStatus::Unavailable {
                reason: reason.clone(),
            },
        };
        WireRepository {
            id: repo_id(&repo.provider, &repo.root),
            provider: repo.provider.clone(),
            provider_label: repo.provider_label.clone(),
            name: repo
                .root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: self.inside(&repo.root).unwrap_or_default(),
            labels: labels(&repo.labels),
            revision: repo.revision.clone(),
            read_only: repo.read_only,
            initialised: repo.initialised,
            working_tree: repo.working_tree,
            capabilities: repo.capabilities.iter().map(|c| (*c).to_owned()).collect(),
            provider_capabilities: labels(&repo.provider_capabilities),
            status,
            refreshing: repo.refreshing,
        }
    }

    /// Repositories and providers; the first call turns version control
    /// on (discovery starts in the background, `vcsChanged` follows).
    pub fn vcs_state(&mut self) -> Result<WireVcsState, BridgeError> {
        if self.ide.workspace().is_none() {
            return Err(BridgeError::NoWorkspace);
        }
        self.ide.vcs_activate();
        Ok(WireVcsState {
            discovering: self.ide.vcs_discovering(),
            providers: self
                .ide
                .vcs_providers()
                .into_iter()
                .map(|p| WireVcsProvider {
                    id: p.id,
                    label: p.label,
                    capabilities: p.capabilities.iter().map(|c| (*c).to_owned()).collect(),
                    provider_capabilities: labels(&p.provider_capabilities),
                })
                .collect(),
            refused: self
                .ide
                .vcs_refused()
                .into_iter()
                .map(|r| r.reason)
                .collect(),
            repositories: self
                .ide
                .vcs_repositories()
                .iter()
                .map(|r| self.wire_repository(r))
                .collect(),
        })
    }

    /// Read every repository again (and look for new ones).
    pub fn vcs_refresh(&mut self) -> Result<(), BridgeError> {
        if self.ide.workspace().is_none() {
            return Err(BridgeError::NoWorkspace);
        }
        self.ide.vcs_refresh();
        self.report_vcs_changes();
        Ok(())
    }

    pub(crate) fn repository_by_id(&self, id: &str) -> Result<VcsRepositoryView, BridgeError> {
        if id.len() > 128 {
            return Err(BridgeError::invalid("repository id"));
        }
        self.ide
            .vcs_repositories()
            .into_iter()
            .find(|r| repo_id(&r.provider, &r.root) == id)
            .ok_or_else(|| BridgeError::NotFound("repository".into()))
    }

    /// A repository's changes, by path (its nested repositories' are
    /// theirs).
    pub fn vcs_changes(&mut self, id: &str) -> Result<Vec<WireVcsChange>, BridgeError> {
        let repo = self.repository_by_id(id)?;
        Ok(self
            .ide
            .vcs_changes(&repo.provider, &repo.root)
            .into_iter()
            .take(MAX_WIRE_CHANGES)
            .map(|(path, status)| WireVcsChange {
                path: self.inside(&path).unwrap_or_default(),
                change: status.change.id().to_owned(),
                from: match &status.change {
                    Change::Renamed { from } | Change::Copied { from } => self.inside(from),
                    _ => None,
                },
                states: labels(&status.states),
            })
            .collect())
    }

    /// The badge of a listed explorer entry (None while version control is
    /// off).
    pub(crate) fn vcs_badge(&self, path: &Path) -> Option<WireVcsBadge> {
        if !self.ide.vcs_active() {
            return None;
        }
        self.ide.vcs_path_status(path).map(|s| badge(&s))
    }

    fn entry_kind(&self, relative: &str) -> Result<(PathBuf, bool), BridgeError> {
        let path = self.workspace_path(relative)?;
        let is_dir = self
            .ide
            .owner_root(&path)
            .and_then(|root| root.tree.find(&path).map(|id| root.tree.node(id).kind))
            .map(|kind| kind == ide_core::workspace::NodeKind::Directory)
            .ok_or_else(|| BridgeError::NotFound("file".into()))?;
        Ok((path, is_dir))
    }

    /// Why an entry is ignored (or re-included), or None when no rule
    /// matches it.
    pub fn vcs_explain_ignore(
        &mut self,
        relative: &str,
    ) -> Result<Option<WireIgnoreExplanation>, BridgeError> {
        let (path, is_dir) = self.entry_kind(relative)?;
        let tracked = self.ide.exclusions().status(&path, is_dir).tracked;
        Ok(self
            .ide
            .vcs_explain_ignore(&path, is_dir)
            .map(|why| WireIgnoreExplanation {
                source: self.inside(&why.source),
                display: why.source.display().to_string(),
                line: why.line,
                pattern: why.pattern,
                negated: why.negated,
                via_parent: why.via_parent.as_deref().and_then(|p| self.inside(p)),
                tracked,
            }))
    }

    /// Propose a rule that ignores an entry, through the review.
    pub fn vcs_ignore(&mut self, relative: &str) -> Result<(), BridgeError> {
        let (path, is_dir) = self.entry_kind(relative)?;
        let proposal = self
            .ide
            .vcs_propose_ignore(&path, is_dir)
            .map_err(BridgeError::Refused)?;
        self.start_review(proposal);
        Ok(())
    }

    /// `vcsChanged` (and `explorerChanged`, for the badges) when
    /// repositories or statuses changed.
    pub(crate) fn report_vcs_changes(&mut self) {
        let seen = self.ide.vcs_version();
        if seen != self.vcs_seen {
            self.vcs_seen = seen;
            self.emit(Event::VcsChanged);
            self.emit(Event::ExplorerChanged);
        }
    }
}
