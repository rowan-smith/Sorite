//! The Debugger (NF-017, a port of the WebView's debugModel.ts and
//! DebugPanel.tsx, and of the egui debug and prediction panels): one
//! debugger state that the editor's gutter and line notes, the toolbar's
//! Run, Debug, Stop and Restart, and the Debugger in the bottom dock all
//! read, so they cannot disagree.
//!
//! The core owns sessions, breakpoints, stops, variables, watches, the
//! console and predictions; every intent here is checked by it. This
//! keeps only what the person chose in the dock (the tab, the open
//! variables, typed text, the target) and turns core state into rows and
//! words. Variables are fetched only when a node is opened and watches
//! only when evaluated: nothing here runs the program's code on its own.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Range, RangeInclusive};
use std::path::{Path, PathBuf};

use ide_core::debug::{
    Children, DataAccess, DebugSession, DisassemblyState, FunctionBreakpoint, InstructionStep,
    MemoryState, SessionState, SourceMatch, SourceText, StackState, WatchResult,
};
use ide_core::languages::LanguageId;
use ide_core::languages::predict::{PredictEnd, PredictKind, PredictResult};
use ide_core::prediction::PredictionView;
use ide_core::tasks::RunId;
use ide_core::{Ide, IdeEvent};
use ide_editor_view::{LineDeco, Rgba, Source};

use super::debug_threads::{self, Concurrency, Place, TaskSection};
use super::debug_value::{self, ValueView};

/// Prediction notes drawn per document, at most (`MAX_NOTES`).
pub const MAX_NOTES: usize = 200;
/// Rows of the variables tree, at most; deeper or longer trees end in a
/// "more" row.
pub const MAX_VARIABLE_ROWS: usize = 2000;
/// Depth of the variables tree, at most.
pub const MAX_DEPTH: usize = 8;
/// Breakpoint rows, at most.
pub const MAX_BREAKPOINT_ROWS: usize = 1000;
/// Console lines shown (the session keeps its own bounded ring).
pub const MAX_CONSOLE_LINES: usize = 2000;
/// Console bytes shown.
pub const MAX_CONSOLE_BYTES: usize = 256 * 1024;
/// Length of a typed watch or console expression, at most.
pub const MAX_EXPRESSION: usize = 4096;
/// Instructions disassembled from the paused one. None before it: code of
/// variable-length instructions (x86) cannot be decoded backwards
/// reliably, and lldb-dap answers a negative offset with bytes decoded
/// from the middle of instructions.
pub const DISASSEMBLY_COUNT: u64 = 64;
/// Bytes read for the memory view (the core allows more).
pub const MEMORY_COUNT: u64 = 256;
/// Bytes per row of the memory view.
pub const MEMORY_ROW: usize = 16;
/// Lines of a served source shown, at most (the session bounds its bytes).
pub const MAX_SOURCE_LINES: usize = 20_000;

// ---- prediction (moved from the egui application's prediction_ui) ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteKind {
    Value,
    Failure,
    Unknown,
}

/// A note at the end of a line. Every one starts with "predicted" or
/// "prediction stops", so the meaning never rests on colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineNote {
    pub text: String,
    pub kind: NoteKind,
}

/// Notes by 1-based line.
pub fn notes(result: &PredictResult) -> BTreeMap<u32, Vec<LineNote>> {
    let mut out: BTreeMap<u32, Vec<LineNote>> = BTreeMap::new();
    for item in &result.items {
        let (text, kind) = match &item.kind {
            PredictKind::Assigned { name, value } => {
                (format!("predicted: {name} = {value}"), NoteKind::Value)
            }
            PredictKind::Condition(b) => (format!("predicted: condition {b}"), NoteKind::Value),
            PredictKind::Returns(Some(value)) => {
                (format!("predicted return: {value}"), NoteKind::Value)
            }
            PredictKind::Returns(None) => ("predicted return".into(), NoteKind::Value),
            PredictKind::Failure(message) => {
                (format!("predicted failure: {message}"), NoteKind::Failure)
            }
            PredictKind::Unknown(reason) => {
                (format!("prediction stops: {reason}"), NoteKind::Unknown)
            }
            PredictKind::Unreachable { .. } => continue,
        };
        out.entry(item.line)
            .or_default()
            .push(LineNote { text, kind });
    }
    out
}

/// Lines that will not run (1-based, inclusive).
pub fn unreachable(result: &PredictResult) -> Vec<RangeInclusive<u32>> {
    result
        .items
        .iter()
        .filter_map(|i| match i.kind {
            PredictKind::Unreachable { last_line } => Some(i.line..=last_line),
            _ => None,
        })
        .collect()
}

/// Evidence and assumptions, for a tooltip.
pub fn explanation(result: &PredictResult) -> String {
    let mut text = String::from("Predicted from the source and observed values; nothing was run.");
    if !result.evidence.is_empty() {
        text.push_str("\nEvidence:");
        for e in &result.evidence {
            text.push_str(&format!("\n• {e}"));
        }
    }
    if !result.assumptions.is_empty() {
        text.push_str("\nAssumptions:");
        for a in &result.assumptions {
            text.push_str(&format!("\n• {a}"));
        }
    }
    if result.truncated {
        text.push_str("\nSome annotations were left out (limit reached).");
    }
    text
}

fn end_text(end: &PredictEnd) -> String {
    match end {
        PredictEnd::Returns {
            line,
            value: Some(v),
        } => format!("predicted return {v} at line {line}"),
        PredictEnd::Returns { line, value: None } => format!("predicted return at line {line}"),
        PredictEnd::Fails { line, message } => {
            format!("predicted failure at line {line}: {message}")
        }
        PredictEnd::Unknown { line, reason } => {
            format!("prediction stops at line {line}: {reason}")
        }
        PredictEnd::EndOfCode { line } => format!("runs to the end (line {line})"),
        PredictEnd::Limit(why) => format!("prediction stopped: {why}"),
    }
}

/// The prediction line of the Debugger (`predictionText`; `None`: nothing
/// to say).
pub fn prediction_text(view: &PredictionView) -> Option<String> {
    Some(match view {
        PredictionView::Hidden => return None,
        PredictionView::Off => "Prediction is off.".into(),
        PredictionView::Waiting => "Predicting…".into(),
        PredictionView::Unavailable(why) => format!("No prediction: {why}"),
        PredictionView::Ready { result, .. } => {
            let next = result
                .next_line()
                .map(|l| format!("next line {l}; "))
                .unwrap_or_default();
            format!("Prediction: {next}{}.", end_text(&result.end))
        }
    })
}

/// A ready prediction split by where each piece comes from, so the
/// Debugger never shows a guess as a fact: values the paused program
/// reported (observed), what the source alone says (static: which lines
/// run, which do not, how it ends), and values worked out without
/// running anything (speculative), with the assumptions they rest on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PredictionParts {
    pub observed: Vec<String>,
    pub from_source: Vec<String>,
    pub predicted: Vec<String>,
    pub assumptions: Vec<String>,
    pub truncated: bool,
}

pub fn prediction_parts(result: &PredictResult) -> PredictionParts {
    let mut parts = PredictionParts {
        observed: result.evidence.iter().take(MAX_NOTES).cloned().collect(),
        assumptions: result.assumptions.iter().take(MAX_NOTES).cloned().collect(),
        truncated: result.truncated,
        ..PredictionParts::default()
    };
    if !result.path.is_empty() {
        let lines: Vec<String> = result
            .path
            .iter()
            .take(MAX_NOTES)
            .map(u32::to_string)
            .collect();
        parts
            .from_source
            .push(format!("Runs lines {}", lines.join(", ")));
    }
    for range in unreachable(result).into_iter().take(MAX_NOTES) {
        let (a, b) = (*range.start(), *range.end());
        parts.from_source.push(if a == b {
            format!("Line {a} will not run")
        } else {
            format!("Lines {a} to {b} will not run")
        });
    }
    if let PredictEnd::EndOfCode { line } = result.end {
        parts
            .from_source
            .push(format!("Runs to the end (line {line})"));
    }
    for (line, notes) in notes(result) {
        for note in notes {
            if parts.predicted.len() >= MAX_NOTES {
                break;
            }
            parts.predicted.push(format!("Line {line}: {}", note.text));
        }
    }
    if !matches!(result.end, PredictEnd::EndOfCode { .. }) {
        parts
            .predicted
            .push(format!("Ends: {}", end_text(&result.end)));
    }
    parts
}

// ---- words (debugModel.ts) ------------------------------------------

/// One line for a session's state (`sessionText`).
pub fn session_text(state: &SessionState, stop: Option<&str>, exit_code: Option<i64>) -> String {
    match state {
        SessionState::Launching | SessionState::Initializing | SessionState::Configuring => {
            "Starting…".into()
        }
        SessionState::Running => "Running".into(),
        SessionState::Stopped => match stop {
            Some(reason) => format!("Paused ({reason})"),
            None => "Paused".into(),
        },
        SessionState::Terminating => "Stopping…".into(),
        SessionState::Ended => match exit_code {
            Some(code) => format!("Ended (exit code {code})"),
            None => "Ended".into(),
        },
        SessionState::Failed(message) => format!("Failed: {message}"),
    }
}

/// The words of a session.
pub fn session_words(session: &DebugSession) -> String {
    session_text(
        session.state(),
        session.stop_info().map(|s| s.reason.as_str()),
        session.exit_code(),
    )
}

