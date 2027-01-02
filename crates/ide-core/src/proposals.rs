//! One proposal lifecycle (PF-008, ADR 0058 with the owner's
//! clarifications).
//!
//! Every non-typing writer already builds the core's
//! [`EditProposal`](crate::transaction::EditProposal): language-server
//! edits and renames, AI edits, local-history restore, version-control
//! ignore rules, replace-all and templates. They all commit through one
//! function, [`Ide::commit_proposal`]. This module adds what other callers
//! need:
//!
//! - **Submission as data.** An agent or extension hands in a plain-data
//!   [`Proposal`] (`ide-contracts`). It is converted here, checked
//!   against the workspace (paths inside a root, base revisions and file
//!   versions, the access check for the caller) and held for review. It
//!   holds no reference into the core.
//! - **Review by the person.** Only the person approves, never the
//!   proposer: [`Ide::approve_proposal`] refuses any approver other than
//!   [`Caller::User`] with no delegates. Pending proposals are bounded per
//!   caller and in total, and expire explicitly.
//! - **Mixed proposals are not atomic.** Text edits change editor buffers
//!   as one transaction (one undo step per document, never saved
//!   automatically). File operations then run in the order of ADR 0058:
//!   create folders and files, then moves and copies, then deletions. A
//!   journal entry in the recovery store is written and flushed before the
//!   first operation and marked after each. On the first failure the
//!   commit stops and what was done is rolled back, newest first, where
//!   that is safe; every operation is reported as applied, not applied,
//!   rolled back, or not rolled back with the reason. A change interrupted
//!   by a crash is shown at the next start; nothing is replayed or rolled
//!   back without the person.
//!
//! Closed files edited by a proposal are opened as unsaved buffers, as
//! before; a commit never writes a file's text to disk, so there is no
//! "replace a closed file" step.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ide_contracts::wire::{
    self, CallerRecord, Change, ContractError, Expect, FileVersion, TextTarget, WorkspacePath,
};
use ide_text::{Revision, Utf16Position};
use serde::{Deserialize, Serialize};

use crate::Ide;
use crate::access::{AccessClass, AuditOutcome, CallContext, Caller, Request};
use crate::applied_changes::AppliedChange;
use crate::resources::{Done, ResourceOp, ResourcePreview, ResourceTxnId};
use crate::transaction::{
    ChangeRange, ChangeTarget, Conflict, EditProposal, FileChange, FilePreview, ProposalSource,
    TextChange, TransactionId,
};

/// Proposals waiting for review, all callers together.
pub const MAX_PENDING: usize = 16;
/// Proposals waiting for review from one caller.
pub const MAX_PENDING_PER_CALLER: usize = 4;
/// How long a submitted proposal waits for review.
pub const PENDING_LIFETIME: Duration = Duration::from_secs(30 * 60);
/// Journal entries this session keeps in flight.
const MAX_JOURNALS: usize = 32;
/// Interrupted changes offered at start.
const MAX_INTERRUPTED: usize = 32;
/// Bytes read from one journal entry.
const MAX_JOURNAL_BYTES: u64 = 4 * 1024 * 1024;

// ---- outcomes ------------------------------------------------------------

/// What happened to one operation of a committed proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "reason", rename_all = "camelCase")]
pub enum OpOutcome {
    /// Not run yet (in the journal while a commit runs).
    Pending,
    Applied,
    /// Never ran, or failed; the reason says which.
    NotApplied(String),
    RolledBack,
    /// It was done and could not be undone; left as it is.
    NotRolledBack(String),
}

/// Why a submission, review or approval was refused. `current` names the
/// targets whose base moved on, with what they are now.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{error}")]
pub struct Refusal {
    pub error: ContractError,
    pub conflicts: Vec<Conflict>,
    pub current: Vec<Current>,
}

/// A target as it is now, for a stale proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Current {
    pub path: PathBuf,
    /// The open document's revision.
    pub revision: Option<u64>,
    /// The file on disk (`None`: it does not exist).
    pub version: Option<FileVersion>,
}

impl Refusal {
    fn new(error: ContractError) -> Self {
        Self {
            error,
            conflicts: Vec::new(),
            current: Vec::new(),
        }
    }

    fn from_conflicts(ide: &Ide, conflicts: Vec<Conflict>) -> Self {
        let stale = conflicts.iter().any(|c| {
            matches!(
                c,
                Conflict::Stale(_) | Conflict::Unsaved(_) | Conflict::Exists(_)
            )
        });
        let error = if stale {
            ContractError::Stale
        } else if conflicts.iter().any(|c| matches!(c, Conflict::TooLarge(_))) {
            ContractError::limit("proposal size")
        } else {
            ContractError::invalid(
                "proposal",
                conflicts
                    .first()
                    .map_or_else(|| "refused".to_owned(), ToString::to_string),
            )
        };
        let _ = ide;
        Self {
            error,
            conflicts,
            current: Vec::new(),
        }
    }
}

// ---- pending proposals ----------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProposalId(pub u64);

/// A submitted proposal waiting for the person.
#[derive(Debug, Clone)]
pub struct PendingProposal {
    pub id: ProposalId,
    pub proposal: EditProposal,
    /// Who proposed it (the origin of the submitting context).
    pub proposer: CallerRecord,
    pub expires: Instant,
    /// The folder it changes, for the audit log.
    pub root_label: String,
}

