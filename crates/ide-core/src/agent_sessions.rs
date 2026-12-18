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

/// Agent sessions alive at once (not yet closed), across every agent.
pub const MAX_LIVE_AGENT_SESSIONS: usize = 4;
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
    /// agents use it (every debugger class until the AG-006 decision).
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
                "agents may not use {} yet; the owner decides at checkpoint AG-006",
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
    audit_session_limit: usize,
    audit_aggregate_limit: usize,
    /// Problems writing audit files, for the person.
    pub(crate) audit_problems: Vec<String>,
    /// The run configuration revision last compared with the charters.
    seen_config_revision: u64,
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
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
            audit_dir,
            audit_session_limit: AUDIT_SESSION_BYTES,
            audit_aggregate_limit: AUDIT_AGGREGATE_BYTES,
            audit_problems: Vec::new(),
            seen_config_revision: 0,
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
        })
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

    /// End a session (Draining); cleanup (AG-005) closes it. Until then,
    /// with nothing owned and nothing in flight, it closes at once.
    pub(crate) fn end(&mut self, cx: &mut Cx<'_>, id: AgentSessionId, reason: EndReason) {
        if self.transition(cx, id, Transition::End(reason)).is_ok()
            && let Some(s) = self.get(id)
            && s.ledger.is_empty()
            && s.in_flight.is_empty()
        {
            let _ = self.transition(cx, id, Transition::CleanupDone);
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
        let verdict = session.decide(generation, Some(class), route, Ownership::Unchecked, now);
        self.account(cx, id, Some(class), operation, verdict)
    }

    /// The charter's decision on one call, without changing anything (the
    /// access check calls this). `run`, `provider` and `model` are the
    /// agent caller the host built; `target`, when given, must be owned.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn evaluate(
        &self,
        binding: ide_contracts::AgentBinding,
        caller: (u64, &str, &str),
        class: Option<OperationClass>,
        target: Option<&OwnedResource>,
        open: &[crate::workspace::Workspace],
        now: Instant,
    ) -> Result<&Charter, (AgentRefusal, Option<EndReason>)> {
        let (run, provider, model) = caller;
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
            endpoint: session.charter.route.endpoint.clone(),
        };
        session.decide(
            binding.generation,
            class,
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
        operation: &str,
        verdict: Result<(), (AgentRefusal, Option<EndReason>)>,
    ) -> Result<(), AgentRefusal> {
        let now = cx.now;
        let audit_full = self.audit_full(id);
        let session = self.get(id).ok_or(AgentRefusal::NoSession)?;
        match verdict {
            Ok(()) => {
                session.counters.operations += 1;
                if class.is_some_and(OperationClass::changes_state) {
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
    fn persist(&mut self, id: AgentSessionId) {
        let Some(s) = self.sessions.iter().find(|s| s.id == id) else {
            return;
        };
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
        let name = format!("{}-{}.json", s.started_ms, s.id.0);
        let path = self.audit_dir.join(name);
        let written = serde_json::to_vec_pretty(&file)
            .map_err(std::io::Error::other)
            .and_then(|bytes| write_private(&path, &bytes));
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
        let changes = class.is_some_and(OperationClass::changes_state);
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
    /// names and secret names, never secret values), its scope and folder,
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
    fn with_agent_sessions<R>(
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
        let mut tests: Vec<String> = Vec::new();
        for test in &request.tests {
            if !tests.contains(test) {
                tests.push(test.clone());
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
            unknown,
        })
    }

    /// The person approved `draft` in the charter dialog. Refused while AI
    /// is off, and when a folder it names closed or changed permission
    /// since the draft was made. The subsystem exists only from here on.
    pub fn approve_agent_charter(&mut self, draft: CharterDraft) -> Result<AgentSessionId, String> {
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
        if self.agent_sessions.is_none() {
            let dir = self.config_paths().dir.join(AUDIT_DIR);
            let mut sessions = AgentSessions::new(dir);
            sessions.seen_config_revision = self.run_configs.revision;
            self.agent_sessions = Some(sessions);
        }
        self.with_agent_sessions(|a, cx| a.approve(cx, draft))
            .expect("created above")
            .map_err(|r| r.to_string())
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

    pub fn agent_session(&self, id: AgentSessionId) -> Option<AgentSessionView> {
        self.agent_sessions
            .as_ref()
            .and_then(|a| a.view(id, Instant::now()))
    }

    /// Audit files that could not be written, for the person.
    pub fn agent_audit_problems(&self) -> &[String] {
        self.agent_sessions
            .as_ref()
            .map_or(&[], |a| a.audit_problems.as_slice())
    }

    fn agent_transition(&mut self, id: AgentSessionId, event: Transition) -> Result<(), String> {
        self.with_agent_sessions(|a, cx| a.transition(cx, id, event))
            .unwrap_or(Err(AgentRefusal::NoSession))
            .map_err(|r| r.to_string())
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
        )
    }

    pub fn resume_agent_session(&mut self, id: AgentSessionId) -> Result<(), String> {
        if !self.ai_enabled() {
            return Err("AI is switched off".into());
        }
        self.agent_transition(id, Transition::Resume)
    }

    /// The person takes over: the agent can do nothing more; what it
    /// created is cleaned up when the session ends.
    pub fn take_over_agent_session(&mut self, id: AgentSessionId) -> Result<(), String> {
        self.agent_transition(id, Transition::TakeOver)?;
        self.with_agent_sessions(|a, cx| a.end(cx, id, EndReason::TakenOver));
        Ok(())
    }

    pub fn end_agent_session(&mut self, id: AgentSessionId) {
        self.with_agent_sessions(|a, cx| a.end(cx, id, EndReason::EndedByPerson));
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
            } => Some((*run, provider.as_str(), model.as_str())),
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
        let accounted = self
            .with_agent_sessions(|a, c| a.account(c, binding.session, class, operation, verdict));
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

/// The folder under the configuration directory holding sealed audits.
pub const AUDIT_DIR: &str = "agent-audit";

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

#[cfg(test)]
mod tests {
    use super::*;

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