/// A watch's value (`watchText`).
pub fn watch_text(result: &WatchResult) -> String {
    match result {
        WatchResult::NotEvaluated => "not evaluated".into(),
        WatchResult::Pending => "…".into(),
        WatchResult::Value {
            value,
            type_name: Some(t),
            ..
        } => format!("{value} ({t})"),
        WatchResult::Value { value, .. } => value.clone(),
        WatchResult::Error(e) => format!("error: {e}"),
    }
}

/// What F5 does (`startOrContinue`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum F5 {
    /// Continue the paused session.
    Continue,
    /// Start a new session.
    Start,
    /// A session runs: nothing.
    Nothing,
}

pub fn start_or_continue(ide: &Ide) -> F5 {
    match ide.debug_session().map(DebugSession::state) {
        Some(SessionState::Stopped) => F5::Continue,
        Some(s) if s.is_live() => F5::Nothing,
        _ => F5::Start,
    }
}

/// A new stop to reveal (`stopKey`): the session, its suspend generation
/// and the paused place. `None` while not paused.
pub fn stop_key(ide: &Ide) -> Option<(u64, u64, PathBuf, u32)> {
    let session = ide.debug_session()?;
    if *session.state() != SessionState::Stopped {
        return None;
    }
    let (id, _) = ide.debug_label()?;
    let (path, line) = ide.debug_position()?;
    Some((id, session.suspend_generation(), path.to_path_buf(), line))
}

// ---- the editor's marks (debugMarks) --------------------------------

/// What kind of breakpoint a line has (its gutter shape and its name).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakpointKind {
    Line,
    /// With a condition or a hit count.
    Conditional,
    /// A logpoint: prints its message and does not stop.
    Log,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BreakpointMark {
    pub kind: BreakpointKind,
    pub enabled: bool,
    /// A live session's debugger has not confirmed it.
    pub unverified: bool,
}

/// An agent session's breakpoint on a line: its shape differs from the
/// person's, and its name says which session set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentMark {
    pub session: u64,
    pub enabled: bool,
    /// Kept in a debug session the person took over.
    pub kept: bool,
}

/// What an editor of one file draws for the debugger: the paused line,
/// breakpoints, and a ready prediction's notes, unreachable lines, next
/// line and failure line (all 1-based).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    pub paused: Option<u32>,
    pub breakpoints: BTreeMap<u32, BreakpointMark>,
    /// Agent sessions' breakpoints (AG-010), drawn apart from the person's.
    pub agent_breakpoints: BTreeMap<u32, AgentMark>,
    /// The notes of a line joined, and whether one is a failure.
    pub notes: BTreeMap<u32, (String, bool)>,
    pub unreachable: Vec<RangeInclusive<u32>>,
    pub next_line: Option<u32>,
    pub failure_line: Option<u32>,
}

impl Marks {
    pub fn is_empty(&self) -> bool {
        *self == Marks::default()
    }
}

fn kind_of(options: &ide_core::debug::BreakpointOptions) -> BreakpointKind {
    if options.log_message.is_some() {
        BreakpointKind::Log
    } else if options.condition.is_some() || options.hit_condition.is_some() {
        BreakpointKind::Conditional
    } else {
        BreakpointKind::Line
    }
}

/// The marks of `path` (`debugMarks`).
pub fn marks(ide: &Ide, path: &Path) -> Marks {
    let mut out = Marks {
        paused: ide
            .debug_position()
            .filter(|(p, _)| *p == path)
            .map(|(_, line)| line),
        ..Marks::default()
    };
    if let Some(lines) = ide.breakpoints().get(path) {
        let live = ide.debug_session().is_some_and(|s| s.state().is_live());
        for &line in lines {
            let (kind, enabled) = ide
                .breakpoint(path, line)
                .map_or((BreakpointKind::Line, true), |e| {
                    (kind_of(&e.options), e.enabled)
                });
            let unverified = live
                && enabled
                && ide
                    .breakpoint_status(path, line)
                    .is_some_and(|b| !b.verified);
            out.breakpoints.insert(
                line,
                BreakpointMark {
                    kind,
                    enabled,
                    unverified,
                },
            );
        }
    }
    for (session, b, kept) in agent_breakpoints(ide) {
        if let ide_core::agent_debug::BreakpointAt::Source { path: p, line } = &b.at
            && p == path
        {
            out.agent_breakpoints.entry(*line).or_insert(AgentMark {
                session: session.0,
                enabled: b.enabled,
                kept,
            });
        }
    }
    if let Some(result) = ide.prediction().for_path(path) {
        out.unreachable = unreachable(result);
        for (line, notes) in notes(result).into_iter().take(MAX_NOTES) {
            let text = notes
                .iter()
                .map(|n| n.text.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            let failure = notes.iter().any(|n| n.kind == NoteKind::Failure);
            out.notes.insert(line, (text, failure));
        }
        if let Some(insight) = ide.prediction_insight() {
            for h in &insight.hazards {
                let note = format!("{} ({})", h.kind.label(), h.rule);
                let entry = out.notes.entry(h.line).or_insert((String::new(), false));
                if !entry.0.is_empty() {
                    entry.0.push_str("; ");
                }
                entry.0.push_str(&note);
                // Shown as a failure only when a value makes it real here.
                entry.1 |= h.because.is_some();
            }
        }
        out.next_line = result.next_line();
        out.failure_line = match &result.end {
            PredictEnd::Fails { line, .. } => Some(*line),
            _ => None,
        };
    }
    out
}

/// What the toolbar's run controls see of the debugger: a live session
/// shows Stop; Restart restarts it.
pub fn live(ide: &Ide) -> bool {
    ide.debug_session().is_some_and(|s| s.state().is_live())
}

// ---- targets ----------------------------------------------------------

/// Something the person can debug.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebugTarget {
    /// A source program of a project (for example a Python file).
    Program { project: String, path: PathBuf },
    /// An executable a build reported.
    Artifact { run: RunId, target: String },
}

impl DebugTarget {
    pub fn label(&self) -> String {
        match self {
            DebugTarget::Program { path, .. } => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            DebugTarget::Artifact { target, run } => format!("{target} (build run {})", run.0),
        }
    }
}

/// Targets available now: the active source file of a project whose
/// debugger runs sources, and executables of finished builds (newest
/// first, one per name).
pub fn targets(ide: &Ide, active_file: Option<&Path>) -> Vec<DebugTarget> {
    let mut targets = Vec::new();
    if let Some(path) = active_file
        && let Some(project) = ide.single_file_debug_project(path)
    {
        targets.push(DebugTarget::Program {
            project: project.id.clone(),
            path: path.to_path_buf(),
        });
    }
    let mut seen = BTreeSet::new();
    for run in ide.task_runs().iter().rev() {
        for artifact in run.artifacts.iter().filter(|a| !a.test) {
            if seen.insert(artifact.target.clone()) {
                targets.push(DebugTarget::Artifact {
                    run: run.id,
                    target: artifact.target.clone(),
                });
            }
        }
    }
    targets
}

// ---- the dock -----------------------------------------------------------

/// The Debugger's tabs. The call stack stays beside the variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Variables,
    /// One value laid out for reading (P4-037).
    Value,
    Watches,
    Console,
    Breakpoints,
    Threads,
    /// Sources the program loaded (scripts, modules, generated code).
    Sources,
    /// Machine code around the paused instruction (native code).
    Disassembly,
    /// The program's memory, read only (native code).
    Memory,
}

impl Tab {
    pub const ALL: [Tab; 9] = [
        Tab::Variables,
        Tab::Value,
        Tab::Watches,
        Tab::Console,
        Tab::Breakpoints,
        Tab::Threads,
        Tab::Sources,
        Tab::Disassembly,
        Tab::Memory,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Variables => "Variables",
            Tab::Value => "Value",
            Tab::Watches => "Watches",
            Tab::Console => "Console",
            Tab::Breakpoints => "Breakpoints",
            Tab::Threads => "Threads",
            Tab::Sources => "Loaded Sources",
            Tab::Disassembly => "Disassembly",
            Tab::Memory => "Memory",
        }
    }
}

