//! One debug session: the DAP state machine and the debugger state it
//! observes.
//!
//! Sequencing follows the specification: `initialize`, then `launch` (or
//! `attach`); when the adapter sends `initialized`, breakpoints and
//! exception filters are sent and then `configurationDone`. Events may
//! arrive before the responses they relate to; responses may arrive in any
//! order, late (after a timeout) or twice, and only the first answer to a
//! request that is still pending is used.
//!
//! Everything the debugger shows about a stop (threads, frames, scopes,
//! variables, watch results) is tagged with the *suspend generation*,
//! which changes on every stop and every resume; answers for an older
//! generation are dropped. Variables and watches are only requested on an
//! explicit user action.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_process::framing::{FrameError, FrameLimits};
use ide_process::{Decision, ExecutionTarget, Owner, ServicePolicy, Stop, Supervision, Supervisor};
use serde_json::{Value, json};

use crate::breakpoints::{
    BreakpointOptions, DataAccess, DataBreakpoint, FunctionBreakpoint, FunctionBreakpointStatus,
    InitialBreakpoints, MAX_DATA_BREAKPOINTS, MAX_FUNCTION_BREAKPOINTS, SourceBreakpoint,
};

use crate::native::{
    DisassemblyState, DisassemblyView, Instruction, InstructionStep, MAX_INSTRUCTIONS,
    MAX_MEMORY_READ, MemoryState, MemoryView, decode_base64,
};

use crate::connection::{AdapterCommand, Connection, ConnectionError, Incoming, Transport, Waker};
use crate::protocol::Message;

/// Finite limits for one session. Tests inject tiny ones.
#[derive(Debug, Clone)]
pub struct Limits {
    pub frame: FrameLimits,
    /// Messages queued in each direction.
    pub queue: usize,
    /// Messages handled per [`Session::poll`]; the rest wait for the next.
    pub messages_per_poll: usize,
    /// Inspection requests (frames, scopes, variables, evaluation) are
    /// refused while this many requests await an answer.
    pub max_pending: usize,
    pub request_timeout: Duration,
    /// For `initialize`, `launch`/`attach` and `configurationDone`.
    pub launch_timeout: Duration,
    /// Frames asked for per `stackTrace` page, and kept in all.
    pub frames_page: usize,
    pub max_frames: usize,
    /// Variables kept per expanded node, and expanded nodes in all.
    pub max_variables: usize,
    pub max_expanded: usize,
    pub max_watches: usize,
    pub max_breakpoints_per_source: usize,
    pub console_lines: usize,
    pub console_line_bytes: usize,
    /// Console expressions waiting for an answer at once.
    pub max_console_evaluations: usize,
    /// Loaded sources kept (the adapter's list and `loadedSource` events).
    pub max_loaded_sources: usize,
    /// Sources fetched by reference (generated or decompiled code) kept at
    /// once, and bytes kept of each.
    pub max_sources: usize,
    pub max_source_bytes: usize,
    /// Between asking politely and killing the adapter's process tree.
    pub stop_grace: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            frame: FrameLimits {
                max_body_bytes: 16 * 1024 * 1024,
                ..FrameLimits::default()
            },
            queue: 256,
            messages_per_poll: 256,
            max_pending: 64,
            request_timeout: Duration::from_secs(10),
            launch_timeout: Duration::from_secs(60),
            frames_page: 20,
            max_frames: 200,
            max_variables: 200,
            max_expanded: 256,
            max_watches: 32,
            max_breakpoints_per_source: 256,
            console_lines: 2_000,
            console_line_bytes: 4_096,
            max_console_evaluations: 8,
            max_loaded_sources: 5_000,
            max_sources: 16,
            max_source_bytes: 4 * 1024 * 1024,
            stop_grace: Duration::from_secs(3),
        }
    }
}

/// What an agent-held session adds to `initialize`. lldb-dap would source
/// the person's `~/.lldbinit`, whose formatters may evaluate expressions in
/// the program when a value is shown, which the agent inspection policy
/// was not verified with (AG-011 review F2). Both spellings are sent: the
/// original (`sourceInitFile`, LLVM 18 to 20) and the later
/// `$__lldb_sourceInitFile`; adapters ignore names they do not know.
pub fn agent_initialize_arguments(adapter_id: &str, arguments: &mut Value) {
    if adapter_id == "lldb-dap"
        && let Some(object) = arguments.as_object_mut()
    {
        object.insert("sourceInitFile".into(), Value::Bool(false));
        object.insert("$__lldb_sourceInitFile".into(), Value::Bool(false));
    }
}

/// `launch` starts the program; `attach` connects to a running one, which
/// stopping detaches from rather than ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Launch,
    Attach,
}

/// What a language provider decided: the adapter and its own arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchSpec {
    pub adapter: AdapterCommand,
    /// `adapterID` for `initialize` (for example `lldb-dap`, `debugpy`).
    pub adapter_id: String,
    pub request: RequestKind,
    /// The adapter-specific `launch`/`attach` arguments.
    pub arguments: Value,
    /// Where the adapter runs (PF-011); only `Local` starts.
    pub target: ExecutionTarget,
    /// How the adapter is reached.
    pub transport: Transport,
    /// Who answers for the adapter's process tree (the person unless an
    /// agent session started it; ADR 0076).
    pub holder: ide_process::Holder,
}

/// How a stopped program resumes ([`Session::resume`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resume {
    Continue,
    StepOver,
    StepIn,
    StepOut,
}

impl Resume {
    fn command(self) -> &'static str {
        match self {
            Resume::Continue => "continue",
            Resume::StepOver => "next",
            Resume::StepIn => "stepIn",
            Resume::StepOut => "stepOut",
        }
    }
}

/// An adapter's `startDebugging` request: run part of the program (a
/// worker, a child process, the real target behind a launcher) in a new
/// session joined to the same adapter server. The owner starts it, or
/// refuses, and answers with [`Session::answer_child`].
#[derive(Debug, Clone, PartialEq)]
pub struct ChildRequest {
    pub seq: i64,
    pub request: RequestKind,
    /// The new session's `launch`/`attach` arguments, as the adapter gave
    /// them.
    pub configuration: Value,
}

/// A child session may only join a target its adapter already started
/// for the parent: its configuration names the debugger `type` (the
/// parent's), a display `name`, the `request`, and the adapter's own
/// correlation keys (`__` names, such as js-debug's `__pendingTargetId`,
/// short scalar values). Anything that would choose a target or how it
/// runs (a program, a process id, a port, a host, arguments, variables, a
/// folder) is refused: a child never widens what the person started, and
/// attaching to another process goes through the person's attach, never
/// an adapter's request.
pub fn check_child_configuration(
    parent: &Value,
    request: RequestKind,
    configuration: &Value,
) -> Result<(), String> {
    let object = configuration
        .as_object()
        .ok_or("`configuration` must be an object")?;
    let mut correlated = false;
    for (key, value) in object {
        match key.as_str() {
            "type" => {
                let kind = value.as_str().ok_or("`type` must be text")?;
                if let Some(parent) = parent.get("type").and_then(Value::as_str)
                    && parent != kind
                {
                    return Err(format!(
                        "a child of a `{parent}` session cannot be a `{kind}` session"
                    ));
                }
            }
            "name" => {
                if value.as_str().is_none_or(|n| n.len() > 1024) {
                    return Err("`name` must be short text".into());
                }
            }
            "request" => {
                let wanted = match request {
                    RequestKind::Launch => "launch",
                    RequestKind::Attach => "attach",
                };
                if value.as_str() != Some(wanted) {
                    return Err("the configuration's `request` differs from the request".into());
                }
            }
            private if private.starts_with("__") => {
                let short = match value {
                    Value::String(text) => text.len() <= 256,
                    Value::Number(_) | Value::Bool(_) => true,
                    _ => false,
                };
                if !short {
                    return Err(format!("`{private}` must be a short value"));
                }
                correlated = true;
            }
            other => {
                return Err(format!(
                    "the adapter asked for a child session with its own `{other}`; a child may only join a target the adapter already started"
                ));
            }
        }
    }
    if !correlated {
        return Err(
            "the adapter asked for a child session without naming a target it started".into(),
        );
    }
    Ok(())
}

/// Child requests waiting for the owner, at most; more are refused.
const MAX_CHILD_REQUESTS: usize = 4;
/// Size of a child's configuration, at most.
const MAX_CHILD_CONFIGURATION: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    /// The adapter is starting; `initialize` was sent.
    Launching,
    /// `launch` was sent; waiting for the adapter's `initialized`.
    Initializing,
    /// Breakpoints and `configurationDone` are being sent.
    Configuring,
    Running,
    Stopped,
    /// Asked to end; waiting for the adapter.
    Terminating,
    Ended,
    Failed(String),
}

impl SessionState {
    pub fn is_live(&self) -> bool {
        !matches!(self, SessionState::Ended | SessionState::Failed(_))
    }

    pub fn label(&self) -> String {
        match self {
            SessionState::Launching => "starting".into(),
            SessionState::Initializing => "launching".into(),
            SessionState::Configuring => "configuring".into(),
            SessionState::Running => "running".into(),
            SessionState::Stopped => "paused".into(),
            SessionState::Terminating => "stopping".into(),
            SessionState::Ended => "ended".into(),
            SessionState::Failed(message) => format!("failed: {message}"),
        }
    }
}

/// Adapter capabilities this client uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub configuration_done: bool,
    pub terminate: bool,
    pub exception_info: bool,
    pub evaluate_for_hovers: bool,
    /// Exception filters, with whether each is on by default.
    pub exception_filters: Vec<(String, String, bool)>,
    pub delayed_stack_trace_loading: bool,
    pub conditional_breakpoints: bool,
    pub hit_conditional_breakpoints: bool,
    pub log_points: bool,
    pub function_breakpoints: bool,
    pub data_breakpoints: bool,
    pub loaded_sources: bool,
    pub read_memory: bool,
    pub disassemble: bool,
    pub stepping_granularity: bool,
}