#[derive(Default)]
pub(crate) struct ProposalStore {
    pending: Vec<PendingProposal>,
    next: u64,
    /// Journals of commits still running (this session).
    pub(crate) journals: usize,
    interrupted: Vec<InterruptedChange>,
    pub(crate) hook: Option<FaultHook>,
    /// Proposals the person applied this session, newest last, at most
    /// [`MAX_APPLIED`]: an agent's test run after one is its verification
    /// (AG-013).
    applied: std::collections::VecDeque<AppliedChange>,
}

/// Applied proposal ids kept for verification links.
pub const MAX_APPLIED: usize = 64;

impl std::fmt::Debug for ProposalStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProposalStore")
            .field("pending", &self.pending.len())
            .field("journals", &self.journals)
            .field("interrupted", &self.interrupted.len())
            .finish_non_exhaustive()
    }
}

impl ProposalStore {
    /// Whether the person applied proposal `id` this session (among the
    /// last [`MAX_APPLIED`]).
    pub(crate) fn was_applied(&self, id: ProposalId) -> bool {
        self.applied.iter().any(|a| a.id == id.0)
    }

    /// Every one of them, oldest first.
    pub(crate) fn applied(&self) -> Vec<u64> {
        self.applied.iter().map(|a| a.id).collect()
    }

    /// The same with what each did to its files.
    pub(crate) fn applied_changes(&self) -> Vec<AppliedChange> {
        self.applied.iter().cloned().collect()
    }

    fn record_applied(&mut self, change: AppliedChange) {
        if self.applied.len() >= MAX_APPLIED {
            self.applied.pop_front();
        }
        self.applied.push_back(change);
    }

    /// Drop proposals whose review time ran out; true if any did.
    fn expire(&mut self, now: Instant, access: &crate::access::Access<'_>) -> bool {
        let before = self.pending.len();
        let system = crate::access::first_party("proposals");
        self.pending.retain(|p| {
            let keep = p.expires > now;
            if !keep {
                access.record(
                    &system,
                    AccessClass::Proposal,
                    p.root_label.clone(),
                    AuditOutcome::Outcome(format!("expired proposal from {}", label(&p.proposer))),
                );
            }
            keep
        });
        self.pending.len() != before
    }
}

/// Pending proposals are a subsystem (ADR 0054): they expire as time
/// passes, and a folder that closes drops the proposals that change it.
impl crate::subsystem::Subsystem for ProposalStore {
    fn poll(&mut self, cx: &mut crate::subsystem::Cx<'_>) {
        if self.expire(cx.now, &cx.access) {
            cx.mark(crate::invalidations::Invalidation::Ai);
        }
    }

    fn roots_changed(&mut self, cx: &mut crate::subsystem::Cx<'_>) {
        let roots = cx.root_paths();
        let before = self.pending.len();
        self.pending.retain(|p| {
            let inside = |path: &Path| roots.iter().any(|r| path.starts_with(r));
            p.proposal.changes.iter().all(|c| match &c.target {
                ChangeTarget::File { path, .. } | ChangeTarget::NewFile { path } => inside(path),
                ChangeTarget::Document { .. } => true,
            }) && p
                .proposal
                .resources
                .iter()
                .all(|op| paths_of(op).into_iter().all(inside))
        });
        if self.pending.len() != before {
            cx.mark(crate::invalidations::Invalidation::Ai);
        }
    }
}

// ---- fault injection (tests) ------------------------------------------------

/// What a test makes a step do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    None,
    /// Fail the step with this message (a full disk, say).
    Fail(String),
    /// Stop as if the process died before the step: no marker, no report.
    Crash,
}

/// Called before each step of a proposal's file operations with the step
/// index and whether it is a rollback step. Tests use it to change the
/// file system underneath or to inject a failure.
pub type FaultHook = Arc<dyn Fn(usize, bool) -> Fault + Send + Sync>;

// ---- journal --------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Applying,
    RollingBack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct JournalOp {
    description: String,
    op: ResourceOp,
    state: OpOutcome,
    /// What the step did, to undo it after a crash.
    done: Option<Done>,
    /// Where the prior content is (deletions).
    prior: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct JournalEntry {
    format: u32,
    session: String,
    title: String,
    created: u64,
    phase: Phase,
    /// The text part: edited in memory only, never written by the commit.
    text: Option<String>,
    ops: Vec<JournalOp>,
}

/// Writes a journal entry and its progress markers (on the worker).
pub(crate) struct JournalWriter {
    path: PathBuf,
    entry: JournalEntry,
    /// For a rollback: step index to operation index.
    map: Option<Vec<usize>>,
}

pub(crate) fn write_flushed(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    if let Some(dir) = path.parent()
        && let Ok(dir) = fs::File::open(dir)
    {
        let _ = dir.sync_all();
    }
    Ok(())
}

impl JournalWriter {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    fn save(&self) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(&self.entry).map_err(std::io::Error::other)?;
        write_flushed(&self.path, &bytes)
    }

    /// After step `index`: mark its operation.
    pub(crate) fn step(&mut self, index: usize, result: &Result<Done, String>) {
        let rollback = self.map.is_some();
        let op = match &self.map {
            Some(map) => map.get(index).copied(),
            None => Some(index),
        };
        let Some(op) = op.and_then(|i| self.entry.ops.get_mut(i)) else {
            return;
        };
        match (rollback, result) {
            (false, Ok(done)) => {
                op.state = OpOutcome::Applied;
                op.done = Some(done.clone());
            }
            (false, Err(message)) => op.state = OpOutcome::NotApplied(message.clone()),
            (true, Ok(_)) => op.state = OpOutcome::RolledBack,
            (true, Err(message)) => op.state = OpOutcome::NotRolledBack(message.clone()),
        }
        if let Err(err) = self.save() {
            log::warn!("change journal {}: {err}", self.path.display());
        }
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// A change an earlier session did not finish, as found at start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterruptedChange {
    /// The journal entry's file name.
    pub key: String,
    pub title: String,
    pub phase: Phase,
    /// The text part, if any (it lived in that session's buffers).
    pub text: Option<String>,
    /// Each operation and its state when the session ended.
    pub ops: Vec<(String, OpOutcome)>,
    pub created: SystemTime,
    pub kind: InterruptedKind,
}

/// What an interrupted change was doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptedKind {
    /// A proposal's file operations (create, move, copy, delete).
    Operations,
    /// A journalled save of a multi-file change (P4-013): its operations
    /// are the files written.
    Save,
}