/// What the person asks the debugger for. [`Debugger::apply`] hands it to
/// the core, which checks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    Start(DebugTarget),
    Continue,
    Pause,
    StepOver,
    StepIn,
    StepOut,
    /// End the focused session.
    Stop,
    /// End the focused session and start its target again.
    Restart,
    /// Focus another session.
    Focus(u64),
    /// End one session; the others keep running.
    StopSession(u64),
    SelectFrame(i64),
    SelectThread(i64),
    /// Read where these threads are.
    ReadStacks(Vec<i64>),
    /// Ask the paused program for its tasks (runs code in it).
    ReadTasks,
    /// Show the focused session's CPU and memory (the frontend does it).
    ShowResources,
    /// Open a task's line in the editor (the frontend does it).
    OpenTask(PathBuf, u32),
    MoreFrames,
    Expand(i64),
    Collapse(i64),
    /// Lay out a variable (by its container and name) in the Value tab.
    ViewValue {
        container: i64,
        name: String,
    },
    /// Read the fields of these rows of the value shown.
    ReadRows(Vec<i64>),
    AddWatch(String),
    EvaluateWatch(u64),
    RemoveWatch(u64),
    /// Evaluate what the person typed in the console.
    Evaluate(String),
    /// A breakpoint on or off.
    SetEnabled(PathBuf, u32, bool),
    RemoveBreakpoint(PathBuf, u32),
    RemoveAllBreakpoints,
    /// An agent session's breakpoint on or off (the agent cannot turn it
    /// on again).
    SetAgentBreakpointEnabled(ide_core::contracts::wire::AgentSessionId, u64, bool),
    /// Remove an agent session's breakpoint; it cannot set one there
    /// again. `kept`: one kept after a takeover.
    RemoveAgentBreakpoint {
        session: ide_core::contracts::wire::AgentSessionId,
        id: u64,
        kept: bool,
    },
    /// Make a kept agent breakpoint one of the person's own.
    KeepAgentBreakpoint(ide_core::contracts::wire::AgentSessionId, u64),
    /// Break when the function of this name is entered.
    AddFunctionBreakpoint(String),
    /// Remove the function breakpoint at this index.
    RemoveFunctionBreakpoint(usize),
    /// An exception filter of the focused session on or off.
    SetExceptionFilter(String, bool),
    /// Break when a variable (by its container and name) is accessed.
    AddDataBreakpoint {
        container: i64,
        name: String,
        access: DataAccess,
    },
    /// Remove the focused session's data breakpoint at this index.
    RemoveDataBreakpoint(usize),
    /// Step one machine instruction.
    StepInstruction(InstructionStep),
    /// Ask the program for its loaded sources again.
    RefreshSources,
    /// Show a source the debugger serves (no file on disk).
    ShowSource {
        reference: i64,
        name: String,
    },
    /// Open a loaded source's file in the editor (the host does it).
    OpenSource(PathBuf),
    /// Show a tab of the Debugger.
    ShowTab(Tab),
    /// Disassemble around the selected frame's instruction.
    Disassemble,
    /// Read memory at a reference (a variable's or a typed address).
    ReadMemory {
        reference: String,
        offset: i64,
    },
    /// Prediction on or off for every language without an override.
    SetPrediction(bool),
    /// Override prediction for one language (`None` follows the global
    /// setting).
    SetPredictionFor(LanguageId, Option<bool>),
    /// Set a breakpoint where the prediction suggests one.
    SetSuggestedBreakpoint,
}

/// A row of the call stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameRow {
    pub id: i64,
    pub text: String,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VarKind {
    /// Opens: its children are fetched when it is.
    Node {
        reference: i64,
        expanded: bool,
        /// Opening it runs code (a getter).
        lazy: bool,
    },
    Leaf,
    Loading,
    Failed,
    /// More values exist than were shown.
    More,
}

/// A row of the variables tree (a scope at level 0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarRow {
    pub level: usize,
    pub text: String,
    pub kind: VarKind,
    /// A variable (not a scope): its container's reference and its name,
    /// for a data breakpoint.
    pub variable: Option<(i64, String)>,
    /// Where it lives in memory (native code).
    pub memory: Option<String>,
}

/// An exception filter of the focused session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterRow {
    pub filter: String,
    pub label: String,
    pub on: bool,
}

/// A data breakpoint of the focused session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataRow {
    pub text: String,
    pub status: String,
    pub verified: bool,
}

/// A source the program loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRow {
    pub name: String,
    pub path: Option<PathBuf>,
    pub reference: Option<i64>,
}

/// What the focused session's debugger can do beyond the basics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Features {
    pub function_breakpoints: bool,
    pub data_breakpoints: bool,
    pub loaded_sources: bool,
    pub disassemble: bool,
    pub read_memory: bool,
    pub step_instruction: bool,
}

/// Lines of a read-only text: a served source, a disassembly or memory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextPanel {
    pub title: String,
    /// "Loading…", a failure, or a note on what was left out.
    pub note: Option<String>,
    pub lines: Vec<String>,
    /// The line to mark (the paused instruction).
    pub current: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchRow {
    pub id: u64,
    pub expression: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BreakpointRow {
    /// `None` for a function breakpoint.
    pub place: Option<(PathBuf, u32)>,
    /// The index of a function breakpoint.
    pub function: Option<usize>,
    pub text: String,
    pub kind: BreakpointKind,
    pub enabled: bool,
    /// What the debugger said, while a session is live.
    pub status: Option<String>,
    /// A logpoint's latest messages in the focused session (a
    /// tracepoint), oldest first, at most [`TRACE_ROWS`].
    pub trace: Vec<String>,
}

/// Messages a logpoint row shows under it.
pub const TRACE_ROWS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadRow {
    pub id: i64,
    pub text: String,
    /// Its function and line, once its call stack was read.
    pub at: String,
    /// What it waits for, as its call stack suggests.
    pub waits: Option<String>,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub id: u64,
    pub text: String,
    pub focused: bool,
    pub live: bool,
    pub level: usize,
}

/// The prediction switch for the paused file's language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageSwitch {
    pub id: LanguageId,
    pub name: String,
    pub on: bool,
}

/// The prediction part of the Debugger.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PredictionSection {
    pub enabled: bool,
    pub language: Option<LanguageSwitch>,
    pub status: Option<String>,
    pub explanation: Option<String>,
    pub parts: Option<PredictionParts>,
    /// What the prediction rests on (P4-027).
    pub insight: Option<InsightParts>,
}

/// The prediction's inputs, hazards, state and suggested breakpoint as
/// words, all bounded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InsightParts {
    /// "Line 2: n = 2 (observed in Locals.n); 1 (static, written in the source)".
    pub inputs: Vec<String>,
    /// "Line 5: possible null dereference (Pyright/reportOptionalMemberAccess): …".
    pub hazards: Vec<String>,
    /// "m = 3".
    pub state: Vec<String>,
    /// "Line 7: calls are not followed".
    pub suggestion: Option<String>,
    /// A breakpoint is already at the suggested line.
    pub suggestion_set: bool,
}

/// [`InsightParts`] of `insight`.
pub fn insight_parts(
    ide: &Ide,
    insight: &ide_core::prediction_insight::PredictionInsight,
) -> InsightParts {
    let mut parts = InsightParts::default();
    for x in insight
        .explanations
        .iter()
        .filter(|x| !x.inputs.is_empty())
        .take(MAX_NOTES)
    {
        let mut inputs: Vec<String> = x.inputs.iter().map(|i| i.text()).collect();
        if x.more {
            inputs.push("…".into());
        }
        parts
            .inputs
            .push(format!("Line {}: {}", x.line, inputs.join("; ")));
    }
    for h in insight.hazards.iter().take(MAX_NOTES) {
        let mut text = format!(
            "Line {}: {} ({}): {}",
            h.line,
            h.kind.label(),
            h.rule,
            h.message
        );
        if let Some(b) = &h.because {
            text.push_str(&format!(". Here {}", b.text()));
        }
        parts.hazards.push(text);
    }
    parts.state = insight
        .state
        .iter()
        .map(|(n, v)| format!("{n} = {v}"))
        .collect();
    if insight.state_more {
        parts.state.push("…".into());
    }
    if let Some(s) = &insight.suggestion {
        parts.suggestion = Some(format!("Line {}: {}", s.line, s.reason));
        parts.suggestion_set = ide.breakpoint(&s.path, s.line).is_some();
    }
    parts
}

/// Which execution controls are enabled.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Controls {
    pub live: bool,
    pub paused: bool,
    pub running: bool,
    pub can_start: bool,
    pub can_restart: bool,
}

/// The Debugger as shown in one frame: words and rows, all bounded.
#[derive(Debug, Clone, Default)]
pub struct DebugView {
    pub targets: Vec<DebugTarget>,
    pub controls: Controls,
    pub sessions: Vec<SessionRow>,
    /// "label: Paused (breakpoint)" and the stop's text.
    pub status: Option<String>,
    pub exception: Option<String>,
    /// The paused source may not be the code that runs.
    pub source_warning: Option<String>,
    pub frames: Vec<FrameRow>,
    pub more_frames: bool,
    pub variables: Vec<VarRow>,
    pub watches: Vec<WatchRow>,
    pub breakpoints: Vec<BreakpointRow>,
    /// Agent sessions' breakpoints (AG-010), after the person's.
    pub agent_breakpoints: Vec<AgentBreakpointRow>,
    pub breakpoint_problems: Vec<String>,
    pub threads: Vec<ThreadRow>,
    /// Filled while the Threads tab is shown.
    pub concurrency: Concurrency,
    pub prediction: PredictionSection,
    pub console_dropped: u64,
    pub features: Features,
    pub exception_filters: Vec<FilterRow>,
    pub data_breakpoints: Vec<DataRow>,
    pub sources: Vec<SourceRow>,
    pub sources_dropped: u64,
    /// The served source the person chose.
    pub source: Option<TextPanel>,
    pub disassembly: Option<TextPanel>,
    /// The selected frame has an instruction to disassemble around.
    pub can_disassemble: bool,
    pub memory: Option<TextPanel>,
    /// The value the person chose to view, at this stop.
    pub value: Option<ValueView>,
}

