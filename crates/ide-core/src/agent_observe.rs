//! Agent execution control, inspection and read-only disassembly (AG-008,
//! ADR 0077 decisions 3 and 6, specification sections 6.4, 6.5 and 6.7).
//! Part of the agent session subsystem.
//!
//! - **Execution.** Continue, step and pause on a debug session the agent
//!   session holds, addressed by session, thread and stop generation.
//!   Each is an operation in flight until its effect is seen (a new stop,
//!   or the end); the result reaches the agent only at the generation it
//!   was sent under (amendment 5), as a [`StopReport`].
//! - **Inspection.** Bounded, paged reads of the session's threads,
//!   stack, scopes, variables, loaded sources, served sources and output.
//!   Only for adapters whose inspection is verified for their version
//!   ([`verified_adapter`], amendment 4); a variable whose value needs
//!   code (a lazy one) is returned unexpanded with
//!   `requires_function_evaluation`; registers are never read.
//! - **A person's session** (`debug.observe.user`, D7): reads only, of
//!   what the person's view already loaded, of a session the person
//!   granted to this agent session; never control, never a fetch that
//!   would change the person's view.
//!
//! Every value passes through the per-call and total output budgets.
//! Until AG-012 the access policy allows these classes only in test
//! builds.

use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_contracts::CallContext;
use ide_contracts::wire::{AgentSessionId, ContractError, OperationClass};
use serde::Serialize;
use serde_json::{Value, json};

use crate::Ide;
use crate::access::{AccessClass, Privilege, Request, agent_refusal_error};
use crate::agent_debug::StopCause;
use crate::agent_sessions::{Acquire, AgentRefusal, OwnedResource};
use crate::debug_requests::{DebugTarget, ViewEffects};
use ide_debug::{Resume, SessionState};
use ide_process::Holder;

// ---- verified adapter inspection policy (amendment 4) -----------------

/// The protocol reads an agent inspection can cause.
pub const INSPECTION_REQUESTS: &[&str] = &[
    "threads",
    "stackTrace",
    "scopes",
    "variables",
    "loadedSources",
    "source",
    "disassemble",
];

/// The adapter versions a policy entry covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Versions {
    /// Any version, the version unknown included. Test doubles only.
    Any,
    /// From `at_least` (inclusive) to `below` (exclusive), dotted numbers.
    Range {
        at_least: &'static str,
        below: &'static str,
    },
}

/// One verified adapter: the inspection requests a named test showed run
/// no getter and call no function in the program, for these versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdapterPolicy {
    /// The `adapterID` the provider sends.
    pub adapter_id: &'static str,
    pub versions: Versions,
    /// The operating systems (`std::env::consts::OS`) the test verified it
    /// on; empty means every one (the test adapter only).
    pub os: &'static [&'static str],
    pub requests: &'static [&'static str],
    /// The test that verified it.
    pub verified_by: &'static str,
}

/// Product builds: only real adapters a named test showed run no getter
/// (AG-011 ledger). Every other adapter, version and request is refused.
/// The version comes from the toolchain probe; an adapter it cannot date
/// (Xcode's lldb-dap, a bare `lldb-dap` on PATH) is refused.
const PRODUCT_POLICIES: &[AdapterPolicy] = &[
    AdapterPolicy {
        adapter_id: "lldb-dap",
        versions: Versions::Range {
            at_least: "18",
            below: "19",
        },
        os: &["linux"],
        requests: LLDB_DAP_REQUESTS,
        verified_by: "debug_real::lldb_dap_inspection_never_runs_a_getter_in_rust and _in_cpp (Linux, LLVM 18)",
    },
    AdapterPolicy {
        adapter_id: "lldb-dap",
        versions: Versions::Range {
            at_least: "22",
            below: "23",
        },
        os: &["windows"],
        requests: LLDB_DAP_REQUESTS,
        verified_by: "debug_real::lldb_dap_inspection_never_runs_a_getter_in_rust and _in_cpp (Windows, LLVM 22)",
    },
];

/// What the lldb-dap fixtures exercised: reads of threads, frames, scopes
/// and variables. `evaluate`, `source` and `modules` were not verified.
const LLDB_DAP_REQUESTS: &[&str] = &["threads", "stackTrace", "scopes", "variables"];

/// Test builds add the test adapter (never shipped; its `adapterID` is
/// not trusted outside them).
#[cfg(any(test, feature = "testing"))]
const TEST_POLICIES: &[AdapterPolicy] = &[
    AdapterPolicy {
        adapter_id: "fake",
        versions: Versions::Any,
        os: &[],
        requests: INSPECTION_REQUESTS,
        verified_by: "agent_observe::a_getter_is_never_evaluated_by_any_allowed_request",
    },
    AdapterPolicy {
        adapter_id: "fake-versioned",
        versions: Versions::Range {
            at_least: "1.2",
            below: "2",
        },
        os: &[],
        requests: &["threads", "stackTrace", "scopes", "variables"],
        verified_by: "agent_observe::unknown_adapters_versions_and_requests_are_refused",
    },
];

/// The policy table this build uses.
pub fn adapter_policies() -> impl Iterator<Item = &'static AdapterPolicy> {
    #[cfg(any(test, feature = "testing"))]
    let test = TEST_POLICIES.iter();
    #[cfg(not(any(test, feature = "testing")))]
    let test = [].iter();
    PRODUCT_POLICIES.iter().chain(test)
}

/// Dotted numeric components (`1.8.22` → `[1, 8, 22]`); anything that is
/// not one is no version.
fn numbers(version: &str) -> Option<Vec<u64>> {
    let core = version.trim().split(['-', '+', ' ']).next()?;
    core.split('.').map(|p| p.parse().ok()).collect()
}

