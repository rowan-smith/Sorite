//! Supervision of external processes the IDE starts on the user's behalf
//! (language servers now; build tools, tasks and debug adapters later).
//!
//! Guarantees on supported platforms:
//! - **Typed launch.** Executable, argument vector, working directory and
//!   environment are explicit. Nothing goes through a shell.
//! - **Minimal environment.** By default only an allowlist of variables a
//!   toolchain needs is passed on; anything whose name looks like a secret
//!   is dropped.
//! - **Owned process tree.** On Unix the child leads a new process group;
//!   on Windows it is placed in a job object that kills every member when
//!   closed. Stopping terminates the whole tree, never an unrelated process.
//! - **No blocking in callers.** A monitor thread owns the wait and the
//!   reap; `kill` and `terminate` only signal. Output pipes are always
//!   drained and kept within fixed bounds.
//!
//! - **No windows.** Supervised processes are never interactive: on Windows
//!   they start without a console window (`CREATE_NO_WINDOW`). The
//!   integrated terminal is the interactive path (`ide-terminal`, a pseudo
//!   console), and debug targets are started by their adapters.
//! - **Counted.** Launches, failures and concurrency are counted process
//!   wide ([`launch_stats`]); failures are logged, rate limited, by
//!   executable name and owner only.
//!
//! The supervisor does not decide *whether* something may run: callers
//! check workspace trust before calling [`Supervisor::spawn`].

#[cfg(windows)]
mod agent_job;
pub mod budget;
#[cfg(unix)]
pub mod contained;
pub mod framing;
pub mod identity;
#[cfg(feature = "outbound")]
pub mod outbound;
mod output;
mod platform;
pub mod redaction;
pub mod session;
mod stats;
pub mod supervision;

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::{ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

pub use ide_contracts::wire::ExecutionTarget;
pub use identity::ExecutableIdentity;
/// Redact one line of process output for a log ([`redaction::Profile::Log`]).
pub use redaction::redact_log_line as redact;
pub use stats::{LaunchStats, ProviderCounts, launch_stats};
pub use supervision::{Decision, ServicePolicy, Stop, Supervision};

/// Who a process belongs to, for status, logs and clean-up.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Owner {
    /// Canonical workspace root.
    pub workspace: PathBuf,
    /// Provider, e.g. a language server id.
    pub provider: String,
    /// Operation or generation within the provider.
    pub operation: u64,
}

/// Who answers for a process tree: the person (every process today) or
/// an agent session (ADR 0076). Kept beside [`Owner`], which names the
/// provider operation; termination by holder never selects a process by
/// id or name ([`Supervisor::terminate_held`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Holder {
    #[default]
    Person,
    /// The agent session's id, assigned by the core's agent session
    /// subsystem; never taken from request data.
    AgentSession(u64),
}

/// Which inherited environment variables reach the child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvPolicy {
    /// Allowlisted toolchain, locale and system variables only.
    Minimal,
    /// Everything except variables that look like secrets.
    InheritWithoutSecrets,
    /// None, for a program that needs none (on Windows, where the system
    /// is: nothing starts without that).
    Nothing,
}

/// Never pass the variables `names` on to a child, under any policy: the
/// person's settings say that they hold a secret, and their names need not
/// show it. Names are only added, and count without case. A caller can still
/// set one for a child ([`ProcessSpec::env`]).
pub fn withhold_variables(names: impl IntoIterator<Item = String>) {
    output::withhold(names);
}

/// What this process passes on under [`EnvPolicy::Minimal`].
pub fn clean_environment() -> Vec<(OsString, OsString)> {
    output::filtered_env(EnvPolicy::Minimal, &[], std::env::vars_os())
}

/// What this process passes on under `policy`.
pub fn inherited_environment(policy: EnvPolicy) -> Vec<(OsString, OsString)> {
    output::filtered_env(policy, &[], std::env::vars_os())
}

/// Every variable a child started from `spec` gets, each name once: what is
/// passed on, then what the caller sets.
pub fn child_environment(spec: &ProcessSpec) -> Vec<(OsString, OsString)> {
    let mut env =
        output::filtered_env(spec.env_policy, &spec.inherit_prefixes, std::env::vars_os());
    for (name, value) in &spec.env {
        env.retain(|(n, _)| {
            // Names differ only in case for people on Windows.
            if cfg!(windows) {
                !n.eq_ignore_ascii_case(name)
            } else {
                n != name
            }
        });
        env.push((name.clone(), value.clone()));
    }
    env
}

/// Standard input of the child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Null,
    Piped,
}

/// Standard output of the child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMode {
    Null,
    /// Handed to the caller (e.g. a protocol transport).
    Piped,
    /// Collected up to `limit` bytes; the rest is drained and dropped.
    Capture {
        limit: usize,
    },
}

/// Standard error of the child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorMode {
    /// Kept as a bounded, redacted tail of lines ([`ProcessHandle::stderr_tail`]).
    Tail,
    /// Handed to the caller, who must drain it (e.g. a task output reader).
    Piped,
    /// Written into the same pipe as stdout, so the caller reads both in
    /// the order the child wrote them ([`ProcessHandle::take_merged`]).
    /// Needs [`OutputMode::Piped`]; separate pipes cannot keep that order.
    Merged,
}

/// Everything needed to launch one process.
#[derive(Debug, Clone)]
pub struct ProcessSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    /// Variables set explicitly, after the policy is applied.
    pub env: Vec<(OsString, OsString)>,
    pub env_policy: EnvPolicy,
    /// Under [`EnvPolicy::Minimal`], also pass on inherited variables whose
    /// names start with one of these prefixes (a toolchain's, such as
    /// `CARGO_`), still never one that looks like a secret.
    pub inherit_prefixes: Vec<String>,
    pub stdin: Input,
    pub stdout: OutputMode,
    pub stderr: ErrorMode,
    /// Lines of stderr kept for diagnostics ([`ErrorMode::Tail`]).
    pub stderr_lines: usize,
    /// Longer lines are truncated (applies to stderr).
    pub max_line_bytes: usize,
    /// Kill the tree if it is still running after this long.
    pub deadline: Option<Duration>,
    pub owner: Owner,
    /// Who answers for the tree (the person unless set).
    pub holder: Holder,
    /// Where the process runs. Only [`ExecutionTarget::Local`] can be
    /// launched: there is no remote transport (PF-011); any other target
    /// is refused with [`SpawnError::Target`], never run here instead.
    /// Left at `Local`, it becomes the target of the folder the process
    /// works in or for ([`place_folder`]).
    pub target: ExecutionTarget,
    /// The whole tree gives way when the processors are busy, so that a
    /// build cannot starve Sorite or a language server that starts (P4H-010).
    /// It has every processor that nothing else wants.
    pub gives_way: bool,
}

