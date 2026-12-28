//! Agent launches and agent breakpoints (AG-007, ADR 0077 decisions 3 and
//! 4, specification section 6). Part of the agent session subsystem.
//!
//! - **Launch.** An agent starts only a run configuration its charter
//!   names, at the effective fingerprint the person approved, through the
//!   person's own run path, held by the agent session. It names nothing
//!   else: no program, argument, environment, folder, port or process.
//!   One live agent-owned debug session exists at a time across every
//!   agent session, children included (D4).
//! - **Breakpoints.** The session's own temporary layer: never saved,
//!   unconditional source and function breakpoints with at most a plain
//!   hit count (amendment 1), sent only to the session's debug sessions
//!   beside the person's unconditional breakpoints. The person's
//!   conditional breakpoints, expression hit counts and logpoints are
//!   withheld unless the charter includes them. A breakpoint the person
//!   removed cannot come back in that session (D5).
//!
//! The access policy allows these classes on Linux and Windows (owner
//! decision 2026-12-22) and in test builds, never in macOS product builds
//! ([`crate::access::agent_class_allowed_in`]); the adapter, its version
//! and each protocol request must also be verified
//! ([`crate::agent_observe::verified_adapter`]).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ide_contracts::CallContext;
use ide_contracts::wire::{AgentSessionId, ContractError, OperationClass};
use ide_debug::{FunctionBreakpoint, InitialBreakpoints, SourceBreakpoint};
use serde::Serialize;

use crate::Ide;
use crate::access::{AccessClass, Privilege, Request, agent_refusal_error};
use crate::agent_sessions::{Acquire, AgentRefusal, OwnedResource};
use crate::build_records::ProgramCheck;
use crate::trust::Permission;
use ide_process::Holder;

/// The largest hit count an agent breakpoint may carry.
pub const MAX_AGENT_HIT_COUNT: u32 = 1_000_000;
/// Locations the person removed that a session remembers (oldest first
/// out; a forgotten one could be set again, never more than the budget).
pub const MAX_REMOVED_LOCATIONS: usize = 256;

/// Where an agent breakpoint is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub enum BreakpointAt {
    /// A source line (1-based) of a file inside the charter's folders.
    Source { path: PathBuf, line: u32 },
    /// A function, by the name the adapter takes.
    Function { name: String },
}

impl BreakpointAt {
    fn path(&self) -> Option<&Path> {
        match self {
            BreakpointAt::Source { path, .. } => Some(path),
            BreakpointAt::Function { .. } => None,
        }
    }
}

impl std::fmt::Display for BreakpointAt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BreakpointAt::Source { path, line } => write!(f, "{}:{line}", path.display()),
            BreakpointAt::Function { name } => write!(f, "function {name}"),
        }
    }
}

/// What an agent asks for. Everything but the place and a plain hit count
/// is refused: conditions, expression hit conditions and logpoints run
/// code in the debuggee (amendment 1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentBreakpointRequest {
    pub at: Option<BreakpointAt>,
    pub condition: Option<String>,
    pub hit_condition: Option<String>,
    pub log_message: Option<String>,
}

/// One agent breakpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentBreakpoint {
    pub id: u64,
    pub at: BreakpointAt,
    /// Stop from this hit on.
    pub hit_count: Option<u32>,
    /// The person can disable it; the agent cannot enable it again.
    pub enabled: bool,
}

/// A session's breakpoint layer.
#[derive(Debug, Clone, Default)]
pub(crate) struct BreakpointLayer {
    next: u64,
    set: Vec<AgentBreakpoint>,
    /// Places the person removed, normalised.
    removed: Vec<BreakpointAt>,
}

/// Agent breakpoints a takeover left in the debug sessions it handed to
/// the person, labelled with the agent session they came from.
#[derive(Debug, Clone)]
pub(crate) struct KeptBreakpoints {
    pub(crate) from: AgentSessionId,
    /// The handed debug sessions still live.
    pub(crate) sessions: Vec<u64>,
    pub(crate) set: Vec<AgentBreakpoint>,
}

/// Kept sets remembered at once (oldest dropped first; one live agent
/// debug session at a time makes more than one rare).
pub const MAX_KEPT_SETS: usize = 8;

/// Why a debug session stopped, as an agent is told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum StopCause {
    /// At one of the session's own breakpoints.
    AgentBreakpoint(u64),
    /// At a breakpoint of the person's (`user_breakpoint`).
    UserBreakpoint,
    /// Anything else (a step, a pause, an exception, the program).
    Other,
}