impl Capabilities {
    fn from_body(body: &Value) -> Self {
        let flag = |name: &str| body.get(name).and_then(Value::as_bool).unwrap_or(false);
        Self {
            configuration_done: flag("supportsConfigurationDoneRequest"),
            terminate: flag("supportsTerminateRequest"),
            exception_info: flag("supportsExceptionInfoRequest"),
            evaluate_for_hovers: flag("supportsEvaluateForHovers"),
            delayed_stack_trace_loading: flag("supportsDelayedStackTraceLoading"),
            conditional_breakpoints: flag("supportsConditionalBreakpoints"),
            hit_conditional_breakpoints: flag("supportsHitConditionalBreakpoints"),
            log_points: flag("supportsLogPoints"),
            function_breakpoints: flag("supportsFunctionBreakpoints"),
            data_breakpoints: flag("supportsDataBreakpoints"),
            loaded_sources: flag("supportsLoadedSourcesRequest"),
            read_memory: flag("supportsReadMemoryRequest"),
            disassemble: flag("supportsDisassembleRequest"),
            stepping_granularity: flag("supportsSteppingGranularity"),
            exception_filters: body
                .get("exceptionBreakpointFilters")
                .and_then(Value::as_array)
                .map(|filters| {
                    filters
                        .iter()
                        .filter_map(|f| {
                            Some((
                                f.get("filter")?.as_str()?.to_owned(),
                                f.get("label")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_owned(),
                                f.get("default").and_then(Value::as_bool).unwrap_or(false),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Breakpoint {
    /// The line asked for (1-based).
    pub line: u32,
    /// Its condition, hit count and log message.
    pub options: BreakpointOptions,
    /// The adapter's id, for later `breakpoint` events.
    pub id: Option<i64>,
    pub verified: bool,
    /// Where the adapter actually put it, if elsewhere.
    pub actual_line: Option<u32>,
    pub message: Option<String>,
    /// A logpoint's hits this session, counted from the adapter's output
    /// events that name its source and line (a tracepoint). Adapters that
    /// write logpoint output without a location leave this at 0.
    pub hits: u64,
    /// Its latest messages, oldest first, at most [`TRACE_KEPT`].
    pub trace: VecDeque<String>,
}

/// Messages kept per logpoint: the count goes on past it.
pub const TRACE_KEPT: usize = 50;

impl Breakpoint {
    pub(crate) fn new(spec: &SourceBreakpoint) -> Self {
        Self {
            line: spec.line,
            options: spec.options.clone(),
            id: None,
            verified: false,
            actual_line: None,
            message: None,
            hits: 0,
            trace: VecDeque::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopInfo {
    pub reason: String,
    pub thread: Option<i64>,
    pub description: Option<String>,
    pub text: Option<String>,
    pub all_threads: bool,
}

/// How the adapter asks for a frame to be shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FrameHint {
    #[default]
    Normal,
    /// Not a frame: a boundary such as an `await` between an async
    /// function and what scheduled it. It cannot be selected.
    Label,
    /// Library or runtime code, shown dimmed.
    Subtle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub id: i64,
    pub name: String,
    pub path: Option<PathBuf>,
    /// Source name when there is no path (for example generated code).
    pub source_name: Option<String>,
    /// The adapter serves this frame's source itself
    /// ([`Session::load_source`]); for code with no file on disk.
    pub source_reference: Option<i64>,
    pub line: u32,
    pub column: u32,
    pub hint: FrameHint,
    /// Memory reference of the frame's current instruction, for
    /// [`Session::disassemble`] (native code).
    pub instruction_pointer: Option<String>,
}

/// A source the debuggee has loaded (a script, a module).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedSource {
    pub name: String,
    pub path: Option<PathBuf>,
    /// Served by the adapter ([`Session::load_source`]) when there is no
    /// file.
    pub reference: Option<i64>,
}

/// The text of a source served by the adapter. Read-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceText {
    Loading,
    Loaded {
        text: String,
        /// Longer than [`Limits::max_source_bytes`]; the rest is not kept.
        truncated: bool,
    },
    Failed(String),
}

/// The debuggee, as the adapter's `process` event describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub name: String,
    pub pid: Option<u32>,
    /// `launch`, `attach` or `attachForSuspendedLaunch`.
    pub start_method: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub name: String,
    pub reference: i64,
    /// Fetching it may be slow; never fetched automatically.
    pub expensive: bool,
    /// The adapter marks it as the processor's registers.
    pub registers: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub type_name: Option<String>,
    /// Non-zero: it has children that can be expanded.
    pub reference: i64,
    /// The adapter marks it lazy: showing it would run code (a getter).
    pub lazy: bool,
    /// Where it lives, for [`Session::read_memory`] (native code).
    pub memory_reference: Option<String>,
}

/// Children of one expanded node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Children {
    Loading,
    Loaded {
        items: Vec<Variable>,
        /// More existed than [`Limits::max_variables`].
        truncated: bool,
    },
    Failed(String),
}

/// The call stack of one thread, read without selecting it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StackState {
    Loading,
    /// The innermost frames, at most [`Limits::frames_page`].
    Loaded(Vec<Frame>),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExceptionInfo {
    pub id: String,
    pub description: Option<String>,
    pub break_mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchResult {
    /// Not evaluated in this stop (evaluation is explicit).
    NotEvaluated,
    Pending,
    Value {
        value: String,
        type_name: Option<String>,
        reference: i64,
    },
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watch {
    pub id: u64,
    pub expression: String,
    pub result: WatchResult,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleLine {
    /// The adapter's output category (`console`, `stdout`, `stderr`,
    /// `important`), or for an expression typed in the console `input`
    /// (what was typed), `result` and `error`.
    pub category: String,
    pub text: String,
    /// A `result` with children: expand it with [`Session::expand`] while
    /// the stop it was evaluated in lasts; 0 otherwise.
    pub reference: i64,
}

/// Where an observed value came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    pub suspend: u64,
    pub thread: Option<i64>,
    pub frame: i64,
    pub scope: String,
    /// Dotted path from the scope (`self.items`).
    pub path: String,
}

/// A value the adapter reported in a `variables` answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedValue {
    pub name: String,
    pub value: String,
    pub type_name: Option<String>,
    pub provenance: Provenance,
    /// Read without running debuggee code as far as the protocol tells:
    /// from a scope the adapter does not mark expensive and not marked
    /// lazy. Watch and evaluate results are never in a snapshot.
    pub safe_inspection: bool,
}

/// A read-only view of one stop, for consumers other than the UI (the
/// predictive debugger, AI tools). It holds only what was observed; it
/// never triggers requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopSnapshot {
    pub suspend: u64,
    pub stop: StopInfo,
    pub thread: Option<i64>,
    pub frames: Vec<Frame>,
    pub selected_frame: Option<i64>,
    pub values: Vec<ObservedValue>,
}

/// Something the owner should act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// State to redraw changed.
    Changed,
    /// The selected frame is at this source position (1-based line).
    Location {
        path: PathBuf,
        line: u32,
        column: u32,
    },
    Ended,
    Failed(String),
    /// The adapter asked for a child session ([`Session::take_child_requests`]).
    ChildRequested,
}

#[derive(Debug, Clone, PartialEq)]
enum Pending {
    Initialize,
    Start,
    SetBreakpoints {
        path: PathBuf,
        lines: Vec<u32>,
    },
    SetFunctionBreakpoints {
        names: Vec<String>,
    },
    DataBreakpointInfo {
        name: String,
        access: DataAccess,
    },
    SetDataBreakpoints {
        count: usize,
    },
    SetExceptionBreakpoints,
    ConfigurationDone,
    Threads,
    StackTrace {
        suspend: u64,
        start: usize,
    },
    ThreadStack {
        suspend: u64,
        thread: i64,
    },
    /// The program's own list of its tasks.
    Tasks {
        suspend: u64,
    },
    Scopes {
        suspend: u64,
        frame: i64,
    },
    Variables {
        suspend: u64,
        reference: i64,
    },
    Evaluate {
        suspend: u64,
        watch: u64,
    },
    ConsoleEvaluate {
        suspend: u64,
    },
    LoadedSources,
    Source {
        reference: i64,
    },
    ReadMemory {
        suspend: u64,
    },
    Disassemble {
        suspend: u64,
    },
    ExceptionInfo {
        suspend: u64,
    },
    Resume,
    Pause,
    Terminate,
    Disconnect,
}

#[derive(Debug)]
struct Outstanding {
    what: Pending,
    deadline: Instant,
}

/// Threads whose call stacks are kept for one stop.
const MAX_THREAD_STACKS: usize = 256;
/// Bytes kept of a program's list of its tasks.
const MAX_TASKS_BYTES: usize = 2 * 1024 * 1024;

/// One debug session.
#[derive(Debug)]
pub struct Session {
    connection: Connection,
    /// Who answers for the session. While an agent session does, only the
    /// requests of [`crate::agent::AGENT_REQUESTS`] are ever sent.
    holder: ide_process::Holder,
    /// The shared supervised-service policy ([`ServicePolicy::DEBUG_ADAPTER`]):
    /// an adapter is never restarted behind the person's back.
    supervision: Supervision,
    target: ExecutionTarget,
    limits: Limits,
    request: RequestKind,
    /// The program was not ours to start: ending the session detaches,
    /// whatever the adapter asked for. A child has its parent's answer.
    keep_program: bool,
    arguments: Value,
    state: SessionState,
    capabilities: Capabilities,
    pending: HashMap<i64, Outstanding>,
    initialized: bool,
    launched: bool,
    configured: bool,
    stop_requested: bool,
    /// After this, the process tree is killed.
    kill_at: Option<Instant>,
    /// When to move from `terminate` to `disconnect`.
    disconnect_at: Option<Instant>,
    suspend: u64,
    breakpoints: BTreeMap<PathBuf, Vec<Breakpoint>>,
    functions: Vec<FunctionBreakpointStatus>,
    data: Vec<DataBreakpoint>,
    /// Exception filters turned on; `None` for the adapter's defaults.
    exception_filters: Option<Vec<String>>,
    threads: Vec<Thread>,
    /// The thread chosen to inspect, when not the one that stopped.
    selected_thread: Option<i64>,
    /// Call stacks read for the Threads view, of this stop only.
    stacks: HashMap<i64, StackState>,
    /// The answer to [`Session::request_tasks`], of this stop only.
    tasks: Option<WatchResult>,
    stop: Option<StopInfo>,
    frames: Vec<Frame>,
    total_frames: Option<usize>,
    selected_frame: Option<i64>,
    scopes: Vec<Scope>,
    children: HashMap<i64, Children>,
    /// variablesReference → (scope name, dotted path), for provenance.
    origins: HashMap<i64, (String, String)>,
    exception: Option<ExceptionInfo>,
    watches: Vec<Watch>,
    next_watch: u64,
    console: VecDeque<ConsoleLine>,
    console_dropped: u64,
    loaded_sources: Vec<LoadedSource>,
    loaded_sources_dropped: u64,
    /// Sources served by the adapter, oldest first.
    sources: VecDeque<(i64, SourceText)>,
    process: Option<ProcessInfo>,
    /// The last memory read and disassembly, of this stop only.
    memory: Option<MemoryView>,
    disassembly: Option<DisassemblyView>,
    /// Values masked as `******` in console output (secrets the debuggee
    /// was given), longest first.
    masked: Vec<String>,
    exit_code: Option<i64>,
    debuggee_pid: Option<u32>,
    refused_reverse: Vec<String>,
    child_requests: Vec<ChildRequest>,
    /// A deferred session not yet given its port: nothing can time out
    /// (the owner bounds the wait).
    waiting_for_port: bool,
    /// Moves whenever `poll` handled something (PF-004).
    version: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error("{0}")]
    Invalid(String),
}

fn s(value: &Value, name: &str) -> Option<String> {
    value.get(name).and_then(Value::as_str).map(str::to_owned)
}

fn u(value: &Value, name: &str) -> Option<u32> {
    value
        .get(name)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
}

fn parse_source(source: &Value) -> Option<LoadedSource> {
    let path = source
        .get("path")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let reference = source
        .get("sourceReference")
        .and_then(Value::as_i64)
        .filter(|&r| r > 0);
    if path.is_none() && reference.is_none() {
        return None;
    }
    let name = s(source, "name")
        .or_else(|| {
            path.as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    Some(LoadedSource {
        name: truncate(name, 500),
        path,
        reference,
    })
}

/// A frame of a `stackTrace` answer.
fn frame_of(f: &Value) -> Option<Frame> {
    let source = f.get("source");
    Some(Frame {
        id: f.get("id")?.as_i64()?,
        name: truncate(s(f, "name").unwrap_or_default(), 500),
        path: source
            .and_then(|s| s.get("path"))
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute()),
        source_name: source.and_then(|src| s(src, "name")),
        source_reference: source
            .and_then(|src| src.get("sourceReference"))
            .and_then(Value::as_i64)
            .filter(|&r| r > 0),
        line: u(f, "line").unwrap_or(0),
        column: u(f, "column").unwrap_or(0),
        instruction_pointer: s(f, "instructionPointerReference").map(|m| truncate(m, 200)),
        hint: match f.get("presentationHint").and_then(Value::as_str) {
            Some("label") => FrameHint::Label,
            Some("subtle") => FrameHint::Subtle,
            _ => FrameHint::Normal,
        },
    })
}

fn truncate(mut text: String, limit: usize) -> String {
    if text.len() > limit {
        let mut end = limit;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
    text
}

impl Session {
    /// Start the adapter and send `initialize`. The caller has checked
    /// workspace trust and refused requests it does not support.
    pub fn start(
        spec: &LaunchSpec,
        owner: Owner,
        supervisor: &Supervisor,
        limits: Limits,
        waker: Option<Waker>,
        breakpoints: &InitialBreakpoints,
    ) -> Result<Self, SessionError> {
        let connection = Connection::spawn(
            &spec.adapter,
            spec.transport,
            &spec.target,
            owner,
            spec.holder,
            supervisor,
            limits.frame,
            limits.queue,
            waker,
        )?;
        let mut supervision = Supervision::new();
        supervision.started(Instant::now());
        let mut session = Self {
            connection,
            holder: spec.holder,
            supervision,
            target: spec.target.clone(),
            request: spec.request,
            keep_program: spec.request == RequestKind::Attach,
            arguments: spec.arguments.clone(),
            state: SessionState::Launching,
            capabilities: Capabilities::default(),
            pending: HashMap::new(),
            initialized: false,
            launched: false,
            configured: false,
            stop_requested: false,
            kill_at: None,
            disconnect_at: None,
            suspend: 0,
            breakpoints: breakpoints
                .sources
                .iter()
                .map(|(path, specs)| {
                    (
                        path.clone(),
                        specs
                            .iter()
                            .take(limits.max_breakpoints_per_source)
                            .map(Breakpoint::new)
                            .collect(),
                    )
                })
                .collect(),
            functions: breakpoints
                .functions
                .iter()
                .take(MAX_FUNCTION_BREAKPOINTS)
                .map(|f| FunctionBreakpointStatus {
                    breakpoint: f.clone(),
                    id: None,
                    verified: false,
                    message: None,
                })
                .collect(),
            data: Vec::new(),
            exception_filters: breakpoints.exception_filters.clone(),
            limits,
            threads: Vec::new(),
            selected_thread: None,
            stacks: HashMap::new(),
            tasks: None,
            stop: None,
            frames: Vec::new(),
            total_frames: None,
            selected_frame: None,
            scopes: Vec::new(),
            children: HashMap::new(),
            origins: HashMap::new(),
            exception: None,
            watches: Vec::new(),
            next_watch: 1,
            console: VecDeque::new(),
            console_dropped: 0,
            loaded_sources: Vec::new(),
            loaded_sources_dropped: 0,
            sources: VecDeque::new(),
            process: None,
            memory: None,
            disassembly: None,
            masked: Vec::new(),
            exit_code: None,
            debuggee_pid: None,
            refused_reverse: Vec::new(),
            child_requests: Vec::new(),
            waiting_for_port: spec.transport == Transport::Deferred,
            version: 0,
        };
        let arguments = json!({
            "clientID": "sorite",
            "clientName": "Sorite",
            "adapterID": spec.adapter_id,
            "locale": "en",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "pathFormat": "path",
            "supportsVariableType": true,
            "supportsVariablePaging": false,
            "supportsRunInTerminalRequest": false,
            // Child sessions join server adapters only.
            "supportsStartDebuggingRequest": spec.transport != Transport::Stdio,
            "supportsMemoryReferences": false,
            "supportsProgressReporting": false,
            "supportsInvalidatedEvent": false,
            "supportsMemoryEvent": false,
            "supportsArgsCanBeInterpretedByShell": false,
        });
        let mut arguments = arguments;
        if matches!(spec.holder, ide_process::Holder::AgentSession(_)) {
            agent_initialize_arguments(&spec.adapter_id, &mut arguments);
        }
        session.send("initialize", arguments, Pending::Initialize)?;
        Ok(session)
    }

    // ---- reading state -------------------------------------------------

    /// Who answers for the session.
    pub fn holder(&self) -> ide_process::Holder {
        self.holder
    }

    pub fn state(&self) -> &SessionState {
        &self.state
    }
    pub fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }
    pub fn suspend_generation(&self) -> u64 {
        self.suspend
    }
    pub fn breakpoints(&self) -> &BTreeMap<PathBuf, Vec<Breakpoint>> {
        &self.breakpoints
    }
    pub fn threads(&self) -> &[Thread] {
        &self.threads
    }
    pub fn stop_info(&self) -> Option<&StopInfo> {
        self.stop.as_ref()
    }
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }
    /// More frames than shown exist.
    pub fn more_frames(&self) -> bool {
        let len = self.frames.len();
        if len == 0 || len >= self.limits.max_frames {
            return false;
        }
        match self.total_frames {
            Some(total) => total > len,
            // Unknown total: a full last page may have more after it.
            None => len.is_multiple_of(self.limits.frames_page),
        }
    }
    pub fn selected_frame(&self) -> Option<i64> {
        self.selected_frame
    }
    pub fn scopes(&self) -> &[Scope] {
        &self.scopes
    }
    /// Whether the scopes of the selected frame are still being asked for.
    pub fn scopes_loading(&self) -> bool {
        self.pending
            .values()
            .any(|o| matches!(o.what, Pending::Scopes { .. }))
    }
    pub fn children(&self, reference: i64) -> Option<&Children> {
        self.children.get(&reference)
    }
    pub fn exception(&self) -> Option<&ExceptionInfo> {
        self.exception.as_ref()
    }
    pub fn watches(&self) -> &[Watch] {
        &self.watches
    }
    pub fn console(&self) -> impl Iterator<Item = &ConsoleLine> {
        self.console.iter()
    }
    pub fn console_dropped(&self) -> u64 {
        self.console_dropped
    }
    pub fn exit_code(&self) -> Option<i64> {
        self.exit_code
    }
    pub fn adapter_pid(&self) -> u32 {
        self.connection.pid()
    }
    /// The debuggee's process id, if the adapter reported it.
    pub fn debuggee_pid(&self) -> Option<u32> {
        self.debuggee_pid
    }
    /// Reverse requests the adapter sent and this client refused.
    pub fn refused_requests(&self) -> &[String] {
        &self.refused_reverse
    }
    /// Moves whenever [`Session::poll`] handled a message, a request
    /// expired or the state changed: what the debugger view shows may
    /// differ. Calls that change the session directly are the caller's to
    /// report.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn pending_requests(&self) -> usize {
        self.pending.len()
    }

    /// What was observed in the current stop.
    pub fn snapshot(&self) -> Option<StopSnapshot> {
        if self.state != SessionState::Stopped {
            return None;
        }
        let stop = self.stop.clone()?;
        let frame = self.selected_frame?;
        let mut values = Vec::new();
        let mut stack: Vec<(i64, bool)> = self
            .scopes
            .iter()
            .map(|scope| (scope.reference, !scope.expensive))
            .collect();
        while let Some((reference, safe)) = stack.pop() {
            let Some(Children::Loaded { items, .. }) = self.children.get(&reference) else {
                continue;
            };
            let (scope, path) = self.origins.get(&reference).cloned().unwrap_or_default();
            for item in items {
                let item_path = if path.is_empty() {
                    item.name.clone()
                } else {
                    format!("{path}.{}", item.name)
                };
                values.push(ObservedValue {
                    name: item.name.clone(),
                    value: item.value.clone(),
                    type_name: item.type_name.clone(),
                    provenance: Provenance {
                        suspend: self.suspend,
                        thread: self.current_thread(),
                        frame,
                        scope: scope.clone(),
                        path: item_path,
                    },
                    safe_inspection: safe && !item.lazy,
                });
                if item.reference > 0 {
                    stack.push((item.reference, safe && !item.lazy));
                }
            }
        }
        Some(StopSnapshot {
            suspend: self.suspend,
            thread: self.current_thread(),
            stop,
            frames: self.frames.clone(),
            selected_frame: self.selected_frame,
            values,
        })
    }

    fn current_thread(&self) -> Option<i64> {
        self.selected_thread
            .or_else(|| self.stop.as_ref().and_then(|s| s.thread))
            .or_else(|| self.threads.first().map(|t| t.id))
    }

    // ---- requests ------------------------------------------------------

    fn send(&mut self, command: &str, arguments: Value, what: Pending) -> Result<(), SessionError> {
        // An agent session's debug session sends nothing outside the
        // closed allow-list (ADR 0077): refused here, before the adapter.
        if matches!(self.holder, ide_process::Holder::AgentSession(_)) {
            crate::agent::agent_may_send(command, &arguments).map_err(SessionError::Invalid)?;
        }
        // Only inspection is bounded this way; protocol steps (configuring,
        // resuming, ending) are never refused.
        let inspection = matches!(
            what,
            Pending::StackTrace { .. }
                | Pending::ThreadStack { .. }
                | Pending::Tasks { .. }
                | Pending::Scopes { .. }
                | Pending::Variables { .. }
                | Pending::Evaluate { .. }
                | Pending::ConsoleEvaluate { .. }
                | Pending::LoadedSources
                | Pending::Source { .. }
                | Pending::ReadMemory { .. }
                | Pending::Disassemble { .. }
                | Pending::Threads
                | Pending::ExceptionInfo { .. }
        );
        if inspection && self.pending.len() >= self.limits.max_pending {
            return Err(SessionError::Invalid(
                "too many debugger requests are waiting; try again".into(),
            ));
        }
        let timeout = match what {
            Pending::Initialize | Pending::Start | Pending::ConfigurationDone => {
                self.limits.launch_timeout
            }
            _ => self.limits.request_timeout,
        };
        match self.connection.request(command, arguments) {
            Ok(seq) => {
                self.pending.insert(
                    seq,
                    Outstanding {
                        what,
                        deadline: Instant::now() + timeout,
                    },
                );
                Ok(())
            }
            Err(err) => {
                self.fail(err.to_string());
                Err(err.into())
            }
        }
    }

    fn require_stopped(&self) -> Result<i64, SessionError> {
        if self.state != SessionState::Stopped {
            return Err(SessionError::Invalid("the program is not paused".into()));
        }
        self.current_thread()
            .ok_or_else(|| SessionError::Invalid("no thread is stopped".into()))
    }

    /// Replace the breakpoints of one source (1-based lines).
    pub fn set_breakpoints(&mut self, path: &Path, lines: &[u32]) -> Result<(), SessionError> {
        let specs: Vec<SourceBreakpoint> = lines.iter().map(|&l| SourceBreakpoint::at(l)).collect();
        self.set_source_breakpoints(path, &specs)
    }

    /// Replace the breakpoints of one source, with their options. Options
    /// the adapter cannot take leave that breakpoint unset, with a message.
    pub fn set_source_breakpoints(
        &mut self,
        path: &Path,
        specs: &[SourceBreakpoint],
    ) -> Result<(), SessionError> {
        let mut specs: Vec<SourceBreakpoint> = specs.to_vec();
        specs.sort_by_key(|s| s.line);
        specs.dedup_by_key(|s| s.line);
        specs.truncate(self.limits.max_breakpoints_per_source);
        let entries: Vec<Breakpoint> = specs
            .iter()
            .map(|spec| {
                // Keep what the adapter said about breakpoints that stay.
                self.breakpoints
                    .get(path)
                    .and_then(|old| {
                        old.iter()
                            .find(|b| b.line == spec.line && b.options == spec.options)
                            .cloned()
                    })
                    .unwrap_or_else(|| Breakpoint::new(spec))
            })
            .collect();
        if entries.is_empty() {
            self.breakpoints.remove(path);
        } else {
            self.breakpoints.insert(path.to_owned(), entries);
        }
        if self.can_configure() {
            self.send_breakpoints(path.to_owned())?;
        }
        Ok(())
    }

    fn can_configure(&self) -> bool {
        self.initialized && self.state.is_live() && self.state != SessionState::Terminating
    }

    /// Send one source's breakpoints: those the adapter can take.
    fn send_breakpoints(&mut self, path: PathBuf) -> Result<(), SessionError> {
        let capabilities = self.capabilities.clone();
        let entries = self.breakpoints.entry(path.clone()).or_default();
        let mut sent = Vec::new();
        for entry in entries.iter_mut() {
            match crate::breakpoints::unsupported(&capabilities, &entry.options) {
                Some(why) => {
                    entry.verified = false;
                    entry.id = None;
                    entry.message = Some(why);
                }
                None => sent.push(SourceBreakpoint {
                    line: entry.line,
                    options: entry.options.clone(),
                }),
            }
        }
        if entries.is_empty() {
            self.breakpoints.remove(&path);
        }
        let arguments = json!({
            "source": {
                "path": path.to_string_lossy(),
                "name": path.file_name().map(|n| n.to_string_lossy().into_owned()),
            },
            "breakpoints": sent.iter().map(SourceBreakpoint::to_dap).collect::<Vec<_>>(),
            "sourceModified": false,
        });
        let lines = sent.iter().map(|s| s.line).collect();
        self.send(
            "setBreakpoints",
            arguments,
            Pending::SetBreakpoints { path, lines },
        )
    }

    // ---- function, data and exception breakpoints ------------------------

    pub fn function_breakpoints(&self) -> &[FunctionBreakpointStatus] {
        &self.functions
    }

    /// Replace the function breakpoints. Refused when the adapter has none.
    pub fn set_function_breakpoints(
        &mut self,
        breakpoints: &[FunctionBreakpoint],
    ) -> Result<(), SessionError> {
        if self.initialized && !self.capabilities.function_breakpoints {
            return Err(SessionError::Invalid(
                "this debugger does not support function breakpoints".into(),
            ));
        }
        if breakpoints.len() > MAX_FUNCTION_BREAKPOINTS {
            return Err(SessionError::Invalid(format!(
                "at most {MAX_FUNCTION_BREAKPOINTS} function breakpoints"
            )));
        }
        for b in breakpoints {
            b.check().map_err(SessionError::Invalid)?;
        }
        self.functions = breakpoints
            .iter()
            .map(|b| {
                self.functions
                    .iter()
                    .find(|old| &old.breakpoint == b)
                    .cloned()
                    .unwrap_or(FunctionBreakpointStatus {
                        breakpoint: b.clone(),
                        id: None,
                        verified: false,
                        message: None,
                    })
            })
            .collect();
        if self.can_configure() {
            self.send_function_breakpoints()?;
        }
        Ok(())
    }

    fn send_function_breakpoints(&mut self) -> Result<(), SessionError> {
        if !self.capabilities.function_breakpoints {
            for f in &mut self.functions {
                f.verified = false;
                f.message = Some("this debugger does not support function breakpoints".into());
            }
            return Ok(());
        }
        let entries: Vec<Value> = self
            .functions
            .iter()
            .map(|f| f.breakpoint.to_dap(&self.capabilities))
            .collect();
        let names = self
            .functions
            .iter()
            .map(|f| f.breakpoint.name.clone())
            .collect();
        self.send(
            "setFunctionBreakpoints",
            json!({ "breakpoints": entries }),
            Pending::SetFunctionBreakpoints { names },
        )
    }

    pub fn data_breakpoints(&self) -> &[DataBreakpoint] {
        &self.data
    }

    /// Watch a variable (by its container's reference and its name) for
    /// `access`. The adapter is asked whether it can, then the whole set is
    /// sent; see [`Self::data_breakpoints`] for the outcome.
    pub fn add_data_breakpoint(
        &mut self,
        container: i64,
        name: &str,
        access: DataAccess,
    ) -> Result<(), SessionError> {
        if !self.capabilities.data_breakpoints {
            return Err(SessionError::Invalid(
                "this debugger does not support data breakpoints".into(),
            ));
        }
        if self.data.len() >= MAX_DATA_BREAKPOINTS {
            return Err(SessionError::Invalid(format!(
                "at most {MAX_DATA_BREAKPOINTS} data breakpoints"
            )));
        }
        if !self.can_configure() {
            return Err(SessionError::Invalid("the session is not running".into()));
        }
        self.send(
            "dataBreakpointInfo",
            json!({ "variablesReference": container, "name": name }),
            Pending::DataBreakpointInfo {
                name: name.to_owned(),
                access,
            },
        )
    }

    pub fn remove_data_breakpoint(&mut self, index: usize) -> Result<(), SessionError> {
        if index >= self.data.len() {
            return Err(SessionError::Invalid("no such data breakpoint".into()));
        }
        self.data.remove(index);
        if self.can_configure() {
            self.send_data_breakpoints()?;
        }
        Ok(())
    }

    fn send_data_breakpoints(&mut self) -> Result<(), SessionError> {
        let entries: Vec<Value> = self
            .data
            .iter()
            .filter_map(|d| {
                Some(json!({ "dataId": d.data_id.as_ref()?, "accessType": d.access.as_dap() }))
            })
            .collect();
        let count = entries.len();
        self.send(
            "setDataBreakpoints",
            json!({ "breakpoints": entries }),
            Pending::SetDataBreakpoints { count },
        )
    }

    /// Exception filters turned on, and whether each is the adapter's own
    /// default: `(filter, label, on)`.
    pub fn exception_filters(&self) -> Vec<(String, String, bool)> {
        self.capabilities
            .exception_filters
            .iter()
            .map(|(filter, label, default)| {
                let on = match &self.exception_filters {
                    Some(chosen) => chosen.contains(filter),
                    None => *default,
                };
                (filter.clone(), label.clone(), on)
            })
            .collect()
    }

    /// Choose the exception filters (unknown ones are refused).
    pub fn set_exception_filters(&mut self, filters: &[String]) -> Result<(), SessionError> {
        if self.initialized
            && let Some(unknown) = filters.iter().find(|f| {
                !self
                    .capabilities
                    .exception_filters
                    .iter()
                    .any(|(id, _, _)| id == *f)
            })
        {
            return Err(SessionError::Invalid(format!(
                "this debugger has no exception filter `{unknown}`"
            )));
        }
        self.exception_filters = Some(filters.to_vec());
        if self.can_configure() {
            self.send_exception_filters()?;
        }
        Ok(())
    }

    fn send_exception_filters(&mut self) -> Result<(), SessionError> {
        let filters: Vec<String> = self
            .exception_filters()
            .into_iter()
            .filter(|(_, _, on)| *on)
            .map(|(f, _, _)| f)
            .collect();
        self.send(
            "setExceptionBreakpoints",
            json!({ "filters": filters }),
            Pending::SetExceptionBreakpoints,
        )
    }

    fn resume_with(&mut self, command: &str) -> Result<(), SessionError> {
        let thread = self.require_stopped()?;
        self.resume_thread(command, thread)
    }

    fn resume_thread(&mut self, command: &str, thread: i64) -> Result<(), SessionError> {
        self.send(command, json!({ "threadId": thread }), Pending::Resume)?;
        // The client may assume the program runs once it asked.
        self.resumed();
        Ok(())
    }

    pub fn continue_(&mut self) -> Result<(), SessionError> {
        self.resume_with("continue")
    }
    pub fn step_over(&mut self) -> Result<(), SessionError> {
        self.resume_with("next")
    }
    pub fn step_in(&mut self) -> Result<(), SessionError> {
        self.resume_with("stepIn")
    }
    pub fn step_out(&mut self) -> Result<(), SessionError> {
        self.resume_with("stepOut")
    }

    pub fn pause(&mut self) -> Result<(), SessionError> {
        if self.state != SessionState::Running {
            return Err(SessionError::Invalid("the program is not running".into()));
        }
        let thread = self.threads.first().map_or(0, |t| t.id);
        self.send("pause", json!({ "threadId": thread }), Pending::Pause)
    }

    /// Whether `thread` is one the adapter reported (in the thread list or
    /// as the stopped thread).
    pub fn knows_thread(&self, thread: i64) -> bool {
        self.threads.iter().any(|t| t.id == thread)
            || self.stop.as_ref().and_then(|s| s.thread) == Some(thread)
    }

    /// Resume the stopped program from `thread` (or the current thread):
    /// the addressed form of [`Self::continue_`] and the steps, which
    /// never changes the selected thread first (AG-002).
    pub fn resume(&mut self, how: Resume, thread: Option<i64>) -> Result<(), SessionError> {
        let current = self.require_stopped()?;
        let thread = match thread {
            None => current,
            Some(t) if self.knows_thread(t) => t,
            Some(_) => return Err(SessionError::Invalid("no such thread".into())),
        };
        self.resume_thread(how.command(), thread)
    }

    /// Pause the running program, addressed at `thread` (or the first).
    pub fn pause_thread(&mut self, thread: Option<i64>) -> Result<(), SessionError> {
        match thread {
            None => self.pause(),
            Some(t) => {
                if self.state != SessionState::Running {
                    return Err(SessionError::Invalid("the program is not running".into()));
                }
                if !self.knows_thread(t) {
                    return Err(SessionError::Invalid("no such thread".into()));
                }
                self.send("pause", json!({ "threadId": t }), Pending::Pause)
            }
        }
    }

    /// Show another frame of the stopped thread.
    pub fn select_frame(&mut self, frame: i64) -> Result<Vec<SessionEvent>, SessionError> {
        self.require_stopped()?;
        match self.frames.iter().find(|f| f.id == frame) {
            None => return Err(SessionError::Invalid("that frame is gone".into())),
            Some(f) if f.hint == FrameHint::Label => {
                return Err(SessionError::Invalid(
                    "that line marks an async boundary; it is not a frame".into(),
                ));
            }
            Some(_) => {}
        }
        if self.selected_frame == Some(frame) {
            return Ok(Vec::new());
        }
        Ok(self.choose_frame(frame))
    }

    fn choose_frame(&mut self, frame: i64) -> Vec<SessionEvent> {
        self.selected_frame = Some(frame);
        self.scopes.clear();
        self.children.clear();
        self.origins.clear();
        for watch in &mut self.watches {
            watch.result = WatchResult::NotEvaluated;
        }
        let suspend = self.suspend;
        let _ = self.send(
            "scopes",
            json!({ "frameId": frame }),
            Pending::Scopes { suspend, frame },
        );
        let mut events = vec![SessionEvent::Changed];
        if let Some(f) = self.frames.iter().find(|f| f.id == frame)
            && let Some(path) = &f.path
        {
            events.push(SessionEvent::Location {
                path: path.clone(),
                line: f.line,
                column: f.column,
            });
        }
        events
    }

    /// Load the next page of frames.
    pub fn load_more_frames(&mut self) -> Result<(), SessionError> {
        let thread = self.require_stopped()?;
        if !self.more_frames() {
            return Ok(());
        }
        let start = self.frames.len();
        self.request_frames(thread, start)
    }

    fn request_frames(&mut self, thread: i64, start: usize) -> Result<(), SessionError> {
        let suspend = self.suspend;
        self.send(
            "stackTrace",
            json!({ "threadId": thread, "startFrame": start, "levels": self.limits.frames_page }),
            Pending::StackTrace { suspend, start },
        )
    }

    /// Fetch the children of a scope or variable (explicit user action).
    pub fn expand(&mut self, reference: i64) -> Result<(), SessionError> {
        self.require_stopped()?;
        if reference <= 0 || self.children.contains_key(&reference) {
            return Ok(());
        }
        if self.children.len() >= self.limits.max_expanded {
            return Err(SessionError::Invalid(
                "too many expanded values; collapse some first".into(),
            ));
        }
        let suspend = self.suspend;
        self.send(
            "variables",
            json!({ "variablesReference": reference }),
            Pending::Variables { suspend, reference },
        )?;
        self.children.insert(reference, Children::Loading);
        Ok(())
    }

    pub fn collapse(&mut self, reference: i64) {
        self.children.remove(&reference);
    }

    /// Add a watch expression. It is evaluated only by
    /// [`Session::evaluate_watch`]; evaluating may run debuggee code.
    pub fn add_watch(&mut self, expression: &str) -> Result<u64, SessionError> {
        let expression = expression.trim();
        if expression.is_empty() {
            return Err(SessionError::Invalid("the expression is empty".into()));
        }
        if self.watches.len() >= self.limits.max_watches {
            return Err(SessionError::Invalid("too many watch expressions".into()));
        }
        let id = self.next_watch;
        self.next_watch += 1;
        self.watches.push(Watch {
            id,
            expression: truncate(expression.to_owned(), 1_000),
            result: WatchResult::NotEvaluated,
        });
        Ok(id)
    }

    pub fn remove_watch(&mut self, id: u64) {
        self.watches.retain(|w| w.id != id);
    }

    /// Evaluate one watch in the selected frame. Explicit user action
    /// only: the expression can call functions with side effects.
    pub fn evaluate_watch(&mut self, id: u64) -> Result<(), SessionError> {
        self.require_stopped()?;
        let frame = self
            .selected_frame
            .ok_or_else(|| SessionError::Invalid("no frame is selected".into()))?;
        let expression = self
            .watches
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.expression.clone())
            .ok_or_else(|| SessionError::Invalid("unknown watch".into()))?;
        let suspend = self.suspend;
        self.send(
            "evaluate",
            json!({ "expression": expression, "frameId": frame, "context": "watch" }),
            Pending::Evaluate { suspend, watch: id },
        )?;
        if let Some(w) = self.watches.iter_mut().find(|w| w.id == id) {
            w.result = WatchResult::Pending;
        }
        Ok(())
    }

    /// The thread being inspected: the one chosen with
    /// [`Session::select_thread`], else the one that stopped.
    pub fn selected_thread(&self) -> Option<i64> {
        if self.state != SessionState::Stopped {
            return None;
        }
        self.current_thread()
    }

    /// Inspect another thread of the paused program: its call stack
    /// replaces the shown one.
    pub fn select_thread(&mut self, thread: i64) -> Result<Vec<SessionEvent>, SessionError> {
        let current = self.require_stopped()?;
        if !self.threads.iter().any(|t| t.id == thread) {
            return Err(SessionError::Invalid("that thread is gone".into()));
        }
        if current == thread {
            return Ok(Vec::new());
        }
        self.selected_thread = Some(thread);
        self.frames.clear();
        self.total_frames = None;
        self.selected_frame = None;
        self.scopes.clear();
        self.children.clear();
        self.origins.clear();
        for watch in &mut self.watches {
            watch.result = WatchResult::NotEvaluated;
        }
        self.request_frames(thread, 0)?;
        Ok(vec![SessionEvent::Changed])
    }

    /// Read the innermost frames of `thread` without selecting it. Listing
    /// a call stack runs no program code. Asked once for a stop.
    pub fn request_thread_stack(&mut self, thread: i64) -> Result<(), SessionError> {
        self.require_stopped()?;
        if !self.threads.iter().any(|t| t.id == thread) {
            return Err(SessionError::Invalid("that thread is gone".into()));
        }
        if self.stacks.contains_key(&thread) {
            return Ok(());
        }
        if self.stacks.len() >= MAX_THREAD_STACKS {
            return Err(SessionError::Invalid(
                "too many call stacks were read in this stop".into(),
            ));
        }
        let suspend = self.suspend;
        self.send(
            "stackTrace",
            json!({ "threadId": thread, "startFrame": 0, "levels": self.limits.frames_page }),
            Pending::ThreadStack { suspend, thread },
        )?;
        self.stacks.insert(thread, StackState::Loading);
        Ok(())
    }

    /// The call stack read by [`Session::request_thread_stack`] in this stop.
    pub fn thread_stack(&self, thread: i64) -> Option<&StackState> {
        self.stacks.get(&thread)
    }

    /// Evaluate a provider's query for the program's tasks in the selected
    /// frame. Explicit user action only, like a watch: it runs code in the
    /// program. The answer is kept for this stop.
    pub fn request_tasks(&mut self, expression: &str) -> Result<(), SessionError> {
        self.require_stopped()?;
        let frame = (self.selected_frame)
            .ok_or_else(|| SessionError::Invalid("no frame is selected".into()))?;
        if self.tasks == Some(WatchResult::Pending) {
            return Ok(());
        }
        let suspend = self.suspend;
        self.send(
            "evaluate",
            json!({ "expression": expression, "frameId": frame, "context": "clipboard" }),
            Pending::Tasks { suspend },
        )?;
        self.tasks = Some(WatchResult::Pending);
        Ok(())
    }

    /// The answer to [`Session::request_tasks`] in this stop.
    pub fn tasks_answer(&self) -> Option<&WatchResult> {
        self.tasks.as_ref()
    }

    /// Evaluate an expression typed in the debug console, in the selected
    /// frame when the program is paused (else as the adapter evaluates
    /// without a frame). Explicit user action only: the expression can run
    /// the program's code and change its state; nothing else (prediction,
    /// snapshots) ever evaluates. The answer is written to the console.
    pub fn evaluate_console(&mut self, expression: &str) -> Result<(), SessionError> {
        let expression = expression.trim();
        if expression.is_empty() {
            return Err(SessionError::Invalid("the expression is empty".into()));
        }
        if expression.len() > 10_000 {
            return Err(SessionError::Invalid("the expression is too long".into()));
        }
        if !matches!(self.state, SessionState::Running | SessionState::Stopped) {
            return Err(SessionError::Invalid("the program is not running".into()));
        }
        let waiting = self
            .pending
            .values()
            .filter(|p| matches!(p.what, Pending::ConsoleEvaluate { .. }))
            .count();
        if waiting >= self.limits.max_console_evaluations {
            return Err(SessionError::Invalid(
                "earlier expressions are still being evaluated".into(),
            ));
        }
        let mut arguments = json!({ "expression": expression, "context": "repl" });
        if self.state == SessionState::Stopped
            && let Some(frame) = self.selected_frame
        {
            arguments["frameId"] = json!(frame);
        }
        let suspend = self.suspend;
        self.send("evaluate", arguments, Pending::ConsoleEvaluate { suspend })?;
        self.push_console("input", expression.to_owned());
        Ok(())
    }

    /// Ask the adapter for every source the program has loaded. Explicit:
    /// the list can be long.
    pub fn request_loaded_sources(&mut self) -> Result<(), SessionError> {
        if !self.capabilities.loaded_sources {
            return Err(SessionError::Invalid(
                "this debugger does not list loaded sources".into(),
            ));
        }
        if !matches!(self.state, SessionState::Running | SessionState::Stopped) {
            return Err(SessionError::Invalid("the program is not running".into()));
        }
        self.send("loadedSources", Value::Null, Pending::LoadedSources)
    }

    pub fn loaded_sources(&self) -> &[LoadedSource] {
        &self.loaded_sources
    }

    /// Loaded sources left out because there were more than the limit.
    pub fn loaded_sources_dropped(&self) -> u64 {
        self.loaded_sources_dropped
    }

    fn add_loaded_source(&mut self, source: LoadedSource) {
        if self.loaded_sources.len() >= self.limits.max_loaded_sources {
            self.loaded_sources_dropped += 1;
        } else {
            self.loaded_sources.push(source);
        }
    }

    /// Fetch the text of a source the adapter serves by reference (code
    /// with no file: generated, decompiled, evaluated). Read-only; the
    /// oldest fetched source is forgotten past [`Limits::max_sources`].
    pub fn load_source(&mut self, reference: i64) -> Result<(), SessionError> {
        if reference <= 0 {
            return Err(SessionError::Invalid("that source has no reference".into()));
        }
        if !matches!(self.state, SessionState::Running | SessionState::Stopped) {
            return Err(SessionError::Invalid("the program is not running".into()));
        }
        if let Some(entry) = self.sources.iter().find(|(r, _)| *r == reference)
            && !matches!(entry.1, SourceText::Failed(_))
        {
            return Ok(());
        }
        self.send(
            "source",
            json!({ "source": { "sourceReference": reference }, "sourceReference": reference }),
            Pending::Source { reference },
        )?;
        self.sources.retain(|(r, _)| *r != reference);
        if self.sources.len() >= self.limits.max_sources.max(1) {
            self.sources.pop_front();
        }
        self.sources.push_back((reference, SourceText::Loading));
        Ok(())
    }

    pub fn source_text(&self, reference: i64) -> Option<&SourceText> {
        self.sources
            .iter()
            .find(|(r, _)| *r == reference)
            .map(|(_, text)| text)
    }

    /// Read the debuggee's memory at `reference` (from a variable or a
    /// frame) plus `offset`, at most [`MAX_MEMORY_READ`] bytes. Read-only
    /// and explicit; the result is kept until the program moves on, and a
    /// new read replaces it.
    pub fn read_memory(
        &mut self,
        reference: &str,
        offset: i64,
        count: u64,
    ) -> Result<(), SessionError> {
        self.require_stopped()?;
        if !self.capabilities.read_memory {
            return Err(SessionError::Invalid(
                "this debugger cannot read memory".into(),
            ));
        }
        if reference.is_empty() || reference.len() > 200 {
            return Err(SessionError::Invalid(
                "that memory reference is not valid".into(),
            ));
        }
        if count == 0 || count > MAX_MEMORY_READ {
            return Err(SessionError::Invalid(format!(
                "read between 1 and {MAX_MEMORY_READ} bytes at a time"
            )));
        }
        let suspend = self.suspend;
        self.send(
            "readMemory",
            json!({ "memoryReference": reference, "offset": offset, "count": count }),
            Pending::ReadMemory { suspend },
        )?;
        self.memory = Some(MemoryView {
            reference: reference.to_owned(),
            offset,
            count,
            state: MemoryState::Loading,
        });
        Ok(())
    }

    pub fn memory(&self) -> Option<&MemoryView> {
        self.memory.as_ref()
    }

    /// Disassemble `count` instructions (at most [`MAX_INSTRUCTIONS`])
    /// from `reference` (a frame's instruction pointer) plus
    /// `instruction_offset`. Kept until the program moves on.
    pub fn disassemble(
        &mut self,
        reference: &str,
        instruction_offset: i64,
        count: u64,
    ) -> Result<(), SessionError> {
        self.require_stopped()?;
        if !self.capabilities.disassemble {
            return Err(SessionError::Invalid(
                "this debugger cannot disassemble".into(),
            ));
        }
        if reference.is_empty() || reference.len() > 200 {
            return Err(SessionError::Invalid(
                "that memory reference is not valid".into(),
            ));
        }
        if count == 0 || count > MAX_INSTRUCTIONS {
            return Err(SessionError::Invalid(format!(
                "disassemble between 1 and {MAX_INSTRUCTIONS} instructions at a time"
            )));
        }
        let suspend = self.suspend;
        self.send(
            "disassemble",
            json!({
                "memoryReference": reference,
                "instructionOffset": instruction_offset,
                "instructionCount": count,
                "resolveSymbols": true
            }),
            Pending::Disassemble { suspend },
        )?;
        self.disassembly = Some(DisassemblyView {
            reference: reference.to_owned(),
            offset: instruction_offset,
            count,
            state: DisassemblyState::Loading,
        });
        Ok(())
    }

    pub fn disassembly(&self) -> Option<&DisassemblyView> {
        self.disassembly.as_ref()
    }

    /// Step one machine instruction (in a disassembly view).
    pub fn step_instruction(&mut self, step: InstructionStep) -> Result<(), SessionError> {
        let thread = self.require_stopped()?;
        if !self.capabilities.stepping_granularity {
            return Err(SessionError::Invalid(
                "this debugger cannot step by instruction".into(),
            ));
        }
        let command = match step {
            InstructionStep::Over => "next",
            InstructionStep::Into => "stepIn",
        };
        self.send(
            command,
            json!({ "threadId": thread, "granularity": "instruction" }),
            Pending::Resume,
        )?;
        self.resumed();
        Ok(())
    }

    fn child_request(&self, seq: i64, arguments: &Value) -> Result<ChildRequest, String> {
        if !matches!(
            self.state,
            SessionState::Configuring | SessionState::Running | SessionState::Stopped
        ) || self.stop_requested
        {
            return Err("the session is ending".into());
        }
        if self.child_requests.len() >= MAX_CHILD_REQUESTS {
            return Err("too many child sessions are waiting".into());
        }
        let request = match arguments.get("request").and_then(Value::as_str) {
            Some("launch") => RequestKind::Launch,
            Some("attach") => RequestKind::Attach,
            _ => return Err("`request` must be `launch` or `attach`".into()),
        };
        let configuration = arguments
            .get("configuration")
            .filter(|c| c.is_object())
            .ok_or("`configuration` must be an object")?;
        if configuration.to_string().len() > MAX_CHILD_CONFIGURATION {
            return Err("the child session's configuration is too large".into());
        }
        check_child_configuration(&self.arguments, request, configuration)?;
        Ok(ChildRequest {
            seq,
            request,
            configuration: configuration.clone(),
        })
    }

    /// Child sessions the adapter asked for and the owner has not taken.
    pub fn child_requests(&self) -> &[ChildRequest] {
        &self.child_requests
    }

    /// Child sessions the adapter asked for, oldest first; each must be
    /// answered with [`Session::answer_child`].
    pub fn take_child_requests(&mut self) -> Vec<ChildRequest> {
        std::mem::take(&mut self.child_requests)
    }

    /// Tell the adapter whether its child session started.
    pub fn answer_child(&mut self, seq: i64, result: Result<(), String>) {
        if let Err(reason) = &result {
            self.push_console(
                "important",
                format!("A child session was not started: {reason}"),
            );
        }
        let _ = self.connection.respond(seq, "startDebugging", result);
    }

    /// Connect a session started with [`Transport::Deferred`] to the
    /// adapter's loopback port, or fail it with the reason there is none.
    /// Hand the adapter's process tree to `holder` (the person taking
    /// over an agent session's debug session).
    pub fn set_holder(&mut self, holder: ide_process::Holder) {
        self.holder = holder;
        self.connection.set_holder(holder);
    }

    /// Takeover: the session and its adapter's process tree become the
    /// person's. Returns the limits that remain on the tree, or why its
    /// hand-over failed (the tree was stopped).
    pub fn hand_over_to_person(&mut self) -> Result<Vec<String>, String> {
        self.holder = ide_process::Holder::Person;
        self.connection.hand_over_to_person()
    }

    pub fn connect(&mut self, port: Result<crate::connection::Endpoint, String>) {
        if !self.waiting_for_port {
            return;
        }
        self.waiting_for_port = false;
        if let Err(reason) = &port
            && self.state.is_live()
        {
            self.fail(reason.clone());
        }
        // The wait for the port is the owner's; answers are timed from now.
        let now = Instant::now();
        for outstanding in self.pending.values_mut() {
            outstanding.deadline = now + self.limits.launch_timeout;
        }
        self.connection.connect_deferred(port);
    }

    /// Set one of the `launch`/`attach` arguments before they are sent
    /// (values a language server resolved); `pointer` names an object
    /// member path such as `/classPaths`. Refused once they were sent.
    pub fn set_launch_argument(&mut self, pointer: &str, value: Value) -> Result<(), SessionError> {
        if self.launched || self.state != SessionState::Launching {
            return Err(SessionError::Invalid(
                "the program was already started".into(),
            ));
        }
        let names: Vec<&str> = pointer.strip_prefix('/').unwrap_or("").split('/').collect();
        if names.iter().any(|n| n.is_empty()) {
            return Err(SessionError::Invalid(format!(
                "`{pointer}` is not an argument path"
            )));
        }
        if !self.arguments.is_object() {
            self.arguments = json!({});
        }
        let mut target = &mut self.arguments;
        for name in &names[..names.len() - 1] {
            let map = target.as_object_mut().expect("objects only");
            target = map.entry(name.to_string()).or_insert_with(|| json!({}));
            if !target.is_object() {
                *target = json!({});
            }
        }
        target
            .as_object_mut()
            .expect("objects only")
            .insert(names[names.len() - 1].to_owned(), value);
        Ok(())
    }

    /// The loopback port of the adapter's server (a child session joins
    /// it); `None` for an adapter on standard input and output.
    pub fn server_port(&self) -> Option<u16> {
        self.connection.server_port()
    }

    /// The debuggee, once the adapter has described it.
    pub fn process(&self) -> Option<&ProcessInfo> {
        self.process.as_ref()
    }

    /// End the session: `terminate` if the adapter supports it, then
    /// `disconnect` (ending the debuggee), then the process tree is killed
    /// if it is still there after the grace period.
    pub fn stop(&mut self) {
        if !self.state.is_live() || self.stop_requested {
            return;
        }
        self.stop_requested = true;
        self.state = SessionState::Terminating;
        let started = self.launched && self.configured;
        // An attached process was not ours to start: detach, never end it.
        if started && self.capabilities.terminate && !self.keep_program {
            let _ = self.send("terminate", json!({}), Pending::Terminate);
            self.disconnect_at = Some(Instant::now() + self.limits.stop_grace);
        } else {
            self.disconnect();
        }
    }

    fn disconnect(&mut self) {
        self.disconnect_at = None;
        if self.kill_at.is_some() {
            return;
        }
        let _ = self.send(
            "disconnect",
            json!({
                "restart": false,
                "terminateDebuggee": !self.keep_program,
            }),
            Pending::Disconnect,
        );
        self.kill_at = Some(Instant::now() + self.limits.stop_grace);
    }

    /// Kill the adapter's process tree now (trust revoked, application
    /// closing).
    pub fn kill(&mut self) {
        self.connection.kill();
        if self.state.is_live() {
            self.state = SessionState::Ended;
        }
    }

    /// Where the adapter runs.
    pub fn target(&self) -> &ExecutionTarget {
        &self.target
    }

    /// The adapter's restart bookkeeping (the shared policy).
    pub fn supervision(&self) -> &Supervision {
        &self.supervision
    }

    /// The session's execution target disconnected: the adapter cannot be
    /// reached, so the session ends (failed) and is not restarted; a new
    /// session can start once the target is back.
    pub fn target_lost(&mut self) {
        self.supervision.suspend();
        if self.state.is_live() {
            self.connection.kill();
            self.pending.clear();
            self.state = SessionState::Failed(
                "the debug target disconnected; start the session again when it is back".into(),
            );
            self.version += 1;
        }
    }

    fn fail(&mut self, message: String) {
        if self.state.is_live() {
            self.state = SessionState::Failed(message);
        }
        self.connection.terminate(self.limits.stop_grace);
    }

    fn resumed(&mut self) {
        self.suspend += 1;
        self.state = SessionState::Running;
        self.stop = None;
        self.selected_thread = None;
        self.stacks.clear();
        self.tasks = None;
        self.memory = None;
        self.disassembly = None;
        self.frames.clear();
        self.total_frames = None;
        self.selected_frame = None;
        self.scopes.clear();
        self.children.clear();
        self.origins.clear();
        self.exception = None;
        for watch in &mut self.watches {
            watch.result = WatchResult::NotEvaluated;
        }
    }

    // ---- the event loop --------------------------------------------------

    /// The next instant [`Session::poll`] has timed work.
    pub fn next_deadline(&self) -> Option<Instant> {
        if self.waiting_for_port {
            return None;
        }
        self.pending
            .values()
            .map(|p| p.deadline)
            .chain(self.kill_at)
            .chain(self.disconnect_at)
            .min()
    }

    /// Handle what arrived and what timed out.
    pub fn poll(&mut self, now: Instant) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        let was = self.state.clone();
        let pending = self.pending.len();
        let mut handled = false;
        for _ in 0..self.limits.messages_per_poll {
            let Ok(item) = self.connection.incoming.try_recv() else {
                break;
            };
            handled = true;
            match item {
                Incoming::Message(message) => self.handle(message, &mut events),
                Incoming::Refused { command } => {
                    self.push_console(
                        "important",
                        format!("Refused the adapter's `{command}` request."),
                    );
                    self.refused_reverse.push(command);
                    events.push(SessionEvent::Changed);
                }
                Incoming::StartDebugging { seq, arguments } => {
                    match self.child_request(seq, &arguments) {
                        Ok(request) => {
                            self.child_requests.push(request);
                            events.push(SessionEvent::ChildRequested);
                        }
                        Err(reason) => {
                            self.push_console(
                                "important",
                                format!("A child session was not started: {reason}"),
                            );
                            let _ = self.connection.respond(seq, "startDebugging", Err(reason));
                            events.push(SessionEvent::Changed);
                        }
                    }
                }
                Incoming::Closed(reason) => self.closed(reason),
                Incoming::Truncated => self.truncated(),
            }
        }
        self.timeouts(now);
        if self.disconnect_at.is_some_and(|at| now >= at) {
            self.disconnect();
        }
        if self.kill_at.is_some_and(|at| now >= at) {
            self.kill_at = None;
            self.connection.kill();
            if self.state.is_live() {
                self.state = SessionState::Ended;
            }
        }
        if handled || self.state != was || self.pending.len() != pending || !events.is_empty() {
            self.version = self.version.wrapping_add(1);
        }
        if self.state != was {
            events.push(SessionEvent::Changed);
            match &self.state {
                SessionState::Ended => events.push(SessionEvent::Ended),
                SessionState::Failed(message) => events.push(SessionEvent::Failed(message.clone())),
                _ => {}
            }
        }
        events
    }

    fn timeouts(&mut self, now: Instant) {
        if self.waiting_for_port {
            return;
        }
        let expired: Vec<i64> = self
            .pending
            .iter()
            .filter(|(_, p)| now >= p.deadline)
            .map(|(seq, _)| *seq)
            .collect();
        for seq in expired {
            let Some(outstanding) = self.pending.remove(&seq) else {
                continue;
            };
            let message = "the debug adapter did not answer in time".to_owned();
            match outstanding.what {
                Pending::Initialize | Pending::Start | Pending::ConfigurationDone => {
                    self.fail(message);
                }
                Pending::Variables { suspend, reference } if suspend == self.suspend => {
                    self.children.insert(reference, Children::Failed(message));
                }
                Pending::Evaluate { suspend, watch } if suspend == self.suspend => {
                    self.set_watch(watch, WatchResult::Error(message));
                }
                Pending::ThreadStack { suspend, thread } if suspend == self.suspend => {
                    self.stacks.insert(thread, StackState::Failed(message));
                }
                Pending::Tasks { suspend } if suspend == self.suspend => {
                    self.tasks = Some(WatchResult::Error(message));
                }
                Pending::ConsoleEvaluate { .. } => self.push_console("error", message),
                Pending::ReadMemory { suspend } if suspend == self.suspend => {
                    if let Some(view) = &mut self.memory {
                        view.state = MemoryState::Failed(message);
                    }
                }
                Pending::Disassemble { suspend } if suspend == self.suspend => {
                    if let Some(view) = &mut self.disassembly {
                        view.state = DisassemblyState::Failed(message);
                    }
                }
                Pending::Source { reference } => {
                    if let Some(entry) = self.sources.iter_mut().find(|(r, _)| *r == reference) {
                        entry.1 = SourceText::Failed(message);
                    }
                }
                Pending::Terminate => self.disconnect(),
                Pending::Disconnect => {
                    self.connection.kill();
                }
                _ => {}
            }
        }
    }

    /// The adapter's output stopped partway through a message. After the
    /// program exited or a stop was asked for, the adapter is tearing down
    /// and the session ends normally; before that it is broken output.
    fn truncated(&mut self) {
        if self.stop_requested || self.exit_code.is_some() {
            self.closed(None);
        } else {
            self.closed(Some(FrameError::Truncated.to_string()));
        }
    }

    fn closed(&mut self, reason: Option<String>) {
        self.pending.clear();
        self.kill_at = None;
        self.disconnect_at = None;
        if !self.state.is_live() {
            return;
        }
        // The adapter's tree goes with it.
        self.connection.terminate(self.limits.stop_grace);
        let ending = self.stop_requested || self.exit_code.is_some();
        if !ending {
            let stop = if self.state == SessionState::Launching {
                Stop::LaunchFailure
            } else {
                Stop::Crash
            };
            let decision =
                self.supervision
                    .stopped(&ServicePolicy::DEBUG_ADAPTER, stop, true, Instant::now());
            debug_assert_eq!(decision, Decision::GiveUp, "adapters are not restarted");
        }
        match reason {
            None if ending => self.state = SessionState::Ended,
            None => {
                let tail = self.connection.stderr_tail();
                let detail = failure_line(&tail)
                    .map(|l| format!(": {l}"))
                    .unwrap_or_default();
                self.state =
                    SessionState::Failed(format!("the debug adapter stopped unexpectedly{detail}"));
            }
            Some(reason) => {
                self.state = SessionState::Failed(format!(
                    "the debug adapter's output is invalid ({reason})"
                ));
            }
        }
    }

    fn handle(&mut self, message: Message, events: &mut Vec<SessionEvent>) {
        match message {
            Message::Response {
                request_seq,
                success,
                message,
                body,
                command,
                ..
            } => {
                // Unknown, timed-out or duplicate answers are ignored.
                let Some(outstanding) = self.pending.remove(&request_seq) else {
                    log::debug!("ignoring an answer to `{command}` ({request_seq})");
                    return;
                };
                let error = (!success).then(|| {
                    message
                        .or_else(|| {
                            body.pointer("/error/format")
                                .and_then(Value::as_str)
                                .map(str::to_owned)
                        })
                        .unwrap_or_else(|| format!("`{command}` failed"))
                });
                self.answer(outstanding.what, error, &body, events);
            }
            Message::Event { event, body, .. } => self.event(&event, &body, events),
            Message::Request { .. } => {}
        }
        events.push(SessionEvent::Changed);
    }

    fn answer(
        &mut self,
        what: Pending,
        error: Option<String>,
        body: &Value,
        events: &mut Vec<SessionEvent>,
    ) {
        match what {
            Pending::Initialize => {
                if let Some(error) = error {
                    return self.fail(format!("the debug adapter refused to start: {error}"));
                }
                self.capabilities = Capabilities::from_body(body);
                self.state = SessionState::Initializing;
                let command = match self.request {
                    RequestKind::Launch => "launch",
                    RequestKind::Attach => "attach",
                };
                let arguments = self.arguments.clone();
                let _ = self.send(command, arguments, Pending::Start);
            }
            Pending::Start => match error {
                Some(error) => self.fail(format!("the program could not be started: {error}")),
                None => {
                    self.launched = true;
                    self.maybe_running();
                }
            },
            Pending::ConfigurationDone => match error {
                Some(error) => self.fail(format!("the debugger could not be configured: {error}")),
                None => {
                    self.configured = true;
                    self.maybe_running();
                }
            },
            Pending::SetBreakpoints { path, lines } => {
                let Some(entries) = self.breakpoints.get_mut(&path) else {
                    return;
                };
                let capabilities = &self.capabilities;
                let mut sent: Vec<&mut Breakpoint> = entries
                    .iter_mut()
                    .filter(|b| crate::breakpoints::unsupported(capabilities, &b.options).is_none())
                    .collect();
                // Only apply the answer if these are still the lines asked.
                if sent.iter().map(|b| b.line).ne(lines.iter().copied()) {
                    return;
                }
                let reported = body
                    .get("breakpoints")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for (i, entry) in sent.iter_mut().enumerate() {
                    match (&error, reported.get(i)) {
                        (Some(error), _) => {
                            entry.verified = false;
                            entry.message = Some(error.clone());
                        }
                        (None, Some(b)) => {
                            entry.id = b.get("id").and_then(Value::as_i64);
                            entry.verified =
                                b.get("verified").and_then(Value::as_bool).unwrap_or(false);
                            entry.actual_line = u(b, "line").filter(|&l| l != entry.line);
                            entry.message = s(b, "message");
                        }
                        (None, None) => {
                            entry.verified = false;
                            entry.message = Some("the adapter did not report it".into());
                        }
                    }
                }
            }
            Pending::Threads => {
                if error.is_some() {
                    return;
                }
                self.threads = body
                    .get("threads")
                    .and_then(Value::as_array)
                    .map(|threads| {
                        threads
                            .iter()
                            .filter_map(|t| {
                                Some(Thread {
                                    id: t.get("id")?.as_i64()?,
                                    name: s(t, "name").unwrap_or_default(),
                                })
                            })
                            .take(1_000)
                            .collect()
                    })
                    .unwrap_or_default();
            }
            Pending::StackTrace { suspend, start } => {
                if suspend != self.suspend || self.state != SessionState::Stopped {
                    return;
                }
                if let Some(error) = error {
                    self.push_console("important", format!("Call stack unavailable: {error}"));
                    return;
                }
                if start != self.frames.len() {
                    return;
                }
                let room = self.limits.max_frames.saturating_sub(self.frames.len());
                let frames: Vec<Frame> = body
                    .get("stackFrames")
                    .and_then(Value::as_array)
                    .map(|frames| {
                        frames
                            .iter()
                            .filter_map(frame_of)
                            .take(room.min(self.limits.frames_page))
                            .collect()
                    })
                    .unwrap_or_default();
                self.total_frames = body
                    .get("totalFrames")
                    .and_then(Value::as_u64)
                    .and_then(|t| usize::try_from(t).ok());
                self.frames.extend(frames);
                // The first real frame: an async boundary is not one.
                if start == 0
                    && let Some(top) = self
                        .frames
                        .iter()
                        .find(|f| f.hint != FrameHint::Label)
                        .map(|f| f.id)
                {
                    events.extend(self.choose_frame(top));
                }
            }
            Pending::Scopes { suspend, frame } => {
                if suspend != self.suspend || self.selected_frame != Some(frame) || error.is_some()
                {
                    return;
                }
                self.scopes = body
                    .get("scopes")
                    .and_then(Value::as_array)
                    .map(|scopes| {
                        scopes
                            .iter()
                            .filter_map(|sc| {
                                Some(Scope {
                                    name: s(sc, "name")?,
                                    reference: sc.get("variablesReference")?.as_i64()?,
                                    expensive: sc
                                        .get("expensive")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false),
                                    registers: sc.get("presentationHint").and_then(Value::as_str)
                                        == Some("registers"),
                                })
                            })
                            .take(32)
                            .collect()
                    })
                    .unwrap_or_default();
                for scope in &self.scopes {
                    self.origins
                        .insert(scope.reference, (scope.name.clone(), String::new()));
                }
            }
            Pending::Variables { suspend, reference } => {
                if suspend != self.suspend || !self.children.contains_key(&reference) {
                    return;
                }
                if let Some(error) = error {
                    self.children.insert(reference, Children::Failed(error));
                    return;
                }
                let all = body
                    .get("variables")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let truncated = all.len() > self.limits.max_variables;
                let items: Vec<Variable> = all
                    .iter()
                    .take(self.limits.max_variables)
                    .filter_map(|v| {
                        Some(Variable {
                            name: truncate(s(v, "name")?, 200),
                            value: truncate(s(v, "value").unwrap_or_default(), 2_000),
                            type_name: s(v, "type").map(|t| truncate(t, 200)),
                            reference: v
                                .get("variablesReference")
                                .and_then(Value::as_i64)
                                .unwrap_or(0),
                            lazy: v
                                .pointer("/presentationHint/lazy")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            memory_reference: s(v, "memoryReference").map(|m| truncate(m, 200)),
                        })
                    })
                    .collect();
                let (scope, path) = self.origins.get(&reference).cloned().unwrap_or_default();
                for item in &items {
                    if item.reference > 0 {
                        let child = if path.is_empty() {
                            item.name.clone()
                        } else {
                            format!("{path}.{}", item.name)
                        };
                        self.origins
                            .entry(item.reference)
                            .or_insert((scope.clone(), child));
                    }
                }
                self.children
                    .insert(reference, Children::Loaded { items, truncated });
            }
            Pending::Evaluate { suspend, watch } => {
                if suspend != self.suspend {
                    return;
                }
                let result = match error {
                    Some(error) => WatchResult::Error(error),
                    None => WatchResult::Value {
                        value: truncate(s(body, "result").unwrap_or_default(), 2_000),
                        type_name: s(body, "type"),
                        reference: body
                            .get("variablesReference")
                            .and_then(Value::as_i64)
                            .unwrap_or(0),
                    },
                };
                self.set_watch(watch, result);
            }
            Pending::ThreadStack { suspend, thread } => {
                if suspend != self.suspend || self.state != SessionState::Stopped {
                    return;
                }
                let state = match error {
                    Some(error) => StackState::Failed(error),
                    None => StackState::Loaded(
                        (body.get("stackFrames").and_then(Value::as_array))
                            .into_iter()
                            .flatten()
                            .filter_map(frame_of)
                            .take(self.limits.frames_page)
                            .collect(),
                    ),
                };
                self.stacks.insert(thread, state);
            }
            Pending::Tasks { suspend } => {
                if suspend != self.suspend || self.state != SessionState::Stopped {
                    return;
                }
                self.tasks = Some(match error {
                    Some(error) => WatchResult::Error(error),
                    // Cut short it would be read as damaged, never as fewer
                    // tasks.
                    None => WatchResult::Value {
                        value: truncate(s(body, "result").unwrap_or_default(), MAX_TASKS_BYTES),
                        type_name: None,
                        reference: 0,
                    },
                });
            }
            Pending::ConsoleEvaluate { suspend } => match error {
                Some(error) => self.push_console("error", error),
                None => {
                    let text = truncate(s(body, "result").unwrap_or_default(), 2_000);
                    self.push_console("result", text);
                    // Children only while the stop it was evaluated in lasts.
                    let reference = body
                        .get("variablesReference")
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                    if suspend == self.suspend
                        && self.state == SessionState::Stopped
                        && reference > 0
                        && let Some(line) = self.console.back_mut()
                    {
                        line.reference = reference;
                    }
                }
            },
            Pending::ReadMemory { suspend } => {
                if suspend != self.suspend {
                    return;
                }
                let Some(view) = &mut self.memory else {
                    return;
                };
                view.state = match error {
                    Some(error) => MemoryState::Failed(error),
                    None => {
                        match decode_base64(body.get("data").and_then(Value::as_str).unwrap_or(""))
                        {
                            // Never more than was asked for.
                            Some(bytes) if bytes.len() as u64 <= view.count => {
                                MemoryState::Loaded {
                                    address: truncate(s(body, "address").unwrap_or_default(), 100),
                                    bytes,
                                    unreadable: body
                                        .get("unreadableBytes")
                                        .and_then(Value::as_u64)
                                        .unwrap_or(0),
                                }
                            }
                            Some(_) => MemoryState::Failed(
                                "the debugger sent more memory than was asked for".into(),
                            ),
                            None => MemoryState::Failed("the debugger sent unreadable data".into()),
                        }
                    }
                };
            }
            Pending::Disassemble { suspend } => {
                if suspend != self.suspend {
                    return;
                }
                let Some(view) = &mut self.disassembly else {
                    return;
                };
                view.state = match error {
                    Some(error) => DisassemblyState::Failed(error),
                    None => {
                        let mut path: Option<PathBuf> = None;
                        let mut line: Option<u32> = None;
                        let list = body
                            .get("instructions")
                            .and_then(Value::as_array)
                            .map(Vec::as_slice)
                            .unwrap_or_default();
                        let mut instructions = Vec::new();
                        for i in list.iter().take(view.count as usize) {
                            // Written when it changes: carried forward.
                            if let Some(location) = i.get("location") {
                                path = location
                                    .get("path")
                                    .and_then(Value::as_str)
                                    .map(PathBuf::from)
                                    .filter(|p| p.is_absolute());
                            }
                            if let Some(l) = u(i, "line") {
                                line = Some(l);
                            }
                            let Some(address) = s(i, "address") else {
                                continue;
                            };
                            instructions.push(Instruction {
                                address: truncate(address, 100),
                                bytes: s(i, "instructionBytes").map(|b| truncate(b, 100)),
                                text: truncate(s(i, "instruction").unwrap_or_default(), 500),
                                symbol: s(i, "symbol").map(|t| truncate(t, 500)),
                                path: path.clone(),
                                line,
                            });
                        }
                        DisassemblyState::Loaded(instructions)
                    }
                };
            }
            Pending::LoadedSources => {
                if let Some(error) = error {
                    self.push_console("important", format!("Loaded sources unavailable: {error}"));
                    return;
                }
                self.loaded_sources.clear();
                self.loaded_sources_dropped = 0;
                let sources: Vec<LoadedSource> = body
                    .get("sources")
                    .and_then(Value::as_array)
                    .map(|list| list.iter().filter_map(parse_source).collect())
                    .unwrap_or_default();
                for source in sources {
                    self.add_loaded_source(source);
                }
            }
            Pending::Source { reference } => {
                let Some(entry) = self.sources.iter_mut().find(|(r, _)| *r == reference) else {
                    return;
                };
                entry.1 = match error {
                    Some(error) => SourceText::Failed(error),
                    None => {
                        let mut text = s(body, "content").unwrap_or_default();
                        let truncated = text.len() > self.limits.max_source_bytes;
                        if truncated {
                            let mut end = self.limits.max_source_bytes;
                            while !text.is_char_boundary(end) {
                                end -= 1;
                            }
                            text.truncate(end);
                        }
                        SourceText::Loaded { text, truncated }
                    }
                };
            }
            Pending::ExceptionInfo { suspend } => {
                if suspend != self.suspend || error.is_some() {
                    return;
                }
                self.exception = Some(ExceptionInfo {
                    id: s(body, "exceptionId").unwrap_or_default(),
                    description: s(body, "description").map(|d| truncate(d, 2_000)),
                    break_mode: s(body, "breakMode").unwrap_or_default(),
                });
            }
            Pending::Resume | Pending::Pause => {
                if let Some(error) = error {
                    self.push_console("important", error);
                }
            }
            Pending::Terminate => {
                if error.is_some() {
                    self.disconnect();
                }
            }
            Pending::SetExceptionBreakpoints => {
                if let Some(error) = error {
                    self.push_console(
                        "console",
                        format!("The exception filters were not set: {error}"),
                    );
                }
            }
            Pending::SetFunctionBreakpoints { names } => {
                if self
                    .functions
                    .iter()
                    .map(|f| &f.breakpoint.name)
                    .ne(names.iter())
                {
                    return;
                }
                let reported = body
                    .get("breakpoints")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for (i, f) in self.functions.iter_mut().enumerate() {
                    match (&error, reported.get(i)) {
                        (Some(error), _) => {
                            f.verified = false;
                            f.message = Some(error.clone());
                        }
                        (None, Some(b)) => {
                            f.id = b.get("id").and_then(Value::as_i64);
                            f.verified =
                                b.get("verified").and_then(Value::as_bool).unwrap_or(false);
                            f.message = s(b, "message");
                        }
                        (None, None) => {
                            f.verified = false;
                            f.message = Some("the adapter did not report it".into());
                        }
                    }
                }
            }
            Pending::DataBreakpointInfo { name, access } => {
                let data_id = if error.is_none() {
                    s(body, "dataId")
                } else {
                    None
                };
                let description = s(body, "description").unwrap_or_else(|| name.clone());
                let can = data_id.is_some()
                    && body
                        .get("accessTypes")
                        .and_then(Value::as_array)
                        .is_none_or(|types| {
                            types.iter().any(|t| t.as_str() == Some(access.as_dap()))
                        });
                let message = match (&error, &data_id, can) {
                    (Some(e), _, _) => Some(e.clone()),
                    (None, None, _) => Some(format!("{description}: this value cannot be watched")),
                    (None, Some(_), false) => Some(format!(
                        "{description}: this debugger cannot stop on {} of it",
                        access.as_dap()
                    )),
                    _ => None,
                };
                if self.data.len() >= MAX_DATA_BREAKPOINTS {
                    return;
                }
                self.data.push(DataBreakpoint {
                    name,
                    access,
                    data_id: data_id.filter(|_| can),
                    description,
                    verified: false,
                    message,
                });
                if can && self.can_configure() {
                    let _ = self.send_data_breakpoints();
                }
            }
            Pending::SetDataBreakpoints { count } => {
                let reported = body
                    .get("breakpoints")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let mut sent = self.data.iter_mut().filter(|d| d.data_id.is_some());
                if reported.len() != count && error.is_none() {
                    return;
                }
                for i in 0..count {
                    let Some(d) = sent.next() else { break };
                    match (&error, reported.get(i)) {
                        (Some(e), _) => {
                            d.verified = false;
                            d.message = Some(e.clone());
                        }
                        (None, Some(b)) => {
                            d.verified =
                                b.get("verified").and_then(Value::as_bool).unwrap_or(false);
                            d.message = s(b, "message");
                        }
                        (None, None) => {}
                    }
                }
            }
            Pending::Disconnect => {
                // The adapter should now exit; give it the grace period.
                self.connection.terminate(self.limits.stop_grace);
            }
        }
    }

    fn set_watch(&mut self, id: u64, result: WatchResult) {
        if let Some(w) = self.watches.iter_mut().find(|w| w.id == id) {
            w.result = result;
        }
    }

    fn maybe_running(&mut self) {
        let done = self.launched
            && (self.configured || !self.capabilities.configuration_done)
            && self.initialized;
        if done
            && matches!(
                self.state,
                SessionState::Initializing | SessionState::Configuring
            )
        {
            self.state = SessionState::Running;
        }
    }

    fn configure(&mut self) {
        self.state = SessionState::Configuring;
        let sources: Vec<PathBuf> = self.breakpoints.keys().cloned().collect();
        for path in sources {
            if self.send_breakpoints(path).is_err() {
                return;
            }
        }
        if !self.functions.is_empty() && self.send_function_breakpoints().is_err() {
            return;
        }
        if !self.capabilities.exception_filters.is_empty() {
            // Filters the adapter does not offer are dropped, not sent.
            if let Some(chosen) = &mut self.exception_filters {
                let offered = &self.capabilities.exception_filters;
                chosen.retain(|f| offered.iter().any(|(id, _, _)| id == f));
            }
            let _ = self.send_exception_filters();
        }
        if self.capabilities.configuration_done {
            let _ = self.send("configurationDone", Value::Null, Pending::ConfigurationDone);
            // The threads the program starts with, asked before the first
            // stop can be: since LLVM 21, lldb-dap answers its first
            // `threads` with the list from before the program ran, whenever
            // that is asked. An adapter that cannot say yet refuses.
            let _ = self.send("threads", Value::Null, Pending::Threads);
        } else {
            self.configured = true;
        }
        self.maybe_running();
    }

    fn event(&mut self, event: &str, body: &Value, events: &mut Vec<SessionEvent>) {
        match event {
            "initialized" => {
                if self.initialized || !self.state.is_live() {
                    return;
                }
                self.initialized = true;
                if !self.stop_requested {
                    self.configure();
                }
            }
            "stopped" => {
                if !self.state.is_live() || self.stop_requested {
                    return;
                }
                self.resumed();
                self.state = SessionState::Stopped;
                let stop = StopInfo {
                    reason: s(body, "reason").unwrap_or_else(|| "pause".into()),
                    thread: body.get("threadId").and_then(Value::as_i64),
                    description: s(body, "description"),
                    text: s(body, "text").map(|t| truncate(t, 2_000)),
                    all_threads: body
                        .get("allThreadsStopped")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                };
                let reason = stop.reason.clone();
                self.stop = Some(stop);
                let suspend = self.suspend;
                let _ = self.send("threads", Value::Null, Pending::Threads);
                if let Some(thread) = self.current_thread() {
                    let _ = self.request_frames(thread, 0);
                    if reason == "exception" && self.capabilities.exception_info {
                        let _ = self.send(
                            "exceptionInfo",
                            json!({ "threadId": thread }),
                            Pending::ExceptionInfo { suspend },
                        );
                    }
                }
            }
            "continued" => {
                if self.state == SessionState::Stopped {
                    self.resumed();
                }
            }
            "thread" => {
                let id = body.get("threadId").and_then(Value::as_i64);
                match (s(body, "reason").as_deref(), id) {
                    (Some("started"), Some(id)) if !self.threads.iter().any(|t| t.id == id) => {
                        if self.threads.len() < 1_000 {
                            self.threads.push(Thread {
                                id,
                                name: format!("Thread {id}"),
                            });
                        }
                    }
                    (Some("exited"), Some(id)) => self.threads.retain(|t| t.id != id),
                    _ => {}
                }
            }
            "output" => {
                let category = s(body, "category").unwrap_or_else(|| "console".into());
                if category == "telemetry" {
                    return;
                }
                if let Some(output) = s(body, "output") {
                    let mut count = 0;
                    for line in output.lines() {
                        self.push_console(&category, line.to_owned());
                        count += 1;
                    }
                    // Masked as the console shows it.
                    let mut masked: Vec<String> = self
                        .console
                        .iter()
                        .rev()
                        .take(count)
                        .map(|l| l.text.clone())
                        .collect();
                    masked.reverse();
                    self.attribute_trace(body, masked);
                }
            }
            "breakpoint" => {
                let Some(b) = body.get("breakpoint") else {
                    return;
                };
                let Some(id) = b.get("id").and_then(Value::as_i64) else {
                    return;
                };
                for entry in self.breakpoints.values_mut().flatten() {
                    if entry.id == Some(id) {
                        if s(body, "reason").as_deref() == Some("removed") {
                            entry.verified = false;
                            entry.id = None;
                        } else {
                            entry.verified =
                                b.get("verified").and_then(Value::as_bool).unwrap_or(false);
                            entry.actual_line = u(b, "line").filter(|&l| l != entry.line);
                            entry.message = s(b, "message");
                        }
                    }
                }
            }
            "process" => {
                self.debuggee_pid = body
                    .get("systemProcessId")
                    .and_then(Value::as_u64)
                    .and_then(|p| u32::try_from(p).ok());
                self.process = Some(ProcessInfo {
                    name: truncate(s(body, "name").unwrap_or_default(), 500),
                    pid: self.debuggee_pid,
                    start_method: s(body, "startMethod"),
                });
            }
            "loadedSource" => {
                let Some(source) = body.get("source").and_then(parse_source) else {
                    return;
                };
                let same = |l: &LoadedSource| {
                    (l.path.is_some() && l.path == source.path)
                        || (l.reference.is_some() && l.reference == source.reference)
                };
                match s(body, "reason").as_deref() {
                    Some("removed") => self.loaded_sources.retain(|l| !same(l)),
                    Some("changed") | Some("new") => {
                        if let Some(existing) = self.loaded_sources.iter_mut().find(|l| same(l)) {
                            *existing = source;
                        } else {
                            self.add_loaded_source(source);
                        }
                    }
                    _ => {}
                }
            }
            "exited" => {
                self.exit_code = body.get("exitCode").and_then(Value::as_i64);
                if let Some(code) = self.exit_code {
                    self.push_console("console", format!("The program exited with code {code}."));
                }
            }
            "terminated" => {
                if !self.state.is_live() {
                    return;
                }
                self.stop_requested = true;
                self.state = SessionState::Terminating;
                self.disconnect();
            }
            _ => {}
        }
        let _ = events;
    }

    /// What a child session takes from `parent`: the values it masks, and
    /// that a program the parent attached to is left running.
    pub fn inherit(&mut self, parent: &Session) {
        self.masked = parent.masked.clone();
        self.keep_program |= parent.keep_program;
    }

    /// Mask these values in console output from now on (every length;
    /// a value split between two output events is masked in both).
    pub fn mask_values(&mut self, values: Vec<String>) {
        let mut values: Vec<String> = values.into_iter().filter(|v| !v.is_empty()).collect();
        values.sort_by_key(|v| std::cmp::Reverse(v.len()));
        values.dedup();
        self.masked = values;
    }

    /// Count an output event that names a source and line against the
    /// logpoint there (where the adapter put it, else where it was asked
    /// for). Output without a location, or at a line with no logpoint,
    /// is console output only.
    fn attribute_trace(&mut self, body: &Value, lines: Vec<String>) {
        let Some(path) = body
            .get("source")
            .and_then(|src| src.get("path"))
            .and_then(Value::as_str)
        else {
            return;
        };
        let Some(line) = u(body, "line") else {
            return;
        };
        let path = PathBuf::from(path);
        let key = if self.breakpoints.contains_key(&path) {
            Some(path)
        } else {
            // The adapter may spell the path differently (a symlink or
            // case): compare the files themselves.
            let real = std::fs::canonicalize(&path).ok();
            real.and_then(|real| {
                self.breakpoints
                    .keys()
                    .find(|k| std::fs::canonicalize(k).ok().as_ref() == Some(&real))
                    .cloned()
            })
        };
        let Some(entries) = key.and_then(|k| self.breakpoints.get_mut(&k)) else {
            return;
        };
        let at = |e: &Breakpoint| e.actual_line.unwrap_or(e.line) == line;
        let Some(entry) = entries
            .iter_mut()
            .find(|e| e.options.log_message.is_some() && at(e))
        else {
            return;
        };
        entry.hits = entry.hits.saturating_add(1);
        for text in lines {
            if entry.trace.len() >= TRACE_KEPT {
                entry.trace.pop_front();
            }
            entry.trace.push_back(text);
        }
    }

    fn push_console(&mut self, category: &str, text: String) {
        let text = if self.masked.is_empty() {
            text
        } else {
            self.mask_console(category, text)
        };
        if self.console.len() >= self.limits.console_lines {
            self.console.pop_front();
            self.console_dropped += 1;
        }
        self.console.push_back(ConsoleLine {
            category: category.to_owned(),
            text: truncate(text, self.limits.console_line_bytes),
            reference: 0,
        });
    }

    /// `text` with masked values replaced, and a value that started in
    /// the previous line of the same category and ends here masked in
    /// both.
    fn mask_console(&mut self, category: &str, text: String) -> String {
        let prev = self
            .console
            .back_mut()
            .filter(|l| l.category == category)
            .map(|l| &mut l.text);
        mask_text(&self.masked, prev, text)
    }
}

/// `text` with every `masked` value (longest first) replaced by `******`;
/// a value whose start ends `prev` and whose rest starts `text` is masked
/// in both.
fn mask_text(masked: &[String], prev: Option<&mut String>, text: String) -> String {
    let mut bytes = text.into_bytes();
    if let Some(prev) = prev {
        // A split point k: the value's first k bytes end the previous
        // line, the rest start this one.
        let split = masked.iter().map(String::as_bytes).find_map(|value| {
            (1..value.len())
                .find(|&k| prev.as_bytes().ends_with(&value[..k]) && bytes.starts_with(&value[k..]))
                .map(|k| (k, value.len() - k))
        });
        if let Some((before, after)) = split {
            let keep = prev.len() - before;
            let mut new_prev = prev.as_bytes()[..keep].to_vec();
            new_prev.extend_from_slice(b"******");
            *prev = String::from_utf8_lossy(&new_prev).into_owned();
            bytes.drain(..after);
        }
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match masked
            .iter()
            .map(String::as_bytes)
            .find(|v| bytes[i..].starts_with(v))
        {
            Some(v) => {
                out.extend_from_slice(b"******");
                i += v.len();
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Drop for Session {
    fn drop(&mut self) {
        self.connection.kill();
    }
}

/// The line of a stopped adapter's errors that says what went wrong. A
/// runtime prints its error first and then a trace, the error's fields or
/// its own version, so the last line alone often says nothing.
fn failure_line(tail: &[String]) -> Option<&str> {
    fn is_error(kind: &str) -> bool {
        let last = kind.rsplit(['.', ' ']).next().unwrap_or(kind);
        last.ends_with("Error") || last.ends_with("Exception") || last.eq_ignore_ascii_case("error")
    }
    // `TypeError: x`, `Error [ERR_X]: y`, `java.io.IOException: z`,
    // `error: w`, but no `at …` line of a trace.
    fn named(l: &str) -> Option<&str> {
        let l = l.trim();
        let (kind, rest) = l.split_once(':')?;
        let rest = rest.trim();
        if l.starts_with("at ") || rest.is_empty() {
            return None;
        }
        match kind.split_once(" [") {
            // Node.js names the class first: `O [Error]: x`, where a
            // minified program's class says nothing.
            Some((class, "Error]")) if !is_error(class) => Some(rest),
            Some((class, _)) => is_error(class).then_some(l),
            None => is_error(kind).then_some(l),
        }
    }
    let words = |l: &&String| l.chars().any(char::is_alphanumeric);
    (tail.iter().rev().find_map(|l| named(l)))
        .or_else(|| tail.iter().rfind(words).map(|l| l.trim()))
}

#[cfg(test)]
mod masking_tests {
    use super::mask_text;

    fn values(v: &[&str]) -> Vec<String> {
        let mut v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.len()));
        v
    }

    #[test]
    fn every_length_is_masked_and_the_longest_value_wins() {
        let masked = values(&["k", "k3y-value"]);
        assert_eq!(
            mask_text(&masked, None, "key=k3y-value k".into()),
            "******ey=****** ******"
        );
    }

    #[test]
    fn a_value_split_between_two_lines_is_masked_in_both() {
        let masked = values(&["s3cr3t"]);
        let mut prev = "token: s3c".to_owned();
        let next = mask_text(&masked, Some(&mut prev), "r3t done\n".into());
        assert_eq!(prev, "token: ******");
        assert_eq!(next, " done\n");
        assert!(!format!("{prev}{next}").contains("s3"));
    }

    #[test]
    fn text_without_values_and_partial_lookalikes_are_untouched() {
        let masked = values(&["s3cr3t"]);
        let mut prev = "nothing here s3".to_owned();
        let next = mask_text(&masked, Some(&mut prev), "x s3cr3".into());
        assert_eq!(prev, "nothing here s3");
        assert_eq!(next, "x s3cr3");
    }

    #[test]
    fn multibyte_values_are_masked_without_breaking_text() {
        let masked = values(&["пароль"]);
        assert_eq!(mask_text(&masked, None, "a пароль ü".into()), "a ****** ü");
    }
}

#[cfg(test)]
mod failure_tests {
    use super::failure_line;

    #[test]
    fn a_stopped_adapters_error_is_named_not_its_last_line() {
        let of = |lines: &[&str]| {
            let lines: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
            failure_line(&lines).map(str::to_owned)
        };
        // Node.js: the error, its trace and its fields.
        let node = [
            "      throw er; // Unhandled 'error' event",
            "      ^",
            "",
            "Error: write EPIPE",
            "    at afterWriteDispatched (node:internal/stream_base_commons:159:15)",
            "  errno: -32,",
            "}",
        ];
        assert_eq!(of(&node).as_deref(), Some("Error: write EPIPE"));
        // js-debug, whose classes are minified.
        let class = [
            "O [Error]: Unable to launch browser: \"Unable to attach to browser\"",
            "    at a (/x/js-debug/src/dapDebugServer.js:93:8576)",
            "  _cause: {",
            "    id: 9240,",
            "    showUser: true",
            "  }",
            "}",
        ];
        assert_eq!(
            of(&class).as_deref(),
            Some("Unable to launch browser: \"Unable to attach to browser\"")
        );
        let python = ["Traceback (most recent call last):", "ValueError: no port"];
        assert_eq!(of(&python).as_deref(), Some("ValueError: no port"));
        assert_eq!(of(&["cannot start", "}"]).as_deref(), Some("cannot start"));
        assert_eq!(of(&["}"]), None);
    }
}