/// What the dock keeps between frames.
#[derive(Debug, Default)]
pub struct Debugger {
    pub tab: Tab,
    /// The chosen target (the first available when unset or gone).
    pub target: Option<DebugTarget>,
    /// The target last started: Restart starts it again.
    pub last: Option<DebugTarget>,
    pub watch_input: String,
    pub console_input: String,
    /// Variable references the person opened, for this stop.
    expanded: BTreeSet<i64>,
    /// The value in the Value tab: its container's reference and its name.
    viewed: Option<(i64, String)>,
    /// Parts asked for to show it; one that failed is not asked again.
    value_read: BTreeSet<i64>,
    /// The current cell of the Value tab's table.
    pub value_cell: (usize, usize),
    stop: Option<(u64, u64)>,
    /// The selected row of the variables tree.
    pub selected_row: usize,
    pub console: ConsoleText,
    /// Views built (the hidden-view assertion).
    pub builds: u64,
    /// Typed in the Breakpoints tab: a function to break in.
    pub function_input: String,
    /// Typed in the Memory tab: a memory reference (an address).
    pub memory_input: String,
    /// The served source shown in Loaded Sources: its session, reference
    /// and name.
    source: Option<(u64, i64, String)>,
    /// The session whose loaded sources were asked for.
    sources_asked: Option<u64>,
    /// The stop and instruction last disassembled, so a refusal is not
    /// asked again every frame.
    disassembled: Option<(Option<(u64, u64)>, String)>,
}

impl Debugger {
    /// Build the view (count it) from the core and `targets`.
    pub fn view(&mut self, ide: &Ide, targets: Vec<DebugTarget>) -> DebugView {
        self.builds += 1;
        let session = ide.debug_session();
        // References are valid for one stop only.
        let stop = ide
            .debug_label()
            .zip(session.map(DebugSession::suspend_generation))
            .map(|((id, _), g)| (id, g));
        if stop != self.stop {
            self.expanded.clear();
            self.viewed = None;
            self.value_read.clear();
            self.selected_row = 0;
            self.stop = stop;
        }
        if self.target.as_ref().is_none_or(|t| !targets.contains(t)) {
            self.target = targets.first().cloned();
        }
        let state = session.map(|s| s.state().clone());
        let live = state.as_ref().is_some_and(SessionState::is_live);
        let paused = state == Some(SessionState::Stopped);
        let mut view = DebugView {
            controls: Controls {
                live,
                paused,
                running: state == Some(SessionState::Running),
                can_start: self.target.is_some(),
                can_restart: live && self.last.is_some(),
            },
            sessions: sessions(ide),
            breakpoints: breakpoint_rows(ide),
            agent_breakpoints: agent_breakpoint_rows(ide),
            breakpoint_problems: ide.breakpoint_problems().to_vec(),
            prediction: prediction_section(ide),
            targets,
            ..DebugView::default()
        };
        let Some(session) = session else {
            self.source = None;
            return view;
        };
        let caps = session.capabilities();
        view.features = Features {
            function_breakpoints: caps.function_breakpoints,
            data_breakpoints: caps.data_breakpoints,
            loaded_sources: caps.loaded_sources,
            disassemble: caps.disassemble,
            read_memory: caps.read_memory,
            step_instruction: caps.stepping_granularity,
        };
        if let Some((id, _)) = ide.debug_label() {
            view.exception_filters = ide
                .debug_exception_filters(id)
                .into_iter()
                .map(|(filter, label, on)| FilterRow {
                    label: if label.is_empty() {
                        filter.clone()
                    } else {
                        label
                    },
                    filter,
                    on,
                })
                .collect();
        }
        view.data_breakpoints = ide
            .debug_data_breakpoints()
            .iter()
            .map(|d| DataRow {
                text: format!("{} ({})", d.name, access_words(d.access)),
                status: if d.verified {
                    "set".into()
                } else {
                    match &d.message {
                        Some(m) => format!("not set: {m}"),
                        None => "waiting for the debugger".into(),
                    }
                },
                verified: d.verified,
            })
            .collect();
        view.sources = session
            .loaded_sources()
            .iter()
            .map(|s| SourceRow {
                name: s.name.clone(),
                path: s.path.clone(),
                reference: s.reference,
            })
            .collect();
        view.sources_dropped = session.loaded_sources_dropped();
        let focused = ide.debug_label().map(|(id, _)| id);
        view.source = self
            .source
            .as_ref()
            .filter(|(id, _, _)| Some(*id) == focused)
            .map(|(_, reference, name)| source_panel(session, *reference, name));
        let ip = session
            .selected_frame()
            .and_then(|id| session.frames().iter().find(|f| f.id == id))
            .and_then(|f| f.instruction_pointer.clone());
        view.can_disassemble = paused && caps.disassemble && ip.is_some();
        view.disassembly = session
            .disassembly()
            .map(|d| disassembly_panel(d, ip.as_deref()));
        view.memory = session.memory().map(memory_panel);
        let label = ide.debug_label().map(|(_, l)| l).unwrap_or_default();
        let mut status = format!("{label}: {}", session_words(session));
        if let Some(stop) = session.stop_info()
            && let Some(text) = stop.text.as_ref().or(stop.description.as_ref())
        {
            status.push_str(&format!(": {text}"));
        }
        view.status = Some(status);
        view.exception = session.exception().map(|e| {
            format!(
                "Exception {}: {}",
                e.id,
                e.description.as_deref().unwrap_or("")
            )
        });
        if let Some((path, _)) = ide.debug_position()
            && let SourceMatch::Changed(why) = ide.debug_source_match(path)
        {
            view.source_warning = Some(format!(
                "The source shown may not be the code that runs: {why}."
            ));
        }
        view.frames = session
            .frames()
            .iter()
            .map(|frame| FrameRow {
                id: frame.id,
                text: frame_text(ide, frame),
                selected: session.selected_frame() == Some(frame.id),
            })
            .collect();
        view.more_frames = paused && session.more_frames();
        if paused {
            for scope in session.scopes() {
                let title = if scope.expensive {
                    format!("{} (may be slow)", scope.name)
                } else {
                    scope.name.clone()
                };
                self.variable_rows(
                    session,
                    scope.reference,
                    title,
                    false,
                    0,
                    (None, None),
                    &mut view.variables,
                );
            }
        }
        self.selected_row = self
            .selected_row
            .min(view.variables.len().saturating_sub(1));
        if paused {
            view.value = self.value_view(session, ide.debug_lists_values_without_code());
        }
        view.watches = session
            .watches()
            .iter()
            .map(|w| WatchRow {
                id: w.id,
                expression: w.expression.clone(),
                value: watch_text(&w.result),
            })
            .collect();
        let stopped_thread = session.stop_info().and_then(|s| s.thread);
        let shown = paused && self.tab == Tab::Threads;
        let rules = if shown {
            ide.debug_thread_waits()
        } else {
            Vec::new()
        };
        let own = |path: &Path| ide.roots().iter().any(|r| path.starts_with(r.root()));
        let mut waits = Vec::new();
        view.threads = session
            .threads()
            .iter()
            .map(|t| {
                let stack = session.thread_stack(t.id).filter(|_| shown);
                let place = match stack {
                    Some(StackState::Loaded(frames)) => debug_threads::place(frames, &rules, own),
                    other => Place {
                        at: debug_threads::state_text(other).to_owned(),
                        wait: None,
                    },
                };
                waits.push(place.wait.as_ref().map(|(w, _)| *w));
                ThreadRow {
                    at: place.at,
                    waits: place
                        .wait
                        .map(|(w, function)| format!("waiting for {} ({function})", w.text())),
                    id: t.id,
                    text: if stopped_thread == Some(t.id) {
                        format!("{} (paused here)", t.name)
                    } else {
                        t.name.clone()
                    },
                    selected: session.selected_thread() == Some(t.id),
                }
            })
            .collect();
        if shown {
            let on_request = ide.debug_stacks_on_request();
            view.concurrency = Concurrency {
                unread: debug_threads::next_unread(session, on_request),
                notes: debug_threads::notes(&rules, view.threads.len(), &waits, on_request),
                tasks: match (ide.debug_tasks(), ide.debug_task_query()) {
                    (_, None) => TaskSection::Unavailable,
                    (None, Some(runs)) => TaskSection::Ask(runs.to_owned()),
                    (Some(Err(e)), _) => TaskSection::Failed(e),
                    (Some(Ok(None)), _) => TaskSection::Reading,
                    (Some(Ok(Some(tasks))), _) => {
                        TaskSection::Read(debug_threads::task_table(&tasks, own))
                    }
                },
            };
        }
        view.console_dropped = session.console_dropped();
        view
    }

    fn value_view(&self, session: &DebugSession, pure: bool) -> Option<ValueView> {
        let (container, name) = self.viewed.as_ref()?;
        let Some(Children::Loaded { items, .. }) = session.children(*container) else {
            return None;
        };
        let variable = items.iter().find(|v| v.name == *name)?;
        let mut value = debug_value::layout(
            variable,
            session.children(variable.reference),
            |reference| session.children(reference),
            pure,
        );
        value.unread.retain(|r| !self.value_read.contains(r));
        value.ask &= !value.unread.is_empty();
        Some(value)
    }