fn compare(a: &[u64], b: &[u64]) -> std::cmp::Ordering {
    let n = a.len().max(b.len());
    let at = |v: &[u64], i: usize| v.get(i).copied().unwrap_or(0);
    (0..n)
        .map(|i| at(a, i).cmp(&at(b, i)))
        .find(|o| o.is_ne())
        .unwrap_or(std::cmp::Ordering::Equal)
}

impl Versions {
    pub fn covers(&self, version: Option<&str>) -> bool {
        match self {
            Versions::Any => true,
            Versions::Range { at_least, below } => {
                let (Some(v), Some(lo), Some(hi)) =
                    (version.and_then(numbers), numbers(at_least), numbers(below))
                else {
                    return false;
                };
                compare(&v, &lo).is_ge() && compare(&v, &hi).is_lt()
            }
        }
    }
}

/// The policy for an adapter at a version, or why there is none. Unknown
/// adapters and versions are refused (fail closed).
pub fn verified_adapter(
    adapter_id: &str,
    version: Option<&str>,
) -> Result<&'static AdapterPolicy, String> {
    let mut known = false;
    for policy in adapter_policies().filter(|p| p.adapter_id == adapter_id) {
        known = true;
        if policy.versions.covers(version)
            && (policy.os.is_empty() || policy.os.contains(&std::env::consts::OS))
        {
            return Ok(policy);
        }
    }
    let version = version.unwrap_or("an unknown version");
    Err(if known {
        format!(
            "agents cannot debug with `{adapter_id}` {version} on {}: that version's inspection is not verified there",
            std::env::consts::OS
        )
    } else {
        format!(
            "agents cannot debug with `{adapter_id}`: its inspection is not verified to run no program code"
        )
    })
}

// ---- per agent session state -------------------------------------------

/// Stop reports kept for the agent per agent session (oldest dropped).
pub const MAX_REPORTS: usize = 32;
/// Person's sessions one agent session may read at once.
pub const MAX_OBSERVE_GRANTS: usize = 4;
/// Longest wait for the stopped frame before a stop is reported without
/// its location.
const LOCATION_WAIT: Duration = Duration::from_secs(2);
/// Items in one page.
pub const MAX_PAGE: usize = 200;
/// Characters of one value, name or type the agent receives.
const MAX_TEXT: usize = 1024;

/// What a sent operation waits for.
#[derive(Debug, Clone)]
pub(crate) struct Awaiting {
    pub(crate) token: u64,
    pub(crate) session: u64,
    /// The stop generation it was sent at.
    pub(crate) from: u64,
    /// When a new stop was first seen (its frames may still be coming).
    pub(crate) seen: Option<Instant>,
}

/// An agent session's inspection and execution state.
#[derive(Debug, Clone, Default)]
pub(crate) struct ObserveState {
    pub(crate) awaiting: Vec<Awaiting>,
    reports: VecDeque<StopReport>,
    dropped: u64,
    /// Person's debug sessions the person let this session read.
    grants: Vec<u64>,
    /// Debug sessions whose loaded sources were asked for at a stop.
    sources_asked: BTreeSet<(u64, u64)>,
    /// Evidence records (AG-009).
    pub(crate) evidence: crate::agent_evidence::EvidenceState,
    /// The session's test runs (AG-013), bounded by its launch budget.
    pub(crate) test_runs: Vec<crate::agent_tests::AgentTestRun>,
    /// The session's captures (AG-014), bounded by its launch budget.
    pub(crate) captures: Vec<crate::agent_inspect::AgentCapture>,
    /// Artifacts and listings it opened, at most
    /// [`crate::agent_inspect::MAX_AGENT_ARTIFACTS`].
    pub(crate) artifacts: Vec<crate::agent_inspect::AgentArtifact>,
}

impl ObserveState {
    /// Whether the loaded sources of `debug` are to be asked for at stop
    /// `current`: once at each stop. Earlier stops are forgotten.
    fn ask_for_sources(&mut self, debug: u64, current: u64) -> bool {
        if self.sources_asked.contains(&(debug, current)) {
            return false;
        }
        self.sources_asked.retain(|(d, _)| *d != debug);
        self.sources_asked.insert((debug, current))
    }
}

/// What an execution operation led to, as the agent is told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StopReport {
    /// The operation (from [`Ide::agent_resume`] or [`Ide::agent_pause`]).
    pub operation: u64,
    pub session: u64,
    /// The new stop generation (address the next operation with it).
    pub stop: u64,
    /// The adapter's reason (`breakpoint`, `step`, `pause`, `exception`),
    /// or `ended`.
    pub reason: String,
    pub cause: StopCause,
    pub thread: Option<i64>,
    pub path: Option<PathBuf>,
    pub line: Option<u32>,
}

/// One read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObserveRequest {
    /// The adapter, its verified reads and what it supports.
    Capabilities {
        session: u64,
    },
    /// Stop reports for operations on this session (taken).
    Stops {
        session: u64,
    },
    Threads {
        session: u64,
    },
    Stack {
        session: u64,
        stop: u64,
        start: usize,
        count: usize,
    },
    Scopes {
        session: u64,
        stop: u64,
        frame: i64,
    },
    Variables {
        session: u64,
        stop: u64,
        reference: i64,
        start: usize,
        count: usize,
    },
    LoadedSources {
        session: u64,
    },
    Source {
        session: u64,
        reference: i64,
    },
    /// Program and adapter output from line `from` on.
    Output {
        session: u64,
        from: usize,
        count: usize,
    },
    /// Read-only disassembly around a frame's instruction pointer.
    Disassembly {
        session: u64,
        stop: u64,
        frame: i64,
        offset: i64,
        count: u64,
    },
}

impl ObserveRequest {
    fn session(&self) -> u64 {
        match self {
            ObserveRequest::Capabilities { session }
            | ObserveRequest::Stops { session }
            | ObserveRequest::Threads { session }
            | ObserveRequest::Stack { session, .. }
            | ObserveRequest::Scopes { session, .. }
            | ObserveRequest::Variables { session, .. }
            | ObserveRequest::LoadedSources { session }
            | ObserveRequest::Source { session, .. }
            | ObserveRequest::Output { session, .. }
            | ObserveRequest::Disassembly { session, .. } => *session,
        }
    }

