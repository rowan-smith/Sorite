//! Diffs (Phase 3 task 007): comparisons for the diff view, change marks
//! for editors, and provider change actions (Git: stage, unstage).
//!
//! The core computes every diff; the page only draws hunks it is given.
//! Each side names what it is (the editor buffer, the file on disk, or a
//! provider revision), so unsaved text is never mistaken for saved or
//! staged content. Actions come from the provider: a provider that offers
//! none (the synthetic test provider) shows no staging UI.

use ide_core::vcs::diff::{
    ComparisonState, ComparisonView, DiffSide, DocumentChanges, SideView, VcsFileOffer,
};
use ide_vcs::diff::{Content, Hunk, Selection};
use ide_vcs::{ChangeAction, Comparison, Side};
use serde::{Deserialize, Serialize};

use crate::documents::parse_u64;
use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Lines one selection may name.
const MAX_SELECTED_LINES: usize = 200_000;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum WireDiffSide {
    /// The editor's text (may hold unsaved changes).
    Buffer,
    /// The file on disk.
    Disk,
    /// A provider revision id (`:index`, `HEAD`).
    Revision { revision: String },
    /// A local history copy, by its history id.
    LocalCopy { id: String },
}

impl WireDiffSide {
    fn to_core(&self) -> Result<DiffSide, BridgeError> {
        Ok(match self {
            WireDiffSide::Buffer => DiffSide::Buffer,
            WireDiffSide::Disk => DiffSide::Disk,
            WireDiffSide::Revision { revision } => {
                if revision.is_empty() || revision.len() > 256 {
                    return Err(BridgeError::invalid("revision"));
                }
                DiffSide::Revision(revision.clone())
            }
            WireDiffSide::LocalCopy { id } => {
                if id.is_empty() || id.len() > 256 {
                    return Err(BridgeError::invalid("id"));
                }
                DiffSide::LocalCopy(id.clone())
            }
        })
    }

    fn of(side: &DiffSide) -> Self {
        match side {
            DiffSide::Buffer => WireDiffSide::Buffer,
            DiffSide::Disk => WireDiffSide::Disk,
            DiffSide::Revision(r) => WireDiffSide::Revision {
                revision: r.clone(),
            },
            DiffSide::LocalCopy(id) => WireDiffSide::LocalCopy { id: id.clone() },
            // Refactoring previews (P4-013) are native only; this host
            // never opens such a comparison. Shown as the editor's side.
            DiffSide::Proposed(_) | DiffSide::Clipboard(_) => WireDiffSide::Buffer,
        }
    }

