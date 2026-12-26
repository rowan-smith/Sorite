//! The one access check (ADR 0053, PF-005).
//!
//! Every entry into the core that needs a decision goes through
//! [`Ide::check`]: who is asking ([`CallContext`], set by the trusted host
//! at the boundary, never read from request data), what kind of access the
//! entry declares ([`AccessClass`]), where it applies (the root that owns a
//! path, with its permission epoch) and, for privileged steps, the user's
//! confirmation of exactly that operation. Two axes must both hold: every
//! caller in the chain may make the call (the intersection, so delegation
//! only narrows), and the root allows it (workspace trust, sharing).
//!
//! The result is an [`Authorization`] bound to the origin, class, root and
//! epoch; work that finishes later re-checks it with
//! [`Ide::is_authorized`]. Denials are typed ([`ContractError::Denied`]
//! with what would allow it) and recorded, without content, in a bounded
//! per-session [audit log](Ide::access_audit).
//!
//! First-party code that must exceed the originator does so only through a
//! named [`Elevation`] from [`ELEVATIONS`], which is audited on each use.
//!
//! The check reads a few fields and the trust table for one root; it does
//! no I/O and does not depend on how many commands, tools or extensions
//! are registered (budget B-7).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

pub use ide_contracts::wire::OperationClass;
pub use ide_contracts::wire::{
    AccessClass, CallerRecord, ContractError, ExtensionId, Privilege, Sensitivity,
};
pub use ide_contracts::{AgentBinding, CallContext, Caller, CancelToken, Deadline, InstallId};

use crate::agent_sessions::{AgentRefusal, OwnedResource};

use crate::Ide;
use crate::trust::Permission;

/// Entries kept in the audit log; older ones are dropped first.
pub const AUDIT_CAPACITY: usize = 256;

/// Confirmations waiting to be used; older ones are dropped first.
const MAX_CONFIRMATIONS: usize = 16;

/// The context of a request made by the person through a frontend. Only
/// frontend hosts call this, at their entry boundary.
pub fn user() -> CallContext {
    CallContext::new(Caller::User, CancelToken::new(), Deadline::NONE)
}

/// The context of work a built-in feature starts on its own (not on
/// behalf of a request it is serving: that passes the request's context).
pub fn first_party(feature: &'static str) -> CallContext {
    CallContext::new(
        Caller::FirstParty(feature),
        CancelToken::new(),
        Deadline::NONE,
    )
}

/// What one call asks for.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub class: AccessClass,
    /// Where the work happens: the root owning it decides. `None` means
    /// the first folder (or none, for work that needs no folder).
    pub path: Option<&'a Path>,
    /// The root decision the work needs besides the caller's right.
    pub permission: Option<Permission>,
    /// The agent operation class this call is (ADR 0077), for an agent
    /// caller in an agent session. Set by the entry point from its own
    /// descriptor, never from request data.
    pub operation: Option<OperationClass>,
    /// The resource the operation acts on, which the agent session must
    /// own.
    pub target: Option<&'a OwnedResource>,
}

impl<'a> Request<'a> {
    pub fn new(class: AccessClass) -> Self {
        Self {
            class,
            path: None,
            permission: None,
            operation: None,
            target: None,
        }
    }

    /// The agent operation class of this call (from the entry point's
    /// descriptor).
    pub fn agent_operation(mut self, class: OperationClass) -> Self {
        self.operation = Some(class);
        self
    }

    /// The resource this call acts on; an agent session must own it.
    pub fn acting_on(mut self, target: &'a OwnedResource) -> Self {
        self.target = Some(target);
        self
    }

    pub fn at(mut self, path: &'a Path) -> Self {
        self.path = Some(path);
        self
    }

    pub fn needs(mut self, permission: Permission) -> Self {
        self.permission = Some(permission);
        self
    }
}

/// The class a root permission stands for when a caller asks only for the
/// permission (the user-facing `authorize*` functions).
pub fn class_of_permission(permission: Permission) -> AccessClass {
    match permission {
        Permission::WorkspaceExecution => AccessClass::Privileged(Privilege::Process),
        Permission::ExternalSharing => AccessClass::Privileged(Privilege::Network),
    }
}

/// Proof that work was allowed at dispatch: for whom, what class, which
/// root and epoch. Re-check it with [`Ide::is_authorized`] before applying
/// results; a permission change for that root or removing it invalidates
/// it. Not serialisable and not constructible outside the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authorization {
    /// The root decision the work needed, if any.
    pub permission: Option<Permission>,
    pub class: AccessClass,
    origin: CallerRecord,
    /// The root it was decided for; empty for work that needs no folder.
    pub(crate) root: PathBuf,
    epoch: u64,
    /// Sharing was required too (an agent in the chain).
    sharing: bool,
}

