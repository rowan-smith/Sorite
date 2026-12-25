//! Debugging: breakpoints the user sets, and debug sessions (each an
//! `ide_debug::Session` with its own adapter, state, budget and
//! cancellation) owned by the core. Up to [`MAX_LIVE_SESSIONS`] run at
//! once; one is focused, and the editor, prediction and the commands
//! without a session id act on it. Stopping one never touches another.
//!
//! No adapter starts until the user asks; starting needs workspace
//! execution trust, and revoking it ends the sessions it authorised.
//! Which adapter runs, with which arguments, is the language provider's
//! decision ([`LaunchPlan`]). Attaching needs a trusted folder and, on
//! Linux, a process of this user; stopping an attached session detaches.
//!
//! At launch the core records what the program was built from: a content
//! hash of the project's source files (in the background, bounded) and,
//! for compiled programs, the executable's modification time. A stop in a
//! file that changed since then is reported, so the source shown is not
//! taken for the code that runs ([`SourceMatch`]).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

pub use crate::breakpoints::BreakpointEntry;
pub use ide_debug::Resume;
use ide_debug::{
    AdapterCommand, LaunchSpec, RequestKind, SessionEvent, SourceBreakpoint, Transport,
};
pub use ide_debug::{
    Breakpoint, BreakpointOptions, Children, ConsoleLine, DataAccess, DataBreakpoint,
    DisassemblyState, DisassemblyView, ExceptionInfo, Frame, FrameHint, FunctionBreakpoint,
    FunctionBreakpointStatus, Instruction, InstructionStep, Limits as DebugLimits, LoadedSource,
    MemoryState, MemoryView, ProcessInfo, Scope, Session as DebugSession, SessionState, SourceText,
    StackState, StopInfo, StopSnapshot, Thread, Variable, Watch, WatchResult,
};
use ide_languages::concurrency::{Tasks, WaitRule};
use ide_languages::lsp::{ServerConfig, ServiceKey, ServiceState};
use ide_languages::provider::{
    AdapterTransport, DebugRequest, LanguageProvider, LaunchPlan, ProviderId, ProviderRole,
    ServerCommand, ServerHandshake, ServerResolve,
};
pub use ide_process::Holder;
use ide_process::{Owner, Supervisor};

use super::{Authorization, Ide, IdeEvent, Notice};
use crate::invalidations::Invalidation;
use crate::launch_record::{LaunchRecord, Planned, VariableSource};
use crate::trust::Permission;
use ide_text::Utf16Position;

/// Debug sessions running at once (each has its own adapter).
pub const MAX_LIVE_SESSIONS: usize = 4;
/// Ended sessions kept for inspection; the oldest go first.
const MAX_ENDED_SESSIONS: usize = 4;

/// How a debug session is launched beyond the provider's defaults: the
/// same arguments, variables and working folder Run uses (ADR 0063).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Values among `env` to mask in the debug console (secrets).
    pub secret_values: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// The debug adapter to use, when the provider offers several.
    pub adapter: Option<String>,
    /// Names among `env` that are the project's variables.
    pub project_env: Vec<String>,
}

/// What a session's console hides and its launch record shows.
#[derive(Debug, Default)]
pub(crate) struct Launched {
    pub secret_values: Vec<String>,
    env: BTreeMap<String, String>,
    project_env: Vec<String>,
}

impl From<&LaunchOptions> for Launched {
    fn from(options: &LaunchOptions) -> Self {
        Self {
            secret_values: options.secret_values.clone(),
            env: options.env.clone(),
            project_env: options.project_env.clone(),
        }
    }
}

/// What the debugger was asked to start; `None` when it starts nothing of
/// its own (attached, or a page). What the debugger itself passes on is
/// not known here, so no inherited variables are listed.
fn launch_record(plan: &LaunchPlan, launched: &Launched) -> Option<LaunchRecord> {
    let (program, args) = match &plan.request {
        DebugRequest::Launch { program, args } => (program.clone(), args.clone()),
        DebugRequest::Module { module, args } => (module.into(), args.clone()),
        DebugRequest::Attach { .. } | DebugRequest::Connect { .. } | DebugRequest::Page { .. } => {
            return None;
        }
    };
    let planned = (launched.env.iter())
        .map(|(name, value)| Planned {
            name: name.clone(),
            value: value.clone(),
            source: if launched.project_env.contains(name) {
                VariableSource::Project
            } else {
                VariableSource::Run
            },
            secret: launched.secret_values.contains(value),
        })
        .collect();
    Some(LaunchRecord::new(
        program,
        &args,
        plan.cwd.clone(),
        planned,
        [],
    ))
}

/// One session as listed for a session chooser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugSessionInfo {
    pub id: u64,
    pub label: String,
    pub state: SessionState,
    pub attached: bool,
    pub focused: bool,
    /// The session whose adapter asked for this one (`startDebugging`).
    pub parent: Option<u64>,
}

/// One debug session named for an operation that must not depend on the
/// person's focus (AG-002): the session, and optionally the thread and the
/// stop the caller saw ([`DebugSession::suspend_generation`], bumped on
/// every stop and every resume).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebugTarget {
    pub session: u64,
    pub thread: Option<i64>,
    pub stop: Option<u64>,
}

impl DebugTarget {
    pub fn session(session: u64) -> Self {
        Self {
            session,
            thread: None,
            stop: None,
        }
    }

    pub fn thread(self, thread: i64) -> Self {
        Self {
            thread: Some(thread),
            ..self
        }
    }

    /// Refuse the operation unless the program is still at this stop.
    pub fn at_stop(self, stop: u64) -> Self {
        Self {
            stop: Some(stop),
            ..self
        }
    }
}

/// Whether an operation may move the person's view (focus, editor, caret).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewEffects {
    /// The person's own command: the editor follows the session.
    Follow,
    /// Nothing in the person's view changes.
    None,
}

/// Why a session-addressed debugger operation was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebugOpError {
    /// No such session is kept (or, for the person's commands, none is
    /// focused).
    NoSession,
    /// The folder that authorised the session no longer trusts it.
    Untrusted,
    /// The program stopped or resumed since the stop the caller named.
    Stale { seen: u64, current: u64 },
    /// The session refused it (not paused, no such thread or frame, …).
    Refused(String),
}

impl std::fmt::Display for DebugOpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DebugOpError::NoSession => f.write_str("no debug session"),
            DebugOpError::Untrusted => f.write_str("this folder is no longer trusted"),
            DebugOpError::Stale { seen, current } => write!(
                f,
                "the program moved on since that stop (stop {seen}, now {current})"
            ),
            DebugOpError::Refused(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for DebugOpError {}

impl From<DebugOpError> for String {
    fn from(error: DebugOpError) -> Self {
        error.to_string()
    }
}

/// Files hashed at launch, and the largest one.
const MAX_HASHED_FILES: usize = 5_000;
const MAX_HASHED_LEN: usize = 4 * 1024 * 1024;
const MAX_HASH_DEPTH: usize = 12;
/// Folders never hashed (build output, environments, dependencies).
const SKIPPED_DIRS: &[&str] = &[
    ".git",
    "target",
    "bin",
    "obj",
    "node_modules",
    ".venv",
    "venv",
    "env",
    "__pycache__",
];

/// Whether the source shown for a stop is what was running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceMatch {
    /// Same content as at launch (and, for a built program, not edited
    /// after it was built).
    Verified,
    /// Changed since launch or since the build: debugging works, but the
    /// lines shown may not be the code that runs.
    Changed(String),
    /// Not known (outside the project, too large, or still being read).
    Unknown,
}

#[derive(Debug, Default)]
pub(crate) struct Evidence {
    /// Content hashes at launch, filled by a background thread.
    pub(crate) hashes: HashMap<PathBuf, u64>,
    pub(crate) done: bool,
}

#[derive(Debug)]
pub(crate) struct Active {
    pub(crate) id: u64,
    label: String,
    pub(crate) session: DebugSession,
    authorization: Authorization,
    /// Modification time of a built program at launch.
    pub(crate) built: Option<SystemTime>,
    pub(crate) evidence: Arc<Mutex<Evidence>>,
    /// The plan's `adapterID`, which says how values are rendered.
    pub(crate) adapter_id: String,
    /// The adapter's version, as its provider reported it.
    pub(crate) adapter_version: Option<String>,
    /// The provider says listing locals runs no program code.
    pub(crate) locals_without_side_effects: bool,
    /// The provider of its project's language, for what it knows about the
    /// program's threads and tasks.
    provider: Option<ProviderId>,
    attached: bool,
    /// What it was started with, made safe to show.
    launch: Option<Arc<LaunchRecord>>,
    /// The throw-away profile of a debugged browser, deleted when the
    /// session has ended.
    profile: Option<crate::run_pages::PageProfile>,
    /// The session whose adapter asked for this one; stopping that one
    /// stops this one too.
    parent: Option<u64>,
    /// The selected frame's position (path, 1-based line).
    position: Option<(PathBuf, u32)>,
    /// The session's version as last announced.
    seen_version: u64,
    /// The adapter is being started by a language server.
    preparing: Option<Preparing>,
    /// The language server kept running for this session's adapter.
    held: Option<ServiceKey>,
    /// The extension whose language provided the plan (EM-008): disabling
    /// it stops the session.
    pub(crate) owner: Option<String>,
    /// Who answers for the session: the person, or the agent session that
    /// launched it (children inherit it). Only the person's sessions take
    /// focus or move the editor.
    pub(crate) holder: Holder,
}

/// How long a language server may take to start a debug adapter
/// (including its first import of a large project).
const PREPARE_TIMEOUT: Duration = Duration::from_secs(300);

/// `(from, to)` JSON pointers of a resolve step.
type Copies = Vec<(String, String)>;

/// A debug adapter a language server is starting (contract 3.2,
/// [`AdapterTransport::LanguageServer`]).
#[derive(Debug)]
pub(crate) struct Preparing {
    key: ServiceKey,
    resolve: VecDeque<ServerResolve>,
    start: ServerCommand,
    handshake: Option<ServerHandshake>,
    /// The command sent and what to do with its answer.
    waiting: Option<(u64, Option<Copies>)>,
    deadline: Instant,
}

