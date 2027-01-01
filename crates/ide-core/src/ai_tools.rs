//! The editor core as host of agent tools ([`ToolHost`]).
//!
//! Every tool goes through the core's canonical services: files through
//! the workspace-anchored reader (lexically inside the workspace, no link
//! followed, bounded; ignored and secret files refused, open documents as
//! edited), locations through the language client, proposals through
//! [`Ide::proposal_from_plan`] and the 009 review, and tasks through the
//! task runner with its trust checks. Nothing here starts a process or
//! writes a file by itself: a proposal waits for the user's review, and a
//! task starts only with the execution plan the user approved, re-checked
//! against the current configuration and trust.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use ide_ai::host::{AiHost, ContextItem, ContextRequest, HostError};
use ide_ai::permission::WorkspaceScope;
use ide_ai::tools::{
    ExecutionPlan, ListFiles, ReadRange, RunTask, SearchText, SymbolPosition, ToolError,
    ToolErrorKind, ToolHost, ToolInput, ToolLimits, ToolOutput, ToolStart,
};
use ide_languages::provider::TaskAction;

use crate::Ide;
use crate::agent_revisions::EvidenceKind;
use crate::analysis_leases::SemanticPhase;
use crate::semantics::LocationItem;
use crate::tasks::{RunId, TaskCommand, TaskConfig, TaskId};
use crate::transaction::EditProposal;
use crate::trust::Permission;
use crate::workspace_fs::{
    AccessError, EntryKind, RelPath, Searched, Visit, WalkBudget, WorkspaceFs,
};

/// Files visited by one listing or search.
const MAX_WALK_FILES: usize = 5_000;
/// Entries of any kind (folders and skipped entries included) looked at
/// by one listing or search, so a huge folder with few files still stops.
const MAX_WALK_ENTRIES: usize = 50_000;
/// Folder levels below the start of a listing or search.
const MAX_WALK_DEPTH: usize = 32;
/// Files larger than this are not searched.
const MAX_SEARCH_FILE_BYTES: u64 = 256 * 1024;
/// Largest file read for the lines of locations in it.
const MAX_LOCATION_FILE_BYTES: u64 = 1024 * 1024;
/// Bytes of text read from disk by one search, all files together. A file
/// that is no text is left after its first 8 KiB, which do not count; there
/// are at most [`MAX_WALK_FILES`] of them.
const MAX_SEARCH_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
/// Characters of a matching line shown to the model.
const MAX_PREVIEW_CHARS: usize = 200;

#[derive(Debug)]
enum Pending {
    Locations {
        references: bool,
        doc: crate::documents::DocumentId,
        /// The server was still loading when it was asked.
        partial: Option<String>,
        /// The server's ready epoch when it was asked.
        epoch: Option<u64>,
    },
    /// Waiting for the user's review.
    Proposal(Box<EditProposal>),
    Task {
        run: RunId,
    },
    /// A listing or search on the scan pool.
    Scan,
    /// An outline requested from the document's language service.
    Outline {
        doc: crate::documents::DocumentId,
        revision: ide_text::Revision,
    },
    /// A workspace symbol query of this generation.
    Symbols {
        generation: u64,
    },
    /// A declaration lookup in the symbol index (dropping it cancels), and
    /// whether the index had settled when it started.
    Indexed(Box<crate::ai_retrieval::ContextLookup>, bool),
    /// A registered handler's own pending work.
    Native(crate::capabilities::PollFn),
    /// Answered by its handler once what it waits for has happened.
    Wait(Box<crate::tool_waits::Wait>),
}

/// Host-side state of one agent run's tools: what was read (and at which
/// revision), and calls that finish later. Owned next to the run.
#[derive(Debug, Default)]
pub struct AgentTools {
    /// Workspace-relative path -> revision shared with the model.
    read: BTreeMap<String, u64>,
    pending: BTreeMap<u64, Pending>,
    finished: BTreeMap<u64, Result<ToolOutput, ToolError>>,
    /// Model name recorded on proposals.
    model: String,
    /// This run, as the caller of every tool (set by the AI host).
    run: u64,
    /// The caller, for sessions other than an agent run's.
    caller: Option<crate::access::CallContext>,
    /// The agent session this run works in, and the generation its
    /// current turn was issued under (set by the AI host, ADR 0076).
    session: Option<crate::access::AgentBinding>,
    /// The call whose handler runs again because its wait ended.
    resumed: Option<u64>,
    /// Pending calls: the entry and when each started (counters).
    started: BTreeMap<u64, (String, Instant)>,
    /// A read-only run (AW-006): every class but queries and events is
    /// refused, agent session operations included.
    read_only: bool,
    /// The model endpoint the run's requests go to (set by the AI host),
    /// attached to every call and checked against the charter (F7).
    endpoint: String,
    /// The folders this run's state-changing calls may affect (its
    /// ownership, AW-012), attached to every call.
    write_scope: Option<Vec<std::path::PathBuf>>,
    /// What the run's context was built from (AW-012), bounded.
    revisions: crate::agent_revisions::RevisionVector,
    /// Files of this run's own proposals the person applied, to read into
    /// the revision vector at its next step (its own changes never make
    /// it stale).
    applied: Vec<String>,
}

/// The operation a user's approval of an agent's task names: the
/// approved plan's fingerprint, so it cannot confirm another plan.
pub fn run_task_operation(plan: &ExecutionPlan) -> String {
    format!("ai.run-task:{:x}", plan.fingerprint)
}

impl AgentTools {
    pub fn new(model: &str) -> Self {
        static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Self {
            model: model.to_owned(),
            run: RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1,
            ..Self::default()
        }
    }

    /// Call state for a caller other than an agent run (queries).
    pub(crate) fn for_caller(cx: crate::access::CallContext) -> Self {
        Self {
            caller: Some(cx),
            ..Self::default()
        }
    }

    /// Check later calls as `cx` (a session other than an agent run's).
    pub(crate) fn set_caller(&mut self, cx: crate::access::CallContext) {
        self.caller = Some(cx);
    }

    /// The caller every tool call of this run is checked as. Built by the
    /// AI host; nothing the model sends can change it.
    pub fn context(&self) -> crate::access::CallContext {
        if let Some(cx) = &self.caller {
            return cx.clone();
        }
        let (provider, model) = self.model.split_once('/').unwrap_or(("", &self.model));
        let cx = crate::access::CallContext::new(
            crate::access::Caller::Agent {
                run: self.run,
                provider: provider.to_owned(),
                model: model.to_owned(),
            },
            crate::access::CancelToken::new(),
            crate::access::Deadline::NONE,
        )
        .with_route_endpoint(&self.endpoint);
        let cx = match &self.write_scope {
            Some(scope) => cx.with_write_scope(scope.clone()),
            None => cx,
        };
        match self.session {
            Some(binding) => cx.in_agent_session(binding),
            None => cx,
        }
    }

    /// The endpoint the run's requests go to (set by the AI host before
    /// every step; nothing the model sends can change it).
    pub fn set_endpoint(&mut self, endpoint: &str) {
        if self.endpoint != endpoint {
            endpoint.clone_into(&mut self.endpoint);
        }
    }

    /// Make this run read-only (set by the AI host at start; nothing the
    /// model sends can change it).
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// Limit this run's state-changing calls to `scope` (set by the AI
    /// host from the run's ownership; nothing the model sends changes it).
    pub fn set_write_scope(&mut self, scope: Option<Vec<std::path::PathBuf>>) {
        self.write_scope = scope;
    }

    /// What this run's context was built from.
    pub fn revisions(&self) -> &crate::agent_revisions::RevisionVector {
        &self.revisions
    }

    pub(crate) fn revisions_mut(&mut self) -> &mut crate::agent_revisions::RevisionVector {
        &mut self.revisions
    }

    /// Read the files of its own applied proposals into the vector.
    pub(crate) fn absorb_applied(&mut self, ide: &Ide) {
        if self.applied.is_empty() {
            return;
        }
        let Some(root) = ide.workspace().map(|w| w.root().to_path_buf()) else {
            return;
        };
        for rel in std::mem::take(&mut self.applied) {
            if let Some(full) = crate::agent_ownership::resolve(&root.join(rel)) {
                ide.agent_note_file(&mut self.revisions, &full);
            }
        }
    }

    pub(crate) fn pend_wait(&mut self, call: u64, wait: crate::tool_waits::Wait) {
        self.pending.insert(call, Pending::Wait(Box::new(wait)));
    }

    pub fn write_scope(&self) -> Option<&[std::path::PathBuf]> {
        self.write_scope.as_deref()
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    /// This run's id, as its agent caller carries it.
    pub fn run(&self) -> u64 {
        self.run
    }

    /// For the AI host: this run works in agent session `binding` (or no
    /// longer does). Every tool call is then held to the charter; the
    /// session must belong to this run, or every call is refused.
    pub fn bind_agent_session(&mut self, binding: Option<crate::access::AgentBinding>) {
        self.session = binding;
    }

    /// The agent session this run's calls are made in, if any.
    pub fn agent_binding(&self) -> Option<crate::access::AgentBinding> {
        self.session
    }

    /// Calls still in flight (tests and diagnostics).
    #[doc(hidden)]
    pub fn pending_calls(&self) -> usize {
        self.pending.len()
    }

    /// The proposal waiting for the user's review, if any.
    pub fn proposal_for_review(&self) -> Option<(u64, &EditProposal)> {
        self.pending.iter().find_map(|(call, p)| match p {
            Pending::Proposal(proposal) => Some((*call, proposal.as_ref())),
            _ => None,
        })
    }

    /// The user applied (`Ok`, with the changed files) or rejected
    /// (`Err`, with why) proposal `call`. The model is told which.
    pub fn resolve_proposal(&mut self, call: u64, outcome: Result<Vec<String>, String>) {
        if !matches!(self.pending.get(&call), Some(Pending::Proposal(_))) {
            return;
        }
        self.pending.remove(&call);
        let output = match outcome {
            Ok(files) => ToolOutput {
                content: {
                    self.applied.extend(files.iter().cloned());
                    format!(
                        "The user applied the proposal. Changed: {}",
                        files.join(", ")
                    )
                },
                items: files.len(),
                files,
                ..ToolOutput::default()
            },
            Err(reason) => ToolOutput {
                content: format!("The user rejected the proposal: {reason}"),
                ..ToolOutput::default()
            },
        };
        self.finished.insert(call, Ok(output));
    }

    /// Files read so far with the revision each was shared at, as full
    /// paths under `root`.
    pub fn shared(&self, root: &Path) -> Vec<(PathBuf, u64)> {
        self.read
            .iter()
            .map(|(path, revision)| (root.join(path), *revision))
            .collect()
    }
}

/// The core and one run's tool state, as the agent's host.
pub struct ToolSession<'a> {
    pub ide: &'a mut Ide,
    pub tools: &'a mut AgentTools,
}

