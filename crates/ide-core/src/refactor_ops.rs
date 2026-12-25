//! Refactoring operations by provider capability (P4-014).
//!
//! Each operation of the catalogue ([`RefactorOp`]) is offered only where
//! the document's language provider lists it in its table and the running
//! server advertises the mechanism the table names. Every result is an
//! [`EditProposal`] of kind `Semantic` reviewed through the P4-013
//! engine; nothing here writes a file.
//!
//! Three mechanisms:
//! - rename (`textDocument/rename`), through the existing rename flow;
//! - code actions matched by kind and title from the provider's table. An
//!   action that only names a server command runs it when the provider
//!   allowlists that command for the server's reported name and version:
//!   the server computes the edit and sends it back
//!   (`workspace/applyEdit`), which is answered "not applied" and shown
//!   for review;
//! - file and folder moves (`workspace/willRenameFiles`): the servers
//!   whose file-operation filters match return the reference updates,
//!   reviewed together with the move as one change. Build references
//!   into the moved path that the relation index resolves exactly (a
//!   Cargo path dependency, an MSBuild `ProjectReference`, …; P4-015)
//!   are rewritten in the same change; ambiguous ones are only listed.
//!
//! Bounded bookkeeping only on the owner thread: one file move and one
//! command in flight; an edit sent while no allowlisted command runs is
//! dropped.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, bounded};

use ide_languages::lsp::lsp_types;
use ide_languages::lsp::semantic::{SemanticOp, SemanticRequest, SemanticResponse};
use ide_languages::lsp::{ServiceKey, ServiceState, path_to_uri};
use ide_languages::refactoring::{Mechanism, RefactorEntry, RefactorOp, Support};

use super::ActionScope;
use crate::documents::DocumentId;
use crate::indexing::relations::{LookupMode, MovedReference, Rewrite, rewrite_reference};
use crate::transaction::{
    ChangeKind, ChangeRange, ChangeTarget, EditProposal, FileChange, TextChange,
};
use crate::{Ide, IdeEvent, Notice};

/// How long after an allowlisted command answers its edit is still
/// accepted (servers send `workspace/applyEdit` before or just after
/// answering).
const EDIT_GRACE: Duration = Duration::from_secs(2);
/// A command not answered in this time is forgotten.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

/// Whether an operation can run here, and why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefactorAvailability {
    pub op: RefactorOp,
    /// How well the provider's table establishes it (`None`: the provider
    /// lists nothing for it, or there is no provider).
    pub support: Option<Support>,
    /// `None` when it can run; otherwise the explanation to show.
    pub disabled: Option<String>,
}

impl RefactorAvailability {
    pub fn available(&self) -> bool {
        self.disabled.is_none()
    }
}

/// A file move waiting for the servers' reference updates.
#[derive(Debug)]
struct FileMove {
    from: PathBuf,
    to: PathBuf,
    epoch: u64,
    /// Request tag to the service asked, its generation and its ready
    /// epoch when asked.
    outstanding: Vec<(u64, ServiceKey, u64, u64)>,
    edits: Vec<(String, lsp_types::WorkspaceEdit)>,
    errors: Vec<String>,
    /// The build references into the moved path, being found on a worker.
    relations: Option<RelationJob>,
    /// What the worker found (and whether it read every anchor).
    references: Option<(Vec<MovedReference>, bool)>,
}

type ReferencesAnswer = Result<(Vec<MovedReference>, bool), String>;

#[derive(Debug)]
struct RelationJob {
    cancel: Arc<AtomicBool>,
    rx: Receiver<ReferencesAnswer>,
}

/// An allowlisted server command in flight.
#[derive(Debug)]
struct RunningCommand {
    tag: u64,
    key: ServiceKey,
    generation: u64,
    /// The server's ready epoch when the command was run.
    readiness: u64,
    title: String,
    started: Instant,
    /// When the server answered the command (edits still accepted for
    /// [`EDIT_GRACE`]).
    answered: Option<Instant>,
    /// An edit already arrived and was proposed.
    proposed: bool,
}

#[derive(Debug, Default)]
pub(crate) struct RefactorState {
    file_move: Option<FileMove>,
    command: Option<RunningCommand>,
    /// Edits servers sent that no allowlisted command asked for (dropped;
    /// counted for diagnostics and tests).
    pub(crate) unrequested_edits: u64,
}