/// The core's debugger state.
#[derive(Debug)]
pub(crate) struct DebugState {
    supervisor: Supervisor,
    /// The process the person picked, for the attach being started now
    /// ([`Ide::debug_attach_to`]).
    attach_expected: Option<crate::attach::AttachTarget>,
    limits: DebugLimits,
    /// Oldest first; live ones and up to [`MAX_ENDED_SESSIONS`] ended.
    pub(crate) sessions: Vec<Active>,
    /// The session the editor and the commands without an id act on.
    focused: Option<u64>,
    /// Agent process trees left by an earlier session that recovery could
    /// not confirm gone, until the person confirms them.
    /// (tree id, what is known)
    agent_residuals: Vec<(String, String)>,
    next_id: u64,
    next_command: u64,
}

impl DebugState {
    pub(crate) fn new(limits: DebugLimits, agent_records: std::path::PathBuf) -> Self {
        Self {
            // Agent-held trees keep residual records there (ADR 0102); the
            // folder is created with the first one.
            supervisor: Supervisor::new().with_record_dir(agent_records),
            agent_residuals: Vec::new(),
            attach_expected: None,
            limits,
            sessions: Vec::new(),
            focused: None,
            next_id: 1,
            next_command: 1,
        }
    }

    /// The focused session.
    pub(crate) fn focused(&self) -> Option<&Active> {
        let id = self.focused?;
        self.sessions.iter().find(|a| a.id == id)
    }

    pub(crate) fn focused_mut(&mut self) -> Option<&mut Active> {
        let id = self.focused?;
        self.sessions.iter_mut().find(|a| a.id == id)
    }

    pub(crate) fn get(&self, id: u64) -> Option<&Active> {
        self.sessions.iter().find(|a| a.id == id)
    }

    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut Active> {
        self.sessions.iter_mut().find(|a| a.id == id)
    }

    fn live(&self) -> usize {
        self.sessions
            .iter()
            .filter(|a| a.session.state().is_live())
            .count()
    }

    /// Make room for one more: refuse past the live limit, then drop the
    /// oldest ended sessions.
    fn make_room(&mut self) -> Result<(), String> {
        if self.live() >= MAX_LIVE_SESSIONS {
            return Err(format!(
                "{MAX_LIVE_SESSIONS} debug sessions are running; stop one first"
            ));
        }
        while self
            .sessions
            .iter()
            .filter(|a| !a.session.state().is_live())
            .count()
            >= MAX_ENDED_SESSIONS
        {
            let oldest = self
                .sessions
                .iter()
                .position(|a| !a.session.state().is_live())
                .expect("counted");
            let gone = self.sessions.remove(oldest);
            if self.focused == Some(gone.id) {
                self.focused = None;
            }
        }
        Ok(())
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.sessions
            .iter()
            .filter_map(|a| a.session.next_deadline())
            .chain(
                self.sessions
                    .iter()
                    .filter_map(|a| a.preparing.as_ref().map(|p| p.deadline)),
            )
            .min()
    }

    pub(crate) fn shutdown(&mut self) {
        for active in &mut self.sessions {
            active.session.kill();
        }
        self.sessions.clear();
        self.focused = None;
        self.supervisor
            .shutdown(std::time::Duration::from_millis(500));
    }
}

pub(crate) fn content_hash(bytes: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// Hash the project's source files (by extension) in the background.
fn record_sources(
    root: PathBuf,
    extensions: Vec<String>,
    evidence: Arc<Mutex<Evidence>>,
    waker: Arc<dyn Fn() + Send + Sync>,
) {
    let spawned = std::thread::Builder::new()
        .name("debug-sources".into())
        .spawn(move || {
            let mut hashes = HashMap::new();
            let mut stack = vec![(root, 0usize)];
            while let Some((dir, depth)) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    if hashes.len() >= MAX_HASHED_FILES {
                        break;
                    }
                    let Ok(kind) = entry.file_type() else {
                        continue;
                    };
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if kind.is_dir() {
                        if depth < MAX_HASH_DEPTH && !SKIPPED_DIRS.contains(&name.as_str()) {
                            stack.push((path, depth + 1));
                        }
                    } else if kind.is_file()
                        && path
                            .extension()
                            .is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x)))
                        && let Ok((bytes, _)) = crate::fsio::read_bounded(&path, MAX_HASHED_LEN)
                    {
                        hashes.insert(path, content_hash(&bytes));
                    }
                }
            }
            {
                let mut evidence = evidence.lock().unwrap_or_else(|p| p.into_inner());
                evidence.hashes = hashes;
                evidence.done = true;
            }
            // Prediction waits for this.
            waker();
        });
    if let Err(err) = spawned {
        log::warn!("could not record debug sources: {err}");
    }
}

impl Ide {
    /// Live processes this subsystem started, with their owners (read by
    /// the resource monitor).
    pub(crate) fn debug_supervisor(&self) -> ide_process::Supervisor {
        self.debug.supervisor.clone()
    }

    /// Recover residual records of agent process trees whose Sorite is
    /// gone. Runs only when an agent session needs the debugger (and at
    /// AI on), never in the background. `Some` with the reason when a
    /// tree could not be confirmed gone.
    pub(crate) fn agent_recover_residuals(&mut self) -> Option<String> {
        #[cfg(unix)]
        {
            let dir = self.debug.supervisor.record_dir()?.to_path_buf();
            for found in ide_process::contained::residual::recover(&dir) {
                log::warn!("agent process tree {}: {}", found.tree, found.what);
                self.debug.agent_residuals.retain(|(t, _)| *t != found.tree);
                if !found.settled {
                    self.debug.agent_residuals.push((found.tree, found.what));
                }
            }
            self.mark(Invalidation::Debug);
            let (_, what) = self.debug.agent_residuals.first()?;
            Some(format!(
                "agents cannot debug until you confirm an earlier agent process tree: {what}"
            ))
        }
        #[cfg(not(unix))]
        {
            None
        }
    }

    /// Agent process trees left by an earlier session that could not be
    /// confirmed gone (tree id and what is known).
    pub fn agent_residuals(&self) -> Vec<(String, String)> {
        self.debug.agent_residuals.clone()
    }

    /// The person confirms they have dealt with residual `tree` (stopped
    /// what remained, or accepts it): its record is removed. `false` when
    /// it is unknown or a live Sorite owns it.
    pub fn confirm_agent_residual(&mut self, tree: &str) -> bool {
        let Some(at) = self
            .debug
            .agent_residuals
            .iter()
            .position(|(t, _)| t == tree)
        else {
            return false;
        };
        #[cfg(unix)]
        {
            let Some(dir) = self
                .debug
                .supervisor
                .record_dir()
                .map(std::path::Path::to_path_buf)
            else {
                return false;
            };
            if !ide_process::contained::residual::confirm(&dir, tree) {
                return false;
            }
        }
        self.debug.agent_residuals.remove(at);
        self.mark(Invalidation::Debug);
        true
    }

    /// The budget pool every agent-held process tree of this workbench
    /// reserves its share from (ADR 0102 section 5).
    pub fn agent_process_pool(&self) -> std::sync::Arc<ide_process::budget::Pool> {
        std::sync::Arc::clone(self.debug.supervisor.agent_pool())
    }

    // ---- breakpoints ---------------------------------------------------

    /// Breakpoints by file (1-based lines), on and off.
    pub fn breakpoints(&self) -> &BTreeMap<PathBuf, BTreeSet<u32>> {
        &self.breakpoints.lines
    }

    /// A breakpoint's options and whether it is on.
    pub fn breakpoint(&self, path: &Path, line: u32) -> Option<&BreakpointEntry> {
        self.breakpoints.entries.get(&(path.to_path_buf(), line))
    }

    /// Problems reading or saving the breakpoints file.
    pub fn breakpoint_problems(&self) -> &[String] {
        &self.breakpoints.problems
    }

    /// The adapter's view of a breakpoint in the focused session.
    pub fn breakpoint_status(&self, path: &Path, line: u32) -> Option<&Breakpoint> {
        self.debug
            .focused()?
            .session
            .breakpoints()
            .get(path)?
            .iter()
            .find(|b| b.line == line)
    }

    /// Set or clear a plain breakpoint (1-based line). Clearing removes
    /// its options too. Every live session gets the file's new set.
    pub fn toggle_breakpoint(&mut self, path: &Path, line: u32) -> Result<bool, String> {
        if self.breakpoint(path, line).is_some() {
            self.remove_breakpoint(path, line)?;
            Ok(false)
        } else {
            self.set_breakpoint(path, line, BreakpointOptions::default(), true)?;
            Ok(true)
        }
    }

    /// Add a breakpoint or change one: its condition, hit count, log
    /// message (a logpoint) and whether it is on.
    pub fn set_breakpoint(
        &mut self,
        path: &Path,
        line: u32,
        options: BreakpointOptions,
        enabled: bool,
    ) -> Result<(), String> {
        if line == 0 {
            return Err("lines start at 1".into());
        }
        let options = options.normalized()?;
        let key = (path.to_path_buf(), line);
        if !self.breakpoints.entries.contains_key(&key) {
            let in_file = self.breakpoints.lines.get(path).map_or(0, BTreeSet::len);
            if in_file >= self.debug.limits.max_breakpoints_per_source {
                return Err("too many breakpoints in this file".into());
            }
            if self.breakpoints.count() >= crate::breakpoints::MAX_BREAKPOINTS {
                return Err("too many breakpoints in this workspace".into());
            }
        }
        self.breakpoints
            .lines
            .entry(path.to_path_buf())
            .or_default()
            .insert(line);
        self.breakpoints
            .entries
            .insert(key, BreakpointEntry { options, enabled });
        self.breakpoints_changed(Some(path))
    }

    /// Remove a breakpoint and its options.
    pub fn remove_breakpoint(&mut self, path: &Path, line: u32) -> Result<(), String> {
        self.breakpoints.entries.remove(&(path.to_path_buf(), line));
        if let Some(lines) = self.breakpoints.lines.get_mut(path) {
            lines.remove(&line);
            if lines.is_empty() {
                self.breakpoints.lines.remove(path);
            }
        }
        self.breakpoints_changed(Some(path))
    }

    /// Remove every breakpoint of the workspace (function ones too).
    pub fn clear_breakpoints(&mut self) -> Result<(), String> {
        let paths: Vec<PathBuf> = self.breakpoints.lines.keys().cloned().collect();
        self.breakpoints.lines.clear();
        self.breakpoints.entries.clear();
        self.breakpoints.functions.clear();
        let mut first = None;
        for path in paths {
            if let Err(e) = self.breakpoints_changed(Some(&path)) {
                first.get_or_insert(e);
            }
        }
        if let Err(e) = self.breakpoints_changed(None) {
            first.get_or_insert(e);
        }
        first.map_or(Ok(()), Err)
    }