    /// The protocol read it may cause (checked against the policy).
    fn protocol(&self) -> Option<&'static str> {
        match self {
            ObserveRequest::Capabilities { .. }
            | ObserveRequest::Stops { .. }
            | ObserveRequest::Output { .. } => None,
            ObserveRequest::Threads { .. } => Some("threads"),
            ObserveRequest::Stack { .. } => Some("stackTrace"),
            ObserveRequest::Scopes { .. } => Some("scopes"),
            ObserveRequest::Variables { .. } => Some("variables"),
            ObserveRequest::LoadedSources { .. } => Some("loadedSources"),
            ObserveRequest::Source { .. } => Some("source"),
            ObserveRequest::Disassembly { .. } => Some("disassemble"),
        }
    }

    fn name(&self) -> &'static str {
        match self {
            ObserveRequest::Capabilities { .. } => "debug.capabilities",
            ObserveRequest::Stops { .. } => "debug.stops",
            ObserveRequest::Threads { .. } => "debug.threads",
            ObserveRequest::Stack { .. } => "debug.stack",
            ObserveRequest::Scopes { .. } => "debug.scopes",
            ObserveRequest::Variables { .. } => "debug.variables",
            ObserveRequest::LoadedSources { .. } => "debug.loadedSources",
            ObserveRequest::Source { .. } => "debug.source",
            ObserveRequest::Output { .. } => "debug.output",
            ObserveRequest::Disassembly { .. } => "debug.disassembly",
        }
    }
}

/// A read's result. `complete: false` means the debugger is fetching it:
/// ask again.
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    pub complete: bool,
    pub value: Value,
    /// Items or text were cut to fit the page or the per-call budget.
    pub truncated: bool,
    /// Counted against the session's output budget.
    pub bytes: u64,
}

fn refused(why: impl Into<String>) -> ContractError {
    agent_refusal_error(&AgentRefusal::Denied(why.into()))
}

fn clip(text: &str) -> (String, bool) {
    if text.chars().count() <= MAX_TEXT {
        return (text.to_owned(), false);
    }
    (text.chars().take(MAX_TEXT).collect(), true)
}

fn pending() -> Observation {
    Observation {
        complete: false,
        value: json!({ "status": "loading" }),
        truncated: false,
        bytes: 0,
    }
}

/// How the agent session relates to a debug session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Relation {
    /// The agent session holds it.
    Own,
    /// The person's, and the person granted reading it.
    Granted,
}

impl Ide {
    fn observe_session(cx: &CallContext) -> Result<AgentSessionId, ContractError> {
        cx.agent_session()
            .map(|b| b.session)
            .ok_or_else(|| refused("this is made only in an agent session"))
    }

    /// The access check for an operation on debug session `debug`:
    /// owned, or (reads only) the person's and granted.
    pub(crate) fn agent_debug_access(
        &mut self,
        cx: &CallContext,
        session: AgentSessionId,
        debug: u64,
        class: OperationClass,
        operation: &str,
    ) -> Result<Relation, ContractError> {
        let own = self.debug_holder(debug) == Some(Holder::AgentSession(session.0));
        let base = Request::new(AccessClass::Privileged(Privilege::DebuggerControl));
        if own {
            let target = OwnedResource::DebugSession(debug);
            self.agent_call(
                cx,
                base.agent_operation(class).acting_on(&target),
                operation,
            )?;
            return Ok(Relation::Own);
        }
        let granted = self.debug_holder(debug) == Some(Holder::Person)
            && self
                .agent_sessions
                .as_ref()
                .and_then(|a| a.observe_state(session))
                .is_some_and(|o| o.grants.contains(&debug));
        if class == OperationClass::DebugObserve && granted {
            self.agent_call(
                cx,
                base.agent_operation(OperationClass::DebugObserveUser),
                operation,
            )?;
            return Ok(Relation::Granted);
        }
        // Counted and audited as the refusal it is.
        let target = OwnedResource::DebugSession(debug);
        self.agent_call(
            cx,
            base.agent_operation(class).acting_on(&target),
            operation,
        )?;
        Err(refused("the agent session does not own this debug session"))
    }