impl ToolSession<'_> {
    fn start_registered(
        &mut self,
        call: u64,
        input: &ToolInput,
        limits: &ToolLimits,
        approved: Option<&ExecutionPlan>,
        caller: &crate::access::Caller,
        now: Instant,
    ) -> Result<ToolStart, ToolError> {
        use crate::capabilities::{CapabilityHandler, NativeCapability};
        if matches!(caller, crate::access::Caller::Agent { .. }) {
            self.ide.sharing_allowed().map_err(unavailable)?;
        }
        let entry = self
            .ide
            .capabilities
            .registry
            .get(&input.tool)
            .ok_or_else(|| {
                ToolError::new(
                    ToolErrorKind::Unavailable,
                    format!("`{}` is no longer registered", input.tool),
                )
            })?;
        let class = entry.descriptor.class;
        if self.tools.read_only
            && !matches!(
                class,
                crate::access::AccessClass::Query(_) | crate::access::AccessClass::Event
            )
        {
            return Err(ToolError::new(
                ToolErrorKind::Denied,
                "this agent run is read-only: it may look but not change anything",
            ));
        }
        let CapabilityHandler::Native(NativeCapability::Query { start, .. }) = entry.handler else {
            return Err(ToolError::new(
                ToolErrorKind::Unavailable,
                format!("`{}` cannot be called", input.tool),
            ));
        };
        // An agent session operation's handler runs the access check with
        // its operation class against the charter (and is refused outside
        // an agent session); every other entry is checked here.
        if !crate::agent_debug_tools::is_agent_tool(&input.tool) {
            self.check_tool(class, approved, &input.tool)?;
        }
        self.ide.capabilities.admit(caller, now)?;
        start(self, call, input, limits, approved)
    }

    /// Finish call `call` later with `poll` (for registered handlers).
    pub fn pend(&mut self, call: u64, poll: crate::capabilities::PollFn) {
        self.tools.pending.insert(call, Pending::Native(poll));
    }

    /// Whether this is call `call`'s handler running again after its wait:
    /// the call is admitted, and it answers now.
    pub(crate) fn resumed(&self, call: u64) -> bool {
        self.tools.resumed == Some(call)
    }
}

impl ToolSession<'_> {
    /// The access check for one tool call, as this run.
    fn check_tool(
        &mut self,
        class: crate::access::AccessClass,
        approved: Option<&ExecutionPlan>,
        tool: &str,
    ) -> Result<(), ToolError> {
        use crate::access::{AccessClass, Request, reason};
        let cx = self.tools.context();
        let request = Request::new(class);
        let decided = if cx.agent_session().is_some() {
            // In an agent session every tool, `sorite.run_task` included,
            // is admitted only through the charter (amendment 3); a
            // per-run approval does not stand in for it.
            self.ide.agent_call(&cx, request, tool)
        } else if matches!(class, AccessClass::Privileged(_)) {
            let Some(plan) = approved else {
                return Err(ToolError::new(
                    ToolErrorKind::Denied,
                    "a task runs only after the user approves it",
                ));
            };
            // An approved plan exists only after the user approved it in
            // the agent's approval step (the AI host's user path); it is
            // turned into a one-use confirmation of exactly that plan for
            // this run. Trust for the task's own folder is checked when
            // the task starts.
            let operation = run_task_operation(plan);
            let token = self.ide.confirm_for_user(&cx, &operation, None);
            self.ide
                .check_confirmed(&cx, request, &operation, Some(token))
        } else {
            self.ide.check(&cx, request)
        };
        decided
            .map(|_| ())
            .map_err(|e| ToolError::new(ToolErrorKind::Denied, reason(&e)))
    }
}

impl std::fmt::Debug for ToolSession<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolSession")
            .field("tools", &self.tools)
            .finish()
    }
}

impl AiHost for ToolSession<'_> {
    fn ai_scope(&self) -> Option<WorkspaceScope> {
        self.ide.ai_scope()
    }

    fn sharing_allowed(&self) -> Result<(), HostError> {
        self.ide.sharing_allowed()
    }

    fn ai_context(&self, request: &ContextRequest) -> Result<ContextItem, HostError> {
        self.ide.ai_context(request)
    }
}

fn unavailable(err: HostError) -> ToolError {
    match err {
        HostError::Denied(m) => ToolError::new(ToolErrorKind::Denied, m),
        other => ToolError::new(ToolErrorKind::Unavailable, other.to_string()),
    }
}

/// Keep at most `max` bytes, at a line boundary where possible.
fn bounded(mut text: String, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    if let Some(newline) = text[..end].rfind('\n') {
        end = newline + 1;
    }
    text.truncate(end);
    (text, true)
}