impl Ide {
    /// The table row of the provider serving `key` for `op`.
    fn refactor_entry(&self, key: &ServiceKey, op: RefactorOp) -> Option<RefactorEntry> {
        self.semantic_provider_of(&key.server_id)
            .and_then(|p| ide_languages::refactoring::entry(p.refactorings(), op).copied())
    }

    /// The language provider whose server has id `server_id`.
    pub(crate) fn semantic_provider_of(
        &self,
        server_id: &str,
    ) -> Option<&std::sync::Arc<dyn ide_languages::provider::LanguageProvider>> {
        self.providers.iter().find(|p| {
            !p.refactorings().is_empty()
                && p.semantic()
                    .is_ok_and(|config| config.server.id == server_id)
        })
    }

    /// Whether `op` can run on `doc` now, from the provider's table, the
    /// running server's capabilities and the selected project context.
    /// Asks the server nothing.
    pub fn refactor_availability(&self, doc: DocumentId, op: RefactorOp) -> RefactorAvailability {
        let mut out = RefactorAvailability {
            op,
            support: None,
            disabled: None,
        };
        let Some(d) = self.documents.get(&doc) else {
            out.disabled = Some("No file is open".into());
            return out;
        };
        let Some(key) = d.service.clone() else {
            let probe = match op {
                RefactorOp::RenameSymbol => SemanticOp::Rename,
                _ => SemanticOp::CodeActions,
            };
            out.disabled = Some(
                self.semantic_target(doc, probe)
                    .err()
                    .unwrap_or_else(|| "No language server serves this file".into()),
            );
            return out;
        };
        let Some(entry) = self.refactor_entry(&key, op) else {
            out.disabled = Some(format!(
                "{} has no {} that Sorite knows of",
                key.server_id,
                op.label()
            ));
            return out;
        };
        out.support = Some(entry.support);
        if !entry.offered() {
            out.disabled = Some(entry.note.to_owned());
            return out;
        }
        if let Err(why) = self.mechanism_ready(&key, &entry, Some(&d.path)) {
            out.disabled = Some(why);
            return out;
        }
        if op.project_wide()
            && let Err(why) = self.refactoring_ready(&key, op.label())
        {
            out.disabled = Some(why);
            return out;
        }
        if let Err(why) = self.refuse_unapplied_context(doc, op.label()) {
            out.disabled = Some(why);
        }
        out
    }

    /// Whether the running server offers the entry's mechanism.
    fn mechanism_ready(
        &self,
        key: &ServiceKey,
        entry: &RefactorEntry,
        path: Option<&Path>,
    ) -> Result<(), String> {
        match self.services.state(key) {
            Some(ServiceState::Running) => {}
            Some(ServiceState::Starting) => {
                return Err(format!("{} is starting", key.server_id));
            }
            _ => return Err(format!("{} is not running", key.server_id)),
        }
        match entry.mechanism {
            Mechanism::None => Err(entry.note.to_owned()),
            Mechanism::Rename => {
                if self.services.supports(key, SemanticOp::Rename) {
                    Ok(())
                } else {
                    Err(format!("{} does not offer rename", key.server_id))
                }
            }
            Mechanism::FileRename => {
                let matched = path.is_some_and(|p| self.will_rename_matches(key, p, p.is_dir()));
                if matched {
                    Ok(())
                } else {
                    Err(format!(
                        "{} does not update references when this file moves",
                        key.server_id
                    ))
                }
            }
            Mechanism::CodeAction { kinds, .. } => {
                if !self.services.supports(key, SemanticOp::CodeActions) {
                    return Err(format!("{} does not offer code actions", key.server_id));
                }
                // A server that lists its kinds must list one of these.
                if let (Some(advertised), false) =
                    (self.services.code_action_kinds(key), kinds.is_empty())
                {
                    let covered = kinds.iter().any(|k| {
                        advertised.iter().any(|a| {
                            a == k
                                || k.starts_with(&format!("{a}."))
                                || a.starts_with(&format!("{k}."))
                        })
                    });
                    if !covered {
                        return Err(format!(
                            "{} does not advertise these code actions",
                            key.server_id
                        ));
                    }
                }
                Ok(())
            }
        }
    }

