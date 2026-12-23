//! History and annotations (Phase 3 task 009): paged revision lists with
//! the provider's graph lanes when it draws one, revision details, their
//! changes in the shared diff view, and per-line annotations of open
//! documents and of files at older revisions.
//!
//! Repositories are named by the ids `vcs_state` gives; paths outside the
//! open folders are shown repository-relative and cannot be opened.

use std::path::Path;

use ide_core::vcs::history::{
    AnnotationState, DetailState, DocumentAnnotation, HistoryView, LineOrigin,
    RevisionAnnotationState,
};
use ide_vcs::{
    AnnotatedRevision, Annotation, GraphRow, HistoryFilter, HistoryScope, RevisionDetail,
    RevisionInfo,
};
use serde::{Deserialize, Serialize};

use crate::documents::parse_u64;
use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};
use crate::vcs::{WireLabel, repo_id};

/// Revisions one `vcs_history` reply carries at most.
const MAX_WIRE_REVISIONS: usize = 1_000;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireRevisionRef {
    pub name: String,
    pub kind: WireLabel,
    pub current: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireRevision {
    pub id: String,
    pub short_id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    /// Seconds since the Unix epoch.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub time: i64,
    pub subject: String,
    pub refs: Vec<WireRevisionRef>,
    /// In a file's history: the file's name in this revision, relative to
    /// the repository.
    pub path: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireGraphRow {
    pub column: u16,
    pub up: Vec<u16>,
    pub down: Vec<u16>,
    /// `[column above, column below]`.
    pub through: Vec<[u16; 2]>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireVcsHistoryFilter {
    pub text: String,
    pub author: String,
    /// Every branch, not only the current one.
    pub all: bool,
}

/// Part of a history view: revisions from `from`.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireVcsHistory {
    pub id: String,
    /// Changes when the list starts again (a new filter).
    pub generation: String,
    pub repository: String,
    pub repository_name: String,
    pub provider: String,
    /// `repository`, `folder` or `file`.
    pub scope: String,
    /// What the view is of, repository-relative ("" for the repository).
    pub target: String,
    pub filter: WireVcsHistoryFilter,
    /// Revisions in the view.
    pub total: u32,
    pub from: u32,
    pub revisions: Vec<WireRevision>,
    /// Lanes for `revisions` when the provider draws a graph for the view.
    pub graph: Option<Vec<WireGraphRow>>,
    pub loading: bool,
    pub more: bool,
    pub capped: bool,
    pub error: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireRevisionChange {
    /// Repository-relative.
    pub path: String,
    pub old_path: Option<String>,
    pub change: String,
    /// Workspace path when the file is inside an open folder (it can be
    /// opened and compared).
    pub open_path: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireRevisionDetail {
    Loading,
    Failed { message: String },
    Ready(Box<WireReadyRevision>),
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireReadyRevision {
    pub revision: WireRevision,
    pub committer: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub commit_time: i64,
    pub message: String,
    pub message_truncated: bool,
    /// The parent the changes are against (`:empty` before the first).
    pub compared_with: String,
    pub changes: Vec<WireRevisionChange>,
    pub changes_truncated: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireAnnotatedRevision {
    pub id: String,
    pub short_id: String,
    pub author: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub time: i64,
    pub subject: String,
    /// Repository-relative name of the file in that revision.
    pub path: String,
}

/// Per line: an index into `revisions`, `-1` uncommitted (saved but in no
/// revision), `-2` unsaved (the editor differs from the file).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireAnnotation {
    Off,
    Loading,
    Failed {
        message: String,
    },
    Ready {
        /// The buffer revision it is for.
        revision: String,
        repository: String,
        lines: Vec<i32>,
        revisions: Vec<WireAnnotatedRevision>,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireRevisionAnnotation {
    Loading,
    Failed {
        message: String,
    },
    Ready {
        path: String,
        revision: String,
        repository: String,
        text: String,
        lines: Vec<i32>,
        revisions: Vec<WireAnnotatedRevision>,
    },
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn revision(root: &Path, r: &RevisionInfo) -> WireRevision {
    WireRevision {
        id: r.id.clone(),
        short_id: r.short_id.clone(),
        parents: r.parents.clone(),
        author: r.author.clone(),
        email: r.email.clone(),
        time: r.time,
        subject: r.subject.clone(),
        refs: r
            .refs
            .iter()
            .map(|x| WireRevisionRef {
                name: x.name.clone(),
                kind: WireLabel {
                    id: x.kind.id.clone(),
                    label: x.kind.label.clone(),
                },
                current: x.current,
            })
            .collect(),
        path: r.path.as_deref().map(|p| rel(root, p)),
    }
}

fn graph_row(g: &GraphRow) -> WireGraphRow {
    WireGraphRow {
        column: g.column,
        up: g.up.clone(),
        down: g.down.clone(),
        through: g.through.iter().map(|(a, b)| [*a, *b]).collect(),
    }
}

fn annotated(root: &Path, revisions: &[AnnotatedRevision]) -> Vec<WireAnnotatedRevision> {
    revisions
        .iter()
        .map(|r| WireAnnotatedRevision {
            id: r.id.clone(),
            short_id: r.short_id.clone(),
            author: r.author.clone(),
            time: r.time,
            subject: r.subject.clone(),
            path: rel(root, &r.path),
        })
        .collect()
}

fn check_text(value: &str, what: &str, max: usize) -> Result<(), BridgeError> {
    if value.is_empty() || value.len() > max || value.chars().any(char::is_control) {
        return Err(BridgeError::invalid(what));
    }
    Ok(())
}

impl Owner {
    fn history_id(&self, id: &str) -> Result<u64, BridgeError> {
        parse_u64(id, "history")
    }

    /// Open a history view of a repository (by id) or of a workspace file
    /// or folder. `vcsHistoryChanged` names it as pages arrive.
    pub fn vcs_open_history(
        &mut self,
        repository: Option<&str>,
        path: Option<&str>,
        is_dir: bool,
    ) -> Result<String, BridgeError> {
        let target = match (repository, path) {
            (Some(id), None) => self.repository_by_id(id)?.root,
            (None, Some(path)) => self.workspace_path(path)?,
            _ => return Err(BridgeError::invalid("repository or path")),
        };
        let id = self
            .ide
            .vcs_open_history(&target, is_dir || repository.is_some())
            .map_err(BridgeError::Refused)?;
        Ok(id.to_string())
    }

    pub fn vcs_history(&mut self, id: &str, from: u32) -> Result<WireVcsHistory, BridgeError> {
        let id = self.history_id(id)?;
        let view = self
            .ide
            .vcs_history(id)
            .cloned()
            .ok_or_else(|| BridgeError::NotFound("history".into()))?;
        Ok(self.wire_history(&view, from as usize))
    }

    fn wire_history(&self, v: &HistoryView, from: usize) -> WireVcsHistory {
        let from = from.min(v.revisions.len());
        let end = (from + MAX_WIRE_REVISIONS).min(v.revisions.len());
        let root = &v.repo_root;
        let (scope, target) = match &v.scope {
            HistoryScope::Repository => ("repository", String::new()),
            HistoryScope::Path { path, is_dir } => {
                (if *is_dir { "folder" } else { "file" }, rel(root, path))
            }
            HistoryScope::Lines { path, .. } => ("lines", rel(root, path)),
        };
        WireVcsHistory {
            id: v.id.to_string(),
            generation: v.generation.to_string(),
            repository: repo_id(&v.provider, root),
            repository_name: root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            provider: v.provider.clone(),
            scope: scope.into(),
            target,
            filter: WireVcsHistoryFilter {
                text: v.filter.text.clone(),
                author: v.filter.author.clone(),
                all: v.filter.all,
            },
            total: v.revisions.len() as u32,
            from: from as u32,
            revisions: v.revisions[from..end]
                .iter()
                .map(|r| revision(root, r))
                .collect(),
            graph: v
                .graph
                .as_ref()
                .map(|g| g[from..end].iter().map(graph_row).collect()),
            loading: v.loading,
            more: v.more,
            capped: v.capped,
            error: v.error.clone(),
        }
    }

    pub fn vcs_history_more(&mut self, id: &str) -> Result<(), BridgeError> {
        let id = self.history_id(id)?;
        self.ide.vcs_history_more(id);
        Ok(())
    }

    pub fn vcs_history_filter(
        &mut self,
        id: &str,
        filter: &WireVcsHistoryFilter,
    ) -> Result<(), BridgeError> {
        let id = self.history_id(id)?;
        self.ide
            .vcs_history_filter(
                id,
                HistoryFilter {
                    text: filter.text.clone(),
                    author: filter.author.clone(),
                    all: filter.all,
                },
            )
            .map_err(BridgeError::Refused)
    }

    pub fn vcs_close_history(&mut self, id: &str) -> Result<(), BridgeError> {
        let id = self.history_id(id)?;
        self.ide.vcs_close_history(id);
        Ok(())
    }

    /// A revision's details: `loading` first, then `vcsHistoryChanged`
    /// with `details` set.
    pub fn vcs_revision(
        &mut self,
        repository: &str,
        rev: &str,
    ) -> Result<WireRevisionDetail, BridgeError> {
        check_text(rev, "revision", 256)?;
        let repo = self.repository_by_id(repository)?;
        if self.ide.vcs_revision_detail(&repo.root, rev).is_none() {
            self.ide
                .vcs_request_revision(&repo.root, rev)
                .map_err(BridgeError::Refused)?;
        }
        Ok(match self.ide.vcs_revision_detail(&repo.root, rev) {
            None | Some(DetailState::Loading) => WireRevisionDetail::Loading,
            Some(DetailState::Failed(message)) => WireRevisionDetail::Failed {
                message: message.clone(),
            },
            Some(DetailState::Ready(d)) => {
                let d: RevisionDetail = (**d).clone();
                self.wire_detail(&repo.root, &d)
            }
        })
    }

    fn wire_detail(&self, root: &Path, d: &RevisionDetail) -> WireRevisionDetail {
        WireRevisionDetail::Ready(Box::new(WireReadyRevision {
            revision: revision(root, &d.info),
            committer: d.committer.clone(),
            commit_time: d.commit_time,
            message: d.message.clone(),
            message_truncated: d.message_truncated,
            compared_with: d.compared_with.clone(),
            changes: d
                .changes
                .iter()
                .map(|c| WireRevisionChange {
                    path: rel(root, &c.path),
                    old_path: c.old_path.as_deref().map(|p| rel(root, p)),
                    change: c.change.id().to_owned(),
                    open_path: self.inside(&c.path),
                })
                .collect(),
            changes_truncated: d.changes_truncated,
        }))
    }

    /// Compare the `index`th change of a revision whose details were read.
    pub fn vcs_compare_revision_change(
        &mut self,
        repository: &str,
        rev: &str,
        index: u32,
    ) -> Result<String, BridgeError> {
        check_text(rev, "revision", 256)?;
        let repo = self.repository_by_id(repository)?;
        self.ide
            .vcs_compare_revision_change(&repo.root, rev, index as usize)
            .map(|id| id.to_string())
            .map_err(BridgeError::Refused)
    }

    pub fn vcs_annotate(&mut self, doc: &str, on: bool) -> Result<(), BridgeError> {
        let id = self.document_id(doc)?;
        self.ide
            .vcs_set_annotate(id, on)
            .map_err(BridgeError::Refused)
    }

    pub fn vcs_annotation(&mut self, doc: &str) -> Result<WireAnnotation, BridgeError> {
        let id = self.document_id(doc)?;
        Ok(match self.ide.vcs_document_annotation(id) {
            None => WireAnnotation::Off,
            Some(AnnotationState::Loading) => WireAnnotation::Loading,
            Some(AnnotationState::Failed(message)) => WireAnnotation::Failed {
                message: message.clone(),
            },
            Some(AnnotationState::Ready(a)) => {
                let a: &DocumentAnnotation = a;
                WireAnnotation::Ready {
                    revision: a.revision.to_string(),
                    repository: repo_id(&a.provider, &a.repo_root),
                    lines: a
                        .lines
                        .iter()
                        .map(|l| match l {
                            LineOrigin::Revision(i) => i32::try_from(*i).unwrap_or(i32::MAX),
                            LineOrigin::Uncommitted => -1,
                            LineOrigin::Unsaved => -2,
                        })
                        .collect(),
                    revisions: annotated(&a.repo_root, &a.revisions),
                }
            }
        })
    }

    /// Annotate a workspace file as it was in `rev`, with that text.
    pub fn vcs_annotate_revision(&mut self, path: &str, rev: &str) -> Result<String, BridgeError> {
        check_text(rev, "revision", 256)?;
        let path = self.workspace_path(path)?;
        self.ide
            .vcs_annotate_revision(&path, rev)
            .map(|id| id.to_string())
            .map_err(BridgeError::Refused)
    }

    pub fn vcs_revision_annotation(
        &mut self,
        id: &str,
    ) -> Result<WireRevisionAnnotation, BridgeError> {
        let id = parse_u64(id, "annotation")?;
        Ok(match self.ide.vcs_revision_annotation(id) {
            None => return Err(BridgeError::NotFound("annotation".into())),
            Some(RevisionAnnotationState::Loading) => WireRevisionAnnotation::Loading,
            Some(RevisionAnnotationState::Failed(message)) => WireRevisionAnnotation::Failed {
                message: message.clone(),
            },
            Some(RevisionAnnotationState::Ready(r)) => {
                let owner = self.ide.vcs_owner(&r.path);
                let root = owner.as_ref().map(|o| o.root.clone()).unwrap_or_default();
                let a: &Annotation = &r.annotation;
                WireRevisionAnnotation::Ready {
                    path: self.wire_path(&r.path),
                    revision: r.revision.clone(),
                    repository: owner
                        .as_ref()
                        .map(|o| repo_id(&o.provider, &o.root))
                        .unwrap_or_default(),
                    text: r.text.clone(),
                    lines: a
                        .lines
                        .iter()
                        .map(|l| l.map_or(-1, |i| i32::try_from(i).unwrap_or(i32::MAX)))
                        .collect(),
                    revisions: annotated(&root, &a.revisions),
                }
            }
        })
    }

    pub fn vcs_close_revision_annotation(&mut self, id: &str) -> Result<(), BridgeError> {
        let id = parse_u64(id, "annotation")?;
        self.ide.vcs_close_revision_annotation(id);
        Ok(())
    }

    pub(crate) fn report_vcs_history_changes(&mut self) {
        let (views, documents, annotations, details) = self.ide.vcs_take_history_changes();
        if views.is_empty() && documents.is_empty() && annotations.is_empty() && !details {
            return;
        }
        self.emit(Event::VcsHistoryChanged {
            views: views.iter().map(u64::to_string).collect(),
            documents: documents.iter().map(|d| d.as_u64().to_string()).collect(),
            annotations: annotations.iter().map(u64::to_string).collect(),
            details,
        });
    }
}
