//! The capability registry (PF-009, ADR 0051): one registered,
//! access-checked way to ask the core a question.
//!
//! An entry is a [`CapabilityDescriptor`] (id, version, contract, schema,
//! access class, cost hints, limits, origin) and a handler. Three views
//! read the same entries:
//!
//! - **queries**: any caller with access ([`Ide::call_capability`]);
//! - **AI tools**: entries flagged as offered to models
//!   ([`CapabilityRegistry::tools`]), which is the whole tool list an agent
//!   run sees;
//! - **context sources**: entries with a [`ContextRole`], asked in priority
//!   order by context collection ([`CapabilityRegistry::context_sources`]).
//!
//! Every call is checked by the access check with the class the entry was
//! registered with, never one the call claims. Background callers (agents,
//! extensions) are held to per-caller limits on calls in flight and calls
//! per minute, and their scans queue behind the user's on the scan pool,
//! so a flood cannot starve the person (invariant I-10). Results are
//! bounded and marked when cut, every call has a deadline, and a result
//! computed for an older document revision or permission epoch is dropped
//! as stale (I-9).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ide_ai::host::{ContextItem, ContextRequest, ContextSourceInfo, HostError};
use ide_ai::tools::{
    ExecutionPlan, ToolAccess, ToolDef, ToolError, ToolErrorKind, ToolInput, ToolLimits,
    ToolOutput, ToolStart, Validator,
};
use ide_contracts::{AccessClass, Budget, CapabilityDescriptor, Origin, TimeBudget};

use crate::Ide;
use crate::access::{CallContext, Caller};
use crate::ai_tools::{AgentTools, ToolSession};

pub use ide_contracts::{ContextRole, CostHints, valid_capability_id};

/// Starts a query or tool call. Returns its result, or `Pending` with the
/// session told how to finish it.
pub type StartFn = fn(
    &mut ToolSession<'_>,
    u64,
    &ToolInput,
    &ToolLimits,
    Option<&ExecutionPlan>,
) -> Result<ToolStart, ToolError>;

/// Finishes a pending call started by a [`StartFn`] that registered it
/// with [`ToolSession::pend`].
pub type PollFn = fn(&mut ToolSession<'_>, u64) -> Option<Result<ToolOutput, ToolError>>;

/// Reads one piece of context.
pub type FetchFn = fn(&Ide, &ContextRequest) -> Result<ContextItem, HostError>;

/// Estimates the size of a piece of context in bytes without reading it,
/// when it can.
pub type EstimateFn = fn(&Ide, &ContextRequest) -> Option<u64>;

/// A handler compiled into Sorite.
#[derive(Debug, Clone, Copy)]
pub enum NativeCapability {
    Query {
        /// The subsystem that answers (diagnostics, listings).
        owner: &'static str,
        validate: Validator,
        start: StartFn,
    },
    Context {
        owner: &'static str,
        fetch: FetchFn,
        estimate: EstimateFn,
    },
}

/// Who answers a capability: the same four kinds as commands. Only native
/// handlers run in this build; the others are refused at registration
/// until an extension runtime or adapter is approved.
#[derive(Debug, Clone, Copy)]
pub enum CapabilityHandler {
    Native(NativeCapability),
    /// Answered from data in a manifest.
    Declarative,
    /// Answered by a frontend.
    Frontend,
    /// Answered by an extension host or adapter over a boundary.
    Endpoint,
}

impl CapabilityHandler {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            CapabilityHandler::Native(_) => "native",
            CapabilityHandler::Declarative => "declarative",
            CapabilityHandler::Frontend => "frontend",
            CapabilityHandler::Endpoint => "endpoint",
        }
    }
}

/// One registered capability.
#[derive(Debug, Clone)]
pub struct Capability {
    pub descriptor: CapabilityDescriptor,
    pub handler: CapabilityHandler,
}

impl Capability {
    /// The tool definition models see, for entries offered as tools.
    pub fn tool_def(&self) -> Option<ToolDef> {
        let d = &self.descriptor;
        let CapabilityHandler::Native(NativeCapability::Query { validate, .. }) = self.handler
        else {
            return None;
        };
        d.tool.then(|| ToolDef {
            id: d.id.clone(),
            version: d.version,
            description: d.description.clone(),
            input_schema: d.input_schema.clone(),
            output: d.output.clone(),
            access: tool_access(d.class),
            limits: tool_limits(&d.limits),
            validate,
        })
    }
}

