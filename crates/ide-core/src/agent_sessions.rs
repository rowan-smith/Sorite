//! Agent sessions (ADR 0076, AG-003): the charter a person approved, its
//! lifecycle and generation, IDE-side budgets per session and across all
//! of them, the ledger of what the session owns, operations in flight and
//! the audit trail.
//!
//! The subsystem is created on the first approved charter and never while
//! AI is off. It holds no thread or timer: expiry is checked on admission
//! and in the owner loop's poll (monotonic time only), and revocation
//! happens when the root tells it trust, folders, configurations, routes or
//! the AI switch changed. Nothing here grants an agent anything yet: the access rule
//! still denies every debugger class (AG-004 wires admission into the
//! access check; AG-006 decides the policy).

use std::collections::{BTreeSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use ide_contracts::wire::{
    AgentSessionId, CharterBudgets, CharterRequest, MAX_CHARTER_PURPOSE, OperationClass,
};
use serde::Serialize;

use crate::Ide;
use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};
use crate::workspace::RootId;
use ide_process::Holder;

/// Agent sessions alive at once (not yet closed), across every agent.
pub const MAX_LIVE_AGENT_SESSIONS: usize = 4;

/// Why no agent session starts in this build (macOS product builds).
pub const UNAVAILABLE: &str = "agent sessions are not available on this platform: agentic debugging is authorised on Linux and Windows only";
/// Closed sessions kept in memory for the view; older ones are only in
/// the audit files.
pub const MAX_CLOSED_AGENT_SESSIONS: usize = 8;
/// Live agent-owned debug sessions across every agent session, children
/// included (owner decision D4): the person always keeps three of four.
pub const MAX_AGENT_DEBUG_SESSIONS: u32 = 1;
/// Agent-owned process trees across every agent session.
pub const MAX_AGENT_PROCESSES: u32 = 8;
/// Operations dispatched and not yet settled, per session and in total.
pub const MAX_IN_FLIGHT: usize = 8;
pub const MAX_IN_FLIGHT_TOTAL: usize = 16;
/// Inspection output to models across every agent session.
pub const MAX_AGGREGATE_OUTPUT: u64 = 16 * 1024 * 1024;
/// Resources one session's ledger records.
pub const MAX_LEDGER: usize = 256;
/// Refused operations that end a session: in total, and within a minute.
pub const MAX_REFUSALS: u32 = 50;
pub const MAX_REFUSALS_PER_MINUTE: usize = 10;
/// Audit held in memory per session and across sessions; past either the
/// session pauses (fail closed), never drops a record.
pub const AUDIT_SESSION_BYTES: usize = 1024 * 1024;
pub const AUDIT_AGGREGATE_BYTES: usize = 8 * 1024 * 1024;
/// Audit files kept on disk (owner decision D6).
pub const AUDIT_RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);
pub const AUDIT_MAX_FILES: usize = 256;
pub const AUDIT_DISK_BYTES: u64 = 64 * 1024 * 1024;
/// How long one cleanup step waits (a debug session's orderly stop, an
/// operation in flight) before the next measure: forced termination of
/// the session's process trees, or settling the operation as unknown.
pub const CLEANUP_STEP_DEADLINE: Duration = Duration::from_secs(5);
/// After forced termination, how long before cleanup reports a debug
/// session that still has not ended as a failure and finishes.
pub const CLEANUP_FORCE_GRACE: Duration = Duration::from_secs(2);
/// Late results kept per session for the person (effects that may have
/// happened after an interrupt, a takeover or an end); the oldest go first.
pub const MAX_LATE_RESULTS: usize = 32;
/// Lines one cleanup report holds; past it, one line says how many more.
pub const MAX_CLEANUP_REPORT: usize = MAX_LEDGER + 32;

/// The model route an agent run talks to; a change revokes the session.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct RouteBinding {
    pub provider: String,
    pub model: String,
    pub endpoint: String,
}

/// A configuration as the person approved it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct ApprovedConfiguration {
    pub id: String,
    pub fingerprint: u64,
}

/// What the charter dialog shows and the person edits: built by the host
/// from an agent's [`CharterRequest`], never decoded from one. Everything
/// is checked again when the person approves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharterDraft {
    /// The agent run the session attaches to (host-established).
    pub run: u64,
    pub route: RouteBinding,
    /// Open roots with the epoch they had when the draft was made.
    pub roots: Vec<(RootId, u64)>,
    pub configurations: Vec<ApprovedConfiguration>,
    pub tests: Vec<String>,
    pub classes: BTreeSet<OperationClass>,
    pub budgets: CharterBudgets,
    /// The agent's words, shown framed as such; grants nothing.
    pub purpose: String,
    /// Record runtime values in the audit (off unless the person opts in).
    pub record_values: bool,
    /// Send the person's conditional breakpoints, expression hit
    /// conditions and logpoints to the session's debug sessions too (off
    /// unless the person opts in; amendment 1).
    pub include_conditional_breakpoints: bool,
    /// What the request named that does not exist here (shown as such).
    pub unknown: Vec<String>,
}

/// The charter the person approved. Built only by the core on approval:
/// no `Deserialize`, no public constructor, private fields.
///
/// ```compile_fail
/// let _: ide_core::agent_sessions::Charter = serde_json::from_str("{}").unwrap();
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Charter {
    run: u64,
    route: RouteBinding,
    roots: Vec<(RootId, u64)>,
    configurations: Vec<ApprovedConfiguration>,
    tests: Vec<String>,
    classes: BTreeSet<OperationClass>,
    budgets: CharterBudgets,
    purpose: String,
    record_values: bool,
    include_conditional_breakpoints: bool,
    fingerprint: u64,
}

impl Charter {
    fn approve(draft: CharterDraft) -> Self {
        let mut charter = Charter {
            run: draft.run,
            route: draft.route,
            roots: draft.roots,
            configurations: draft.configurations,
            tests: draft.tests,
            classes: draft.classes,
            budgets: draft.budgets.clamped(),
            purpose: draft.purpose,
            record_values: draft.record_values,
            include_conditional_breakpoints: draft.include_conditional_breakpoints,
            fingerprint: 0,
        };
        charter.fingerprint = charter.compute_fingerprint();
        charter
    }

    fn compute_fingerprint(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.run.hash(&mut h);
        self.route.hash(&mut h);
        self.roots.hash(&mut h);
        self.configurations.hash(&mut h);
        self.tests.hash(&mut h);
        self.classes.hash(&mut h);
        format!("{:?}", self.budgets).hash(&mut h);
        self.purpose.hash(&mut h);
        self.record_values.hash(&mut h);
        self.include_conditional_breakpoints.hash(&mut h);
        h.finish()
    }

    pub fn run(&self) -> u64 {
        self.run
    }
    pub fn route(&self) -> &RouteBinding {
        &self.route
    }
    pub fn roots(&self) -> &[(RootId, u64)] {
        &self.roots
    }
    pub fn configurations(&self) -> &[ApprovedConfiguration] {
        &self.configurations
    }
    pub fn tests(&self) -> &[String] {
        &self.tests
    }
    pub fn classes(&self) -> &BTreeSet<OperationClass> {
        &self.classes
    }
    pub fn budgets(&self) -> &CharterBudgets {
        &self.budgets
    }
    pub fn purpose(&self) -> &str {
        &self.purpose
    }
    pub fn records_values(&self) -> bool {
        self.record_values
    }
    /// Whether the person's conditional breakpoints and logpoints reach
    /// the session's debug sessions.
    pub fn includes_conditional_breakpoints(&self) -> bool {
        self.include_conditional_breakpoints
    }
    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }
}

/// Where an agent session is in its life (specification section 4.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum AgentSessionState {
    Requested,
    Active,
    /// Interrupted by the person; with `keep_reading`, queries go on.
    Paused {
        keep_reading: bool,
        why: String,
    },
    TakenOver,
    Draining(EndReason),
    Closed(EndReason),
}

impl AgentSessionState {
    pub fn is_closed(&self) -> bool {
        matches!(self, AgentSessionState::Closed(_))
    }
}

/// Why a session ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum EndReason {
    Completed,
    Declined,
    EndedByPerson,
    Expired,
    BudgetExhausted(BudgetKind),
    RefusalFlood,
    RunCancelled,
    /// Automatic revocation (specification section 4.5).
    Revoked(Revocation),
    TakenOver,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Revocation {
    PermissionEpoch,
    RootClosed,
    RouteChanged,
    AiDisabled,
}

/// What a transition is caused by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transition {
    Approve,
    Decline,
    Interrupt { keep_reading: bool, why: String },
    Resume,
    TakeOver,
    End(EndReason),
    CleanupDone,
}

/// The lifecycle table: the next state, or `None` when `event` does not
/// apply in `from`.
pub fn next_state(from: &AgentSessionState, event: &Transition) -> Option<AgentSessionState> {
    use AgentSessionState as S;
    use Transition as T;
    Some(match (from, event) {
        (S::Requested, T::Approve) => S::Active,
        (S::Requested, T::Decline) => S::Closed(EndReason::Declined),
        (S::Active, T::Interrupt { keep_reading, why }) => S::Paused {
            keep_reading: *keep_reading,
            why: why.clone(),
        },
        (S::Paused { .. }, T::Resume) => S::Active,
        (S::Active | S::Paused { .. }, T::TakeOver) => S::TakenOver,
        (S::Active | S::Paused { .. }, T::End(reason)) => S::Draining(reason.clone()),
        (S::TakenOver, T::End(_)) => S::Draining(EndReason::TakenOver),
        (S::Draining(reason), T::CleanupDone) => S::Closed(reason.clone()),
        _ => return None,
    })
}

/// Classes that act on, or read, something the session must own: an
/// agent-owned debug session (spec section 5).
pub fn needs_owned_target(class: OperationClass) -> bool {
    matches!(
        class,
        OperationClass::DebugObserve
            | OperationClass::DebugExecution
            | OperationClass::DebugDisassembly
            | OperationClass::DebugTerminate
    )
}

/// Whether a decision checks what the operation acts on.
#[derive(Clone, Copy)]
enum Ownership<'a> {
    /// The access check: the target the entry named, if any.
    Of(Option<&'a OwnedResource>),
    /// Bookkeeping without a target (tests of the session alone).
    #[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
    Unchecked,
}

/// A budget that ran out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BudgetKind {
    Operations,
    StateChanging,
    Breakpoints,
    Launches,
    Stops,
    Output,
    OutputPerCall,
    DebugSessions,
    Processes,
    InFlight,
    StateChangingInFlight,
    Sessions,
}

/// Why an agent operation was not admitted. Typed: the model sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum AgentRefusal {
    NoSession,
    /// Issued under an older generation.
    Stale {
        seen: u64,
        current: u64,
    },
    NotActive(AgentSessionState),
    Expired,
    NotChartered(OperationClass),
    /// This session's budget.
    Budget(BudgetKind),
    /// The limit across every agent session.
    Aggregate(BudgetKind),
    /// The audit could not take the record; the session paused.
    AuditFull,
    /// The call context names a session of another agent run.
    WrongRun,
    /// A state-changing or observing operation on something the session
    /// does not own.
    NotOwned,
    /// The class is in the charter, but the access policy does not let
    /// agents use it in this build (every class on macOS product builds,
    /// and classes of packages not landed yet; see
    /// `access::agent_class_allowed_in`).
    Policy(OperationClass),
    /// The call was cancelled before it was admitted.
    Cancelled,
    /// Refused by another axis of the access check (folder outside the
    /// charter, trust, sharing, tasks in a session).
    Denied(String),
}

impl std::fmt::Display for AgentRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentRefusal::NoSession => f.write_str("no such agent session"),
            AgentRefusal::Stale { seen, current } => write!(
                f,
                "the agent session changed (generation {seen}, now {current})"
            ),
            AgentRefusal::NotActive(state) => write!(f, "the agent session is {state:?}"),
            AgentRefusal::Expired => f.write_str("the agent session expired"),
            AgentRefusal::NotChartered(class) => {
                write!(f, "the charter does not allow {}", class.id())
            }
            AgentRefusal::Budget(kind) => write!(f, "the session's {kind:?} budget is used up"),
            AgentRefusal::Aggregate(kind) => {
                write!(f, "the {kind:?} limit across agent sessions is reached")
            }
            AgentRefusal::AuditFull => {
                f.write_str("the audit is full; the session paused until the person acts")
            }
            AgentRefusal::WrongRun => f.write_str("the agent session belongs to another run"),
            AgentRefusal::NotOwned => {
                f.write_str("the agent session does not own what this operation acts on")
            }
            AgentRefusal::Policy(class) => write!(
                f,
                "agents may not use {} in this build; agent debugging needs the owner's acceptance at checkpoint AG-012",
                class.id()
            ),
            AgentRefusal::Cancelled => f.write_str("the call was cancelled"),
            AgentRefusal::Denied(why) => f.write_str(why),
        }
    }
}