    /// Whether `path` (a folder when `folder`) matches one of the server's
    /// `willRename` filters.
    fn will_rename_matches(&self, key: &ServiceKey, path: &Path, folder: bool) -> bool {
        let text = path.to_string_lossy().replace('\\', "/");
        self.services.will_rename_filters(key).iter().any(|f| {
            if f.scheme.as_deref().is_some_and(|s| s != "file") {
                return false;
            }
            let kind_ok = match &f.pattern.matches {
                Some(lsp_types::FileOperationPatternKind::File) => !folder,
                Some(lsp_types::FileOperationPatternKind::Folder) => folder,
                None => true,
            };
            let ignore_case = f
                .pattern
                .options
                .as_ref()
                .and_then(|o| o.ignore_case)
                .unwrap_or(false);
            kind_ok
                && globset::GlobBuilder::new(&f.pattern.glob)
                    .literal_separator(true)
                    .case_insensitive(ignore_case)
                    .build()
                    .is_ok_and(|g| g.compile_matcher().is_match(&text))
        })
    }

    /// Run `op` on `doc`: rename starts the rename flow; code-action
    /// operations ask the server and propose the one matching action at
    /// once (several are listed in the code-action menu). The result is
    /// reviewed ([`IdeEvent::Review`]).
    pub fn refactor(&mut self, doc: DocumentId, op: RefactorOp) -> Result<(), String> {
        let availability = self.refactor_availability(doc, op);
        if let Some(why) = availability.disabled {
            return Err(why);
        }
        match op {
            RefactorOp::RenameSymbol => self.prepare_rename(doc),
            RefactorOp::MoveFile => Err("Choose where to move the file".into()),
            _ => self.request_code_actions_in(doc, ActionScope::Operation(op)),
        }
    }

    /// The kinds to ask for with `op` on `doc` (`None`: every kind).
    pub(crate) fn operation_kinds(&self, doc: DocumentId, op: RefactorOp) -> Option<Vec<String>> {
        let key = self.documents.get(&doc)?.service.clone()?;
        match self.refactor_entry(&key, op)?.mechanism {
            Mechanism::CodeAction { kinds, .. } if !kinds.is_empty() => {
                Some(kinds.iter().map(|k| (*k).to_owned()).collect())
            }
            _ => None,
        }
    }

    /// Whether `action` belongs to `scope` (for an operation: the
    /// provider's table decides).
    pub(crate) fn scope_admits(
        &self,
        key: &ServiceKey,
        scope: ActionScope,
        action: &lsp_types::CodeActionOrCommand,
    ) -> bool {
        let ActionScope::Operation(op) = scope else {
            return scope.admits(action);
        };
        let Some(entry) = self.refactor_entry(key, op) else {
            return false;
        };
        match action {
            lsp_types::CodeActionOrCommand::CodeAction(a) => {
                entry.matches_action(a.kind.as_ref().map(|k| k.as_str()), &a.title)
            }
            lsp_types::CodeActionOrCommand::Command(c) => entry.matches_action(None, &c.title),
        }
    }

    /// Whether the server at `key` may be asked to run `command` for a
    /// refactoring: allowlisted by its provider for the name and version
    /// the server reported.
    pub(crate) fn refactor_command_allowed(&self, key: &ServiceKey, command: &str) -> bool {
        let Some(provider) = self.semantic_provider_of(&key.server_id) else {
            return false;
        };
        // A server that reports no `serverInfo` is named by its id and
        // versioned from its installation by the provider.
        let (name, version) = match self.services.server_info(key) {
            Some((name, Some(version))) => (name.to_owned(), Some(version.to_owned())),
            Some((name, None)) => (name.to_owned(), provider.server_version()),
            None => (key.server_id.clone(), provider.server_version()),
        };
        provider
            .refactor_commands()
            .iter()
            .any(|c| c.command == command && c.allows(Some(&name), version.as_deref()))
    }

    /// Run an allowlisted refactoring command; its edit arrives as
    /// `workspace/applyEdit` and is proposed for review.
    pub(crate) fn run_refactor_command(
        &mut self,
        key: &ServiceKey,
        title: &str,
        command: &lsp_types::Command,
    ) -> Result<(), String> {
        if !self.refactor_command_allowed(key, &command.command) {
            return Err(format!(
                "“{title}” runs a server command, which Sorite does not do"
            ));
        }
        let readiness = self.refactoring_ready(key, title)?;
        self.next_tag += 1;
        let tag = self.next_tag;
        let generation = self
            .services
            .execute_command(
                key,
                &command.command,
                command.arguments.clone().unwrap_or_default(),
                tag,
            )
            .map_err(|e| e.to_string())?;
        self.semantic.refactor.command = Some(RunningCommand {
            tag,
            key: key.clone(),
            generation,
            readiness,
            title: title.to_owned(),
            started: Instant::now(),
            answered: None,
            proposed: false,
        });
        Ok(())
    }