impl ProcessSpec {
    pub fn new(program: impl Into<PathBuf>, cwd: impl Into<PathBuf>, owner: Owner) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            cwd: cwd.into(),
            env: Vec::new(),
            env_policy: EnvPolicy::Minimal,
            inherit_prefixes: Vec::new(),
            stdin: Input::Null,
            stdout: OutputMode::Null,
            stderr: ErrorMode::Tail,
            stderr_lines: 40,
            max_line_bytes: 4096,
            deadline: None,
            owner,
            holder: Holder::Person,
            target: ExecutionTarget::Local,
            gives_way: false,
        }
    }

    /// See [`ProcessSpec::gives_way`].
    pub fn giving_way(mut self, gives_way: bool) -> Self {
        self.gives_way = gives_way;
        self
    }

    /// Set who answers for the tree.
    pub fn held_by(mut self, holder: Holder) -> Self {
        self.holder = holder;
        self
    }

    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.args
            .extend(args.into_iter().map(|a| a.as_ref().to_owned()));
        self
    }
}

/// Where to start a program that belongs to no folder, such as
/// `rustc --version`. Many programs read settings from the folder they start
/// in and every one above it, and some of those settings name code to run
/// (`rust-toolchain.toml`, `.yarnrc.yml`). On Linux every user of a machine
/// can put such a file in the temporary folder, so it is the root folder,
/// which only the system's administrator can write. On Windows it is the
/// temporary folder, which is each user's own.
pub fn neutral_folder() -> PathBuf {
    if cfg!(unix) {
        PathBuf::from("/")
    } else {
        std::env::temp_dir()
    }
}

/// `PATH` for one child that must not find programs everywhere this process
/// would: the program's own folder, then those of this process's `PATH`
/// that `keep` accepts. Relative folders never count.
pub fn child_path(
    program: &std::path::Path,
    keep: impl Fn(&std::path::Path) -> bool,
) -> Option<std::ffi::OsString> {
    let usual = std::env::var_os("PATH").unwrap_or_default();
    child_path_of(&usual, program, keep)
}

fn child_path_of(
    usual: &std::ffi::OsStr,
    program: &std::path::Path,
    keep: impl Fn(&std::path::Path) -> bool,
) -> Option<std::ffi::OsString> {
    let beside = program.parent().map(PathBuf::from);
    let folders = beside
        .into_iter()
        .chain(std::env::split_paths(usual))
        .filter(|folder| folder.is_absolute() && keep(folder));
    std::env::join_paths(folders).ok()
}

/// Synthetic targets whose processes run on this machine (tests only).
static EMULATED: Mutex<Vec<ExecutionTarget>> = Mutex::new(Vec::new());

/// Run processes of `target` on this machine. Only for the synthetic test
/// target (ide-core's `testing` feature), which stands in for a remote one
/// that has no transport yet; nothing a workspace contains can call it.
pub fn emulate_target_locally(target: ExecutionTarget) {
    let mut emulated = EMULATED.lock().unwrap_or_else(|e| e.into_inner());
    if !emulated.contains(&target) {
        emulated.push(target);
    }
}

/// Folders that belong to another target than this machine.
static ELSEWHERE: Mutex<Vec<(u64, PathBuf, ExecutionTarget)>> = Mutex::new(Vec::new());

/// Holds a folder on its target ([`place_folder`]); dropping it brings the
/// folder back to this machine.
#[derive(Debug)]
pub struct PlacedFolder(u64);

impl Drop for PlacedFolder {
    fn drop(&mut self) {
        let mut placed = ELSEWHERE.lock().unwrap_or_else(|e| e.into_inner());
        placed.retain(|(id, ..)| *id != self.0);
    }
}

/// Say that `folder` belongs to `target`: every process started for it that
/// names no target itself gets that one, so a caller that never thought of
/// targets cannot start it here instead.
pub fn place_folder(folder: PathBuf, target: ExecutionTarget) -> PlacedFolder {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut placed = ELSEWHERE.lock().unwrap_or_else(|e| e.into_inner());
    placed.push((id, folder, target));
    PlacedFolder(id)
}

/// The target `folder` belongs to: that of the innermost placed folder
/// around it, else this machine.
pub fn target_of_folder(folder: &std::path::Path) -> ExecutionTarget {
    let placed = ELSEWHERE.lock().unwrap_or_else(|e| e.into_inner());
    placed
        .iter()
        .filter(|(_, root, _)| folder.starts_with(root))
        .max_by_key(|(_, root, _)| root.components().count())
        .map_or(ExecutionTarget::Local, |(_, _, target)| target.clone())
}

/// Refuse to start `program` in `folder` when that folder's target has no
/// transport. For what does not start through a [`Supervisor`]
/// (pseudo-terminals).
pub fn check_folder(program: &str, folder: &std::path::Path) -> Result<(), SpawnError> {
    let target = target_of_folder(folder);
    match launchable(&target) {
        true => Ok(()),
        false => Err(SpawnError::Target {
            program: program.to_owned(),
            target,
        }),
    }
}

fn launchable(target: &ExecutionTarget) -> bool {
    *target == ExecutionTarget::Local
        || EMULATED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(target)
}

#[derive(Debug, thiserror::Error)]
pub enum SpawnError {
    #[error("`{program}` was not found")]
    NotFound { program: String },
    #[error("failed to start `{program}`: {source}")]
    Spawn {
        program: String,
        source: std::io::Error,
    },
    /// The process could not be placed under ownership; it was killed.
    #[error("could not take ownership of `{program}`'s process tree: {message}")]
    Containment { program: String, message: String },
    #[error("the supervisor is shutting down")]
    ShuttingDown,
    /// The spec names a target this build cannot launch on.
    #[error("`{program}` cannot run on {target:?}: no transport for that target")]
    Target {
        program: String,
        target: ExecutionTarget,
    },
}

/// Why a process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitReason {
    /// Exited on its own.
    Exited,
    /// Killed at the caller's request.
    Killed,
    /// Killed because [`ProcessSpec::deadline`] passed.
    DeadlineExceeded,
    /// An agent-held tree stopped because its holder went over the agent
    /// process budget (ADR 0102 section 5); the report's status says which
    /// limit.
    LimitExceeded,
}

#[derive(Debug, Clone)]
pub struct ExitReport {
    pub reason: ExitReason,
    /// Exit code, if the process exited normally.
    pub code: Option<i32>,
    pub success: bool,
    /// Human-readable status, e.g. "exit code 1" or "signal 9".
    pub status: String,
    /// Captured stdout ([`OutputMode::Capture`]).
    pub stdout: Vec<u8>,
    pub stdout_truncated: bool,
    /// Redacted stderr tail.
    pub stderr_tail: Vec<String>,
}

#[derive(Debug)]
struct State {
    /// The root was reaped; its id may now be reused, so no more signals.
    reaped: bool,
    /// Reason recorded by the first kill request.
    kill_reason: Option<ExitReason>,
    /// Force kill at this instant (after a graceful terminate or deadline).
    /// For a contained tree: kill the supervisor itself, unless the stop
    /// request has not been sent yet.
    kill_at: Option<Instant>,
    /// A contained tree's stop request went to its supervisor.
    stop_sent: bool,
    report: Option<ExitReport>,
}