/// How the agent authorizes a tool of `class`.
pub fn tool_access(class: AccessClass) -> ToolAccess {
    match class {
        AccessClass::Query(ide_contracts::Sensitivity::Debugger) => ToolAccess::Debugger,
        AccessClass::Proposal => ToolAccess::Propose,
        // Agent session operations: the charter admits them (ADR 0076).
        AccessClass::Privileged(ide_contracts::Privilege::DebuggerControl) => ToolAccess::Charter,
        AccessClass::Privileged(_) => ToolAccess::Execute,
        _ => ToolAccess::Read,
    }
}

/// A descriptor's budget as the limits a call is held to.
pub fn tool_limits(budget: &Budget) -> ToolLimits {
    let size = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    ToolLimits {
        max_input_bytes: size(budget.max_input_bytes),
        max_output_bytes: size(budget.max_output_bytes),
        max_items: usize::try_from(budget.max_items).unwrap_or(usize::MAX),
        timeout: budget.time.duration(),
    }
}

/// Limits as a descriptor budget.
pub fn budget(input: usize, output: usize, items: u32, time: Duration) -> Budget {
    Budget {
        max_input_bytes: input as u64,
        max_output_bytes: output as u64,
        max_items: items,
        time: TimeBudget::from_duration(time),
    }
}

/// Why an entry was not registered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CapabilityRegisterError {
    #[error("capability `{id}` from {new} is already registered by {existing}")]
    Duplicate {
        id: String,
        existing: String,
        new: String,
    },
    #[error("`{id}` is not a capability id (`namespace.name`, lowercase)")]
    InvalidId { id: String },
    #[error("`{id}` cannot be registered with a {kind} handler in this build")]
    HandlerNotAllowed { id: String, kind: &'static str },
    #[error("`{id}`: {why}")]
    Inconsistent { id: String, why: &'static str },
}

/// Counters of one origin or caller (saturating).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CapabilityCounters {
    pub calls: u64,
    pub denials: u64,
    pub failures: u64,
    /// Owner-thread and waiting time of finished calls, in microseconds.
    pub micros: u64,
    /// Bytes of results returned.
    pub bytes: u64,
}

#[derive(Debug, Default)]
struct AtomicCounters {
    calls: AtomicU64,
    denials: AtomicU64,
    failures: AtomicU64,
    micros: AtomicU64,
    bytes: AtomicU64,
}

impl AtomicCounters {
    fn snapshot(&self) -> CapabilityCounters {
        CapabilityCounters {
            calls: self.calls.load(Ordering::Relaxed),
            denials: self.denials.load(Ordering::Relaxed),
            failures: self.failures.load(Ordering::Relaxed),
            micros: self.micros.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
        }
    }
}

/// Origins and callers counted one by one; the rest share one entry.
const MAX_COUNTED: usize = 64;
/// The shared entry past [`MAX_COUNTED`].
pub const OTHER: &str = "other";

/// Bounded per-key counters, safe to bump through `&self` (context is
/// read through `&Ide`).
#[derive(Debug, Default)]
struct CounterTable {
    keys: std::sync::Mutex<Vec<(String, std::sync::Arc<AtomicCounters>)>>,
}

impl CounterTable {
    fn entry(&self, key: &str) -> std::sync::Arc<AtomicCounters> {
        let mut keys = self.keys.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((_, c)) = keys.iter().find(|(k, _)| k == key) {
            return c.clone();
        }
        let key = if keys.len() >= MAX_COUNTED {
            OTHER
        } else {
            key
        };
        if let Some((_, c)) = keys.iter().find(|(k, _)| k == key) {
            return c.clone();
        }
        let counters = std::sync::Arc::new(AtomicCounters::default());
        keys.push((key.to_owned(), counters.clone()));
        counters
    }

    fn snapshot(&self) -> Vec<(String, CapabilityCounters)> {
        let keys = self.keys.lock().unwrap_or_else(|p| p.into_inner());
        keys.iter()
            .map(|(k, c)| (k.clone(), c.snapshot()))
            .collect()
    }
}