    /// Save, mark, and send `path`'s breakpoints (or the function
    /// breakpoints, for `None`) to every live session.
    fn breakpoints_changed(&mut self, path: Option<&Path>) -> Result<(), String> {
        self.breakpoints.save();
        self.send_breakpoints(path, None)
    }

    /// Send the breakpoints of `path` (or the function breakpoints, for
    /// `None`) to every live session, each getting what its holder sees
    /// ([`Ide::held_breakpoints`]); only sessions `holder` answers for,
    /// when given. Nothing is saved.
    pub(crate) fn send_breakpoints(
        &mut self,
        path: Option<&Path>,
        only: Option<Holder>,
    ) -> Result<(), String> {
        self.mark(Invalidation::Debug);
        type View = (Option<Vec<SourceBreakpoint>>, Vec<FunctionBreakpoint>);
        let views: Vec<(u64, View)> = self
            .debug
            .sessions
            .iter()
            .filter(|a| a.session.state().is_live() && only.is_none_or(|h| h == a.holder))
            .map(|a| (a.id, a.holder))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|(id, h)| {
                let held = self.session_breakpoints(h, id);
                let specs = path.map(|p| held.sources.get(p).cloned().unwrap_or_default());
                (id, (specs, held.functions))
            })
            .collect();
        let mut first_error = None;
        for active in &mut self.debug.sessions {
            if !active.session.state().is_live() {
                continue;
            }
            let Some((_, (specs, functions))) = views.iter().find(|(id, _)| *id == active.id)
            else {
                continue;
            };
            let sent = match (path, specs) {
                (Some(path), Some(specs)) => active.session.set_source_breakpoints(path, specs),
                _ if active.session.capabilities().function_breakpoints => {
                    active.session.set_function_breakpoints(functions)
                }
                _ => Ok(()),
            };
            if let Err(e) = sent {
                first_error.get_or_insert(e.to_string());
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Function breakpoints of the workspace.
    pub fn function_breakpoints(&self) -> &[FunctionBreakpoint] {
        &self.breakpoints.functions
    }

    /// Replace the function breakpoints. Sessions whose debugger has no
    /// function breakpoints keep running without them (see
    /// [`Ide::debug_function_breakpoints`]).
    pub fn set_function_breakpoints(
        &mut self,
        breakpoints: Vec<FunctionBreakpoint>,
    ) -> Result<(), String> {
        if breakpoints.len() > ide_debug::breakpoints::MAX_FUNCTION_BREAKPOINTS {
            return Err(format!(
                "at most {} function breakpoints",
                ide_debug::breakpoints::MAX_FUNCTION_BREAKPOINTS
            ));
        }
        for b in &breakpoints {
            b.check()?;
        }
        self.breakpoints.functions = breakpoints;
        self.breakpoints_changed(None)
    }

    /// What the focused session's debugger said about the function
    /// breakpoints.
    pub fn debug_function_breakpoints(&self) -> &[ide_debug::FunctionBreakpointStatus] {
        self.debug
            .focused()
            .map_or(&[], |a| a.session.function_breakpoints())
    }

    /// The exception filters a session's debugger offers, and which are on
    /// (`(filter, label, on)`).
    pub fn debug_exception_filters(&self, id: u64) -> Vec<(String, String, bool)> {
        self.debug
            .sessions
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.session.exception_filters())
            .unwrap_or_default()
    }

    /// Turn on exactly `filters` for session `id`'s debugger. The choice is
    /// kept for that kind of debugger and applies to its live sessions.
    pub fn set_debug_exception_filters(
        &mut self,
        id: u64,
        filters: Vec<String>,
    ) -> Result<(), String> {
        self.mark(Invalidation::Debug);
        let adapter = self
            .debug
            .sessions
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.adapter_id.clone())
            .ok_or("no such debug session")?;
        let mut first_error = None;
        for active in &mut self.debug.sessions {
            if active.adapter_id == adapter
                && active.session.state().is_live()
                && let Err(e) = active.session.set_exception_filters(&filters)
            {
                first_error.get_or_insert(e.to_string());
            }
        }
        if let Some(e) = first_error {
            return Err(e);
        }
        self.breakpoints.exception_filters.insert(adapter, filters);
        self.breakpoints.save();
        Ok(())
    }

    /// Stop when the variable `name` of container `reference` (from the
    /// focused session's variables) is accessed. Belongs to that session.
    pub fn debug_add_data_breakpoint(
        &mut self,
        reference: i64,
        name: &str,
        access: ide_debug::DataAccess,
    ) -> Result<(), String> {
        self.with_session(|s| s.add_data_breakpoint(reference, name, access))
    }

    pub fn debug_remove_data_breakpoint(&mut self, index: usize) -> Result<(), String> {
        self.with_session(|s| s.remove_data_breakpoint(index))
    }

    /// The focused session's data breakpoints.
    pub fn debug_data_breakpoints(&self) -> &[ide_debug::DataBreakpoint] {
        self.debug
            .focused()
            .map_or(&[], |a| a.session.data_breakpoints())
    }

    // ---- sessions -------------------------------------------------------

    /// Start debugging with a provider's plan. Needs execution trust.
    /// Other sessions keep running (up to [`MAX_LIVE_SESSIONS`]); the new
    /// one is focused.
    pub fn start_debugging(&mut self, plan: LaunchPlan, label: &str) -> Result<u64, String> {
        self.start_debugging_masked(plan, label, Launched::default(), None, Holder::Person)
    }

    /// Start a session that `holder` answers for. A session an agent
    /// session holds is never focused and never moves the person's view.
    /// Only test builds have this until agent launches exist (AG-007);
    /// release builds cannot reach it (amendment 2).
    #[cfg(any(test, feature = "testing"))]
    pub fn start_debugging_held(
        &mut self,
        plan: LaunchPlan,
        label: &str,
        holder: Holder,
    ) -> Result<u64, String> {
        self.start_debugging_masked(plan, label, Launched::default(), None, holder)
    }