struct Shared {
    pid: u32,
    /// Unique among every tree this process has started: tells a tree from
    /// a later one whose root got the same pid.
    serial: u64,
    /// File name of the program the tree was started with.
    program: Option<String>,
    owner: Owner,
    /// Who answers for the tree; changes only when the person takes over
    /// an agent session's tree.
    holder: Mutex<Holder>,
    state: Mutex<State>,
    changed: Condvar,
    tree: platform::Tree,
    stderr: Arc<Mutex<output::Tail>>,
    /// The supervisor of a contained tree (ADR 0102); `tree` is then the
    /// supervisor process, and the root is the supervisor's child.
    #[cfg(unix)]
    control: Option<Arc<contained::Control>>,
    /// An agent-held tree's budget and sampler (Windows, ADR 0102).
    #[cfg(windows)]
    agent: Option<Arc<agent_job::AgentJob>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("pid", &self.pid)
            .field("owner", &self.owner)
            .finish()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Shared {
    /// Kill the tree now, unless it was already reaped.
    fn kill(&self, reason: ExitReason) {
        let mut state = lock(&self.state);
        state.kill_reason.get_or_insert(reason);
        if !state.reaped && !self.stop_contained(&mut state, Duration::ZERO) {
            self.tree.kill();
        }
        self.changed.notify_all();
    }

    /// Ask the tree to stop, killing it after `grace`.
    fn terminate(&self, grace: Duration) {
        let mut state = lock(&self.state);
        if state.reaped {
            return;
        }
        state.kill_reason.get_or_insert(ExitReason::Killed);
        if self.stop_contained(&mut state, grace) {
            self.changed.notify_all();
            return;
        }
        self.tree.terminate();
        let at = Instant::now() + grace;
        state.kill_at = Some(state.kill_at.map_or(at, |t| t.min(at)));
        self.changed.notify_all();
    }

    /// A contained tree: ask its supervisor to remove it, and kill the
    /// supervisor itself if cleanup has not finished in time. `false` for
    /// a tree without a supervisor, or when the request could not be sent
    /// (then the caller kills the supervisor at once).
    #[cfg(unix)]
    fn stop_contained(&self, state: &mut State, grace: Duration) -> bool {
        let Some(control) = &self.control else {
            return false;
        };
        if state.stop_sent {
            return true;
        }
        if let Err(err) = control.terminate(grace) {
            log::warn!(
                "process {}: supervisor stop request failed: {err}",
                self.pid
            );
            return false;
        }
        state.stop_sent = true;
        let at = Instant::now() + grace + contained::ACK_WITHIN + contained::CLEANUP_WITHIN;
        state.kill_at = Some(state.kill_at.map_or(at, |t| t.min(at)));
        true
    }

    #[cfg(not(unix))]
    fn stop_contained(&self, _state: &mut State, _grace: Duration) -> bool {
        false
    }

    /// Kill a contained tree's supervisor (it stopped answering).
    #[cfg(unix)]
    fn kill_supervisor(&self) {
        let state = lock(&self.state);
        if !state.reaped {
            self.tree.kill();
        }
    }
}

/// Serial numbers of trees ([`TreeUsage::serial`]).
static TREE_SERIAL: AtomicU64 = AtomicU64::new(1);

/// One supervised tree as the operating system reports it
/// ([`Supervisor::usage`]). Each figure is `None` where unavailable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeUsage {
    /// The root process.
    pub pid: u32,
    /// Unique per tree for the life of this process.
    pub serial: u64,
    /// File name of the program the root was started with, as it was named
    /// then (`java` or `java.exe`).
    pub program: Option<String>,
    /// Every process in the tree (Windows: the job's process list).
    pub members: Option<Vec<u32>>,
    /// CPU time (user and kernel) of every process that has been in the
    /// tree, ended ones included.
    pub cpu_ns: Option<u64>,
    /// Processes in the tree now.
    pub active: Option<u32>,
    /// Windows working set of the root: resident pages, shared ones
    /// included.
    pub root_working_set_kib: Option<u64>,
    /// Windows private commit of the root: memory only it can use,
    /// whether resident or paged out.
    pub root_private_commit_kib: Option<u64>,
}

/// Memory of this process as Windows reports it (`None` elsewhere, and
/// where the system refuses).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProcessMemory {
    /// Working set: resident pages, shared ones included.
    pub working_set_kib: Option<u64>,
    /// Private commit: memory only this process can use, resident or not.
    pub private_commit_kib: Option<u64>,
}

/// This process's memory (Windows, through `win32job`'s safe query of the
/// current process). Other platforms read `/proc` or return nothing.
pub fn current_memory() -> ProcessMemory {
    #[cfg(windows)]
    {
        win32job::utils::get_process_memory_info(win32job::utils::get_current_process())
            .map(|m| ProcessMemory {
                working_set_kib: u64::try_from(m.working_set_size / 1024).ok(),
                private_commit_kib: u64::try_from(m.private_usage / 1024).ok(),
            })
            .unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        ProcessMemory::default()
    }
}

/// `Command::spawn`, retried a few times while the executable is busy.
///
/// On Unix, exec fails with ETXTBSY while any process still holds the
/// file open for writing. A tool that was just installed or copied can
/// hit this when another thread forks between the copy and its close:
/// the forked child holds the writer until its own exec. That window is
/// short, so a bounded retry (under 0.2 s in all) starts the program
/// instead of reporting a failure the person cannot act on.
fn spawn_retrying_busy(command: &mut Command) -> std::io::Result<std::process::Child> {
    const DELAYS_MS: [u64; 5] = [5, 10, 20, 40, 80];
    let mut delays = DELAYS_MS.iter();
    loop {
        match command.spawn() {
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                match delays.next() {
                    Some(ms) => thread::sleep(Duration::from_millis(*ms)),
                    None => return Err(err),
                }
            }
            other => return other,
        }
    }
}

/// The longest [`Supervisor::close`] waits for starts in progress.
const START_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
struct Registry {
    live: HashMap<u64, Arc<Shared>>,
    /// Starts in progress. On Windows a program is paused until it is in
    /// its job: if this process ended before that, it would stay behind,
    /// paused for ever, with the files and folders it holds.
    starting: usize,
    closed: bool,
}

/// One start in progress.
struct Starting<'a>(&'a Supervisor);

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        lock(&self.0.registry).starting -= 1;
        self.0.started.notify_all();
    }
}

/// Starts processes and keeps track of every live one, so the application
/// can shut down without leaving orphans.
#[derive(Debug, Clone, Default)]
pub struct Supervisor {
    registry: Arc<Mutex<Registry>>,
    /// A start ended, either way.
    started: Arc<Condvar>,
    next_id: Arc<AtomicU64>,
    /// The budget pool every agent-held tree this supervisor starts
    /// reserves its share from (one per workbench).
    agent_pool: Arc<budget::Pool>,
    /// Where agent-held trees' residual records are kept (ADR 0102); none
    /// when unset.
    record_dir: Option<Arc<std::path::Path>>,
}