/// A plain positive hit count, or the reason it is not one.
fn plain_hit_count(text: &str) -> Result<u32, String> {
    let t = text.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return Err("a hit count is a plain positive number; expressions are refused".into());
    }
    match t.parse::<u32>() {
        Ok(n) if (1..=MAX_AGENT_HIT_COUNT).contains(&n) => Ok(n),
        _ => Err(format!(
            "a hit count is between 1 and {MAX_AGENT_HIT_COUNT}"
        )),
    }
}

/// The form a place is compared in: a source path resolved through links
/// (as written when it does not exist), a function name trimmed.
fn normalised(at: &BreakpointAt) -> BreakpointAt {
    match at {
        BreakpointAt::Source { path, line } => BreakpointAt::Source {
            path: crate::workspace::canonicalize(path).unwrap_or_else(|_| path.clone()),
            line: *line,
        },
        BreakpointAt::Function { name } => BreakpointAt::Function {
            name: name.trim().to_owned(),
        },
    }
}

/// Add the enabled breakpoints of `set` to `held`.
fn add_layer<'a>(held: &mut InitialBreakpoints, set: impl Iterator<Item = &'a AgentBreakpoint>) {
    for b in set.filter(|b| b.enabled) {
        let hit_condition = b.hit_count.map(|n| n.to_string());
        match &b.at {
            BreakpointAt::Source { path, line } => {
                let mut spec = SourceBreakpoint::at(*line);
                spec.options.hit_condition = hit_condition;
                held.sources.entry(path.clone()).or_default().push(spec);
            }
            BreakpointAt::Function { name } => held.functions.push(FunctionBreakpoint {
                name: name.clone(),
                condition: None,
                hit_condition,
            }),
        }
    }
}

/// What an agent's debug session runs, as the agent is told.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct LaunchedProgram {
    #[serde(flatten)]
    check: ProgramCheck,
    /// Applied proposals the program was built with; none unless it is up
    /// to date.
    includes: Vec<u64>,
    /// Applied proposals with files that the build tool did not name.
    not_named: Vec<crate::agent_builds::ChangeNotNamed>,
    evidence: Option<ide_contracts::wire::EvidenceId>,
}

fn refused(why: impl Into<String>) -> ContractError {
    agent_refusal_error(&AgentRefusal::Denied(why.into()))
}

impl Ide {
    /// The agent session a call in an agent session names, from the host's
    /// binding (never from request data).
    fn bound_session(cx: &CallContext) -> Result<AgentSessionId, ContractError> {
        cx.agent_session()
            .map(|b| b.session)
            .ok_or_else(|| refused("this is made only in an agent session"))
    }

    /// The breakpoints a debug session `holder` answers for is sent: the
    /// person's own for the person; for an agent session, the person's
    /// unconditional ones (all of them when its charter includes the
    /// others) and the session's enabled layer. A closed or unknown agent
    /// session gets the person's unconditional ones only.
    pub(crate) fn held_breakpoints(&self, holder: Holder) -> InitialBreakpoints {
        let mut sources = self.breakpoints.sources();
        let mut functions = self.breakpoints.functions.clone();
        let Holder::AgentSession(n) = holder else {
            return InitialBreakpoints {
                sources,
                functions,
                exception_filters: None,
            };
        };
        let id = AgentSessionId(n);
        let agents = self.agent_sessions.as_ref();
        let include = agents
            .and_then(|a| a.charter_of(id))
            .is_some_and(|c| c.includes_conditional_breakpoints());
        if !include {
            for specs in sources.values_mut() {
                specs.retain(|s| s.options.is_plain());
            }
            sources.retain(|_, specs| !specs.is_empty());
            functions.retain(|f| f.condition.is_none() && f.hit_condition.is_none());
        }
        let mut held = InitialBreakpoints {
            sources,
            functions,
            exception_filters: None,
        };
        if let Some(layer) = agents.and_then(|a| a.layer(id)) {
            add_layer(&mut held, layer.set.iter());
        }
        held
    }