    /// [`Ide::start_debugging`], masking the secrets of `launched` in the session's
    /// console. `project` names the discovered project the program belongs
    /// to, when the caller knows it (a task run's project): its sources are
    /// the evidence for later stops even when the build output lies
    /// outside it (a `CARGO_TARGET_DIR` or `build.target-dir` elsewhere).
    pub(crate) fn start_debugging_masked(
        &mut self,
        plan: LaunchPlan,
        label: &str,
        launched: Launched,
        project: Option<&str>,
        holder: Holder,
    ) -> Result<u64, String> {
        self.mark(Invalidation::Debug);
        // An agent debugs only with an adapter whose inspection is verified
        // for its version (ADR 0077 amendment 4): fail closed.
        if let Holder::AgentSession(_) = holder {
            // The budget comes from `[ai.agent.limits]` as it is now; it
            // applies to reservations made from here on.
            let limits = self
                .settings()
                .ai
                .as_ref()
                .map(|ai| ai.agent.limits.configured())
                .unwrap_or_default();
            self.agent_process_pool().configure(limits);
            // Trees an earlier session left behind are removed or reported
            // first; an unconfirmed one blocks agent debugging until the
            // person confirms it (ADR 0102 section 2).
            if let Some(why) = self.agent_recover_residuals() {
                return Err(why);
            }
            // Versions are confirmed by the full tool discovery (the quick
            // one runs nothing): say so rather than call it unverified.
            if plan.adapter_version.is_none() && self.toolchains_discovering() {
                return Err(format!(
                    "agents cannot debug with `{}` yet: its version is still being checked; try again when tool discovery finishes",
                    plan.adapter_id
                ));
            }
            crate::agent_observe::verified_adapter(
                &plan.adapter_id,
                plan.adapter_version.as_deref(),
            )?;
        }
        self.debug.make_room()?;
        // Authorised by the root that owns the debuggee's folder (the
        // primary root for a folder outside every root).
        let home = self
            .owner_root(&plan.cwd)
            .or_else(|| self.workspace())
            .map(|r| r.root().to_path_buf())
            .ok_or("no workspace is open")?;
        let authorization = self.authorize_in(Permission::WorkspaceExecution, &home)?;
        // The debuggee and adapter run at the plan's folders; inside any
        // root they must be allowed there (and everything they can reach),
        // and a program inside a root must not come from a restricted
        // folder.
        for scope in [&plan.cwd, &plan.adapter.cwd] {
            if self.owner_root(scope).is_some() {
                self.authorize_scope(Permission::WorkspaceExecution, scope)?;
            }
        }
        if let DebugRequest::Launch { program, .. } = &plan.request
            && self.owner_root(program).is_some()
        {
            self.authorize_in(Permission::WorkspaceExecution, program)?;
            self.scope_check_for(Permission::WorkspaceExecution, program)
                .ok_or("no workspace is open")?
                .allows_path(program)?;
        }
        let built = match &plan.request {
            DebugRequest::Attach { process_id } => {
                match self.debug.attach_expected.take() {
                    Some(expected) if expected.pid == *process_id => {
                        crate::attach::inspect_again(&expected, &self.debug.supervisor)?
                    }
                    _ => crate::attach::inspect(*process_id, &self.debug.supervisor)?,
                };
                None
            }
            DebugRequest::Launch { program, .. } => {
                // A program inside the project that is not a source file is
                // a build output: remember when it was built.
                std::fs::metadata(program).and_then(|m| m.modified()).ok()
            }
            // A module runs from source: nothing was built.
            DebugRequest::Module { .. } => None,
            // Checked here too, whoever made the plan: a debugger reaches
            // this computer only (P4-026; off-machine endpoints wait for
            // the remote-development approval).
            DebugRequest::Connect { host, port } => {
                crate::attach::check_endpoint(host, *port)?;
                None
            }
            DebugRequest::Page { url, .. } => {
                crate::run_pages::local_page(url)?;
                None
            }
        };
        let id = self.debug.next_id;
        self.debug.next_id += 1;
        let spec = LaunchSpec {
            adapter: AdapterCommand {
                program: plan.adapter.program.clone(),
                args: plan.adapter.args.clone(),
                cwd: plan.adapter.cwd.clone(),
                env: plan.adapter.env.clone().into_iter().collect(),
            },
            adapter_id: plan.adapter_id.clone(),
            request: match plan.request {
                DebugRequest::Launch { .. }
                | DebugRequest::Module { .. }
                | DebugRequest::Page { .. } => RequestKind::Launch,
                DebugRequest::Attach { .. } | DebugRequest::Connect { .. } => RequestKind::Attach,
            },
            arguments: plan.arguments.clone(),
            target: self.target_of(&plan.adapter.cwd),
            transport: match plan.transport {
                AdapterTransport::Stdio => Transport::Stdio,
                AdapterTransport::Server => Transport::Server,
                AdapterTransport::Endpoint => match &plan.request {
                    DebugRequest::Connect { port, .. } => Transport::Connect { port: *port },
                    _ => {
                        return Err(
                            "the debugger asked to connect to an endpoint the person did not name"
                                .into(),
                        );
                    }
                },
                AdapterTransport::LanguageServer { .. } => Transport::Deferred,
            },
            holder,
        };
        let held = match &plan.transport {
            AdapterTransport::LanguageServer {
                language,
                resolve,
                start,
                handshake,
            } => {
                let folder = match &plan.request {
                    DebugRequest::Launch { program, .. } => program.clone(),
                    DebugRequest::Attach { .. }
                    | DebugRequest::Module { .. }
                    | DebugRequest::Connect { .. }
                    | DebugRequest::Page { .. } => plan.cwd.clone(),
                };
                let (key, config) = self.debug_language_server(&folder, language)?;
                self.services
                    .hold(&key, &config)
                    .map_err(|e| format!("the {language} language server could not start: {e}"))?;
                Some((
                    key.clone(),
                    Preparing {
                        key,
                        resolve: resolve.iter().cloned().collect(),
                        start: start.clone(),
                        handshake: handshake.clone(),
                        waiting: None,
                        deadline: Instant::now() + PREPARE_TIMEOUT,
                    },
                ))
            }
            _ => None,
        };
        let mut breakpoints = self.held_breakpoints(holder);
        breakpoints.exception_filters = self
            .breakpoints
            .exception_filters
            .get(&plan.adapter_id)
            .cloned();
        let waker = Arc::clone(&self.waker);
        let session = DebugSession::start(
            &spec,
            Owner {
                workspace: authorization.root.clone(),
                provider: format!("debug:{}", plan.adapter_id),
                operation: id,
            },
            &self.debug.supervisor,
            self.debug.limits.clone(),
            Some(waker),
            &breakpoints,
        )
        .map_err(|e| match e {
            ide_debug::SessionError::Connection(ide_debug::connection::ConnectionError::Spawn(
                ide_process::SpawnError::NotFound { program },
            )) => format!("the debug adapter `{program}` was not found"),
            other => other.to_string(),
        });
        let mut session = match session {
            Ok(session) => session,
            Err(e) => {
                if let Some((key, _)) = &held {
                    self.services.release(key);
                }
                return Err(e);
            }
        };
        let launch = launch_record(&plan, &launched).map(Arc::new);
        session.mask_values(launched.secret_values);
        // What the program was built from, for checking stops later. An
        // attached process has no known build: its sources stay unknown. A
        // page loads its sources again whenever they change.
        let evidence = Arc::new(Mutex::new(Evidence::default()));
        let program = match &plan.request {
            DebugRequest::Launch { program, .. } => program.clone(),
            // A module runs from its project's folder (checked above).
            DebugRequest::Module { .. } => plan.cwd.clone(),
            DebugRequest::Attach { .. }
            | DebugRequest::Connect { .. }
            | DebugRequest::Page { .. } => {
                evidence.lock().unwrap_or_else(|p| p.into_inner()).done = true;
                let owner = project
                    .and_then(|id| self.project(id))
                    .and_then(|p| self.language_owner(&p.language));
                self.debug.sessions.push(Active {
                    id,
                    label: label.to_owned(),
                    session,
                    authorization,
                    built: None,
                    evidence,
                    adapter_id: plan.adapter_id.clone(),
                    adapter_version: plan.adapter_version.clone(),
                    locals_without_side_effects: plan.locals_without_side_effects,
                    provider: project.and_then(|p| self.debug_provider_of(p)),
                    attached: !matches!(plan.request, DebugRequest::Page { .. }),
                    launch: None,
                    profile: None,
                    parent: None,
                    position: None,
                    seen_version: 0,
                    preparing: None,
                    held: None,
                    owner,
                    holder,
                });
                self.debug_prepare(id, held);
                self.debug_focus_new(id, holder);
                return Ok(id);
            }
        };
        // The named project, else the program's active project context in
        // the shared model (P4-007), else the deepest project root holding
        // it, else the whole folder with the program's language. The
        // previous model counts while discovery re-runs after a manifest
        // change (a build writes `Cargo.lock`, for example).
        let (root, language) = project
            .and_then(|id| self.project(id))
            .or_else(|| self.project_context_for(&program))
            .or_else(|| {
                self.project_model()
                    .projects
                    .iter()
                    .filter(|p| program.starts_with(p.root()))
                    .max_by_key(|p| p.root().components().count())
                    .and_then(|p| self.project(p.id()))
            })
            .map(|p| (p.root.clone(), p.language.clone()))
            .unwrap_or_else(|| {
                (
                    authorization.root.clone(),
                    self.languages.detect(&program).id.clone(),
                )
            });
        let extensions = self
            .languages
            .get(&language)
            .map(|l| l.extensions.clone())
            .unwrap_or_default();
        record_sources(
            root,
            extensions,
            Arc::clone(&evidence),
            Arc::clone(&self.waker),
        );
        self.debug.sessions.push(Active {
            id,
            label: label.to_owned(),
            session,
            authorization,
            built: built.filter(|_| {
                !program
                    .extension()
                    .is_some_and(|e| ["py", "pyw"].iter().any(|x| e.eq_ignore_ascii_case(x)))
            }),
            evidence,
            adapter_id: plan.adapter_id.clone(),
            adapter_version: plan.adapter_version.clone(),
            locals_without_side_effects: plan.locals_without_side_effects,
            provider: project.and_then(|p| self.debug_provider_of(p)),
            attached: false,
            launch,
            profile: None,
            parent: None,
            position: None,
            seen_version: 0,
            preparing: None,
            held: None,
            owner: self.language_owner(&language),
            holder,
        });
        self.debug_prepare(id, held);
        self.debug_focus_new(id, holder);
        Ok(id)
    }

    /// A new session of the person's takes focus; one an agent session
    /// holds never does.
    fn debug_focus_new(&mut self, id: u64, holder: Holder) {
        if holder == Holder::Person {
            self.debug.focused = Some(id);
            self.prediction
                .invalidate(super::prediction::PredictionView::Hidden);
        }
    }

    fn debug_prepare(&mut self, id: u64, held: Option<(ServiceKey, Preparing)>) {
        if let Some((key, preparing)) = held
            && let Some(active) = self.debug.get_mut(id)
        {
            active.held = Some(key);
            active.preparing = Some(preparing);
            self.debug_prepare_step(id);
        }
    }

    /// The language server of `language` for the project holding
    /// `folder`, and its launch configuration; checked as when a document
    /// opens in it.
    fn debug_language_server(
        &mut self,
        folder: &Path,
        language: &str,
    ) -> Result<(ServiceKey, ServerConfig), String> {
        let language = ide_languages::LanguageId::new(language);
        let server = self
            .languages
            .get(&language)
            .and_then(|d| d.server.clone())
            .ok_or_else(|| format!("{language} has no language server to start its debugger"))?;
        if !self.profile.languages.allows(&server.id) {
            return Err(format!(
                "the {language} language server is turned off in this profile"
            ));
        }
        let root = self
            .service_root(folder, &language)
            .or_else(|| self.owner_root(folder).map(|w| w.root().to_path_buf()))
            .ok_or("no workspace is open")?;
        let key = ServiceKey {
            target: self.target_of(&root),
            root,
            server_id: server.id.clone(),
        };
        let config = self.launch_config(&server, &language, &key.root)?;
        self.authorize_scope(Permission::WorkspaceExecution, &key.root)?;
        Ok((key, config))
    }

    /// Move a language-server start along: send the next command once the
    /// server runs; fail the session if the server failed or took too long.
    fn debug_prepare_step(&mut self, id: u64) {
        let Some(active) = self.debug.get_mut(id) else {
            return;
        };
        let Some(preparing) = &active.preparing else {
            return;
        };
        if !active.session.state().is_live() {
            active.preparing = None;
            return;
        }
        if Instant::now() >= preparing.deadline {
            active.preparing = None;
            active.session.connect(Err(
                "the language server did not start the debugger in time".into(),
            ));
            return;
        }
        if preparing.waiting.is_some() {
            return;
        }
        let key = preparing.key.clone();
        match self.services.state(&key) {
            Some(ServiceState::Running) => {}
            Some(ServiceState::Failed { message }) => {
                let reason = format!("the language server failed: {message}");
                if let Some(active) = self.debug.get_mut(id) {
                    active.preparing = None;
                    active.session.connect(Err(reason));
                }
                return;
            }
            None => {
                if let Some(active) = self.debug.get_mut(id) {
                    active.preparing = None;
                    active
                        .session
                        .connect(Err("the language server stopped".into()));
                }
                return;
            }
            // Starting (or restarting): wait.
            Some(_) => return,
        }
        let tag = self.debug.next_command;
        self.debug.next_command += 1;
        let active = self.debug.get_mut(id).expect("checked");
        let preparing = active.preparing.as_mut().expect("checked");
        let (command, copy) = match preparing.resolve.pop_front() {
            Some(step) => (step.command, Some(step.copy)),
            None => (preparing.start.clone(), None),
        };
        preparing.waiting = Some((tag, copy));
        if let Err(e) =
            self.services
                .execute_command(&key, &command.command, command.arguments, tag)
        {
            let active = self.debug.get_mut(id).expect("checked");
            active.preparing = None;
            active.session.connect(Err(format!(
                "the language server could not run `{}`: {e}",
                command.command
            )));
        }
    }