/// Something counted against a budget when it is acquired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acquire {
    /// A live debug session (children included); released when it ends.
    DebugSession,
    /// An agent breakpoint; released when removed.
    Breakpoint,
    /// A debug launch or test run (never released).
    Launch,
    /// A stop (never released).
    Stop,
    /// A supervised process tree; released when it ends.
    Process,
    /// Inspection output to the model (never released).
    Output(u64),
}

/// A resource the session created (specification section 7.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum OwnedResource {
    DebugSession(u64),
    Breakpoint(u64),
    TestRun(u64),
    Capture(u64),
    /// A compiler listing the session's compiler run makes (AG-014).
    Listing(u64),
    /// A build (AG-020).
    Build(u64),
    TempFolder(PathBuf),
    LanguageServerHold(String),
}

/// An operation already dispatched (to an adapter, a process or a
/// service): its effect may still arrive after a refusal or a revocation
/// (amendment 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InFlight {
    pub id: u64,
    pub class: OperationClass,
    pub operation: String,
    pub generation: u64,
    #[serde(skip)]
    pub dispatched: Instant,
}

/// The result of an operation that arrived when the agent could no longer
/// receive it (an older generation, or the session interrupted, taken over
/// or ending): never delivered to the agent, shown to the person. A
/// state-changing one may have had its effect (amendment 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LateResult {
    pub operation: String,
    pub class: OperationClass,
    pub generation: u64,
    /// `true` when the outcome is not known (settled by cleanup's
    /// deadline, not by an answer).
    pub unknown: bool,
    /// Whether its effect may have happened (state-changing classes).
    pub effect_possible: bool,
}

/// Cleanup of a Draining session (specification section 7.2).
#[derive(Debug, Clone)]
struct Cleanup {
    started: Instant,
    /// Debug sessions asked to stop.
    stopping: Vec<u64>,
    /// When the session's process trees were killed.
    forced: Option<Instant>,
    report: Vec<String>,
}

/// Metadata about an operation, or (opted in) runtime evidence. The two are
/// labelled apart: a record that a variable was read is not the value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum AuditKind {
    Metadata,
    RuntimeEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum AuditOutcome {
    Admitted,
    Refused(String),
    Stale,
    Cancelled,
    Transition(String),
}

/// One audit record (specification section 4.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuditRecord {
    /// Unix milliseconds, for display; enforcement never reads it.
    pub at_ms: u64,
    pub generation: u64,
    pub kind: AuditKind,
    pub operation: String,
    pub class: Option<OperationClass>,
    pub targets: Vec<String>,
    pub outcome: AuditOutcome,
    pub operations_used: u32,
    /// Size and hash of what the model saw; never the value by default.
    pub value_bytes: Option<u64>,
    pub value_hash: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Counters {
    pub operations: u32,
    pub state_changing: u32,
    pub breakpoints: u32,
    pub launches: u32,
    pub stops: u32,
    pub output_bytes: u64,
    pub debug_sessions: u32,
    pub processes: u32,
    pub refusals: u32,
}

// Admission, acquisition and the ledger are reached only from tests until
// AG-004 routes agent calls through them.
#[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
#[derive(Debug)]
struct AgentSession {
    id: AgentSessionId,
    charter: Charter,
    state: AgentSessionState,
    generation: u64,
    expires: Instant,
    counters: Counters,
    recent_refusals: VecDeque<Instant>,
    ledger: Vec<OwnedResource>,
    in_flight: Vec<InFlight>,
    audit: Vec<AuditRecord>,
    audit_bytes: usize,
    started_ms: u64,
    late: Vec<LateResult>,
    cleanup: Option<Cleanup>,
    /// The sealed cleanup report, once Closed.
    report: Vec<String>,
    /// The session's own temporary breakpoints (AG-007).
    breakpoints: crate::agent_debug::BreakpointLayer,
    /// Operations awaiting their effect, stop reports and the person's
    /// read grants (AG-008).
    observe: crate::agent_observe::ObserveState,
    /// Commit proposals for the person (AG-015); kept after the session
    /// closes, like edit proposals.
    commits: Vec<crate::agent_vcs::CommitProposal>,
    /// HTTP approvals and exchanges (AG-017); kept after the session
    /// closes, for the person.
    http: crate::agent_http::SessionHttp,
    /// Build approvals and builds (AG-020); kept after the session closes,
    /// for the person.
    builds: crate::agent_builds::SessionBuilds,
}

/// A session as frontends and tests read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionView {
    pub id: AgentSessionId,
    pub charter: Charter,
    pub state: AgentSessionState,
    pub generation: u64,
    pub remaining: Duration,
    pub counters: Counters,
    pub ledger: Vec<OwnedResource>,
    pub in_flight: Vec<InFlight>,
    pub audit: Vec<AuditRecord>,
    /// Results the agent did not receive, for the person.
    pub late: Vec<LateResult>,
    /// The cleanup report so far (Draining) or as sealed (Closed).
    pub cleanup_report: Vec<String>,
    /// Commit proposals, newest last (AG-015).
    pub commits: Vec<crate::agent_vcs::CommitProposal>,
    /// HTTP requests the agent asked to send, as approved (AG-017).
    pub http: Vec<crate::agent_http::HttpApproval>,
    /// Builds the agent asked for, as approved (AG-020).
    pub build_approvals: Vec<crate::agent_builds::BuildApproval>,
}

/// The agent session subsystem.
// Admission, acquisition and the ledger are reached only from tests until
// AG-004 routes agent calls through them.
#[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
#[derive(Debug)]
pub(crate) struct AgentSessions {
    sessions: Vec<AgentSession>,
    next_id: u64,
    next_in_flight: u64,
    audit_dir: PathBuf,
    /// Where each session's temporary folder lives
    /// (`<config>/agent-temp/<id>`); cleanup deletes only inside it.
    temp_base: PathBuf,
    audit_session_limit: usize,
    audit_aggregate_limit: usize,
    /// Problems writing audit files, for the person.
    pub(crate) audit_problems: Vec<String>,
    /// The run configuration revision last compared with the charters.
    seen_config_revision: u64,
    /// Agent breakpoints kept in debug sessions handed to the person by a
    /// takeover (until those sessions end).
    pub(crate) kept: Vec<crate::agent_debug::KeptBreakpoints>,
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Whether an admitted call counts against the state-changing budget and
/// is refused while the session is paused. A query (reading the results
/// of a run, a capture or an exchange) changes nothing, even under a class
/// that can (`tests.run` for its results); everything else follows its
/// class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    /// A read under the class: never state-changing.
    Reads,
    /// As the class says.
    OfClass,
}

impl Effect {
    pub(crate) fn of(request: &crate::access::Request<'_>) -> Self {
        match request.class {
            ide_contracts::wire::AccessClass::Query(_) => Effect::Reads,
            _ => Effect::OfClass,
        }
    }

    fn changes(self, class: Option<OperationClass>) -> bool {
        self == Effect::OfClass && class.is_some_and(OperationClass::changes_state)
    }
}

// Admission, acquisition and the ledger are reached only from tests until
// AG-004 routes agent calls through them.
#[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
impl AgentSessions {
    pub(crate) fn new(audit_dir: PathBuf) -> Self {
        Self {
            sessions: Vec::new(),
            next_id: 1,
            next_in_flight: 1,
            temp_base: audit_dir.with_file_name(TEMP_DIR),
            audit_dir,
            audit_session_limit: AUDIT_SESSION_BYTES,
            audit_aggregate_limit: AUDIT_AGGREGATE_BYTES,
            audit_problems: Vec::new(),
            seen_config_revision: 0,
            kept: Vec::new(),
        }
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn set_audit_limits(&mut self, session: usize, aggregate: usize) {
        self.audit_session_limit = session;
        self.audit_aggregate_limit = aggregate;
    }

    fn live(&self) -> impl Iterator<Item = &AgentSession> {
        self.sessions.iter().filter(|s| !s.state.is_closed())
    }

    fn get(&mut self, id: AgentSessionId) -> Option<&mut AgentSession> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }

    /// A live session's charter.
    pub(crate) fn charter_of(&self, id: AgentSessionId) -> Option<&Charter> {
        self.live().find(|s| s.id == id).map(|s| &s.charter)
    }

    /// A live session's inspection state.
    pub(crate) fn observe_state(
        &self,
        id: AgentSessionId,
    ) -> Option<&crate::agent_observe::ObserveState> {
        self.sessions
            .iter()
            .find(|s| s.id == id && !s.state.is_closed())
            .map(|s| &s.observe)
    }