    /// The person's breakpoints an agent session's debug sessions do not
    /// get (conditional, expression hit counts, logpoints), so the agent
    /// can be told which. Empty when the charter includes them.
    pub fn agent_withheld_breakpoints(&self, id: AgentSessionId) -> Vec<BreakpointAt> {
        let include = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.charter_of(id))
            .is_none_or(|c| c.includes_conditional_breakpoints());
        if include {
            return Vec::new();
        }
        let mut out: Vec<BreakpointAt> = self
            .breakpoints
            .entries
            .iter()
            .filter(|(_, e)| e.enabled && !e.options.is_plain())
            .map(|((path, line), _)| BreakpointAt::Source {
                path: path.clone(),
                line: *line,
            })
            .collect();
        out.extend(
            self.breakpoints
                .functions
                .iter()
                .filter(|f| f.condition.is_some() || f.hit_condition.is_some())
                .map(|f| BreakpointAt::Function {
                    name: f.name.clone(),
                }),
        );
        out
    }

    /// The agent session's breakpoints, for the person's views.
    pub fn agent_breakpoints(&self, id: AgentSessionId) -> Vec<AgentBreakpoint> {
        self.agent_sessions
            .as_ref()
            .and_then(|a| a.layer(id))
            .map(|l| l.set.clone())
            .unwrap_or_default()
    }

    // ---- launch ---------------------------------------------------------

    /// `debug.launch`: debug the run configuration `configuration`, which
    /// the charter names, as the person would, held by the call's agent
    /// session. Returns the new debug session. Refused unless the
    /// configuration is unchanged since the person approved it, the
    /// folders are trusted, and every component is a chartered program
    /// launched under a debugger (no attach, no steps before it, no build
    /// step, no task: tasks stay out of agent sessions).
    pub fn agent_debug_launch(
        &mut self,
        cx: &CallContext,
        configuration: &str,
    ) -> Result<u64, ContractError> {
        self.agent_debug_launch_checked(cx, configuration)
            .map(|(id, _)| id)
    }

    /// [`Ide::agent_debug_launch`], with what is known about the program:
    /// whether it is what its sources say (ADR 0118). One an agent built
    /// and something else wrote since is not started.
    pub(crate) fn agent_debug_launch_checked(
        &mut self,
        cx: &CallContext,
        configuration: &str,
    ) -> Result<(u64, Option<LaunchedProgram>), ContractError> {
        let session = Self::bound_session(cx)?;
        let folder = self
            .run_configuration(configuration)
            .map(|e| e.config.clone())
            .and_then(|c| self.configuration_folder(&c).ok());
        let mut request = Request::new(AccessClass::Privileged(Privilege::DebuggerControl))
            .agent_operation(OperationClass::DebugLaunch)
            .needs(Permission::WorkspaceExecution);
        if let Some(folder) = folder.as_deref() {
            request = request.at(folder);
        }
        self.agent_call(cx, request, "debug.launch")?;
        let Some(_) = folder else {
            return Err(refused(format!(
                "there is no runnable configuration `{configuration}`"
            )));
        };
        self.agent_configuration_current(session, configuration)
            .map_err(|r| agent_refusal_error(&r))?;
        let chartered: Vec<String> = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.charter_of(session))
            .map(|c| c.configurations().iter().map(|c| c.id.clone()).collect())
            .unwrap_or_default();
        let components = self
            .plan_components(configuration, crate::run_sessions::RunMode::Debug)
            .map_err(refused)?;
        let mut debuggers = 0;
        for c in &components {
            let id = &c.config.id;
            if c.config.id != configuration && !chartered.contains(id) {
                return Err(refused(format!(
                    "the component `{id}` is not in the charter"
                )));
            }
            if c.config.id != configuration {
                self.agent_configuration_current(session, id)
                    .map_err(|r| agent_refusal_error(&r))?;
            }
            if !c.debugger {
                return Err(refused(format!(
                    "the component `{id}` runs a task; tasks stay out of agent sessions"
                )));
            }
            if !c.config.before.is_empty() {
                return Err(refused(format!(
                    "the component `{id}` runs steps before it; tasks stay out of agent sessions"
                )));
            }
            if c.config.kind == crate::runconfig::RunKind::Attach {
                return Err(refused(format!(
                    "the component `{id}` attaches to a process; agents never attach"
                )));
            }
            if c.config.kind == crate::runconfig::RunKind::Page {
                return Err(refused(format!(
                    "the component `{id}` opens a page in a browser, which only the person may do"
                )));
            }
            // P4-026 module launches have no ADR 0077 class yet: person
            // only until the owner approves one.
            if c.config.module.is_some() {
                return Err(refused(format!(
                    "the component `{id}` starts a module by name, which agents may not do yet"
                )));
            }
            if c.config.program.is_none() {
                return Err(refused(format!(
                    "the component `{id}` builds before debugging; name the program it builds"
                )));
            }
            debuggers += 1;
        }
        if debuggers > crate::agent_sessions::MAX_AGENT_DEBUG_SESSIONS as usize {
            return Err(agent_refusal_error(&AgentRefusal::Aggregate(
                crate::agent_sessions::BudgetKind::DebugSessions,
            )));
        }
        let checked = self
            .agent_program_ready(session, configuration)
            .map_err(refused)?;
        self.agent_acquire(session, Acquire::DebugSession)?;
        if let Err(e) = self.agent_acquire(session, Acquire::Launch) {
            self.agent_release(session, Acquire::DebugSession);
            return Err(e);
        }
        let holder = Holder::AgentSession(session.0);
        let started = self.start_run_configuration_held(
            configuration,
            crate::run_sessions::RunMode::Debug,
            holder,
        );
        let debug = started.as_ref().ok().and_then(|run| {
            self.run_session(run)?
                .components
                .iter()
                .find_map(|c| c.debug)
        });
        let Some(debug) = debug else {
            self.agent_release(session, Acquire::DebugSession);
            let why = started.err().unwrap_or_else(|| {
                self.run_sessions()
                    .iter()
                    .rev()
                    .find(|s| s.holder == holder)
                    .and_then(|s| {
                        s.components.iter().find_map(|c| match &c.state {
                            crate::run_sessions::ComponentState::Failed(why) => Some(why.clone()),
                            _ => None,
                        })
                    })
                    .unwrap_or_else(|| "the debug session did not start".into())
            });
            return Err(refused(why));
        };
        let owned = self
            .with_agent_sessions(|a, _| a.own(session, OwnedResource::DebugSession(debug)))
            .unwrap_or(Err(AgentRefusal::NoSession));
        if let Err(refusal) = owned {
            // Not in the ledger means nothing would clean it up in time:
            // stop it now and free the agent debug slot (AG-011 review F8).
            self.debug_stop_session(debug);
            return Err(agent_refusal_error(&refusal));
        }
        self.agent_debugs(session, configuration, debug);
        let program = checked.map(|check| self.agent_launched_program(session, debug, check));
        Ok((debug, program))
    }

    /// Record what debug session `debug` runs, so that what is seen in it
    /// can be cited for a change only if the program has that change.
    fn agent_launched_program(
        &mut self,
        session: AgentSessionId,
        debug: u64,
        check: ProgramCheck,
    ) -> LaunchedProgram {
        let includes = self.agent_included(session, &check);
        let mut summary = format!(
            "debug session {debug} runs a program that is {}: {}",
            check.state.label(),
            check.reason
        );
        if !includes.is_empty() {
            let ids: Vec<String> = includes.iter().map(u64::to_string).collect();
            summary.push_str(&format!("; built with applied proposal {}", ids.join(", ")));
        }
        let not_named = self.agent_not_named(session, &check);
        summary.push_str(&crate::agent_builds::not_named_text(&not_named));
        let mut program = LaunchedProgram {
            check,
            includes,
            not_named,
            evidence: None,
        };
        let value = serde_json::to_value(&program).unwrap_or(serde_json::Value::Null);
        program.evidence = self.record_observation(
            session,
            "build",
            &format!("program of debug session {debug}"),
            debug,
            &summary,
            &value,
        );
        program
    }

    fn agent_acquire(&mut self, id: AgentSessionId, what: Acquire) -> Result<(), ContractError> {
        self.with_agent_sessions(|a, _| a.acquire(id, what))
            .unwrap_or(Err(AgentRefusal::NoSession))
            .map_err(|r| agent_refusal_error(&r))
    }

    fn agent_release(&mut self, id: AgentSessionId, what: Acquire) {
        self.with_agent_sessions(|a, _| a.release(id, what));
    }

    /// A debug session `holder` answers for asks for a child: for an agent
    /// session, it counts against the one live agent-owned debug session
    /// (D4) and is refused when that is taken.
    pub(crate) fn agent_child_session(&mut self, holder: Holder) -> Result<(), String> {
        let Holder::AgentSession(n) = holder else {
            return Ok(());
        };
        self.agent_acquire(AgentSessionId(n), Acquire::DebugSession)
            .map_err(|e| crate::access::reason(&e))
    }

    /// The child [`Ide::agent_child_session`] admitted did not start.
    pub(crate) fn agent_child_failed(&mut self, holder: Holder) {
        if let Holder::AgentSession(n) = holder {
            self.agent_release(AgentSessionId(n), Acquire::DebugSession);
        }
    }

    /// The child started: the agent session owns it (cleanup stops it).
    pub(crate) fn agent_child_started(&mut self, holder: Holder, child: u64) {
        if let Holder::AgentSession(n) = holder {
            let id = AgentSessionId(n);
            self.with_agent_sessions(|a, _| a.own(id, OwnedResource::DebugSession(child)));
        }
    }

    // ---- breakpoints ----------------------------------------------------

    /// `debug.breakpoints`: set one of the session's own breakpoints.
    /// Refused with a condition, an expression hit count or a log message;
    /// on a line or function where the person has a breakpoint; where the
    /// person removed one of the session's before; over the budget.
    pub fn agent_set_breakpoint(
        &mut self,
        cx: &CallContext,
        asked: AgentBreakpointRequest,
    ) -> Result<u64, ContractError> {
        let session = Self::bound_session(cx)?;
        let at = asked
            .at
            .clone()
            .ok_or_else(|| refused("name a line or a function"))?;
        let mut request = Request::new(AccessClass::Privileged(Privilege::DebuggerControl))
            .agent_operation(OperationClass::DebugBreakpoints);
        if let Some(path) = at.path() {
            request = request.at(path);
        }
        self.agent_call(cx, request, "debug.setBreakpoint")?;
        if asked
            .condition
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty())
        {
            return Err(refused("agent breakpoints take no condition"));
        }
        if asked
            .log_message
            .as_deref()
            .is_some_and(|m| !m.trim().is_empty())
        {
            return Err(refused("agent breakpoints are never logpoints"));
        }
        let hit_count = match asked.hit_condition.as_deref() {
            Some(text) if !text.trim().is_empty() => Some(plain_hit_count(text).map_err(refused)?),
            _ => None,
        };
        let at = match at {
            BreakpointAt::Source { path, line } => {
                if line == 0 {
                    return Err(refused("lines start at 1"));
                }
                if self.owner_root(&path).is_none() {
                    return Err(refused("the file is outside every open folder"));
                }
                BreakpointAt::Source { path, line }
            }
            BreakpointAt::Function { name } => {
                let name = name.trim().to_owned();
                agent_function_name(&name).map_err(refused)?;
                FunctionBreakpoint {
                    name: name.clone(),
                    condition: None,
                    hit_condition: None,
                }
                .check()
                .map_err(refused)?;
                BreakpointAt::Function { name }
            }
        };
        let key = normalised(&at);
        let person_has = match &at {
            BreakpointAt::Source { path, line } => self
                .breakpoints
                .lines
                .get(path)
                .is_some_and(|lines| lines.contains(line)),
            BreakpointAt::Function { name } => self
                .breakpoints
                .functions
                .iter()
                .any(|f| f.name.trim() == name),
        };
        if person_has {
            return Err(refused(format!(
                "the person has a breakpoint at {at}; theirs stays as it is"
            )));
        }
        {
            let layer = self
                .agent_sessions
                .as_ref()
                .and_then(|a| a.layer(session))
                .ok_or_else(|| agent_refusal_error(&AgentRefusal::NoSession))?;
            if layer.removed.contains(&key) {
                return Err(refused(format!(
                    "the person removed the breakpoint at {at}; it cannot be set again in this session"
                )));
            }
            if layer.set.iter().any(|b| normalised(&b.at) == key) {
                return Err(refused(format!(
                    "the session already has a breakpoint at {at}"
                )));
            }
        }
        self.agent_acquire(session, Acquire::Breakpoint)?;
        let id = self
            .with_agent_sessions(|a, _| {
                let layer = a.layer_mut(session)?;
                layer.next += 1;
                let id = layer.next;
                layer.set.push(AgentBreakpoint {
                    id,
                    at: at.clone(),
                    hit_count,
                    enabled: true,
                });
                Some(id)
            })
            .flatten()
            .ok_or_else(|| agent_refusal_error(&AgentRefusal::NoSession))?;
        let owned = self
            .with_agent_sessions(|a, _| a.own(session, OwnedResource::Breakpoint(id)))
            .unwrap_or(Err(AgentRefusal::NoSession));
        if let Err(refusal) = owned {
            // Unowned would outlive cleanup: take it back before it is sent
            // (AG-011 review F8).
            self.with_agent_sessions(|a, _| {
                if let Some(layer) = a.layer_mut(session) {
                    layer.set.retain(|b| b.id != id);
                }
            });
            return Err(agent_refusal_error(&refusal));
        }
        self.resend_agent_breakpoints(session, at.path().map(Path::to_path_buf));
        Ok(id)
    }

    /// `debug.breakpoints`: remove one of the session's own breakpoints
    /// (it may be set again later: only the person's removals stick).
    pub fn agent_remove_breakpoint(
        &mut self,
        cx: &CallContext,
        id: u64,
    ) -> Result<(), ContractError> {
        let session = Self::bound_session(cx)?;
        let target = OwnedResource::Breakpoint(id);
        let request = Request::new(AccessClass::Privileged(Privilege::DebuggerControl))
            .agent_operation(OperationClass::DebugBreakpoints)
            .acting_on(&target);
        self.agent_call(cx, request, "debug.removeBreakpoint")?;
        let removed = self.take_agent_breakpoint(session, id, false);
        match removed {
            Some(at) => {
                self.resend_agent_breakpoints(session, at.path().map(Path::to_path_buf));
                Ok(())
            }
            None => Err(refused("no such breakpoint")),
        }
    }

    /// The person removes one of an agent session's breakpoints. The
    /// session cannot set one at the same place again (D5).
    pub fn remove_agent_breakpoint(&mut self, session: AgentSessionId, id: u64) -> bool {
        match self.take_agent_breakpoint(session, id, true) {
            Some(at) => {
                self.resend_agent_breakpoints(session, at.path().map(Path::to_path_buf));
                true
            }
            None => false,
        }
    }

    /// The person disables or enables one of an agent session's
    /// breakpoints. The agent has no way to enable it.
    pub fn set_agent_breakpoint_enabled(
        &mut self,
        session: AgentSessionId,
        id: u64,
        enabled: bool,
    ) -> bool {
        let at = self
            .with_agent_sessions(|a, _| {
                let b = a.layer_mut(session)?.set.iter_mut().find(|b| b.id == id)?;
                b.enabled = enabled;
                Some(b.at.clone())
            })
            .flatten();
        match at {
            Some(at) => {
                self.resend_agent_breakpoints(session, at.path().map(Path::to_path_buf));
                true
            }
            None => false,
        }
    }

    /// Take breakpoint `id` out of the layer (released and disowned);
    /// `remember` keeps its place, and where an adapter moved it, the
    /// place it moved to, from being set again.
    fn take_agent_breakpoint(
        &mut self,
        session: AgentSessionId,
        id: u64,
        remember: bool,
    ) -> Option<BreakpointAt> {
        let moved = if remember {
            self.agent_breakpoint_moved_to(session, id)
        } else {
            None
        };
        let at = self
            .with_agent_sessions(|a, _| {
                let layer = a.layer_mut(session)?;
                let pos = layer.set.iter().position(|b| b.id == id)?;
                let b = layer.set.remove(pos);
                if remember {
                    for place in std::iter::once(normalised(&b.at)).chain(moved) {
                        if !layer.removed.contains(&place) {
                            if layer.removed.len() >= MAX_REMOVED_LOCATIONS {
                                layer.removed.remove(0);
                            }
                            layer.removed.push(place);
                        }
                    }
                }
                a.release(session, Acquire::Breakpoint);
                a.disown(session, &OwnedResource::Breakpoint(id));
                Some(b.at)
            })
            .flatten()?;
        Some(at)
    }

    /// Where an adapter put agent breakpoint `id`, when not on the line
    /// asked for (normalised).
    fn agent_breakpoint_moved_to(&self, session: AgentSessionId, id: u64) -> Option<BreakpointAt> {
        let b = self
            .agent_sessions
            .as_ref()?
            .layer(session)?
            .set
            .iter()
            .find(|b| b.id == id)?
            .clone();
        let BreakpointAt::Source { path, line } = &b.at else {
            return None;
        };
        self.debug_breakpoint_moved(Holder::AgentSession(session.0), path, *line)
            .map(|actual| {
                normalised(&BreakpointAt::Source {
                    path: path.clone(),
                    line: actual,
                })
            })
    }

    /// Send the breakpoints of `path` (or the function breakpoints) again
    /// to the debug sessions agent session `session` holds; the person's
    /// sessions are never sent the layer.
    fn resend_agent_breakpoints(&mut self, session: AgentSessionId, path: Option<PathBuf>) {
        let _ = self.send_breakpoints(path.as_deref(), Some(Holder::AgentSession(session.0)));
        self.mark(crate::invalidations::Invalidation::AgentSessions);
    }

    /// Why agent session `session`'s debug sessions stopped at `path`
    /// line `line`, as the agent is told: its own breakpoint, a person's
    /// (`user_breakpoint`), or something else.
    pub fn agent_stop_cause(&self, session: AgentSessionId, path: &Path, line: u32) -> StopCause {
        let here = normalised(&BreakpointAt::Source {
            path: path.to_path_buf(),
            line,
        });
        if let Some(layer) = self.agent_sessions.as_ref().and_then(|a| a.layer(session))
            && let Some(b) = layer
                .set
                .iter()
                .find(|b| b.enabled && normalised(&b.at) == here)
        {
            return StopCause::AgentBreakpoint(b.id);
        }
        if self
            .breakpoints
            .lines
            .get(path)
            .is_some_and(|lines| lines.contains(&line))
        {
            return StopCause::UserBreakpoint;
        }
        StopCause::Other
    }

    /// For the takeover: the layer's breakpoints stay, labelled as from
    /// session `session`, in the debug sessions `handed` to the person
    /// (until those end; never saved). Returns the report lines.
    pub(crate) fn agent_breakpoints_handed(
        &mut self,
        session: AgentSessionId,
        handed: &[u64],
    ) -> Vec<String> {
        let set = self.agent_breakpoints(session);
        if let Some(layer) = self
            .agent_sessions
            .as_mut()
            .and_then(|a| a.layer_mut(session))
        {
            layer.set.clear();
        }
        let live: Vec<u64> = handed
            .iter()
            .copied()
            .filter(|d| self.debug_session_live(*d))
            .collect();
        let kept = !live.is_empty() && !set.is_empty();
        let lines = set
            .iter()
            .map(|b| {
                if kept {
                    format!(
                        "breakpoint {} at {}: kept in the debug sessions handed to you, \
                         labelled from agent session {}; not saved unless you keep it",
                        b.id, b.at, session.0
                    )
                } else {
                    format!(
                        "breakpoint {} at {}: removed with the session (no debug session was handed over)",
                        b.id, b.at
                    )
                }
            })
            .collect();
        if kept && let Some(a) = self.agent_sessions.as_mut() {
            if a.kept.len() >= MAX_KEPT_SETS {
                a.kept.remove(0);
            }
            a.kept.push(KeptBreakpoints {
                from: session,
                sessions: live,
                set: set.into_iter().filter(|b| b.enabled).collect(),
            });
        }
        let _ = self.send_breakpoints(None, Some(Holder::Person));
        let paths: BTreeSet<PathBuf> = self
            .kept_agent_breakpoints()
            .into_iter()
            .filter_map(|(_, b)| b.at.path().map(Path::to_path_buf))
            .collect();
        for path in paths {
            let _ = self.send_breakpoints(Some(&path), Some(Holder::Person));
        }
        lines
    }

    /// Cleanup: the session's layer is emptied and its debug sessions
    /// still running are sent the breakpoints without it.
    pub(crate) fn agent_clear_breakpoint_layer(&mut self, session: AgentSessionId) {
        let paths: BTreeSet<PathBuf> = self
            .agent_sessions
            .as_mut()
            .and_then(|a| a.layer_mut(session))
            .map(|layer| {
                layer
                    .set
                    .drain(..)
                    .filter_map(|b| b.at.path().map(Path::to_path_buf))
                    .collect()
            })
            .unwrap_or_default();
        let holder = Some(Holder::AgentSession(session.0));
        let _ = self.send_breakpoints(None, holder);
        for path in paths {
            let _ = self.send_breakpoints(Some(&path), holder);
        }
    }

    /// Kept breakpoints whose debug sessions all ended are dropped.
    pub(crate) fn agent_prune_kept_breakpoints(&mut self) {
        let Some(agents) = self.agent_sessions.as_ref() else {
            return;
        };
        if agents.kept.is_empty() {
            return;
        }
        let live: Vec<Vec<u64>> = agents
            .kept
            .iter()
            .map(|k| {
                k.sessions
                    .iter()
                    .copied()
                    .filter(|d| self.debug_session_live(*d))
                    .collect()
            })
            .collect();
        if let Some(agents) = self.agent_sessions.as_mut() {
            for (k, live) in agents.kept.iter_mut().zip(live) {
                k.sessions = live;
            }
            let before = agents.kept.len();
            agents.kept.retain(|k| !k.sessions.is_empty());
            if agents.kept.len() != before {
                self.mark(crate::invalidations::Invalidation::AgentSessions);
            }
        }
    }

    /// Agent breakpoints kept in debug sessions the person took over, with
    /// the agent session each came from (the person's views label them).
    pub fn kept_agent_breakpoints(&self) -> Vec<(AgentSessionId, AgentBreakpoint)> {
        self.agent_sessions
            .as_ref()
            .map(|a| {
                a.kept
                    .iter()
                    .flat_map(|k| k.set.iter().map(|b| (k.from, b.clone())))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The person removes a kept agent breakpoint; `as_mine` makes it one
    /// of the person's own (saved, plain, with its hit count) instead.
    pub fn release_kept_agent_breakpoint(
        &mut self,
        from: AgentSessionId,
        id: u64,
        as_mine: bool,
    ) -> Result<(), String> {
        let taken = self
            .agent_sessions
            .as_mut()
            .and_then(|a| {
                let k = a.kept.iter_mut().find(|k| k.from == from)?;
                let pos = k.set.iter().position(|b| b.id == id)?;
                Some(k.set.remove(pos))
            })
            .ok_or_else(|| "no such kept breakpoint".to_owned())?;
        self.mark(crate::invalidations::Invalidation::AgentSessions);
        if as_mine {
            let hit_condition = taken.hit_count.map(|n| n.to_string());
            match &taken.at {
                BreakpointAt::Source { path, line } => {
                    // Setting the person's breakpoint resends the file.
                    let options = crate::debug::BreakpointOptions {
                        hit_condition,
                        ..Default::default()
                    };
                    return self.set_breakpoint(path, *line, options, true);
                }
                BreakpointAt::Function { name } => {
                    let mut functions = self.breakpoints.functions.clone();
                    if !functions.iter().any(|f| f.name.trim() == name) {
                        functions.push(FunctionBreakpoint {
                            name: name.clone(),
                            condition: None,
                            hit_condition,
                        });
                    }
                    return self.set_function_breakpoints(functions);
                }
            }
        }
        let _ = self.send_breakpoints(taken.at.path(), Some(Holder::Person));
        Ok(())
    }

    /// The agent session whose breakpoints debug session `session` keeps
    /// (a session handed to the person by a takeover).
    pub(crate) fn kept_from(&self, session: u64) -> Option<AgentSessionId> {
        self.agent_sessions
            .as_ref()?
            .kept
            .iter()
            .find(|k| k.sessions.contains(&session))
            .map(|k| k.from)
    }

    /// The breakpoints debug session `session`, held by `holder`, is
    /// sent: [`Ide::held_breakpoints`], plus for a session handed over by
    /// a takeover the agent breakpoints it keeps.
    pub(crate) fn session_breakpoints(&self, holder: Holder, session: u64) -> InitialBreakpoints {
        let mut held = self.held_breakpoints(holder);
        let Some(from) = self.kept_from(session) else {
            return held;
        };
        let Some(kept) = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.kept.iter().find(|k| k.from == from))
        else {
            return held;
        };
        add_layer(&mut held, kept.set.iter());
        held
    }
}

/// An agent's function breakpoint names a symbol and nothing else: some
/// debuggers read other forms as code (gdb's `*EXPR` linespec evaluates an
/// expression), so only identifier characters and the separators of
/// qualified and generic names pass (AG-011 review F4).
pub(crate) fn agent_function_name(name: &str) -> Result<(), &'static str> {
    const MAX: usize = 256;
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || matches!(c, '_' | '~' | ':'));
    let rest_ok = chars
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | ':' | '.' | '$' | '<' | '>' | ',' | '~'));
    if name.len() <= MAX && first_ok && rest_ok {
        Ok(())
    } else {
        Err(
            "an agent function breakpoint names a function: letters, digits, `_`, `::`, `.`, `$`, `~` and `<>,` only",
        )
    }
}

#[cfg(test)]
mod name_tests {
    use super::agent_function_name;

    #[test]
    fn agent_function_names_are_symbols_only() {
        for ok in [
            "main",
            "calc::divide",
            "Widget::~Widget",
            "Vec<i32>::push",
            "Program.Main",
            "_start",
            "größe",
        ] {
            assert!(agent_function_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "*0x401000",
            "*main+4",
            "foo()",
            "a b",
            "f && g",
            "x=1",
            "",
            "'f'",
            "f;g",
            "-f",
            "$(rm)",
        ] {
            assert!(agent_function_name(bad).is_err(), "{bad}");
        }
    }
}