    /// A language server answered a command sent for a debug session.
    pub(crate) fn debug_command_answered(
        &mut self,
        tag: u64,
        result: Result<serde_json::Value, String>,
    ) {
        let Some(id) = self
            .debug
            .sessions
            .iter()
            .find(|a| {
                a.preparing
                    .as_ref()
                    .is_some_and(|p| p.waiting.as_ref().is_some_and(|w| w.0 == tag))
            })
            .map(|a| a.id)
        else {
            return;
        };
        self.mark(Invalidation::Debug);
        let active = self.debug.get_mut(id).expect("found");
        let preparing = active.preparing.as_mut().expect("found");
        let (_, copy) = preparing.waiting.take().expect("found");
        let value = match result {
            Ok(value) => value,
            Err(reason) => {
                active.preparing = None;
                active.session.connect(Err(format!(
                    "the language server could not start the debugger: {reason}"
                )));
                return;
            }
        };
        match copy {
            // A resolve step: copy what it answered into the arguments.
            Some(copy) => {
                for (from, to) in copy {
                    let Some(found) = value.pointer(&from) else {
                        active.preparing = None;
                        active
                            .session
                            .connect(Err(format!("the language server's answer has no `{from}`")));
                        return;
                    };
                    if let Err(e) = active.session.set_launch_argument(&to, found.clone()) {
                        active.preparing = None;
                        active.session.connect(Err(e.to_string()));
                        return;
                    }
                }
                self.debug_prepare_step(id);
            }
            // The start command: its answer is the adapter's port.
            None => {
                let handshake = active.preparing.take().and_then(|p| p.handshake);
                active
                    .session
                    .connect(started_endpoint(&value, handshake.as_ref()));
            }
        }
    }

    /// Debug a source program (for example a Python file) of a project.
    pub fn debug_program(&mut self, project: &str, program: &Path) -> Result<u64, String> {
        self.debug_program_options(project, program, LaunchOptions::default(), Holder::Person)
    }

    /// A process as an attach picker shows it, checked against the
    /// attach policy ([`crate::attach`]); pass it back to
    /// [`Ide::debug_attach_to`].
    pub fn debug_attach_target(&self, process: u32) -> Result<crate::attach::AttachTarget, String> {
        crate::attach::inspect(process, &self.debug.supervisor)
    }

    /// Attach to the process the person picked, refused if it is no longer
    /// that process (its number was reused).
    pub fn debug_attach_to(
        &mut self,
        project: &str,
        target: &crate::attach::AttachTarget,
    ) -> Result<u64, String> {
        self.debug.attach_expected = Some(target.clone());
        let result = self.debug_attach(project, target.pid);
        self.debug.attach_expected = None;
        result
    }

    /// Attach the debugger to a running process with a project's debug
    /// provider. Only the person's own action calls this (the attach
    /// policy in [`crate::attach`] applies); detaching leaves the process
    /// running.
    pub fn debug_attach(&mut self, project: &str, process: u32) -> Result<u64, String> {
        self.debug_attach_with(project, process, None)
    }

    /// [`Ide::debug_attach`] with the debug adapter named `adapter`.
    pub(crate) fn debug_attach_with(
        &mut self,
        project: &str,
        process: u32,
        adapter: Option<String>,
    ) -> Result<u64, String> {
        let mut plan = self.debug_attach_plan_with(project, process, adapter)?;
        if let Some(provider) = self.debug_provider_of(project) {
            self.approve_declared_plan(&provider, &mut plan)?;
        }
        self.start_debugging(plan, &format!("process {process}"))
    }

    /// Attach to a program listening for a debugger at `endpoint`
    /// (`host:port` on this computer only; P4-026). The person's action
    /// only: agents never attach. Detaching leaves the program running.
    pub fn debug_attach_endpoint(&mut self, project: &str, endpoint: &str) -> Result<u64, String> {
        let mut plan = self.debug_endpoint_plan(project, endpoint)?;
        if let Some(provider) = self.debug_provider_of(project) {
            self.approve_declared_plan(&provider, &mut plan)?;
        }
        let label = match &plan.request {
            DebugRequest::Connect { host, port } => format!("{host}:{port}"),
            _ => endpoint.to_owned(),
        };
        self.start_debugging(plan, &label)
    }

    /// Open the page `url` of this computer in a browser under the
    /// debugger of `project` (P4-037). `root` holds the files the page is
    /// served from. The person's action only. The browser starts with an
    /// empty profile, deleted when the session ends; ending the session
    /// closes it.
    pub fn debug_page(&mut self, project: &str, url: &str, root: &Path) -> Result<u64, String> {
        let profile = crate::run_pages::PageProfile::new()?;
        let mut plan = self.debug_page_plan(project, url, root, profile.path())?;
        if let Some(provider) = self.debug_provider_of(project) {
            self.approve_declared_plan(&provider, &mut plan)?;
        }
        let id = self.start_debugging_masked(
            plan,
            url,
            Launched::default(),
            Some(project),
            Holder::Person,
        )?;
        if let Some(active) = self.debug.get_mut(id) {
            active.profile = Some(profile);
        }
        Ok(id)
    }

    /// Debug a source program with arguments (run configurations).
    pub fn debug_program_with(
        &mut self,
        project: &str,
        program: &Path,
        args: Vec<String>,
    ) -> Result<u64, String> {
        self.debug_program_options(
            project,
            program,
            LaunchOptions {
                args,
                ..Default::default()
            },
            Holder::Person,
        )
    }

    /// Debug a source program as a run configuration describes it: its
    /// arguments, variables (secrets masked in the console) and folder.
    pub(crate) fn debug_program_options(
        &mut self,
        project: &str,
        program: &Path,
        mut options: LaunchOptions,
        holder: Holder,
    ) -> Result<u64, String> {
        self.add_project_env_to_launch(Some(project), &mut options)?;
        let launched = Launched::from(&options);
        let mut plan = self.debug_launch_plan_for_program_with(project, program, options)?;
        if let Some(provider) = self.debug_provider_of(project) {
            self.approve_declared_plan(&provider, &mut plan)?;
        }
        let label = program
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.start_debugging_masked(plan, &label, launched, Some(project), holder)
    }

    /// Debug a module of `project` by name (Python's `python -m`) as a
    /// run configuration describes it.
    pub(crate) fn debug_module_options(
        &mut self,
        project: &str,
        module: &str,
        mut options: LaunchOptions,
        holder: Holder,
    ) -> Result<u64, String> {
        self.add_project_env_to_launch(Some(project), &mut options)?;
        let launched = Launched::from(&options);
        let mut plan = self.debug_launch_plan_for_module(project, module, options)?;
        if let Some(provider) = self.debug_provider_of(project) {
            self.approve_declared_plan(&provider, &mut plan)?;
        }
        self.start_debugging_masked(plan, module, launched, Some(project), holder)
    }

    /// Debug a module of `project` by name, with arguments.
    pub fn debug_module_with(
        &mut self,
        project: &str,
        module: &str,
        args: Vec<String>,
    ) -> Result<u64, String> {
        self.debug_module_options(
            project,
            module,
            LaunchOptions {
                args,
                ..Default::default()
            },
            Holder::Person,
        )
    }

    /// Debug an executable a task run reported building.
    pub fn debug_artifact(
        &mut self,
        run: super::tasks::RunId,
        target: &str,
    ) -> Result<u64, String> {
        self.debug_artifact_options(run, target, LaunchOptions::default())
    }

    /// [`Ide::debug_artifact`] for a session `holder` answers for, with
    /// extra adapter variables (real-adapter fixtures isolate `HOME`). Test
    /// builds only (amendment 2).
    #[cfg(any(test, feature = "testing"))]
    pub fn debug_artifact_held(
        &mut self,
        run: super::tasks::RunId,
        target: &str,
        holder: Holder,
        adapter_env: &[(&str, &str)],
    ) -> Result<u64, String> {
        let mut plan = self.debug_launch_plan_with(run, target, LaunchOptions::default())?;
        for (name, value) in adapter_env {
            plan.adapter.env.insert((*name).into(), (*value).into());
        }
        let project = self.tasks.run_project(run);
        self.start_debugging_masked(
            plan,
            target,
            Launched::default(),
            project.as_deref(),
            holder,
        )
    }

    /// [`Ide::debug_artifact`] as a run configuration describes it.
    pub(crate) fn debug_artifact_options(
        &mut self,
        run: super::tasks::RunId,
        target: &str,
        mut options: LaunchOptions,
    ) -> Result<u64, String> {
        let project = self.tasks.run_project(run);
        self.add_project_env_to_launch(project.as_deref(), &mut options)?;
        let launched = Launched::from(&options);
        let mut plan = self.debug_launch_plan_with(run, target, options)?;
        if let Some(provider) = project.as_deref().and_then(|p| self.debug_provider_of(p)) {
            self.approve_declared_plan(&provider, &mut plan)?;
        }
        self.start_debugging_masked(plan, target, launched, project.as_deref(), Holder::Person)
    }

    /// The debug provider of a discovered project and the provider
    /// contract it was written for.
    pub(crate) fn debug_provider_contract(
        &self,
        project: &str,
    ) -> Option<(
        ide_languages::provider::ProviderId,
        ide_contracts::ContractVersion,
    )> {
        let id = self.debug_provider_of(project)?;
        let version = self.providers.get(&id)?.contract();
        Some((id, version))
    }

    /// The extension that contributes `language`, if one does.
    pub(crate) fn language_owner(&self, language: &ide_languages::LanguageId) -> Option<String> {
        match &self.languages.get(language)?.source {
            ide_languages::DefinitionSource::Extension(id) => Some(id.clone()),
            _ => None,
        }
    }

    /// The debug provider of a discovered project.
    pub(crate) fn debug_provider_of(
        &self,
        project: &str,
    ) -> Option<ide_languages::provider::ProviderId> {
        let language = self.project(project)?.language.clone();
        self.languages
            .get(&language)?
            .providers
            .get(ProviderRole::Debug)
            .cloned()
    }

    /// The focused session (running, paused or just ended).
    pub fn debug_session(&self) -> Option<&DebugSession> {
        self.debug.focused().map(|a| &a.session)
    }

    /// The focused session's id and label.
    pub fn debug_label(&self) -> Option<(u64, &str)> {
        self.debug.focused().map(|a| (a.id, a.label.as_str()))
    }

    /// A session by id (focused or not), while it is kept.
    pub fn debug_session_by_id(&self, id: u64) -> Option<&DebugSession> {
        self.debug
            .sessions
            .iter()
            .find(|a| a.id == id)
            .map(|a| &a.session)
    }

