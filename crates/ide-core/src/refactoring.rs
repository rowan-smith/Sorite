//! Refactoring sessions over the shared transaction engine (P4-013,
//! ADR 0105).
//!
//! A refactoring is an [`EditProposal`] whose [`ChangeKind`] is
//! [`ChangeKind::Semantic`] (a language server's rename or code action) or
//! [`ChangeKind::Textual`] (matched by text). It uses the same preflight,
//! preview, commit and undo as every other proposal (`transaction.rs`,
//! `proposals.rs`), plus:
//!
//! - **Gathering.** Edits from several providers merge into one proposal
//!   ([`merge_proposals`]); overlapping or conflicting edits are refused by
//!   the preflight, never silently dropped. Semantic and textual changes
//!   never merge: a textual fallback stays a separate operation type.
//! - **Context.** A semantic refactoring is refused, when it is requested
//!   and again when it is committed, while a project it touches has an
//!   explicitly selected configuration, target or interpreter its
//!   language server does not apply ([`Ide::semantic_context`]): its edits
//!   would follow the server's default instead of the person's choice.
//! - **Approval.** Edits into files a version control rule ignores, into
//!   indexing exclusions (such as `node_modules`) or into generated files,
//!   and deletions, need the person's explicit approval
//!   ([`Approval`]); the host refuses to commit without it. Files outside
//!   the open folders and read-only dependency sources are refused
//!   outright.
//! - **Summary.** Files, edits, new files, file operations and the
//!   symbols renamed, for the preview ([`Ide::summarise_proposal`]).
//!
//! Writing to disk is [`Ide::save_transaction`] (`transaction_save.rs`):
//! journalled, one atomic replace per file, rolled back on failure or
//! cancellation, and completed or reverted by one action after a crash.

use std::path::{Path, PathBuf};

use crate::Ide;
use crate::documents::DocumentId;
use crate::proposals::Review;
use crate::resources::{ResourceOp, ResourcePreview, ResourceTxnId};
use crate::transaction::{
    Accepted, ChangeKind, ChangeTarget, Conflict, EditProposal, FilePreview, TransactionId,
};

/// Symbols a summary lists.
const MAX_SUMMARY_SYMBOLS: usize = 20;
/// Longest replaced text a summary calls a symbol.
const MAX_SYMBOL_CHARS: usize = 80;

/// Something a refactoring does that needs the person's explicit approval
/// before it is committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approval {
    /// An edit into a protected file: ignored by version control, inside
    /// an indexing exclusion, or generated from another file.
    Protected { path: PathBuf, why: String },
    /// The change deletes this many files or folders.
    Deletes(usize),
}

impl Approval {
    /// A sentence for the confirmation.
    pub fn text(&self) -> String {
        match self {
            Approval::Protected { path, why } => format!("{} is {why}", path.display()),
            Approval::Deletes(1) => "it deletes a file or folder".into(),
            Approval::Deletes(n) => format!("it deletes {n} files or folders"),
        }
    }
}

/// What a refactoring changes, for its preview.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RefactoringSummary {
    pub kind: ChangeKind,
    /// Files with at least one accepted edit (new files included).
    pub files: usize,
    pub edits: usize,
    pub new_files: usize,
    /// The file operations, described, in commit order.
    pub operations: Vec<String>,
    /// Renamed or replaced symbols, `old to new`, distinct, bounded.
    pub symbols: Vec<String>,
    /// What needs explicit approval.
    pub approvals: Vec<Approval>,
}