/// A process just started, before it is registered.
struct Started {
    child: std::process::Child,
    tree: platform::Tree,
    /// The root's pid (for a contained tree, not the supervisor's).
    pid: u32,
    stdin: Option<ChildStdin>,
    stdout: Option<ChildStdout>,
    stderr: Option<ChildStderr>,
    merged: Option<std::io::PipeReader>,
    executable: String,
    started_at: Instant,
    #[cfg(unix)]
    control: Option<Arc<contained::Control>>,
    #[cfg(windows)]
    agent: Option<Arc<agent_job::AgentJob>>,
}

impl Supervisor {
    pub fn new() -> Self {
        Self::default()
    }

    /// The same, with agent-held trees reserving from `pool` (shared with
    /// other supervisors of the same workbench).
    pub fn with_agent_pool(mut self, pool: Arc<budget::Pool>) -> Self {
        self.agent_pool = pool;
        self
    }

    /// The same, keeping residual records of agent-held trees in `dir` (a
    /// private folder of the cache). A launch whose record cannot be
    /// written is refused.
    pub fn with_record_dir(mut self, dir: std::path::PathBuf) -> Self {
        self.record_dir = Some(Arc::from(dir));
        self
    }

    /// Where residual records are kept.
    pub fn record_dir(&self) -> Option<&std::path::Path> {
        self.record_dir.as_deref()
    }

    /// The pool agent-held trees reserve from.
    pub fn agent_pool(&self) -> &Arc<budget::Pool> {
        &self.agent_pool
    }

    /// Start a process. Never blocks on the child. `waker` (if any) is
    /// called from a background thread when the process ends.
    pub fn spawn(
        &self,
        mut spec: ProcessSpec,
        waker: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<ProcessHandle, SpawnError> {
        let _starting = {
            let mut registry = lock(&self.registry);
            if registry.closed {
                return Err(SpawnError::ShuttingDown);
            }
            registry.starting += 1;
            Starting(self)
        };
        let program = spec.program.display().to_string();
        // A caller that names no target gets that of the folder it works
        // in, or works for.
        for folder in [&spec.cwd, &spec.owner.workspace] {
            if spec.target == ExecutionTarget::Local {
                spec.target = target_of_folder(folder);
            }
        }
        if !launchable(&spec.target) {
            return Err(SpawnError::Target {
                program,
                target: spec.target,
            });
        }
        #[cfg(windows)]
        let resolved = {
            let path_var = spec
                .env
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
                .map(|(_, v)| std::ffi::OsString::from(v))
                .or_else(|| std::env::var_os("PATH"));
            windows_shim(&spec.program, path_var.as_deref())
        };
        #[cfg(not(windows))]
        let resolved: Option<PathBuf> = None;
        // Agent-held trees start under a supervisor of their own (ADR
        // 0102), never directly: without one they are refused.
        #[cfg(unix)]
        if spec.holder != Holder::Person {
            return self.spawn_contained(spec, waker, program);
        }
        let mut command = Command::new(resolved.as_deref().unwrap_or(&spec.program));
        command.args(&spec.args).current_dir(&spec.cwd);
        command.env_clear();
        command.envs(child_environment(&spec));
        command.stdin(match spec.stdin {
            Input::Null => Stdio::null(),
            Input::Piped => Stdio::piped(),
        });
        // One pipe for both streams when they are merged: the child's
        // writes keep their order.
        let mut merged = None;
        if spec.stderr == ErrorMode::Merged {
            if spec.stdout != OutputMode::Piped {
                return Err(SpawnError::Spawn {
                    program,
                    source: std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "merged stderr needs piped stdout",
                    ),
                });
            }
            let (reader, writer) = std::io::pipe().map_err(|source| SpawnError::Spawn {
                program: program.clone(),
                source,
            })?;
            let copy = writer.try_clone().map_err(|source| SpawnError::Spawn {
                program: program.clone(),
                source,
            })?;
            command.stdout(copy);
            command.stderr(writer);
            merged = Some(reader);
        } else {
            command.stdout(match spec.stdout {
                OutputMode::Null => Stdio::null(),
                OutputMode::Piped | OutputMode::Capture { .. } => Stdio::piped(),
            });
            command.stderr(Stdio::piped());
        }
        platform::prepare(&mut command);

        let executable = stats::executable_name(resolved.as_deref().unwrap_or(&spec.program));
        let started_at = Instant::now();
        let not_started = |source: std::io::Error| {
            stats::could_not_start(&spec.owner.provider, &executable, &source);
            if source.kind() == std::io::ErrorKind::NotFound {
                SpawnError::NotFound {
                    program: program.clone(),
                }
            } else {
                SpawnError::Spawn {
                    program: program.clone(),
                    source,
                }
            }
        };
        let not_owned = |err: std::io::Error| {
            stats::could_not_start(&spec.owner.provider, &executable, &err);
            SpawnError::Containment {
                program: program.clone(),
                message: err.to_string(),
            }
        };
        // Windows with a suspended start (E-02, test builds until it is
        // approved): the process is in its job before it runs anything.
        // Without one, an agent-held start is refused: never downgraded to
        // an assignment after the process already runs (ADR 0102 section 4).
        // An agent-held start reserves its holder's share first, so
        // concurrent launches cannot together exceed the pool, and runs
        // on the effective number of processors from its first instruction.
        #[cfg(windows)]
        let reservation = match spec.holder {
            Holder::AgentSession(id) => Some(
                self.agent_pool
                    .reserve(id)
                    .map_err(|m| not_owned(std::io::Error::other(m)))?,
            ),
            _ => None,
        };
        #[cfg(windows)]
        let affinity = reservation.as_ref().and_then(|r| {
            let system =
                win32job::utils::get_process_affinity_mask(win32job::utils::get_current_process())
                    .map(|(process, _)| process)
                    .ok()?;
            agent_job::affinity_for(r.budget.limits.cpu_millicores, system)
        });
        // Windows: every process starts suspended and is in its job before
        // it runs an instruction (E-02, approved 2026-12-19). A failure is
        // never retried as spawn-then-assign (ADR 0102 section 4).
        #[cfg(windows)]
        let owned = Some(
            platform::spawn_suspended_in_job(&mut command, affinity, spec.gives_way).map_err(
                |(err, started)| {
                    if started {
                        not_owned(err)
                    } else {
                        not_started(err)
                    }
                },
            )?,
        );
        #[cfg(not(windows))]
        let owned: Option<(std::process::Child, platform::Tree)> = None;
        let (mut child, tree) = match owned {
            Some(pair) => pair,
            None => {
                #[cfg(unix)]
                let started = if spec.gives_way {
                    platform::yielding(|| spawn_retrying_busy(&mut command))
                } else {
                    spawn_retrying_busy(&mut command)
                };
                #[cfg(not(unix))]
                let started = spawn_retrying_busy(&mut command);
                let mut child = started.map_err(not_started)?;
                match platform::Tree::adopt(&child) {
                    Ok(tree) => {
                        #[cfg(unix)]
                        if spec.gives_way {
                            platform::give_way(child.id());
                        }
                        (child, tree)
                    }
                    Err(err) => {
                        // Fail closed: a process we cannot own is not left
                        // running.
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(not_owned(err));
                    }
                }
            }
        };
        // The parent's copies of a merged pipe's writer go now, so the
        // reader sees the end once the child's tree is gone.
        drop(command);

        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let pid = child.id();
        #[cfg(windows)]
        let agent = reservation.map(|r| {
            let placement = match (affinity, tree.root_affinity()) {
                (None, _) => "no CPU placement (the budget covers every processor)".to_owned(),
                (Some(mask), Some((process, _))) if process == mask => format!(
                    "CPU placement: {} processors (job affinity, read back)",
                    mask.count_ones()
                ),
                (Some(mask), read) => format!(
                    "CPU placement: {} processors requested, not confirmed (read back {:?})",
                    mask.count_ones(),
                    read.map(|(p, _)| p)
                ),
            };
            let interval = self.agent_pool.sample_interval();
            let notes = agent_job::notes(&r, interval, &placement);
            agent_job::AgentJob::new(agent_job::tree_id(), r, notes)
        });
        let handle = self.finish_spawn(
            &spec,
            waker,
            Started {
                child,
                tree,
                pid,
                stdin,
                stdout,
                stderr,
                merged,
                executable,
                started_at,
                #[cfg(unix)]
                control: None,
                #[cfg(windows)]
                agent: agent.clone(),
            },
        );
        #[cfg(windows)]
        if let Some(agent) = agent {
            agent.attach(&handle.shared);
        }
        Ok(handle)
    }