    /// What the debugger was asked to start in session `id`, or in the
    /// session that started it; `None` for a program it joined. Secrets
    /// are not in it.
    pub fn debug_launch(&self, id: u64) -> Option<Arc<LaunchRecord>> {
        let session = self.debug.get(id)?;
        match (&session.launch, session.parent) {
            (Some(launch), _) => Some(Arc::clone(launch)),
            (None, Some(parent)) => self.debug.get(parent)?.launch.clone(),
            (None, None) => None,
        }
    }

    /// Every kept session, oldest first, for a session chooser.
    pub fn debug_sessions(&self) -> Vec<DebugSessionInfo> {
        self.debug
            .sessions
            .iter()
            .map(|a| DebugSessionInfo {
                id: a.id,
                label: a.label.clone(),
                state: a.session.state().clone(),
                attached: a.attached,
                focused: self.debug.focused == Some(a.id),
                parent: a.parent,
            })
            .collect()
    }

    /// Focus another session: the editor goes to where it is paused.
    pub fn debug_focus(&mut self, id: u64) -> Result<Vec<IdeEvent>, String> {
        let active = self.debug.get_mut(id).ok_or("no such debug session")?;
        let position = active.position.clone();
        self.debug.focused = Some(id);
        self.mark(Invalidation::Debug);
        self.prediction
            .invalidate(super::prediction::PredictionView::Hidden);
        let mut events = Vec::new();
        if let Some((path, line)) = position
            && path.is_file()
        {
            let position = Utf16Position {
                line: line.saturating_sub(1),
                character: 0,
            };
            self.go_to_path(&path, position, &mut events);
        }
        Ok(events)
    }

    /// The focused session's paused position, for highlighting (1-based
    /// line).
    pub fn debug_position(&self) -> Option<(&Path, u32)> {
        self.debug
            .focused()?
            .position
            .as_ref()
            .map(|(path, line)| (path.as_path(), *line))
    }

    fn with_session<T>(
        &mut self,
        f: impl FnOnce(&mut DebugSession) -> Result<T, ide_debug::SessionError>,
    ) -> Result<T, String> {
        let at = self.focused_target()?;
        Ok(self.with_session_at(at, f)?)
    }

    /// The focused session as an address, for the person's commands.
    fn focused_target(&self) -> Result<DebugTarget, DebugOpError> {
        self.debug
            .focused()
            .map(|a| DebugTarget::session(a.id))
            .ok_or(DebugOpError::NoSession)
    }

    /// Run `f` on the session `at` names, after checking that it is kept,
    /// that its folder still authorises it and, when `at` names a stop,
    /// that the program has not moved on since.
    fn with_session_at<T>(
        &mut self,
        at: DebugTarget,
        f: impl FnOnce(&mut DebugSession) -> Result<T, ide_debug::SessionError>,
    ) -> Result<T, DebugOpError> {
        let active = self
            .debug
            .sessions
            .iter()
            .find(|a| a.id == at.session)
            .ok_or(DebugOpError::NoSession)?;
        if !self.is_authorized(&active.authorization) {
            return Err(DebugOpError::Untrusted);
        }
        if let Some(seen) = at.stop {
            let current = active.session.suspend_generation();
            if seen != current {
                return Err(DebugOpError::Stale { seen, current });
            }
        }
        self.mark(Invalidation::Debug);
        let active = self.debug.get_mut(at.session).expect("checked");
        f(&mut active.session).map_err(|e| DebugOpError::Refused(e.to_string()))
    }

    /// The program of `session` moved: forget its paused position, and
    /// the prediction shown for it when it is the focused one.
    fn debug_moved(&mut self, session: u64) {
        if let Some(active) = self.debug.get_mut(session) {
            active.position = None;
        }
        if self.debug.focused == Some(session) {
            self.prediction
                .invalidate(super::prediction::PredictionView::Hidden);
        }
    }

    pub fn debug_continue(&mut self) -> Result<(), String> {
        let at = self.focused_target()?;
        Ok(self.debug_resume_at(at, Resume::Continue)?)
    }
    pub fn debug_step_over(&mut self) -> Result<(), String> {
        let at = self.focused_target()?;
        Ok(self.debug_resume_at(at, Resume::StepOver)?)
    }
    pub fn debug_step_in(&mut self) -> Result<(), String> {
        let at = self.focused_target()?;
        Ok(self.debug_resume_at(at, Resume::StepIn)?)
    }
    pub fn debug_step_out(&mut self) -> Result<(), String> {
        let at = self.focused_target()?;
        Ok(self.debug_resume_at(at, Resume::StepOut)?)
    }
    pub fn debug_pause(&mut self) -> Result<(), String> {
        let at = self.focused_target()?;
        Ok(self.debug_pause_at(at)?)
    }
    pub fn debug_load_more_frames(&mut self) -> Result<(), String> {
        let at = self.focused_target()?;
        Ok(self.debug_load_more_frames_at(at)?)
    }
    /// Whether the focused session's debugger lists a value's parts without
    /// running the program's code (its provider says so).
    pub fn debug_lists_values_without_code(&self) -> bool {
        self.debug
            .focused()
            .is_some_and(|a| a.locals_without_side_effects)
    }

    /// Read a thread's call stack without selecting it; it runs no program
    /// code.
    pub fn debug_request_thread_stack(&mut self, thread: i64) -> Result<(), String> {
        self.with_session(|s| s.request_thread_stack(thread))
    }

    /// The provider that knows the focused session's program.
    fn debug_focused_provider(&self) -> Option<&dyn LanguageProvider> {
        let id = self.debug.focused()?.provider.as_ref()?;
        self.providers.get(id).map(|p| &**p)
    }

    /// The functions a blocked thread of the focused program is in; empty
    /// when its language names none.
    pub fn debug_thread_waits(&self) -> Vec<WaitRule> {
        self.debug_focused_provider()
            .map(|p| p.thread_waits().to_vec())
            .unwrap_or_default()
    }