/// What the person decides for an interrupted change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptedChoice {
    /// Undo the operations that were applied, newest first, where safe.
    RollBack,
    /// Keep the file system as it is and forget the entry.
    Keep,
    /// An interrupted save only: write the new content to every file that
    /// still holds the old one.
    Complete,
}

// ---- ordering ---------------------------------------------------------------

fn kind_rank(op: &ResourceOp) -> u8 {
    match op {
        ResourceOp::CreateFolder { .. }
        | ResourceOp::CreateFile { .. }
        | ResourceOp::Write { .. } => 0,
        ResourceOp::Move { .. } | ResourceOp::Copy { .. } => 1,
        ResourceOp::Delete { .. } => 2,
    }
}

fn paths_of(op: &ResourceOp) -> Vec<&Path> {
    match op {
        ResourceOp::CreateFolder { path }
        | ResourceOp::CreateFile { path }
        | ResourceOp::Write { path, .. }
        | ResourceOp::Delete { path, .. } => vec![path],
        ResourceOp::Move { from, to } | ResourceOp::Copy { from, to } => vec![from, to],
    }
}

/// The operations in the order of ADR 0058 (create, then move and copy,
/// then delete; the given order within a kind), when no two operations
/// touch the same path or one inside the other. Otherwise the order is a
/// dependency (a language server may delete then create the same file)
/// and is kept as given.
pub fn commit_order(ops: &[ResourceOp]) -> Vec<ResourceOp> {
    let related = ops.iter().enumerate().any(|(i, a)| {
        ops.iter().skip(i + 1).any(|b| {
            paths_of(a).iter().any(|p| {
                paths_of(b)
                    .iter()
                    .any(|q| p.starts_with(q) || q.starts_with(p))
            })
        })
    });
    let mut ordered = ops.to_vec();
    if !related {
        ordered.sort_by_key(kind_rank);
    }
    ordered
}

// ---- the session's side -------------------------------------------------------

/// How a commit was reviewed.
#[derive(Debug, Clone, Copy)]
pub enum Review<'a> {
    /// No preview was shown (a first-party edit applied directly).
    Direct,
    /// The person saw these previews; the files must still match them.
    Reviewed {
        files: &'a [FilePreview],
        resources: &'a [ResourcePreview],
    },
}

/// Which edits the person accepted: `(change, edit)` indices.
pub type Accepted<'a> = crate::transaction::Accepted<'a>;

impl Ide {
    /// The one commit function (ADR 0058). Every writer's proposal ends
    /// here: the access check for `approver`, the checks of the text
    /// engine (and, after a review, that nothing moved since it was
    /// shown), the text edits as one transaction, then the file operations
    /// as one journalled resource transaction that rolls back on failure.
    ///
    /// A refactoring ([`crate::transaction::ChangeKind::is_refactoring`])
    /// committed here carries no approvals: one that needs any is refused
    /// (see [`Ide::commit_refactoring`]).
    pub fn commit_proposal(
        &mut self,
        approver: &CallContext,
        proposal: &EditProposal,
        accepted: Accepted<'_>,
        review: Review<'_>,
    ) -> Result<(TransactionId, Option<ResourceTxnId>), Vec<Conflict>> {
        self.commit_proposal_approved(approver, proposal, accepted, review, &[])
    }

    /// [`Ide::commit_proposal`] with the person's explicit approvals of a
    /// refactoring's protected or destructive parts.
    pub(crate) fn commit_proposal_approved(
        &mut self,
        approver: &CallContext,
        proposal: &EditProposal,
        accepted: Accepted<'_>,
        review: Review<'_>,
        approvals: &[crate::refactoring::Approval],
    ) -> Result<(TransactionId, Option<ResourceTxnId>), Vec<Conflict>> {
        let request = Request::new(AccessClass::Proposal);
        if let Err(err) = self.check(approver, request) {
            return Err(vec![Conflict::Stale(crate::access::reason(&err))]);
        }
        let refused = self.refactoring_conflicts(proposal, accepted, approvals);
        if !refused.is_empty() {
            return Err(refused);
        }
        let ops = commit_order(&proposal.resources);
        let (files, resources) = match review {
            Review::Direct => {
                if !ops.is_empty() {
                    // File operations only run after a review.
                    return Err(vec![Conflict::Stale(format!(
                        "{} (its file operations need a review)",
                        proposal.title
                    ))]);
                }
                (None, &[][..])
            }
            Review::Reviewed { files, resources } => (Some(files), resources),
        };
        if !ops.is_empty() {
            let now = self.preview_resources(&ops)?;
            let same = now.len() == resources.len()
                && now
                    .iter()
                    .zip(resources)
                    .all(|(a, b)| a.op == b.op && a.basis == b.basis);
            if !same {
                return Err(vec![Conflict::Stale(format!(
                    "{} (its file operations)",
                    proposal.title
                ))]);
            }
        }
        let id = self.commit_text(proposal, accepted, files)?;
        if ops.is_empty() {
            return Ok((id, None));
        }
        let edited = self
            .transactions()
            .iter()
            .find(|r| r.id == id)
            .map_or(0, |r| r.documents.len());
        let text = (edited > 0).then(|| {
            format!(
                "{edited} document(s) edited in memory (unsaved; nothing written by the change)"
            )
        });
        match self.start_linked_resources(&proposal.title, &ops, resources, id, text) {
            Ok(resources) => Ok((id, Some(resources))),
            Err(conflicts) => {
                if let Err(undo) = self.undo_transaction(id) {
                    log::warn!("undoing the text of a refused change: {undo:?}");
                }
                Err(conflicts)
            }
        }
    }