    /// When session `id` began (evidence times are measured from it).
    pub(crate) fn started_of(&self, id: AgentSessionId) -> Option<Instant> {
        self.sessions
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.expires - s.charter.budgets.expiry())
    }

    pub(crate) fn observe_state_mut(
        &mut self,
        id: AgentSessionId,
    ) -> Option<&mut crate::agent_observe::ObserveState> {
        self.sessions
            .iter_mut()
            .find(|s| s.id == id && !s.state.is_closed())
            .map(|s| &mut s.observe)
    }

    /// Some session can act (active or paused): the agent tools exist.
    pub(crate) fn any_active(&self) -> bool {
        self.sessions.iter().any(|s| {
            matches!(
                s.state,
                AgentSessionState::Active | AgentSessionState::Paused { .. }
            )
        })
    }

    /// Every operation awaiting its effect, over the sessions not closed.
    /// Every live session's captures (AG-014).
    pub(crate) fn captures_all(&self) -> Vec<(AgentSessionId, crate::agent_inspect::AgentCapture)> {
        self.live()
            .flat_map(|s| s.observe.captures.iter().map(|c| (s.id, c.clone())))
            .collect()
    }

    pub(crate) fn awaiting_all(&self) -> Vec<(AgentSessionId, crate::agent_observe::Awaiting)> {
        self.live()
            .flat_map(|s| s.observe.awaiting.iter().map(|w| (s.id, w.clone())))
            .collect()
    }

    /// A live session's breakpoint layer.
    pub(crate) fn layer(&self, id: AgentSessionId) -> Option<&crate::agent_debug::BreakpointLayer> {
        self.live().find(|s| s.id == id).map(|s| &s.breakpoints)
    }

    pub(crate) fn layer_mut(
        &mut self,
        id: AgentSessionId,
    ) -> Option<&mut crate::agent_debug::BreakpointLayer> {
        self.sessions
            .iter_mut()
            .find(|s| s.id == id && !s.state.is_closed())
            .map(|s| &mut s.breakpoints)
    }

    pub(crate) fn view(&self, id: AgentSessionId, now: Instant) -> Option<AgentSessionView> {
        let s = self.sessions.iter().find(|s| s.id == id)?;
        Some(AgentSessionView {
            id: s.id,
            charter: s.charter.clone(),
            state: s.state.clone(),
            generation: s.generation,
            remaining: s.expires.saturating_duration_since(now),
            counters: s.counters.clone(),
            ledger: s.ledger.clone(),
            in_flight: s.in_flight.clone(),
            audit: s.audit.clone(),
            late: s.late.clone(),
            cleanup_report: s
                .cleanup
                .as_ref()
                .map_or_else(|| s.report.clone(), |c| c.report.clone()),
            commits: s.commits.clone(),
            http: s.http.approvals.clone(),
            build_approvals: s.builds.approvals.clone(),
        })
    }

    /// Session `id`'s HTTP state, live or closed.
    #[cfg(feature = "testing")]
    pub(crate) fn http_ref(&self, id: AgentSessionId) -> Option<&crate::agent_http::SessionHttp> {
        self.sessions.iter().find(|s| s.id == id).map(|s| &s.http)
    }

    pub(crate) fn http_mut(
        &mut self,
        id: AgentSessionId,
    ) -> Option<&mut crate::agent_http::SessionHttp> {
        self.sessions
            .iter_mut()
            .find(|s| s.id == id)
            .map(|s| &mut s.http)
    }

    /// Whether a session is not closed.
    pub(crate) fn any_live(&self) -> bool {
        self.live().next().is_some()
    }

    /// Session `id`'s builds, live or closed.
    pub(crate) fn builds_of(
        &self,
        id: AgentSessionId,
    ) -> Option<&crate::agent_builds::SessionBuilds> {
        self.sessions.iter().find(|s| s.id == id).map(|s| &s.builds)
    }

    pub(crate) fn builds_mut(
        &mut self,
        id: AgentSessionId,
    ) -> Option<&mut crate::agent_builds::SessionBuilds> {
        self.sessions
            .iter_mut()
            .find(|s| s.id == id)
            .map(|s| &mut s.builds)
    }

    /// Every session's builds.
    pub(crate) fn all_builds(
        &self,
    ) -> impl Iterator<Item = (AgentSessionId, &crate::agent_builds::SessionBuilds)> {
        self.sessions.iter().map(|s| (s.id, &s.builds))
    }

    /// Session `id`'s commit proposals, live or closed.
    pub(crate) fn commits_mut(
        &mut self,
        id: AgentSessionId,
    ) -> Option<&mut Vec<crate::agent_vcs::CommitProposal>> {
        self.sessions
            .iter_mut()
            .find(|s| s.id == id)
            .map(|s| &mut s.commits)
    }

    pub(crate) fn ids(&self) -> Vec<AgentSessionId> {
        self.sessions.iter().map(|s| s.id).collect()
    }

    /// Approve a charter: a new Active session at generation 1.
    pub(crate) fn approve(
        &mut self,
        cx: &mut Cx<'_>,
        draft: CharterDraft,
    ) -> Result<AgentSessionId, AgentRefusal> {
        if self.live().count() >= MAX_LIVE_AGENT_SESSIONS {
            return Err(AgentRefusal::Aggregate(BudgetKind::Sessions));
        }
        let charter = Charter::approve(draft);
        let id = AgentSessionId(self.next_id);
        self.next_id += 1;
        let mut session = AgentSession {
            id,
            expires: cx.now + charter.budgets.expiry(),
            charter,
            state: AgentSessionState::Requested,
            generation: 0,
            counters: Counters::default(),
            recent_refusals: VecDeque::new(),
            ledger: Vec::new(),
            in_flight: Vec::new(),
            audit: Vec::new(),
            audit_bytes: 0,
            started_ms: unix_ms(),
            late: Vec::new(),
            cleanup: None,
            report: Vec::new(),
            breakpoints: Default::default(),
            observe: Default::default(),
            commits: Vec::new(),
            http: Default::default(),
            builds: Default::default(),
        };
        let fingerprint = session.charter.fingerprint;
        session.transition(&Transition::Approve);
        self.sessions.push(session);
        self.record(
            id,
            "charter approved",
            None,
            vec![format!("fingerprint {fingerprint:016x}")],
            AuditOutcome::Transition("Active".into()),
        );
        self.trim_closed();
        cx.mark(Invalidation::AgentSessions);
        Ok(id)
    }

    /// Move a session through the lifecycle; the generation goes up.
    pub(crate) fn transition(
        &mut self,
        cx: &mut Cx<'_>,
        id: AgentSessionId,
        event: Transition,
    ) -> Result<(), AgentRefusal> {
        let session = self.get(id).ok_or(AgentRefusal::NoSession)?;
        if !session.transition(&event) {
            return Err(AgentRefusal::NotActive(session.state.clone()));
        }
        let state = format!("{:?}", session.state);
        cx.mark(Invalidation::AgentSessions);
        self.record(
            id,
            "transition",
            None,
            Vec::new(),
            AuditOutcome::Transition(state),
        );
        if matches!(event, Transition::CleanupDone) {
            self.persist(id);
        }
        Ok(())
    }

    /// End a session (Draining); cleanup closes it ([`Ide::agent_cleanup_tick`]).
    /// With nothing owned and nothing in flight, it closes at once.
    pub(crate) fn end(&mut self, cx: &mut Cx<'_>, id: AgentSessionId, reason: EndReason) {
        if self.transition(cx, id, Transition::End(reason)).is_err() {
            return;
        }
        let now = cx.now;
        let Some(s) = self.get(id) else { return };
        // A takeover's report so far carries on into the cleanup report.
        s.cleanup = Some(Cleanup {
            started: now,
            stopping: Vec::new(),
            forced: None,
            report: std::mem::take(&mut s.report),
        });
        if s.ledger.is_empty() && s.in_flight.is_empty() {
            self.finish_cleanup(cx, id);
        }
    }

    /// Admit one agent operation of `class`, issued under `generation`,
    /// for the run's current `route`, and account for it. Bounded
    /// bookkeeping only.
    pub(crate) fn admit(
        &mut self,
        cx: &mut Cx<'_>,
        id: AgentSessionId,
        generation: u64,
        class: OperationClass,
        route: &RouteBinding,
        operation: &str,
    ) -> Result<(), AgentRefusal> {
        let now = cx.now;
        let session = self.get(id).ok_or(AgentRefusal::NoSession)?;
        // Bookkeeping only: what it acts on is checked where it is known
        // (the access check, `Ide::agent_call`).
        let verdict = session.decide(
            generation,
            Some(class),
            Effect::OfClass,
            route,
            Ownership::Unchecked,
            now,
        );
        self.account(cx, id, Some(class), Effect::OfClass, operation, verdict)
    }

    /// The charter's decision on one call, without changing anything (the
    /// access check calls this). `run`, `provider` and `model` are the
    /// agent caller the host built; `target`, when given, must be owned.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn evaluate(
        &self,
        binding: ide_contracts::AgentBinding,
        caller: (u64, &str, &str, &str),
        class: Option<OperationClass>,
        effect: Effect,
        target: Option<&OwnedResource>,
        open: &[crate::workspace::Workspace],
        now: Instant,
    ) -> Result<&Charter, (AgentRefusal, Option<EndReason>)> {
        let (run, provider, model, endpoint) = caller;
        let session = self
            .sessions
            .iter()
            .find(|s| s.id == binding.session)
            .ok_or((AgentRefusal::NoSession, None))?;
        if session.charter.run != run {
            return Err((AgentRefusal::WrongRun, None));
        }
        let route = RouteBinding {
            provider: provider.to_owned(),
            model: model.to_owned(),
            // The endpoint the host attached to this call (ADR 0102 F7),
            // never the charter's own.
            endpoint: endpoint.to_owned(),
        };
        session.decide(
            binding.generation,
            class,
            effect,
            &route,
            Ownership::Of(target),
            now,
        )?;
        // Every chartered folder still open at the epoch it was approved
        // at (the hooks end the session too; this holds on its own).
        for (root, epoch) in &session.charter.roots {
            let why = match open.iter().find(|w| w.id() == *root) {
                None => Revocation::RootClosed,
                Some(w) if w.epoch() != *epoch => Revocation::PermissionEpoch,
                Some(_) => continue,
            };
            return Err((
                AgentRefusal::NotActive(session.state.clone()),
                Some(EndReason::Revoked(why)),
            ));
        }
        Ok(&session.charter)
    }

    /// Whether `run` has a session that is not closed (a call of that run
    /// without the session in its context lost it).
    pub(crate) fn has_live_run(&self, run: u64) -> bool {
        self.live().any(|s| s.charter.run == run)
    }

    /// Count an admitted call, or a refusal (ending the session where the
    /// refusal or a flood says so), and audit it.
    pub(crate) fn account(
        &mut self,
        cx: &mut Cx<'_>,
        id: AgentSessionId,
        class: Option<OperationClass>,
        effect: Effect,
        operation: &str,
        verdict: Result<(), (AgentRefusal, Option<EndReason>)>,
    ) -> Result<(), AgentRefusal> {
        let now = cx.now;
        let audit_full = self.audit_full(id);
        let session = self.get(id).ok_or(AgentRefusal::NoSession)?;
        match verdict {
            Ok(()) => {
                session.counters.operations += 1;
                if effect.changes(class) {
                    session.counters.state_changing += 1;
                }
                if audit_full {
                    self.pause_for_audit(cx, id);
                    return Err(AgentRefusal::AuditFull);
                }
                self.record(id, operation, class, Vec::new(), AuditOutcome::Admitted);
                Ok(())
            }
            // Another run's forged context never counts against this one.
            Err((AgentRefusal::WrongRun, _)) => Err(AgentRefusal::WrongRun),
            Err((refusal, end)) => {
                let flood = session.refused(now);
                let outcome = match refusal {
                    AgentRefusal::Stale { .. } => AuditOutcome::Stale,
                    AgentRefusal::Cancelled => AuditOutcome::Cancelled,
                    ref other => AuditOutcome::Refused(other.to_string()),
                };
                if !audit_full {
                    self.record(id, operation, class, Vec::new(), outcome);
                }
                if let Some(reason) = end {
                    self.end(cx, id, reason);
                } else if flood {
                    self.end(cx, id, EndReason::RefusalFlood);
                }
                cx.mark(Invalidation::AgentSessions);
                Err(refusal)
            }
        }
    }

    /// Count a resource against this session's and the aggregate budgets.
    /// Running out refuses this acquisition only.
    pub(crate) fn acquire(
        &mut self,
        id: AgentSessionId,
        what: Acquire,
    ) -> Result<(), AgentRefusal> {
        let totals = self.totals();
        let session = self.get(id).ok_or(AgentRefusal::NoSession)?;
        let b = session.charter.budgets;
        let c = &mut session.counters;
        match what {
            Acquire::DebugSession => {
                if totals.debug_sessions >= MAX_AGENT_DEBUG_SESSIONS {
                    return Err(AgentRefusal::Aggregate(BudgetKind::DebugSessions));
                }
                c.debug_sessions += 1;
            }
            Acquire::Breakpoint => {
                if c.breakpoints >= b.breakpoints {
                    return Err(AgentRefusal::Budget(BudgetKind::Breakpoints));
                }
                c.breakpoints += 1;
            }
            Acquire::Launch => {
                if c.launches >= b.launches {
                    return Err(AgentRefusal::Budget(BudgetKind::Launches));
                }
                c.launches += 1;
            }
            Acquire::Stop => {
                if c.stops >= b.stops {
                    return Err(AgentRefusal::Budget(BudgetKind::Stops));
                }
                c.stops += 1;
            }
            Acquire::Process => {
                if totals.processes >= MAX_AGENT_PROCESSES {
                    return Err(AgentRefusal::Aggregate(BudgetKind::Processes));
                }
                c.processes += 1;
            }
            Acquire::Output(bytes) => {
                if bytes > b.output_bytes_per_call {
                    return Err(AgentRefusal::Budget(BudgetKind::OutputPerCall));
                }
                if c.output_bytes.saturating_add(bytes) > b.output_bytes {
                    return Err(AgentRefusal::Budget(BudgetKind::Output));
                }
                if totals.output_bytes.saturating_add(bytes) > MAX_AGGREGATE_OUTPUT {
                    return Err(AgentRefusal::Aggregate(BudgetKind::Output));
                }
                c.output_bytes += bytes;
            }
        }
        Ok(())
    }

    /// A counted live resource ended (debug session, breakpoint, process).
    pub(crate) fn release(&mut self, id: AgentSessionId, what: Acquire) {
        if let Some(session) = self.get(id) {
            let c = &mut session.counters;
            match what {
                Acquire::DebugSession => c.debug_sessions = c.debug_sessions.saturating_sub(1),
                Acquire::Breakpoint => c.breakpoints = c.breakpoints.saturating_sub(1),
                Acquire::Process => c.processes = c.processes.saturating_sub(1),
                Acquire::Launch | Acquire::Stop | Acquire::Output(_) => {}
            }
        }
    }

    fn totals(&self) -> Counters {
        let mut t = Counters::default();
        for s in self.live() {
            t.debug_sessions += s.counters.debug_sessions;
            t.processes += s.counters.processes;
            t.output_bytes += s.counters.output_bytes;
        }
        t
    }

    /// Record a resource the session created (bounded).
    pub(crate) fn own(
        &mut self,
        id: AgentSessionId,
        resource: OwnedResource,
    ) -> Result<(), AgentRefusal> {
        let session = self.get(id).ok_or(AgentRefusal::NoSession)?;
        if session.ledger.len() >= MAX_LEDGER {
            return Err(AgentRefusal::Budget(BudgetKind::Sessions));
        }
        if !session.ledger.contains(&resource) {
            session.ledger.push(resource);
        }
        Ok(())
    }

    pub(crate) fn disown(&mut self, id: AgentSessionId, resource: &OwnedResource) {
        if let Some(session) = self.get(id) {
            session.ledger.retain(|r| r != resource);
        }
    }

    /// Note an operation dispatched; at most one state-changing operation
    /// in flight per session, and bounded totals.
    pub(crate) fn dispatched(
        &mut self,
        id: AgentSessionId,
        class: OperationClass,
        operation: &str,
        now: Instant,
    ) -> Result<u64, AgentRefusal> {
        let total: usize = self.live().map(|s| s.in_flight.len()).sum();
        let token = self.next_in_flight;
        let session = self.get(id).ok_or(AgentRefusal::NoSession)?;
        if class.changes_state() && session.in_flight.iter().any(|f| f.class.changes_state()) {
            return Err(AgentRefusal::Budget(BudgetKind::StateChangingInFlight));
        }
        if session.in_flight.len() >= MAX_IN_FLIGHT {
            return Err(AgentRefusal::Budget(BudgetKind::InFlight));
        }
        if total >= MAX_IN_FLIGHT_TOTAL {
            return Err(AgentRefusal::Aggregate(BudgetKind::InFlight));
        }
        session.in_flight.push(InFlight {
            id: token,
            class,
            operation: operation.to_owned(),
            generation: session.generation,
            dispatched: now,
        });
        self.next_in_flight += 1;
        Ok(token)
    }

    /// The outcome of a dispatched operation is known (or reconciled).
    pub(crate) fn settled(&mut self, id: AgentSessionId, token: u64) {
        if let Some(session) = self.get(id) {
            session.in_flight.retain(|f| f.id != token);
        }
    }

    /// The answer to dispatched operation `token` arrived. It goes to the
    /// agent only when the session can still receive it at the generation
    /// it was dispatched under; otherwise it is dropped, recorded in the
    /// audit, and listed for the person (a state-changing one may have had
    /// its effect). Returns whether to deliver it.
    pub(crate) fn result_arrived(
        &mut self,
        cx: &mut Cx<'_>,
        id: AgentSessionId,
        token: u64,
    ) -> bool {
        let Some(session) = self.get(id) else {
            return false;
        };
        let Some(i) = session.in_flight.iter().position(|f| f.id == token) else {
            return false;
        };
        let op = session.in_flight.remove(i);
        let receiving = match &session.state {
            AgentSessionState::Active => true,
            AgentSessionState::Paused {
                keep_reading: true, ..
            } => !op.class.changes_state(),
            _ => false,
        };
        if receiving && op.generation == session.generation {
            return true;
        }
        session.note_late(&op, false);
        self.record(
            id,
            &op.operation,
            Some(op.class),
            vec![format!(
                "late result of generation {}: not delivered",
                op.generation
            )],
            AuditOutcome::Stale,
        );
        cx.mark(Invalidation::AgentSessions);
        false
    }

    // ---- cleanup (specification section 7.2) -------------------------------

    /// The session's own temporary folder; cleanup deletes nothing else.
    pub(crate) fn temp_folder(&self, id: AgentSessionId) -> PathBuf {
        self.temp_base.join(id.0.to_string())
    }

    /// Sessions being cleaned up.
    pub(crate) fn draining(&self) -> Vec<AgentSessionId> {
        self.sessions
            .iter()
            .filter(|s| matches!(s.state, AgentSessionState::Draining(_)))
            .map(|s| s.id)
            .collect()
    }

    /// Debug sessions in the ledgers of sessions not being cleaned up (to
    /// notice ones that ended on their own).
    pub(crate) fn live_debug_entries(&self) -> Vec<(AgentSessionId, u64)> {
        self.live()
            .filter(|s| !matches!(s.state, AgentSessionState::Draining(_)))
            .flat_map(|s| {
                s.ledger.iter().filter_map(move |r| match r {
                    OwnedResource::DebugSession(d) => Some((s.id, *d)),
                    _ => None,
                })
            })
            .collect()
    }

    pub(crate) fn ledger_of(&self, id: AgentSessionId) -> Vec<OwnedResource> {
        self.sessions
            .iter()
            .find(|s| s.id == id)
            .map_or_else(Vec::new, |s| s.ledger.clone())
    }

    /// Cleanup's progress: (started, debug sessions asked to stop, forced
    /// at, operations still in flight).
    pub(crate) fn cleanup_state(
        &self,
        id: AgentSessionId,
    ) -> Option<(Instant, Vec<u64>, Option<Instant>, usize)> {
        let s = self.sessions.iter().find(|s| s.id == id)?;
        let c = s.cleanup.as_ref()?;
        Some((c.started, c.stopping.clone(), c.forced, s.in_flight.len()))
    }

    pub(crate) fn cleanup_stopping(&mut self, id: AgentSessionId, debug: u64) {
        if let Some(c) = self.get(id).and_then(|s| s.cleanup.as_mut())
            && !c.stopping.contains(&debug)
        {
            c.stopping.push(debug);
        }
    }

    pub(crate) fn cleanup_forced(&mut self, id: AgentSessionId, now: Instant) {
        if let Some(c) = self.get(id).and_then(|s| s.cleanup.as_mut()) {
            c.forced = Some(now);
        }
    }

    /// Add a line to the session's cleanup (or takeover) report (bounded).
    pub(crate) fn report(&mut self, id: AgentSessionId, line: String) {
        let Some(s) = self.get(id) else { return };
        let report = match s.cleanup.as_mut() {
            Some(c) => &mut c.report,
            None => &mut s.report,
        };
        match report.len().cmp(&MAX_CLEANUP_REPORT) {
            std::cmp::Ordering::Less => report.push(line),
            std::cmp::Ordering::Equal => report.push("(more lines left out)".into()),
            std::cmp::Ordering::Greater => {}
        }
    }

    /// Settle what is still in flight as "outcome unknown" (cleanup's
    /// deadline passed): listed for the person, never delivered.
    pub(crate) fn settle_unknown(&mut self, id: AgentSessionId) {
        let Some(s) = self.get(id) else { return };
        let ops = std::mem::take(&mut s.in_flight);
        for op in &ops {
            s.note_late(op, true);
        }
        for op in ops {
            let effect = if op.class.changes_state() {
                "; its effect may have happened"
            } else {
                ""
            };
            self.report(
                id,
                format!("{} (in flight): outcome unknown{effect}", op.operation),
            );
        }
    }

    /// Seal the cleanup report into the audit and close the session.
    pub(crate) fn finish_cleanup(&mut self, cx: &mut Cx<'_>, id: AgentSessionId) {
        let Some(s) = self.get(id) else { return };
        let Some(cleanup) = s.cleanup.take() else {
            return;
        };
        let mut report = cleanup.report;
        if report.is_empty() {
            report.push("nothing to clean up".into());
        }
        s.report = report.clone();
        self.record(
            id,
            "cleanup report",
            None,
            report,
            AuditOutcome::Transition("cleanup done".into()),
        );
        let _ = self.transition(cx, id, Transition::CleanupDone);
        self.trim_closed();
    }

    // ---- revocation -------------------------------------------------------

    /// Sessions whose charter names a root whose epoch moved, or that is no
    /// longer open, end.
    pub(crate) fn check_roots(&mut self, cx: &mut Cx<'_>) {
        let open: Vec<(RootId, u64)> = cx
            .access
            .roots
            .iter()
            .map(|r| (r.id(), r.epoch()))
            .collect();
        let doomed: Vec<(AgentSessionId, Revocation)> = self
            .live()
            .filter(|s| !matches!(s.state, AgentSessionState::Draining(_)))
            .filter_map(|s| {
                s.charter.roots.iter().find_map(|(root, epoch)| {
                    match open.iter().find(|(id, _)| id == root) {
                        None => Some((s.id, Revocation::RootClosed)),
                        Some((_, now)) if now != epoch => Some((s.id, Revocation::PermissionEpoch)),
                        Some(_) => None,
                    }
                })
            })
            .collect();
        for (id, why) in doomed {
            self.end(cx, id, EndReason::Revoked(why));
        }
    }

    /// A configuration changed: the charter entries that named it at
    /// another fingerprint are withdrawn (that entry only), and the
    /// generation goes up.
    pub(crate) fn configuration_changed(
        &mut self,
        cx: &mut Cx<'_>,
        config: &str,
        fingerprint: Option<u64>,
    ) {
        let mut changed = Vec::new();
        for s in self.sessions.iter_mut().filter(|s| !s.state.is_closed()) {
            let before = s.charter.configurations.len();
            s.charter
                .configurations
                .retain(|c| c.id != config || Some(c.fingerprint) == fingerprint);
            if s.charter.configurations.len() != before {
                s.generation += 1;
                changed.push(s.id);
            }
        }
        for id in changed {
            self.record(
                id,
                "configuration withdrawn",
                None,
                vec![config.to_owned()],
                AuditOutcome::Transition("charter narrowed".into()),
            );
            cx.mark(Invalidation::AgentSessions);
        }
    }

    /// End every live session (AI switched off, shutdown).
    pub(crate) fn end_all(&mut self, cx: &mut Cx<'_>, reason: EndReason) {
        let ids: Vec<AgentSessionId> = self
            .live()
            .filter(|s| !matches!(s.state, AgentSessionState::Draining(_)))
            .map(|s| s.id)
            .collect();
        for id in ids {
            self.end(cx, id, reason.clone());
        }
    }

    // ---- audit -------------------------------------------------------------

    fn audit_total(&self) -> usize {
        self.live().map(|s| s.audit_bytes).sum()
    }

    fn audit_full(&self, id: AgentSessionId) -> bool {
        let Some(s) = self.sessions.iter().find(|s| s.id == id) else {
            return false;
        };
        s.audit_bytes >= self.audit_session_limit
            || self.audit_total() >= self.audit_aggregate_limit
    }

    fn pause_for_audit(&mut self, cx: &mut Cx<'_>, id: AgentSessionId) {
        if let Some(s) = self.get(id)
            && s.transition(&Transition::Interrupt {
                keep_reading: false,
                why: "the audit is full".into(),
            })
        {
            cx.mark(Invalidation::AgentSessions);
        }
    }

    fn record(
        &mut self,
        id: AgentSessionId,
        operation: &str,
        class: Option<OperationClass>,
        targets: Vec<String>,
        outcome: AuditOutcome,
    ) {
        let Some(s) = self.get(id) else { return };
        let record = AuditRecord {
            at_ms: unix_ms(),
            generation: s.generation,
            kind: AuditKind::Metadata,
            operation: operation.chars().take(200).collect(),
            class,
            targets,
            outcome,
            operations_used: s.counters.operations,
            value_bytes: None,
            value_hash: None,
        };
        let bytes = serde_json::to_vec(&record).map_or(256, |v| v.len());
        s.audit_bytes += bytes;
        s.audit.push(record);
    }

    /// Seal a closed session's audit into private per-user storage, then
    /// prune by age, count and size (owner decision D6).
    /// A session's audit as JSON (format 1): the charter, its state and
    /// the records, each labelled metadata or runtime evidence.
    fn audit_json(&self, id: AgentSessionId) -> Option<std::io::Result<Vec<u8>>> {
        let s = self.sessions.iter().find(|s| s.id == id)?;
        #[derive(Serialize)]
        struct File<'a> {
            format: u32,
            session: AgentSessionId,
            started_ms: u64,
            charter: &'a Charter,
            state: &'a AgentSessionState,
            records: &'a [AuditRecord],
        }
        let file = File {
            format: 1,
            session: s.id,
            started_ms: s.started_ms,
            charter: &s.charter,
            state: &s.state,
            records: &s.audit,
        };
        Some(serde_json::to_vec_pretty(&file).map_err(std::io::Error::other))
    }

    fn persist(&mut self, id: AgentSessionId) {
        let Some(s) = self.sessions.iter().find(|s| s.id == id) else {
            return;
        };
        let name = format!("{}-{}.json", s.started_ms, s.id.0);
        let path = self.audit_dir.join(name);
        let Some(json) = self.audit_json(id) else {
            return;
        };
        let written = json.and_then(|bytes| write_private(&path, &bytes));
        if let Err(err) = written {
            self.audit_problems
                .push(format!("The agent session audit could not be saved: {err}"));
            self.audit_problems.truncate(16);
        }
        prune_audit(&self.audit_dir, SystemTime::now());
    }

    fn trim_closed(&mut self) {
        while self.sessions.iter().filter(|s| s.state.is_closed()).count()
            > MAX_CLOSED_AGENT_SESSIONS
        {
            if let Some(i) = self.sessions.iter().position(|s| s.state.is_closed()) {
                self.sessions.remove(i);
            }
        }
    }
}