impl ToolSession<'_> {
    fn root(&self) -> Result<PathBuf, ToolError> {
        self.ide
            .workspace()
            .map(|w| w.root().to_path_buf())
            .ok_or_else(|| ToolError::new(ToolErrorKind::Unavailable, "no folder is open"))
    }

    /// Remember evidence the run consumed (AW-012).
    fn note_evidence(&mut self, kind: EvidenceKind, file: Option<&Path>, generation: Option<u64>) {
        self.ide
            .agent_note_evidence(&mut self.tools.revisions, kind, file, generation);
    }

    fn read_range(
        &mut self,
        path: &str,
        start: u32,
        end: u32,
        limits: &ToolLimits,
    ) -> Result<ToolOutput, ToolError> {
        let root = self.root()?;
        let item = self
            .ide
            .ai_context(&ContextRequest::File {
                path: root.join(path),
            })
            .map_err(unavailable)?;
        let total = u32::try_from(item.text.lines().count()).unwrap_or(u32::MAX);
        let max_items = u32::try_from(limits.max_items).unwrap_or(u32::MAX);
        let last = end.min(total).min(start.saturating_add(max_items) - 1);
        let mut text = format!(
            "{path} (revision {}, lines {start}-{last} of {total})\n",
            item.revision
        );
        if start > total {
            text.push_str("(past the end of the file)\n");
        }
        for (index, line) in item.text.lines().enumerate() {
            let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
            if number < start {
                continue;
            }
            if number > last {
                break;
            }
            let _ = writeln!(text, "{number}: {line}");
        }
        let (content, cut) = bounded(text, limits.max_output_bytes);
        self.tools.read.insert(path.to_owned(), item.revision);
        if let Some(full) = crate::agent_ownership::resolve(&root.join(path)) {
            self.ide.agent_note_file(&mut self.tools.revisions, &full);
        }
        Ok(ToolOutput {
            content,
            items: usize::try_from(last.saturating_sub(start) + 1).unwrap_or(0),
            truncated: cut || end > last,
            files: vec![path.to_owned()],
            debugger: None,
        })
    }

    /// Prepare a listing or search for the scan pool: everything it needs
    /// is captured here (folder, exclusions, the sharing decisions, open
    /// documents as edited), so the worker touches no editor state.
    fn scan_job(
        &self,
        folder: Option<&str>,
        mode: ScanMode,
        limits: &ToolLimits,
    ) -> Result<ScanJob, ToolError> {
        let root = self.root()?;
        let files_fs = WorkspaceFs::open(&root)
            .map_err(|e| ToolError::new(ToolErrorKind::Unavailable, e.to_string()))?;
        let start = match folder.filter(|f| !f.is_empty() && *f != ".") {
            Some(f) => files_fs.relative(Path::new(f)).map_err(|_| {
                ToolError::new(
                    ToolErrorKind::Denied,
                    "outside the workspace (or a link that leads outside it)",
                )
            })?,
            None => RelPath::default(),
        };
        // As the folder is really spelled, where letter case does not
        // matter: what is excluded below it is compared by name.
        let real_root = crate::workspace::canonicalize(&root).unwrap_or_else(|_| root.clone());
        let start = crate::workspace::canonicalize(&files_fs.join(&start))
            .ok()
            .and_then(|real| files_fs.relative(real.strip_prefix(&real_root).ok()?).ok())
            .unwrap_or(start);
        let personal = self.ide.personal_folders();
        if personal.hold(&files_fs.join(&start)) || personal.hold(&start.below(&real_root)) {
            return Err(ToolError::new(
                ToolErrorKind::Denied,
                "a personal folder stays on this computer",
            ));
        }
        let sharing = self
            .ide
            .scope_check(Permission::ExternalSharing)
            .ok_or_else(|| ToolError::new(ToolErrorKind::Unavailable, "no folder is open"))?;
        if sharing.allows_path(&files_fs.join(&start)).is_err() {
            return Err(ToolError::new(
                ToolErrorKind::Denied,
                "sharing this folder with external services is turned off",
            ));
        }
        let exclusions = self.ide.exclusions().clone();
        let open = match &mode {
            // Searched as edited: rope snapshots share structure with the
            // live documents, nothing is copied here.
            ScanMode::Search { .. } => self
                .ide
                .documents()
                .filter_map(|d| {
                    files_fs
                        .relative(&d.path)
                        .ok()
                        .map(|rel| (rel.display(), d.text.rope().clone()))
                })
                .collect(),
            ScanMode::List | ScanMode::Lines(_) | ScanMode::Outline(_) => BTreeMap::new(),
        };
        let index = match &mode {
            ScanMode::Search { query } => self.ide.text_query(&crate::search_job::SearchQuery {
                case_sensitive: true,
                ..crate::search_job::SearchQuery::literal(query)
            }),
            ScanMode::List | ScanMode::Lines(_) | ScanMode::Outline(_) => None,
        };
        Ok(ScanJob {
            index,
            real_root,
            personal,
            root,
            start,
            exclusions,
            sharing,
            exclude: self
                .ide
                .settings()
                .ai
                .as_ref()
                .map(|ai| ai.exclude.clone())
                .unwrap_or_default(),
            open,
            mode,
            limits: *limits,
            deadline: Instant::now() + limits.timeout,
            cancel: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Start a listing or search on the scan pool; the result arrives
    /// through [`ToolHost::poll_tool`].
    fn start_scan(
        &mut self,
        call: u64,
        folder: Option<&str>,
        mode: ScanMode,
        limits: &ToolLimits,
    ) -> Result<ToolStart, ToolError> {
        let job = self.scan_job(folder, mode, limits)?;
        self.ide
            .start_agent_scan(call, job)
            .map_err(|e| ToolError::new(ToolErrorKind::Unavailable, e.to_string()))?;
        self.tools.pending.insert(call, Pending::Scan);
        Ok(ToolStart::Pending)
    }

    fn locations(
        &mut self,
        call: u64,
        input: &ToolInput,
        limits: &ToolLimits,
        references: bool,
    ) -> Result<ToolStart, ToolError> {
        let SymbolPosition { path, line, column } = input.typed()?;
        let id = self.open_document(&path)?;
        let start: crate::capabilities::StartFn = if references {
            start_references
        } else {
            start_definitions
        };
        if let Some(waiting) = self.wait_until_fresh(call, id, input, limits, start) {
            return Ok(waiting);
        }
        let doc = self
            .ide
            .document(id)
            .ok_or_else(|| ToolError::new(ToolErrorKind::Unavailable, "the document closed"))?;
        let line_index = usize::try_from(line - 1).unwrap_or(usize::MAX);
        if line_index >= doc.text.len_lines() {
            return Err(ToolError::new(
                ToolErrorKind::InvalidInput,
                "line is past the end",
            ));
        }
        let start = doc.text.line_to_char(line_index);
        let length = doc.text.line(line_index).map_or(0, |l| l.len_chars());
        let column = usize::try_from(column - 1)
            .unwrap_or(usize::MAX)
            .min(length);
        let position = doc.text.char_to_utf16(start + column);
        let partial = self.still_loading(id);
        let epoch = self.ide.ready_epoch_of(id);
        self.ide
            .request_tool_locations(id, position, references, call)
            .map_err(|e| ToolError::new(ToolErrorKind::Unavailable, e))?;
        self.tools.pending.insert(
            call,
            Pending::Locations {
                references,
                doc: id,
                partial,
                epoch,
            },
        );
        Ok(ToolStart::Pending)
    }

    /// Why an answer about `doc` could leave things out now: its language
    /// server is starting, still reads the project, or does not say.
    fn still_loading(&self, doc: crate::documents::DocumentId) -> Option<String> {
        let state = self.ide.analysis_state(doc);
        let unsure = state.phase == SemanticPhase::Unverified;
        (!state.settled || unsure).then_some(state.text)
    }

    /// The locations that may be shown, before their lines are read.
    fn found_locations(
        &self,
        items: Vec<LocationItem>,
        references: bool,
        partial: Option<String>,
        complete: bool,
        limits: &ToolLimits,
    ) -> FoundLocations {
        let root = self.ide.workspace().map(|w| w.root().to_path_buf());
        let mut found = FoundLocations {
            rows: Vec::new(),
            references,
            outside: 0,
            more: false,
            partial,
            complete,
        };
        for item in items {
            let shown = root
                .as_deref()
                .and_then(|r| item.path.strip_prefix(r).ok())
                .map(|p| {
                    p.components()
                        .map(|c| c.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/")
                });
            let Some(shown) = shown.filter(|s| {
                self.ide.share_path(&item.path).is_ok() && self.ide.ai_exclusion(s).is_none()
            }) else {
                found.outside += 1;
                continue;
            };
            if found.rows.len() >= limits.max_items {
                found.more = true;
                continue;
            }
            found.rows.push(FoundLocation {
                path: shown,
                line: item.position.line,
                column: item.position.character,
                text: item.preview,
            });
        }
        found
    }

    fn diagnostics(
        &self,
        path: Option<&str>,
        limits: &ToolLimits,
    ) -> Result<ToolOutput, ToolError> {
        let (text, unavailable_reason) = match self
            .ide
            .ai_context(&ContextRequest::Diagnostics { document: None })
        {
            Ok(item) => (item.text, None),
            Err(HostError::Unavailable(reason)) if reason == crate::ai_host::NO_PROBLEMS => {
                (String::new(), None)
            }
            Err(HostError::Unavailable(reason)) => (String::new(), Some(reason)),
            Err(err) => return Err(unavailable(err)),
        };
        let lines: Vec<&str> = text
            .lines()
            .filter(|l| path.is_none_or(|p| l.starts_with(&format!("{p}:"))))
            .take(limits.max_items)
            .collect();
        // "No problems" only where something checked: a file that is not
        // open has not been checked by its language server (P4-034A
        // dogfooding found this answer misleading).
        let open = path.and_then(|p| {
            let full = self.root().ok()?.join(p);
            self.ide.documents().find(|d| d.path == full)
        });
        let unchecked = open.is_some_and(|d| {
            d.diagnostics_freshness == crate::documents::DiagnosticsFreshness::None
        });
        let gap = open.and_then(|d| self.ide.save_check_gap(d.id));
        let body = match (lines.is_empty(), unavailable_reason, path) {
            (false, _, _) => match gap {
                Some(gap) => format!("{}\nNote: {gap}", lines.join("\n")),
                None => lines.join("\n"),
            },
            (true, Some(reason), _) => format!("Diagnostics are not available: {reason}"),
            (true, None, Some(p)) if open.is_none() => format!(
                "No problems are known for {p}, but it has not been checked: it is not open, so its language server has not analysed it (open it with sorite.open_for_analysis). Only task and analysis results would show here."
            ),
            (true, None, Some(p)) if unchecked => format!(
                "No problems are known for {p}, but its current text has not been checked yet: {}.",
                open.map_or_else(String::new, |d| self.ide.analysis_state(d.id).text)
            ),
            (true, None, Some(p)) if gap.is_some() => {
                format!(
                    "No problems are known for {p}, but {}",
                    gap.unwrap_or_default()
                )
            }
            (true, None, _) => "No problems.".to_owned(),
        };
        let (content, cut) = bounded(body, limits.max_output_bytes);
        Ok(ToolOutput {
            content,
            items: lines.len(),
            truncated: cut,
            files: Vec::new(),
            debugger: None,
        })
    }

    fn project_info(
        &self,
        asked: &ide_ai::tools::ProjectsInput,
        limits: &ToolLimits,
    ) -> Result<ToolOutput, ToolError> {
        use crate::ai_host::ProjectsAnswer;
        let (mut text, whole, only, part) = match self.ide.projects_for_tools(asked) {
            Ok(ProjectsAnswer::Summary(text)) => return Ok(projects_output(text, limits)),
            Ok(ProjectsAnswer::All(text)) => (text, true, None, Vec::new()),
            Ok(ProjectsAnswer::One { id, part, text }) => (text, false, Some(id), part),
            // What was asked about is not known; without a question about
            // one project the tasks can still be named.
            Err(HostError::Unavailable(reason)) if asked.project.is_none() && !asked.summary => {
                (format!("Projects: {reason}\n"), false, None, Vec::new())
            }
            Err(err) => return Err(unavailable(err)),
        };
        text.push_str("\nTasks sorite.run_task accepts (build, check and test only):\n");
        let mut listed = 0;
        for task in self.ide.task_configs() {
            if runnable(task.action)
                && (only.is_none() || task.project == only)
                && crate::ai_host::task_in_part(&part, task)
            {
                listed += 1;
                let _ = writeln!(
                    text,
                    "- {} ({}): {}",
                    task.id,
                    task.action.label(),
                    task.label
                );
            }
        }
        if listed == 0 {
            text.push_str("(none configured)\n");
        }
        // A list cut in the middle hides projects: rather all of them in
        // short, and how to ask for one.
        if whole && text.len() > limits.max_output_bytes {
            let model = self.ide.project_model();
            let mut short = String::from(
                "Too much for one answer, so one line for each project. Ask with `project` for its targets and tasks.\n",
            );
            short.push_str(&self.ide.project_summary_text(&model));
            return Ok(projects_output(short, limits));
        }
        let mut out = projects_output(text, limits);
        out.items = listed;
        Ok(out)
    }

    fn task_results(&self, limits: &ToolLimits) -> Result<ToolOutput, ToolError> {
        let mut text = String::new();
        let mut listed = 0;
        let mut runs = self.ide.task_runs();
        runs.reverse();
        for run in runs.iter().filter(|r| r.state.is_finished()) {
            if listed >= 3 {
                break;
            }
            let Some(snapshot) = self.ide.task_result_snapshot(run.id) else {
                continue;
            };
            if self
                .ide
                .workspace()
                .is_none_or(|w| w.root() != snapshot.workspace)
            {
                continue;
            }
            listed += 1;
            text.push_str(&snapshot.to_text());
            text.push('\n');
        }
        if listed == 0 {
            text.push_str("No finished task runs.\n");
        }
        let (content, cut) = bounded(text, limits.max_output_bytes);
        Ok(ToolOutput {
            content,
            items: listed,
            truncated: cut,
            files: Vec::new(),
            debugger: None,
        })
    }

    fn debugger_snapshot(&self, limits: &ToolLimits) -> Result<ToolOutput, ToolError> {
        let item = self
            .ide
            .ai_context(&ContextRequest::DebugSnapshot)
            .map_err(unavailable)?;
        let (content, cut) = bounded(item.text, limits.max_output_bytes);
        Ok(ToolOutput {
            content,
            items: 1,
            truncated: cut,
            files: Vec::new(),
            debugger: Some(item.revision),
        })
    }

    fn propose(
        &mut self,
        call: u64,
        plan: &ide_ai::edit::EditPlan,
    ) -> Result<ToolStart, ToolError> {
        self.propose_with(call, plan, Vec::new())
    }

    /// [`Self::propose`] with `first` put before the plan's evidence (an
    /// agent session's diagnosis, AG-009).
    pub(crate) fn propose_with(
        &mut self,
        call: u64,
        plan: &ide_ai::edit::EditPlan,
        first: Vec<String>,
    ) -> Result<ToolStart, ToolError> {
        let root = self.root()?;
        let shared = self.tools.shared(&root);
        let mut proposal = self
            .ide
            .proposal_from_plan("Agent proposal", &self.tools.model, plan, &shared)
            .map_err(|problems| ToolError::new(ToolErrorKind::InvalidInput, problems.join("; ")))?;
        if !first.is_empty() {
            let mut evidence = first;
            evidence.append(&mut proposal.evidence);
            proposal.evidence = evidence;
        }
        self.tools
            .pending
            .insert(call, Pending::Proposal(Box::new(proposal)));
        Ok(ToolStart::Pending)
    }
}

fn projects_output(text: String, limits: &ToolLimits) -> ToolOutput {
    let items = text.lines().count();
    let (content, cut) = bounded(text, limits.max_output_bytes);
    ToolOutput {
        content,
        items,
        truncated: cut,
        files: Vec::new(),
        debugger: None,
    }
}

/// Tasks an agent may ask to run.
pub(crate) fn runnable(action: TaskAction) -> bool {
    matches!(
        action,
        TaskAction::Build | TaskAction::Check | TaskAction::Test
    )
}

/// What a task would run, for the approval prompt. Environment values are
/// never shown, only names.
fn describe(config: &TaskConfig) -> Vec<String> {
    let mut details = Vec::new();
    match &config.command {
        TaskCommand::Provider {
            provider,
            project,
            task,
        } => details.push(format!(
            "{provider} task `{task}` of project {project} (command resolved by the provider)"
        )),
        TaskCommand::Custom { program, args } => {
            details.push(format!("custom command: {program} {}", args.join(" ")));
        }
        // Never in the task list: a run configuration of the person's.
        TaskCommand::Service { service, .. } => {
            details.push(format!("a command of the service {service}"));
        }
    }
    if !config.extra_args.is_empty() {
        details.push(format!("extra arguments: {}", config.extra_args.join(" ")));
    }
    details.push(format!(
        "folder: {}",
        config
            .cwd
            .as_deref()
            .map_or_else(|| "the default".into(), |p| p.display().to_string())
    ));
    if !config.env.is_empty() {
        let names: Vec<&str> = config.env.iter().map(|v| v.name.as_str()).collect();
        details.push(format!("environment variables set: {}", names.join(", ")));
    }
    details
}

/// Changes whenever anything that decides what runs changes (values of
/// environment variables included, though they are not shown).
fn config_fingerprint(config: &TaskConfig) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    config.id.0.hash(&mut hasher);
    format!("{:?}", config.action).hash(&mut hasher);
    format!("{:?}", config.command).hash(&mut hasher);
    config.extra_args.hash(&mut hasher);
    config.cwd.hash(&mut hasher);
    for var in &config.env {
        var.name.hash(&mut hasher);
        var.value.hash(&mut hasher);
    }
    hasher.finish()
}

impl ToolHost for ToolSession<'_> {
    /// Through the capability registry: the entry the call names, its
    /// registered class in the access check, the caller's limits, then
    /// the entry's handler.
    fn start_tool(
        &mut self,
        call: u64,
        input: &ToolInput,
        limits: &ToolLimits,
        approved: Option<&ExecutionPlan>,
    ) -> Result<ToolStart, ToolError> {
        // The run's own applied proposals are what it now knows.
        self.tools.absorb_applied(self.ide);
        let now = Instant::now();
        let caller = self.tools.context().origin().clone();
        let result = self
            .start_registered(call, input, limits, approved, &caller, now)
            .map(|started| match started {
                // Every result is bounded by its entry, and marked when cut.
                ToolStart::Done(output) => {
                    ToolStart::Done(crate::capabilities::bound(output, limits.max_output_bytes))
                }
                pending => pending,
            });
        match &result {
            Ok(ToolStart::Done(output)) => {
                let output = Ok(output.clone());
                self.ide
                    .capabilities
                    .record(&input.tool, &caller, now, &output);
            }
            Ok(ToolStart::Pending) => {
                self.ide.capabilities.started_pending(&caller);
                self.tools.started.insert(call, (input.tool.clone(), now));
            }
            Err(err) => {
                let err = Err(err.clone());
                self.ide
                    .capabilities
                    .record(&input.tool, &caller, now, &err);
            }
        }
        result
    }

    fn poll_tool(&mut self, call: u64) -> Option<Result<ToolOutput, ToolError>> {
        let mut result = self.poll_pending(call)?;
        if let Some((id, started)) = self.tools.started.remove(&call) {
            if let (Ok(output), Some(entry)) =
                (&mut result, self.ide.capabilities.registry.get(&id))
            {
                let max =
                    crate::capabilities::tool_limits(&entry.descriptor.limits).max_output_bytes;
                *output = crate::capabilities::bound(std::mem::take(output), max);
            }
            let caller = self.tools.context().origin().clone();
            let state = &mut self.ide.capabilities;
            state.finished_pending(&caller);
            state.record(&id, &caller, started, &result);
        }
        Some(result)
    }

    fn cancel_tool(&mut self, call: u64) {
        self.cancel_pending(call);
        if self.tools.started.remove(&call).is_some() {
            let caller = self.tools.context().origin().clone();
            self.ide.capabilities.finished_pending(&caller);
        }
    }

    fn plan_execution(&self, input: &ToolInput) -> Result<ExecutionPlan, ToolError> {
        self.plan_task(input)
    }

    fn guidance_digest(&self, path: &std::path::Path) -> Result<String, ide_ai::host::HostError> {
        self.ide.run_file_digest(path)
    }
}

impl ToolSession<'_> {
    fn poll_pending(&mut self, call: u64) -> Option<Result<ToolOutput, ToolError>> {
        if let Some(result) = self.tools.finished.remove(&call) {
            return Some(result);
        }
        match self.tools.pending.get_mut(&call)? {
            Pending::Locations {
                references,
                doc,
                partial,
                epoch,
            } => {
                let (references, doc, partial) = (*references, *doc, partial.clone());
                let epoch = *epoch;
                let result = self.ide.take_tool_locations(call)?;
                self.tools.pending.remove(&call);
                let now = self.ide.ready_epoch_of(doc);
                let partial = partial.or_else(|| self.still_loading(doc)).or_else(|| {
                    (epoch != now).then(|| {
                        "the language server read the project again meanwhile; ask again".into()
                    })
                });
                let partial =
                    partial.or_else(|| references.then(|| self.ide.leaves_out_note(doc)).flatten());
                let complete = epoch.is_some() && partial.is_none();
                let id = if references {
                    "sorite.references"
                } else {
                    "sorite.definitions"
                };
                let limits = self
                    .ide
                    .capabilities
                    .registry
                    .get(id)
                    .map(|c| crate::capabilities::tool_limits(&c.descriptor.limits))
                    .unwrap_or_else(|| ide_ai::tools::limits(1024, 16 * 1024, 50, 10));
                let found = match result {
                    Ok(items) => {
                        self.found_locations(items, references, partial, complete, &limits)
                    }
                    Err(e) => {
                        let kind = if e.starts_with("stale") || e.starts_with("cancelled") {
                            ToolErrorKind::Stale
                        } else {
                            ToolErrorKind::Failed
                        };
                        return Some(Err(ToolError::new(kind, e)));
                    }
                };
                // The lines of files that are not open are read on the scan
                // pool; when it is busy, their places alone are the answer.
                if found.rows.iter().any(|row| row.text.is_none())
                    && self
                        .start_scan(call, None, ScanMode::Lines(found.clone()), &limits)
                        .is_ok()
                {
                    return None;
                }
                Some(Ok(found.output(&limits)))
            }
            Pending::Proposal(_) => None,
            Pending::Outline { doc, revision } => {
                let (doc, revision) = (*doc, *revision);
                let result = self.outline_result(doc, revision)?;
                self.tools.pending.remove(&call);
                Some(result)
            }
            Pending::Symbols { generation } => {
                let generation = *generation;
                let result = self.symbols_result(generation)?;
                self.tools.pending.remove(&call);
                Some(result)
            }
            Pending::Indexed(lookup, settled) => {
                let result = indexed_result(self.ide, lookup, *settled)?;
                self.tools.pending.remove(&call);
                Some(result)
            }
            Pending::Wait(wait) => {
                if wait.revoked(self.ide) {
                    self.tools.pending.remove(&call);
                    return Some(Err(ToolError::new(
                        ToolErrorKind::Denied,
                        "the agent session was interrupted or ended while the call waited",
                    )));
                }
                if Instant::now() < wait.until && !wait.what.arrived(self.ide) {
                    return None;
                }
                let Some(Pending::Wait(wait)) = self.tools.pending.remove(&call) else {
                    return None;
                };
                let mut wait = wait;
                if let Some(why) = wait.what.unverified(self.ide) {
                    return Some(Err(ToolError::new(ToolErrorKind::Unavailable, why)));
                }
                // The answer is about the documents as they are now.
                let key = crate::capabilities::caller_key(self.tools.context().origin());
                self.ide.rebase_capability_call(call, &key, &wait.input);
                self.tools.resumed = Some(call);
                let answer = (wait.start)(self, call, &wait.input, &wait.limits, None);
                self.tools.resumed = None;
                match answer {
                    Ok(ToolStart::Pending) => None,
                    Ok(ToolStart::Done(output)) => Some(Ok(output)),
                    Err(err) => Some(Err(err)),
                }
            }
            Pending::Native(poll) => {
                let poll = *poll;
                let result = poll(self, call)?;
                self.tools.pending.remove(&call);
                Some(result)
            }
            Pending::Scan => {
                let result = self.ide.take_agent_scan(call)?;
                self.tools.pending.remove(&call);
                Some(result)
            }
            Pending::Task { run } => {
                let run = *run;
                let view = self.ide.task_run(run)?;
                if !view.state.is_finished() {
                    return None;
                }
                self.tools.pending.remove(&call);
                let snapshot = self.ide.task_result_snapshot(run)?;
                Some(Ok(ToolOutput {
                    content: snapshot.to_text(),
                    items: 1,
                    truncated: false,
                    files: Vec::new(),
                    debugger: None,
                }))
            }
        }
    }

    fn cancel_pending(&mut self, call: u64) {
        self.tools.finished.remove(&call);
        match self.tools.pending.remove(&call) {
            Some(Pending::Locations { .. }) => self.ide.cancel_tool_locations(call),
            Some(Pending::Task { run }) => self.ide.cancel_task(run),
            Some(Pending::Scan) => self.ide.cancel_agent_scan(call),
            Some(Pending::Symbols { generation }) => {
                if self
                    .ide
                    .workspace_symbols()
                    .is_some_and(|s| s.generation == generation)
                {
                    self.ide.clear_workspace_symbols();
                }
            }
            // Dropping the lookup stops its worker.
            Some(
                Pending::Proposal(_)
                | Pending::Outline { .. }
                | Pending::Native(_)
                | Pending::Indexed(..)
                | Pending::Wait(_),
            )
            | None => {}
        }
    }

    fn plan_task(&self, input: &ToolInput) -> Result<ExecutionPlan, ToolError> {
        let task: RunTask = input.typed()?;
        let config = self
            .ide
            .task_config(&TaskId(task.task_id.clone()))
            .ok_or_else(|| {
                ToolError::new(
                    ToolErrorKind::Unavailable,
                    format!("no configured task has the id `{}`", task.task_id),
                )
            })?;
        if !runnable(config.action) {
            return Err(ToolError::new(
                ToolErrorKind::Denied,
                format!(
                    "`{}` is a {} task; the agent may only run build, check and test tasks",
                    config.label,
                    config.action.label().to_lowercase()
                ),
            ));
        }
        self.ide
            .authorize(Permission::WorkspaceExecution)
            .map_err(|e| ToolError::new(ToolErrorKind::Denied, e))?;
        // The person's variables for the project belong to what is
        // approved: named in the question, and a change asks again.
        let mut shown = config.clone();
        self.ide
            .add_project_env(config.project.as_deref(), &mut shown.env)
            .map_err(|e| ToolError::new(ToolErrorKind::Denied, e))?;
        Ok(ExecutionPlan {
            task_id: config.id.0.clone(),
            label: config.label.clone(),
            details: describe(&shown),
            fingerprint: config_fingerprint(&shown),
            epoch: self.ide.permission_epoch(),
        })
    }
}