impl Authorization {
    /// Who the work is for (for audit and review).
    pub fn origin(&self) -> &CallerRecord {
        &self.origin
    }

    pub fn root(&self) -> Option<&Path> {
        (!self.root.as_os_str().is_empty()).then_some(self.root.as_path())
    }
}

/// A user's confirmation of one exact operation, caller chain and root.
/// Minted by a frontend host after its native dialog
/// ([`Ide::confirm_for_user`]), consumed once by [`Ide::check_confirmed`].
#[derive(Debug, PartialEq, Eq)]
pub struct Confirmation {
    id: u64,
}

#[derive(Debug, Clone)]
struct Confirmed {
    id: u64,
    operation: String,
    chain: Vec<CallerRecord>,
    root: Option<PathBuf>,
    epoch: u64,
}

/// One decision, without content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub origin: CallerRecord,
    /// Callers that passed the request on.
    pub delegates: usize,
    pub class: AccessClass,
    /// The root's label, or the elevation's name.
    pub target: String,
    pub outcome: AuditOutcome,
    /// The agent session and generation the call was made in.
    pub agent_session: Option<AgentBinding>,
    /// The agent operation class, when the call is one.
    pub operation: Option<OperationClass>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditOutcome {
    Allowed,
    Denied(String),
    /// A named first-party elevation was used.
    Elevated,
    /// What became of allowed work (a proposal committed, rejected or
    /// expired).
    Outcome(String),
    /// An agent call issued under an older agent session generation.
    Stale,
    /// An agent call cancelled before it was admitted.
    Cancelled,
}

/// Whether this build is a controlled test build: one compiled for tests
/// or with the `testing` feature, which no product build enables (checked
/// by `tools/ci/release_features.py`). A compile-time fact: no setting,
/// file or environment variable changes it.
pub const AGENT_TEST_BUILD: bool = cfg!(any(test, feature = "testing"));

/// Whether this build's platform is one where agentic debugging in normal
/// sessions is authorised: Linux and Windows (owner decision 2026-12-22,
/// after AG-011 validation, the AG-012 containment acceptance and E-07).
/// macOS stays off (ADR 0102: no complete containment there). A
/// compile-time fact: no setting, file or environment variable changes it.
pub const AGENT_DEBUG_PLATFORM: bool = cfg!(any(target_os = "linux", target_os = "windows"));

/// Whether agent sessions and agent debugging exist in this build: on an
/// authorised platform, or in a controlled test build (which exercises the
/// paths on every platform, macOS included). Which adapter, version and
/// protocol request an agent may use is decided separately by the verified
/// adapter table (`agent_observe::verified_adapter`), which fails closed.
pub const AGENT_DEBUG_AVAILABLE: bool = AGENT_DEBUG_PLATFORM || AGENT_TEST_BUILD;

/// Whether agents may use an operation class at all (ADR 0077), in this
/// build. The charter, ownership, generation and budgets are still checked
/// first, so a refusal says which of them failed.
pub const fn agent_class_allowed(class: OperationClass) -> bool {
    agent_class_allowed_in(class, AGENT_DEBUG_AVAILABLE)
}

/// The access policy for agent operation classes (owner decisions at AG-006,
/// 2026-12-18, and 2026-12-22): a debugger class is allowed where agent
/// debugging is available (`available`: an authorised platform or a
/// controlled test build), and only once the package that implements it has
/// landed. Elsewhere no class is allowed. Classes of later packages stay
/// denied until they land at their scheduled positions.
pub const fn agent_class_allowed_in(class: OperationClass, available: bool) -> bool {
    match class {
        // AG-007: approved launches and the session's own breakpoints.
        // AG-008: execution control, reads and read-only disassembly.
        // AG-009: prediction and its comparison.
        OperationClass::DebugLaunch
        | OperationClass::DebugBreakpoints
        | OperationClass::DebugObserve
        | OperationClass::DebugObserveUser
        | OperationClass::DebugExecution
        | OperationClass::DebugDisassembly
        | OperationClass::DebugTerminate
        | OperationClass::PredictionCompare => available,
        // AG-013: the charter's test runs and coverage runs.
        // AG-014: bounded profiles of its own launches, read-only
        // inspection and listings.
        OperationClass::TestsRun
        | OperationClass::ProfileCapture
        | OperationClass::ArtifactsInspect => available,
        // AG-017: approved saved HTTP requests to loopback destinations.
        OperationClass::HttpSend => available,
        // AG-020: builds of an approved program, in test builds until the
        // owner turns them on (ADR 0118).
        OperationClass::BuildRun => available && AGENT_TEST_BUILD,
        // A class added later is denied until it is decided.
        _ => false,
    }
}