// Admission, acquisition and the ledger are reached only from tests until
// AG-004 routes agent calls through them.
#[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
impl AgentSession {
    /// Apply `event`; bump the generation. `false` if it does not apply.
    fn transition(&mut self, event: &Transition) -> bool {
        match next_state(&self.state, event) {
            Some(next) => {
                self.state = next;
                self.generation += 1;
                if self.state.is_closed() {
                    self.builds.close();
                }
                true
            }
            None => false,
        }
    }

    /// The admission decision; on refusal, whether it also ends the
    /// session.
    fn decide(
        &self,
        generation: u64,
        class: Option<OperationClass>,
        effect: Effect,
        route: &RouteBinding,
        ownership: Ownership<'_>,
        now: Instant,
    ) -> Result<(), (AgentRefusal, Option<EndReason>)> {
        if generation != self.generation {
            return Err((
                AgentRefusal::Stale {
                    seen: generation,
                    current: self.generation,
                },
                None,
            ));
        }
        let changes = effect.changes(class);
        match &self.state {
            AgentSessionState::Active => {}
            AgentSessionState::Paused {
                keep_reading: true, ..
            } if !changes => {}
            other => return Err((AgentRefusal::NotActive(other.clone()), None)),
        }
        if now >= self.expires {
            return Err((AgentRefusal::Expired, Some(EndReason::Expired)));
        }
        if *route != self.charter.route {
            return Err((
                AgentRefusal::NotActive(self.state.clone()),
                Some(EndReason::Revoked(Revocation::RouteChanged)),
            ));
        }
        if let Some(class) = class {
            if !self.charter.classes.contains(&class) {
                return Err((AgentRefusal::NotChartered(class), None));
            }
            match ownership {
                Ownership::Of(Some(target)) if !self.ledger.contains(target) => {
                    return Err((AgentRefusal::NotOwned, None));
                }
                Ownership::Of(None) if needs_owned_target(class) => {
                    return Err((AgentRefusal::NotOwned, None));
                }
                _ => {}
            }
        }
        let b = &self.charter.budgets;
        if self.counters.operations >= b.operations {
            return Err((
                AgentRefusal::Budget(BudgetKind::Operations),
                Some(EndReason::BudgetExhausted(BudgetKind::Operations)),
            ));
        }
        if changes && self.counters.state_changing >= b.state_changing {
            return Err((
                AgentRefusal::Budget(BudgetKind::StateChanging),
                Some(EndReason::BudgetExhausted(BudgetKind::StateChanging)),
            ));
        }
        Ok(())
    }