/// What a scan does.
#[derive(Debug, Clone)]
pub(crate) enum ScanMode {
    List,
    Search {
        query: String,
    },
    /// The source lines of locations in files that are not open.
    Lines(FoundLocations),
    /// The declarations of one file, read from its syntax.
    Outline(SyntaxOutline),
}

/// A file whose outline comes from Sorite's own parser: no language server
/// is started or waited for.
#[derive(Debug, Clone)]
pub(crate) struct SyntaxOutline {
    path: String,
    grammar: ide_languages::GrammarId,
    /// The text as edited, when the file is open.
    open: Option<ide_text::Rope>,
    /// Why no language server answered.
    why: String,
}

/// What a definition or reference question found, as far as it is shared.
#[derive(Debug, Clone)]
pub(crate) struct FoundLocations {
    rows: Vec<FoundLocation>,
    references: bool,
    /// Outside the workspace, ignored or not shared.
    outside: usize,
    /// More than the tool shows.
    more: bool,
    /// Why the language server may have left some out.
    partial: Option<String>,
    /// The server had read its project when it was asked and until it
    /// answered.
    complete: bool,
}

#[derive(Debug, Clone)]
struct FoundLocation {
    path: String,
    /// Both from 0.
    line: u32,
    column: u32,
    /// The line's text, once it is known.
    text: Option<String>,
}