    /// The journal directory, inside the recovery store.
    pub(crate) fn journal_dir(&self) -> PathBuf {
        self.recovery_dir().join("changes")
    }

    /// Write the journal entry for a proposal's operations before any of
    /// them runs. Returns the writer the worker marks progress with.
    pub(crate) fn create_journal(
        &mut self,
        id: ResourceTxnId,
        title: &str,
        previews: &[ResourcePreview],
        deletes_kept: &[bool],
        text: Option<String>,
    ) -> Result<JournalWriter, String> {
        if self.proposals.journals >= MAX_JOURNALS {
            return Err("too many changes are running; wait for one to finish".into());
        }
        let dir = self.journal_dir();
        crate::recovery::create_private_dir(&dir)
            .map_err(|e| format!("cannot create the change journal: {e}"))?;
        let entry = JournalEntry {
            format: 1,
            session: self.recovery_session().to_owned(),
            title: title.to_owned(),
            created: now_secs(),
            phase: Phase::Applying,
            text,
            ops: previews
                .iter()
                .zip(deletes_kept.iter().chain(std::iter::repeat(&false)))
                .map(|(p, kept)| JournalOp {
                    description: p.description.clone(),
                    op: p.op.clone(),
                    state: OpOutcome::Pending,
                    done: None,
                    prior: matches!(p.op, ResourceOp::Delete { .. }).then(|| {
                        if *kept {
                            "a copy is kept in local history".to_owned()
                        } else {
                            "no copy is kept (local history is off for this folder)".to_owned()
                        }
                    }),
                })
                .collect(),
        };
        let writer = JournalWriter {
            path: dir.join(format!("{}-{}.json", self.recovery_session(), id.0)),
            entry,
            map: None,
        };
        writer
            .save()
            .map_err(|e| format!("cannot write the change journal: {e}"))?;
        self.proposals.journals += 1;
        Ok(writer)
    }

    /// A writer that marks rollback steps of the entry at `path`.
    pub(crate) fn rollback_journal(&self, path: &Path, map: Vec<usize>) -> Option<JournalWriter> {
        let mut entry = read_journal(path)?;
        entry.phase = Phase::RollingBack;
        let writer = JournalWriter {
            path: path.to_path_buf(),
            entry,
            map: Some(map),
        };
        if let Err(err) = writer.save() {
            log::warn!("change journal {}: {err}", path.display());
        }
        Some(writer)
    }

    pub(crate) fn remove_journal(&mut self, path: &Path, counted: bool) {
        if let Err(err) = fs::remove_file(path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("removing change journal {}: {err}", path.display());
        }
        if counted {
            self.proposals.journals = self.proposals.journals.saturating_sub(1);
        }
    }

    pub(crate) fn fault_hook(&self) -> Option<FaultHook> {
        self.proposals.hook.clone()
    }

    /// Test fault injection for proposals' file operations.
    #[cfg(any(test, feature = "testing"))]
    pub fn set_proposal_fault_hook(&mut self, hook: Option<FaultHook>) {
        self.proposals.hook = hook;
    }

    // ---- interrupted changes ------------------------------------------------

    /// Changes an earlier session did not finish (found at start and when
    /// folders open), oldest first. Nothing is done to them until the
    /// person chooses.
    pub fn interrupted_changes(&self) -> &[InterruptedChange] {
        &self.proposals.interrupted
    }