    #[allow(clippy::too_many_arguments)]
    fn variable_rows(
        &self,
        session: &DebugSession,
        reference: i64,
        text: String,
        lazy: bool,
        level: usize,
        named: (Option<(i64, String)>, Option<String>),
        out: &mut Vec<VarRow>,
    ) {
        if out.len() >= MAX_VARIABLE_ROWS {
            return;
        }
        let expanded = self.expanded.contains(&reference);
        out.push(VarRow {
            level,
            text,
            kind: VarKind::Node {
                reference,
                expanded,
                lazy,
            },
            variable: named.0,
            memory: named.1,
        });
        if !expanded {
            return;
        }
        let row = |text: String, kind| VarRow {
            level: level + 1,
            text,
            kind,
            variable: None,
            memory: None,
        };
        match session.children(reference) {
            None | Some(Children::Loading) => out.push(row("…".into(), VarKind::Loading)),
            Some(Children::Failed(e)) => {
                out.push(row(format!("unavailable: {e}"), VarKind::Failed));
            }
            Some(Children::Loaded { items, truncated }) => {
                for item in items {
                    if out.len() >= MAX_VARIABLE_ROWS {
                        out.push(row("(more values not shown)".into(), VarKind::More));
                        return;
                    }
                    let mut text = format!("{} = {}", item.name, item.value);
                    if let Some(t) = &item.type_name {
                        text.push_str(&format!(": {t}"));
                    }
                    let named = (
                        Some((reference, item.name.clone())),
                        item.memory_reference.clone(),
                    );
                    if item.reference > 0 && level + 1 < MAX_DEPTH {
                        if item.lazy {
                            text.push_str(" (opening runs code)");
                        }
                        self.variable_rows(
                            session,
                            item.reference,
                            text,
                            item.lazy,
                            level + 1,
                            named,
                            out,
                        );
                    } else {
                        out.push(VarRow {
                            variable: named.0,
                            memory: named.1,
                            ..row(text, VarKind::Leaf)
                        });
                    }
                }
                if *truncated {
                    out.push(row("(more values not shown)".into(), VarKind::More));
                }
            }
        }
    }

    /// The intent of a key on the selected variables row: Right opens a
    /// closed node, Left closes an open one, Up and Down move.
    pub fn variables_key(&mut self, rows: &[VarRow], key: TreeKey) -> Option<Intent> {
        let row = rows.get(self.selected_row)?;
        match (key, &row.kind) {
            (TreeKey::Down, _) => {
                self.selected_row = (self.selected_row + 1).min(rows.len() - 1);
                None
            }
            (TreeKey::Up, _) => {
                self.selected_row = self.selected_row.saturating_sub(1);
                None
            }
            (
                TreeKey::Right | TreeKey::Toggle,
                VarKind::Node {
                    reference,
                    expanded: false,
                    ..
                },
            ) => Some(Intent::Expand(*reference)),
            (
                TreeKey::Left | TreeKey::Toggle,
                VarKind::Node {
                    reference,
                    expanded: true,
                    ..
                },
            ) => Some(Intent::Collapse(*reference)),
            (TreeKey::Left, _) => {
                // To the parent row.
                let level = row.level;
                if let Some(parent) = rows[..self.selected_row]
                    .iter()
                    .rposition(|r| r.level < level)
                {
                    self.selected_row = parent;
                }
                None
            }
            _ => None,
        }
    }

    /// Hand `intent` to the core. Events (the editor going to a frame)
    /// are for the host to handle.
    pub fn apply(&mut self, ide: &mut Ide, intent: Intent) -> Result<Vec<IdeEvent>, String> {
        let none = |r: Result<(), String>| r.map(|()| Vec::new());
        match intent {
            Intent::Start(target) => self.start(ide, target),
            Intent::Restart => {
                let target = self.last.clone().ok_or("nothing to restart")?;
                ide.debug_stop();
                self.start(ide, target)
            }
            Intent::Continue => none(ide.debug_continue()),
            Intent::Pause => none(ide.debug_pause()),
            Intent::StepOver => none(ide.debug_step_over()),
            Intent::StepIn => none(ide.debug_step_in()),
            Intent::StepOut => none(ide.debug_step_out()),
            Intent::Stop => {
                ide.debug_stop();
                Ok(Vec::new())
            }
            Intent::Focus(id) => ide.debug_focus(id),
            Intent::StopSession(id) => {
                ide.debug_stop_session(id);
                Ok(Vec::new())
            }
            Intent::SelectFrame(frame) => ide.debug_select_frame(frame),
            Intent::SelectThread(thread) => ide.debug_select_thread(thread),
            Intent::ReadStacks(threads) => {
                for thread in threads {
                    ide.debug_request_thread_stack(thread)?;
                }
                Ok(Vec::new())
            }
            Intent::ReadTasks => none(ide.debug_request_tasks()),
            Intent::MoreFrames => none(ide.debug_load_more_frames()),
            Intent::Expand(reference) => {
                self.expanded.insert(reference);
                none(ide.debug_expand(reference))
            }
            Intent::Collapse(reference) => {
                self.expanded.remove(&reference);
                ide.debug_collapse(reference);
                Ok(Vec::new())
            }
            Intent::ViewValue { container, name } => {
                let reference = match ide.debug_session().and_then(|s| s.children(container)) {
                    Some(Children::Loaded { items, .. }) => items
                        .iter()
                        .find(|v| v.name == name)
                        .map(|v| if v.lazy { 0 } else { v.reference }),
                    _ => None,
                }
                .ok_or("that value is gone")?;
                self.viewed = Some((container, name));
                self.value_read.clear();
                self.value_cell = (0, 0);
                self.tab = Tab::Value;
                none(ide.debug_expand(reference))
            }
            Intent::ReadRows(references) => {
                for reference in references {
                    self.value_read.insert(reference);
                    ide.debug_expand(reference)?;
                }
                Ok(Vec::new())
            }
            Intent::AddWatch(expression) => {
                let expression = bounded_expression(&expression)?;
                none(ide.debug_add_watch(&expression).map(|_| ()))
            }
            Intent::EvaluateWatch(id) => none(ide.debug_evaluate_watch(id)),
            Intent::RemoveWatch(id) => {
                ide.debug_remove_watch(id);
                Ok(Vec::new())
            }
            Intent::Evaluate(expression) => {
                let expression = bounded_expression(&expression)?;
                none(ide.debug_evaluate_console(&expression))
            }
            Intent::SetEnabled(path, line, enabled) => {
                let options = ide
                    .breakpoint(&path, line)
                    .map(|e| e.options.clone())
                    .ok_or("no breakpoint there")?;
                none(ide.set_breakpoint(&path, line, options, enabled))
            }
            Intent::RemoveBreakpoint(path, line) => none(ide.remove_breakpoint(&path, line)),
            Intent::RemoveAllBreakpoints => none(ide.clear_breakpoints()),
            Intent::SetAgentBreakpointEnabled(session, id, on) => {
                if ide.set_agent_breakpoint_enabled(session, id, on) {
                    Ok(Vec::new())
                } else {
                    Err("That agent breakpoint is gone".into())
                }
            }
            Intent::RemoveAgentBreakpoint { session, id, kept } => {
                if kept {
                    ide.release_kept_agent_breakpoint(session, id, false)
                        .map(|()| Vec::new())
                } else if ide.remove_agent_breakpoint(session, id) {
                    Ok(Vec::new())
                } else {
                    Err("That agent breakpoint is gone".into())
                }
            }
            Intent::KeepAgentBreakpoint(session, id) => ide
                .release_kept_agent_breakpoint(session, id, true)
                .map(|()| Vec::new()),
            Intent::AddFunctionBreakpoint(name) => {
                let breakpoint = FunctionBreakpoint {
                    name: name.trim().to_owned(),
                    condition: None,
                    hit_condition: None,
                };
                breakpoint.check()?;
                let mut all = ide.function_breakpoints().to_vec();
                if all.iter().any(|b| b.name == breakpoint.name) {
                    return Err(format!(
                        "there is a breakpoint on {} already",
                        breakpoint.name
                    ));
                }
                all.push(breakpoint);
                none(ide.set_function_breakpoints(all))
            }
            Intent::RemoveFunctionBreakpoint(index) => {
                let mut all = ide.function_breakpoints().to_vec();
                if index >= all.len() {
                    return Err("no such function breakpoint".into());
                }
                all.remove(index);
                none(ide.set_function_breakpoints(all))
            }
            Intent::SetExceptionFilter(filter, on) => {
                let (id, _) = ide.debug_label().ok_or("no program is being debugged")?;
                let chosen = ide
                    .debug_exception_filters(id)
                    .into_iter()
                    .filter(|(f, _, was)| if *f == filter { on } else { *was })
                    .map(|(f, _, _)| f)
                    .collect();
                none(ide.set_debug_exception_filters(id, chosen))
            }
            Intent::AddDataBreakpoint {
                container,
                name,
                access,
            } => none(ide.debug_add_data_breakpoint(container, &name, access)),
            Intent::RemoveDataBreakpoint(index) => none(ide.debug_remove_data_breakpoint(index)),
            Intent::StepInstruction(step) => none(ide.debug_step_instruction(step)),
            Intent::RefreshSources => {
                self.sources_asked = ide.debug_label().map(|(id, _)| id);
                none(ide.debug_request_loaded_sources())
            }
            Intent::ShowSource { reference, name } => {
                let (id, _) = ide.debug_label().ok_or("no program is being debugged")?;
                self.source = Some((id, reference, name));
                let loaded = ide
                    .debug_session()
                    .and_then(|s| s.source_text(reference))
                    .is_some_and(|t| !matches!(t, SourceText::Failed(_)));
                if loaded {
                    Ok(Vec::new())
                } else {
                    none(ide.debug_load_source(reference))
                }
            }
            // The host opens files; nothing for the core.
            Intent::OpenSource(_) | Intent::OpenTask(..) | Intent::ShowResources => Ok(Vec::new()),
            Intent::ShowTab(tab) => {
                self.tab = tab;
                Ok(Vec::new())
            }
            Intent::Disassemble => {
                let session = ide.debug_session().ok_or("no program is being debugged")?;
                let ip = session
                    .selected_frame()
                    .and_then(|id| session.frames().iter().find(|f| f.id == id))
                    .and_then(|f| f.instruction_pointer.clone())
                    .ok_or("the selected frame has no instruction to disassemble")?;
                self.disassembled = Some((self.stop, ip.clone()));
                none(ide.debug_disassemble(&ip, 0, DISASSEMBLY_COUNT))
            }
            Intent::ReadMemory { reference, offset } => {
                let reference = reference.trim();
                if reference.is_empty() {
                    return Err("type a memory reference, such as an address".into());
                }
                if reference.len() > MAX_EXPRESSION {
                    return Err(format!("a reference is at most {MAX_EXPRESSION} bytes"));
                }
                none(ide.debug_read_memory(reference, offset, MEMORY_COUNT))
            }
            Intent::SetPrediction(on) => {
                ide.set_prediction_enabled(on);
                Ok(Vec::new())
            }
            Intent::SetPredictionFor(language, value) => {
                ide.set_prediction_for_language(&language, value);
                Ok(Vec::new())
            }
            Intent::SetSuggestedBreakpoint => {
                ide.set_suggested_breakpoint()?;
                Ok(Vec::new())
            }
        }
    }