/// Agent operation classes that start processes through a subsystem, each
/// contained under the session's supervisor (AG-013, AG-014).
pub const fn runs_processes(class: OperationClass) -> bool {
    matches!(
        class,
        OperationClass::TestsRun
            | OperationClass::ProfileCapture
            | OperationClass::ArtifactsInspect
            | OperationClass::BuildRun
    )
}

/// The error a caller sees for an agent session refusal.
pub fn agent_refusal_error(refusal: &AgentRefusal) -> ContractError {
    match refusal {
        AgentRefusal::Stale { .. } => ContractError::Stale,
        AgentRefusal::Cancelled => ContractError::Cancelled,
        AgentRefusal::Budget(kind) | AgentRefusal::Aggregate(kind) => ContractError::Limit {
            what: format!("{kind:?}"),
        },
        other => denied(other.to_string(), None),
    }
}

/// What the agent session axis decided for one call.
enum AgentGate {
    /// No agent caller, or one outside any agent session: today's rules.
    Unchanged,
    /// An agent caller in a live session: today's rules for reads and
    /// proposals, within the charter's folders.
    InSession(Vec<crate::workspace::RootId>),
}

/// A step where first-party code does what the caller could not, for a
/// fixed purpose. Every variant is listed in [`ELEVATIONS`] (tested).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Elevation {
    /// Read-only version-control status, diff, history and blame run the
    /// hardened VCS executable even in a restricted folder.
    VcsReadOnly,
    /// Version probes of tools found on `PATH` (`--version`), with the
    /// workspace's own executables excluded.
    ToolProbe,
}

/// An elevation: why, what it reads or does, what it may return.
#[derive(Debug, Clone, Copy)]
pub struct ElevationEntry {
    pub elevation: Elevation,
    pub name: &'static str,
    pub purpose: &'static str,
    pub does: &'static str,
    pub returns: &'static str,
}

/// The table of elevations. Adding a variant without a row fails a test.
pub const ELEVATIONS: &[ElevationEntry] = &[
    ElevationEntry {
        elevation: Elevation::VcsReadOnly,
        name: "vcs.read-only",
        purpose: "show version-control state in any folder",
        does: "runs the VCS executable with hooks, filters, pagers and credential helpers disabled",
        returns: "status, changes, history and annotations",
    },
    ElevationEntry {
        elevation: Elevation::ToolProbe,
        name: "toolchains.probe",
        purpose: "show which tools and versions are available",
        does: "runs `--version` of executables on PATH outside the workspace",
        returns: "tool names, versions and paths",
    },
];

/// Per-session state of the access check. Behind a lock so that checks
/// from `&self` queries can audit; the owner thread is its only user, so
/// the lock is never contended.
#[derive(Debug, Default)]
pub(crate) struct AccessState(std::sync::Mutex<AccessInner>);

