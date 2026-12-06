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
use std::time::Instant;

use ide_ai::host::{AiHost, ContextItem, ContextRequest, HostError};
use ide_ai::permission::WorkspaceScope;
use ide_ai::tools::{
    ExecutionPlan, RunTask, ToolError, ToolErrorKind, ToolHost, ToolInput, ToolLimits, ToolOutput,
    ToolStart,
};
use ide_languages::provider::TaskAction;

use crate::Ide;
use crate::semantics::LocationItem;
use crate::tasks::{RunId, TaskCommand, TaskConfig, TaskId};
use crate::transaction::EditProposal;
use crate::trust::Permission;
use crate::workspace_fs::{AccessError, EntryKind, RelPath, Visit, WalkBudget, WorkspaceFs};

/// Files visited by one listing or search.
const MAX_WALK_FILES: usize = 5_000;
/// Entries of any kind (folders and skipped entries included) looked at
/// by one listing or search, so a huge folder with few files still stops.
const MAX_WALK_ENTRIES: usize = 50_000;
/// Folder levels below the start of a listing or search.
const MAX_WALK_DEPTH: usize = 32;
/// Files larger than this are not searched.
const MAX_SEARCH_FILE_BYTES: u64 = 256 * 1024;

#[derive(Debug)]
enum Pending {
    Locations {
        references: bool,
    },
    /// Waiting for the user's review.
    Proposal(Box<EditProposal>),
    Task {
        run: RunId,
    },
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
}

impl AgentTools {
    pub fn new(model: &str) -> Self {
        Self {
            model: model.to_owned(),
            ..Self::default()
        }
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
                content: format!(
                    "The user applied the proposal. Changed: {}",
                    files.join(", ")
                ),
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
        Ok(ToolOutput {
            content,
            items: usize::try_from(last.saturating_sub(start) + 1).unwrap_or(0),
            truncated: cut || end > last,
            files: vec![path.to_owned()],
            debugger: None,
        })
    }