    fn note_late(&mut self, op: &InFlight, unknown: bool) {
        if self.late.len() >= MAX_LATE_RESULTS {
            self.late.remove(0);
        }
        self.late.push(LateResult {
            operation: op.operation.clone(),
            class: op.class,
            generation: op.generation,
            unknown,
            effect_possible: op.class.changes_state(),
        });
    }

    /// Count a refusal; `true` when refusals flood (end the session).
    fn refused(&mut self, now: Instant) -> bool {
        self.counters.refusals += 1;
        self.recent_refusals.push_back(now);
        while self
            .recent_refusals
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
        {
            self.recent_refusals.pop_front();
        }
        while self.recent_refusals.len() > MAX_REFUSALS_PER_MINUTE + 1 {
            self.recent_refusals.pop_front();
        }
        self.counters.refusals > MAX_REFUSALS
            || self.recent_refusals.len() > MAX_REFUSALS_PER_MINUTE
    }
}

impl Subsystem for AgentSessions {
    /// A session past its expiry ends (monotonic clock only).
    fn poll(&mut self, cx: &mut Cx<'_>) {
        let now = cx.now;
        let expired: Vec<AgentSessionId> = self
            .live()
            .filter(|s| !matches!(s.state, AgentSessionState::Draining(_)))
            .filter(|s| now >= s.expires)
            .map(|s| s.id)
            .collect();
        for id in expired {
            self.end(cx, id, EndReason::Expired);
        }
    }

    fn permission_changed(&mut self, cx: &mut Cx<'_>) {
        self.check_roots(cx);
    }

    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        self.check_roots(cx);
    }
}

/// How deep compound components and `before` steps are followed when
/// fingerprinting (configurations refusing deeper nesting are refused at
/// start anyway).
const FINGERPRINT_DEPTH: usize = 4;

impl Ide {
    /// A configuration's effective fingerprint (ADR 0063, AG-004): what
    /// would actually run, not only what the file says. It covers the
    /// configuration with this platform's overrides applied (environment
    /// names and secret names, never secret values), its project's own
    /// variables, its scope and folder,
    /// the folder's execution target, the toolchain its requirement
    /// resolves to now, and the same for every compound component and
    /// `before` configuration. `None` when it does not exist.
    pub fn effective_configuration_fingerprint(&self, id: &str) -> Option<u64> {
        let entry = self.run_configuration(id)?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{:?}", entry.scope).hash(&mut h);
        entry.overrides_shared.hash(&mut h);
        self.hash_effective(&entry.config, &mut h, 0);
        Some(h.finish())
    }

    fn hash_effective(
        &self,
        config: &crate::runconfig::RunConfiguration,
        h: &mut std::collections::hash_map::DefaultHasher,
        depth: usize,
    ) {
        let config = config.for_platform(crate::runconfig::current_platform());
        serde_json::to_vec(&config).unwrap_or_default().hash(h);
        // The person's variables for its project reach it as well.
        if let Some(project) = &config.project {
            let set = self.project_environment(project);
            serde_json::to_vec(set).unwrap_or_default().hash(h);
        }
        match self.configuration_folder(&config) {
            Ok(folder) => {
                folder.hash(h);
                format!("{:?}", self.target_of(&folder)).hash(h);
            }
            Err(why) => why.hash(h),
        }
        if let Some(requirement) = &config.toolchain {
            match self.run_toolchain(requirement) {
                Ok((chosen, variables)) => {
                    chosen.hash(h);
                    for (name, value) in variables {
                        name.hash(h);
                        value.hash(h);
                    }
                }
                Err(why) => why.hash(h),
            }
        }
        if depth >= FINGERPRINT_DEPTH {
            return;
        }
        let nested = config
            .components
            .iter()
            .map(|c| c.configuration.as_str())
            .chain(config.before.iter().map(String::as_str));
        for id in nested {
            id.hash(h);
            if let Some(entry) = self.run_configuration(id) {
                self.hash_effective(&entry.config, h, depth + 1);
            }
        }
    }

    /// Immediately before an agent session executes configuration
    /// `config`: refused unless the charter still names it at the
    /// effective fingerprint it has now. A drifted entry is withdrawn
    /// (that entry only) and the generation goes up.
    pub fn agent_configuration_current(
        &mut self,
        id: AgentSessionId,
        config: &str,
    ) -> Result<(), AgentRefusal> {
        let now = self.effective_configuration_fingerprint(config);
        let approved = self
            .agent_session(id)
            .ok_or(AgentRefusal::NoSession)?
            .charter
            .configurations()
            .iter()
            .find(|c| c.id == config)
            .map(|c| c.fingerprint);
        match approved {
            None => Err(AgentRefusal::Denied(format!(
                "the charter does not name the configuration `{config}`"
            ))),
            Some(fingerprint) if Some(fingerprint) == now => Ok(()),
            Some(_) => {
                let owned = config.to_owned();
                self.with_agent_sessions(|a, cx| a.configuration_changed(cx, &owned, now));
                Err(AgentRefusal::Denied(format!(
                    "the configuration `{config}` changed since the charter was approved"
                )))
            }
        }
    }