    /// Look for unfinished journal entries of sessions that are gone.
    pub(crate) fn scan_interrupted_changes(&mut self) {
        let dir = self.journal_dir();
        let Ok(read) = fs::read_dir(&dir) else {
            self.proposals.interrupted.clear();
            return;
        };
        let mut found = Vec::new();
        for entry in read.flatten().take(MAX_INTERRUPTED * 4) {
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && let Some(json) = name.strip_suffix(".d")
                && let Some((session, _)) = json.split_once("-save-")
                && !path.with_file_name(json).exists()
                && !self.recovery_session_is_live(session)
            {
                // Copies of a save that crashed before its entry was
                // written: nothing in the workspace was changed.
                let _ = fs::remove_dir_all(&path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some(journal) = read_journal(&path) else {
                if let Some(save) = crate::transaction_save::read_save_entry(&path)
                    && !self.recovery_session_is_live(&save.session)
                    && let Some(key) = path.file_name().and_then(|n| n.to_str())
                {
                    found.push(InterruptedChange {
                        key: key.to_owned(),
                        title: save.title,
                        phase: Phase::Applying,
                        text: None,
                        ops: save
                            .files
                            .into_iter()
                            .map(|f| (format!("Write {}", f.path.display()), f.state))
                            .collect(),
                        created: UNIX_EPOCH + Duration::from_secs(save.created),
                        kind: InterruptedKind::Save,
                    });
                }
                continue;
            };
            if self.recovery_session_is_live(&journal.session) {
                continue;
            }
            let Some(key) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            found.push(InterruptedChange {
                key: key.to_owned(),
                title: journal.title,
                phase: journal.phase,
                text: journal.text,
                ops: journal
                    .ops
                    .into_iter()
                    .map(|o| (o.description, o.state))
                    .collect(),
                created: UNIX_EPOCH + Duration::from_secs(journal.created),
                kind: InterruptedKind::Operations,
            });
        }
        found.sort_by(|a, b| (a.created, &a.key).cmp(&(b.created, &b.key)));
        found.truncate(MAX_INTERRUPTED);
        let new = found
            .iter()
            .filter(|c| !self.proposals.interrupted.iter().any(|o| o.key == c.key))
            .count();
        if new > 0 {
            self.notices.push(crate::Notice::Warning(format!(
                "{new} change(s) were interrupted when Sorite last stopped. \
                 Review them to roll back what was applied or keep the result."
            )));
        }
        self.proposals.interrupted = found;
    }

    /// Act on an interrupted change: roll back what was applied (in the
    /// background, newest first, each step only where safe) or keep the
    /// result. The entry is removed once the rollback ran or at once for
    /// `Keep`.
    pub fn resolve_interrupted_change(
        &mut self,
        key: &str,
        choice: InterruptedChoice,
    ) -> Result<Option<ResourceTxnId>, String> {
        let Some(index) = self.proposals.interrupted.iter().position(|c| c.key == key) else {
            return Err("that change is not interrupted (any more)".into());
        };
        let path = self.journal_dir().join(key);
        if self.proposals.interrupted[index].kind == InterruptedKind::Save {
            if choice == InterruptedChoice::Keep {
                self.proposals.interrupted.remove(index);
                crate::transaction_save::remove_entry(&path);
            } else {
                self.resolve_interrupted_save(&path, choice == InterruptedChoice::Complete)?;
                self.proposals.interrupted.remove(index);
            }
            return Ok(None);
        }
        match choice {
            InterruptedChoice::Complete => Err(
                "only an interrupted save can be completed; roll back or keep this change".into(),
            ),
            InterruptedChoice::Keep => {
                self.proposals.interrupted.remove(index);
                self.remove_journal(&path, false);
                Ok(None)
            }
            InterruptedChoice::RollBack => {
                let journal = read_journal(&path).ok_or("the change journal is unreadable")?;
                let applied: Vec<(usize, Done)> = journal
                    .ops
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| o.state == OpOutcome::Applied)
                    .filter_map(|(i, o)| Some((i, o.done.clone()?)))
                    .collect();
                let title = format!("Roll back: {}", journal.title);
                let ops: Vec<ResourceOp> = journal.ops.iter().map(|o| o.op.clone()).collect();
                let id = self.start_rollback(&title, ops, applied, &path)?;
                self.proposals.interrupted.remove(index);
                Ok(Some(id))
            }
        }
    }

    // ---- submission and review ----------------------------------------------

    /// Hand in a plain-data proposal for review. The caller must be allowed
    /// to propose (the access check), and the proposal must hold against
    /// the workspace now; it is held, bounded, until the person approves
    /// or rejects it or it expires.
    pub fn submit_proposal(
        &mut self,
        cx: &CallContext,
        proposal: &wire::Proposal,
        now: Instant,
    ) -> Result<ProposalId, Refusal> {
        self.expire_proposals(now);
        self.check(cx, Request::new(AccessClass::Proposal))
            .map_err(Refusal::new)?;
        proposal.validate().map_err(Refusal::new)?;
        let converted = self.proposal_from_contract(cx, proposal)?;
        self.hold_proposal(cx, converted, now).map_err(|mut r| {
            if r.error == ContractError::Stale {
                r.current = self.current_of(proposal);
            }
            r
        })
    }

    /// Hold `converted` for review, once the caller may propose and every
    /// path in it was named by the core.
    pub(crate) fn hold_proposal(
        &mut self,
        cx: &CallContext,
        converted: EditProposal,
        now: Instant,
    ) -> Result<ProposalId, Refusal> {
        self.expire_proposals(now);
        let mut paths: Vec<PathBuf> = converted
            .changes
            .iter()
            .filter_map(|c| match &c.target {
                ChangeTarget::File { path, .. } | ChangeTarget::NewFile { path } => {
                    Some(path.clone())
                }
                ChangeTarget::Document { id, .. } => self.document(*id).map(|d| d.path.clone()),
            })
            .collect();
        for op in &converted.resources {
            paths.extend(paths_of(op).iter().map(|p| p.to_path_buf()));
        }
        for path in &paths {
            self.check(cx, Request::new(AccessClass::Proposal).at(path))
                .map_err(Refusal::new)?;
        }
        // An agent run proposes only in the folders it owns (AW-012).
        if let Some(scope) = cx.write_scope()
            && let Some(outside) = paths.iter().find(|p| {
                !crate::agent_ownership::resolve(p)
                    .is_some_and(|r| scope.iter().any(|f| r.starts_with(f)))
            })
        {
            return Err(Refusal::new(ContractError::Denied {
                reason: format!(
                    "{} is outside the folders this agent run owns",
                    outside.display()
                ),
                needs: Some("the person widens the run's folders".into()),
            }));
        }
        // It must hold now: the person reviews what will apply.
        self.preflight(&converted)
            .map_err(|c| Refusal::from_conflicts(self, c))?;
        let ops = commit_order(&converted.resources);
        if !ops.is_empty() {
            self.preview_resources(&ops)
                .map_err(|c| Refusal::from_conflicts(self, c))?;
        }
        let proposer = cx.origin().record();
        self.room_for_proposal(&proposer).map_err(Refusal::new)?;
        let root_label = converted
            .changes
            .iter()
            .find_map(|c| match &c.target {
                ChangeTarget::File { path, .. } | ChangeTarget::NewFile { path } => {
                    Some(path.clone())
                }
                ChangeTarget::Document { id, .. } => self.document(*id).map(|d| d.path.clone()),
            })
            .or_else(|| {
                converted
                    .resources
                    .first()
                    .and_then(|op| paths_of(op).first().map(|p| p.to_path_buf()))
            })
            .and_then(|p| self.owner_root(&p).map(|r| r.label().to_owned()))
            .unwrap_or_else(|| "-".to_owned());
        self.proposals.next += 1;
        let id = ProposalId(self.proposals.next);
        self.proposals.pending.push(PendingProposal {
            id,
            proposal: converted,
            proposer,
            expires: now + PENDING_LIFETIME,
            root_label,
        });
        self.mark(crate::invalidations::Invalidation::Ai);
        Ok(id)
    }

    /// Whether one more of `proposer` may wait for the person.
    pub(crate) fn room_for_proposal(
        &self,
        proposer: &ide_contracts::wire::CallerRecord,
    ) -> Result<(), ContractError> {
        let pending = &self.proposals.pending;
        let mine = pending.iter().filter(|p| p.proposer == *proposer).count();
        if mine >= MAX_PENDING_PER_CALLER {
            return Err(ContractError::limit(
                "proposals waiting for review from this caller",
            ));
        }
        if pending.len() >= MAX_PENDING {
            return Err(ContractError::limit("proposals waiting for review"));
        }
        Ok(())
    }

    /// Proposals waiting for review, oldest first.
    pub fn pending_proposals(&self) -> &[PendingProposal] {
        &self.proposals.pending
    }

    /// The previews the person reviews: the same model for every source.
    pub fn review_proposal(
        &self,
        id: ProposalId,
    ) -> Result<(Vec<FilePreview>, Vec<ResourcePreview>), Refusal> {
        let pending = self.pending(id)?;
        let files = self
            .preview_proposal(&pending.proposal)
            .map_err(|c| Refusal::from_conflicts(self, c))?;
        let ops = commit_order(&pending.proposal.resources);
        let resources = if ops.is_empty() {
            Vec::new()
        } else {
            self.preview_resources(&ops)
                .map_err(|c| Refusal::from_conflicts(self, c))?
        };
        Ok((files, resources))
    }

    /// The person approves the edits they accepted of a proposal they
    /// reviewed. Refused for any approver but the person (no delegates:
    /// a proposer can never approve its own proposal), after expiry, and
    /// when anything moved since the review.
    pub fn approve_proposal(
        &mut self,
        approver: &CallContext,
        id: ProposalId,
        accepted: Accepted<'_>,
        files: &[FilePreview],
        resources: &[ResourcePreview],
        now: Instant,
    ) -> Result<(TransactionId, Option<ResourceTxnId>), Refusal> {
        self.expire_proposals(now);
        let pending = self.pending(id)?.clone();
        if !matches!(approver.origin(), Caller::User) || !approver.delegates().is_empty() {
            let refusal = Refusal::new(ContractError::Denied {
                reason: "only the person can approve a proposal".into(),
                needs: Some("the person reviews and approves it".into()),
            });
            self.audit_proposal(
                approver,
                &pending,
                AuditOutcome::Denied(refusal.to_string()),
            );
            return Err(refusal);
        }
        let ops = commit_order(&pending.proposal.resources);
        let texts = self.proposal_texts(&pending.proposal);
        let mut before = crate::applied_changes::versions(&texts);
        for path in crate::applied_changes::sources_of(&ops) {
            before
                .entry(path.to_path_buf())
                .or_insert_with(|| file_version(path));
        }
        let result = self.commit_proposal(
            approver,
            &pending.proposal,
            accepted,
            Review::Reviewed { files, resources },
        );
        match result {
            Ok(done) => {
                self.proposals.pending.retain(|p| p.id != id);
                let made = self.proposal_texts(&pending.proposal);
                let after = crate::applied_changes::versions(&made);
                let mut change = AppliedChange::new(id.0, before, &after, &ops);
                let earlier: Vec<&AppliedChange> = self.proposals.applied.iter().collect();
                change.follow(&texts, &made, &earlier);
                self.proposals.record_applied(change);
                self.audit_proposal(
                    approver,
                    &pending,
                    AuditOutcome::Outcome(format!(
                        "committed proposal from {}",
                        label(&pending.proposer)
                    )),
                );
                self.mark(crate::invalidations::Invalidation::Ai);
                Ok(done)
            }
            Err(conflicts) => {
                let refusal = Refusal::from_conflicts(self, conflicts);
                self.audit_proposal(
                    approver,
                    &pending,
                    AuditOutcome::Denied(refusal.to_string()),
                );
                Err(refusal)
            }
        }
    }

    /// The files whose text `proposal` changes, as a save would write them
    /// now: an open document's text, else what is on disk.
    fn proposal_texts(&self, proposal: &EditProposal) -> crate::applied_changes::Texts {
        proposal
            .changes
            .iter()
            .filter_map(|change| match &change.target {
                ChangeTarget::Document { id, .. } => {
                    self.document(*id).map(|d| d.path.to_path_buf())
                }
                ChangeTarget::File { path, .. } | ChangeTarget::NewFile { path } => {
                    Some(path.clone())
                }
            })
            .map(|path| {
                let text = match self.documents().find(|d| d.path == path) {
                    Some(doc) => Some(doc.text.to_bytes()),
                    None => crate::fsio::read_bounded(
                        &path,
                        crate::transaction::MAX_PROPOSAL_LOADED_BYTES,
                    )
                    .ok()
                    .map(|(bytes, _)| bytes),
                };
                (path, text)
            })
            .collect()
    }

    /// The person rejects a proposal; nothing is applied.
    pub fn reject_proposal(&mut self, id: ProposalId) -> bool {
        let Some(index) = self.proposals.pending.iter().position(|p| p.id == id) else {
            return false;
        };
        let pending = self.proposals.pending.remove(index);
        self.audit_proposal(
            &crate::access::user(),
            &pending,
            AuditOutcome::Outcome(format!(
                "rejected proposal from {}",
                label(&pending.proposer)
            )),
        );
        self.mark(crate::invalidations::Invalidation::Ai);
        true
    }

    /// Drop proposals whose review time ran out.
    pub fn expire_proposals(&mut self, now: Instant) {
        let mut store = std::mem::take(&mut self.proposals);
        let expired = store.expire(now, &self.access_view());
        self.proposals = store;
        if expired {
            self.mark(crate::invalidations::Invalidation::Ai);
        }
    }

    fn pending(&self, id: ProposalId) -> Result<&PendingProposal, Refusal> {
        self.proposals
            .pending
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| {
                Refusal::new(not_found(format!(
                    "proposal {} (approved, rejected or expired)",
                    id.0
                )))
            })
    }