    /// The verified policy for debug session `debug`'s adapter.
    pub(crate) fn session_policy(
        &self,
        debug: u64,
    ) -> Result<&'static AdapterPolicy, ContractError> {
        let (id, version) = self
            .debug_adapter_of(debug)
            .ok_or_else(|| refused("no such debug session"))?;
        verified_adapter(&id, version.as_deref()).map_err(refused)
    }

    // ---- execution control (6.4) ------------------------------------

    /// `debug.execution`: continue or step `at.session` from thread
    /// `at.thread` at stop generation `at.stop`. Returns the operation id
    /// its [`StopReport`] carries.
    pub fn agent_resume(
        &mut self,
        cx: &CallContext,
        at: DebugTarget,
        how: Resume,
    ) -> Result<u64, ContractError> {
        let session = Self::observe_session(cx)?;
        let operation = match how {
            Resume::Continue => "debug.continue",
            Resume::StepOver => "debug.stepOver",
            Resume::StepIn => "debug.stepIn",
            Resume::StepOut => "debug.stepOut",
        };
        if self.agent_debug_access(
            cx,
            session,
            at.session,
            OperationClass::DebugExecution,
            operation,
        )? != Relation::Own
        {
            return Err(refused("agents never control the person's session"));
        }
        if at.thread.is_none() || at.stop.is_none() {
            return Err(refused("name the thread and the stop generation"));
        }
        self.agent_dispatch(session, at, operation, |ide| {
            ide.debug_resume_at(at, how).map_err(|e| e.to_string())
        })
    }

    /// `debug.execution`: pause thread `at.thread` of the running program
    /// of `at.session`.
    pub fn agent_pause(&mut self, cx: &CallContext, at: DebugTarget) -> Result<u64, ContractError> {
        let session = Self::observe_session(cx)?;
        if self.agent_debug_access(
            cx,
            session,
            at.session,
            OperationClass::DebugExecution,
            "debug.pause",
        )? != Relation::Own
        {
            return Err(refused("agents never control the person's session"));
        }
        let Some(thread) = at.thread else {
            return Err(refused("name the thread"));
        };
        let running = self
            .debug_session_by_id(at.session)
            .is_some_and(|s| *s.state() == SessionState::Running);
        if !running {
            return Err(refused("the program is not running"));
        }
        let at = DebugTarget::session(at.session).thread(thread);
        self.agent_dispatch(session, at, "debug.pause", |ide| {
            ide.debug_pause_at(at).map_err(|e| e.to_string())
        })
    }

    /// Count a stop, record the operation in flight, send it, and wait
    /// for its effect.
    fn agent_dispatch(
        &mut self,
        session: AgentSessionId,
        at: DebugTarget,
        operation: &str,
        send: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<u64, ContractError> {
        let token = self
            .with_agent_sessions(|a, _| {
                a.dispatched(
                    session,
                    OperationClass::DebugExecution,
                    operation,
                    Instant::now(),
                )
            })
            .unwrap_or(Err(AgentRefusal::NoSession))
            .map_err(|r| agent_refusal_error(&r))?;
        let settle = |ide: &mut Self| {
            ide.with_agent_sessions(|a, _| a.settled(session, token));
        };
        if let Err(r) = self
            .with_agent_sessions(|a, _| a.acquire(session, Acquire::Stop))
            .unwrap_or(Err(AgentRefusal::NoSession))
        {
            settle(self);
            return Err(agent_refusal_error(&r));
        }
        let from = self
            .debug_session_by_id(at.session)
            .map_or(0, |s| s.suspend_generation());
        if let Err(why) = send(self) {
            settle(self);
            return Err(refused(why));
        }
        self.with_agent_sessions(|a, _| {
            if let Some(o) = a.observe_state_mut(session) {
                o.awaiting.push(Awaiting {
                    token,
                    session: at.session,
                    from,
                    seen: None,
                });
            }
        });
        Ok(token)
    }

    /// `debug.terminate`: end a debug session the agent session holds
    /// (the debuggee too: agents only launch).
    pub fn agent_terminate(&mut self, cx: &CallContext, debug: u64) -> Result<(), ContractError> {
        let session = Self::observe_session(cx)?;
        // A session of the agent's that already ended (and so left the
        // ledger): nothing to end; counted under the class that launched it.
        if self.debug_holder(debug) == Some(Holder::AgentSession(session.0))
            && !self.debug_session_live(debug)
        {
            let request = Request::new(AccessClass::Privileged(Privilege::DebuggerControl))
                .agent_operation(OperationClass::DebugLaunch);
            return self.agent_call(cx, request, "debug.terminate").map(|_| ());
        }
        if self.agent_debug_access(
            cx,
            session,
            debug,
            OperationClass::DebugTerminate,
            "debug.terminate",
        )? != Relation::Own
        {
            return Err(refused("agents never end the person's session"));
        }
        self.debug_stop_session(debug);
        Ok(())
    }

    /// Settle operations whose effect arrived (a new stop with its frame,
    /// or the end) and deliver their reports, or list them for the person
    /// when the agent can no longer receive them. Runs in the agent
    /// cleanup pass, only while agent sessions exist.
    pub(crate) fn agent_observe_tick(&mut self, now: Instant) {
        let Some(agents) = self.agent_sessions.as_ref() else {
            return;
        };
        let waiting = agents.awaiting_all();
        if waiting.is_empty() {
            return;
        }
        let mut done: Vec<(AgentSessionId, u64, StopReport)> = Vec::new();
        let mut seen: Vec<(AgentSessionId, u64)> = Vec::new();
        for (id, w) in waiting {
            let state = self
                .debug_session_by_id(w.session)
                .map(|s| (s.state().clone(), s.suspend_generation()));
            let report = match state {
                Some((SessionState::Stopped, stop)) if stop > w.from => {
                    let s = self.debug_session_by_id(w.session).expect("above");
                    let top = s.frames().first();
                    let waited = w
                        .seen
                        .is_some_and(|t| now.duration_since(t) >= LOCATION_WAIT);
                    if top.is_none() && !waited {
                        if w.seen.is_none() {
                            seen.push((id, w.token));
                        }
                        continue;
                    }
                    let path = top.and_then(|f| f.path.clone());
                    let line = top.map(|f| f.line);
                    let cause = match (&path, line) {
                        (Some(p), Some(l)) => self.agent_stop_cause(id, p, l),
                        _ => StopCause::Other,
                    };
                    let info = s.stop_info();
                    StopReport {
                        operation: w.token,
                        session: w.session,
                        stop,
                        reason: info.map_or_else(|| "stopped".into(), |i| i.reason.clone()),
                        cause,
                        thread: info.and_then(|i| i.thread),
                        path,
                        line,
                    }
                }
                Some((state, _)) if state.is_live() => continue,
                _ => StopReport {
                    operation: w.token,
                    session: w.session,
                    stop: 0,
                    reason: "ended".into(),
                    cause: StopCause::Other,
                    thread: None,
                    path: None,
                    line: None,
                },
            };
            done.push((id, w.token, report));
        }
        self.with_agent_sessions(|a, cx| {
            for (id, token) in seen {
                if let Some(o) = a.observe_state_mut(id)
                    && let Some(w) = o.awaiting.iter_mut().find(|w| w.token == token)
                {
                    w.seen = Some(now);
                }
            }
            for (id, token, report) in done {
                if let Some(o) = a.observe_state_mut(id) {
                    o.awaiting.retain(|w| w.token != token);
                }
                if a.result_arrived(cx, id, token)
                    && let Some(o) = a.observe_state_mut(id)
                {
                    if o.reports.len() >= MAX_REPORTS {
                        o.reports.pop_front();
                        o.dropped += 1;
                    }
                    o.reports.push_back(report);
                }
            }
            cx.mark(crate::invalidations::Invalidation::AgentSessions);
        });
    }

    // ---- the person's grants (D7) ----------------------------------------

    /// The person lets agent session `session` read their debug session
    /// `debug` (reads only, never control), until the debug session ends
    /// or the person takes it back.
    pub fn grant_agent_observe(
        &mut self,
        session: AgentSessionId,
        debug: u64,
    ) -> Result<(), String> {
        if self.debug_holder(debug) != Some(Holder::Person) || !self.debug_session_live(debug) {
            return Err("only a running debug session of yours can be shared with an agent".into());
        }
        let result = self
            .with_agent_sessions(|a, _| {
                let o = a
                    .observe_state_mut(session)
                    .ok_or("no such agent session")?;
                o.grants.retain(|d| *d != debug);
                if o.grants.len() >= MAX_OBSERVE_GRANTS {
                    return Err("an agent session may read at most four of your sessions");
                }
                o.grants.push(debug);
                Ok(())
            })
            .unwrap_or(Err("no such agent session"));
        self.mark(crate::invalidations::Invalidation::AgentSessions);
        result.map_err(str::to_owned)
    }

    /// The person takes back reading of `debug`.
    pub fn revoke_agent_observe(&mut self, session: AgentSessionId, debug: u64) {
        self.with_agent_sessions(|a, _| {
            if let Some(o) = a.observe_state_mut(session) {
                o.grants.retain(|d| *d != debug);
            }
        });
        self.mark(crate::invalidations::Invalidation::AgentSessions);
    }

    /// The person's sessions agent session `session` may read.
    pub fn agent_observe_grants(&self, session: AgentSessionId) -> Vec<u64> {
        self.agent_sessions
            .as_ref()
            .and_then(|a| a.observe_state(session))
            .map(|o| o.grants.clone())
            .unwrap_or_default()
    }

    // ---- inspection (6.5) ------------------------------------------------

    /// `debug.observe` (or `debug.observe.user` on a granted session of
    /// the person's; `debug.disassembly` for disassembly): one bounded
    /// read.
    pub fn agent_observe(
        &mut self,
        cx: &CallContext,
        asked: ObserveRequest,
    ) -> Result<Observation, ContractError> {
        let session = Self::observe_session(cx)?;
        let relation = self.agent_observe_admit(cx, &asked)?;
        self.agent_observe_admitted(session, relation, asked)
    }

    /// Admit a debugger read: one operation, however long the caller then
    /// waits for its data. `None` for the last reports of an ended session.
    pub(crate) fn agent_observe_admit(
        &mut self,
        cx: &CallContext,
        asked: &ObserveRequest,
    ) -> Result<Option<Relation>, ContractError> {
        let session = Self::observe_session(cx)?;
        let debug = asked.session();
        // The last reports of a debug session that ended (and so left the
        // ledger), and the report still owed for an operation on it, are
        // read under the class that launched it.
        let in_ledger = self.agent_sessions.as_ref().is_some_and(|a| {
            a.ledger_of(session)
                .contains(&OwnedResource::DebugSession(debug))
        });
        if matches!(asked, ObserveRequest::Stops { .. })
            && !in_ledger
            && self
                .agent_sessions
                .as_ref()
                .and_then(|a| a.observe_state(session))
                .is_some_and(|o| {
                    o.reports.iter().any(|r| r.session == debug)
                        || o.awaiting.iter().any(|w| w.session == debug)
                })
        {
            let request = Request::new(AccessClass::Privileged(Privilege::DebuggerControl))
                .agent_operation(OperationClass::DebugLaunch);
            self.agent_call(cx, request, asked.name())?;
            return Ok(None);
        }
        let class = match asked {
            ObserveRequest::Disassembly { .. } => OperationClass::DebugDisassembly,
            _ => OperationClass::DebugObserve,
        };
        let relation = self.agent_debug_access(cx, session, debug, class, asked.name())?;
        let policy = self.session_policy(debug)?;
        if let Some(request) = asked.protocol()
            && !policy.requests.contains(&request)
        {
            return Err(refused(format!(
                "`{request}` is not verified for `{}`; refused, not emulated",
                policy.adapter_id
            )));
        }
        Ok(Some(relation))
    }

    /// What `session` is to debug session `debug` now, for a read already
    /// admitted: a waiting read ends when the person takes the session or
    /// withdraws it.
    pub(crate) fn agent_observe_relation(
        &self,
        session: AgentSessionId,
        asked: &ObserveRequest,
    ) -> Result<Option<Relation>, ContractError> {
        let debug = asked.session();
        let state = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.observe_state(session))
            .ok_or_else(|| agent_refusal_error(&AgentRefusal::NoSession))?;
        let holder = self.debug_holder(debug);
        let live = self.debug_session_by_id(debug).is_some();
        if live && holder == Some(Holder::AgentSession(session.0)) {
            Ok(Some(Relation::Own))
        } else if matches!(asked, ObserveRequest::Stops { .. }) {
            Ok(None)
        } else if live && holder == Some(Holder::Person) && state.grants.contains(&debug) {
            Ok(Some(Relation::Granted))
        } else {
            Err(refused(
                "the agent session may no longer read this debug session",
            ))
        }
    }

    /// Whether an admitted read has something to answer: for `stops`, a
    /// report (or none is owed); otherwise its data, or a refusal.
    pub(crate) fn agent_observe_arrived(
        &mut self,
        session: AgentSessionId,
        asked: &ObserveRequest,
    ) -> bool {
        if let ObserveRequest::Stops { session: debug } = *asked {
            return self
                .agent_sessions
                .as_ref()
                .and_then(|a| a.observe_state(session))
                .is_none_or(|o| {
                    o.reports.iter().any(|r| r.session == debug)
                        || !o.awaiting.iter().any(|w| w.session == debug)
                });
        }
        match self.agent_observe_relation(session, asked) {
            Ok(Some(relation)) => self
                .agent_read(session, relation, asked)
                .map_or(true, |o| o.complete),
            _ => true,
        }
    }

    /// The answer to an admitted read.
    pub(crate) fn agent_observe_admitted(
        &mut self,
        session: AgentSessionId,
        relation: Option<Relation>,
        asked: ObserveRequest,
    ) -> Result<Observation, ContractError> {
        let debug = asked.session();
        let Some(relation) = relation else {
            let observed = self.agent_read_reports(session, debug);
            return self.agent_fit(session, observed);
        };
        let observed = self.agent_read(session, relation, &asked)?;
        if !observed.complete {
            return Ok(observed);
        }
        let mut fitted = self.agent_fit(session, observed)?;
        // A read of what the program is doing at this stop is observed
        // evidence (AG-009); capabilities are not about the program.
        if !matches!(asked, ObserveRequest::Capabilities { .. })
            && let Some(stop) = self
                .debug_session_by_id(debug)
                .map(|s| s.suspend_generation())
            && let Some(id) =
                self.record_debugger_observation(session, debug, stop, asked.name(), &fitted.value)
        {
            fitted.value["evidence"] = json!(id.0);
        }
        Ok(fitted)
    }

    /// Fit a read into the per-call budget (cutting the longest list) and
    /// count it against the session's output budget.
    pub(crate) fn agent_fit(
        &mut self,
        session: AgentSessionId,
        mut observed: Observation,
    ) -> Result<Observation, ContractError> {
        let cap = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.charter_of(session))
            .map_or(0, |c| c.budgets().output_bytes_per_call);
        let mut bytes = serde_json::to_vec(&observed.value).map_or(0, |v| v.len() as u64);
        while bytes > cap {
            let Some(items) = observed
                .value
                .get_mut("items")
                .and_then(Value::as_array_mut)
                .filter(|i| !i.is_empty())
            else {
                return Err(agent_refusal_error(&AgentRefusal::Budget(
                    crate::agent_sessions::BudgetKind::OutputPerCall,
                )));
            };
            let keep = items.len() / 2;
            items.truncate(keep);
            observed.truncated = true;
            observed.value["truncated"] = Value::Bool(true);
            bytes = serde_json::to_vec(&observed.value).map_or(0, |v| v.len() as u64);
        }
        self.with_agent_sessions(|a, _| a.acquire(session, Acquire::Output(bytes)))
            .unwrap_or(Err(AgentRefusal::NoSession))
            .map_err(|r| agent_refusal_error(&r))?;
        observed.bytes = bytes;
        Ok(observed)
    }

    /// Take the stop reports of debug session `debug`.
    fn agent_read_reports(&mut self, session: AgentSessionId, debug: u64) -> Observation {
        let (reports, dropped) = self
            .with_agent_sessions(|a, _| {
                let o = a.observe_state_mut(session)?;
                let (mine, rest): (Vec<_>, Vec<_>) =
                    o.reports.drain(..).partition(|r| r.session == debug);
                o.reports.extend(rest);
                Some((mine, o.dropped))
            })
            .flatten()
            .unwrap_or_default();
        Observation {
            complete: true,
            value: json!({ "items": reports, "dropped": dropped }),
            truncated: false,
            bytes: 0,
        }
    }

    fn agent_read(
        &mut self,
        session: AgentSessionId,
        relation: Relation,
        asked: &ObserveRequest,
    ) -> Result<Observation, ContractError> {
        let own = relation == Relation::Own;
        let debug = asked.session();
        let done = |value: Value, truncated: bool| Observation {
            complete: true,
            value,
            truncated,
            bytes: 0,
        };
        let s = self
            .debug_session_by_id(debug)
            .ok_or_else(|| refused("no such debug session"))?;
        let current = s.suspend_generation();
        let stopped = *s.state() == SessionState::Stopped;
        let at_stop = |stop: u64| -> Result<(), ContractError> {
            if !stopped {
                return Err(refused("the program is not paused"));
            }
            if stop != current {
                return Err(refused(format!(
                    "stale stop {stop}: the program is now at stop {current}"
                )));
            }
            Ok(())
        };
        match *asked {
            ObserveRequest::Capabilities { .. } => {
                let (id, version) = self.debug_adapter_of(debug).unwrap_or_default();
                let policy = verified_adapter(&id, version.as_deref()).ok();
                let c = s.capabilities();
                Ok(done(
                    json!({
                        "adapter": id,
                        "version": version,
                        "verified_reads": policy.map(|p| p.requests),
                        "verified_by": policy.map(|p| p.verified_by),
                        "function_breakpoints": c.function_breakpoints,
                        "loaded_sources": c.loaded_sources,
                        "disassembly": c.disassemble,
                        "paging_frames": c.delayed_stack_trace_loading,
                        "never": ["evaluate", "setVariable", "setExpression", "readMemory",
                                  "writeMemory", "goto", "restartFrame", "attach",
                                  "instruction stepping", "registers"],
                        "state": format!("{:?}", s.state()),
                        "stop": current,
                    }),
                    false,
                ))
            }
            ObserveRequest::Stops { .. } => Ok(self.agent_read_reports(session, debug)),
            ObserveRequest::Threads { .. } => {
                let items: Vec<Value> = s
                    .threads()
                    .iter()
                    .take(MAX_PAGE)
                    .map(|t| json!({ "id": t.id, "name": clip(&t.name).0 }))
                    .collect();
                let truncated = s.threads().len() > MAX_PAGE;
                Ok(done(
                    json!({ "items": items, "stop": current, "state": format!("{:?}", s.state()) }),
                    truncated,
                ))
            }
            ObserveRequest::Stack {
                stop, start, count, ..
            } => {
                at_stop(stop)?;
                let count = count.clamp(1, MAX_PAGE);
                let frames = s.frames();
                if start + count > frames.len() && s.more_frames() {
                    if !own {
                        return Ok(done(
                            json!({ "items": [], "not_loaded": true, "stop": current }),
                            false,
                        ));
                    }
                    let thread = s.stop_info().and_then(|i| i.thread);
                    let mut at = DebugTarget::session(debug).at_stop(stop);
                    if let Some(t) = thread {
                        at = at.thread(t);
                    }
                    self.debug_load_more_frames_at(at)
                        .map_err(|e| refused(e.to_string()))?;
                    return Ok(pending());
                }
                let items: Vec<Value> = frames
                    .iter()
                    .skip(start)
                    .take(count)
                    .map(|f| {
                        json!({
                            "id": f.id,
                            "name": clip(&f.name).0,
                            "path": f.path,
                            "source": f.source_name,
                            "source_reference": f.source_reference,
                            "line": f.line,
                            "column": f.column,
                        })
                    })
                    .collect();
                Ok(done(
                    json!({ "items": items, "more": s.more_frames() || start + count < frames.len(), "stop": current }),
                    false,
                ))
            }
            ObserveRequest::Scopes { stop, frame, .. } => {
                at_stop(stop)?;
                if !s.frames().iter().any(|f| f.id == frame) {
                    return Err(refused("no such frame at this stop"));
                }
                if s.selected_frame() != Some(frame) {
                    if !own {
                        return Err(refused(
                            "in the person's session only the frame they selected is read",
                        ));
                    }
                    let at = DebugTarget::session(debug).at_stop(stop);
                    self.debug_select_frame_at(at, frame, ViewEffects::None)
                        .map_err(|e| refused(e.to_string()))?;
                    return Ok(pending());
                }
                if s.scopes_loading() {
                    return Ok(pending());
                }
                let items: Vec<Value> = s
                    .scopes()
                    .iter()
                    .filter(|sc| !sc.registers)
                    .map(|sc| {
                        json!({ "name": clip(&sc.name).0, "reference": sc.reference, "expensive": sc.expensive })
                    })
                    .collect();
                Ok(done(
                    json!({ "items": items, "stop": current, "frame": frame }),
                    false,
                ))
            }
            ObserveRequest::Variables {
                stop,
                reference,
                start,
                count,
                ..
            } => {
                at_stop(stop)?;
                match variable_reference(s, reference) {
                    Reference::Unknown => {
                        return Err(refused("no such scope or variable at this stop"));
                    }
                    Reference::Registers => {
                        return Err(refused("registers are never read for agents"));
                    }
                    Reference::NeedsCode => {
                        return Ok(done(
                            json!({ "reference": reference, "requires_function_evaluation": true, "items": [] }),
                            false,
                        ));
                    }
                    Reference::Readable => {}
                }
                let count = count.clamp(1, MAX_PAGE);
                match s.children(reference) {
                    Some(ide_debug::Children::Loaded { items, truncated }) => {
                        let mut cut = *truncated;
                        let page: Vec<Value> = items
                            .iter()
                            .skip(start)
                            .take(count)
                            .map(|v| {
                                let (name, a) = clip(&v.name);
                                let ty = v.type_name.as_deref().map(clip);
                                cut |= a || ty.as_ref().is_some_and(|t| t.1);
                                if v.lazy {
                                    return json!({
                                        "name": name,
                                        "type": ty.map(|t| t.0),
                                        "requires_function_evaluation": true,
                                    });
                                }
                                let (value, b) = clip(&v.value);
                                cut |= b;
                                json!({
                                    "name": name,
                                    "value": value,
                                    "type": ty.map(|t| t.0),
                                    "reference": (v.reference > 0).then_some(v.reference),
                                })
                            })
                            .collect();
                        let more = start + count < items.len();
                        Ok(done(
                            json!({ "items": page, "more": more, "stop": current, "truncated": cut }),
                            cut,
                        ))
                    }
                    Some(ide_debug::Children::Failed(why)) => {
                        Ok(done(json!({ "items": [], "failed": clip(why).0 }), false))
                    }
                    Some(ide_debug::Children::Loading) => Ok(pending()),
                    None if own => {
                        let at = DebugTarget::session(debug).at_stop(stop);
                        self.debug_expand_at(at, reference)
                            .map_err(|e| refused(e.to_string()))?;
                        Ok(pending())
                    }
                    None => Ok(done(
                        json!({ "items": [], "not_loaded": true, "stop": current }),
                        false,
                    )),
                }
            }
            ObserveRequest::LoadedSources { .. } => {
                let items: Vec<Value> = s
                    .loaded_sources()
                    .iter()
                    .take(MAX_PAGE)
                    .map(|l| json!({ "name": clip(&l.name).0, "path": l.path, "reference": l.reference }))
                    .collect();
                let truncated = s.loaded_sources().len() > MAX_PAGE;
                let asked_now = own
                    && items.is_empty()
                    && self
                        .with_agent_sessions(|a, _| {
                            a.observe_state_mut(session)
                                .map(|o| o.ask_for_sources(debug, current))
                        })
                        .flatten()
                        .unwrap_or(false);
                if asked_now {
                    self.debug_request_loaded_sources_at(DebugTarget::session(debug))
                        .map_err(|e| refused(e.to_string()))?;
                    return Ok(pending());
                }
                Ok(done(json!({ "items": items }), truncated))
            }
            ObserveRequest::Source { reference, .. } => {
                let known = s
                    .frames()
                    .iter()
                    .any(|f| f.source_reference == Some(reference))
                    || s.loaded_sources()
                        .iter()
                        .any(|l| l.reference == Some(reference));
                if !known {
                    return Err(refused("no such source reference"));
                }
                match s.source_text(reference) {
                    Some(ide_debug::SourceText::Loaded { text, truncated }) => Ok(done(
                        json!({ "reference": reference, "text": text, "truncated": truncated }),
                        *truncated,
                    )),
                    Some(ide_debug::SourceText::Failed(why)) => {
                        Ok(done(json!({ "failed": clip(why).0 }), false))
                    }
                    Some(ide_debug::SourceText::Loading) => Ok(pending()),
                    None if own => {
                        self.debug_load_source_at(DebugTarget::session(debug), reference)
                            .map_err(|e| refused(e.to_string()))?;
                        Ok(pending())
                    }
                    None => Ok(done(json!({ "not_loaded": true }), false)),
                }
            }
            ObserveRequest::Output { from, count, .. } => {
                let count = count.clamp(1, MAX_PAGE);
                let lines: Vec<&ide_debug::ConsoleLine> = s.console().collect();
                let mut cut = false;
                let items: Vec<Value> = lines
                    .iter()
                    .skip(from)
                    .take(count)
                    .map(|l| {
                        let (text, c) = clip(&l.text);
                        cut |= c;
                        json!({ "category": l.category, "text": text })
                    })
                    .collect();
                Ok(done(
                    json!({ "items": items, "next": from + items.len(), "more": from + count < lines.len(), "dropped": s.console_dropped() }),
                    cut,
                ))
            }
            ObserveRequest::Disassembly {
                stop,
                frame,
                offset,
                count,
                ..
            } => {
                at_stop(stop)?;
                if !own {
                    return Err(refused(
                        "disassembly is read only on the agent's own sessions",
                    ));
                }
                if !s.capabilities().disassemble {
                    return Err(refused(
                        "this debugger cannot disassemble; refused, not emulated",
                    ));
                }
                let Some(pointer) = s
                    .frames()
                    .iter()
                    .find(|f| f.id == frame)
                    .and_then(|f| f.instruction_pointer.clone())
                else {
                    return Err(refused("the frame has no instruction pointer"));
                };
                let count = count.clamp(1, ide_debug::MAX_INSTRUCTIONS);
                let current_view = s
                    .disassembly()
                    .filter(|v| v.reference == pointer && v.offset == offset && v.count == count);
                match current_view.map(|v| &v.state) {
                    Some(ide_debug::DisassemblyState::Loaded(instructions)) => {
                        let items: Vec<Value> = instructions
                            .iter()
                            .map(|i| {
                                json!({
                                    "address": i.address,
                                    "text": clip(&i.text).0,
                                    "symbol": i.symbol,
                                    "path": i.path,
                                    "line": i.line,
                                })
                            })
                            .collect();
                        Ok(done(json!({ "items": items, "stop": current }), false))
                    }
                    Some(ide_debug::DisassemblyState::Failed(why)) => {
                        Ok(done(json!({ "failed": clip(why).0 }), false))
                    }
                    Some(ide_debug::DisassemblyState::Loading) => Ok(pending()),
                    None => {
                        let at = DebugTarget::session(debug).at_stop(stop);
                        self.debug_disassemble_at(at, &pointer, offset, count)
                            .map_err(|e| refused(e.to_string()))?;
                        Ok(pending())
                    }
                }
            }
        }
    }
}

