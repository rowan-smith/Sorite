//! The merge editor (Phase 3 task 010): the labelled sides of a
//! conflicted file, the conflict blocks of its open result, taking a side
//! for a block, and marking the file resolved. The result is the file's
//! ordinary editor; this module only describes the conflict around it.

use ide_core::vcs::merge::{MergeSide, MergeState, MergeView};
use ide_vcs::merge::Take;
use serde::Serialize;

use crate::documents::parse_u64;
use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};
use crate::vcs::{WireLabel, repo_id};

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireMergeSide {
    /// `base`, `ours` or `theirs`.
    pub role: String,
    pub label: String,
    pub detail: Option<String>,
    pub text: Option<String>,
    pub note: Option<String>,
}

/// 0-based line ranges of each side (end exclusive).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireSideRanges {
    pub base: [u32; 2],
    pub ours: [u32; 2],
    pub theirs: [u32; 2],
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireMergeBlock {
    /// 0-based lines of the block, `<<<<<<<` to `>>>>>>>` (end exclusive).
    pub lines: [u32; 2],
    pub ours_label: String,
    pub theirs_label: String,
    pub has_base: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireReadyMerge {
    pub path: String,
    pub repository: String,
    pub operation: WireLabel,
    pub kind: WireLabel,
    pub sides: Vec<WireMergeSide>,
    pub textual: bool,
    pub regions: Vec<WireSideRanges>,
    pub can_merge_automatically: bool,
    /// The open document holding the result.
    pub doc: Option<String>,
    /// Its revision the blocks were read from.
    pub revision: String,
    pub blocks: Vec<WireMergeBlock>,
    /// 0-based lines still looking like conflict markers.
    pub unresolved: Vec<u32>,
    pub resolving: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum WireMerge {
    Off,
    Loading,
    Failed { message: String },
    Ready(Box<WireReadyMerge>),
}

fn range(r: &std::ops::Range<usize>) -> [u32; 2] {
    let c = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    [c(r.start), c(r.end)]
}

fn side(s: &MergeSide) -> WireMergeSide {
    WireMergeSide {
        role: s.role.id().into(),
        label: s.label.clone(),
        detail: s.detail.clone(),
        text: s.text.clone(),
        note: s.note.clone(),
    }
}

fn parse_take(take: &str) -> Result<Take, BridgeError> {
    Ok(match take {
        "ours" => Take::Ours,
        "theirs" => Take::Theirs,
        "both" => Take::Both,
        "base" => Take::Base,
        other => {
            return Err(BridgeError::invalid(format!(
                "`{other}` is not ours, theirs, both or base"
            )));
        }
    })
}

impl Owner {
    pub fn vcs_open_merge(&mut self, path: &str) -> Result<(), BridgeError> {
        let path = self.workspace_path(path)?;
        self.ide.vcs_open_merge(&path).map_err(BridgeError::Refused)
    }

    pub fn vcs_merge(&mut self, path: &str) -> Result<WireMerge, BridgeError> {
        let path = self.workspace_path(path)?;
        Ok(match self.ide.vcs_merge(&path) {
            None => WireMerge::Off,
            Some(MergeState::Loading) => WireMerge::Loading,
            Some(MergeState::Failed(message)) => WireMerge::Failed { message },
            Some(MergeState::Ready(v)) => {
                let v: MergeView = *v;
                WireMerge::Ready(Box::new(WireReadyMerge {
                    path: self.wire_path(&v.path),
                    repository: repo_id(&v.provider, &v.repo_root),
                    operation: WireLabel {
                        id: v.operation.id.clone(),
                        label: v.operation.label.clone(),
                    },
                    kind: WireLabel {
                        id: v.kind.id.clone(),
                        label: v.kind.label.clone(),
                    },
                    sides: v.sides.iter().map(side).collect(),
                    textual: v.textual,
                    regions: v
                        .regions
                        .iter()
                        .map(|r| WireSideRanges {
                            base: range(&r.base),
                            ours: range(&r.ours),
                            theirs: range(&r.theirs),
                        })
                        .collect(),
                    can_merge_automatically: v.automatic.is_some(),
                    doc: v.doc.map(|d| d.as_u64().to_string()),
                    revision: v.revision.to_string(),
                    blocks: v
                        .blocks
                        .iter()
                        .map(|b| WireMergeBlock {
                            lines: range(&b.lines),
                            ours_label: b.ours_label.clone(),
                            theirs_label: b.theirs_label.clone(),
                            has_base: b.has_base,
                        })
                        .collect(),
                    unresolved: v
                        .unresolved
                        .iter()
                        .map(|l| u32::try_from(*l).unwrap_or(u32::MAX))
                        .collect(),
                    resolving: v.resolving,
                }))
            }
        })
    }

    pub fn vcs_merge_take(
        &mut self,
        path: &str,
        block: u32,
        take: &str,
        revision: &str,
    ) -> Result<(), BridgeError> {
        let path = self.workspace_path(path)?;
        let take = parse_take(take)?;
        let revision = parse_u64(revision, "revision")?;
        self.ide
            .vcs_merge_take(&path, block as usize, take, revision)
            .map_err(BridgeError::Refused)
    }

    pub fn vcs_merge_reset(&mut self, path: &str) -> Result<(), BridgeError> {
        let path = self.workspace_path(path)?;
        self.ide
            .vcs_merge_reset(&path)
            .map_err(BridgeError::Refused)
    }

    pub fn vcs_merge_resolve(&mut self, path: &str) -> Result<(), BridgeError> {
        let path = self.workspace_path(path)?;
        self.ide
            .vcs_merge_resolve(&path)
            .map_err(BridgeError::Refused)
    }

    pub fn vcs_close_merge(&mut self, path: &str) -> Result<(), BridgeError> {
        let path = self.workspace_path(path)?;
        self.ide.vcs_close_merge(&path);
        Ok(())
    }

    pub(crate) fn report_vcs_merge_changes(&mut self) {
        let paths = self.ide.vcs_take_merge_changes();
        if paths.is_empty() {
            return;
        }
        let paths = paths.iter().map(|p| self.wire_path(p)).collect();
        self.emit(Event::VcsMergeChanged { paths });
    }
}