impl FoundLocations {
    fn output(&self, limits: &ToolLimits) -> ToolOutput {
        let mut text = String::new();
        for row in &self.rows {
            let _ = write!(text, "{}:{}:{}", row.path, row.line + 1, row.column + 1);
            if let Some(line) = &row.text {
                let line: String = line.trim().chars().take(MAX_PREVIEW_CHARS).collect();
                let _ = write!(text, ": {line}");
            }
            text.push('\n');
        }
        if self.rows.is_empty() {
            text.push_str(if self.references {
                "No references found.\n"
            } else {
                "No definition found.\n"
            });
        }
        if self.outside > 0 {
            let _ = writeln!(
                text,
                "({} outside the workspace or ignored, not shown)",
                self.outside
            );
        }
        let (mut content, cut) = bounded(text, limits.max_output_bytes);
        if let Some(why) = &self.partial {
            let _ = writeln!(content, "(incomplete: {why})");
        } else if self.complete {
            content.push_str(
                "(authoritative as far as this language server goes: it had read the project it \
                 loaded. Uses in macros, in features that are off and in other targets can be \
                 missing)
",
            );
        }
        ToolOutput {
            content,
            items: self.rows.len(),
            truncated: cut || self.more,
            files: Vec::new(),
            debugger: None,
        }
    }
}

/// An agent listing or search, run on the background scan pool with
/// everything it needs captured up front. Bounded by entries visited
/// (folders and skipped entries included), depth, files, bytes read,
/// matches, output and the tool's deadline; cancellation is checked
/// between entries, between reads and every few hundred lines, matching
/// or not. Output is in name order, built as the walk goes, never by
/// collecting and sorting the folder.
#[derive(Debug)]
pub struct ScanJob {
    root: PathBuf,
    start: RelPath,
    /// The shared ignore service (scans skip ignored and excluded paths).
    exclusions: crate::exclusions::Exclusions,
    sharing: crate::trust::ScopeCheck,
    /// The user's `[ai] exclude` patterns.
    exclude: Vec<String>,
    personal: crate::guidance::PersonalFolders,
    /// `root` without links. Nothing below it is reached through one.
    real_root: PathBuf,
    /// Open documents by workspace-relative path, searched as edited.
    open: BTreeMap<String, ide_text::Rope>,
    /// Tells which unchanged files cannot hold the text, while the text
    /// index is on. The answer is the same without it.
    index: Option<crate::indexing::text::TextQuery>,
    mode: ScanMode,
    limits: ToolLimits,
    deadline: Instant,
    cancel: Arc<AtomicBool>,
}