    /// Workspace-relative files under `folder`, skipping excluded
    /// folders, ignored and secret files, and links. Bounded by entries
    /// visited (folders and skipped entries included), depth and the
    /// deadline; never follows a link, including parent folders.
    fn walk(
        &self,
        folder: Option<&str>,
        max: usize,
        deadline: Option<Instant>,
    ) -> Result<(Vec<String>, bool), ToolError> {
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
        let excluded = self
            .ide
            .workspace()
            .map(|w| w.tree.excluded().clone())
            .unwrap_or_default();
        let mut files = Vec::new();
        let budget = WalkBudget {
            max_entries: MAX_WALK_ENTRIES,
            max_depth: MAX_WALK_DEPTH,
            max_dir_entries: MAX_WALK_ENTRIES,
        };
        let expired = || deadline.is_some_and(|d| Instant::now() >= d);
        let sharing = self.ide.scope_check(Permission::ExternalSharing);
        let shareable = |path: &Path| {
            sharing
                .as_ref()
                .is_some_and(|c| c.allows_path(path).is_ok())
        };
        if !shareable(&files_fs.join(&start)) {
            return Err(ToolError::new(
                ToolErrorKind::Denied,
                "sharing this folder with external services is turned off",
            ));
        }
        let stop = files_fs
            .walk(&start, &budget, &expired, &mut |rel, kind| {
                let name = rel
                    .file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default();
                match kind {
                    EntryKind::Dir
                        if excluded.contains(name.as_ref())
                            || name == ".git"
                            || !shareable(&files_fs.join(rel))
                            || self.ide.ai_exclusion(&rel.display()).is_some() =>
                    {
                        Visit::Skip
                    }
                    EntryKind::Dir => Visit::Continue,
                    EntryKind::File => {
                        if files.len() >= max {
                            return Visit::Stop;
                        }
                        let shown = rel.display();
                        if self.ide.ai_exclusion(&shown).is_none() {
                            files.push(shown);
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
        files.sort();
        Ok((files, stop.is_some()))
    }

    fn list_files(
        &self,
        folder: Option<&str>,
        limits: &ToolLimits,
    ) -> Result<ToolOutput, ToolError> {
        let deadline = Instant::now() + limits.timeout;
        let (files, walked_out) = self.walk(folder, limits.max_items, Some(deadline))?;
        let mut text = files.join("\n");
        if walked_out {
            text.push_str("\n(more files not listed)");
        }
        let (content, cut) = bounded(text, limits.max_output_bytes);
        Ok(ToolOutput {
            content,
            items: files.len(),
            truncated: cut || walked_out,
            files: Vec::new(),
            debugger: None,
        })
    }

    fn search_text(&self, query: &str, limits: &ToolLimits) -> Result<ToolOutput, ToolError> {
        let root = self.root()?;
        let deadline = Instant::now() + limits.timeout;
        let expired = || Instant::now() >= deadline;
        let (files, mut truncated) = self.walk(None, MAX_WALK_FILES, Some(deadline))?;
        let files_fs = WorkspaceFs::open(&root)
            .map_err(|e| ToolError::new(ToolErrorKind::Unavailable, e.to_string()))?;
        let mut text = String::new();
        let mut hits = 0usize;
        'files: for file in &files {
            if expired() {
                truncated = true;
                break;
            }
            let Ok(rel) = files_fs.relative(Path::new(file)) else {
                continue;
            };
            let full = files_fs.join(&rel);
            // Open documents are searched as edited.
            let content = match self.ide.documents().find(|d| d.path == full) {
                Some(doc) => doc.text.text(),
                None => {
                    let limit = usize::try_from(MAX_SEARCH_FILE_BYTES).unwrap_or(usize::MAX);
                    match files_fs.read(&rel, limit, &expired).map(String::from_utf8) {
                        Ok(Ok(text)) => text,
                        Err(AccessError::Cancelled) => {
                            truncated = true;
                            break;
                        }
                        _ => continue,
                    }
                }
            };
            for (index, line) in content.lines().enumerate() {
                if line.contains(query) {
                    if hits >= limits.max_items {
                        truncated = true;
                        break 'files;
                    }
                    hits += 1;
                    let preview: String = line.trim().chars().take(200).collect();
                    let _ = writeln!(text, "{file}:{}: {preview}", index + 1);
                }
            }
        }
        if hits == 0 {
            text.push_str("No matches.\n");
        }
        let (content, cut) = bounded(text, limits.max_output_bytes);
        Ok(ToolOutput {
            content,
            items: hits,
            truncated: cut || truncated,
            files: Vec::new(),
            debugger: None,
        })
    }

    fn locations(
        &mut self,
        call: u64,
        path: &str,
        line: u32,
        column: u32,
        references: bool,
    ) -> Result<ToolStart, ToolError> {
        let root = self.root()?;
        if let Some(reason) = self.ide.ai_exclusion(path) {
            return Err(ToolError::new(ToolErrorKind::Denied, reason));
        }
        let full = root.join(path);
        self.ide.share_path(&full).map_err(unavailable)?;
        let doc = self
            .ide
            .documents()
            .find(|d| d.path == full)
            .ok_or_else(|| {
                ToolError::new(
                    ToolErrorKind::Unavailable,
                    "the file is not open in the editor; definitions and references need its language server",
                )
            })?;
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
        let id = doc.id;
        self.ide
            .request_tool_locations(id, position, references, call)
            .map_err(|e| ToolError::new(ToolErrorKind::Unavailable, e))?;
        self.tools
            .pending
            .insert(call, Pending::Locations { references });
        Ok(ToolStart::Pending)
    }

    fn format_locations(
        &self,
        items: Vec<LocationItem>,
        references: bool,
        limits: &ToolLimits,
    ) -> ToolOutput {
        let root = self.ide.workspace().map(|w| w.root().to_path_buf());
        let mut text = String::new();
        let mut listed = 0;
        let mut outside = 0;
        for item in &items {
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
                outside += 1;
                continue;
            };
            if listed >= limits.max_items {
                break;
            }
            listed += 1;
            let _ = writeln!(
                text,
                "{shown}:{}:{}{}",
                item.position.line + 1,
                item.position.character + 1,
                item.preview
                    .as_deref()
                    .map(|p| format!(": {}", p.trim()))
                    .unwrap_or_default()
            );
        }
        if listed == 0 {
            text.push_str(if references {
                "No references found.\n"
            } else {
                "No definition found.\n"
            });
        }
        if outside > 0 {
            let _ = writeln!(
                text,
                "({outside} outside the workspace or ignored, not shown)"
            );
        }
        let (content, cut) = bounded(text, limits.max_output_bytes);
        ToolOutput {
            content,
            items: listed,
            truncated: cut || listed < items.len() - outside,
            files: Vec::new(),
            debugger: None,
        }
    }

    fn diagnostics(
        &self,
        path: Option<&str>,
        limits: &ToolLimits,
    ) -> Result<ToolOutput, ToolError> {
        let text = match self
            .ide
            .ai_context(&ContextRequest::Diagnostics { document: None })
        {
            Ok(item) => item.text,
            Err(HostError::Unavailable(_)) => String::new(),
            Err(err) => return Err(unavailable(err)),
        };
        let lines: Vec<&str> = text
            .lines()
            .filter(|l| path.is_none_or(|p| l.starts_with(&format!("{p}:"))))
            .take(limits.max_items)
            .collect();
        let body = if lines.is_empty() {
            "No problems.".to_owned()
        } else {
            lines.join("\n")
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

    fn project_info(&self, limits: &ToolLimits) -> Result<ToolOutput, ToolError> {
        let mut text = match self.ide.ai_context(&ContextRequest::Projects) {
            Ok(item) => item.text,
            Err(HostError::Unavailable(reason)) => format!("Projects: {reason}\n"),
            Err(err) => return Err(unavailable(err)),
        };
        text.push_str("\nTasks axiom.run_task accepts (build, check and test only):\n");
        let mut listed = 0;
        for task in self.ide.task_configs() {
            if runnable(task.action) {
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
        let (content, cut) = bounded(text, limits.max_output_bytes);
        Ok(ToolOutput {
            content,
            items: listed,
            truncated: cut,
            files: Vec::new(),
            debugger: None,
        })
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
        let root = self.root()?;
        let shared = self.tools.shared(&root);
        let proposal = self
            .ide
            .proposal_from_plan("Agent proposal", &self.tools.model, plan, &shared)
            .map_err(|problems| ToolError::new(ToolErrorKind::InvalidInput, problems.join("; ")))?;
        self.tools
            .pending
            .insert(call, Pending::Proposal(Box::new(proposal)));
        Ok(ToolStart::Pending)
    }
}

/// Tasks an agent may ask to run.
fn runnable(action: TaskAction) -> bool {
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
    fn start_tool(
        &mut self,
        call: u64,
        input: &ToolInput,
        limits: &ToolLimits,
        approved: Option<&ExecutionPlan>,
    ) -> Result<ToolStart, ToolError> {
        self.ide.sharing_allowed().map_err(unavailable)?;
        let done = |r: Result<ToolOutput, ToolError>| r.map(ToolStart::Done);
        match input {
            ToolInput::ReadRange(r) => {
                done(self.read_range(&r.path, r.start_line, r.end_line, limits))
            }
            ToolInput::ListFiles(l) => done(self.list_files(l.folder.as_deref(), limits)),
            ToolInput::SearchText(s) => done(self.search_text(&s.query, limits)),
            ToolInput::Definitions(p) => self.locations(call, &p.path, p.line, p.column, false),
            ToolInput::References(p) => self.locations(call, &p.path, p.line, p.column, true),
            ToolInput::Diagnostics(d) => done(self.diagnostics(d.path.as_deref(), limits)),
            ToolInput::ProjectInfo => done(self.project_info(limits)),
            ToolInput::TaskResults => done(self.task_results(limits)),
            ToolInput::DebuggerSnapshot => done(self.debugger_snapshot(limits)),
            ToolInput::ProposeEdit(plan) => self.propose(call, plan),
            ToolInput::RunTask(task) => {
                let Some(approved) = approved else {
                    return Err(ToolError::new(
                        ToolErrorKind::Denied,
                        "a task runs only after the user approves it",
                    ));
                };
                let current = self.plan_execution(task)?;
                if current != *approved {
                    return Err(ToolError::new(
                        ToolErrorKind::Stale,
                        "the task's configuration or the workspace trust changed after approval",
                    ));
                }
                let run = self
                    .ide
                    .run_task(&TaskId(task.task_id.clone()))
                    .map_err(|e| ToolError::new(ToolErrorKind::Failed, e))?;
                self.tools.pending.insert(call, Pending::Task { run });
                Ok(ToolStart::Pending)
            }
        }
    }

    fn poll_tool(&mut self, call: u64) -> Option<Result<ToolOutput, ToolError>> {
        if let Some(result) = self.tools.finished.remove(&call) {
            return Some(result);
        }
        match self.tools.pending.get(&call)? {
            Pending::Locations { references } => {
                let references = *references;
                let result = self.ide.take_tool_locations(call)?;
                self.tools.pending.remove(&call);
                let limits = ide_ai::tools::ToolRegistry::builtin()
                    .tools()
                    .iter()
                    .find(|t| {
                        t.id == if references {
                            "axiom.references"
                        } else {
                            "axiom.definitions"
                        }
                    })
                    .map(|t| t.limits)
                    .expect("built-in tool");
                Some(
                    result
                        .map(|items| self.format_locations(items, references, &limits))
                        .map_err(|e| {
                            let kind = if e.starts_with("stale") || e.starts_with("cancelled") {
                                ToolErrorKind::Stale
                            } else {
                                ToolErrorKind::Failed
                            };
                            ToolError::new(kind, e)
                        }),
                )
            }
            Pending::Proposal(_) => None,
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

    fn cancel_tool(&mut self, call: u64) {
        self.tools.finished.remove(&call);
        match self.tools.pending.remove(&call) {
            Some(Pending::Locations { .. }) => self.ide.cancel_tool_locations(call),
            Some(Pending::Task { run }) => self.ide.cancel_task(run),
            Some(Pending::Proposal(_)) | None => {}
        }
    }

    fn plan_execution(&self, task: &RunTask) -> Result<ExecutionPlan, ToolError> {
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
        Ok(ExecutionPlan {
            task_id: config.id.0.clone(),
            label: config.label.clone(),
            details: describe(config),
            fingerprint: config_fingerprint(config),
            epoch: self.ide.permission_epoch(),
        })
    }
}