    /// Start an agent-held tree under its own supervisor process: the
    /// tree's stdio are pipes created here and passed to the supervisor,
    /// which starts the root with them.
    #[cfg(unix)]
    fn spawn_contained(
        &self,
        spec: ProcessSpec,
        waker: Option<Arc<dyn Fn() + Send + Sync>>,
        program: String,
    ) -> Result<ProcessHandle, SpawnError> {
        use std::os::fd::OwnedFd;
        let executable = stats::executable_name(&spec.program);
        let fail = |source: std::io::Error| {
            stats::could_not_start(&spec.owner.provider, &executable, &source);
            SpawnError::Containment {
                program: program.clone(),
                message: source.to_string(),
            }
        };
        let io = |source: std::io::Error| SpawnError::Spawn {
            program: program.clone(),
            source,
        };
        let null_in = || std::fs::File::open("/dev/null").map(OwnedFd::from);
        let null_out = || {
            std::fs::OpenOptions::new()
                .write(true)
                .open("/dev/null")
                .map(OwnedFd::from)
        };
        let (child_stdin, stdin) = match spec.stdin {
            Input::Null => (null_in().map_err(io)?, None),
            Input::Piped => {
                let (r, w) = std::io::pipe().map_err(io)?;
                (OwnedFd::from(r), Some(ChildStdin::from(OwnedFd::from(w))))
            }
        };
        let mut merged = None;
        let (child_stdout, stdout, child_stderr, stderr) = if spec.stderr == ErrorMode::Merged {
            if spec.stdout != OutputMode::Piped {
                return Err(io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "merged stderr needs piped stdout",
                )));
            }
            let (r, w) = std::io::pipe().map_err(io)?;
            let copy = w.try_clone().map_err(io)?;
            merged = Some(r);
            (OwnedFd::from(copy), None, OwnedFd::from(w), None)
        } else {
            let (child_out, out) = match spec.stdout {
                OutputMode::Null => (null_out().map_err(io)?, None),
                OutputMode::Piped | OutputMode::Capture { .. } => {
                    let (r, w) = std::io::pipe().map_err(io)?;
                    (OwnedFd::from(w), Some(ChildStdout::from(OwnedFd::from(r))))
                }
            };
            let (r, w) = std::io::pipe().map_err(io)?;
            (
                child_out,
                out,
                OwnedFd::from(w),
                Some(ChildStderr::from(OwnedFd::from(r))),
            )
        };
        let env = child_environment(&spec);
        let holder_id = match spec.holder {
            Holder::AgentSession(id) => id,
            Holder::Person => 0,
        };
        let pool = &self.agent_pool;
        // Reserved before anything starts: concurrent launches cannot
        // together exceed the pool.
        let reservation = pool
            .reserve(holder_id)
            .map_err(|m| fail(std::io::Error::other(m)))?;
        let tree_id = contained::tree_id();
        let started_at = Instant::now();
        let launch = contained::launch(
            &tree_id,
            1,
            &reservation.budget.limits,
            pool.sample_interval(),
        )
        .map_err(fail)?;
        let request = contained::StartRequest {
            program: spec.program.clone(),
            args: spec.args.clone(),
            cwd: spec.cwd.clone(),
            env,
            gives_way: spec.gives_way,
        };
        let stdio = contained::Stdio3 {
            stdin: child_stdin,
            stdout: child_stdout,
            stderr: child_stderr,
        };
        let (mut child, control) = match launch.start(&request, stdio, 1) {
            Ok(started) => started,
            Err((mut child, err)) => {
                let _ = child.kill();
                let _ = child.wait();
                stats::could_not_start(&spec.owner.provider, &executable, &err);
                return Err(if err.kind() == std::io::ErrorKind::NotFound {
                    SpawnError::NotFound { program }
                } else {
                    SpawnError::Spawn {
                        program,
                        source: err,
                    }
                });
            }
        };
        let tree = match platform::Tree::adopt(&child) {
            Ok(tree) => tree,
            Err(err) => {
                // The supervisor removes the tree when its socket closes.
                let _ = child.kill();
                let _ = child.wait();
                return Err(fail(err));
            }
        };
        let control = Arc::new(control);
        // Recorded before Sorite relies on the tree, so a crash from here
        // on leaves something to recover. A configured folder that cannot
        // hold the record fails the launch closed.
        if let Some(dir) = self.record_dir.as_deref()
            && let Err(err) = control.record(dir)
        {
            let _ = control.terminate(Duration::ZERO);
            let _ = child.kill();
            let _ = child.wait();
            return Err(fail(std::io::Error::other(format!(
                "could not record the agent process tree: {err}"
            ))));
        }
        control.hold(reservation);
        let pid = control.root.0;
        if spec.gives_way {
            platform::give_way(pid);
        }
        let handle = self.finish_spawn(
            &spec,
            waker,
            Started {
                child,
                tree,
                pid,
                stdin,
                stdout,
                stderr,
                merged,
                executable,
                started_at,
                control: Some(Arc::clone(&control)),
            },
        );
        let weak = Arc::downgrade(&handle.shared);
        control.run_reader(Box::new(move || {
            if let Some(shared) = weak.upgrade() {
                shared.kill_supervisor();
            }
        }));
        Ok(handle)
    }

    /// The common part of a start: output readers, the registry, the
    /// watchdog and the monitor that reaps the process (for a contained
    /// tree, its supervisor) and publishes the report.
    fn finish_spawn(
        &self,
        spec: &ProcessSpec,
        waker: Option<Arc<dyn Fn() + Send + Sync>>,
        started: Started,
    ) -> ProcessHandle {
        let Started {
            mut child,
            tree,
            pid,
            stdin,
            mut stdout,
            mut stderr,
            merged,
            executable,
            started_at,
            #[cfg(unix)]
            control,
            #[cfg(windows)]
            agent,
        } = started;
        let stderr_tail = Arc::new(Mutex::new(output::Tail::default()));
        let shared = Arc::new(Shared {
            pid,
            serial: TREE_SERIAL.fetch_add(1, Ordering::Relaxed),
            program: (spec.program.file_name()).map(|n| n.to_string_lossy().into_owned()),
            owner: spec.owner.clone(),
            holder: Mutex::new(spec.holder),
            state: Mutex::new(State {
                reaped: false,
                kill_reason: None,
                kill_at: spec.deadline.map(|d| Instant::now() + d),
                stop_sent: false,
                report: None,
            }),
            changed: Condvar::new(),
            tree,
            stderr: Arc::clone(&stderr_tail),
            #[cfg(unix)]
            control: control.clone(),
            #[cfg(windows)]
            agent,
        });

        // Readers: always drain, never grow without bound.
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let mut readers = 0;
        if spec.stderr == ErrorMode::Tail
            && let Some(err) = stderr.take()
        {
            readers += 1;
            let done = done_tx.clone();
            let (lines, max) = (spec.stderr_lines, spec.max_line_bytes);
            spawn_thread("proc-stderr", move || {
                output::drain_lines(err, &stderr_tail, lines, max);
                let _ = done.send(());
            });
        }
        let capture = Arc::new(Mutex::new((Vec::new(), false)));
        if let OutputMode::Capture { limit } = spec.stdout
            && let Some(out) = stdout.take()
        {
            readers += 1;
            let done = done_tx.clone();
            let capture = Arc::clone(&capture);
            spawn_thread("proc-stdout", move || {
                let (bytes, truncated) = output::capture(out, limit);
                *lock(&capture) = (bytes, truncated);
                let _ = done.send(());
            });
        }
        drop(done_tx);

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        lock(&self.registry).live.insert(id, Arc::clone(&shared));
        stats::started(&spec.owner.provider, &executable);

        // Watchdog: deadlines and the forced kill after a graceful stop.
        {
            let shared = Arc::clone(&shared);
            spawn_thread("proc-watchdog", move || watchdog(&shared));
        }
        // Monitor: owns the child, waits, kills leftovers, reaps.
        {
            let shared = Arc::clone(&shared);
            let registry = Arc::clone(&self.registry);
            spawn_thread("proc-monitor", move || {
                #[allow(unused_mut)]
                let mut status = platform::wait_then_reap(&mut child, &shared);
                #[allow(unused_mut)]
                let mut limit: Option<String> = None;
                // A contained tree reports its root's exit, not the
                // supervisor's.
                #[cfg(unix)]
                if let Some(control) = &shared.control {
                    use std::os::unix::process::ExitStatusExt;
                    control.wait_settled(Duration::from_secs(2));
                    limit = control.limit_exceeded();
                    status = control
                        .root_status()
                        .and_then(|(code, signal)| contained::raw_status(code, signal))
                        .map(std::process::ExitStatus::from_raw);
                    if let Some(why) = control.failure() {
                        log::warn!("process {}: containment: {why}", shared.pid);
                    }
                    if let Some(done) = control.kernel_cleanup() {
                        log::warn!("process {}: {done}", shared.pid);
                    }
                    control.release();
                    match control.residual() {
                        Some(left) if !left.is_empty() => log::warn!(
                            "process {}: {} process(es) may still be running after cleanup",
                            shared.pid,
                            left.len()
                        ),
                        _ => {}
                    }
                }
                #[cfg(windows)]
                if let Some(agent) = &shared.agent {
                    limit = agent.limit_exceeded();
                    agent.release();
                }
                // Pipe readers finish once every writer is gone; an escaped
                // descendant could hold one open, so do not wait forever.
                let deadline = Instant::now() + Duration::from_millis(500);
                for _ in 0..readers {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if done_rx.recv_timeout(left).is_err() {
                        log::warn!("process {} left an output pipe open", shared.pid);
                        break;
                    }
                }
                let (stdout, stdout_truncated) = std::mem::take(&mut *lock(&capture));
                let stderr_tail = lock(&shared.stderr).lines.iter().cloned().collect();
                // Leave the registry before publishing the report, so anyone
                // who has seen the report also sees the process as gone.
                lock(&registry).live.remove(&id);
                {
                    let mut state = lock(&shared.state);
                    let reason = if limit.is_some() {
                        ExitReason::LimitExceeded
                    } else {
                        state.kill_reason.unwrap_or(ExitReason::Exited)
                    };
                    let success = status.as_ref().is_some_and(|s| s.success());
                    let described = status
                        .as_ref()
                        .map_or_else(|| "unknown status".into(), platform::describe);
                    stats::ended(
                        &shared.owner.provider,
                        shared.owner.operation,
                        &executable,
                        started_at.elapsed(),
                        success && reason == ExitReason::Exited,
                        &described,
                        reason,
                    );
                    state.report = Some(ExitReport {
                        reason,
                        code: status.as_ref().and_then(|s| s.code()),
                        success: status.as_ref().is_some_and(|s| s.success()),
                        status: match &limit {
                            Some(why) => format!("{why}; {described}"),
                            None => described.clone(),
                        },
                        stdout,
                        stdout_truncated,
                        stderr_tail,
                    });
                    shared.changed.notify_all();
                }
                // Owned by this thread and gone with it: it may hold a
                // watcher of this very process, which then would never go.
                if let Some(waker) = &waker {
                    waker();
                }
            });
        }

        ProcessHandle {
            shared,
            stdin,
            stdout,
            stderr,
            merged,
        }
    }

    /// Processes that have not been reaped yet.
    pub fn live(&self) -> Vec<(u32, Owner)> {
        lock(&self.registry)
            .live
            .values()
            .map(|s| (s.pid, s.owner.clone()))
            .collect()
    }

    /// Live trees held by `holder`.
    pub fn held(&self, holder: Holder) -> Vec<(u32, Owner)> {
        lock(&self.registry)
            .live
            .values()
            .filter(|s| *lock(&s.holder) == holder)
            .map(|s| (s.pid, s.owner.clone()))
            .collect()
    }

    /// Ask every live tree held by `holder` to stop, killing each after
    /// `grace`; trees of anyone else are untouched. Selection is by the
    /// supervisor's own records, never by process id or name. Does not
    /// wait. Returns how many trees were asked.
    pub fn terminate_held(&self, holder: Holder, grace: Duration) -> usize {
        let held: Vec<Arc<Shared>> = lock(&self.registry)
            .live
            .values()
            .filter(|s| *lock(&s.holder) == holder)
            .cloned()
            .collect();
        for shared in &held {
            shared.terminate(grace);
        }
        held.len()
    }

    /// What the operating system reports for each live tree, read through
    /// what the supervisor already holds (on Windows, each tree's job
    /// object and root handle). Empty elsewhere: there the resource
    /// monitor reads the process table instead.
    pub fn usage(&self) -> Vec<TreeUsage> {
        let live: Vec<Arc<Shared>> = lock(&self.registry).live.values().cloned().collect();
        live.iter()
            .filter(|s| !lock(&s.state).reaped)
            .map(|s| {
                #[cfg(windows)]
                let usage = s.tree.usage();
                #[cfg(not(windows))]
                let usage = TreeUsage::default();
                TreeUsage {
                    pid: s.pid,
                    serial: s.serial,
                    program: s.program.clone(),
                    ..usage
                }
            })
            .collect()
    }

    /// Start nothing more, and wait for starts in progress, which take
    /// milliseconds unless the system holds them up ([`START_WAIT`]). What
    /// runs is left alone. Called before the program ends.
    pub fn close(&self) {
        let deadline = Instant::now() + START_WAIT;
        let mut registry = lock(&self.registry);
        registry.closed = true;
        while registry.starting > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                log::warn!(
                    "{} program(s) still being started at the end",
                    registry.starting
                );
                return;
            }
            registry = self
                .started
                .wait_timeout(registry, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }

    /// Refuse new processes, kill every live tree and wait up to `timeout`
    /// for them to be reaped. Returns how many were still unreaped.
    pub fn shutdown(&self, timeout: Duration) -> usize {
        self.close();
        let live: Vec<_> = lock(&self.registry).live.values().cloned().collect();
        for shared in &live {
            shared.kill(ExitReason::Killed);
        }
        let deadline = Instant::now() + timeout;
        live.iter()
            .filter(|s| wait_report(s, deadline).is_none())
            .count()
    }
}