impl ScanJob {
    pub(crate) fn cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }

    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed) || Instant::now() >= self.deadline
    }

    fn shareable(&self, files: &WorkspaceFs, rel: &RelPath) -> bool {
        let shown = rel.display();
        ide_ai::context::ignored_reason(&shown).is_none()
            && ide_ai::context::excluded_by(&self.exclude, &shown).is_none()
            && self.sharing.allows_path(&files.join(rel)).is_ok()
            && !self.personal.hold(&files.join(rel))
            && !self.personal.hold(&rel.below(&self.real_root))
    }

    /// Read the lines the locations have no text for, each file once. A
    /// file that cannot be read keeps its places without text.
    fn add_lines(&self, files: &WorkspaceFs, mut found: FoundLocations) -> ToolOutput {
        let mut wanted: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, row) in found.rows.iter().enumerate() {
            if row.text.is_none() {
                wanted.entry(row.path.clone()).or_default().push(index);
            }
        }
        let mut left = MAX_SEARCH_TOTAL_BYTES;
        for (path, rows) in wanted {
            if self.stopped() || left == 0 {
                break;
            }
            let Ok(rel) = files.relative(Path::new(&path)) else {
                continue;
            };
            if !self.shareable(files, &rel) {
                continue;
            }
            let limit = usize::try_from(MAX_LOCATION_FILE_BYTES.min(left)).unwrap_or(usize::MAX);
            let Ok(bytes) = files.read(&rel, limit, &|| self.stopped()) else {
                continue;
            };
            left -= bytes.len() as u64;
            let text = String::from_utf8_lossy(&bytes);
            let mut lines = text.lines().enumerate();
            let mut rows = rows;
            rows.sort_by_key(|r| found.rows[*r].line);
            let mut at: Option<(usize, &str)> = None;
            for row in rows {
                let line = found.rows[row].line as usize;
                if at.is_none_or(|(n, _)| n < line) {
                    at = lines.find(|(n, _)| *n == line);
                }
                if let Some((_, text)) = at.filter(|(n, _)| *n == line) {
                    found.rows[row].text = Some(text.to_owned());
                }
            }
        }
        found.output(&self.limits)
    }

    fn syntax_outline(
        &self,
        files: &WorkspaceFs,
        wanted: &SyntaxOutline,
    ) -> Result<ToolOutput, ToolError> {
        use crate::indexing::declarations::{MAX_DECLARATION_FILE, limits};
        let unavailable = |e: String| ToolError::new(ToolErrorKind::Unavailable, e);
        let rel = files
            .relative(Path::new(&wanted.path))
            .map_err(|e| unavailable(e.to_string()))?;
        if !self.shareable(files, &rel) {
            return Err(ToolError::new(
                ToolErrorKind::Denied,
                "the file is not shared with agents",
            ));
        }
        let text = match &wanted.open {
            Some(rope) => rope.to_string(),
            None => match files.read_text(&rel, MAX_DECLARATION_FILE, &|| self.stopped()) {
                Ok(Searched::Text(text)) => text,
                Ok(_) => return Err(unavailable("the file is not UTF-8 text".into())),
                Err(e) => return Err(unavailable(e.to_string())),
            },
        };
        let found = ide_languages::declarations::declarations(wanted.grammar, &text, &limits())
            .map_err(|e| unavailable(format!("its syntax could not be read: {e:?}")))?;
        if self.cancel.load(Ordering::Relaxed) {
            return Err(ToolError::new(ToolErrorKind::Stale, "cancelled"));
        }
        let mut out = format!(
            "declarations of {} from its syntax ({}; names, not meanings)\n",
            wanted.path, wanted.why
        );
        for d in &found.items {
            let place = d.container.as_deref().map(|c| format!(" in {c}"));
            let _ = writeln!(
                out,
                "{} {}{} :{}",
                d.kind.label(),
                d.name,
                place.unwrap_or_default(),
                d.line + 1
            );
        }
        if found.items.is_empty() {
            out.push_str("none found\n");
        }
        let (content, cut) = bounded(out, self.limits.max_output_bytes);
        Ok(ToolOutput {
            content,
            items: found.items.len(),
            truncated: cut || found.truncated,
            files: vec![wanted.path.clone()],
            debugger: None,
        })
    }

    pub(crate) fn run(&self) -> Result<ToolOutput, ToolError> {
        let files = WorkspaceFs::open(&self.root)
            .map_err(|e| ToolError::new(ToolErrorKind::Unavailable, e.to_string()))?;
        if let ScanMode::Lines(found) = &self.mode {
            let out = self.add_lines(&files, found.clone());
            return if self.cancel.load(Ordering::Relaxed) {
                Err(ToolError::new(ToolErrorKind::Stale, "cancelled"))
            } else {
                Ok(out)
            };
        }
        if let ScanMode::Outline(wanted) = &self.mode {
            return self.syntax_outline(&files, wanted);
        }
        let budget = WalkBudget {
            max_entries: MAX_WALK_ENTRIES,
            max_depth: MAX_WALK_DEPTH,
            max_dir_entries: MAX_WALK_ENTRIES,
        };
        let max_items = match self.mode {
            ScanMode::List => self.limits.max_items.min(MAX_WALK_FILES),
            ScanMode::Search { .. } | ScanMode::Lines(_) | ScanMode::Outline(_) => {
                self.limits.max_items
            }
        };
        let mut text = String::new();
        let mut items = 0usize;
        let mut files_seen = 0usize;
        let mut bytes_read = 0u64;
        let (mut too_large, mut other_text, mut unread) = (0usize, 0usize, 0usize);
        let mut limited: Option<std::borrow::Cow<'static, str>> = None;
        let prefilter = self.index.as_ref().and_then(|q| {
            crate::indexing::text::TextPrefilter::build(&q.store, &q.roots, &q.branches)
        });
        let stopped = || self.stopped();
        let stop = files
            .walk(&self.start, &budget, &stopped, &mut |rel, kind| {
                let name = rel
                    .file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default();
                match kind {
                    EntryKind::Dir => {
                        if self.exclusions.is_excluded_name(name.as_ref())
                            || name == ".git"
                            || !self.exclusions.visits(
                                crate::exclusions::Consumer::Scan,
                                &files.join(rel),
                                true,
                            )
                            || !self.shareable(&files, rel)
                        {
                            Visit::Skip
                        } else {
                            Visit::Continue
                        }
                    }
                    EntryKind::File => {
                        if !self.shareable(&files, rel)
                            || !self.exclusions.visits(
                                crate::exclusions::Consumer::Scan,
                                &files.join(rel),
                                false,
                            )
                        {
                            return Visit::Continue;
                        }
                        // What the text index rules out is not opened and
                        // does not count.
                        if let (ScanMode::Search { .. }, Some(filter)) = (&self.mode, &prefilter)
                            && let path = files.join(rel)
                            && path.to_str().is_some()
                            && let shown = rel.display()
                            && !self.open.contains_key(&shown)
                            && filter.skips(&self.root, &shown, &path)
                        {
                            return Visit::Continue;
                        }
                        files_seen += 1;
                        if files_seen > MAX_WALK_FILES {
                            limited = Some(match self.mode {
                                ScanMode::Search { .. } => format!(
                                    "stopped after {MAX_WALK_FILES} files, before {}; search the rest by `folder`",
                                    rel.display()
                                )
                                .into(),
                                _ => "more files not searched".into(),
                            });
                            return Visit::Stop;
                        }
                        match &self.mode {
                            ScanMode::Lines(_) | ScanMode::Outline(_) => return Visit::Stop,
                            ScanMode::List => {
                                if items >= max_items {
                                    limited = Some("more files not listed".into());
                                    return Visit::Stop;
                                }
                                if !text.is_empty() {
                                    text.push('\n');
                                }
                                text.push_str(&rel.display());
                                items += 1;
                            }
                            ScanMode::Search { query } => {
                                let shown = rel.display();
                                let flow = match self.open.get(&shown) {
                                    Some(rope) => self.search_lines(
                                        &shown,
                                        rope.lines().map(std::borrow::Cow::<str>::from),
                                        query,
                                        &mut text,
                                        &mut items,
                                        max_items,
                                    ),
                                    None => {
                                        if bytes_read >= MAX_SEARCH_TOTAL_BYTES {
                                            limited = Some(
                                                format!(
                                                    "stopped at the byte limit of {} MiB, before {shown}; search the rest by `folder`",
                                                    MAX_SEARCH_TOTAL_BYTES >> 20
                                                )
                                                .into(),
                                            );
                                            return Visit::Stop;
                                        }
                                        // The file's own limit, not what is left
                                        // of the total: a refusal then always
                                        // means that the file is too large.
                                        let limit = MAX_SEARCH_FILE_BYTES as usize;
                                        match files.read_text(rel, limit, &stopped) {
                                            Ok(Searched::Text(content)) => {
                                                bytes_read += content.len() as u64;
                                                self.search_lines(
                                                    &shown,
                                                    content.lines().map(std::borrow::Cow::from),
                                                    query,
                                                    &mut text,
                                                    &mut items,
                                                    max_items,
                                                )
                                            }
                                            Ok(Searched::Binary) => Visit::Continue,
                                            Ok(Searched::OtherText) => {
                                                other_text += 1;
                                                Visit::Continue
                                            }
                                            Err(AccessError::Cancelled) => Visit::Stop,
                                            Err(AccessError::TooLarge { .. }) => {
                                                too_large += 1;
                                                Visit::Continue
                                            }
                                            // Gone since it was listed: no
                                            // file to search.
                                            Err(AccessError::NotFound) => Visit::Continue,
                                            Err(_) => {
                                                unread += 1;
                                                Visit::Continue
                                            }
                                        }
                                    }
                                };
                                if matches!(flow, Visit::Stop) && !self.stopped() {
                                    limited = Some("more matches not shown".into());
                                }
                                return flow;
                            }
                        }
                        Visit::Continue
                    }
                }
            })
            .map_err(|e| match e {
                AccessError::NotFound => {
                    ToolError::new(ToolErrorKind::Unavailable, "the folder does not exist")
                }
                AccessError::Link | AccessError::Outside => ToolError::new(
                    ToolErrorKind::Denied,
                    "outside the workspace (or a link that leads outside it)",
                ),
                other => ToolError::new(ToolErrorKind::Unavailable, other.to_string()),
            })?;
        if self.cancel.load(Ordering::Relaxed) {
            return Err(ToolError::new(ToolErrorKind::Stale, "cancelled"));
        }
        let timed_out = Instant::now() >= self.deadline;
        let walked_out = stop.is_some() || limited.is_some() || timed_out;
        if let ScanMode::Search { .. } = self.mode
            && items == 0
        {
            text.push_str("No matches.");
        }
        if too_large > 0 {
            let _ = write!(
                text,
                "\n(files larger than {} KiB, not searched: {too_large})",
                MAX_SEARCH_FILE_BYTES >> 10
            );
        }
        if other_text > 0 {
            let _ = write!(
                text,
                "\n(files that are not UTF-8 text, not searched: {other_text})"
            );
        }
        if unread > 0 {
            let _ = write!(
                text,
                "\n(files that could not be read or changed meanwhile, not searched: {unread})"
            );
        }
        if walked_out {
            let why = if timed_out {
                "stopped at the time limit"
            } else {
                limited
                    .as_deref()
                    .unwrap_or("stopped at the listing limits")
            };
            text.push_str(&format!("\n({why})"));
        }
        text.push('\n');
        let (content, cut) = bounded(text, self.limits.max_output_bytes);
        Ok(ToolOutput {
            content,
            items,
            truncated: cut || walked_out,
            files: Vec::new(),
            debugger: None,
        })
    }

    /// Append matching lines; `Stop` when the match limit is reached, the
    /// output is full, or the scan was cancelled or ran out of time.
    fn search_lines<'a>(
        &self,
        shown: &str,
        lines: impl Iterator<Item = std::borrow::Cow<'a, str>>,
        query: &str,
        text: &mut String,
        items: &mut usize,
        max_items: usize,
    ) -> Visit {
        for (index, line) in lines.enumerate() {
            if index % 256 == 0 && self.stopped() {
                return Visit::Stop;
            }
            if line.contains(query) {
                if *items >= max_items || text.len() >= self.limits.max_output_bytes {
                    return Visit::Stop;
                }
                *items += 1;
                let preview: String = line.trim().chars().take(MAX_PREVIEW_CHARS).collect();
                let _ = writeln!(text, "{shown}:{}: {preview}", index + 1);
            }
        }
        Visit::Continue
    }
}

// ---- registered handlers (PF-009) ---------------------------------------------------
//
// Each built-in query and tool is one function, named in the capability
// table (`capability_handlers.rs`). They run on the owner thread and only
// start background work; nothing blocks on a service here.

fn done(result: Result<ToolOutput, ToolError>) -> Result<ToolStart, ToolError> {
    result.map(ToolStart::Done)
}

pub(crate) fn start_read_range(
    s: &mut ToolSession<'_>,
    _: u64,
    input: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let r: ReadRange = input.typed()?;
    done(s.read_range(&r.path, r.start_line, r.end_line, limits))
}

pub(crate) fn start_list_files(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let l: ListFiles = input.typed()?;
    s.start_scan(call, l.folder.as_deref(), ScanMode::List, limits)
}

pub(crate) fn start_search_text(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let q: SearchText = input.typed()?;
    s.start_scan(
        call,
        q.folder.as_deref(),
        ScanMode::Search { query: q.query },
        limits,
    )
}

pub(crate) fn start_definitions(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    s.locations(call, input, limits, false)
}

pub(crate) fn start_references(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    s.locations(call, input, limits, true)
}

pub(crate) fn start_diagnostics(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    use crate::tool_waits::WaitFor;
    let d: ide_ai::tools::DiagnosticsInput = input.typed()?;
    if let Some(full) = d.path.as_deref().and_then(|p| s.one_name(p)) {
        let cx = s.tools.context();
        s.ide.analysis_used(&cx, &full);
        let doc = s.ide.documents().find(|doc| doc.path == full).map(|d| d.id);
        if let Some(doc) = doc.filter(|_| !s.resumed(call)) {
            let refresh = s.ide.refresh_from_disk(doc);
            let what = if d.wait {
                WaitFor::Diagnosed {
                    doc,
                    refresh,
                    asked: 0,
                }
            } else {
                WaitFor::Fresh(refresh)
            };
            return Ok(s.wait_for(call, what, input, limits, start_diagnostics));
        }
    }
    let out = s.diagnostics(d.path.as_deref(), limits)?;
    let file = d
        .path
        .as_deref()
        .and_then(|p| s.root().ok().map(|r| r.join(p)))
        .and_then(|p| crate::agent_ownership::resolve(&p));
    s.note_evidence(EvidenceKind::Diagnostics, file.as_deref(), None);
    done(Ok(out))
}

pub(crate) fn start_project_info(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let asked: ide_ai::tools::ProjectsInput = input.typed()?;
    if asked.wait && !s.resumed(call) {
        // A change made a moment ago may not have been noticed yet, so the
        // report at hand cannot be told from a current one: read again.
        s.ide.rediscover_projects();
        s.ide.request_projects().map_err(|e| {
            ToolError::new(
                ToolErrorKind::Unavailable,
                format!("the projects cannot be read now: {e}"),
            )
        })?;
        let what = crate::tool_waits::WaitFor::Projects;
        return Ok(s.wait_for(call, what, input, limits, start_project_info));
    }
    let out = s.project_info(&asked, limits)?;
    s.note_evidence(EvidenceKind::Project, None, None);
    done(Ok(out))
}

pub(crate) fn start_task_results(
    s: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let out = s.task_results(limits)?;
    s.note_evidence(EvidenceKind::TaskResults, None, None);
    done(Ok(out))
}

pub(crate) fn start_debugger_snapshot(
    s: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let out = s.debugger_snapshot(limits)?;
    s.note_evidence(EvidenceKind::Debugger, None, out.debugger);
    done(Ok(out))
}