    /// Run `step` on the agent session subsystem with its context; `None`
    /// when no session was ever approved.
    pub(crate) fn with_agent_sessions<R>(
        &mut self,
        step: impl FnOnce(&mut AgentSessions, &mut Cx<'_>) -> R,
    ) -> Option<R> {
        let crate::session::Parts {
            mut cx,
            agent_sessions,
            ..
        } = self.parts(Instant::now());
        agent_sessions.map(|a| step(a, &mut cx))
    }

    /// The charter dialog's draft for an agent's request: roots resolve to
    /// open folders at their current permission epoch, configurations to
    /// their fingerprints. What does not exist here is listed in
    /// `unknown`, never granted. Budgets are clamped to the maxima.
    pub fn agent_charter_draft(
        &self,
        run: u64,
        route: RouteBinding,
        request: &CharterRequest,
    ) -> Result<CharterDraft, String> {
        request.check()?;
        let mut unknown = Vec::new();
        let mut roots: Vec<(RootId, u64)> = Vec::new();
        for root in &request.roots {
            match self.roots().iter().find(|w| w.id().0 == root.0) {
                Some(w) if !roots.iter().any(|(id, _)| *id == w.id()) => {
                    roots.push((w.id(), w.epoch()));
                }
                Some(_) => {}
                None => unknown.push(format!("folder {}", root.0)),
            }
        }
        let mut configurations: Vec<ApprovedConfiguration> = Vec::new();
        for id in &request.configurations {
            match self.effective_configuration_fingerprint(id) {
                Some(fingerprint) if !configurations.iter().any(|c| &c.id == id) => {
                    configurations.push(ApprovedConfiguration {
                        id: id.clone(),
                        fingerprint,
                    });
                }
                Some(_) => {}
                None => unknown.push(format!("configuration {id}")),
            }
        }
        let mut classes = BTreeSet::new();
        for class in &request.classes {
            match OperationClass::parse(class) {
                Some(c) => {
                    classes.insert(c);
                }
                None => unknown.push(format!("operation class {class}")),
            }
        }
        // A project with a tests provider, or a test or suite discovery
        // found (AG-013); anything else is shown, never granted.
        let mut tests: Vec<String> = Vec::new();
        for test in &request.tests {
            if tests.contains(test) {
                continue;
            }
            if self.charter_test_known(test) {
                tests.push(test.clone());
            } else {
                unknown.push(format!("tests {test}"));
            }
        }
        Ok(CharterDraft {
            run,
            route,
            roots,
            configurations,
            tests,
            classes,
            budgets: request.budgets.unwrap_or_default().clamped(),
            purpose: request.purpose.chars().take(MAX_CHARTER_PURPOSE).collect(),
            record_values: false,
            include_conditional_breakpoints: false,
            unknown,
        })
    }

    /// The person approved `draft` in the charter dialog. Refused while AI
    /// is off, and when a folder it names closed or changed permission
    /// since the draft was made. The subsystem exists only from here on.
    pub fn approve_agent_charter(&mut self, draft: CharterDraft) -> Result<AgentSessionId, String> {
        // Like the request: only where agentic debugging is authorised
        // (Linux and Windows, 2026-12-22; never macOS; AG-011 review F6).
        if !crate::access::AGENT_DEBUG_AVAILABLE {
            return Err(UNAVAILABLE.into());
        }
        if !self.ai_enabled() {
            return Err("AI is switched off".into());
        }
        for (root, epoch) in &draft.roots {
            match self.roots().iter().find(|w| w.id() == *root) {
                Some(w) if w.epoch() == *epoch => {}
                Some(_) => {
                    return Err("a folder's permissions changed; review the charter again".into());
                }
                None => return Err("a folder in the charter is no longer open".into()),
            }
        }
        for c in &draft.configurations {
            let now = self.effective_configuration_fingerprint(&c.id);
            if now != Some(c.fingerprint) {
                return Err(format!(
                    "the configuration `{}` changed; review the charter again",
                    c.id
                ));
            }
        }
        // Approving the charter is the person's authorisation of its
        // folders: the run's ownership widens to them, unless another
        // writer holds an overlapping folder (AW-012).
        if let Some(run) = self
            .ai
            .as_deref()
            .and_then(|ai| ai.agent_run_of_tools(draft.run))
            && self
                .ai()
                .agent_slot(run)
                .is_some_and(|s| s.writes && s.live())
        {
            let folders: Vec<std::path::PathBuf> = draft
                .roots
                .iter()
                .filter_map(|(id, _)| self.roots().iter().find(|w| w.id() == *id))
                .map(|w| w.root().to_path_buf())
                .collect();
            self.agent_widen_scope(&crate::access::user(), run, &folders)?;
        }
        if self.agent_sessions.is_none() {
            let dir = self.config_paths().dir.join(AUDIT_DIR);
            let mut sessions = AgentSessions::new(dir);
            sessions.seen_config_revision = self.run_configs.revision;
            self.agent_sessions = Some(sessions);
        }
        let approved = self
            .with_agent_sessions(|a, cx| a.approve(cx, draft))
            .expect("created above")
            .map_err(|r| r.to_string());
        if let Ok(id) = &approved {
            self.agent_tests_baselines(*id);
        }
        self.agent_tools_sync();
        approved
    }

    /// Agent run `run` asks for an agent session (AG-010). The host builds
    /// the charter dialog's draft from the request, bound to the run's own
    /// tool caller and route; nothing in the request names the run. Only
    /// where agentic debugging is authorised (a compile-time fact, no
    /// setting). Refused
    /// while AI is off, for an ended run, and while the run already has a
    /// live session. A newer request replaces an unanswered one.
    pub fn agent_request_charter(
        &mut self,
        run: ide_ai::run::RunId,
        request: &CharterRequest,
    ) -> Result<(), String> {
        if !crate::access::AGENT_DEBUG_AVAILABLE {
            return Err(UNAVAILABLE.into());
        }
        if !self.ai_enabled() {
            return Err("AI is switched off".into());
        }
        let slot = self
            .ai()
            .agent_slot(run)
            .ok_or_else(|| format!("no agent run {}", run.0))?;
        if !slot.live() {
            return Err(format!("agent run {} has ended", run.0));
        }
        let tools_run = slot.agent.tools.run();
        let context = slot.agent.tools.context();
        let endpoint = context.route_endpoint().unwrap_or("").to_owned();
        let crate::access::Caller::Agent {
            provider, model, ..
        } = context.origin().clone()
        else {
            return Err("the run has no agent caller".into());
        };
        if self
            .agent_sessions
            .as_ref()
            .is_some_and(|a| a.has_live_run(tools_run))
        {
            return Err(format!("agent run {} already has an agent session", run.0));
        }
        let route = RouteBinding {
            provider,
            model,
            endpoint,
        };
        let draft = self.agent_charter_draft(tools_run, route, request)?;
        if let Some(slot) = self.ai_mut().agent_slot_mut(run) {
            slot.charter_request = Some(draft);
        }
        self.mark(Invalidation::Ai);
        Ok(())
    }

    /// The charter dialog's draft agent run `run` waits on, if any.
    pub fn agent_charter_request(&self, run: ide_ai::run::RunId) -> Option<&CharterDraft> {
        self.ai().agent_slot(run)?.charter_request.as_ref()
    }

    /// The person declined run `run`'s request: it is dropped, nothing is
    /// created.
    pub fn agent_decline_charter(&mut self, run: ide_ai::run::RunId) {
        if let Some(slot) = self.ai_mut().agent_slot_mut(run)
            && slot.charter_request.take().is_some()
        {
            self.mark(Invalidation::Ai);
        }
    }

    /// The person approved run `run`'s request as edited in `draft`. The
    /// draft's run and route stay the host's: the dialog cannot move a
    /// charter to another run. On success the run's tool calls are made in
    /// the new session.
    pub fn agent_approve_charter_request(
        &mut self,
        run: ide_ai::run::RunId,
        mut draft: CharterDraft,
    ) -> Result<AgentSessionId, String> {
        let asked = self
            .agent_charter_request(run)
            .cloned()
            .ok_or_else(|| format!("agent run {} has no request", run.0))?;
        draft.run = asked.run;
        draft.route = asked.route;
        // Only what the request offered and still exists can be granted.
        draft.roots.retain(|r| asked.roots.contains(r));
        draft
            .configurations
            .retain(|c| asked.configurations.contains(c));
        draft.tests.retain(|t| asked.tests.contains(t));
        draft.classes.retain(|c| asked.classes.contains(c));
        draft.unknown = asked.unknown;
        let id = self.approve_agent_charter(draft)?;
        if let Some(slot) = self.ai_mut().agent_slot_mut(run) {
            slot.charter_request = None;
        }
        self.mark(Invalidation::Ai);
        Ok(id)
    }

    /// Bind every agent run's tools to its live session at the session's
    /// current generation (or to none). Calls issued before a transition
    /// carry the older generation and are refused as stale.
    pub(crate) fn agent_bind_run_tools(&mut self) {
        let bindings: Vec<(u64, crate::access::AgentBinding)> = self
            .agent_sessions
            .as_ref()
            .map(|a| {
                a.sessions
                    .iter()
                    .filter(|s| {
                        !s.state.is_closed() && !matches!(s.state, AgentSessionState::Draining(_))
                    })
                    .map(|s| {
                        (
                            s.charter.run,
                            crate::access::AgentBinding {
                                session: s.id,
                                generation: s.generation,
                            },
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Skipped while the AI session is lent out; the next poll binds.
        let Some(ai) = self.ai.as_deref_mut() else {
            return;
        };
        for slot in ai.agent_slots_mut() {
            let run = slot.agent.tools.run();
            let binding = bindings.iter().find(|(r, _)| *r == run).map(|(_, b)| *b);
            if slot.agent.tools.agent_binding() != binding {
                slot.agent.tools.bind_agent_session(binding);
            }
        }
    }

    /// Every agent session still kept (live, then the last few closed).
    pub fn agent_sessions(&self) -> Vec<AgentSessionView> {
        let now = Instant::now();
        self.agent_sessions.as_ref().map_or_else(Vec::new, |a| {
            a.ids()
                .into_iter()
                .filter_map(|id| a.view(id, now))
                .collect()
        })
    }

    /// Every kept session's id and state, without copying audits: for
    /// views drawn often (the status bar indicator, editor marks).
    pub fn agent_session_states(&self) -> Vec<(AgentSessionId, AgentSessionState)> {
        self.agent_sessions.as_ref().map_or_else(Vec::new, |a| {
            a.sessions.iter().map(|s| (s.id, s.state.clone())).collect()
        })
    }

    pub fn agent_session(&self, id: AgentSessionId) -> Option<AgentSessionView> {
        self.agent_sessions
            .as_ref()
            .and_then(|a| a.view(id, Instant::now()))
    }

    /// The person exports session `id`'s audit as JSON to `dest`, a new
    /// file (an existing one is never replaced).
    pub fn agent_audit_export_to(&self, id: AgentSessionId, dest: &Path) -> Result<(), String> {
        let bytes = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.audit_json(id))
            .ok_or_else(|| format!("no agent session {}", id.0))?
            .map_err(|e| e.to_string())?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dest)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => {
                    format!("{} already exists", dest.display())
                }
                _ => format!("could not write {}: {e}", dest.display()),
            })?;
        std::io::Write::write_all(&mut file, &bytes)
            .map_err(|e| format!("could not write {}: {e}", dest.display()))
    }

    /// Audit files that could not be written, for the person.
    pub fn agent_audit_problems(&self) -> &[String] {
        self.agent_sessions
            .as_ref()
            .map_or(&[], |a| a.audit_problems.as_slice())
    }

    fn agent_transition(&mut self, id: AgentSessionId, event: Transition) -> Result<(), String> {
        let done = self
            .with_agent_sessions(|a, cx| a.transition(cx, id, event))
            .unwrap_or(Err(AgentRefusal::NoSession))
            .map_err(|r| r.to_string());
        self.agent_bind_run_tools();
        done
    }

    /// The person interrupts a session; with `keep_reading`, queries go on.
    pub fn interrupt_agent_session(
        &mut self,
        id: AgentSessionId,
        keep_reading: bool,
    ) -> Result<(), String> {
        self.agent_transition(
            id,
            Transition::Interrupt {
                keep_reading,
                why: "interrupted by you".into(),
            },
        )?;
        self.agent_stop_paused_builds();
        Ok(())
    }

    pub fn resume_agent_session(&mut self, id: AgentSessionId) -> Result<(), String> {
        if !self.ai_enabled() {
            return Err("AI is switched off".into());
        }
        self.agent_transition(id, Transition::Resume)
    }

    /// The person takes over (specification section 7.3). First the agent
    /// is frozen (generation bump: nothing is admitted from here on), then
    /// each resource is reconciled with its subsystem and handed to the
    /// person: live debug sessions (children included) with their adapter
    /// process trees become the person's, so no cleanup step, stop by
    /// holder or stale operation can reach them; ended ones are dropped
    /// from the ledger. Only then does the session end, and cleanup
    /// handles what was not handed over (its temporary folder, operations
    /// still in flight, which are never delivered to the agent).
    pub fn take_over_agent_session(&mut self, id: AgentSessionId) -> Result<(), String> {
        self.agent_transition(id, Transition::TakeOver)?;
        let holder = Holder::AgentSession(id.0);
        let ledger = self
            .agent_sessions
            .as_ref()
            .map_or_else(Vec::new, |a| a.ledger_of(id));
        let mut lines = Vec::new();
        let mut handed = Vec::new();
        let mut breakpoints = Vec::new();
        for resource in ledger {
            let line = match &resource {
                OwnedResource::DebugSession(d) => {
                    let moved = self.debug_transfer_to_person(*d, holder);
                    if moved.is_empty() {
                        lines.push(format!("debug session {d}: had already ended"));
                    }
                    for (session, result) in moved {
                        lines.push(handed_line(session, &result));
                        if result.is_ok() {
                            handed.push(session);
                        }
                    }
                    if let Some(a) = self.agent_sessions.as_mut() {
                        a.release(id, Acquire::DebugSession);
                        a.disown(id, &resource);
                    }
                    continue;
                }
                OwnedResource::Breakpoint(b) => {
                    if let Some(a) = self.agent_sessions.as_mut() {
                        a.release(id, Acquire::Breakpoint);
                    }
                    breakpoints.push(*b);
                    continue;
                }
                // A running agent test run is contained under the session's
                // supervisor, which ends with it: stopped, not handed over.
                OwnedResource::TestRun(t) => self.agent_end_test_run(id, *t),
                OwnedResource::Capture(c) => self.agent_end_capture(id, *c),
                OwnedResource::Listing(l) => self.agent_end_listing(*l),
                OwnedResource::Build(b) => self.agent_end_build(*b),
                OwnedResource::LanguageServerHold(k) => {
                    format!("language server hold {k}: stays with its debug session")
                }
                // The session's own scratch space: cleanup deletes it.
                OwnedResource::TempFolder(_) => continue,
            };
            if let Some(a) = self.agent_sessions.as_mut() {
                a.disown(id, &resource);
            }
            lines.push(line);
        }
        // Sessions the agent holds that its ledger does not name (children
        // an adapter started): the person gets those too.
        for d in self.debug_live_held(holder) {
            for (session, result) in self.debug_transfer_to_person(d, holder) {
                lines.push(handed_line(session, &result));
                if result.is_ok() {
                    handed.push(session);
                }
            }
        }
        // Its run sessions follow its debug sessions in the same step, so
        // the Run view and its Stop act for the person (F9).
        let runs = self.run_sessions_transfer_to_person(holder);
        if runs > 0 {
            lines.push(format!(
                "{runs} run session{}: handed to you",
                if runs == 1 { "" } else { "s" }
            ));
        }
        // The agent's breakpoints stay in the handed sessions, labelled
        // as from this session, so the program does not change under the
        // person's hands; never saved.
        lines.extend(self.agent_breakpoints_handed(id, &handed));
        if let Some(a) = self.agent_sessions.as_mut() {
            for b in breakpoints {
                a.disown(id, &OwnedResource::Breakpoint(b));
            }
        }
        self.with_agent_sessions(|a, cx| {
            for line in lines {
                a.report(id, line);
            }
            a.record(
                id,
                "takeover",
                None,
                handed
                    .iter()
                    .map(|d| format!("debug session {d}"))
                    .collect(),
                AuditOutcome::Transition("handed to the person".into()),
            );
            a.end(cx, id, EndReason::TakenOver);
        });
        self.agent_cleanup_tick(Instant::now());
        Ok(())
    }

    /// The agent's run finished its work: the session ends and is cleaned
    /// up like any other end.
    pub fn complete_agent_session(&mut self, id: AgentSessionId) {
        self.with_agent_sessions(|a, cx| a.end(cx, id, EndReason::Completed));
        self.agent_cleanup_tick(Instant::now());
    }

    pub fn end_agent_session(&mut self, id: AgentSessionId) {
        self.with_agent_sessions(|a, cx| a.end(cx, id, EndReason::EndedByPerson));
        self.agent_cleanup_tick(Instant::now());
    }

    /// The temporary folder of agent session `id` (created by whatever
    /// needs it; deleted by its cleanup).
    pub fn agent_temp_folder(&self, id: AgentSessionId) -> Option<PathBuf> {
        self.agent_sessions.as_ref().map(|a| a.temp_folder(id))
    }

    /// When the owner loop next needs to run for agent sessions: an expiry,
    /// or soon while one is being cleaned up. `None` without sessions.
    pub(crate) fn agent_sessions_deadline(&self) -> Option<Instant> {
        let a = self.agent_sessions.as_ref()?;
        let mut due = a
            .live()
            .filter(|s| !matches!(s.state, AgentSessionState::Draining(_)))
            .map(|s| s.expires)
            .min();
        if a.live()
            .any(|s| matches!(s.state, AgentSessionState::Draining(_)))
        {
            let soon = Instant::now() + CLEANUP_POLL;
            due = Some(due.map_or(soon, |d| d.min(soon)));
        }
        if let Some(capture) = self.agent_capture_deadline() {
            due = Some(due.map_or(capture, |d| d.min(capture)));
        }
        due
    }

    /// After the debugger's poll: notice debug sessions agents own that
    /// ended on their own (adapter or program gone), and move every
    /// Draining session's cleanup on (specification section 7.2). Cleanup
    /// is bookkeeping and non-blocking requests here (a protocol stop, a
    /// signal to a process tree); deletion runs on its own thread. Nothing
    /// runs without agent sessions.
    pub(crate) fn agent_cleanup_tick(&mut self, now: Instant) {
        let Some(agents) = self.agent_sessions.as_ref() else {
            return;
        };
        let ended: Vec<(AgentSessionId, u64)> = agents
            .live_debug_entries()
            .into_iter()
            .filter(|(id, d)| {
                !self.debug_session_live(*d)
                    || self.debug_holder(*d) != Some(Holder::AgentSession(id.0))
            })
            .collect();
        let draining = agents.draining();
        self.agent_prune_kept_breakpoints();
        self.agent_observe_tick(now);
        self.agent_capture_tick(now);
        self.agent_builds_tick();
        self.agent_tools_sync();
        if !ended.is_empty() {
            self.with_agent_sessions(|a, cx| {
                for (id, d) in ended {
                    let resource = OwnedResource::DebugSession(d);
                    a.disown(id, &resource);
                    a.release(id, Acquire::DebugSession);
                    a.record(
                        id,
                        "debug session ended",
                        None,
                        vec![format!("debug session {d}")],
                        AuditOutcome::Transition("ended on its own".into()),
                    );
                    cx.mark(Invalidation::AgentSessions);
                }
            });
        }
        for id in draining {
            self.agent_cleanup_step(id, now, false);
        }
    }

    /// One pass of one session's cleanup, in the specification's order.
    /// Idempotent: each step acts on what the ledger still holds, and
    /// nothing outside the ledger or the session's holder is touched.
    fn agent_cleanup_step(&mut self, id: AgentSessionId, now: Instant, shutting_down: bool) {
        let Some(agents) = self.agent_sessions.as_ref() else {
            return;
        };
        let Some((started, stopping, forced, in_flight)) = agents.cleanup_state(id) else {
            return;
        };
        let ledger = agents.ledger_of(id);
        let temp = agents.temp_folder(id);
        let holder = Holder::AgentSession(id.0);
        let past_deadline = now.saturating_duration_since(started) >= CLEANUP_STEP_DEADLINE;
        let mut lines: Vec<String> = Vec::new();
        let mut gone: Vec<OwnedResource> = Vec::new();
        let mut stop_asked: Vec<u64> = Vec::new();

        // 1. Requests it is still sending: nobody would read the answers.
        lines.extend(self.agent_end_http(id));
        // 2. Agent breakpoints (never a person's: those are not in the
        // ledger, and agent breakpoints live apart from the person's).
        for r in &ledger {
            if let OwnedResource::Breakpoint(b) = r {
                lines.push(format!("breakpoint {b}: removed"));
                gone.push(r.clone());
            }
        }
        if gone
            .iter()
            .any(|r| matches!(r, OwnedResource::Breakpoint(_)))
        {
            self.agent_clear_breakpoint_layer(id);
        }
        // 3. Debug sessions, children with their parents, only while the
        // agent session still holds them.
        let mut held_live = false;
        for r in &ledger {
            let OwnedResource::DebugSession(d) = r else {
                continue;
            };
            let live = self.debug_session_live(*d);
            match self.debug_holder(*d) {
                Some(h) if h == holder && live => {
                    held_live = true;
                    if !stopping.contains(d) {
                        self.debug_stop_session(*d);
                        stop_asked.push(*d);
                    } else if forced
                        .is_some_and(|f| now.saturating_duration_since(f) >= CLEANUP_FORCE_GRACE)
                    {
                        lines.push(if shutting_down {
                            format!("debug session {d}: ends with Sorite (shutdown)")
                        } else {
                            format!(
                                "debug session {d}: failed: still running after forced termination"
                            )
                        });
                        gone.push(r.clone());
                    }
                }
                Some(h) if h == holder => {
                    lines.push(format!("debug session {d}: stopped"));
                    gone.push(r.clone());
                }
                Some(_) => {
                    lines.push(format!(
                        "debug session {d}: belongs to you now; left running"
                    ));
                    gone.push(r.clone());
                }
                None => {
                    lines.push(format!("debug session {d}: had ended"));
                    gone.push(r.clone());
                }
            }
        }
        // Children an adapter started, which the ledger does not name.
        let strays: Vec<u64> = self
            .debug_live_held(holder)
            .into_iter()
            .filter(|d| !stopping.contains(d) && !stop_asked.contains(d))
            .collect();
        for d in strays {
            held_live = true;
            self.debug_stop_session(d);
            stop_asked.push(d);
        }
        if held_live && forced.is_none() && past_deadline {
            let killed = self.debug_kill_held(holder);
            lines.push(format!(
                "forced termination of {killed} process tree(s) after {} s",
                CLEANUP_STEP_DEADLINE.as_secs()
            ));
            if let Some(a) = self.agent_sessions.as_mut() {
                a.cleanup_forced(id, now);
            }
        }
        // 4.-5. Test runs, captures and language-server holds.
        for r in &ledger {
            let line = match r {
                OwnedResource::TestRun(t) => self.agent_end_test_run(id, *t),
                OwnedResource::Capture(c) => self.agent_end_capture(id, *c),
                OwnedResource::Listing(l) => self.agent_end_listing(*l),
                OwnedResource::Build(b) => self.agent_end_build(*b),
                OwnedResource::LanguageServerHold(k) => {
                    format!("language server hold {k}: released with its debug session")
                }
                _ => continue,
            };
            lines.push(line);
            gone.push(r.clone());
        }
        // 6. The session's temporary folder, and nothing outside it.
        for r in &ledger {
            let OwnedResource::TempFolder(path) = r else {
                continue;
            };
            let inside = path.starts_with(&temp)
                && !path
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir));
            if inside {
                let target = path.clone();
                let spawned = std::thread::Builder::new()
                    .name("agent-cleanup".into())
                    .spawn(move || {
                        let _ = std::fs::remove_dir_all(&target);
                    });
                lines.push(match spawned {
                    Ok(_) => format!("temporary folder {}: deleted", path.display()),
                    Err(err) => format!("temporary folder {}: failed: {err}", path.display()),
                });
            } else {
                lines.push(format!(
                    "{}: left in place: not in the session's temporary folder",
                    path.display()
                ));
            }
            gone.push(r.clone());
        }
        let Some(a) = self.agent_sessions.as_mut() else {
            return;
        };
        for d in stop_asked {
            a.cleanup_stopping(id, d);
            a.report(id, format!("debug session {d}: stop asked"));
        }
        for r in &gone {
            a.disown(id, r);
            match r {
                OwnedResource::DebugSession(_) => a.release(id, Acquire::DebugSession),
                OwnedResource::Breakpoint(_) => a.release(id, Acquire::Breakpoint),
                _ => {}
            }
        }
        for line in lines {
            a.report(id, line);
        }
        // Operations in flight: wait for their answers until the deadline,
        // then settle them as unknown.
        if in_flight > 0 && past_deadline {
            a.settle_unknown(id);
        }
        let done =
            a.ledger_of(id).is_empty() && a.cleanup_state(id).is_some_and(|(_, _, _, n)| n == 0);
        self.mark(Invalidation::AgentSessions);
        if !done {
            return;
        }
        // 7. Anything the supervisor still records for this holder ends
        // too (by ownership, never by process id or name); then seal.
        let leftover = self.debug_held_processes(holder).len();
        if leftover > 0 {
            self.debug_kill_held(holder);
        }
        self.with_agent_sessions(|a, cx| {
            if leftover > 0 {
                a.report(
                    id,
                    format!("{leftover} leftover process tree(s): terminated"),
                );
            }
            a.finish_cleanup(cx, id);
        });
    }