/// Merge the proposals of several providers into one refactoring: the
/// edits of a file come together in one change (the preflight then
/// refuses overlaps), file operations are kept in order, evidence is
/// concatenated. Refused when the kinds differ (a textual fallback never
/// joins a semantic change) or when the same file is named both as an
/// open document and by path.
pub fn merge_proposals(title: &str, parts: Vec<EditProposal>) -> Result<EditProposal, String> {
    let mut parts = parts.into_iter();
    let mut merged = parts.next().ok_or("nothing to merge")?;
    merged.title = title.to_owned();
    for part in parts {
        if part.kind != merged.kind {
            return Err(format!(
                "a {} cannot be merged with a {}",
                part.kind.label().to_lowercase(),
                merged.kind.label().to_lowercase()
            ));
        }
        if part.source != merged.source {
            merged
                .evidence
                .push(format!("Also proposed by {:?}", part.source));
        }
        if !part.explanation.is_empty() && part.explanation != merged.explanation {
            merged.evidence.push(part.explanation);
        }
        merged.evidence.extend(part.evidence);
        for change in part.changes {
            match merged
                .changes
                .iter_mut()
                .find(|c| c.target == change.target)
            {
                Some(existing) => existing.edits.extend(change.edits),
                None => merged.changes.push(change),
            }
        }
        merged.resources.extend(part.resources);
    }
    Ok(merged)
}

impl Ide {
    /// The projects of `path` whose explicit selections its language
    /// server does not apply, as notes.
    pub fn unapplied_contexts(&self, path: &Path) -> Vec<String> {
        let model = self.project_model.model();
        model
            .membership(path)
            .into_iter()
            .filter_map(|m| {
                let project = &model.projects[m.project];
                self.semantic_context(project.id()).note(&project.name())
            })
            .collect()
    }

    /// Refuse a semantic operation on `doc` (asked for by the person)
    /// while one of its projects has a selection its server ignores.
    pub(crate) fn refuse_unapplied_context(
        &self,
        doc: DocumentId,
        what: &str,
    ) -> Result<(), String> {
        let Some(path) = self.documents.get(&doc).map(|d| d.path.clone()) else {
            return Ok(());
        };
        match self.unapplied_contexts(&path).into_iter().next() {
            None => Ok(()),
            Some(note) => Err(format!(
                "Cannot {what}: {note}. A change computed for another configuration could break this one; clear the selection to use the server's default"
            )),
        }
    }

    /// The path a change target names, if known.
    pub(crate) fn target_path(&self, target: &ChangeTarget) -> Option<PathBuf> {
        match target {
            ChangeTarget::Document { id, .. } => self.documents.get(id).map(|d| d.path.clone()),
            ChangeTarget::File { path, .. } | ChangeTarget::NewFile { path } => Some(path.clone()),
        }
    }

    /// A semantic refactoring touching a project whose selection is not
    /// applied is refused (one conflict per project note).
    pub(crate) fn context_conflicts(&self, proposal: &EditProposal) -> Vec<Conflict> {
        if proposal.kind != ChangeKind::Semantic {
            return Vec::new();
        }
        let mut notes: Vec<String> = Vec::new();
        for change in &proposal.changes {
            if let Some(path) = self.target_path(&change.target) {
                for note in self.unapplied_contexts(&path) {
                    if !notes.contains(&note) {
                        notes.push(note);
                    }
                }
            }
        }
        notes.into_iter().map(Conflict::Context).collect()
    }

    /// What in the accepted part of a refactoring needs explicit approval
    /// (nothing for other changes).
    pub fn required_approvals(
        &self,
        proposal: &EditProposal,
        accepted: Accepted<'_>,
    ) -> Vec<Approval> {
        if !proposal.kind.is_refactoring() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (index, change) in proposal.changes.iter().enumerate() {
            let chosen = (0..change.edits.len()).any(|e| accepted(index, e))
                || matches!(change.target, ChangeTarget::NewFile { .. });
            if !chosen {
                continue;
            }
            let Some(path) = self.target_path(&change.target) else {
                continue;
            };
            if let Some(why) = self.protection(&path) {
                let approval = Approval::Protected { path, why };
                if !out.contains(&approval) {
                    out.push(approval);
                }
            }
        }
        for op in &proposal.resources {
            let paths: Vec<&Path> = match op {
                ResourceOp::CreateFile { path }
                | ResourceOp::CreateFolder { path }
                | ResourceOp::Write { path, .. } => {
                    vec![path]
                }
                ResourceOp::Move { from, to } | ResourceOp::Copy { from, to } => vec![from, to],
                ResourceOp::Delete { .. } => Vec::new(),
            };
            for path in paths {
                if let Some(why) = self.protection(path) {
                    let approval = Approval::Protected {
                        path: path.to_path_buf(),
                        why,
                    };
                    if !out.contains(&approval) {
                        out.push(approval);
                    }
                }
            }
        }
        let deletes = proposal
            .resources
            .iter()
            .filter(|op| matches!(op, ResourceOp::Delete { .. }))
            .count();
        if deletes > 0 {
            out.push(Approval::Deletes(deletes));
        }
        out
    }