    fn audit_proposal(&self, cx: &CallContext, pending: &PendingProposal, outcome: AuditOutcome) {
        self.access_view().record(
            cx,
            AccessClass::Proposal,
            pending.root_label.clone(),
            outcome,
        );
    }

    /// What every target of `proposal` is now.
    fn current_of(&self, proposal: &wire::Proposal) -> Vec<Current> {
        let mut out = Vec::new();
        for change in &proposal.changes {
            let path = match change {
                Change::Text {
                    target: TextTarget::Document { doc },
                    ..
                } => self.wire_document(*doc).map(|d| d.path.clone()),
                Change::Text {
                    target: TextTarget::File { path },
                    ..
                }
                | Change::Create { path, .. }
                | Change::CreateFolder { path }
                | Change::Delete { path, .. } => self.workspace_path(path).ok(),
                Change::Move { from, .. } | Change::Copy { from, .. } => {
                    self.workspace_path(from).ok()
                }
                _ => None,
            };
            if let Some(path) = path {
                out.push(Current {
                    revision: self
                        .documents()
                        .find(|d| d.path == path)
                        .map(|d| d.revision().0),
                    version: file_version(&path),
                    path,
                });
            }
        }
        out
    }

    // ---- conversion -----------------------------------------------------------

    fn wire_document(&self, doc: wire::DocumentId) -> Option<&crate::documents::OpenDocument> {
        self.documents().find(|d| d.id.as_u64() == doc.0)
    }