/// The registry: entries in registration order with an index by id.
#[derive(Debug, Default)]
pub struct CapabilityRegistry {
    entries: Vec<Capability>,
    index: HashMap<String, usize>,
    origins: CounterTable,
    callers: CounterTable,
}

/// A label for an origin, for counters and errors.
pub fn origin_label(origin: &Origin) -> String {
    match origin {
        Origin::BuiltIn => "built-in".into(),
        Origin::Extension { id } => format!("extension {id}"),
        Origin::External { adapter, name } => format!("adapter {adapter} ({name})"),
        _ => "unknown origin".into(),
    }
}

/// A stable key for a caller (never derived from request data).
pub fn caller_key(caller: &Caller) -> String {
    match caller {
        Caller::User => "user".into(),
        Caller::FirstParty(feature) => format!("first-party:{feature}"),
        Caller::Extension(install) => format!("extension:{}", install.key()),
        Caller::Agent { run, .. } => format!("agent:{run}"),
        _ => "unknown".into(),
    }
}

/// Filters for [`CapabilityRegistry::list`].
#[derive(Debug, Clone, Default)]
pub struct CapabilityFilter {
    pub tools_only: bool,
    pub context_only: bool,
    pub origin: Option<Origin>,
    pub class: Option<AccessClass>,
}

impl CapabilityRegistry {
    /// Add an entry. Refuses duplicates (naming both origins), bad ids,
    /// handlers this build does not run, and inconsistent roles.
    pub fn register(&mut self, capability: Capability) -> Result<(), CapabilityRegisterError> {
        let d = &capability.descriptor;
        let id = d.id.clone();
        if !valid_capability_id(&id) {
            return Err(CapabilityRegisterError::InvalidId { id });
        }
        if let Some(&at) = self.index.get(&id) {
            return Err(CapabilityRegisterError::Duplicate {
                id,
                existing: origin_label(&self.entries[at].descriptor.origin),
                new: origin_label(&d.origin),
            });
        }
        let CapabilityHandler::Native(native) = capability.handler else {
            return Err(CapabilityRegisterError::HandlerNotAllowed {
                id,
                kind: capability.handler.kind(),
            });
        };
        let inconsistent = |why| {
            Err(CapabilityRegisterError::Inconsistent {
                id: id.clone(),
                why,
            })
        };
        match native {
            NativeCapability::Context { .. } => {
                if d.context.is_none() || d.tool {
                    return inconsistent("a context source has a context role and is not a tool");
                }
                if !matches!(d.class, AccessClass::Query(_)) {
                    return inconsistent("a context source reads; its class is a query class");
                }
            }
            NativeCapability::Query { .. } => {
                if d.context.is_some() {
                    return inconsistent("a query handler cannot be a context source");
                }
                if !d.tool && !matches!(d.class, AccessClass::Query(_)) {
                    return inconsistent("an entry that is not a tool must be a query");
                }
            }
        }
        if d.limits.max_output_bytes == 0 || d.limits.time.duration().is_zero() {
            return inconsistent("every entry declares an output bound and a time limit");
        }
        self.origins
            .entry(&origin_label(&d.origin))
            .calls
            .fetch_add(0, Ordering::Relaxed);
        self.index.insert(id, self.entries.len());
        self.entries.push(capability);
        Ok(())
    }

    /// Remove an entry; calls in flight finish as unavailable.
    pub fn unregister(&mut self, id: &str) -> Option<Capability> {
        let at = self.index.remove(id)?;
        let removed = self.entries.remove(at);
        for (index, entry) in self.entries.iter().enumerate().skip(at) {
            self.index.insert(entry.descriptor.id.clone(), index);
        }
        Some(removed)
    }