    fn start(&mut self, ide: &mut Ide, target: DebugTarget) -> Result<Vec<IdeEvent>, String> {
        self.target = Some(target.clone());
        match &target {
            DebugTarget::Program { project, path } => ide.debug_program(project, path)?,
            DebugTarget::Artifact { run, target } => ide.debug_artifact(*run, target)?,
        };
        self.last = Some(target);
        Ok(Vec::new())
    }

    /// What the shown tab needs fetched without the person asking: the
    /// loaded sources once per session, and the disassembly around the
    /// selected frame when it is not shown yet. Neither runs the
    /// program's code.
    pub fn wanted(&self, ide: &Ide, view: &DebugView) -> Option<Intent> {
        match self.tab {
            // On its own only from a debugger that runs no code for it.
            Tab::Value => {
                let value = view.value.as_ref()?;
                (!value.ask && !value.unread.is_empty())
                    .then(|| Intent::ReadRows(value.unread.clone()))
            }
            // Listing a call stack runs no program code.
            Tab::Threads => (!view.concurrency.unread.is_empty())
                .then(|| Intent::ReadStacks(view.concurrency.unread.clone())),
            Tab::Sources if view.features.loaded_sources => {
                let id = ide.debug_label().map(|(id, _)| id)?;
                (self.sources_asked != Some(id)).then_some(Intent::RefreshSources)
            }
            Tab::Disassembly if view.can_disassemble => {
                let session = ide.debug_session()?;
                let ip = session
                    .selected_frame()
                    .and_then(|id| session.frames().iter().find(|f| f.id == id))
                    .and_then(|f| f.instruction_pointer.as_deref())?;
                let shown = session.disassembly().map(|d| d.reference.as_str());
                let asked = self
                    .disassembled
                    .as_ref()
                    .is_some_and(|(stop, r)| *stop == self.stop && r == ip);
                (shown != Some(ip) && !asked).then_some(Intent::Disassemble)
            }
            _ => None,
        }
    }

    /// Read the focused session's console into [`Debugger::console`]
    /// when it changed (only while the Console tab is shown).
    pub fn sync_console(&mut self, ide: &Ide) {
        self.console.sync(ide);
    }
}

/// Keys of a tree row ([`Debugger::variables_key`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeKey {
    Up,
    Down,
    Left,
    Right,
    /// Enter or a click on the row.
    Toggle,
}

fn bounded_expression(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("type an expression".into());
    }
    if text.len() > MAX_EXPRESSION {
        return Err(format!("an expression is at most {MAX_EXPRESSION} bytes"));
    }
    Ok(text.to_owned())
}

/// A frame's row: its name, where it is, and (P4-026) where that source
/// comes from when it is not the person's own: a dependency, generated
/// code, or source only the debugger has (decompiled or inferred).
fn frame_text(ide: &Ide, frame: &ide_core::debug::Frame) -> String {
    let place = match (&frame.path, &frame.source_name) {
        (Some(path), _) => format!(
            "{}:{}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            frame.line
        ),
        (None, Some(name)) => format!("{name}:{}", frame.line),
        (None, None) => "no source".into(),
    };
    let origin = match (&frame.path, frame.source_reference) {
        (Some(path), _) => ide.source_origin(path).label(),
        (None, Some(_)) => Some("from the debugger, not a file".into()),
        (None, None) => None,
    };
    match origin {
        Some(origin) => format!("{}  {place}  ({origin})", frame.name),
        None => format!("{}  {place}", frame.name),
    }
}

fn sessions(ide: &Ide) -> Vec<SessionRow> {
    let infos = ide.debug_sessions();
    let level = |mut parent: Option<u64>| {
        let mut level = 0;
        while let Some(p) = parent
            && level < MAX_DEPTH
        {
            level += 1;
            parent = infos.iter().find(|i| i.id == p).and_then(|i| i.parent);
        }
        level
    };
    infos
        .iter()
        .map(|info| {
            let words = ide
                .debug_session_by_id(info.id)
                .map_or_else(|| info.state.label(), session_words);
            let agent = match ide.debug_holder(info.id) {
                Some(ide_core::debug::Holder::AgentSession(n)) => format!(" (agent session {n})"),
                _ => String::new(),
            };
            SessionRow {
                id: info.id,
                text: format!("{}{agent}: {words}", info.label),
                focused: info.focused,
                live: info.state.is_live(),
                level: level(info.parent),
            }
        })
        .collect()
}

/// Every agent session's breakpoints with the session, and whether each
/// was kept in a debug session the person took over. Empty unless agent
/// sessions exist (test builds until AG-012).
fn agent_breakpoints(
    ide: &Ide,
) -> Vec<(
    ide_core::contracts::wire::AgentSessionId,
    ide_core::agent_debug::AgentBreakpoint,
    bool,
)> {
    let mut out: Vec<_> = ide
        .agent_session_states()
        .into_iter()
        .flat_map(|(id, _)| {
            ide.agent_breakpoints(id)
                .into_iter()
                .map(move |b| (id, b, false))
        })
        .collect();
    out.extend(
        ide.kept_agent_breakpoints()
            .into_iter()
            .map(|(id, b)| (id, b, true)),
    );
    out.truncate(MAX_BREAKPOINT_ROWS);
    out
}

/// One agent session's breakpoint in the Breakpoints view, grouped after
/// the person's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentBreakpointRow {
    pub session: ide_core::contracts::wire::AgentSessionId,
    pub id: u64,
    /// `main.rs:12` or `function total`, with its hit count.
    pub text: String,
    pub enabled: bool,
    pub kept: bool,
}

fn agent_breakpoint_rows(ide: &Ide) -> Vec<AgentBreakpointRow> {
    agent_breakpoints(ide)
        .into_iter()
        .map(|(session, b, kept)| {
            let mut text = super::agents::place(&b.at);
            if let Some(n) = b.hit_count {
                text.push_str(&format!(" from hit {n}"));
            }
            AgentBreakpointRow {
                session,
                id: b.id,
                text,
                enabled: b.enabled,
                kept,
            }
        })
        .collect()
}

fn breakpoint_rows(ide: &Ide) -> Vec<BreakpointRow> {
    let live = ide.debug_session().is_some_and(|s| s.state().is_live());
    let mut rows = Vec::new();
    'files: for (path, lines) in ide.breakpoints() {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        for &line in lines {
            if rows.len() >= MAX_BREAKPOINT_ROWS {
                break 'files;
            }
            let entry = ide.breakpoint(path, line);
            let (kind, enabled) = entry.map_or((BreakpointKind::Line, true), |e| {
                (kind_of(&e.options), e.enabled)
            });
            let mut text = format!("{name}:{line}");
            if let Some(e) = entry {
                if let Some(c) = &e.options.condition {
                    text.push_str(&format!(" when {c}"));
                }
                if let Some(h) = &e.options.hit_condition {
                    text.push_str(&format!(" hits {h}"));
                }
                if let Some(m) = &e.options.log_message {
                    text.push_str(&format!(" logs \"{m}\""));
                }
            }
            let found = (live && enabled)
                .then(|| ide.breakpoint_status(path, line))
                .flatten();
            let status = found.map(|b| {
                let mut status = if b.verified {
                    match b.actual_line {
                        Some(l) if l != line => format!("set at line {l}"),
                        _ => "set".to_owned(),
                    }
                } else {
                    match &b.message {
                        Some(m) => format!("not set: {m}"),
                        None => "not set".to_owned(),
                    }
                };
                match b.hits {
                    0 => {}
                    1 => status.push_str(", logged once"),
                    n => status.push_str(&format!(", logged {n} times")),
                }
                status
            });
            let trace = found
                .map(|b| {
                    let skip = b.trace.len().saturating_sub(TRACE_ROWS);
                    b.trace.iter().skip(skip).cloned().collect()
                })
                .unwrap_or_default();
            rows.push(BreakpointRow {
                place: Some((path.clone(), line)),
                function: None,
                text,
                kind,
                enabled,
                status,
                trace,
            });
        }
    }
    let first_function = rows.len();
    for f in ide.function_breakpoints().iter().take(MAX_BREAKPOINT_ROWS) {
        rows.push(BreakpointRow {
            place: None,
            function: Some(rows.len() - first_function),
            text: format!("function {}", f.name),
            kind: BreakpointKind::Line,
            enabled: true,
            trace: Vec::new(),
            status: live
                .then(|| {
                    ide.debug_function_breakpoints()
                        .iter()
                        .find(|b| b.breakpoint.name == f.name)
                })
                .flatten()
                .map(|b| match (b.verified, &b.message) {
                    (true, _) => "set".to_owned(),
                    (false, Some(m)) => format!("not set: {m}"),
                    (false, None) => "not set".to_owned(),
                }),
        });
    }
    rows
}