    /// What reading the focused program's tasks runs in it, when its
    /// language can list them.
    pub fn debug_task_query(&self) -> Option<&'static str> {
        Some(self.debug_focused_provider()?.task_query()?.runs)
    }

    /// Ask the paused program for its tasks. The person's own action: it
    /// runs code in the program.
    pub fn debug_request_tasks(&mut self) -> Result<(), String> {
        let query = self
            .debug_focused_provider()
            .and_then(|p| p.task_query())
            .ok_or("this program's tasks cannot be listed")?;
        self.with_session(|s| s.request_tasks(&query.expression))
    }

    /// The tasks read in this stop: `None` before they were asked for, and
    /// `Some(Ok(None))` while the program answers.
    pub fn debug_tasks(&self) -> Option<Result<Option<Tasks>, String>> {
        let provider = self.debug_focused_provider()?;
        Some(match self.debug_session()?.tasks_answer()? {
            WatchResult::Pending | WatchResult::NotEvaluated => Ok(None),
            WatchResult::Error(e) => Err(e.clone()),
            WatchResult::Value { value, .. } => provider.read_tasks(value).map(Some),
        })
    }

    pub fn debug_expand(&mut self, reference: i64) -> Result<(), String> {
        let at = self.focused_target()?;
        Ok(self.debug_expand_at(at, reference)?)
    }
    pub fn debug_collapse(&mut self, reference: i64) {
        self.mark(Invalidation::Debug);
        if let Some(active) = self.debug.focused_mut() {
            active.session.collapse(reference);
        }
    }
    pub fn debug_add_watch(&mut self, expression: &str) -> Result<u64, String> {
        self.with_session(|s| s.add_watch(expression))
    }
    pub fn debug_remove_watch(&mut self, id: u64) {
        self.mark(Invalidation::Debug);
        if let Some(active) = self.debug.focused_mut() {
            active.session.remove_watch(id);
        }
    }
    /// Evaluate a watch expression now. It may run the program's code.
    pub fn debug_evaluate_watch(&mut self, id: u64) -> Result<(), String> {
        self.with_session(|s| s.evaluate_watch(id))
    }

    /// Show another frame; the editor goes to its source.
    pub fn debug_select_frame(&mut self, frame: i64) -> Result<Vec<IdeEvent>, String> {
        let at = self.focused_target()?;
        Ok(self.debug_select_frame_at(at, frame, ViewEffects::Follow)?)
    }

    /// Inspect another thread of the paused program; the editor goes to
    /// its top frame.
    pub fn debug_select_thread(&mut self, thread: i64) -> Result<Vec<IdeEvent>, String> {
        let at = self.focused_target()?;
        Ok(self.debug_select_thread_at(at, thread, ViewEffects::Follow)?)
    }

    // ---- session-addressed operations (AG-002) --------------------------
    //
    // Each names its session (and, optionally, thread and stop) instead of
    // using focus. The person's commands above call them with the focused
    // session. With `ViewEffects::None`, or on a session an agent session
    // holds, nothing moves the person's view: no focus change, no editor
    // opened or scrolled, no caret moved.

    /// Continue or step the stopped program of `at.session`, from
    /// `at.thread` (or its current thread).
    pub fn debug_resume_at(&mut self, at: DebugTarget, how: Resume) -> Result<(), DebugOpError> {
        self.with_session_at(at, |s| s.resume(how, at.thread))?;
        self.debug_moved(at.session);
        Ok(())
    }

    /// Pause the running program of `at.session` (at `at.thread`, or its
    /// first thread).
    pub fn debug_pause_at(&mut self, at: DebugTarget) -> Result<(), DebugOpError> {
        self.with_session_at(at, |s| s.pause_thread(at.thread))
    }

    /// Load the next page of the stopped thread's frames.
    pub fn debug_load_more_frames_at(&mut self, at: DebugTarget) -> Result<(), DebugOpError> {
        self.with_session_at(at, DebugSession::load_more_frames)
    }

    /// Fetch the children of a scope or variable (`variablesReference`).
    pub fn debug_expand_at(&mut self, at: DebugTarget, reference: i64) -> Result<(), DebugOpError> {
        self.with_session_at(at, |s| s.expand(reference))
    }

    /// Select a frame of the stopped thread; its scopes are fetched.
    pub fn debug_select_frame_at(
        &mut self,
        at: DebugTarget,
        frame: i64,
        effects: ViewEffects,
    ) -> Result<Vec<IdeEvent>, DebugOpError> {
        let session_events = self.with_session_at(at, |s| s.select_frame(frame))?;
        let mut events = Vec::new();
        self.debug_events(at.session, session_events, &mut events, effects);
        // Another frame is another context: never show the old one's.
        if self.debug.focused == Some(at.session) {
            self.prediction_tick();
        }
        Ok(events)
    }

    /// Select another thread of the paused program; its frames are
    /// fetched.
    pub fn debug_select_thread_at(
        &mut self,
        at: DebugTarget,
        thread: i64,
        effects: ViewEffects,
    ) -> Result<Vec<IdeEvent>, DebugOpError> {
        let session_events = self.with_session_at(at, |s| s.select_thread(thread))?;
        let mut events = Vec::new();
        self.debug_events(at.session, session_events, &mut events, effects);
        if self.debug.focused == Some(at.session) {
            self.prediction_tick();
        }
        Ok(events)
    }

    /// Ask for the sources the program of `at.session` loaded.
    pub fn debug_request_loaded_sources_at(&mut self, at: DebugTarget) -> Result<(), DebugOpError> {
        self.with_session_at(at, DebugSession::request_loaded_sources)
    }

    /// Fetch a source the adapter serves by reference.
    pub fn debug_load_source_at(
        &mut self,
        at: DebugTarget,
        reference: i64,
    ) -> Result<(), DebugOpError> {
        self.with_session_at(at, |s| s.load_source(reference))
    }

    /// Disassemble from a frame's instruction pointer (read-only).
    pub fn debug_disassemble_at(
        &mut self,
        at: DebugTarget,
        reference: &str,
        instruction_offset: i64,
        count: u64,
    ) -> Result<(), DebugOpError> {
        self.with_session_at(at, |s| s.disassemble(reference, instruction_offset, count))
    }

    /// The adapter of a kept session: its `adapterID` and version.
    pub fn debug_adapter_of(&self, session: u64) -> Option<(String, Option<String>)> {
        self.debug
            .sessions
            .iter()
            .find(|a| a.id == session)
            .map(|a| (a.adapter_id.clone(), a.adapter_version.clone()))
    }

    /// Who answers for a kept session.
    pub fn debug_holder(&self, session: u64) -> Option<Holder> {
        self.debug
            .sessions
            .iter()
            .find(|a| a.id == session)
            .map(|a| a.holder)
    }

    /// End every live session `holder` answers for (children with their
    /// parents), selected by the core's own records, never by process id
    /// or name. Each session stops through its protocol and the adapter's
    /// tree is killed after the stop grace. Returns how many were asked.
    pub fn debug_stop_held(&mut self, holder: Holder) -> usize {
        let held: Vec<u64> = self
            .debug
            .sessions
            .iter()
            .filter(|a| a.holder == holder && a.session.state().is_live())
            .map(|a| a.id)
            .collect();
        for id in &held {
            self.debug_stop_session(*id);
        }
        held.len()
    }

    /// Hand session `id` and its child sessions, with their adapter
    /// process trees, from `from` to the person (takeover). Returns the
    /// sessions handed over; a session `from` does not hold is untouched.
    /// Each session moved comes with its adapter tree's hand-over result:
    /// the limits that remain, or why it failed (that tree was stopped).
    pub(crate) fn debug_transfer_to_person(
        &mut self,
        id: u64,
        from: Holder,
    ) -> Vec<(u64, Result<Vec<String>, String>)> {
        let mut moved = Vec::new();
        let mut queue = vec![id];
        while let Some(next) = queue.pop() {
            let Some(active) = self.debug.get_mut(next) else {
                continue;
            };
            if active.holder != from {
                continue;
            }
            active.holder = Holder::Person;
            let result = active.session.hand_over_to_person();
            moved.push((next, result));
            queue.extend(
                self.debug
                    .sessions
                    .iter()
                    .filter(|a| a.parent == Some(next))
                    .map(|a| a.id),
            );
        }
        if !moved.is_empty() {
            self.mark(Invalidation::Debug);
        }
        moved
    }

    /// Where the debuggers of `holder`'s sessions put the breakpoint asked
    /// for at `path` line `line`, when an adapter moved it.
    pub(crate) fn debug_breakpoint_moved(
        &self,
        holder: Holder,
        path: &Path,
        line: u32,
    ) -> Option<u32> {
        self.debug
            .sessions
            .iter()
            .filter(|a| a.holder == holder)
            .find_map(|a| {
                a.session
                    .breakpoints()
                    .get(path)?
                    .iter()
                    .find(|s| s.line == line)?
                    .actual_line
                    .filter(|actual| *actual != line)
            })
    }

    /// Live sessions `holder` answers for (children included).
    pub(crate) fn debug_live_held(&self, holder: Holder) -> Vec<u64> {
        self.debug
            .sessions
            .iter()
            .filter(|a| a.holder == holder && a.session.state().is_live())
            .map(|a| a.id)
            .collect()
    }

    /// Whether session `id` is kept and still live.
    pub(crate) fn debug_session_live(&self, id: u64) -> bool {
        self.debug
            .sessions
            .iter()
            .any(|a| a.id == id && a.session.state().is_live())
    }

    /// Kill, at once, every adapter process tree `holder` answers for
    /// (forced cleanup after the grace period).
    pub(crate) fn debug_kill_held(&mut self, holder: Holder) -> usize {
        self.debug.supervisor.terminate_held(holder, Duration::ZERO)
    }

    /// Live adapter process trees `holder` answers for (supervisor
    /// records).
    pub fn debug_held_processes(&self, holder: Holder) -> Vec<u32> {
        self.debug
            .supervisor
            .held(holder)
            .into_iter()
            .map(|(pid, _)| pid)
            .collect()
    }

    /// Evaluate an expression typed in the debug console of the focused
    /// session. It may run the program's code and change its state, so it
    /// is only ever called for what the person typed; the answer arrives
    /// in the session's console.
    pub fn debug_evaluate_console(&mut self, expression: &str) -> Result<(), String> {
        self.with_session(|s| s.evaluate_console(expression))
    }

    /// Ask for the list of sources the focused session's program loaded.
    pub fn debug_request_loaded_sources(&mut self) -> Result<(), String> {
        let at = self.focused_target()?;
        Ok(self.debug_request_loaded_sources_at(at)?)
    }

    /// Fetch a source the adapter serves by reference (generated or
    /// decompiled code); read it with `debug_session()?.source_text(r)`.
    pub fn debug_load_source(&mut self, reference: i64) -> Result<(), String> {
        let at = self.focused_target()?;
        Ok(self.debug_load_source_at(at, reference)?)
    }

    /// Read the focused session's memory (native code, read-only, at most
    /// `ide_debug::MAX_MEMORY_READ` bytes); see `debug_session()?.memory()`.
    pub fn debug_read_memory(
        &mut self,
        reference: &str,
        offset: i64,
        count: u64,
    ) -> Result<(), String> {
        self.with_session(|s| s.read_memory(reference, offset, count))
    }

    /// Disassemble from a frame's instruction pointer; see
    /// `debug_session()?.disassembly()`.
    pub fn debug_disassemble(
        &mut self,
        reference: &str,
        instruction_offset: i64,
        count: u64,
    ) -> Result<(), String> {
        let at = self.focused_target()?;
        Ok(self.debug_disassemble_at(at, reference, instruction_offset, count)?)
    }

    /// Step one machine instruction.
    pub fn debug_step_instruction(&mut self, step: InstructionStep) -> Result<(), String> {
        let at = self.focused_target()?;
        self.with_session_at(at, |s| s.step_instruction(step))?;
        self.debug_moved(at.session);
        Ok(())
    }

    /// End the focused session (the program too; an attached process is
    /// detached from, not ended).
    pub fn debug_stop(&mut self) {
        if let Some(id) = self.debug.focused {
            self.debug_stop_session(id);
        }
    }

    /// End one session; the others keep running.
    pub fn debug_stop_session(&mut self, id: u64) {
        self.mark(Invalidation::Debug);
        // Its child sessions (and theirs) go with it.
        let mut doomed = vec![id];
        let mut i = 0;
        while i < doomed.len() {
            let parent = doomed[i];
            doomed.extend(
                self.debug
                    .sessions
                    .iter()
                    .filter(|a| a.parent == Some(parent))
                    .map(|a| a.id),
            );
            i += 1;
        }
        for id in doomed.iter().rev() {
            if let Some(active) = self.debug.get_mut(*id) {
                active.session.stop();
            }
        }
        if self.debug.focused == Some(id) {
            self.prediction
                .invalidate(super::prediction::PredictionView::Hidden);
        }
    }

    /// Kill, at once, the live sessions `which` selects by the root that
    /// authorised them and whether that still holds (trust revoked,
    /// folder removed or closed).
    pub(crate) fn debug_kill_where(&mut self, why: &str, which: impl Fn(&Path, bool) -> bool) {
        let doomed: Vec<u64> = self
            .debug
            .sessions
            .iter()
            .filter(|a| a.session.state().is_live())
            .filter(|a| which(&a.authorization.root, self.is_authorized(&a.authorization)))
            .map(|a| a.id)
            .collect();
        if doomed.is_empty() {
            return;
        }
        self.mark(Invalidation::Debug);
        for id in &doomed {
            if let Some(active) = self.debug.get_mut(*id) {
                active.session.kill();
                active.position = None;
            }
        }
        self.notices
            .push(Notice::Warning(format!("Debugging stopped: {why}")));
        if self.debug.focused.is_some_and(|f| doomed.contains(&f)) {
            self.prediction
                .invalidate(super::prediction::PredictionView::Hidden);
        }
    }

    /// Kill every live session (the workspace closes).
    pub(crate) fn debug_kill(&mut self, why: &str) {
        self.debug_kill_where(why, |_, _| true);
    }

    /// Whether the selected frame's source is what was running.
    pub fn debug_source_match(&self, path: &Path) -> SourceMatch {
        let Some(active) = self.debug.focused() else {
            return SourceMatch::Unknown;
        };
        if self
            .documents
            .values()
            .any(|d| d.path == path && d.is_dirty())
        {
            return SourceMatch::Changed("the file has unsaved edits".into());
        }
        let evidence = active.evidence.lock().unwrap_or_else(|p| p.into_inner());
        if !evidence.done {
            return SourceMatch::Unknown;
        }
        let Some(recorded) = evidence.hashes.get(path) else {
            return SourceMatch::Unknown;
        };
        let Ok((bytes, _)) = crate::fsio::read_bounded(path, MAX_HASHED_LEN) else {
            return SourceMatch::Changed("the file is gone or can no longer be read".into());
        };
        if content_hash(&bytes) != *recorded {
            return SourceMatch::Changed("the file changed after debugging started".into());
        }
        if let Some(built) = active.built
            && std::fs::metadata(path)
                .and_then(|m| m.modified())
                .is_ok_and(|modified| modified > built)
        {
            return SourceMatch::Changed("the file changed after the program was built".into());
        }
        SourceMatch::Verified
    }

    /// What was observed in the current stop, with whether its top frame's
    /// source is verified. Read-only; it never asks the adapter anything.
    pub fn debug_snapshot(&self) -> Option<(StopSnapshot, SourceMatch)> {
        let snapshot = self.debug.focused()?.session.snapshot()?;
        let source = snapshot
            .frames
            .iter()
            .find(|f| Some(f.id) == snapshot.selected_frame)
            .and_then(|f| f.path.as_deref())
            .map_or(SourceMatch::Unknown, |p| self.debug_source_match(p));
        Some((snapshot, source))
    }

    // ---- polling ----------------------------------------------------------

    pub(crate) fn debug_tick(&mut self, now: Instant, events: &mut Vec<IdeEvent>) {
        let ids: Vec<u64> = self.debug.sessions.iter().map(|a| a.id).collect();
        for id in ids {
            let Some(active) = self.debug.get_mut(id) else {
                continue;
            };
            let session_events = active.session.poll(now);
            let version = active.session.version();
            let moved = version != active.seen_version;
            active.seen_version = version;
            if moved {
                self.mark(Invalidation::Debug);
            }
            self.debug_events(id, session_events, events, ViewEffects::Follow);
            self.debug_prepare_step(id);
            if let Some(active) = self.debug.get_mut(id)
                && !active.session.state().is_live()
            {
                active.profile = None;
                if let Some(key) = active.held.take() {
                    self.services.release(&key);
                }
            }
        }
        if self.prediction_tick() {
            self.mark(Invalidation::Debug);
            if !events.contains(&IdeEvent::Changed) {
                events.push(IdeEvent::Changed);
            }
        }
    }

    /// A document changed, opened, closed or was saved: the debugger view
    /// shows whether the stopped source still matches and which document
    /// shows it.
    pub(crate) fn debug_document_touched(&mut self) {
        if !self.debug.sessions.is_empty() {
            self.mark(Invalidation::Debug);
        }
    }

    /// Events of session `id`. A session that stops is focused (unless
    /// the focused one is paused too), so the editor shows where.
    fn debug_events(
        &mut self,
        id: u64,
        session_events: Vec<SessionEvent>,
        events: &mut Vec<IdeEvent>,
        effects: ViewEffects,
    ) {
        // Only the person's own sessions, and only when the operation
        // allows it, move the person's focus and editor.
        let quiet = effects == ViewEffects::None
            || self
                .debug
                .sessions
                .iter()
                .find(|a| a.id == id)
                .is_some_and(|a| a.holder != Holder::Person);
        let several = self.debug.sessions.len() > 1;
        let label = self
            .debug
            .sessions
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.label.clone())
            .unwrap_or_default();
        let named = |text: &str| {
            if several {
                format!("{text} ({label})")
            } else {
                text.to_owned()
            }
        };
        for event in session_events {
            match event {
                SessionEvent::Changed => {
                    if !events.contains(&IdeEvent::Changed) {
                        events.push(IdeEvent::Changed);
                    }
                    if let Some(active) = self.debug.get_mut(id)
                        && *active.session.state() != SessionState::Stopped
                    {
                        active.position = None;
                    }
                }
                SessionEvent::Location { path, line, column } => {
                    if let Some(active) = self.debug.get_mut(id) {
                        active.position = Some((path.clone(), line));
                    }
                    if quiet {
                        continue;
                    }
                    let focused_paused = self
                        .debug
                        .focused()
                        .is_some_and(|a| a.id != id && *a.session.state() == SessionState::Stopped);
                    if focused_paused {
                        continue;
                    }
                    if self.debug.focused != Some(id) {
                        self.debug.focused = Some(id);
                        self.prediction
                            .invalidate(super::prediction::PredictionView::Hidden);
                    }
                    if path.is_file() {
                        let position = Utf16Position {
                            line: line.saturating_sub(1),
                            character: column.saturating_sub(1),
                        };
                        self.go_to_path(&path, position, events);
                    }
                }
                SessionEvent::Ended => {
                    if let Some(active) = self.debug.get_mut(id) {
                        active.position = None;
                    }
                    events.push(IdeEvent::Notice(Notice::Info(named("Debugging ended."))));
                }
                SessionEvent::Failed(message) => {
                    if let Some(active) = self.debug.get_mut(id) {
                        active.position = None;
                    }
                    events.push(IdeEvent::Notice(Notice::Error(named(&format!(
                        "Debugging failed: {message}"
                    )))));
                }
                SessionEvent::ChildRequested => self.start_child_sessions(id),
            }
        }
    }

    /// Start the child sessions a session's adapter asked for: each joins
    /// the same adapter server, under the parent's authorization, with the
    /// workspace's breakpoints. Refused past the live-session limit, or
    /// when the parent no longer holds its authorization.
    fn start_child_sessions(&mut self, parent: u64) {
        let Some(active) = self.debug.get_mut(parent) else {
            return;
        };
        let requests = active.session.take_child_requests();
        for request in requests {
            let result = self.start_child_session(parent, &request);
            if let Some(active) = self.debug.get_mut(parent) {
                active.session.answer_child(request.seq, result.map(|_| ()));
            }
        }
    }

    fn start_child_session(
        &mut self,
        parent: u64,
        request: &ide_debug::ChildRequest,
    ) -> Result<u64, String> {
        let active = self
            .debug
            .sessions
            .iter()
            .find(|a| a.id == parent)
            .ok_or("the session ended")?;
        if !self.is_authorized(&active.authorization) {
            return Err("this folder is no longer trusted".into());
        }
        let port = active
            .session
            .server_port()
            .ok_or("this debug adapter is not a server")?;
        let name = request
            .configuration
            .get("name")
            .and_then(|n| n.as_str())
            .filter(|n| !n.trim().is_empty())
            .map(|n| n.chars().take(80).collect::<String>())
            .unwrap_or_else(|| "child".into());
        let label = format!("{} › {name}", active.label);
        let authorization = active.authorization.clone();
        let adapter_id = active.adapter_id.clone();
        let adapter_version = active.adapter_version.clone();
        let evidence = Arc::clone(&active.evidence);
        let locals_without_side_effects = active.locals_without_side_effects;
        let provider = active.provider.clone();
        let built = active.built;
        let target = active.session.target().clone();
        // A child answers to whoever its parent answers to.
        let holder = active.holder;
        self.mark(Invalidation::Debug);
        self.debug.make_room()?;
        // An agent session's child counts against its one live debug
        // session (D4): refused, not queued.
        self.agent_child_session(holder)?;
        let id = self.debug.next_id;
        self.debug.next_id += 1;
        let spec = LaunchSpec {
            // Joined to the parent's server: nothing is started.
            adapter: AdapterCommand {
                program: PathBuf::new(),
                args: Vec::new(),
                cwd: authorization.root.clone(),
                env: Vec::new(),
            },
            adapter_id: adapter_id.clone(),
            request: request.request,
            arguments: request.configuration.clone(),
            target,
            transport: Transport::Connect { port },
            holder,
        };
        let mut breakpoints = self.held_breakpoints(holder);
        breakpoints.exception_filters =
            self.breakpoints.exception_filters.get(&adapter_id).cloned();
        let session = DebugSession::start(
            &spec,
            Owner {
                workspace: authorization.root.clone(),
                provider: format!("debug:{adapter_id}"),
                operation: id,
            },
            &self.debug.supervisor,
            self.debug.limits.clone(),
            Some(Arc::clone(&self.waker)),
            &breakpoints,
        )
        .map_err(|e| e.to_string());
        let mut session = match session {
            Ok(session) => session,
            Err(e) => {
                self.agent_child_failed(holder);
                return Err(e);
            }
        };
        let mut parent_owner = None;
        let mut attached = request.request == RequestKind::Attach;
        if let Some(parent) = self.debug.sessions.iter().find(|a| a.id == parent) {
            session.inherit(&parent.session);
            attached |= parent.attached;
            parent_owner = parent.owner.clone();
        }
        self.debug.sessions.push(Active {
            id,
            label,
            session,
            authorization,
            built,
            evidence,
            adapter_id,
            adapter_version,
            locals_without_side_effects,
            provider,
            attached,
            launch: None,
            profile: None,
            parent: Some(parent),
            position: None,
            seen_version: 0,
            preparing: None,
            held: None,
            owner: parent_owner,
            holder,
        });
        self.agent_child_started(holder, id);
        Ok(id)
    }
}