    pub fn get(&self, id: &str) -> Option<&Capability> {
        self.index.get(id).map(|&at| &self.entries[at])
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Descriptors matching `filter`, in registration order.
    pub fn list(&self, filter: &CapabilityFilter) -> Vec<&CapabilityDescriptor> {
        self.entries
            .iter()
            .map(|c| &c.descriptor)
            .filter(|d| !filter.tools_only || d.tool)
            .filter(|d| !filter.context_only || d.context.is_some())
            .filter(|d| filter.origin.as_ref().is_none_or(|o| *o == d.origin))
            .filter(|d| filter.class.is_none_or(|c| c == d.class))
            .collect()
    }

    /// The AI tool view: every entry offered to models.
    pub fn tools(&self) -> Vec<ToolDef> {
        self.entries
            .iter()
            .filter_map(Capability::tool_def)
            .collect()
    }

    /// The context view: every registered source with its priority.
    pub fn context_sources(&self) -> Vec<ContextSourceInfo> {
        self.entries
            .iter()
            .filter_map(|c| {
                c.descriptor.context.map(|role| ContextSourceInfo {
                    id: c.descriptor.id.clone().into(),
                    priority: role.priority,
                })
            })
            .collect()
    }

    /// Calls, denials, failures, time and bytes by origin.
    pub fn origin_counters(&self) -> Vec<(String, CapabilityCounters)> {
        self.origins.snapshot()
    }

    /// The same counters by caller.
    pub fn caller_counters(&self) -> Vec<(String, CapabilityCounters)> {
        self.callers.snapshot()
    }

    fn count(&self, origin: &Origin, caller: &str, f: impl Fn(&AtomicCounters)) {
        f(&self.origins.entry(&origin_label(origin)));
        f(&self.callers.entry(caller));
    }
}

/// Bounds on one background caller (agents, extensions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallerLimits {
    /// Calls started and not finished.
    pub max_in_flight: usize,
    /// Calls started in any minute.
    pub max_per_minute: usize,
}

impl Default for CallerLimits {
    fn default() -> Self {
        Self {
            max_in_flight: 4,
            max_per_minute: 120,
        }
    }
}

#[derive(Debug, Default)]
struct CallerUse {
    in_flight: usize,
    recent: VecDeque<Instant>,
}

/// A query call in flight for a caller other than an agent run.
#[derive(Debug)]
struct Call {
    caller: String,
    cx: CallContext,
    id: String,
    deadline: Option<Instant>,
    limits: ToolLimits,
    /// The document and revision the call read, when it names one.
    basis: Option<(crate::documents::DocumentId, u64)>,
    epoch: u64,
}

/// The finished state of a query call.
pub type CallResult = Result<ToolOutput, ToolError>;

/// Registry, per-caller limits, and query calls in flight: the
/// capabilities subsystem.
#[derive(Debug, Default)]
pub struct CapabilityState {
    pub(crate) registry: CapabilityRegistry,
    limits: CallerLimits,
    callers: HashMap<String, CallerUse>,
    calls: BTreeMap<u64, Call>,
    done: BTreeMap<u64, CallResult>,
    /// Host-side call state per query caller (shared files, pending work).
    sessions: HashMap<String, AgentTools>,
    next: u64,
}

impl CapabilityState {
    /// The registry with every built-in entry.
    pub(crate) fn builtin() -> Self {
        let mut state = Self::default();
        for capability in crate::capability_handlers::builtin() {
            let id = capability.descriptor.id.clone();
            if let Err(err) = state.registry.register(capability) {
                debug_assert!(false, "built-in capability {id}: {err}");
            }
        }
        state
    }

    /// The query `id` with its checked arguments.
    fn query_input(
        &self,
        id: &str,
        args: &serde_json::Value,
    ) -> Result<(ToolDef, ToolInput), ToolError> {
        let entry = self.registry.get(id).ok_or_else(|| {
            ToolError::new(
                ToolErrorKind::UnknownTool,
                format!("no capability `{id}` is registered"),
            )
        })?;
        if !matches!(entry.descriptor.class, AccessClass::Query(_)) {
            return Err(ToolError::new(
                ToolErrorKind::Denied,
                format!("`{id}` proposes or acts; it is not callable as a query"),
            ));
        }
        let def = entry.tool_def_any().ok_or_else(|| {
            ToolError::new(ToolErrorKind::Unavailable, format!("`{id}` is not a query"))
        })?;
        let input = ide_ai::tools::check_call(&def, args)?;
        Ok((def, input))
    }

    /// Whether `id` is a query that can be asked without arguments, as a
    /// view or status item asks it.
    pub(crate) fn answers_without_arguments(&self, id: &str) -> Result<(), String> {
        self.query_input(id, &serde_json::json!({}))
            .map(|_| ())
            .map_err(|e| e.message)
    }