/// A bare program name that is only installed as a `.cmd` or `.bat` shim
/// (npm installs `pyright-langserver` that way on Windows). `Command` looks
/// for `<name>.exe` only, so the shim is found here, in the absolute
/// entries of `PATH`; an `.exe` of the same name wins and is left to
/// `Command`. Arguments to a batch file are escaped by the standard
/// library, which refuses arguments it cannot pass safely.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_shim(program: &std::path::Path, path_var: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let name = program.to_str()?;
    if program.components().count() != 1 || program.extension().is_some() {
        return None;
    }
    for dir in std::env::split_paths(path_var?).filter(|d| d.is_absolute()) {
        if dir.join(format!("{name}.exe")).is_file() {
            return None;
        }
        for ext in ["cmd", "bat"] {
            let candidate = dir.join(format!("{name}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn spawn_thread(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(err) = thread::Builder::new().name(name.into()).spawn(f) {
        log::error!("could not start {name} thread: {err}");
    }
}

fn watchdog(shared: &Shared) {
    let mut state = lock(&shared.state);
    loop {
        if state.reaped {
            return;
        }
        match state.kill_at {
            Some(at) if Instant::now() >= at => {
                if state.kill_reason.is_none() {
                    state.kill_reason = Some(ExitReason::DeadlineExceeded);
                }
                state.kill_at = None;
                // A contained tree's deadline first asks its supervisor
                // (which sets a new `kill_at` for the supervisor itself);
                // once that has passed too, the supervisor is killed.
                let asked = !state.stop_sent && shared.stop_contained(&mut state, Duration::ZERO);
                if !asked {
                    shared.tree.kill();
                }
            }
            Some(at) => {
                let wait = at.saturating_duration_since(Instant::now());
                state = shared
                    .changed
                    .wait_timeout(state, wait)
                    .unwrap_or_else(|p| p.into_inner())
                    .0;
            }
            None => {
                state = shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(|p| p.into_inner());
            }
        }
    }
}

fn wait_report(shared: &Shared, deadline: Instant) -> Option<ExitReport> {
    let mut state = lock(&shared.state);
    loop {
        if let Some(report) = &state.report {
            return Some(report.clone());
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        state = shared
            .changed
            .wait_timeout(state, left)
            .unwrap_or_else(|p| p.into_inner())
            .0;
    }
}

/// A running (or finished) supervised process. Dropping it kills the tree
/// without waiting.
#[derive(Debug)]
pub struct ProcessHandle {
    shared: Arc<Shared>,
    stdin: Option<ChildStdin>,
    stdout: Option<ChildStdout>,
    stderr: Option<ChildStderr>,
    merged: Option<std::io::PipeReader>,
}

impl ProcessHandle {
    pub fn pid(&self) -> u32 {
        self.shared.pid
    }

    pub fn owner(&self) -> &Owner {
        &self.shared.owner
    }

    pub fn holder(&self) -> Holder {
        *lock(&self.shared.holder)
    }

    /// Hand the tree to `holder` (the person taking over an agent
    /// session's tree). Termination by the old holder no longer reaches it.
    /// A contained tree is handed over through its supervisor
    /// ([`hand_over_to_person`](Self::hand_over_to_person)); if that
    /// fails the tree is removed and stays with its holder.
    pub fn set_holder(&self, holder: Holder) {
        if holder == Holder::Person
            && self.is_contained()
            && let Err(why) = self.hand_over_to_person()
        {
            log::warn!("process {}: hand-over failed: {why}", self.shared.pid);
        }
        if holder != Holder::Person || !self.is_contained() {
            *lock(&self.shared.holder) = holder;
        }
    }

    /// The supervisor process of a contained tree.
    pub fn supervisor_pid(&self) -> Option<u32> {
        #[cfg(unix)]
        if let Some(control) = &self.shared.control {
            return Some(control.supervisor_pid);
        }
        None
    }

    /// Whether the tree runs under a supervisor of its own (ADR 0102).
    pub fn is_contained(&self) -> bool {
        #[cfg(unix)]
        {
            self.shared.control.is_some()
        }
        #[cfg(windows)]
        {
            self.shared.agent.is_some()
        }
        #[cfg(not(any(unix, windows)))]
        {
            false
        }
    }

    /// What the supervisor of a contained tree set up (one line per
    /// limit, with its tier); empty otherwise.
    pub fn containment_notes(&self) -> Vec<String> {
        #[cfg(unix)]
        if let Some(control) = &self.shared.control {
            return control.notes.clone();
        }
        #[cfg(windows)]
        if let Some(agent) = &self.shared.agent {
            return agent.notes.clone();
        }
        Vec::new()
    }

    /// Takeover of a contained tree (ADR 0102 section 7, steps 3 and 4):
    /// the supervisor moves to the next generation, lifts what it can and
    /// from then on leaves the tree running when Sorite goes away; older
    /// stop requests, even ones already sent, are refused. Waits up to 2 s
    /// for the acknowledgement; without it the supervisor is killed, the
    /// tree is removed and an error returned. On success the holder is the
    /// person and the limits that remain are returned. A tree without a
    /// supervisor just changes holder.
    pub fn hand_over_to_person(&self) -> Result<Vec<String>, String> {
        #[cfg(unix)]
        if let Some(control) = &self.shared.control {
            if self.holder() == Holder::Person {
                return Err("the tree is already the person's".into());
            }
            return match control.transfer() {
                Ok(remaining) => {
                    *lock(&self.shared.holder) = Holder::Person;
                    Ok(remaining)
                }
                Err(why) => {
                    self.kill();
                    Err(why)
                }
            };
        }
        #[cfg(windows)]
        if let Some(agent) = &self.shared.agent {
            if self.holder() == Holder::Person {
                return Err("the tree is already the person's".into());
            }
            if let Err(why) = agent.transfer() {
                self.kill();
                return Err(why);
            }
            *lock(&self.shared.holder) = Holder::Person;
            return Ok(self.lift_job_limits());
        }
        *lock(&self.shared.holder) = Holder::Person;
        Ok(Vec::new())
    }

    /// Takeover on Windows: clear the job's processor affinity (kill-on-
    /// close stays) and read the root's affinity back; what remains is
    /// returned.
    #[cfg(windows)]
    fn lift_job_limits(&self) -> Vec<String> {
        let mut remaining = vec!["kill-on-close job (kept, as for your own processes)".to_owned()];
        if let Err(err) = self.shared.tree.lift_limits() {
            remaining.push(format!("job limits could not be changed: {err}"));
            return remaining;
        }
        match self.shared.tree.root_affinity() {
            Some((process, system)) if process == system => {}
            Some((process, system)) => remaining.push(format!(
                "CPU placement: {} of {} processors (the running process kept its affinity)",
                process.count_ones(),
                system.count_ones()
            )),
            None => remaining.push("CPU placement: could not be read back".into()),
        }
        remaining
    }

    /// Processes a contained tree's cleanup could not confirm gone (pid
    /// and start time), once cleanup has finished.
    pub fn residual(&self) -> Option<Vec<(u32, u64)>> {
        #[cfg(unix)]
        if let Some(control) = &self.shared.control {
            return control.residual();
        }
        None
    }

    pub fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.stdin.take()
    }

    pub fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.stdout.take()
    }

    /// Standard error, when spawned with [`ErrorMode::Piped`].
    pub fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.stderr.take()
    }

    /// Standard output and error in one stream, when spawned with
    /// [`ErrorMode::Merged`].
    pub fn take_merged(&mut self) -> Option<std::io::PipeReader> {
        self.merged.take()
    }

    /// Kill the whole tree now. Does not wait.
    pub fn kill(&self) {
        self.shared.kill(ExitReason::Killed);
    }

    /// Ask the tree to stop (SIGTERM on Unix) and kill it after `grace`.
    /// Does not wait. On Windows there is no polite signal, so the tree is
    /// killed after `grace`; protocol-level shutdown should come first.
    pub fn terminate(&self, grace: Duration) {
        self.shared.terminate(grace);
    }

    /// The exit report, once the process has been reaped.
    pub fn try_report(&self) -> Option<ExitReport> {
        lock(&self.shared.state).report.clone()
    }

    pub fn is_finished(&self) -> bool {
        self.try_report().is_some()
    }

    /// Block until the process is reaped or `timeout` passes. Not for UI
    /// threads.
    pub fn wait_timeout(&self, timeout: Duration) -> Option<ExitReport> {
        wait_report(&self.shared, Instant::now() + timeout)
    }

    /// Redacted stderr tail so far.
    pub fn stderr_tail(&self) -> Vec<String> {
        lock(&self.shared.stderr).lines.iter().cloned().collect()
    }

    /// Redacted stderr lines after the first `seen` the process wrote, and
    /// the new count to pass next time. Lines that already left the tail
    /// are not returned.
    pub fn stderr_since(&self, seen: u64) -> (Vec<String>, u64) {
        lock(&self.shared.stderr).since(seen)
    }

    /// A read-only view for background threads that need to wait for the
    /// exit report (for example a protocol reader after end of stream).
    pub fn watcher(&self) -> ExitWatcher {
        ExitWatcher {
            shared: Arc::clone(&self.shared),
        }
    }
}