impl AccessState {
    fn lock(&self) -> std::sync::MutexGuard<'_, AccessInner> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[derive(Debug, Default)]
struct AccessInner {
    audit: VecDeque<AuditEntry>,
    confirmations: VecDeque<Confirmed>,
    next_confirmation: u64,
    /// Elevations already audited (each is recorded once per session).
    elevated: Vec<Elevation>,
}

/// The caller axis: may this caller make this kind of call at all?
enum Rule {
    Allow,
    /// Allowed when the root also allows sharing (an agent's reads and
    /// proposals leave for the provider).
    AllowSharing,
    /// Allowed only with the user's confirmation of this operation.
    AllowConfirmed,
    Deny(&'static str, Option<&'static str>),
}

fn caller_rule(
    caller: &Caller,
    class: AccessClass,
    extensions: &ide_extensions::ExtensionRegistry,
) -> Rule {
    match caller {
        Caller::User | Caller::FirstParty(_) => Rule::Allow,
        Caller::Agent { .. } => match class {
            AccessClass::Event | AccessClass::Query(_) | AccessClass::Proposal => {
                Rule::AllowSharing
            }
            AccessClass::Privileged(Privilege::Process) => Rule::AllowConfirmed,
            AccessClass::Command => Rule::Deny(
                "an agent cannot run commands",
                Some("the user runs the command"),
            ),
            AccessClass::Privileged(_) => Rule::Deny(
                "an agent cannot do this",
                Some("the user does it themselves"),
            ),
            _ => Rule::Deny("unknown access class", None),
        },
        // Exactly what the user granted this installation in this
        // workspace (PF-013); the root axis still applies.
        Caller::Extension(install) if extensions.permits(install, class) => Rule::Allow,
        Caller::Extension(_) => Rule::Deny(
            "the extension holds no grant for this in this workspace",
            Some("a permission the user grants when enabling it"),
        ),
        _ => Rule::Deny("unknown caller", None),
    }
}

/// Whether `caller` may use the service behind a connection for `class`
/// (ADR 0068). `held` says whether the person allowed that class for this
/// connection. Every call to a service passes here when it starts, beside
/// and never instead of the folder's trust and the other permissions.
pub(crate) fn service_use(
    caller: &Caller,
    class: ide_contracts::ServiceClass,
    held: bool,
    connection: &str,
) -> Result<(), ContractError> {
    let person = match caller {
        Caller::User | Caller::FirstParty(_) => true,
        // Reading at most; anything more needs the owner's decision.
        Caller::Agent { .. } => class == ide_contracts::ServiceClass::Inspect,
        _ => false,
    };
    if !person {
        return Err(denied(
            format!("only the person may {} {connection}", class.label()),
            Some("the person does it themselves"),
        ));
    }
    if !held {
        return Err(denied(
            format!("{connection} may not be used to {}", class.label()),
            Some(&format!("the permission to {}", class.label())),
        ));
    }
    Ok(())
}

fn denied(reason: impl Into<String>, needs: Option<&str>) -> ContractError {
    ContractError::Denied {
        reason: reason.into(),
        needs: needs.map(str::to_owned),
    }
}

/// The message a person sees, from a denial.
pub fn reason(error: &ContractError) -> String {
    match error {
        ContractError::Denied { reason, .. } => reason.clone(),
        other => other.to_string(),
    }
}

/// The access check over the kernel parts it reads (the open folders, the
/// trust table, the confirmations and audit log). Borrowing only these lets
/// a subsystem's context carry the check beside the subsystem's own
/// mutable state (ADR 0054).
#[derive(Clone, Copy)]
pub(crate) struct Access<'a> {
    pub(crate) roots: &'a [crate::workspace::Workspace],
    pub(crate) trust: &'a crate::trust::TrustStore,
    pub(crate) state: &'a AccessState,
    pub(crate) extensions: &'a ide_extensions::ExtensionRegistry,
    /// The agent sessions, once one was approved.
    pub(crate) agents: Option<&'a crate::agent_sessions::AgentSessions>,
}

impl Ide {
    /// Whether the person explicitly allowed sharing `root`'s content (a
    /// workspace or folder decision, not the default). External agents
    /// need this: their reads have no request preview (P4-034A).
    pub(crate) fn sharing_explicitly_granted(&self, root: &Path) -> bool {
        let resolved = self.trust.resolve(root, Permission::ExternalSharing);
        resolved.is_granted() && !matches!(resolved.source, crate::trust::DecisionSource::Default)
    }

    pub(crate) fn access_view(&self) -> Access<'_> {
        Access {
            roots: self.roots(),
            trust: &self.trust,
            state: &self.access,
            extensions: self.extensions(),
            agents: self.agent_sessions.as_ref(),
        }
    }

    /// The one access check. See the [module documentation](self).
    pub fn check(
        &self,
        cx: &CallContext,
        request: Request<'_>,
    ) -> Result<Authorization, ContractError> {
        self.access_view().check(cx, request)
    }

    /// [`Ide::check`] for a step that needs the user's confirmation of
    /// `operation`. The confirmation must have been minted for this
    /// operation, the same caller chain and the same root at the current
    /// epoch; it is consumed whether or not the rest of the check passes.
    pub fn check_confirmed(
        &self,
        cx: &CallContext,
        request: Request<'_>,
        operation: &str,
        confirmation: Option<Confirmation>,
    ) -> Result<Authorization, ContractError> {
        self.access_view()
            .check_confirmed(cx, request, operation, confirmation)
    }

    /// Whether an earlier authorisation still holds: its root is open at
    /// the same epoch and still allows what it needed.
    pub fn is_authorized(&self, authorization: &Authorization) -> bool {
        self.access_view().is_authorized(authorization)
    }

    /// Record the user's confirmation of `operation` for `cx` at `path`'s
    /// root (or the first folder). Only frontend hosts call this, after
    /// their own native dialog outside any web content; nothing in the
    /// core does (tested).
    pub fn confirm_for_user(
        &mut self,
        cx: &CallContext,
        operation: &str,
        path: Option<&Path>,
    ) -> Confirmation {
        self.access_view().confirm_for_user(cx, operation, path)
    }

    /// Use a named elevation on behalf of `cx`: returns the context to do
    /// that step in (the request's context with the feature as delegate).
    /// Recorded in the audit log the first time in a session.
    pub(crate) fn elevate(&self, cx: &CallContext, elevation: Elevation) -> CallContext {
        self.access_view().elevate(cx, elevation)
    }

    /// The session's recent access decisions (denials, commands,
    /// proposals, privileged steps, elevations), oldest first.
    pub fn access_audit(&self) -> Vec<AuditEntry> {
        self.access_view().access_audit()
    }
}