fn access_words(access: DataAccess) -> &'static str {
    match access {
        DataAccess::Read => "when read",
        DataAccess::Write => "when written",
        DataAccess::ReadWrite => "when read or written",
    }
}

fn source_panel(session: &DebugSession, reference: i64, name: &str) -> TextPanel {
    let mut panel = TextPanel {
        title: format!("{name} (served by the debugger, read-only)"),
        ..TextPanel::default()
    };
    match session.source_text(reference) {
        None | Some(SourceText::Loading) => panel.note = Some("Loading…".into()),
        Some(SourceText::Failed(e)) => panel.note = Some(format!("Not available: {e}")),
        Some(SourceText::Loaded { text, truncated }) => {
            let mut lines = text.lines();
            panel.lines = lines
                .by_ref()
                .take(MAX_SOURCE_LINES)
                .map(str::to_owned)
                .collect();
            if *truncated || lines.next().is_some() {
                panel.note = Some("The source is longer than shown.".into());
            }
        }
    }
    panel
}

fn disassembly_panel(view: &ide_core::debug::DisassemblyView, ip: Option<&str>) -> TextPanel {
    let mut panel = TextPanel {
        title: format!("From {}", view.reference),
        ..TextPanel::default()
    };
    match &view.state {
        DisassemblyState::Loading => panel.note = Some("Loading…".into()),
        DisassemblyState::Failed(e) => panel.note = Some(format!("Not available: {e}")),
        DisassemblyState::Loaded(instructions) => {
            let ip = ip.and_then(parse_address);
            let mut place: Option<(Option<&Path>, Option<u32>)> = None;
            for i in instructions {
                let here = (i.path.as_deref(), i.line);
                if i.line.is_some() && place != Some(here) {
                    let file = i
                        .path
                        .as_deref()
                        .and_then(Path::file_name)
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    panel.lines.push(format!(
                        "{file}:{}{}",
                        i.line.unwrap_or_default(),
                        i.symbol
                            .as_deref()
                            .map(|s| format!("  {s}"))
                            .unwrap_or_default()
                    ));
                }
                place = Some(here);
                if ip.is_some() && parse_address(&i.address) == ip {
                    panel.current = Some(panel.lines.len());
                }
                // Adapters separate the mnemonic with a tab.
                let text: String = i.text.split_whitespace().collect::<Vec<_>>().join(" ");
                panel.lines.push(format!(
                    "  {:<18} {:<24} {text}",
                    i.address,
                    i.bytes.as_deref().unwrap_or(""),
                ));
            }
        }
    }
    panel
}

fn memory_panel(view: &ide_core::debug::MemoryView) -> TextPanel {
    let mut panel = TextPanel {
        title: if view.offset == 0 {
            format!("{} bytes at {}", view.count, view.reference)
        } else {
            format!(
                "{} bytes at {} {:+}",
                view.count, view.reference, view.offset
            )
        },
        ..TextPanel::default()
    };
    match &view.state {
        MemoryState::Loading => panel.note = Some("Loading…".into()),
        MemoryState::Failed(e) => panel.note = Some(format!("Not available: {e}")),
        MemoryState::Loaded {
            address,
            bytes,
            unreadable,
        } => {
            panel.lines = hex_rows(address, bytes);
            if *unreadable > 0 {
                panel.note = Some(format!("{unreadable} bytes after these could not be read."));
            } else if bytes.is_empty() {
                panel.note = Some("No bytes could be read.".into());
            }
        }
    }
    panel
}