/// What a `variablesReference` is at the current stop.
enum Reference {
    Unknown,
    Registers,
    /// A lazy variable: expanding it runs a getter.
    NeedsCode,
    Readable,
}

fn variable_reference(s: &ide_debug::Session, reference: i64) -> Reference {
    if reference <= 0 {
        return Reference::Unknown;
    }
    let mut readable: Vec<i64> = Vec::new();
    for scope in s.scopes() {
        if scope.reference == reference {
            return if scope.registers {
                Reference::Registers
            } else {
                Reference::Readable
            };
        }
        if !scope.registers {
            readable.push(scope.reference);
        }
    }
    // Walk only what was reached from a readable scope.
    let mut seen = BTreeSet::new();
    while let Some(parent) = readable.pop() {
        if !seen.insert(parent) {
            continue;
        }
        let Some(ide_debug::Children::Loaded { items, .. }) = s.children(parent) else {
            continue;
        };
        for v in items.iter().filter(|v| v.reference > 0) {
            if v.reference == reference {
                return if v.lazy {
                    Reference::NeedsCode
                } else {
                    Reference::Readable
                };
            }
            if !v.lazy {
                readable.push(v.reference);
            }
        }
    }
    Reference::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AG-011: the product table admits only the lldb-dap versions the
    /// real-adapter fixtures verified, on the system they verified them
    /// on, for reads only; every other adapter, system and an undated
    /// lldb-dap fail closed (macOS has no verified entry).
    #[test]
    fn only_verified_lldb_dap_versions_are_admitted() {
        let here: &[&str] = match std::env::consts::OS {
            "linux" => &["18", "18.1.3"],
            "windows" => &["22", "22.1.8"],
            _ => &[],
        };
        for version in here {
            let policy = verified_adapter("lldb-dap", Some(version)).unwrap();
            assert_eq!(policy.requests, LLDB_DAP_REQUESTS);
            assert!(policy.verified_by.starts_with("debug_real::"));
            for request in ["evaluate", "setVariable", "source", "loadedSources"] {
                assert!(!policy.requests.contains(&request), "{request}");
            }
        }
        let elsewhere = match std::env::consts::OS {
            "linux" => "22.1.8",
            _ => "18.1.3",
        };
        for version in [
            None,
            Some("17"),
            Some("19"),
            Some("20.1.8"),
            Some("23"),
            Some(elsewhere),
        ] {
            assert!(
                verified_adapter("lldb-dap", version).is_err(),
                "{version:?}"
            );
        }
        for adapter in [
            "debugpy",
            "coreclr",
            "netcoredbg",
            "java",
            "pwa-node",
            "gdb",
        ] {
            assert!(verified_adapter(adapter, Some("1.0")).is_err(), "{adapter}");
        }
    }
}