    /// Why `path` is protected, if it is.
    fn protection(&self, path: &Path) -> Option<String> {
        let exclusions = self.exclusions();
        let status = exclusions.status(path, false);
        if status.excluded {
            return Some("inside a folder excluded from indexing (such as node_modules)".into());
        }
        if status.ignored() {
            return Some("ignored by version control".into());
        }
        if matches!(
            self.source_origin(path),
            crate::semantics::SourceOrigin::Generated
        ) {
            return Some(
                "generated from another file (edits are lost when it is regenerated)".into(),
            );
        }
        None
    }

    /// The preview summary of a refactoring's accepted edits.
    pub fn summarise_proposal(
        &self,
        proposal: &EditProposal,
        accepted: Accepted<'_>,
    ) -> RefactoringSummary {
        let mut summary = RefactoringSummary {
            kind: proposal.kind,
            ..Default::default()
        };
        for (index, change) in proposal.changes.iter().enumerate() {
            let edits = (0..change.edits.len())
                .filter(|e| accepted(index, *e))
                .count();
            let is_new = matches!(change.target, ChangeTarget::NewFile { .. });
            if edits == 0 && !is_new {
                continue;
            }
            summary.files += 1;
            summary.edits += edits;
            summary.new_files += usize::from(is_new);
        }
        summary.operations = crate::proposals::commit_order(&proposal.resources)
            .iter()
            .map(ResourceOp::describe)
            .collect();
        for (old, new) in self.replaced_texts(proposal, accepted) {
            let old = old.trim();
            let new = new.trim();
            let plain = |s: &str| {
                !s.is_empty() && s.chars().count() <= MAX_SYMBOL_CHARS && !s.contains('\n')
            };
            if old != new && plain(old) && plain(new) {
                let entry = format!("{old} to {new}");
                if !summary.symbols.contains(&entry) {
                    summary.symbols.push(entry);
                }
            }
            if summary.symbols.len() >= MAX_SUMMARY_SYMBOLS {
                break;
            }
        }
        summary.approvals = self.required_approvals(proposal, accepted);
        summary
    }

    /// Commit a refactoring the person reviewed and approved: every check
    /// of [`Ide::commit_proposal`], and `approvals` must cover
    /// [`Ide::required_approvals`].
    pub fn commit_refactoring(
        &mut self,
        proposal: &EditProposal,
        accepted: Accepted<'_>,
        files: &[FilePreview],
        resources: &[ResourcePreview],
        approvals: &[Approval],
    ) -> Result<(TransactionId, Option<ResourceTxnId>), Vec<Conflict>> {
        self.commit_proposal_approved(
            &crate::access::user(),
            proposal,
            accepted,
            Review::Reviewed { files, resources },
            approvals,
        )
    }

    /// The refactoring checks of a commit: the context, then approvals.
    pub(crate) fn refactoring_conflicts(
        &self,
        proposal: &EditProposal,
        accepted: Accepted<'_>,
        approvals: &[Approval],
    ) -> Vec<Conflict> {
        if !proposal.kind.is_refactoring() {
            return Vec::new();
        }
        let mut conflicts = self.context_conflicts(proposal);
        conflicts.extend(
            self.required_approvals(proposal, accepted)
                .into_iter()
                .filter(|a| !approvals.contains(a))
                .map(|a| Conflict::NeedsApproval(format!("{}: {}", proposal.title, a.text()))),
        );
        conflicts
    }
}