    /// A command answer: `true` when it was a refactoring command's.
    pub(crate) fn refactor_command_answered(
        &mut self,
        tag: u64,
        result: &Result<serde_json::Value, String>,
        events: &mut Vec<IdeEvent>,
    ) -> bool {
        let Some(running) = self.semantic.refactor.command.as_mut() else {
            return false;
        };
        if running.tag != tag {
            return false;
        }
        running.answered = Some(Instant::now());
        if let Err(message) = result {
            let title = running.title.clone();
            self.semantic.refactor.command = None;
            events.push(IdeEvent::Notice(Notice::Error(format!(
                "“{title}” failed: {message}"
            ))));
        }
        true
    }

    /// An edit a server sent: proposed for review when an allowlisted
    /// command of that server (same generation) asked for it; dropped
    /// otherwise.
    pub(crate) fn refactor_edit_arrived(
        &mut self,
        key: &ServiceKey,
        generation: u64,
        label: Option<String>,
        edit: lsp_types::WorkspaceEdit,
        events: &mut Vec<IdeEvent>,
    ) {
        let now = Instant::now();
        let expected = self.semantic.refactor.command.as_ref().is_some_and(|c| {
            &c.key == key
                && c.generation == generation
                && !c.proposed
                && now.duration_since(c.started) < COMMAND_TIMEOUT
                && c.answered
                    .is_none_or(|t| now.duration_since(t) < EDIT_GRACE)
        });
        if !expected {
            self.semantic.refactor.unrequested_edits += 1;
            log::debug!(
                "{}: dropped an edit no refactoring asked for",
                key.server_id
            );
            return;
        }
        let running = self.semantic.refactor.command.as_mut().expect("checked");
        running.proposed = true;
        let title = running.title.clone();
        let ready = running.readiness;
        if let Some(why) = self.readiness_lost(key, ready) {
            events.push(IdeEvent::Notice(Notice::Warning(format!(
                "“{title}” was not used: {why}"
            ))));
            return;
        }
        match self.proposal_from_lsp(&key.server_id, &title, &edit) {
            Ok(mut proposal) => {
                proposal.explanation = format!(
                    "Refactoring computed by {}{}",
                    key.server_id,
                    label.map(|l| format!(" ({l})")).unwrap_or_default()
                );
                events.push(IdeEvent::Review(Box::new(proposal)));
            }
            Err(conflict) => events.push(IdeEvent::Notice(Notice::Error(format!(
                "“{title}” cannot be applied: {conflict}"
            )))),
        }
    }

    /// Forget a command whose server never answered.
    pub(crate) fn refactor_tick(&mut self, now: Instant) {
        if self
            .semantic
            .refactor
            .command
            .as_ref()
            .is_some_and(|c| now.duration_since(c.started) > COMMAND_TIMEOUT)
        {
            self.semantic.refactor.command = None;
        }
    }

    // ---- file moves ----------------------------------------------------------

    /// The running servers that update references when `path` moves.
    fn file_move_services(&self, path: &Path) -> Vec<ServiceKey> {
        let folder = path.is_dir();
        self.services
            .statuses()
            .into_iter()
            .filter(|s| s.state == ServiceState::Running)
            .map(|s| s.key)
            .filter(|key| path.starts_with(&key.root))
            .filter(|key| {
                self.refactor_entry(key, RefactorOp::MoveFile)
                    .is_some_and(|e| e.offered() && e.mechanism == Mechanism::FileRename)
            })
            .filter(|key| self.will_rename_matches(key, path, folder))
            .collect()
    }

    /// Whether moving `path` can update references, and why not.
    pub fn file_move_availability(&self, path: &Path) -> Result<(), String> {
        if self.file_move_services(path).is_empty() && !self.follows_build_references(path) {
            return Err(format!(
                "No running language server updates references when {} moves; Rename or Move To in the project tree moves it without updating references",
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ));
        }
        if let Some(note) = self.unapplied_contexts(path).into_iter().next() {
            return Err(format!(
                "Cannot move with reference updates: {note}. A change computed for another configuration could break this one; clear the selection to use the server's default"
            ));
        }
        Ok(())
    }