    /// Shutdown: end every agent session and finish its cleanup now (stop,
    /// then kill what the agents hold; operations in flight are unknown).
    /// The debugger's own shutdown then ends every remaining tree.
    pub(crate) fn agent_sessions_shutdown(&mut self) {
        if self.agent_sessions.is_none() {
            return;
        }
        self.end_agent_sessions(EndReason::Shutdown);
        let draining = self
            .agent_sessions
            .as_ref()
            .map_or_else(Vec::new, AgentSessions::draining);
        let now = Instant::now();
        for id in draining {
            // Ask, force, then settle what is left; nothing waits here.
            for at in [
                now,
                now + CLEANUP_STEP_DEADLINE,
                now + CLEANUP_STEP_DEADLINE + CLEANUP_FORCE_GRACE,
            ] {
                self.agent_cleanup_step(id, at, true);
            }
        }
    }

    /// The answer to a dispatched agent operation arrived: whether to
    /// deliver it to the agent (see [`AgentSessions::result_arrived`]).
    #[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
    pub(crate) fn agent_result_arrived(&mut self, id: AgentSessionId, token: u64) -> bool {
        self.with_agent_sessions(|a, cx| a.result_arrived(cx, id, token))
            .unwrap_or(false)
    }

    /// A folder's permissions changed: sessions bound to its old epoch end.
    pub(crate) fn agent_sessions_check_roots(&mut self) {
        self.with_agent_sessions(|a, cx| a.check_roots(cx));
    }

    /// AI was switched off or the session is ending: every live agent
    /// session ends.
    pub(crate) fn end_agent_sessions(&mut self, reason: EndReason) {
        self.with_agent_sessions(|a, cx| a.end_all(cx, reason));
    }

    /// After each turn's subsystem poll: withdraw charter entries whose
    /// configuration changed or went away (that entry only).
    pub(crate) fn agent_sessions_tick(&mut self) {
        let Some(agents) = self.agent_sessions.as_ref() else {
            return;
        };
        let revision = self.run_configs.revision;
        if agents.seen_config_revision == revision {
            return;
        }
        let named: BTreeSet<String> = agents
            .live()
            .flat_map(|s| s.charter.configurations.iter().map(|c| c.id.clone()))
            .collect();
        let current: Vec<(String, Option<u64>)> = named
            .into_iter()
            .map(|id| {
                let fingerprint = self.effective_configuration_fingerprint(&id);
                (id, fingerprint)
            })
            .collect();
        self.with_agent_sessions(|a, cx| {
            a.seen_config_revision = revision;
            for (id, fingerprint) in current {
                a.configuration_changed(cx, &id, fingerprint);
            }
        });
    }