impl Access<'_> {
    /// The one access check. See the [module documentation](self).
    pub fn check(
        &self,
        cx: &CallContext,
        request: Request<'_>,
    ) -> Result<Authorization, ContractError> {
        self.decide(cx, request, None)
    }

    /// [`Access::check`] for a step that needs the user's confirmation of
    /// `operation`. The confirmation must have been minted for this
    /// operation, the same caller chain and the same root at the current
    /// epoch; it is consumed whether or not the rest of the check passes.
    pub fn check_confirmed(
        &self,
        cx: &CallContext,
        request: Request<'_>,
        operation: &str,
        confirmation: Option<Confirmation>,
    ) -> Result<Authorization, ContractError> {
        self.decide(cx, request, Some((operation, confirmation)))
    }

    fn decide(
        &self,
        cx: &CallContext,
        request: Request<'_>,
        confirm: Option<(&str, Option<Confirmation>)>,
    ) -> Result<Authorization, ContractError> {
        let result = self.evaluate(cx, request, confirm);
        let agent_session = cx.agent_session();
        let record = match (&result, request.class) {
            (Err(ContractError::Stale), _) if agent_session.is_some() => Some(AuditOutcome::Stale),
            (Err(ContractError::Cancelled), _) if agent_session.is_some() => {
                Some(AuditOutcome::Cancelled)
            }
            (Err(err), _) => Some(AuditOutcome::Denied(reason(err))),
            // Every call in an agent session is recorded (budgeted).
            (Ok(_), _) if agent_session.is_some() => Some(AuditOutcome::Allowed),
            // Reads are too frequent to log one by one; denials always are.
            (Ok(_), AccessClass::Event | AccessClass::Query(_)) => None,
            (Ok(_), _) => Some(AuditOutcome::Allowed),
        };
        if let Some(outcome) = record {
            let target = request
                .path
                .and_then(|p| self.owner_root(p))
                .or_else(|| self.roots.first())
                .map_or_else(|| "-".to_owned(), |r| r.label().to_owned());
            self.audit(AuditEntry {
                origin: cx.origin().record(),
                delegates: cx.delegates().len(),
                class: request.class,
                target,
                outcome,
                agent_session,
                operation: request.operation,
            });
        }
        result
    }

    /// The agent session axis (ADR 0076, 0077): who the agent is comes
    /// from the caller the host built, the session and generation from the
    /// host-built context. Refusals are typed.
    fn agent_gate(
        &self,
        cx: &CallContext,
        request: Request<'_>,
    ) -> Result<AgentGate, ContractError> {
        let agent = cx.chain().find_map(|c| match c {
            Caller::Agent {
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
        });
        let Some(caller) = agent else {
            // A binding means "this call is the agent's": without the agent
            // as caller it would skip every agent check (AG-011 review F5).
            if cx.agent_session().is_some() {
                return Err(denied(
                    "an agent session binding is made only for the agent's own calls",
                    None,
                ));
            }
            return Ok(AgentGate::Unchanged);
        };
        let Some(binding) = cx.agent_session() else {
            if request.operation.is_some() {
                return Err(denied(
                    "an agent operation is made only in an agent session",
                    Some("a charter the person approves"),
                ));
            }
            if self.agents.is_some_and(|a| a.has_live_run(caller.0)) {
                return Err(denied("the call lost its agent session context", None));
            }
            return Ok(AgentGate::Unchanged);
        };
        if cx.cancel().is_cancelled() {
            return Err(ContractError::Cancelled);
        }
        let agents = self
            .agents
            .ok_or_else(|| agent_refusal_error(&AgentRefusal::NoSession))?;
        // A debugger read outside an operation class is the person's
        // session's state (`debug.observe.user`).
        let class = request.operation.or(match request.class {
            AccessClass::Query(Sensitivity::Debugger) => Some(OperationClass::DebugObserveUser),
            _ => None,
        });
        let charter = agents
            .evaluate(
                binding,
                caller,
                class,
                crate::agent_sessions::Effect::of(&request),
                request.target,
                self.roots,
                std::time::Instant::now(),
            )
            .map_err(|(refusal, _)| agent_refusal_error(&refusal))?;
        if let Some(class) = class
            && !agent_class_allowed(class)
        {
            return Err(agent_refusal_error(&AgentRefusal::Policy(class)));
        }
        // Processes only as the charter's test runs, profiles and listings
        // (AG-013, AG-014): every other task (run_task included) stays out
        // of agent sessions.
        if request.class == AccessClass::Privileged(Privilege::Process)
            && !class.is_some_and(runs_processes)
        {
            return Err(denied(
                "in an agent session, tasks run only through the charter, and only its test runs, profiles, listings and builds",
                Some("the owner's decision at checkpoint AG-006"),
            ));
        }
        Ok(AgentGate::InSession(
            charter.roots().iter().map(|(id, _)| *id).collect(),
        ))
    }

    fn evaluate(
        &self,
        cx: &CallContext,
        request: Request<'_>,
        confirm: Option<(&str, Option<Confirmation>)>,
    ) -> Result<Authorization, ContractError> {
        // A service is allowed for one connection, never for a folder:
        // `service_use` decides, with that connection's permission.
        if matches!(
            request.class,
            AccessClass::Privileged(Privilege::Service(_))
        ) {
            return Err(denied("a service is used through a connection", None));
        }
        // The agent session axis first: a call in a session is held to
        // its charter before anything else.
        let gate = self.agent_gate(cx, request)?;
        // The caller axis, over the whole chain: delegation only narrows.
        let mut sharing = false;
        let mut needs_confirmation = confirm.is_some();
        // An agent operation the session axis admitted (charter, ownership,
        // generation, budgets and the class policy) is the debugger
        // control it names, for the agent caller only.
        // A test run (AG-013) is the process privilege it names, likewise.
        let admitted = matches!(gate, AgentGate::InSession(_))
            && match request.class {
                AccessClass::Privileged(Privilege::DebuggerControl) => request.operation.is_some(),
                AccessClass::Privileged(Privilege::Process) => {
                    request.operation.is_some_and(runs_processes)
                }
                // An approved HTTP request (AG-017) is the network
                // privilege it names, likewise.
                AccessClass::Privileged(Privilege::Network) => {
                    request.operation == Some(OperationClass::HttpSend)
                }
                _ => false,
            };
        for caller in cx.chain() {
            if admitted && matches!(caller, Caller::Agent { .. }) {
                continue;
            }
            match caller_rule(caller, request.class, self.extensions) {
                Rule::Allow => {}
                Rule::AllowSharing => sharing = true,
                Rule::AllowConfirmed => needs_confirmation = true,
                Rule::Deny(reason, needs) => return Err(denied(reason, needs)),
            }
        }
        // The root axis.
        let root = self.decision_root(request.path, sharing)?;
        if let AgentGate::InSession(scope) = &gate
            && !root.is_some_and(|r| scope.contains(&r.id()))
        {
            return Err(denied(
                "this is outside the folders of the agent session's charter",
                None,
            ));
        }
        let (root_path, epoch) = match root {
            Some(r) => (Some(r.root().to_path_buf()), r.epoch()),
            None if request.permission.is_some() || sharing => {
                return Err(denied("no workspace is open", Some("open a folder")));
            }
            None => (None, 0),
        };
        let needed = [
            request.permission,
            sharing.then_some(Permission::ExternalSharing),
        ];
        if let Some(root) = root {
            for permission in needed.into_iter().flatten() {
                if !self.trust.resolve(root.root(), permission).is_granted() {
                    return Err(match permission {
                        Permission::WorkspaceExecution => denied(
                            format!("{} is restricted; trust it to run its tools", root.label()),
                            Some("trust the folder"),
                        ),
                        Permission::ExternalSharing => denied(
                            format!(
                                "sharing {} with external services is turned off",
                                root.label()
                            ),
                            Some("allow sharing for the folder"),
                        ),
                    });
                }
            }
        }
        if needs_confirmation {
            let (operation, token) = confirm.unwrap_or(("", None));
            let chain: Vec<CallerRecord> = cx.chain().map(Caller::record).collect();
            self.consume_confirmation(token, operation, &chain, root_path.as_deref(), epoch)?;
        }
        Ok(Authorization {
            permission: request.permission,
            class: request.class,
            origin: cx.origin().record(),
            root: root_path.unwrap_or_default(),
            epoch,
            sharing,
        })
    }

    /// The root that decides: the one owning `path`, else (for a call
    /// that must share) the first folder that allows sharing, each item
    /// it then returns being checked against its own folder, else the
    /// first folder.
    fn decision_root(
        &self,
        path: Option<&Path>,
        sharing: bool,
    ) -> Result<Option<&'_ crate::workspace::Workspace>, ContractError> {
        Ok(match path {
            Some(path) => Some(self.owner_root(path).ok_or_else(|| {
                denied(
                    format!("{} is outside the open folders", path.display()),
                    None,
                )
            })?),
            None if sharing => self
                .roots
                .iter()
                .find(|r| {
                    self.trust
                        .resolve(r.root(), Permission::ExternalSharing)
                        .is_granted()
                })
                .or_else(|| self.roots.first()),
            None => self.roots.first(),
        })
    }

    /// Whether an earlier authorisation still holds: its root is open at
    /// the same epoch and still allows what it needed.
    pub fn is_authorized(&self, authorization: &Authorization) -> bool {
        let Some(root) = authorization.root() else {
            return authorization.permission.is_none() && !authorization.sharing;
        };
        self.roots.iter().any(|w| {
            w.root() == root
                && w.epoch() == authorization.epoch
                && authorization
                    .permission
                    .into_iter()
                    .chain(authorization.sharing.then_some(Permission::ExternalSharing))
                    .all(|p| self.trust.resolve(w.root(), p).is_granted())
        })
    }

    /// Record the user's confirmation of `operation` for `cx` at `path`'s
    /// root (or the first folder). Only frontend hosts call this, after
    /// their own native dialog outside any web content; nothing in the
    /// core does (tested).
    pub fn confirm_for_user(
        &self,
        cx: &CallContext,
        operation: &str,
        path: Option<&Path>,
    ) -> Confirmation {
        let sharing = cx.chain().any(|c| matches!(c, Caller::Agent { .. }));
        let root = self.decision_root(path, sharing).ok().flatten();
        let (root, epoch) = root.map_or((None, 0), |r| (Some(r.root().to_path_buf()), r.epoch()));
        let mut state = self.state.lock();
        state.next_confirmation += 1;
        let id = state.next_confirmation;
        if state.confirmations.len() >= MAX_CONFIRMATIONS {
            state.confirmations.pop_front();
        }
        state.confirmations.push_back(Confirmed {
            id,
            operation: operation.to_owned(),
            chain: cx.chain().map(Caller::record).collect(),
            root,
            epoch,
        });
        Confirmation { id }
    }

    fn consume_confirmation(
        &self,
        token: Option<Confirmation>,
        operation: &str,
        chain: &[CallerRecord],
        root: Option<&Path>,
        epoch: u64,
    ) -> Result<(), ContractError> {
        let missing = || {
            denied(
                "this needs your confirmation",
                Some("confirm it in the dialog"),
            )
        };
        let token = token.ok_or_else(missing)?;
        let mut state = self.state.lock();
        let index = state
            .confirmations
            .iter()
            .position(|c| c.id == token.id)
            .ok_or_else(missing)?;
        // Used once, whatever the outcome.
        let confirmed = state.confirmations.remove(index).expect("found");
        if confirmed.operation != operation || confirmed.chain != chain {
            return Err(denied(
                "the confirmation was for something else",
                Some("confirm this operation"),
            ));
        }
        if confirmed.root.as_deref() != root || confirmed.epoch != epoch {
            return Err(ContractError::Stale);
        }
        Ok(())
    }

    /// Use a named elevation on behalf of `cx`: returns the context to do
    /// that step in (the request's context with the feature as delegate).
    /// Recorded in the audit log the first time in a session.
    pub(crate) fn elevate(&self, cx: &CallContext, elevation: Elevation) -> CallContext {
        let entry = ELEVATIONS
            .iter()
            .find(|e| e.elevation == elevation)
            .expect("every elevation is in the table");
        let first = {
            let mut state = self.state.lock();
            let first = !state.elevated.contains(&elevation);
            if first {
                state.elevated.push(elevation);
            }
            first
        };
        if first {
            self.audit(AuditEntry {
                origin: cx.origin().record(),
                delegates: cx.delegates().len(),
                class: AccessClass::Privileged(Privilege::Process),
                target: entry.name.to_owned(),
                outcome: AuditOutcome::Elevated,
                agent_session: cx.agent_session(),
                operation: None,
            });
        }
        cx.delegate(Caller::FirstParty(entry.name), cx.deadline())
            .unwrap_or_else(|| cx.clone())
    }

    /// Record an outcome or a decision made outside [`Access::check`]
    /// (a proposal's approval).
    pub(crate) fn record(
        &self,
        cx: &CallContext,
        class: AccessClass,
        target: String,
        outcome: AuditOutcome,
    ) {
        self.audit(AuditEntry {
            origin: cx.origin().record(),
            delegates: cx.delegates().len(),
            class,
            target,
            outcome,
            agent_session: cx.agent_session(),
            operation: None,
        });
    }

    fn audit(&self, entry: AuditEntry) {
        let mut state = self.state.lock();
        if state.audit.len() >= AUDIT_CAPACITY {
            state.audit.pop_front();
        }
        state.audit.push_back(entry);
    }

    /// The session's recent access decisions (denials, commands,
    /// proposals, privileged steps, elevations), oldest first.
    pub fn access_audit(&self) -> Vec<AuditEntry> {
        self.state.lock().audit.iter().cloned().collect()
    }
    /// The root that owns `path`.
    pub(crate) fn owner_root(&self, path: &Path) -> Option<&crate::workspace::Workspace> {
        crate::workspace::owner_index(
            self.roots.iter().map(crate::workspace::Workspace::root),
            path,
        )
        .map(|i| &self.roots[i])
    }

    /// [`Ide::authorize_scope`]: `permission` at `scope` for the person,
    /// and the scope decisions below the owning root allow `scope` itself.
    pub(crate) fn scope(
        &self,
        permission: Permission,
        scope: &Path,
    ) -> Result<Authorization, String> {
        let request = Request::new(class_of_permission(permission))
            .at(scope)
            .needs(permission);
        let authorization = self.check(&user(), request).map_err(|e| reason(&e))?;
        self.trust
            .scope_check(&authorization.root, permission)
            .allows_scope(scope)?;
        Ok(authorization)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_is_used_by_the_person_within_what_they_allowed() {
        use ide_contracts::ServiceClass as C;
        let agent = Caller::Agent {
            run: 1,
            provider: "p".into(),
            model: "m".into(),
        };
        for class in C::ALL {
            assert!(service_use(&Caller::User, class, true, "Farm").is_ok());
            assert!(service_use(&Caller::User, class, false, "Farm").is_err());
            assert!(service_use(&agent, class, false, "Farm").is_err());
            // Allowed for the person is not allowed for an agent.
            assert_eq!(
                service_use(&agent, class, true, "Farm").is_ok(),
                class == C::Inspect
            );
        }
    }

    #[test]
    fn every_elevation_has_one_row() {
        for elevation in [Elevation::VcsReadOnly, Elevation::ToolProbe] {
            // A new variant must be added above and to the table; the
            // match makes the compiler list it here.
            match elevation {
                Elevation::VcsReadOnly | Elevation::ToolProbe => {}
            }
            let rows = ELEVATIONS
                .iter()
                .filter(|e| e.elevation == elevation)
                .count();
            assert_eq!(rows, 1, "{elevation:?}");
        }
        let mut names: Vec<_> = ELEVATIONS.iter().map(|e| e.name).collect();
        names.dedup();
        assert_eq!(names.len(), ELEVATIONS.len());
    }

    #[test]
    fn caller_rules() {
        let agent = Caller::Agent {
            run: 1,
            provider: "p".into(),
            model: "m".into(),
        };
        let ext = Caller::Extension(ide_contracts::InstallId::new(
            "local-1",
            ide_contracts::ExtensionId::parse("a.b").unwrap(),
        ));
        let none = ide_extensions::ExtensionRegistry::new();
        let all = [
            AccessClass::Event,
            AccessClass::Query(Sensitivity::Structure),
            AccessClass::Query(Sensitivity::Content),
            AccessClass::Query(Sensitivity::Debugger),
            AccessClass::Command,
            AccessClass::Proposal,
            AccessClass::Privileged(Privilege::Process),
            AccessClass::Privileged(Privilege::Network),
            AccessClass::Privileged(Privilege::UnreviewedWrite),
            AccessClass::Privileged(Privilege::DebuggerControl),
            AccessClass::Privileged(Privilege::Secret),
        ];
        for class in all {
            assert!(matches!(
                caller_rule(&Caller::User, class, &none),
                Rule::Allow
            ));
            assert!(matches!(
                caller_rule(&Caller::FirstParty("x"), class, &none),
                Rule::Allow
            ));
            assert!(matches!(caller_rule(&ext, class, &none), Rule::Deny(..)));
            let expected = match class {
                AccessClass::Event | AccessClass::Query(_) | AccessClass::Proposal => "sharing",
                AccessClass::Privileged(Privilege::Process) => "confirmed",
                _ => "deny",
            };
            let got = match caller_rule(&agent, class, &none) {
                Rule::Allow => "allow",
                Rule::AllowSharing => "sharing",
                Rule::AllowConfirmed => "confirmed",
                Rule::Deny(..) => "deny",
            };
            assert_eq!(got, expected, "{class:?}");
        }
    }
}