pub(crate) fn start_propose_edit(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let plan = ide_ai::edit::parse_edit_plan(&input.args.to_string())
        .map_err(|e| ToolError::new(ToolErrorKind::InvalidInput, e.to_string()))?;
    s.propose(call, &plan)
}

pub(crate) fn start_run_task(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    _: &ToolLimits,
    approved: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let Some(approved) = approved else {
        return Err(ToolError::new(
            ToolErrorKind::Denied,
            "a task runs only after the user approves it",
        ));
    };
    let current = s.plan_task(input)?;
    if current != *approved {
        return Err(ToolError::new(
            ToolErrorKind::Stale,
            "the task's configuration or the workspace trust changed after approval",
        ));
    }
    // A writer run's task runs only in the folders it owns (AW-012).
    if let Some(scope) = s.tools.write_scope() {
        let home = s.ide.task_affected_folder(&TaskId(current.task_id.clone()));
        if !home
            .as_ref()
            .is_some_and(|h| scope.iter().any(|f| h.starts_with(f)))
        {
            return Err(ToolError::new(
                ToolErrorKind::Denied,
                "the task runs outside the folders this agent run owns; the person can widen its scope",
            ));
        }
    }
    // Revalidate what the run read before it changes anything: a task
    // over files the person changed since is refused (AW-012).
    let stale = s.ide.agent_staleness(&[], s.tools.revisions());
    if stale.blocks_changes() {
        return Err(ToolError::new(
            ToolErrorKind::Stale,
            format!(
                "the workspace changed since this run read it ({}); read the changed files again first",
                stale.summary()
            ),
        ));
    }
    let run = s
        .ide
        .run_task(&TaskId(current.task_id.clone()))
        .map_err(|e| ToolError::new(ToolErrorKind::Failed, e))?;
    s.tools.pending.insert(call, Pending::Task { run });
    Ok(ToolStart::Pending)
}

pub(crate) fn start_outline(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let p: ide_ai::tools::PathInput = input.typed()?;
    let doc = match s.open_document(&p.path) {
        Ok(doc) => doc,
        Err(closed) => {
            return match s.syntax_outline_of(&p.path, None)? {
                Some(outline) => s.start_scan(call, None, ScanMode::Outline(outline), limits),
                None => Err(closed),
            };
        }
    };
    if let Some(waiting) = s.wait_until_fresh(call, doc, input, limits, start_outline) {
        return Ok(waiting);
    }
    // A server that starts or still reads the project is not waited for
    // when the syntax answers.
    if matches!(
        s.ide.analysis_state(doc).phase,
        SemanticPhase::Starting | SemanticPhase::Indexing
    ) && let Some(outline) = s.syntax_outline_of(&p.path, Some(doc))?
    {
        return s.start_scan(call, None, ScanMode::Outline(outline), limits);
    }
    let revision = s
        .ide
        .document(doc)
        .map(|d| d.revision())
        .ok_or_else(|| ToolError::new(ToolErrorKind::Unavailable, "the document closed"))?;
    if s.ide.outline(doc).is_none_or(|o| o.revision != revision) {
        s.ide
            .request_outline(doc)
            .map_err(|e| ToolError::new(ToolErrorKind::Unavailable, e))?;
    }
    s.tools
        .pending
        .insert(call, Pending::Outline { doc, revision });
    Ok(ToolStart::Pending)
}

/// `sorite.open_for_analysis`: take (or end) a lease on a file, so the
/// language server the editor uses can answer about it (P4-034B).
pub(crate) fn start_open_for_analysis(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    use crate::tool_waits::WaitFor;
    let a: ide_ai::tools::AnalysisInput = input.typed()?;
    let cx = s.tools.context();
    if a.release {
        // Always allowed: it only gives something up.
        let named = s.one_name(&a.path);
        let had = named.is_some_and(|path| s.ide.analysis_release(&cx, &path));
        return done(Ok(ToolOutput {
            content: if had {
                format!("{} is released.\n", a.path)
            } else {
                format!("You did not have {} open for analysis.\n", a.path)
            },
            ..ToolOutput::default()
        }));
    }
    let full = s.shared_file(&a.path)?;
    if s.resumed(call) {
        if let Some(why) = s.ide.analysis_ended(&cx, &full) {
            return Err(ToolError::new(
                ToolErrorKind::Unavailable,
                format!("the file was not kept open for analysis: {why}"),
            ));
        }
        return done(Ok(s.analysis_report(&a.path, &full)));
    }
    // The same reader agents' file reads use: inside the folder, no link
    // followed, a regular file.
    let files = WorkspaceFs::open(&s.root()?)
        .map_err(|e| ToolError::new(ToolErrorKind::Unavailable, e.to_string()))?;
    let checked = files
        .relative(Path::new(&a.path))
        .and_then(|rel| files.check_file(&rel));
    match checked {
        Ok(true) => {}
        Ok(false) => {
            return Err(ToolError::new(
                ToolErrorKind::Unavailable,
                "the file does not exist",
            ));
        }
        Err(e) => {
            return Err(ToolError::new(
                ToolErrorKind::Denied,
                format!("the file cannot be opened: {e}"),
            ));
        }
    }
    s.ide
        .analysis_lease(&cx, &full, Instant::now())
        .map_err(|e| ToolError::new(ToolErrorKind::Denied, e))?;
    let mut what = WaitFor::Analysis {
        path: full.clone(),
        ready: a.wait,
    };
    if what.arrived(s.ide) {
        return done(Ok(s.analysis_report(&a.path, &full)));
    }
    Ok(s.wait_for(call, what, input, limits, start_open_for_analysis))
}

pub(crate) fn start_workspace_symbols(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let q: ide_ai::tools::QueryInput = input.typed()?;
    // The person's own search wins: a background query never replaces
    // one still arriving.
    if s.ide.workspace_symbols().is_some_and(|w| w.pending > 0)
        && !s
            .tools
            .pending
            .values()
            .any(|p| matches!(p, Pending::Symbols { .. }))
    {
        return Err(ToolError::new(
            ToolErrorKind::Unavailable,
            "a symbol search is already running; try again when it finishes",
        ));
    }
    let generation = s
        .ide
        .request_workspace_symbols(&q.query)
        .map_err(|e| ToolError::new(ToolErrorKind::Unavailable, e))?;
    s.tools
        .pending
        .insert(call, Pending::Symbols { generation });
    Ok(ToolStart::Pending)
}

pub(crate) fn start_vcs_status(
    s: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let root = s.root()?;
    let mut text = String::new();
    let mut items = 0;
    for repo in s.ide.vcs_repositories() {
        let shown = repo.root.strip_prefix(&root).map_or_else(
            |_| repo.root.display().to_string(),
            |p| p.display().to_string(),
        );
        let _ = writeln!(
            text,
            "{} repository at {}",
            repo.provider,
            if shown.is_empty() { "." } else { &shown }
        );
        for (path, status) in s.ide.vcs_changes(&repo.provider, &repo.root) {
            if items >= limits.max_items {
                break;
            }
            let rel = path.strip_prefix(&root).unwrap_or(&path);
            let _ = writeln!(text, "  {:?} {}", status, rel.display());
            items += 1;
        }
    }
    if text.is_empty() {
        text.push_str("No version-control repository is active.\n");
    }
    let (content, cut) = bounded(text, limits.max_output_bytes);
    done(Ok(ToolOutput {
        content,
        items,
        truncated: cut,
        ..ToolOutput::default()
    }))
}

pub(crate) fn start_vcs_diff(
    s: &mut ToolSession<'_>,
    _: u64,
    input: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let p: ide_ai::tools::PathInput = input.typed()?;
    let doc = s.open_document(&p.path)?;
    let changes = s.ide.vcs_document_changes(doc).ok_or_else(|| {
        ToolError::new(
            ToolErrorKind::Unavailable,
            "no version-control base is known for this document yet",
        )
    })?;
    let mut text = format!("{} against {}\n", p.path, changes.base_label);
    for (hunk, base) in changes
        .hunks
        .iter()
        .zip(&changes.base_lines)
        .take(limits.max_items)
    {
        let _ = writeln!(text, "@@ {:?}", hunk);
        for line in base {
            let _ = writeln!(text, "- {line}");
        }
    }
    let (content, cut) = bounded(text, limits.max_output_bytes);
    done(Ok(ToolOutput {
        content,
        items: changes.hunks.len().min(limits.max_items),
        truncated: cut || changes.hunks.len() > limits.max_items,
        files: vec![p.path],
        debugger: None,
    }))
}

/// The Problems view's badge: errors and warnings, as an object.
pub(crate) fn start_problem_counts(
    s: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    use crate::documents::Severity;
    let (mut errors, mut warnings) = (0u64, 0u64);
    for file in s.ide.problems() {
        for p in &file.problems {
            match p.severity {
                Severity::Error => errors += 1,
                Severity::Warning => warnings += 1,
                _ => {}
            }
        }
    }
    let level = if errors > 0 { "error" } else { "warning" };
    let content = serde_json::json!({ "count": errors + warnings, "level": level }).to_string();
    done(Ok(ToolOutput {
        content,
        items: 1,
        ..ToolOutput::default()
    }))
}

pub(crate) fn start_toolchain_snapshot(
    s: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    s.root()?;
    let tools = s.ide.known_tools();
    let mut text = String::new();
    for (name, detail) in tools.iter().take(limits.max_items) {
        let _ = writeln!(text, "{name}: {detail}");
    }
    if text.is_empty() {
        text.push_str("No tools are resolved yet.\n");
    }
    let (content, cut) = bounded(text, limits.max_output_bytes);
    done(Ok(ToolOutput {
        content,
        items: tools.len().min(limits.max_items),
        truncated: cut || tools.len() > limits.max_items,
        ..ToolOutput::default()
    }))
}

/// `sorite.indexed_symbols`: declarations named like the query, from the
/// symbol index on a worker; no language server is started (P4-033).
pub(crate) fn start_indexed_symbols(
    s: &mut ToolSession<'_>,
    call: u64,
    input: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    let q: ide_ai::tools::QueryInput = input.typed()?;
    s.root()?;
    // Asked first: an index that settles during the lookup may still have
    // been read before it did.
    let settled = s.ide.indexing_idle();
    let lookup = s
        .ide
        .request_declarations(&q.query)
        .map_err(|e| ToolError::new(ToolErrorKind::Unavailable, e))?;
    s.tools
        .pending
        .insert(call, Pending::Indexed(Box::new(lookup), settled));
    Ok(ToolStart::Pending)
}