    /// Whether the relation index can follow build references when
    /// `path` moves: a folder (it may hold projects) or a build file a
    /// build-reference provider reads.
    fn follows_build_references(&self, path: &Path) -> bool {
        self.relation_index_enabled() && (path.is_dir() || self.relation_build_file(path))
    }

    /// Find the build references into `moved` on a worker.
    fn start_moved_references(&self, moved: &Path) -> Result<Option<RelationJob>, String> {
        if !self.follows_build_references(moved) {
            return Ok(None);
        }
        let Some(lookup) = self.relation_lookup(moved, None, 0, 0, LookupMode::File) else {
            return Ok(None);
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = bounded(1);
        let waker = Arc::clone(&self.waker);
        let stop = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("moved-references".into())
            .spawn(move || {
                let _ = tx.send(lookup.references_into(&stop));
                waker();
            })
            .map_err(|e| e.to_string())?;
        Ok(Some(RelationJob { cancel, rx }))
    }

    /// Move or rename `from` to `to` (both in the open folders) with the
    /// reference updates the servers return; the result is reviewed as one
    /// change: the text edits first, then the move.
    pub fn move_with_references(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        self.semantic.touched = true;
        if self.semantic.refactor.file_move.is_some() {
            return Err("A move is already waiting for its reference updates".into());
        }
        if self.owner_root(from).is_none() || !from.exists() {
            return Err(format!("{} is not in the open folders", from.display()));
        }
        let to_parent = to.parent().ok_or("the target has no folder")?;
        if self.owner_root(to_parent).is_none() || !to_parent.is_dir() {
            return Err(format!(
                "{} is not a folder in the open folders",
                to_parent.display()
            ));
        }
        if std::fs::symlink_metadata(to).is_ok() {
            return Err(format!("{} already exists", to.display()));
        }
        if from == to {
            return Err("The file is already there".into());
        }
        self.file_move_availability(from)?;
        let (Some(old), Some(new)) = (path_to_uri(from), path_to_uri(to)) else {
            return Err("the path cannot be named to a language server".into());
        };
        let request = SemanticRequest::WillRenameFiles {
            files: vec![(old, new)],
        };
        let mut outstanding = Vec::new();
        let mut errors = Vec::new();
        for key in self.file_move_services(from) {
            let Some(root) = path_to_uri(&key.root) else {
                continue;
            };
            let ready = match self.refactoring_ready(&key, "move with references") {
                Ok(epoch) => epoch,
                Err(why) => {
                    errors.push(why);
                    continue;
                }
            };
            self.next_tag += 1;
            let tag = self.next_tag;
            match self.services.request(&key, &root, &request, tag) {
                Ok(generation) => outstanding.push((tag, key, generation, ready)),
                Err(e) => errors.push(format!("{}: {e}", key.server_id)),
            }
        }
        let relations = self.start_moved_references(from)?;
        if outstanding.is_empty() && (relations.is_none() || !errors.is_empty()) {
            if let Some(job) = relations {
                job.cancel.store(true, Ordering::Relaxed);
            }
            return Err(errors.join("; "));
        }
        self.semantic.refactor.file_move = Some(FileMove {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            epoch: self.permission_epoch,
            outstanding,
            edits: Vec::new(),
            errors,
            relations,
            references: None,
        });
        Ok(())
    }

    /// Edits servers sent that no allowlisted command asked for (dropped).
    pub fn refactor_unrequested_edits(&self) -> u64 {
        self.semantic.refactor.unrequested_edits
    }

    /// Whether a move is waiting for reference updates.
    pub fn file_move_pending(&self) -> bool {
        self.semantic.refactor.file_move.is_some()
    }

    /// Stop waiting for a move's reference updates.
    pub fn cancel_file_move(&mut self) {
        self.semantic.touched = true;
        if let Some(job) = self.semantic.refactor.file_move.take()
            && let Some(relations) = job.relations
        {
            relations.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Take the build references of a waiting move when they arrive.
    pub(crate) fn file_move_relations_tick(&mut self, events: &mut Vec<IdeEvent>) {
        let Some(job) = self.semantic.refactor.file_move.as_mut() else {
            return;
        };
        let answer = match job.relations.as_ref().map(|r| r.rx.try_recv()) {
            None | Some(Err(crossbeam_channel::TryRecvError::Empty)) => return,
            Some(Ok(answer)) => answer,
            // The worker ended without answering.
            Some(Err(crossbeam_channel::TryRecvError::Disconnected)) => {
                Err("the relation index could not be read".into())
            }
        };
        job.relations = None;
        match answer {
            Ok(found) => job.references = Some(found),
            Err(e) => job.errors.push(format!("build references: {e}")),
        }
        self.complete_file_move(events);
    }

    /// A `willRenameFiles` answer: `true` when it belonged to the move.
    pub(crate) fn finish_file_move(
        &mut self,
        tag: u64,
        generation: u64,
        result: Result<SemanticResponse, String>,
        events: &mut Vec<IdeEvent>,
    ) -> bool {
        let Some(job) = self.semantic.refactor.file_move.as_mut() else {
            return false;
        };
        let Some(at) = job.outstanding.iter().position(|(t, _, _, _)| *t == tag) else {
            return false;
        };
        let (_, key, asked, ready) = job.outstanding.remove(at);
        let lost = self.readiness_lost(&key, ready);
        let job = self.semantic.refactor.file_move.as_mut().expect("checked");
        match result {
            Ok(_) if asked != generation => job
                .errors
                .push(format!("{} restarted before answering", key.server_id)),
            Ok(_) if lost.is_some() => job.errors.push(lost.expect("checked")),
            Ok(SemanticResponse::WorkspaceEdit(Some(edit))) => {
                job.edits.push((key.server_id.clone(), edit));
            }
            Ok(_) => {}
            Err(e) => job.errors.push(format!("{}: {e}", key.server_id)),
        }
        self.complete_file_move(events);
        true
    }

    /// Review the move once every server and the relation index answered.
    fn complete_file_move(&mut self, events: &mut Vec<IdeEvent>) {
        if self
            .semantic
            .refactor
            .file_move
            .as_ref()
            .is_none_or(|j| !j.outstanding.is_empty() || j.relations.is_some())
        {
            return;
        }
        let job = self.semantic.refactor.file_move.take().expect("checked");
        self.semantic.touched = true;
        if job.epoch != self.permission_epoch {
            events.push(IdeEvent::Notice(Notice::Warning(
                "The move was dropped because the folder's permissions changed".into(),
            )));
            return;
        }
        if !job.errors.is_empty() {
            events.push(IdeEvent::Notice(Notice::Error(format!(
                "The reference updates could not be computed, so nothing was moved: {}",
                job.errors.join("; ")
            ))));
            return;
        }
        match self.file_move_proposal(&job) {
            Ok(proposal) => events.push(IdeEvent::Review(Box::new(proposal))),
            Err(e) => events.push(IdeEvent::Notice(Notice::Error(format!(
                "The move cannot be applied: {e}"
            )))),
        }
    }

    fn file_move_proposal(&self, job: &FileMove) -> Result<EditProposal, String> {
        let name = |p: &Path| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let title = if job.from.parent() == job.to.parent() {
            format!("Rename {} to {}", name(&job.from), name(&job.to))
        } else {
            format!("Move {} to {}", name(&job.from), job.to.display())
        };
        let mut parts = Vec::new();
        let mut servers = BTreeSet::new();
        for (server, edit) in &job.edits {
            servers.insert(server.clone());
            let proposal = self
                .proposal_from_lsp(server, &title, edit)
                .map_err(|c| c.to_string())?;
            parts.push(proposal);
        }
        let (build_part, build_notes, providers) = self.build_reference_part(job, &title);
        if let Some(mut part) = build_part {
            // One change for the person who asked for the move: under the
            // servers' name when they computed edits too.
            if let Some(first) = parts.first() {
                part.source = first.source.clone();
            }
            parts.push(part);
        }
        let mut proposal = if parts.is_empty() {
            EditProposal {
                title: title.clone(),
                source: match servers.iter().next() {
                    Some(server) => {
                        crate::transaction::ProposalSource::LanguageServer(server.clone())
                    }
                    None => crate::transaction::ProposalSource::User,
                },
                explanation: String::new(),
                evidence: Vec::new(),
                changes: Vec::new(),
                resources: Vec::new(),
                kind: ChangeKind::Semantic,
            }
        } else {
            crate::refactoring::merge_proposals(&title, parts)?
        };
        proposal.kind = ChangeKind::Semantic;
        // The servers' own edits name files where they are before the
        // move; the move runs after them.
        proposal.resources.push(crate::resources::ResourceOp::Move {
            from: job.from.clone(),
            to: job.to.clone(),
        });
        let servers: Vec<_> = servers.into_iter().collect();
        let mut by = Vec::new();
        if !servers.is_empty() {
            by.push(format!("computed by {}", servers.join(", ")));
        }
        if !providers.is_empty() {
            by.push(format!(
                "build references resolved by {}",
                providers.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
        proposal.explanation = if by.is_empty() {
            "No references needed updating".into()
        } else {
            format!("Reference updates {}", by.join("; "))
        };
        proposal.evidence.extend(build_notes);
        Ok(proposal)
    }

    /// The build-reference rewrites of a move, the notes on references
    /// left alone, and the providers that resolved the rewritten ones.
    fn build_reference_part(
        &self,
        job: &FileMove,
        title: &str,
    ) -> (Option<EditProposal>, Vec<String>, BTreeSet<String>) {
        let mut notes = Vec::new();
        let mut providers = BTreeSet::new();
        let Some((found, truncated)) = &job.references else {
            return (None, notes, providers);
        };
        if *truncated {
            notes.push(
                "Not every build reference could be read: the relation index holds more than its limit"
                    .into(),
            );
        }
        let rel = |root: &Path, p: &Path| -> Option<String> {
            Some(
                p.strip_prefix(root)
                    .ok()?
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
            )
        };
        let mut changes: Vec<FileChange> = Vec::new();
        for r in found {
            let at = format!(
                "{}:{} {}",
                r.source.path.display(),
                r.source.line + 1,
                r.source.name
            );
            let (Some(source), Some(target), Some(from)) = (
                rel(&r.root, &r.source.path),
                rel(&r.root, &r.target),
                rel(&r.root, &job.from),
            ) else {
                continue;
            };
            let Some(to) = rel(&r.root, &job.to) else {
                notes.push(format!(
                    "Not updated: {at} (the move leaves its folder; update it by hand)"
                ));
                continue;
            };
            let text = match rewrite_reference(&source, &r.source.name, &target, &from, &to) {
                Rewrite::NotAPath | Rewrite::Unchanged => continue,
                Rewrite::Refused(why) => {
                    notes.push(format!("Not updated: {at} ({why})"));
                    continue;
                }
                Rewrite::Write(text) => text,
            };
            if !crate::indexing::relations::AUTOMATED_PROVIDERS.contains(&r.provider.as_str()) {
                notes.push(format!(
                    "Not updated: {at} ({} references are not yet measured precise enough to rewrite; update it by hand if needed)",
                    r.provider
                ));
                continue;
            }
            if r.ambiguous {
                notes.push(format!(
                    "Not updated: {at} (ambiguous: several projects match; update it by hand if it means the moved one)"
                ));
                continue;
            }
            let open = self.documents.values().find(|d| d.path == r.source.path);
            let target = match open {
                Some(doc) if doc.is_dirty() => {
                    notes.push(format!(
                        "Not updated: {at} (the file has unsaved changes; save it and move again)"
                    ));
                    continue;
                }
                Some(doc) => ChangeTarget::Document {
                    id: doc.id,
                    revision: doc.revision(),
                },
                None => ChangeTarget::File {
                    path: r.source.path.clone(),
                    version: None,
                },
            };
            let start = ide_text::Utf16Position {
                line: r.source.line,
                character: r.source.character,
            };
            let end = ide_text::Utf16Position {
                line: r.source.line,
                character: r.source.character + r.source.name.encode_utf16().count() as u32,
            };
            let edit = TextChange {
                range: ChangeRange::Utf16(start, end),
                new_text: text.clone(),
                // The written reference must still be there.
                expected: Some(r.source.name.clone()),
            };
            notes.push(format!(
                "Build reference: {at} becomes {text} ({})",
                r.evidence
            ));
            providers.insert(r.provider.clone());
            match changes.iter_mut().find(|c| c.target == target) {
                Some(c) => c.edits.push(edit),
                None => changes.push(FileChange {
                    target,
                    edits: vec![edit],
                }),
            }
        }
        if changes.is_empty() {
            return (None, notes, providers);
        }
        let part = EditProposal {
            title: title.to_owned(),
            source: crate::transaction::ProposalSource::User,
            explanation: String::new(),
            evidence: Vec::new(),
            changes,
            resources: Vec::new(),
            kind: ChangeKind::Semantic,
        };
        (Some(part), notes, providers)
    }
}