    fn of_provider(side: &Side) -> Self {
        match side {
            Side::Working => WireDiffSide::Disk,
            Side::Revision(r) => WireDiffSide::Revision {
                revision: r.clone(),
            },
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireComparisonPreset {
    pub id: String,
    pub label: String,
    pub left: WireDiffSide,
    pub right: WireDiffSide,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireChangeAction {
    pub id: String,
    pub label: String,
    pub left: WireDiffSide,
    pub right: WireDiffSide,
    /// Single hunks and lines can be applied, not only the whole file.
    pub partial: bool,
}

fn action(a: &ChangeAction) -> WireChangeAction {
    WireChangeAction {
        id: a.id.clone(),
        label: a.label.clone(),
        left: WireDiffSide::of_provider(&a.left),
        right: WireDiffSide::of_provider(&a.right),
        partial: a.partial,
    }
}

fn preset(c: &Comparison) -> WireComparisonPreset {
    WireComparisonPreset {
        id: c.id.clone(),
        label: c.label.clone(),
        left: WireDiffSide::of_provider(&c.left),
        right: WireDiffSide::of_provider(&c.right),
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireFileOffer {
    pub provider: String,
    pub comparisons: Vec<WireComparisonPreset>,
    pub actions: Vec<WireChangeAction>,
    /// The path before a rename.
    pub old_path: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireHunk {
    pub old_start: u32,
    pub old_len: u32,
    pub new_start: u32,
    pub new_len: u32,
}

fn hunk(h: &Hunk) -> WireHunk {
    let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    WireHunk {
        old_start: n(h.old_start),
        old_len: n(h.old_len),
        new_start: n(h.new_start),
        new_len: n(h.new_len),
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireSideView {
    pub side: WireDiffSide,
    pub label: String,
    /// `text`, `binary`, `missing` or `tooLarge`.
    pub kind: String,
    pub text: Option<String>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub size: Option<u64>,
}

fn side_view(s: &SideView) -> WireSideView {
    let (kind, text, size) = match &s.content {
        Content::Text(t) => ("text", Some(t.clone()), Some(t.len() as u64)),
        Content::Binary { size } => ("binary", None, Some(*size)),
        Content::Missing => ("missing", None, None),
        Content::TooLarge { size } => ("tooLarge", None, Some(*size)),
    };
    WireSideView {
        side: WireDiffSide::of(&s.side),
        label: s.label.clone(),
        kind: kind.into(),
        text,
        size,
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireComparison {
    Loading,
    Failed { message: String },
    Ready(Box<WireReadyComparison>),
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireReadyComparison {
    pub id: String,
    pub path: String,
    pub old_path: Option<String>,
    pub provider: String,
    pub left: WireSideView,
    pub right: WireSideView,
    /// None when a side is not text.
    pub hunks: Option<Vec<WireHunk>>,
    /// False when bounds made the diff coarse (one hunk).
    pub exact: bool,
    pub line_endings_differ: bool,
    pub actions: Vec<WireChangeAction>,
    /// The editor holds unsaved changes to this file.
    pub unsaved: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireDocumentChanges {
    /// The buffer revision the hunks are for.
    pub revision: String,
    pub hunks: Vec<WireHunk>,
    pub exact: bool,
    pub base_label: String,
    /// The base's lines of each hunk (at most 200 each).
    pub base_lines: Vec<Vec<String>>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireSelection {
    /// Zero-based lines of the left side.
    pub old_lines: Vec<u32>,
    /// Zero-based lines of the right side.
    pub new_lines: Vec<u32>,
}

fn comparison_id(id: &str) -> Result<u64, BridgeError> {
    parse_u64(id, "comparison")
}

impl Owner {
    fn wire_comparison(&self, view: &ComparisonView) -> WireComparison {
        let d = view.diff.as_ref();
        WireComparison::Ready(Box::new(WireReadyComparison {
            id: view.id.to_string(),
            path: self.wire_path(&view.path),
            old_path: view
                .old_path
                .as_deref()
                .filter(|p| self.ide.owner_root(p).is_some())
                .map(|p| self.wire_path(p)),
            provider: view.provider.clone(),
            left: side_view(&view.left),
            right: side_view(&view.right),
            hunks: d.map(|d| d.hunks.iter().map(hunk).collect()),
            exact: d.is_none_or(|d| d.exact),
            line_endings_differ: d.is_some_and(|d| d.line_endings_differ),
            actions: view.actions.iter().map(action).collect(),
            unsaved: view.unsaved,
        }))
    }

    /// What can be compared and done for a file (None outside every
    /// repository that offers content; activates version control).
    pub fn vcs_file_offer(&mut self, relative: &str) -> Result<Option<WireFileOffer>, BridgeError> {
        let path = self.workspace_path(relative)?;
        Ok(self
            .ide
            .vcs_file_offer(&path)
            .map(|o: VcsFileOffer| WireFileOffer {
                provider: o.provider,
                comparisons: o.comparisons.iter().map(preset).collect(),
                actions: o.actions.iter().map(action).collect(),
                old_path: o
                    .old_path
                    .as_deref()
                    .filter(|p| self.ide.owner_root(p).is_some())
                    .map(|p| self.wire_path(p)),
            }))
    }

    /// Start a comparison; `vcsDiffChanged` names it once read.
    pub fn vcs_compare(
        &mut self,
        relative: &str,
        left: &WireDiffSide,
        right: &WireDiffSide,
    ) -> Result<String, BridgeError> {
        let path = self.workspace_path(relative)?;
        let id = self
            .ide
            .vcs_compare(&path, left.to_core()?, right.to_core()?)
            .map_err(BridgeError::Refused)?;
        Ok(id.to_string())
    }

    pub fn vcs_comparison(&mut self, id: &str) -> Result<WireComparison, BridgeError> {
        let id = comparison_id(id)?;
        match self.ide.vcs_comparison(id) {
            None => Err(BridgeError::NotFound("comparison".into())),
            Some(ComparisonState::Loading) => Ok(WireComparison::Loading),
            Some(ComparisonState::Failed(message)) => Ok(WireComparison::Failed {
                message: message.clone(),
            }),
            Some(ComparisonState::Ready(view)) => {
                let view = view.clone();
                Ok(self.wire_comparison(&view))
            }
        }
    }

    pub fn vcs_close_comparison(&mut self, id: &str) -> Result<(), BridgeError> {
        self.ide.vcs_close_comparison(comparison_id(id)?);
        Ok(())
    }

    /// Run a provider action on a file, or on lines chosen in a
    /// comparison. The outcome arrives as a notice; status, marks and
    /// comparisons are read again.
    pub fn vcs_apply_change(
        &mut self,
        relative: &str,
        action: &str,
        comparison: Option<&str>,
        selection: Option<&WireSelection>,
    ) -> Result<(), BridgeError> {
        if action.is_empty() || action.len() > 128 {
            return Err(BridgeError::invalid("action"));
        }
        let path = self.workspace_path(relative)?;
        let comparison = comparison.map(comparison_id).transpose()?;
        let selection = match selection {
            None => None,
            Some(s) => {
                if s.old_lines.len() + s.new_lines.len() > MAX_SELECTED_LINES {
                    return Err(BridgeError::invalid("selection size"));
                }
                Some(Selection {
                    old_lines: s.old_lines.iter().map(|&l| l as usize).collect(),
                    new_lines: s.new_lines.iter().map(|&l| l as usize).collect(),
                })
            }
        };
        self.ide
            .vcs_apply_change(&path, action, comparison, selection)
            .map_err(BridgeError::Refused)
    }

    /// A document's change marks; asking keeps them up to date until it
    /// closes.
    pub fn vcs_document_changes(
        &mut self,
        doc: &str,
    ) -> Result<Option<WireDocumentChanges>, BridgeError> {
        let id = self.document_id(doc)?;
        Ok(self
            .ide
            .vcs_document_changes(id)
            .map(|c: DocumentChanges| WireDocumentChanges {
                revision: c.revision.to_string(),
                hunks: c.hunks.iter().map(hunk).collect(),
                exact: c.exact,
                base_label: c.base_label,
                base_lines: c.base_lines,
            }))
    }

    pub(crate) fn report_vcs_diff_changes(&mut self) {
        let (comparisons, documents) = self.ide.vcs_take_diff_changes();
        if comparisons.is_empty() && documents.is_empty() {
            return;
        }
        self.emit(Event::VcsDiffChanged {
            comparisons: comparisons.iter().map(u64::to_string).collect(),
            documents: documents.iter().map(|d| d.as_u64().to_string()).collect(),
        });
    }
}