/// Declarations `sorite.indexed_symbols` shows, at most.
pub(crate) const MAX_DECLARATIONS: usize = 50;

fn indexed_result(
    ide: &Ide,
    lookup: &crate::ai_retrieval::ContextLookup,
    settled: bool,
) -> Option<Result<ToolOutput, ToolError>> {
    use crate::ai_retrieval::ContextSuggestions;
    let mut list = match ide.declarations_found(lookup) {
        ContextSuggestions::Pending => return None,
        ContextSuggestions::Ready(list) => list,
        ContextSuggestions::Stale => {
            return Some(Err(ToolError::new(
                ToolErrorKind::Unavailable,
                "the index or the folders changed during the lookup; ask again",
            )));
        }
        ContextSuggestions::Failed(e) => {
            return Some(Err(ToolError::new(ToolErrorKind::Unavailable, e)));
        }
    };
    let found = list.len();
    list.truncate(MAX_DECLARATIONS);
    let mut text = String::from(
        "declarations from the symbol index (derived from syntax: names, not meanings)\n",
    );
    for d in &list {
        let _ = writeln!(
            text,
            "{} {}{} {}:{}",
            d.kind,
            d.name,
            d.container
                .as_deref()
                .map_or(String::new(), |c| format!(" in {c}")),
            d.shown,
            d.line
        );
    }
    if found > list.len() {
        let _ = writeln!(
            text,
            "({} of {found} shown; a more exact name finds fewer)",
            list.len()
        );
    }
    if list.is_empty() {
        text.push_str(if settled {
            "no declaration matches\n"
        } else {
            "no declaration matches in the files indexed so far\n"
        });
    }
    if !settled {
        text.push_str(
            "the index is still being built or updated: declarations may be missing here, ask again later\n",
        );
    }
    Some(Ok(ToolOutput {
        content: text,
        items: list.len(),
        truncated: found > list.len(),
        ..ToolOutput::default()
    }))
}

/// A context source's text as a tool result, for tools that read state
/// the core already holds (affected tests, framework facts).
fn source_result(
    item: Result<ide_ai::host::ContextItem, ide_ai::host::HostError>,
    limits: &ToolLimits,
) -> Result<ToolStart, ToolError> {
    let item = item.map_err(|e| match e {
        ide_ai::host::HostError::Denied(m) => ToolError::new(ToolErrorKind::Denied, m),
        other => ToolError::new(ToolErrorKind::Unavailable, other.to_string()),
    })?;
    let lines = item.text.lines().count();
    let (content, cut) = bounded(item.text, limits.max_output_bytes);
    done(Ok(ToolOutput {
        content,
        items: lines.min(limits.max_items),
        truncated: cut,
        ..ToolOutput::default()
    }))
}

/// `sorite.affected_tests`: the latest affected-tests answer, as computed.
pub(crate) fn start_affected_tests(
    s: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    s.root()?;
    source_result(
        s.ide
            .affected_tests_source(&ide_ai::host::ContextRequest::AffectedTests),
        limits,
    )
}

/// `sorite.framework_facts`: the framework facts of the last scan.
pub(crate) fn start_framework_facts(
    s: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    limits: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError> {
    s.root()?;
    source_result(
        s.ide
            .frameworks_source(&ide_ai::host::ContextRequest::Frameworks { project: None }),
        limits,
    )
}

impl ToolSession<'_> {
    /// The full path of workspace-relative `path`, if it may be shared.
    fn shared_file(&self, path: &str) -> Result<PathBuf, ToolError> {
        let full = self.root()?.join(path);
        if let Some(reason) = self.ide.ai_exclusion(path) {
            return Err(ToolError::new(ToolErrorKind::Denied, reason));
        }
        self.ide.share_path(&full).map_err(unavailable)?;
        // One name per file: another spelling of it (letter case, a link in
        // the folder) is the same document, and never a second one.
        match crate::workspace::canonicalize(&full) {
            Ok(real) if real != full => {
                self.ide.share_path(&real).map_err(unavailable)?;
                Ok(real)
            }
            _ => Ok(full),
        }
    }

    /// The document at workspace-relative `path`, open in the editor or
    /// for analysis, if sharing allows. Uses the caller's lease on it.
    fn open_document(&mut self, path: &str) -> Result<crate::documents::DocumentId, ToolError> {
        let full = self.shared_file(path)?;
        let cx = self.tools.context();
        self.ide.analysis_used(&cx, &full);
        if let Some(doc) = self.ide.documents().find(|d| d.path == full) {
            return Ok(doc.id);
        }
        let ended = self
            .ide
            .analysis_ended(&cx, &full)
            .map(|why| format!(" (its analysis ended: {why})"))
            .unwrap_or_default();
        Err(ToolError::new(
            ToolErrorKind::Unavailable,
            format!(
                "the file is not open{ended}: open it with sorite.open_for_analysis first, so its language server can answer"
            ),
        ))
    }

    /// How the file at `path` can be outlined without a language server;
    /// `None` when Sorite has no grammar for its language.
    fn syntax_outline_of(
        &self,
        path: &str,
        doc: Option<crate::documents::DocumentId>,
    ) -> Result<Option<SyntaxOutline>, ToolError> {
        let full = self.shared_file(path)?;
        let root = self.root()?;
        let root = crate::workspace::canonicalize(&root).unwrap_or(root);
        let Some(shown) = full.strip_prefix(&root).ok().and_then(Path::to_str) else {
            return Ok(None);
        };
        let ext = full.extension().and_then(|e| e.to_str()).unwrap_or("");
        let Some(grammar) = self.ide.declaration_grammar(ext) else {
            return Ok(None);
        };
        let why = match doc {
            Some(doc) => self.ide.analysis_state(doc).text,
            None => "no language server was started for it".into(),
        };
        Ok(Some(SyntaxOutline {
            path: shown.to_owned(),
            grammar,
            open: doc
                .and_then(|d| self.ide.document(d))
                .map(|d| d.text.rope().clone()),
            why,
        }))
    }

    /// The path of the document that `path` in the open folder names,
    /// however it is spelled.
    fn one_name(&self, path: &str) -> Option<PathBuf> {
        let named = self.root().ok()?.join(path);
        Some(crate::workspace::canonicalize(&named).unwrap_or(named))
    }

    /// Before an answer about `doc`: pend the call until the open files it
    /// depends on have been compared with disk (another program, or the
    /// agent itself, may have edited them); it is answered from their text
    /// as it is then.
    fn wait_until_fresh(
        &mut self,
        call: u64,
        doc: crate::documents::DocumentId,
        input: &ToolInput,
        limits: &ToolLimits,
        start: crate::capabilities::StartFn,
    ) -> Option<ToolStart> {
        if self.resumed(call) {
            return None;
        }
        let what = crate::tool_waits::WaitFor::Fresh(self.ide.refresh_from_disk(doc));
        Some(self.wait_for(call, what, input, limits, start))
    }

    /// What `sorite.open_for_analysis` says about the open file.
    fn analysis_report(&self, path: &str, full: &Path) -> ToolOutput {
        let limits = self.ide.analysis_lease_limits();
        let mut text = String::new();
        if let Some(doc) = self.ide.documents().find(|d| d.path == full) {
            let state = self.ide.analysis_state(doc.id);
            let _ = writeln!(
                text,
                "{path} is open for analysis ({}).",
                self.ide.language_status(doc.id).language
            );
            let _ = writeln!(
                text,
                "Language server: {} ({}).",
                state.phase.label(),
                state.text
            );
            if !state.settled {
                text.push_str("Call this again with `wait` to be told when that changes.\n");
            }
            if doc.is_dirty() {
                text.push_str(
                    "It has unsaved changes in the editor: answers are about that text, not the file on disk.\n",
                );
            }
        } else {
            let _ = writeln!(text, "{path} is still being read.");
        }
        let _ = writeln!(
            text,
            "It stays open until you release it, your run ends, it is not used for {} minutes, or {} minutes have passed.",
            limits.idle.as_secs().div_ceil(60),
            limits.lifetime.as_secs().div_ceil(60)
        );
        ToolOutput {
            content: text,
            items: 1,
            ..ToolOutput::default()
        }
    }

    fn outline_result(
        &self,
        doc: crate::documents::DocumentId,
        revision: ide_text::Revision,
    ) -> Option<Result<ToolOutput, ToolError>> {
        let current = self.ide.document(doc).map(|d| d.revision());
        if current != Some(revision) {
            return Some(Err(ToolError::new(
                ToolErrorKind::Stale,
                "the document changed before its outline arrived",
            )));
        }
        let outline = self.ide.outline(doc).filter(|o| o.revision == revision)?;
        let mut text = String::new();
        for entry in &outline.entries {
            let _ = writeln!(text, "{entry:?}");
        }
        Some(Ok(ToolOutput {
            content: text,
            items: outline.entries.len(),
            truncated: outline.truncated,
            ..ToolOutput::default()
        }))
    }

    fn symbols_result(&mut self, generation: u64) -> Option<Result<ToolOutput, ToolError>> {
        let Some(search) = self.ide.workspace_symbols() else {
            return Some(Err(ToolError::new(
                ToolErrorKind::Stale,
                "the symbol search was closed",
            )));
        };
        if search.generation != generation {
            return Some(Err(ToolError::new(
                ToolErrorKind::Stale,
                "a newer symbol search replaced this one",
            )));
        }
        if search.pending > 0 {
            return None;
        }
        let root = self.ide.workspace().map(|w| w.root().to_path_buf());
        let mut text = String::new();
        let mut withheld = 0;
        for item in &search.items {
            // A name says what is in a file as much as a line of it does.
            let Some(path) = root
                .as_deref()
                .and_then(|r| item.path.strip_prefix(r).ok())
                .map(|p| p.display().to_string())
                .filter(|_| self.ide.share_path(&item.path).is_ok())
            else {
                withheld += 1;
                continue;
            };
            let line = item.position.map_or(0, |p| p.line + 1);
            let _ = writeln!(text, "{} ({}) {path}:{line}", item.name, item.kind);
        }
        if withheld > 0 {
            let _ = writeln!(
                text,
                "({withheld} more in files that are not shared or outside the folder)"
            );
        }
        for error in &search.errors {
            let _ = writeln!(text, "error: {error}");
        }
        let items = search.items.len() - withheld;
        let truncated = search.truncated;
        self.ide.clear_workspace_symbols();
        Some(Ok(ToolOutput {
            content: text,
            items,
            truncated,
            ..ToolOutput::default()
        }))
    }
}