/// A refactoring being previewed (P4-013): the proposal, what each file
/// would look like, its file operations, which edits are included, and the
/// summary. One at a time; a new one replaces it. Frontends draw it as
/// the Refactoring Preview tool window.
#[derive(Debug, Clone)]
pub struct RefactoringSession {
    pub proposal: EditProposal,
    pub files: Vec<FilePreview>,
    pub resources: Vec<ResourcePreview>,
    /// `included[change][edit]`, indexed like the proposal.
    included: Vec<Vec<bool>>,
    pub summary: RefactoringSummary,
}

impl RefactoringSession {
    pub fn is_included(&self, change: usize, edit: usize) -> bool {
        self.included
            .get(change)
            .and_then(|c| c.get(edit))
            .copied()
            .unwrap_or(false)
    }

    /// Whether every edit of a change is included.
    pub fn file_included(&self, change: usize) -> bool {
        self.included
            .get(change)
            .is_some_and(|c| c.iter().all(|i| *i))
    }

    /// Whether the person should confirm beyond the preview: approvals,
    /// or a textual change across several files.
    pub fn needs_confirmation(&self) -> bool {
        !self.summary.approvals.is_empty()
            || (self.summary.kind.is_unresolved() && self.summary.files > 1)
    }
}

impl Ide {
    /// Preview a refactoring: checked like any proposal (a refused one
    /// opens nothing). Replaces the refactoring being previewed.
    pub fn open_refactoring(&mut self, proposal: EditProposal) -> Result<(), Vec<Conflict>> {
        let files = self.preview_proposal(&proposal)?;
        let resources = self.preview_proposal_resources(&proposal)?;
        let included = proposal
            .changes
            .iter()
            .map(|c| vec![true; c.edits.len().max(1)])
            .collect();
        let summary = self.summarise_proposal(&proposal, &|_, _| true);
        self.journal.preview = Some(Box::new(RefactoringSession {
            proposal,
            files,
            resources,
            included,
            summary,
        }));
        self.mark(crate::invalidations::Invalidation::History);
        Ok(())
    }

    /// The refactoring being previewed.
    pub fn refactoring(&self) -> Option<&RefactoringSession> {
        self.journal.preview.as_deref()
    }

    /// Include or leave out one edit (`Some(edit)`) or a whole file.
    pub fn set_refactoring_included(&mut self, change: usize, edit: Option<usize>, on: bool) {
        let Some(session) = self.journal.preview.as_deref_mut() else {
            return;
        };
        let Some(edits) = session.included.get_mut(change) else {
            return;
        };
        match edit {
            Some(e) => {
                if let Some(slot) = edits.get_mut(e) {
                    *slot = on;
                }
            }
            None => edits.iter_mut().for_each(|i| *i = on),
        }
        let session = self.journal.preview.take().expect("checked above");
        let summary = self.summarise_proposal(&session.proposal, &|c, e| session.is_included(c, e));
        self.journal.preview = Some(Box::new(RefactoringSession {
            summary,
            ..*session
        }));
        self.mark(crate::invalidations::Invalidation::History);
    }

    /// Apply the previewed refactoring's included edits with the person's
    /// approvals (see [`Ide::commit_refactoring`]). Closes the preview when
    /// it commits; on conflict it stays open and nothing changes.
    pub fn apply_refactoring(
        &mut self,
        approvals: &[Approval],
    ) -> Result<(TransactionId, Option<ResourceTxnId>), Vec<Conflict>> {
        let session = self
            .journal
            .preview
            .take()
            .ok_or_else(|| vec![Conflict::Stale("no refactoring is being previewed".into())])?;
        let accepted = |c: usize, e: usize| session.is_included(c, e);
        let result = self.commit_refactoring(
            &session.proposal,
            &accepted,
            &session.files,
            &session.resources,
            approvals,
        );
        if result.is_err() {
            self.journal.preview = Some(session);
        }
        self.mark(crate::invalidations::Invalidation::History);
        result
    }

    /// Stop previewing (cancel): nothing changes.
    pub fn close_refactoring(&mut self) {
        if self.journal.preview.take().is_some() {
            self.mark(crate::invalidations::Invalidation::History);
        }
    }
}