/// An address as the adapter writes it (`0x…` hexadecimal or decimal).
fn parse_address(text: &str) -> Option<u64> {
    let text = text.trim();
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// Rows of a hex dump: address (or offset when the address is not a
/// number), sixteen bytes, and the printable ASCII.
pub fn hex_rows(address: &str, bytes: &[u8]) -> Vec<String> {
    let base = parse_address(address);
    bytes
        .chunks(MEMORY_ROW)
        .enumerate()
        .map(|(i, chunk)| {
            let at = (i * MEMORY_ROW) as u64;
            let place = match base {
                Some(b) => format!("{:#018x}", b.wrapping_add(at)),
                None => format!("+{at:#06x}"),
            };
            let mut hex = String::with_capacity(MEMORY_ROW * 3);
            for j in 0..MEMORY_ROW {
                match chunk.get(j) {
                    Some(b) => hex.push_str(&format!("{b:02x} ")),
                    None => hex.push_str("   "),
                }
            }
            let ascii: String = chunk
                .iter()
                .map(|&b| {
                    if b.is_ascii_graphic() || b == b' ' {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            format!("{place}  {hex} {ascii}")
        })
        .collect()
}

fn prediction_section(ide: &Ide) -> PredictionSection {
    let settings = ide.prediction_settings();
    let mut section = PredictionSection {
        enabled: settings.enabled,
        status: prediction_text(ide.prediction()),
        ..PredictionSection::default()
    };
    if let Some((path, _)) = ide.debug_position() {
        let language = ide.languages().detect(path);
        let on = settings
            .languages
            .get(language.id.as_str())
            .copied()
            .unwrap_or(settings.enabled);
        section.language = Some(LanguageSwitch {
            id: language.id.clone(),
            name: language.name.clone(),
            on,
        });
    }
    if let PredictionView::Ready { result, .. } = ide.prediction() {
        section.explanation = Some(explanation(result));
        section.parts = Some(prediction_parts(result));
        section.insight = ide.prediction_insight().map(|i| insight_parts(ide, i));
        // A hazard a value makes real here is the forecast worth seeing
        // first; it stays labelled as the analyser's, not a certainty.
        if let Some(h) = ide
            .prediction_insight()
            .and_then(|i| i.hazards.iter().find(|h| h.because.is_some()))
            && let (Some(status), Some(b)) = (section.status.as_mut(), &h.because)
        {
            status.push_str(&format!(
                " Line {} may fail: {} ({}), and here {}.",
                h.line,
                h.kind.label(),
                h.rule,
                b.text()
            ));
        }
    }
    section
}

// ---- the console ------------------------------------------------------

/// How a console line looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineLook {
    Plain,
    /// What the person typed.
    Input,
    /// stderr, important, an evaluation error.
    Warning,
}

/// The focused session's console as text the editor view draws: the
/// newest [`MAX_CONSOLE_LINES`] lines, at most [`MAX_CONSOLE_BYTES`].
#[derive(Debug, Clone, Default)]
pub struct ConsoleText {
    /// Session, lines dropped and lines kept when read: unchanged, the
    /// text is not built again.
    key: Option<(u64, u64, usize)>,
    text: String,
    starts: Vec<usize>,
    looks: Vec<LineLook>,
    /// Bumped on every change: the editor view's revision.
    pub version: u64,
}

impl ConsoleText {
    pub fn sync(&mut self, ide: &Ide) {
        let Some(((id, _), session)) = ide.debug_label().zip(ide.debug_session()) else {
            if self.key.is_some() {
                *self = ConsoleText {
                    version: self.version + 1,
                    ..ConsoleText::default()
                };
            }
            return;
        };
        let count = session.console().count();
        let key = Some((id, session.console_dropped(), count));
        if key == self.key {
            return;
        }
        self.key = key;
        self.text.clear();
        self.starts.clear();
        self.looks.clear();
        let mut lines: Vec<(&str, LineLook)> = Vec::new();
        for line in session.console() {
            let look = match line.category.as_str() {
                "input" => LineLook::Input,
                "stderr" | "important" | "error" => LineLook::Warning,
                _ => LineLook::Plain,
            };
            for text in line.text.trim_end_matches('\n').split('\n') {
                lines.push((text, look));
            }
        }
        let mut bytes = 0;
        let keep = lines
            .iter()
            .rev()
            .take(MAX_CONSOLE_LINES)
            .take_while(|(t, _)| {
                bytes += t.len() + 1;
                bytes <= MAX_CONSOLE_BYTES
            })
            .count();
        for (text, look) in &lines[lines.len() - keep..] {
            self.starts.push(self.text.len());
            if *look == LineLook::Input {
                self.text.push_str("> ");
            }
            self.text.push_str(text.trim_end_matches('\r'));
            self.text.push('\n');
            self.looks.push(*look);
        }
        self.version += 1;
    }

    pub fn lines(&self) -> usize {
        self.starts.len().max(1)
    }

    pub fn line(&self, i: usize) -> &str {
        let Some(&start) = self.starts.get(i) else {
            return "";
        };
        let end = self.starts.get(i + 1).map_or(self.text.len(), |&e| e);
        self.text[start..end].trim_end_matches('\n')
    }

    pub fn look(&self, i: usize) -> LineLook {
        self.looks.get(i).copied().unwrap_or(LineLook::Plain)
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }
}

/// The console as a document: read-only lines, input muted, warnings in
/// the warning colour.
#[derive(Debug)]
pub struct ConsoleSource<'a> {
    pub console: &'a ConsoleText,
    pub muted: Rgba,
    pub warning: Rgba,
}

impl Source for ConsoleSource<'_> {
    fn revision(&self) -> u64 {
        self.console.version
    }

    fn len_lines(&self) -> usize {
        self.console.lines()
    }

    fn line_len(&self, line: usize) -> usize {
        self.console.line(line).len()
    }

    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let text = self.console.line(line);
        let mut b = byte.min(text.len());
        while !text.is_char_boundary(b) {
            b -= 1;
        }
        b
    }

    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        out.push_str(&self.console.line(line)[range]);
    }

    fn decorate(&self, line: usize, range: Range<usize>, out: &mut LineDeco) {
        match self.console.look(line) {
            LineLook::Plain => {}
            LineLook::Input => out.spans.push((range, self.muted)),
            LineLook::Warning => out.spans.push((range, self.warning)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::languages::predict::PredictItem;

    #[test]
    fn notes_say_predicted_and_never_observed() {
        let result = PredictResult {
            items: vec![
                PredictItem {
                    line: 2,
                    range: 0..1,
                    kind: PredictKind::Assigned {
                        name: "y".into(),
                        value: "20".into(),
                    },
                },
                PredictItem {
                    line: 3,
                    range: 0..1,
                    kind: PredictKind::Condition(false),
                },
                PredictItem {
                    line: 4,
                    range: 0..1,
                    kind: PredictKind::Unreachable { last_line: 5 },
                },
                PredictItem {
                    line: 6,
                    range: 0..1,
                    kind: PredictKind::Returns(Some("4".into())),
                },
                PredictItem {
                    line: 7,
                    range: 0..1,
                    kind: PredictKind::Failure("boom".into()),
                },
            ],
            path: vec![2, 3, 6],
            end: PredictEnd::Fails {
                line: 7,
                message: "boom".into(),
            },
            evidence: vec!["line = 2 (observed, Locals.line)".into()],
            assumptions: vec!["something".into()],
            truncated: false,
        };
        let n = notes(&result);
        assert_eq!(n[&2][0].text, "predicted: y = 20");
        assert_eq!(n[&3][0].text, "predicted: condition false");
        assert_eq!(n[&6][0].text, "predicted return: 4");
        assert_eq!(n[&7][0].kind, NoteKind::Failure);
        assert!(
            n.values()
                .flatten()
                .all(|n| n.text.starts_with("predicted"))
        );
        assert_eq!(unreachable(&result), [4..=5]);
        let text = explanation(&result);
        assert!(text.contains("observed, Locals.line") && text.contains("something"));
        let status = prediction_text(&PredictionView::Ready {
            path: "x".into(),
            result: std::sync::Arc::new(result.clone()),
        })
        .unwrap();
        assert_eq!(
            status,
            "Prediction: next line 3; predicted failure at line 7: boom."
        );

        // Observed, static and speculative never mix.
        let parts = prediction_parts(&result);
        assert_eq!(parts.observed, ["line = 2 (observed, Locals.line)"]);
        assert_eq!(
            parts.from_source,
            ["Runs lines 2, 3, 6", "Lines 4 to 5 will not run"]
        );
        assert!(parts.predicted.iter().all(|p| p.contains("predicted")));
        assert_eq!(
            parts.predicted.last().unwrap(),
            "Ends: predicted failure at line 7: boom"
        );
        assert_eq!(parts.assumptions, ["something"]);
    }

    #[test]
    fn prediction_says_off_waiting_and_why_not() {
        assert_eq!(prediction_text(&PredictionView::Hidden), None);
        assert_eq!(
            prediction_text(&PredictionView::Off).unwrap(),
            "Prediction is off."
        );
        assert_eq!(
            prediction_text(&PredictionView::Waiting).unwrap(),
            "Predicting…"
        );
        assert_eq!(
            prediction_text(&PredictionView::Unavailable("no locals".into())).unwrap(),
            "No prediction: no locals"
        );
    }

    #[test]
    fn describes_the_session_and_watches_in_words() {
        assert_eq!(
            session_text(&SessionState::Stopped, Some("breakpoint"), None),
            "Paused (breakpoint)"
        );
        assert_eq!(session_text(&SessionState::Stopped, None, None), "Paused");
        assert_eq!(
            session_text(&SessionState::Ended, None, Some(101)),
            "Ended (exit code 101)"
        );
        assert_eq!(session_text(&SessionState::Ended, None, None), "Ended");
        assert_eq!(
            session_text(&SessionState::Failed("no adapter".into()), None, None),
            "Failed: no adapter"
        );
        assert_eq!(
            session_text(&SessionState::Configuring, None, None),
            "Starting…"
        );
        assert_eq!(
            session_text(&SessionState::Terminating, None, None),
            "Stopping…"
        );
        assert_eq!(session_text(&SessionState::Running, None, None), "Running");
        let value = |t: Option<&str>| WatchResult::Value {
            value: "9".into(),
            type_name: t.map(str::to_owned),
            reference: 0,
        };
        assert_eq!(watch_text(&value(Some("int"))), "9 (int)");
        assert_eq!(watch_text(&value(None)), "9");
        assert_eq!(watch_text(&WatchResult::Error("bad".into())), "error: bad");
        assert_eq!(watch_text(&WatchResult::NotEvaluated), "not evaluated");
        assert_eq!(watch_text(&WatchResult::Pending), "…");
    }

    #[test]
    fn expressions_are_trimmed_and_bounded() {
        assert_eq!(bounded_expression("  x + 1 ").unwrap(), "x + 1");
        assert!(bounded_expression("   ").is_err());
        assert!(bounded_expression(&"x".repeat(MAX_EXPRESSION + 1)).is_err());
    }

    #[test]
    fn memory_rows_show_address_bytes_and_text() {
        let bytes: Vec<u8> = (0x41..0x41 + 20).collect();
        let rows = hex_rows("0x10", &bytes);
        assert_eq!(rows.len(), 2);
        assert!(
            rows[0].starts_with("0x0000000000000010  41 42 43"),
            "{rows:?}"
        );
        assert!(rows[0].ends_with(" ABCDEFGHIJKLMNOP"), "{rows:?}");
        assert!(rows[1].starts_with("0x0000000000000020  51 52 53 54    "));
        assert!(rows[1].ends_with(" QRST"));
        // An address that is not a number: offsets instead.
        let rows = hex_rows("main+4", &[0, 0x7f]);
        assert!(rows[0].starts_with("+0x0000  00 7f "), "{rows:?}");
        assert!(rows[0].ends_with(" .."));
    }

    fn rows(kinds: &[(usize, VarKind)]) -> Vec<VarRow> {
        kinds
            .iter()
            .map(|(level, kind)| VarRow {
                level: *level,
                text: String::new(),
                kind: kind.clone(),
                variable: None,
                memory: None,
            })
            .collect()
    }

    #[test]
    fn variables_open_close_and_move_with_keys() {
        let node = |reference, expanded| VarKind::Node {
            reference,
            expanded,
            lazy: false,
        };
        let r = rows(&[(0, node(1, true)), (1, VarKind::Leaf), (1, node(2, false))]);
        let mut d = Debugger::default();
        assert_eq!(
            d.variables_key(&r, TreeKey::Left),
            Some(Intent::Collapse(1))
        );
        assert_eq!(d.variables_key(&r, TreeKey::Down), None);
        assert_eq!(d.variables_key(&r, TreeKey::Down), None);
        assert_eq!(d.selected_row, 2);
        assert_eq!(d.variables_key(&r, TreeKey::Down), None);
        assert_eq!(d.selected_row, 2, "stays on the last row");
        assert_eq!(d.variables_key(&r, TreeKey::Right), Some(Intent::Expand(2)));
        assert_eq!(
            d.variables_key(&r, TreeKey::Toggle),
            Some(Intent::Expand(2))
        );
        // Left on a closed child goes to its parent.
        assert_eq!(d.variables_key(&r, TreeKey::Left), None);
        assert_eq!(d.selected_row, 0);
        assert_eq!(d.variables_key(&[], TreeKey::Down), None);
    }

    #[test]
    fn the_console_keeps_the_newest_lines_and_marks_input_and_errors() {
        let mut c = ConsoleText::default();
        assert_eq!(c.lines(), 1);
        assert_eq!(c.line(0), "");
        c.starts = vec![0];
        c.text = "> x\n".into();
        c.looks = vec![LineLook::Input];
        assert_eq!(c.line(0), "> x");
        assert_eq!(c.look(0), LineLook::Input);
        assert_eq!(c.look(9), LineLook::Plain);
    }
}