/// Where a language server says its debug adapter listens: a port, or
/// `{port, host?, <token>?}`. A host must be loopback; a token the
/// provider declared becomes the bytes sent before the protocol.
fn started_endpoint(
    answer: &serde_json::Value,
    handshake: Option<&ServerHandshake>,
) -> Result<ide_debug::Endpoint, String> {
    let port_of = |v: &serde_json::Value| {
        v.as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .filter(|&p| p != 0)
    };
    let missing = || "the language server did not give the debugger's port".to_owned();
    if let Some(port) = port_of(answer) {
        return Ok(ide_debug::Endpoint::port(port));
    }
    let port = answer.get("port").and_then(port_of).ok_or_else(missing)?;
    if let Some(host) = answer.get("host") {
        let loopback = host.as_str().is_some_and(|h| {
            h == "localhost"
                || h.trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
        if !loopback {
            return Err(
                "the language server's debugger is not on this computer's loopback interface"
                    .into(),
            );
        }
    }
    let mut endpoint = ide_debug::Endpoint::port(port);
    if let Some(handshake) = handshake
        && let Some(token) = answer.pointer(&handshake.token)
    {
        let token = token
            .as_str()
            .filter(|t| {
                !t.is_empty()
                    && t.len() <= 512
                    && t.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
            .ok_or("the language server's debugger token is not usable")?;
        if handshake.prefix.len() + handshake.suffix.len() > 256 {
            return Err("the debugger's handshake is too long".into());
        }
        endpoint.handshake =
            Some(format!("{}{token}{}", handshake.prefix, handshake.suffix).into_bytes());
    }
    Ok(endpoint)
}