/// Waits for a process's exit report without owning it.
#[derive(Debug, Clone)]
pub struct ExitWatcher {
    shared: Arc<Shared>,
}

impl ExitWatcher {
    pub fn wait_timeout(&self, timeout: Duration) -> Option<ExitReport> {
        wait_report(&self.shared, Instant::now() + timeout)
    }
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        if !self.is_finished() {
            self.kill();
        }
    }
}

#[cfg(test)]
mod shim_tests {
    use super::windows_shim;
    use std::path::Path;

    #[test]
    fn a_cmd_shim_is_found_and_an_exe_wins() {
        let dir = std::env::temp_dir().join(format!("ide-process-shim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = dir.join("a");
        let second = dir.join("b");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join("server.cmd"), "").unwrap();
        let path = std::env::join_paths([&first, &second]).unwrap();
        assert_eq!(
            windows_shim(Path::new("server"), Some(&path)),
            Some(second.join("server.cmd"))
        );
        // An .exe earlier on PATH is left to `Command`.
        std::fs::write(first.join("server.exe"), "").unwrap();
        assert_eq!(windows_shim(Path::new("server"), Some(&path)), None);
        // Paths, names with an extension and relative PATH entries are
        // never resolved here.
        assert_eq!(windows_shim(&second.join("server"), Some(&path)), None);
        assert_eq!(windows_shim(Path::new("server.cmd"), Some(&path)), None);
        let relative = std::ffi::OsString::from("b");
        assert_eq!(windows_shim(Path::new("server"), Some(&relative)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod busy_tests {
    use super::spawn_retrying_busy;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::time::Duration;

    fn script(dir: &std::path::Path) -> (std::path::PathBuf, std::fs::File) {
        let path = dir.join("tool.sh");
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(b"#!/bin/sh\nexit 0\n").unwrap();
        file.flush().unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        (path, file)
    }

    #[test]
    fn a_program_busy_for_a_moment_still_starts() {
        let dir = tempfile::tempdir().unwrap();
        let (path, writer) = script(dir.path());
        let closer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(25));
            drop(writer);
        });
        let mut child = spawn_retrying_busy(&mut Command::new(&path)).expect("started");
        assert!(child.wait().unwrap().success());
        closer.join().unwrap();
    }

    #[test]
    fn a_program_that_stays_busy_reports_the_error() {
        let dir = tempfile::tempdir().unwrap();
        let (path, _writer) = script(dir.path());
        let err = spawn_retrying_busy(&mut Command::new(&path)).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::ExecutableFileBusy);
    }
}

#[cfg(test)]
mod child_path_tests {
    use super::*;

    #[test]
    fn a_childs_path_has_only_absolute_folders_that_are_kept() {
        let base = std::env::temp_dir();
        let [beside, own, not] = ["beside", "own", "not"].map(|n| base.join(n));
        let usual = [&PathBuf::from("bin"), &PathBuf::new(), &not, &own];
        let usual = std::env::join_paths(usual).unwrap();
        let path = child_path_of(&usual, &beside.join("x"), |f| f != not).unwrap();
        let path: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(path, [beside, own]);
    }
}