    /// A root id and relative path as a path inside that root. Never the
    /// root itself; never through a link (the engines check each
    /// component again when they run).
    fn workspace_path(&self, path: &WorkspacePath) -> Result<PathBuf, ContractError> {
        let root = self
            .root(crate::workspace::RootId(path.root.0))
            .ok_or_else(|| not_found(format!("folder {}", path.root.0)))?;
        if path.path.is_root() {
            return Err(ContractError::invalid(
                "path",
                "a change cannot name a folder root",
            ));
        }
        let mut full = root.root().to_path_buf();
        for part in path.path.parts() {
            full.push(part);
        }
        Ok(full)
    }

    /// Convert a plain-data proposal into the core's, checking that every
    /// path is inside a folder the caller may propose changes to and that
    /// every expected version still holds.
    pub fn proposal_from_contract(
        &self,
        cx: &CallContext,
        proposal: &wire::Proposal,
    ) -> Result<EditProposal, Refusal> {
        let stale = |what: String| {
            let mut r = Refusal::new(ContractError::Stale);
            r.conflicts.push(Conflict::Stale(what));
            r.current = self.current_of(proposal);
            r
        };
        let mut changes = Vec::new();
        let mut resources = Vec::new();
        let allowed = |path: &Path| -> Result<(), Refusal> {
            self.check(cx, Request::new(AccessClass::Proposal).at(path))
                .map(|_| ())
                .map_err(Refusal::new)
        };
        for change in &proposal.changes {
            match change {
                Change::Text {
                    target,
                    expect,
                    edits,
                } => {
                    let edits: Vec<TextChange> = edits
                        .iter()
                        .map(|e| TextChange {
                            range: ChangeRange::Utf16(
                                Utf16Position {
                                    line: e.start.line,
                                    character: e.start.character,
                                },
                                Utf16Position {
                                    line: e.end.line,
                                    character: e.end.character,
                                },
                            ),
                            new_text: e.text.clone(),
                            expected: None,
                        })
                        .collect();
                    let target = match (target, expect) {
                        (TextTarget::Document { doc }, Expect::Revision { revision }) => {
                            let d = self.wire_document(*doc).ok_or_else(|| {
                                Refusal::new(not_found(format!("document {}", doc.0)))
                            })?;
                            allowed(&d.path)?;
                            ChangeTarget::Document {
                                id: d.id,
                                revision: Revision(*revision),
                            }
                        }
                        (TextTarget::Document { .. }, _) => {
                            return Err(Refusal::new(ContractError::invalid(
                                "proposal",
                                "an open document is expected at a revision",
                            )));
                        }
                        (TextTarget::File { path }, expect) => {
                            let path = self.workspace_path(path).map_err(Refusal::new)?;
                            allowed(&path)?;
                            match expect {
                                Expect::Revision { revision } => {
                                    let d = self
                                        .documents()
                                        .find(|d| d.path == path)
                                        .ok_or_else(|| stale(path.display().to_string()))?;
                                    ChangeTarget::Document {
                                        id: d.id,
                                        revision: Revision(*revision),
                                    }
                                }
                                Expect::File { version } => {
                                    let (_, fingerprint) = crate::fsio::read_bounded(
                                        &path,
                                        crate::transaction::MAX_PROPOSAL_LOADED_BYTES,
                                    )
                                    .map_err(|_| stale(path.display().to_string()))?;
                                    if fingerprint.content_id() != (version.len, version.hash) {
                                        return Err(stale(path.display().to_string()));
                                    }
                                    ChangeTarget::File {
                                        path,
                                        version: Some(fingerprint),
                                    }
                                }
                                Expect::Absent => ChangeTarget::NewFile { path },
                            }
                        }
                    };
                    changes.push(FileChange { target, edits });
                }
                Change::Create { path, content } => {
                    let path = self.workspace_path(path).map_err(Refusal::new)?;
                    allowed(&path)?;
                    match content {
                        // Text becomes a new unsaved buffer, created on disk
                        // only by an explicit save (never overwriting).
                        Some(text) => changes.push(FileChange {
                            target: ChangeTarget::NewFile { path },
                            edits: vec![TextChange::chars(0..0, text.clone())],
                        }),
                        None => resources.push(ResourceOp::CreateFile { path }),
                    }
                }
                Change::CreateFolder { path } => {
                    let path = self.workspace_path(path).map_err(Refusal::new)?;
                    allowed(&path)?;
                    resources.push(ResourceOp::CreateFolder { path });
                }
                Change::Move { from, to, expect } | Change::Copy { from, to, expect } => {
                    let from = self.workspace_path(from).map_err(Refusal::new)?;
                    let to = self.workspace_path(to).map_err(Refusal::new)?;
                    allowed(&from)?;
                    allowed(&to)?;
                    if file_version(&from) != Some(*expect) {
                        return Err(stale(from.display().to_string()));
                    }
                    resources.push(if matches!(change, Change::Move { .. }) {
                        ResourceOp::Move { from, to }
                    } else {
                        ResourceOp::Copy { from, to }
                    });
                }
                Change::Delete { path, expect } => {
                    let path = self.workspace_path(path).map_err(Refusal::new)?;
                    allowed(&path)?;
                    if file_version(&path) != Some(*expect) {
                        return Err(stale(path.display().to_string()));
                    }
                    resources.push(ResourceOp::Delete {
                        path,
                        discard_unsaved: false,
                    });
                }
                _ => {
                    return Err(Refusal::new(ContractError::Unsupported));
                }
            }
        }
        Ok(EditProposal {
            kind: Default::default(),
            title: proposal.title.clone(),
            source: ProposalSource::Caller(cx.origin().record()),
            explanation: proposal.explanation.clone(),
            evidence: proposal.evidence.clone(),
            changes,
            resources,
        })
    }
}