    /// One agent call: the access check decides (and records it in the
    /// access audit), then the agent session counts it, or counts the
    /// refusal and ends itself where the refusal or a flood says so. Every
    /// entry an agent reaches calls this with its own descriptor's class.
    pub fn agent_call(
        &mut self,
        cx: &ide_contracts::CallContext,
        request: crate::access::Request<'_>,
        operation: &str,
    ) -> Result<crate::access::Authorization, ide_contracts::wire::ContractError> {
        use crate::access::agent_refusal_error;
        use ide_contracts::wire::{AccessClass, ContractError, Sensitivity};
        let decided = self.check(cx, request);
        let (Some(binding), Some(agents)) = (cx.agent_session(), self.agent_sessions.as_ref())
        else {
            return decided;
        };
        let Some(caller) = cx.chain().find_map(|c| match c {
            ide_contracts::Caller::Agent {
                run,
                provider,
                model,
            } => Some((
                *run,
                provider.as_str(),
                model.as_str(),
                cx.route_endpoint().unwrap_or(""),
            )),
            _ => None,
        }) else {
            return decided;
        };
        let class = request.operation.or(match request.class {
            AccessClass::Query(Sensitivity::Debugger) => Some(OperationClass::DebugObserveUser),
            _ => None,
        });
        let verdict = match &decided {
            Ok(_) => Ok(()),
            Err(err) => match agents.evaluate(
                binding,
                caller,
                class,
                Effect::of(&request),
                request.target,
                self.roots(),
                Instant::now(),
            ) {
                Err(own) => Err(own),
                Ok(_) => Err((
                    match err {
                        ContractError::Cancelled => AgentRefusal::Cancelled,
                        other => AgentRefusal::Denied(crate::access::reason(other)),
                    },
                    None,
                )),
            },
        };
        let accounted = self.with_agent_sessions(|a, c| {
            a.account(
                c,
                binding.session,
                class,
                Effect::of(&request),
                operation,
                verdict,
            )
        });
        match (decided, accounted) {
            (Ok(_), Some(Err(refusal))) => Err(agent_refusal_error(&refusal)),
            (decided, _) => decided,
        }
    }

    /// The AI host's route for agent run `run` changed (provider, model or
    /// endpoint): its sessions whose charter names another route end.
    pub fn agent_route_changed(&mut self, run: u64, route: &RouteBinding) {
        self.with_agent_sessions(|a, cx| {
            let doomed: Vec<AgentSessionId> = a
                .live()
                .filter(|s| s.charter.run == run && s.charter.route != *route)
                .map(|s| s.id)
                .collect();
            for id in doomed {
                a.end(cx, id, EndReason::Revoked(Revocation::RouteChanged));
            }
        });
    }

    /// Admit one agent operation (AG-004 routes every agent call here).
    /// Refused, and every session ended, while AI is off.
    #[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
    pub(crate) fn agent_admit(
        &mut self,
        id: AgentSessionId,
        generation: u64,
        class: OperationClass,
        route: &RouteBinding,
        operation: &str,
    ) -> Result<(), AgentRefusal> {
        if !self.ai_enabled() {
            self.end_agent_sessions(EndReason::Revoked(Revocation::AiDisabled));
            return Err(AgentRefusal::NoSession);
        }
        self.with_agent_sessions(|a, cx| a.admit(cx, id, generation, class, route, operation))
            .unwrap_or(Err(AgentRefusal::NoSession))
    }
}

/// Test-only entry points: until AG-004 nothing in a product build calls
/// admission, acquisition or the ledger.
#[cfg(any(test, feature = "testing"))]
impl Ide {
    pub fn agent_admit_for_test(
        &mut self,
        id: AgentSessionId,
        generation: u64,
        class: OperationClass,
        route: &RouteBinding,
        operation: &str,
    ) -> Result<(), AgentRefusal> {
        self.agent_admit(id, generation, class, route, operation)
    }

    pub fn agent_acquire_for_test(
        &mut self,
        id: AgentSessionId,
        what: Acquire,
    ) -> Result<(), AgentRefusal> {
        self.with_agent_sessions(|a, _| a.acquire(id, what))
            .unwrap_or(Err(AgentRefusal::NoSession))
    }

    pub fn agent_release_for_test(&mut self, id: AgentSessionId, what: Acquire) {
        self.with_agent_sessions(|a, _| a.release(id, what));
    }

    pub fn agent_own_for_test(
        &mut self,
        id: AgentSessionId,
        resource: OwnedResource,
    ) -> Result<(), AgentRefusal> {
        self.with_agent_sessions(|a, _| a.own(id, resource))
            .unwrap_or(Err(AgentRefusal::NoSession))
    }

    pub fn agent_disown_for_test(&mut self, id: AgentSessionId, resource: &OwnedResource) {
        self.with_agent_sessions(|a, _| a.disown(id, resource));
    }

    pub fn agent_dispatched_for_test(
        &mut self,
        id: AgentSessionId,
        class: OperationClass,
        operation: &str,
    ) -> Result<u64, AgentRefusal> {
        self.with_agent_sessions(|a, _| a.dispatched(id, class, operation, Instant::now()))
            .unwrap_or(Err(AgentRefusal::NoSession))
    }

    pub fn agent_settled_for_test(&mut self, id: AgentSessionId, token: u64) {
        self.with_agent_sessions(|a, _| a.settled(id, token));
    }

    /// An answer to `token` arrived: whether the agent would receive it.
    pub fn agent_result_for_test(&mut self, id: AgentSessionId, token: u64) -> bool {
        self.agent_result_arrived(id, token)
    }

    /// Run cleanup as if at `now` (deadlines without waiting for them).
    pub fn agent_cleanup_at(&mut self, now: Instant) {
        self.agent_cleanup_tick(now);
    }

    /// Shrink the audit limits to reach them in a test.
    pub fn set_agent_audit_limits_for_test(&mut self, session: usize, aggregate: usize) {
        self.with_agent_sessions(|a, _| a.set_audit_limits(session, aggregate));
    }

    /// Run the subsystem's poll at a chosen instant (expiry).
    pub fn agent_sessions_poll_at(&mut self, now: Instant) {
        let crate::session::Parts {
            mut cx,
            agent_sessions,
            ..
        } = self.parts(now);
        if let Some(a) = agent_sessions {
            a.poll(&mut cx);
        }
    }

    /// Whether the subsystem exists (never while AI was off throughout).
    pub fn agent_sessions_created(&self) -> bool {
        self.agent_sessions.is_some()
    }
}

/// How often the owner loop wakes while a session is being cleaned up.
const CLEANUP_POLL: Duration = Duration::from_millis(50);

/// The folder under the configuration directory holding sealed audits.
pub const AUDIT_DIR: &str = "agent-audit";
/// The folder under the configuration directory holding agent sessions'
/// temporary folders.
pub const TEMP_DIR: &str = "agent-temp";

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::fsio::replace_private_file(path, bytes)
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::fsio::replace_owned_file(path, bytes)
}

/// Keep audit files within 30 days, 256 files and 64 MiB, oldest first.
fn prune_audit(dir: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            meta.is_file()
                .then(|| (meta.modified().unwrap_or(now), meta.len(), e.path()))
        })
        .collect();
    files.sort();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    let mut count = files.len();
    for (modified, len, path) in files {
        let old = now
            .duration_since(modified)
            .is_ok_and(|age| age > AUDIT_RETENTION);
        if old || count > AUDIT_MAX_FILES || total > AUDIT_DISK_BYTES {
            if std::fs::remove_file(&path).is_ok() {
                count -= 1;
                total = total.saturating_sub(len);
            }
        } else {
            break;
        }
    }
}

/// The takeover report line for a debug session handed to the person:
/// the limits that remain on its adapter's process tree, or the
/// containment failure that stopped it (ADR 0102 section 7).
fn handed_line(session: u64, result: &Result<Vec<String>, String>) -> String {
    match result {
        Ok(remaining) if remaining.is_empty() => format!("debug session {session}: handed to you"),
        Ok(remaining) => format!(
            "debug session {session}: handed to you; limits that remain on its processes: {}",
            remaining.join("; ")
        ),
        Err(why) => format!(
            "debug session {session}: containment failure: its processes could not be handed to you safely ({why}) and were stopped"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takeover_lines_name_remaining_limits_and_containment_failures() {
        assert_eq!(
            handed_line(3, &Ok(Vec::new())),
            "debug session 3: handed to you"
        );
        let kept = handed_line(3, &Ok(vec!["core dumps: still off".into()]));
        assert!(kept.ends_with("limits that remain on its processes: core dumps: still off"));
        let failed = handed_line(3, &Err("no acknowledgement".into()));
        assert!(failed.contains("containment failure") && failed.contains("were stopped"));
    }

    #[test]
    fn the_lifecycle_table() {
        use AgentSessionState as S;
        use Transition as T;
        let paused = S::Paused {
            keep_reading: true,
            why: "x".into(),
        };
        let draining = S::Draining(EndReason::Completed);
        let closed = S::Closed(EndReason::Completed);
        let interrupt = T::Interrupt {
            keep_reading: true,
            why: "x".into(),
        };
        let end = T::End(EndReason::Completed);
        let states = [
            S::Requested,
            S::Active,
            paused.clone(),
            S::TakenOver,
            draining.clone(),
            closed.clone(),
        ];
        let events = [
            T::Approve,
            T::Decline,
            interrupt.clone(),
            T::Resume,
            T::TakeOver,
            end.clone(),
            T::CleanupDone,
        ];
        let expected = |from: &S, event: &T| -> Option<S> {
            match (from, event) {
                (S::Requested, T::Approve) => Some(S::Active),
                (S::Requested, T::Decline) => Some(S::Closed(EndReason::Declined)),
                (S::Active, T::Interrupt { .. }) => Some(paused.clone()),
                (S::Paused { .. }, T::Resume) => Some(S::Active),
                (S::Active | S::Paused { .. }, T::TakeOver) => Some(S::TakenOver),
                (S::Active | S::Paused { .. }, T::End(_)) => Some(draining.clone()),
                (S::TakenOver, T::End(_)) => Some(S::Draining(EndReason::TakenOver)),
                (S::Draining(_), T::CleanupDone) => Some(closed.clone()),
                _ => None,
            }
        };
        for from in &states {
            for event in &events {
                assert_eq!(
                    next_state(from, event),
                    expected(from, event),
                    "{from:?} {event:?}"
                );
            }
        }
        // Closed is final.
        for event in &events {
            assert_eq!(next_state(&closed, event), None);
        }
    }

    #[test]
    fn refusals_flood_per_minute_and_in_total() {
        let base = Instant::now();
        let draft = CharterDraft {
            run: 1,
            route: RouteBinding {
                provider: "p".into(),
                model: "m".into(),
                endpoint: "e".into(),
            },
            roots: Vec::new(),
            configurations: Vec::new(),
            tests: Vec::new(),
            classes: BTreeSet::new(),
            budgets: CharterBudgets::default(),
            purpose: String::new(),
            record_values: false,
            include_conditional_breakpoints: false,
            unknown: Vec::new(),
        };
        let mut s = AgentSession {
            id: AgentSessionId(1),
            charter: Charter::approve(draft),
            state: AgentSessionState::Active,
            generation: 1,
            expires: base + Duration::from_secs(3600),
            counters: Counters::default(),
            recent_refusals: VecDeque::new(),
            ledger: Vec::new(),
            in_flight: Vec::new(),
            audit: Vec::new(),
            audit_bytes: 0,
            started_ms: 0,
            late: Vec::new(),
            cleanup: None,
            report: Vec::new(),
            breakpoints: Default::default(),
            observe: Default::default(),
            commits: Vec::new(),
            http: Default::default(),
            builds: Default::default(),
        };
        // Ten in a minute are tolerated; the eleventh floods.
        for i in 0..MAX_REFUSALS_PER_MINUTE {
            assert!(!s.refused(base + Duration::from_secs(i as u64)));
        }
        assert!(s.refused(base + Duration::from_secs(10)));
        // Spread out, the total still ends it past 50.
        s.counters = Counters::default();
        s.recent_refusals.clear();
        let mut flooded = false;
        for i in 0..=MAX_REFUSALS {
            flooded = s.refused(base + Duration::from_secs(u64::from(i) * 61));
        }
        assert!(flooded);
    }
}
