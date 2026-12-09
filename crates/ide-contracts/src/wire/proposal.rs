//! The plain-data proposal (ADR 0058): text edits and file operations that
//! a caller proposes and a person reviews before anything is applied.
//!
//! A proposal that mixes text edits and file operations is **not atomic**;
//! ordering, partial failure, rollback and journalling belong to the engine
//! that applies it (ADR 0058). This module only describes and validates.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{CallerRecord, ContractError, DocumentId, RelPath, RootId};

/// Most changes in one proposal.
pub const MAX_CHANGES: usize = 10_000;
/// Most text edits in one change.
pub const MAX_EDITS: usize = 100_000;
const MAX_TITLE: usize = 512;

/// A root id and a relative path; never an absolute path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WorkspacePath {
    pub root: RootId,
    pub path: RelPath,
}

/// A zero-based line and a UTF-16 column, as the editor and LSP use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

/// Replace `start..end` with `text`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextEdit {
    pub start: Position,
    pub end: Position,
    pub text: String,
}

/// What a file looked like when the change was computed: its length and a
/// content hash chosen by the host that read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileVersion {
    pub len: u64,
    pub hash: u64,
}

/// What must still hold when the change is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Expect {
    /// An open document at this revision.
    Revision { revision: u64 },
    /// A file on disk at this version.
    File { version: FileVersion },
    /// Nothing exists there yet.
    Absent,
}

/// The text a change edits.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TextTarget {
    Document { doc: DocumentId },
    File { path: WorkspacePath },
}

/// One change. Text edits within a change must not overlap.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Change {
    Text {
        target: TextTarget,
        expect: Expect,
        edits: Vec<TextEdit>,
    },
    Create {
        path: WorkspacePath,
        content: Option<String>,
    },
    CreateFolder {
        path: WorkspacePath,
    },
    Move {
        from: WorkspacePath,
        to: WorkspacePath,
        expect: FileVersion,
    },
    Copy {
        from: WorkspacePath,
        to: WorkspacePath,
        expect: FileVersion,
    },
    Delete {
        path: WorkspacePath,
        expect: FileVersion,
    },
}

/// A reviewed unit of change from any caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub title: String,
    /// Who proposed it, for the review. Grants nothing.
    pub source: CallerRecord,
    pub explanation: String,
    pub evidence: Vec<String>,
    pub changes: Vec<Change>,
}

impl Proposal {
    /// Structural checks that need no workspace: bounds, non-overlapping
    /// edits, one text change per target, and no path written twice. The
    /// engine still checks revisions, file versions and permissions.
    pub fn validate(&self) -> Result<(), ContractError> {
        let invalid = |reason: &str| Err(ContractError::invalid("proposal", reason));
        if self.title.trim().is_empty() || self.title.len() > MAX_TITLE {
            return invalid("the title must be 1 to 512 bytes");
        }
        if self.changes.is_empty() {
            return invalid("it has no changes");
        }
        if self.changes.len() > MAX_CHANGES {
            return Err(ContractError::limit("changes in one proposal"));
        }
        let mut targets = BTreeSet::new();
        let mut written = BTreeSet::new();
        for change in &self.changes {
            match change {
                Change::Text { target, edits, .. } => {
                    if !targets.insert(target) {
                        return invalid("two text changes edit the same target");
                    }
                    if edits.len() > MAX_EDITS {
                        return Err(ContractError::limit("edits in one change"));
                    }
                    check_edits(edits)?;
                }
                Change::Create { path, .. }
                | Change::CreateFolder { path }
                | Change::Delete { path, .. } => {
                    if !written.insert(path) {
                        return invalid("two operations write the same path");
                    }
                }
                Change::Move { from, to, .. } => {
                    if from == to || !written.insert(from) || !written.insert(to) {
                        return invalid("two operations write the same path");
                    }
                }
                Change::Copy { from, to, .. } => {
                    if from == to || !written.insert(to) {
                        return invalid("two operations write the same path");
                    }
                }
            }
        }
        Ok(())
    }
}

/// Every edit has `start <= end`, and no two edits overlap. Insertions at
/// the boundary of another edit are allowed.
fn check_edits(edits: &[TextEdit]) -> Result<(), ContractError> {
    let mut ranges: Vec<(Position, Position)> = Vec::with_capacity(edits.len());
    for e in edits {
        if e.start > e.end {
            return Err(ContractError::invalid("text edit", "starts after it ends"));
        }
        ranges.push((e.start, e.end));
    }
    ranges.sort_unstable();
    let mut furthest: Option<Position> = None;
    for (start, end) in ranges {
        if furthest.is_some_and(|f| f > start) {
            return Err(ContractError::invalid("text edit", "edits overlap"));
        }
        furthest = Some(furthest.map_or(end, |f| f.max(end)));
    }
    Ok(())
}