/// The version a proposal names a file or folder by: a file's length and
/// content hash (as the core reads files), `0, 0` for a folder; `None`
/// when nothing is there or it cannot be read.
pub fn file_version(path: &Path) -> Option<FileVersion> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.is_dir() {
        return Some(FileVersion { len: 0, hash: 0 });
    }
    if !meta.is_file() {
        return None;
    }
    let (_, fingerprint) =
        crate::fsio::read_bounded(path, crate::transaction::MAX_PROPOSAL_LOADED_BYTES).ok()?;
    let (len, hash) = fingerprint.content_id();
    Some(FileVersion { len, hash })
}

fn not_found(what: String) -> ContractError {
    ContractError::Unavailable {
        reason: format!("{what} is not there"),
    }
}

fn label(record: &CallerRecord) -> String {
    match record {
        CallerRecord::User => "the user".into(),
        CallerRecord::FirstParty { feature } => format!("Sorite ({feature})"),
        CallerRecord::Extension { id } => format!("extension {id}"),
        CallerRecord::Agent {
            provider, model, ..
        } => format!("agent {provider}/{model}"),
        #[allow(unreachable_patterns)]
        _ => "an unknown caller".into(),
    }
}

fn read_journal(path: &Path) -> Option<JournalEntry> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_JOURNAL_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let entry: JournalEntry = serde_json::from_slice(&bytes).ok()?;
    (entry.format == 1).then_some(entry)
}