    /// A ticket whose answer is `content`, for data the host has at hand
    /// and serves the way a query's answer arrives.
    pub(crate) fn answered(&mut self, content: String) -> CallTicket {
        self.next += 1;
        let output = ToolOutput {
            content,
            items: 1,
            truncated: false,
            files: Vec::new(),
            debugger: None,
        };
        self.done.insert(self.next, Ok(output));
        CallTicket(self.next)
    }

    /// Answer a context request from its registered source.
    pub(crate) fn fetch_context(
        &self,
        ide: &Ide,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let Some(entry) = self.registry.get(request.source()) else {
            return Err(HostError::Unavailable(
                "no registered context source provides it".into(),
            ));
        };
        let CapabilityHandler::Native(NativeCapability::Context { fetch, .. }) = entry.handler
        else {
            return Err(HostError::Unavailable(
                "that entry is not a context source".into(),
            ));
        };
        let started = Instant::now();
        let result = fetch(ide, request);
        let origin = &entry.descriptor.origin;
        self.registry.count(origin, "context", |c| {
            c.calls.fetch_add(1, Ordering::Relaxed);
            c.micros
                .fetch_add(micros(started.elapsed()), Ordering::Relaxed);
            match &result {
                Ok(item) => {
                    c.bytes.fetch_add(item.text.len() as u64, Ordering::Relaxed);
                }
                Err(HostError::Denied(_)) => {
                    c.denials.fetch_add(1, Ordering::Relaxed);
                }
                Err(_) => {
                    c.failures.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
        result
    }

    /// The estimated size of a context request, from its source.
    pub(crate) fn estimate_context(&self, ide: &Ide, request: &ContextRequest) -> Option<u64> {
        match self.registry.get(request.source())?.handler {
            CapabilityHandler::Native(NativeCapability::Context { estimate, .. }) => {
                estimate(ide, request)
            }
            _ => None,
        }
    }

    /// Admit one call of a background caller, or refuse it with a typed
    /// limit error. The person is never limited here.
    pub(crate) fn admit(&mut self, caller: &Caller, now: Instant) -> Result<(), ToolError> {
        if !background(caller) {
            return Ok(());
        }
        let limits = self.limits;
        let usage = self.callers.entry(caller_key(caller)).or_default();
        while usage
            .recent
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= Duration::from_secs(60))
        {
            usage.recent.pop_front();
        }
        if usage.in_flight >= limits.max_in_flight {
            return Err(ToolError::new(
                ToolErrorKind::Limit,
                format!(
                    "at most {} calls may be in flight at once",
                    limits.max_in_flight
                ),
            ));
        }
        if usage.recent.len() >= limits.max_per_minute {
            return Err(ToolError::new(
                ToolErrorKind::Limit,
                format!("at most {} calls a minute", limits.max_per_minute),
            ));
        }
        usage.recent.push_back(now);
        Ok(())
    }

    pub(crate) fn started_pending(&mut self, caller: &Caller) {
        if background(caller) {
            self.callers
                .entry(caller_key(caller))
                .or_default()
                .in_flight += 1;
        }
    }

    pub(crate) fn finished_pending(&mut self, caller: &Caller) {
        if let Some(usage) = self.callers.get_mut(&caller_key(caller)) {
            usage.in_flight = usage.in_flight.saturating_sub(1);
        }
    }

    /// Record a finished call (or refusal) in the counters.
    pub(crate) fn record(
        &self,
        id: &str,
        caller: &Caller,
        started: Instant,
        result: &Result<ToolOutput, ToolError>,
    ) {
        let origin = self
            .registry
            .get(id)
            .map_or(Origin::BuiltIn, |e| e.descriptor.origin.clone());
        self.registry.count(&origin, &caller_key(caller), |c| {
            c.calls.fetch_add(1, Ordering::Relaxed);
            c.micros
                .fetch_add(micros(started.elapsed()), Ordering::Relaxed);
            match result {
                Ok(output) => {
                    c.bytes
                        .fetch_add(output.content.len() as u64, Ordering::Relaxed);
                }
                Err(e) if e.kind == ToolErrorKind::Denied => {
                    c.denials.fetch_add(1, Ordering::Relaxed);
                }
                Err(_) => {
                    c.failures.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
    }

    /// Set the per-caller bounds (tests, the resource monitor's settings).
    pub fn set_caller_limits(&mut self, limits: CallerLimits) {
        self.limits = limits;
    }

    pub fn registry(&self) -> &CapabilityRegistry {
        &self.registry
    }

    /// The files `caller` read below `root`, each at the revision it saw.
    #[cfg(feature = "extension-modules")]
    pub(crate) fn files_read(
        &self,
        caller: &Caller,
        root: &std::path::Path,
    ) -> Vec<(std::path::PathBuf, u64)> {
        let session = self.sessions.get(&caller_key(caller));
        session.map_or_else(Vec::new, |s| s.shared(root))
    }

    /// `caller` calls no more (its run ended): what was kept for it goes.
    /// Its calls are cancelled before.
    pub(crate) fn caller_ended(&mut self, caller: &Caller) {
        self.sessions.remove(&caller_key(caller));
    }

    /// Callers something is kept for.
    pub fn callers(&self) -> usize {
        self.sessions.len()
    }

    /// Query calls in flight.
    pub fn in_flight(&self) -> usize {
        self.calls.len()
    }
}

fn background(caller: &Caller) -> bool {
    matches!(caller, Caller::Agent { .. } | Caller::Extension(_))
}

fn micros(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}

/// Cut `output` to `max` bytes at a char boundary and mark it.
pub(crate) fn bound(mut output: ToolOutput, max: usize) -> ToolOutput {
    const MARKER: &str = "\n[truncated]";
    if output.content.len() > max {
        let mut end = max.saturating_sub(MARKER.len());
        while !output.content.is_char_boundary(end) {
            end -= 1;
        }
        output.content.truncate(end);
        output.content.push_str(MARKER);
        output.truncated = true;
    }
    output
}

impl crate::subsystem::Subsystem for CapabilityState {
    /// Calls in flight that read with a permission that changed end as
    /// stale when polled (their epoch no longer matches); nothing to do
    /// here beyond waking the poller.
    fn permission_changed(&mut self, cx: &mut crate::subsystem::Cx<'_>) {
        if !self.calls.is_empty() {
            cx.mark(crate::invalidations::Invalidation::Ai);
        }
    }

    fn roots_changed(&mut self, cx: &mut crate::subsystem::Cx<'_>) {
        self.permission_changed(cx);
    }

    fn shutdown(&mut self) {
        self.calls.clear();
        self.sessions.clear();
    }
}

pub use crate::shared_ids::CallTicket;

impl Ide {
    /// The capability registry.
    pub fn capability_registry(&self) -> &CapabilityRegistry {
        &self.capabilities.registry
    }

    /// Register a capability (marks the registry invalidation).
    pub fn register_capability(
        &mut self,
        capability: Capability,
    ) -> Result<(), CapabilityRegisterError> {
        self.capabilities.registry.register(capability)?;
        self.mark(crate::invalidations::Invalidation::Registry {
            registry: crate::invalidations::RegistryKind::Capabilities,
        });
        Ok(())
    }

    /// Remove a capability; its calls in flight end as unavailable.
    pub fn unregister_capability(&mut self, id: &str) -> Option<Capability> {
        let removed = self.capabilities.registry.unregister(id)?;
        let tickets: Vec<u64> = self
            .capabilities
            .calls
            .iter()
            .filter(|(_, c)| c.id == id)
            .map(|(t, _)| *t)
            .collect();
        for ticket in tickets {
            self.cancel_capability(CallTicket(ticket));
            self.capabilities.done.insert(
                ticket,
                Err(ToolError::new(
                    ToolErrorKind::Unavailable,
                    format!("`{id}` was unregistered"),
                )),
            );
        }
        self.mark(crate::invalidations::Invalidation::Registry {
            registry: crate::invalidations::RegistryKind::Capabilities,
        });
        Some(removed)
    }

    /// The access class `id` was registered with.
    pub fn capability_class(&self, id: &str) -> Option<AccessClass> {
        self.capabilities
            .registry
            .get(id)
            .map(|c| c.descriptor.class)
    }

    /// Per-caller limits (tests and settings).
    pub fn set_capability_caller_limits(&mut self, limits: CallerLimits) {
        self.capabilities.set_caller_limits(limits);
    }

    /// Size estimate of a context request from its registered source.
    pub fn estimate_context(&self, request: &ContextRequest) -> Option<u64> {
        self.capabilities.estimate_context(self, request)
    }

    /// Ask a registered query as `cx`. The arguments are validated
    /// against the entry, the access check runs with the entry's class,
    /// and background callers are held to their limits. Proposal and
    /// privileged entries are not queries and are refused here.
    pub fn call_capability(
        &mut self,
        cx: &CallContext,
        id: &str,
        args: serde_json::Value,
    ) -> Result<CallTicket, ToolError> {
        let now = Instant::now();
        let (def, input) = match self.query_input(id, &args) {
            Ok(found) => found,
            Err(err) => {
                // Refused before the handler: counted here. Everything
                // after is counted by the session.
                self.capabilities
                    .record(id, cx.origin(), now, &Err(err.clone()));
                return Err(err);
            }
        };
        self.capabilities.next += 1;
        let ticket = self.capabilities.next;
        let key = caller_key(cx.origin());
        let basis = self.call_basis(&input);
        let mut tools = self
            .capabilities
            .sessions
            .remove(&key)
            .unwrap_or_else(|| AgentTools::for_caller(cx.clone()));
        // Every call is checked as its own context (an agent session and
        // its generation can differ from the call that made this entry).
        tools.set_caller(cx.clone());
        let started = {
            let mut session = ToolSession {
                ide: self,
                tools: &mut tools,
            };
            ide_ai::tools::ToolHost::start_tool(&mut session, ticket, &input, &def.limits, None)
        };
        self.capabilities.sessions.insert(key.clone(), tools);
        let deadline = cx
            .deadline()
            .min(crate::access::Deadline::after(now, def.limits.timeout));
        match started? {
            ToolStart::Done(output) => {
                let output = bound(output, def.limits.max_output_bytes);
                self.capabilities.done.insert(ticket, Ok(output));
            }
            ToolStart::Pending => {
                self.capabilities.calls.insert(
                    ticket,
                    Call {
                        caller: key,
                        cx: cx.clone(),
                        id: id.to_owned(),
                        deadline: deadline.instant(),
                        limits: def.limits,
                        basis,
                        epoch: self.permission_epoch(),
                    },
                );
            }
        }
        Ok(CallTicket(ticket))
    }

    /// The entry's definition and the validated input, for a query.
    fn query_input(
        &self,
        id: &str,
        args: &serde_json::Value,
    ) -> Result<(ToolDef, ToolInput), ToolError> {
        self.capabilities.query_input(id, args)
    }

    /// Call `ticket` of caller `key` answers from the documents as they
    /// are now, not as they were when it was made (its wait ended).
    pub(crate) fn rebase_capability_call(&mut self, ticket: u64, key: &str, input: &ToolInput) {
        let basis = self.call_basis(input);
        if let Some(call) = self.capabilities.calls.get_mut(&ticket)
            && call.caller == key
        {
            call.basis = basis;
        }
    }

    /// Why a call about `doc` found no answer in time. A language server
    /// that still reads the project is worth waiting for, not asking again.
    fn past_time_limit(&self, doc: Option<crate::documents::DocumentId>) -> String {
        use ide_languages::lsp::Readiness;
        let limit = "the call ran past its time limit";
        match doc
            .and_then(|d| self.document_readiness(d))
            .map(|r| r.state)
        {
            Some(Readiness::Loading(doing)) => format!(
                "{limit}: the language server is still reading the project ({doing}). Call \
                 sorite.open_for_analysis for the file with `wait` set to true, then ask again"
            ),
            _ => limit.to_owned(),
        }
    }

    /// The open document a call names, with its revision now.
    fn call_basis(&self, input: &ToolInput) -> Option<(crate::documents::DocumentId, u64)> {
        let root = self.workspace()?.root().to_path_buf();
        let path = root.join(input.paths().first()?);
        let doc = self.documents().find(|d| d.path == path)?;
        Some((doc.id, doc.revision().0))
    }

    /// The result of a call, once. A cancelled call, one past its deadline
    /// and one whose document or permissions changed end with a typed
    /// error; the late result is dropped.
    pub fn poll_capability(&mut self, ticket: CallTicket) -> Option<CallResult> {
        if let Some(done) = self.capabilities.done.remove(&ticket.0) {
            return Some(done);
        }
        let call = self.capabilities.calls.get(&ticket.0)?;
        if call.cx.cancel().is_cancelled() {
            self.cancel_capability(ticket);
            return Some(Err(ToolError::new(
                ToolErrorKind::Cancelled,
                "the caller cancelled the call",
            )));
        }
        if call.deadline.is_some_and(|d| Instant::now() >= d) {
            let why = self.past_time_limit(call.basis.map(|(doc, _)| doc));
            self.cancel_capability(ticket);
            return Some(Err(ToolError::new(ToolErrorKind::Limit, why)));
        }
        let key = call.caller.clone();
        let mut tools = self.capabilities.sessions.remove(&key)?;
        let polled = {
            let mut session = ToolSession {
                ide: self,
                tools: &mut tools,
            };
            ide_ai::tools::ToolHost::poll_tool(&mut session, ticket.0)
        };
        self.capabilities.sessions.insert(key, tools);
        let result = polled?;
        let call = self.capabilities.calls.get(&ticket.0)?;
        let stale = call.epoch != self.permission_epoch()
            || call.basis.is_some_and(|(doc, revision)| {
                self.document(doc)
                    .is_none_or(|d| d.revision().0 != revision)
            });
        let max = call.limits.max_output_bytes;
        let result = if stale {
            Err(ToolError::new(
                ToolErrorKind::Stale,
                "the document or permissions changed while the call ran",
            ))
        } else {
            result.map(|output| bound(output, max))
        };
        self.end_call(ticket.0, result.clone());
        self.capabilities.done.remove(&ticket.0);
        Some(result)
    }

    /// Whether `ticket` names a call that has not answered yet.
    pub fn capability_call_pending(&self, ticket: CallTicket) -> bool {
        self.capabilities.calls.contains_key(&ticket.0)
            && !self.capabilities.done.contains_key(&ticket.0)
    }

    /// Stop a call; its result, if it arrives, is dropped.
    pub fn cancel_capability(&mut self, ticket: CallTicket) {
        self.capabilities.done.remove(&ticket.0);
        let Some(call) = self.capabilities.calls.get(&ticket.0) else {
            return;
        };
        let key = call.caller.clone();
        if let Some(mut tools) = self.capabilities.sessions.remove(&key) {
            let mut session = ToolSession {
                ide: self,
                tools: &mut tools,
            };
            ide_ai::tools::ToolHost::cancel_tool(&mut session, ticket.0);
            self.capabilities.sessions.insert(key, tools);
        }
        self.end_call(
            ticket.0,
            Err(ToolError::new(ToolErrorKind::Cancelled, "cancelled")),
        );
        self.capabilities.done.remove(&ticket.0);
    }

    fn end_call(&mut self, ticket: u64, result: CallResult) {
        if self.capabilities.calls.remove(&ticket).is_some() {
            self.capabilities.done.insert(ticket, result);
        }
    }
}

impl Capability {
    /// The query's definition whether or not it is offered to models (the
    /// validator and limits a query call uses).
    fn tool_def_any(&self) -> Option<ToolDef> {
        let mut copy = self.clone();
        copy.descriptor.tool = true;
        copy.tool_def()
    }
}

/// The tool view of a freshly started registry (tests and tools that have
/// no session at hand). A running session's list is [`Ide::tool_registry`].
pub fn builtin_tool_registry() -> ide_ai::tools::ToolRegistry {
    ide_ai::tools::ToolRegistry::new(CapabilityState::builtin().registry.tools())
}

impl Ide {
    /// The tools an agent run would be offered now.
    pub fn tool_registry(&self) -> ide_ai::tools::ToolRegistry {
        ide_ai::tools::ToolRegistry::new(self.capabilities.registry.tools())
    }
}

impl Ide {
    /// What changed since the caller of `cx` read it (AW-012), for a
    /// caller whose calls come through the capability registry (external
    /// agents); `None` while its context holds.
    pub(crate) fn caller_staleness(&self, cx: &CallContext) -> Option<String> {
        let tools = self.capabilities.sessions.get(&caller_key(cx.origin()))?;
        let report = self.agent_staleness(&[], tools.revisions());
        (!report.is_empty()).then(|| report.summary())
    }
}

impl Ide {
    /// Callers whose reads and counts are kept (an external agent's until
    /// its run ends).
    pub fn capability_callers(&self) -> usize {
        self.capabilities.callers()
    }

    /// Query calls started and not yet finished.
    pub fn capabilities_in_flight(&self) -> usize {
        self.capabilities.in_flight()
    }
}
