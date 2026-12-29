//! Services (ADR 0067): resources outside the workspace, shown as trees
//! that are read as they are opened.
//!
//! A service *kind* is data: its resource kinds, actions and facets come
//! from an extension's manifest (`[[contributes.services]]`). A *provider*
//! is code compiled into Sorite that answers for one kind. This subsystem
//! owns everything between them and the window: connections, the cache of
//! what was read, the watch that says what changed, and the record of
//! every operation. It knows no service by name.
//!
//! The owner thread only does bookkeeping. Calls run on their own threads
//! with a deadline and a cancellation token, and every reply is bounded
//! and cleaned before it is stored. Nothing is read, connected or watched
//! while no Services view is shown: [`IDLE_GRACE`] after the last one is
//! hidden, watches stop and what was read is dropped.
//!
//! A connection is used for what the person allowed and nothing else
//! ([`connections`], ADR 0068). Every call is checked against that when it
//! starts: [`ServicesState::start`] and [`ServicesState::follow`] are the
//! only two places that reach a provider.

mod connections;
mod exec;
mod files;
mod left;
pub(crate) use exec::Tool;
mod runs;
mod streams;
#[cfg(any(test, feature = "testing"))]
pub mod synthetic;
mod workers;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_contracts::services::{
    CallProgram, CallSecrets, ChangeSink, ConnectionContext, ConnectionInfo, OperationProgress,
    OperationSink, RunBegun, ServiceFiles, ServiceProvider,
};
use ide_contracts::{
    ActionNeeds, CallContext, Caller, CancelToken, ChildrenRequest, ContractError, Deadline,
    Detail, DetailSection, MAX_CHANGED_NODES, MAX_PLAN, MAX_SERVICE_PAGE, NodeId, OperationEnd,
    ProgramCall, ResourceNode, RunPlan, RunRequest, ServiceAction, ServiceClass,
    ServiceConnectionId, ServiceFilter, ServiceKindDescriptor, bound_nodes, check_fields,
    service_line,
};

use crate::Ide;
use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};
pub use connections::{
    Access, AccessAsk, AccessRequest, ConnectionDraft, MAX_SUGGESTIONS, REMOTE_REFUSED,
    RETRY_FIRST, RETRY_MOST, SUGGESTIONS_FILE, ServiceSuggestion,
};
pub use files::{MAX_SERVICE_FILES, ServiceFileView};
pub use left::{KEEP_LEFT, REMOVE_LEFT};
pub(crate) use runs::ServicePreview;
pub use runs::{MAX_SERVICE_RUNS, ServiceRunState, ServiceRunTerms, ServiceRunView};
pub use streams::{
    MAX_SAMPLES, MAX_SERIES, MAX_STREAMS, MAX_STREAMS_ALL, MeasuredView, STREAM_GRACE,
    STREAM_INTERVAL, SeriesView, StreamState, StreamView,
};
use workers::Workers;

/// Resources kept of one connection.
pub const MAX_CACHED_NODES: usize = 20_000;
/// Resources kept over every connection.
pub const MAX_CACHED_NODES_ALL: usize = 100_000;
/// Calls of one connection running at once.
pub const MAX_CALLS: usize = 8;
/// Of those, operations, so that long ones never stop the tree.
pub const MAX_OPERATION_CALLS: usize = 4;
/// Calls running at once over every connection.
pub const MAX_CALLS_ALL: usize = workers::MAX_WORKERS;
/// Calls waiting for a place; more are refused.
pub const MAX_PENDING_CALLS: usize = 128;
/// Connections in use at once.
pub const MAX_CONNECTED: usize = 8;
/// Connections known.
pub const MAX_CONNECTIONS: usize = 64;
/// Operations remembered per connection, the oldest finished ones dropped.
pub const MAX_OPERATIONS: usize = 100;
/// Details kept per connection.
pub const MAX_DETAILS: usize = 8;
/// How long a read may take.
pub const READ_TIME: Duration = Duration::from_secs(30);
/// Changes are taken from a watch at most this often.
pub const CHANGE_INTERVAL: Duration = Duration::from_millis(250);
/// After the last view is hidden, connections stay this long.
pub const IDLE_GRACE: Duration = Duration::from_secs(30);
/// The surface that wakes extensions when the Services window is shown.
pub const SERVICES_SURFACE: &str = "sorite.services/services";
/// The Services tool window.
pub const SERVICES_VIEW: &str = "services";

/// Where a connection stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ConnectionState {
    /// Not in use: nothing shows it.
    #[default]
    Idle,
    /// The person has to allow it first, and why.
    NeedsAccess(String),
    /// The person disconnected it.
    Disconnected,
    Connecting,
    /// What answered, for people.
    Connected(String),
    Unavailable(String),
}

/// A service kind this build knows.
#[derive(Debug, Clone)]
pub struct ServiceKindView {
    pub descriptor: Arc<ServiceKindDescriptor>,
    /// Why nothing can use it, when so.
    pub off: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ConnectionView {
    pub id: ServiceConnectionId,
    pub name: String,
    pub kind: Arc<ServiceKindDescriptor>,
    pub connection_kind: String,
    pub settings: Arc<BTreeMap<String, String>>,
    /// Secret fields that have a value.
    pub secrets: BTreeSet<String>,
    /// Where the person is signed in for it, and as whom.
    pub sign_ins: Arc<BTreeMap<String, String>>,
    /// What the person allowed.
    pub access: Option<Access>,
    pub target: ide_contracts::ExecutionTarget,
    /// What the last test by the person said.
    pub tested: Option<Result<String, String>>,
    pub state: ConnectionState,
    pub filter: ServiceFilter,
    /// Grows when everything read from the service was given up.
    pub epoch: u64,
    /// Why changes are not followed, when they are not.
    pub unwatched: Option<String>,
}

/// The resources under one node, as far as they have been read.
#[derive(Debug, Clone, Default)]
pub struct ChildList {
    pub nodes: Vec<ResourceNode>,
    pub total: Option<u64>,
    pub more: bool,
    pub loading: bool,
    pub error: Option<String>,
    /// Something was cut to fit the limits.
    pub truncated: bool,
    /// The connection keeps as many resources as it may: narrow the tree.
    pub full: bool,
}

struct List {
    view: ChildList,
    next: Option<String>,
    ticket: Option<u64>,
    /// Read at least once.
    read: bool,
    stale: bool,
    shown: Instant,
}

/// One resource's details.
#[derive(Debug, Clone, PartialEq)]
pub enum DetailView {
    Loading,
    /// Sensitive values are replaced by [`MASK`] unless asked for.
    Ready(Arc<Detail>),
    Failed(String),
}

/// What a hidden value shows.
pub const MASK: &str = "••••••••";

struct DetailEntry {
    node: NodeId,
    raw: Option<Detail>,
    view: DetailView,
    revealed: BTreeSet<(usize, usize)>,
    ticket: Option<u64>,
    stale: bool,
}

/// How an operation stands. The words differ on purpose: stopping Sorite's
/// part, asking the service to stop and undoing something are three
/// things, and the last is never promised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationState {
    Waiting,
    Running,
    /// Asked to stop; not ended yet.
    Cancelling,
    Completed(String),
    Failed(String),
    CancelledLocally,
    CancelRequested,
    Uncertain(String),
}

impl OperationState {
    pub fn is_live(&self) -> bool {
        matches!(self, Self::Waiting | Self::Running | Self::Cancelling)
    }

    /// For people.
    pub fn text(&self) -> String {
        match self {
            Self::Waiting => "Waiting".into(),
            Self::Running => "Running".into(),
            Self::Cancelling => "Stopping".into(),
            Self::Completed(m) if m.is_empty() => "Done".into(),
            Self::Completed(m) => m.clone(),
            Self::Failed(reason) => format!("Failed: {reason}"),
            Self::CancelledLocally => {
                "Stopped here; the service was not asked and may carry on".into()
            }
            Self::CancelRequested => "The service was asked to stop".into(),
            Self::Uncertain(reason) => format!("Outcome unknown: {reason}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OperationView {
    pub id: u64,
    pub connection: ServiceConnectionId,
    /// The action's title.
    pub title: String,
    /// What it acts on, by name.
    pub targets: Vec<String>,
    pub state: OperationState,
    pub progress: OperationProgress,
    /// The resources were read again after it ended.
    pub reconciled: bool,
}

struct Operation {
    view: OperationView,
    nodes: Vec<NodeId>,
    ticket: u64,
    sink: OperationSink,
}

/// What an action would do, for the confirmation Sorite itself draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceConfirmation {
    pub id: u64,
    pub connection: ServiceConnectionId,
    pub connection_name: String,
    pub service: String,
    pub action: String,
    pub title: String,
    /// The provider's own sentence, as text.
    pub text: Option<String>,
    pub classes: Vec<ServiceClass>,
    /// Why it can do more than usual, as the provider says.
    pub elevated: Option<String>,
    /// Where the connection leads.
    pub endpoint: Option<String>,
    /// Names, with ids where they differ.
    pub targets: Vec<String>,
    /// What it would change, as the provider found out.
    pub changes: Vec<String>,
}

#[derive(Clone)]
struct PendingConfirmation {
    view: ServiceConfirmation,
    epoch: u64,
    nodes: Vec<(NodeId, String, String)>,
    /// The person has to agree, or agreed.
    asks: bool,
    /// The provider has to say what it really does.
    prepares: bool,
    /// It opens a terminal.
    terminal: bool,
    /// What the person filled in.
    input: Arc<BTreeMap<String, String>>,
    /// The provider's plan. Another one just before the start stops it.
    plan: Option<Arc<str>>,
    /// Which service the person allowed.
    identity: Option<String>,
}

/// An action's name without the dots that say a question follows.
pub(super) fn named(action: &ServiceAction) -> &str {
    action.title.trim_end_matches('…')
}

/// What asking for an action led to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invoked {
    /// Nothing happened yet: show this and call
    /// [`Ide::service_confirm`].
    Confirm(Box<ServiceConfirmation>),
    Started(u64),
    /// The provider is asked what this would really do. Then it asks the
    /// person ([`Ide::service_confirmation`]), starts, or fails.
    Preparing,
}

/// What a thread of its own follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Follows {
    Changes,
    /// A stream, by its number.
    Stream(u64),
    Samples,
}

/// A watch, stream or sampler that is running, or was told to stop and has
/// not returned.
struct Watch {
    connection: ServiceConnectionId,
    cancel: CancelToken,
    follows: Follows,
}

struct Connection {
    name: String,
    kind: String,
    connection_kind: String,
    settings: Arc<BTreeMap<String, String>>,
    /// Secret fields that have a value in the credential store.
    secrets: BTreeSet<String>,
    /// Places its service goes to and the name there. Each has a secret
    /// in the credential store.
    sign_ins: Arc<BTreeMap<String, String>>,
    /// Where it is reached from.
    target: ide_contracts::ExecutionTarget,
    access: Option<Access>,
    /// Why the last permission was taken back.
    withdrawn: Option<String>,
    /// That could not be saved yet.
    unsaved: bool,
    /// Grows when how it is reached or used changes.
    revision: u64,
    /// The person disconnected it.
    held: bool,
    tested: Option<Result<String, String>>,
    /// Failed connections in a row, and when to try again.
    tries: u32,
    retry_at: Option<Instant>,
    state: ConnectionState,
    epoch: u64,
    filter: ServiceFilter,
    lists: HashMap<Option<NodeId>, List>,
    details: VecDeque<DetailEntry>,
    operations: VecDeque<Operation>,
    /// The watch's ticket and where it reports.
    watch: Option<(u64, ChangeSink)>,
    unwatched: Option<String>,
    next_changes: Option<Instant>,
    /// A read of changed resources is on its way.
    reading_changes: bool,
    /// What changed while a list was being read: its answer may be older
    /// than the change.
    changed_meanwhile: BTreeSet<NodeId>,
    sampler: Option<streams::Sampler>,
}

impl Connection {
    /// Where the person allowed it to lead, or nothing.
    fn allowed_place(&self) -> &str {
        self.access
            .as_ref()
            .and_then(|a| a.endpoint.as_deref())
            .unwrap_or_default()
    }

    fn cached(&self) -> usize {
        self.lists.values().map(|l| l.view.nodes.len()).sum()
    }

    fn node(&self, id: &NodeId) -> Option<&ResourceNode> {
        self.lists
            .values()
            .find_map(|l| l.view.nodes.iter().find(|n| n.id == *id))
    }

    /// Drop the lists below these nodes, which are gone.
    fn drop_below(&mut self, gone: Vec<NodeId>) {
        let mut gone = gone;
        while let Some(id) = gone.pop() {
            if let Some(list) = self.lists.remove(&Some(id)) {
                gone.extend(list.view.nodes.into_iter().map(|n| n.id));
            }
        }
    }

    /// The list under `root` and every one below it is out of date.
    fn stale_below(&mut self, root: Option<NodeId>) {
        let mut roots = vec![root];
        while let Some(root) = roots.pop() {
            if let Some(list) = self.lists.get_mut(&root) {
                list.stale = true;
                roots.extend(
                    list.view
                        .nodes
                        .iter()
                        .filter(|n| n.has_children)
                        .map(|n| Some(n.id.clone())),
                );
            }
        }
    }

    fn all_stale(&mut self) {
        for list in self.lists.values_mut() {
            list.stale = true;
        }
        for detail in &mut self.details {
            detail.stale = true;
        }
    }
}

struct Kind {
    descriptor: Arc<ServiceKindDescriptor>,
    /// Declared by an extension's manifest, not by this build.
    declared: bool,
    off: Option<String>,
    /// The installation of the extension that declares it.
    install: String,
}

enum Call {
    Connect,
    /// The person asks whether it answers.
    Test,
    /// Where the connection leads, for a question to the person.
    Endpoint {
        ask: u64,
    },
    /// What an action would really do.
    Needs {
        plan: Box<PendingConfirmation>,
    },
    Children {
        parent: Option<NodeId>,
        filter: ServiceFilter,
        /// Read on from here; from the start when `None`.
        from: Option<String>,
        /// Read pages until there are this many.
        want: usize,
    },
    Nodes {
        ids: Vec<NodeId>,
        operation: Option<u64>,
    },
    Detail {
        node: NodeId,
    },
    Invoke {
        operation: u64,
        action: String,
        nodes: Vec<NodeId>,
        sink: OperationSink,
        plan: Box<PendingConfirmation>,
    },
    /// How a run configuration starts, or would.
    PlanRun {
        run: runs::Asked,
        request: Box<RunRequest>,
        classes: Vec<ServiceClass>,
    },
    /// What a run needs done before its command, exactly as planned.
    BeginRun {
        operation: u64,
        run: u64,
        request: Box<RunRequest>,
        plan: String,
        classes: Vec<ServiceClass>,
        sink: OperationSink,
    },
    /// How what a run waits for is doing: what carries its mark, or these.
    Look {
        run: u64,
        mark: Option<String>,
        ids: Vec<NodeId>,
    },
    /// Remove what carries the mark of a run that has ended.
    CleanUp {
        operation: u64,
        mark: String,
        classes: Vec<ServiceClass>,
    },
}

impl Call {
    /// It goes on when nobody looks at the service any more.
    fn outlives_views(&self) -> bool {
        matches!(
            self,
            Self::Invoke { .. }
                | Self::PlanRun { .. }
                | Self::BeginRun { .. }
                | Self::Look { .. }
                | Self::CleanUp { .. }
        )
    }

    /// The operation it carries out, which has no deadline.
    fn operation(&self) -> Option<u64> {
        match self {
            Self::Invoke { operation, .. }
            | Self::BeginRun { operation, .. }
            | Self::CleanUp { operation, .. } => Some(*operation),
            _ => None,
        }
    }

    /// What the connection must be allowed for. `None`: nothing in the
    /// service is reached.
    fn classes(&self) -> Option<&[ServiceClass]> {
        match self {
            Self::Endpoint { .. } => None,
            Self::Invoke { plan, .. } => Some(&plan.view.classes),
            Self::PlanRun { classes, .. }
            | Self::BeginRun { classes, .. }
            | Self::CleanUp { classes, .. } => Some(classes),
            _ => Some(&[ServiceClass::Inspect]),
        }
    }
}

struct PendingCall {
    ticket: u64,
    connection: ServiceConnectionId,
    epoch: u64,
    call: Call,
}

struct Read {
    nodes: Vec<ResourceNode>,
    next: Option<String>,
    total: Option<u64>,
    truncated: bool,
}

/// What answered, and which service that is.
type Answered = (ConnectionInfo, Option<String>);

enum Reply {
    Connect(Result<Answered, ContractError>),
    Test(Result<ConnectionInfo, ContractError>),
    Endpoint(u64, Result<Option<String>, ContractError>),
    Needs(Box<PendingConfirmation>, Result<ActionNeeds, ContractError>),
    Children(Option<NodeId>, bool, Result<Read, ContractError>),
    Nodes(
        Vec<NodeId>,
        Option<u64>,
        Result<Vec<ResourceNode>, ContractError>,
    ),
    Detail(NodeId, Result<Detail, ContractError>),
    Invoke(u64, Result<OperationEnd, ContractError>),
    /// The command of the terminal an operation opens.
    Terminal(u64, Result<ProgramCall, ContractError>),
    PlanRun(runs::Asked, Result<Box<RunPlan>, ContractError>),
    /// The operation and the run it is for.
    BeginRun(u64, u64, Result<RunBegun, ContractError>),
    Look(u64, Result<Vec<ResourceNode>, ContractError>),
    /// What was there to remove, and how that went.
    CleanUp(u64, Vec<ResourceNode>, Result<OperationEnd, ContractError>),
    FollowEnded(Follows, Result<(), ContractError>),
}

/// The provider's answer, and where the connection leads when that is not
/// what the person allowed.
struct Carried {
    reply: Reply,
    moved: Option<Moved>,
}

/// The connection is not what the person allowed any more.
enum Moved {
    /// It leads here now.
    To(String),
    /// Another service answers at the same place.
    Exchanged,
}

type Followed = Result<(), ContractError>;

struct Answer {
    ticket: u64,
    connection: ServiceConnectionId,
    epoch: u64,
    reply: Reply,
    moved: Option<Moved>,
}

struct Running {
    connection: ServiceConnectionId,
    cancel: CancelToken,
    operation: bool,
    /// It is not given up when nobody looks at the service any more.
    outlives: bool,
    /// When a read is given up; its thread is still counted until it
    /// returns.
    deadline: Option<Instant>,
    /// What to say was given up.
    what: Option<Reply>,
    files: ServiceFiles,
}

/// The Services subsystem.
pub(crate) struct ServicesState {
    kinds: BTreeMap<String, Kind>,
    providers: BTreeMap<String, Arc<dyn ServiceProvider>>,
    connections: BTreeMap<ServiceConnectionId, Connection>,
    pending: VecDeque<PendingCall>,
    running: HashMap<u64, Running>,
    watches: HashMap<u64, Watch>,
    streams: streams::Streams,
    workers: Workers,
    answers: (Sender<Answer>, Receiver<Answer>),
    confirmation: Option<PendingConfirmation>,
    store: connections::Store,
    asking: Option<connections::Asking>,
    suggestions: Vec<ServiceSuggestion>,
    secrets: Option<connections::SecretLookup>,
    secrets_ready: bool,
    /// Targets that are not connected.
    offline: BTreeSet<ide_contracts::ExecutionTarget>,
    next: u64,
    shown: bool,
    /// When the grace after the last view was hidden ends.
    idle_at: Option<Instant>,
    /// Kinds that answered, and those not told to extensions yet.
    reported: BTreeSet<String>,
    newly_reported: Vec<String>,
    /// Operations that started, for their notification.
    started: Vec<u64>,
    calls: u64,
    tools: exec::Tools,
    supervisor: ide_process::Supervisor,
    slots: Arc<exec::Slots>,
    /// Terminals the owner of the session opens next.
    opening: Vec<Opening>,
    runs: runs::Runs,
    left: left::Leftovers,
    files: files::Files,
}

/// A terminal somebody agreed to, ready to open.
struct Opening {
    operation: u64,
    connection: ServiceConnectionId,
    line: exec::Line,
    title: String,
}

impl Default for ServicesState {
    fn default() -> Self {
        Self {
            kinds: BTreeMap::new(),
            providers: ide_services::providers()
                .into_iter()
                .map(|(id, provider)| (id.to_owned(), provider))
                .collect(),
            connections: BTreeMap::new(),
            pending: VecDeque::new(),
            running: HashMap::new(),
            watches: HashMap::new(),
            streams: streams::Streams::default(),
            workers: Workers::default(),
            answers: channel(),
            confirmation: None,
            store: connections::Store::default(),
            asking: None,
            suggestions: Vec::new(),
            secrets: None,
            secrets_ready: false,
            offline: BTreeSet::new(),
            next: 1,
            shown: false,
            idle_at: None,
            reported: BTreeSet::new(),
            newly_reported: Vec::new(),
            started: Vec::new(),
            calls: 0,
            tools: exec::Tools::default(),
            supervisor: ide_process::Supervisor::new(),
            slots: Arc::default(),
            opening: Vec::new(),
            runs: runs::Runs::default(),
            left: left::Leftovers::default(),
            files: files::Files::default(),
        }
    }
}

fn given_up(what: &Call) -> Reply {
    let late = ContractError::TimedOut;
    match what {
        Call::Connect => Reply::Connect(Err(late)),
        Call::Test => Reply::Test(Err(late)),
        Call::Endpoint { ask } => Reply::Endpoint(*ask, Err(late)),
        Call::Needs { plan } => Reply::Needs(plan.clone(), Err(late)),
        Call::Children { parent, from, .. } => {
            Reply::Children(parent.clone(), from.is_some(), Err(late))
        }
        Call::Nodes { ids, operation } => Reply::Nodes(ids.clone(), *operation, Err(late)),
        Call::Detail { node } => Reply::Detail(node.clone(), Err(late)),
        Call::Invoke { operation, .. } => Reply::Invoke(*operation, Err(late)),
        Call::PlanRun { run, .. } => Reply::PlanRun(run.clone(), Err(late)),
        Call::BeginRun { operation, run, .. } => Reply::BeginRun(*operation, *run, Err(late)),
        Call::Look { run, .. } => Reply::Look(*run, Err(late)),
        Call::CleanUp { operation, .. } => Reply::CleanUp(*operation, Vec::new(), Err(late)),
    }
}

/// Whether the connection still leads where the person allowed. Returns
/// where it leads now when not.
fn still_there(
    provider: &dyn ServiceProvider,
    cx: &CallContext,
    to: &ConnectionContext,
) -> Result<Option<Moved>, ContractError> {
    let now = connections::clean_endpoint(provider.endpoint(cx, to))?;
    if now.as_deref().unwrap_or_default() == &*to.endpoint {
        Ok(None)
    } else {
        Ok(Some(Moved::To(
            now.unwrap_or_else(|| "an unknown place".into()),
        )))
    }
}

/// Which service answers, cleaned.
fn identity(
    provider: &dyn ServiceProvider,
    cx: &CallContext,
    to: &ConnectionContext,
) -> Result<Option<String>, ContractError> {
    let said = provider.identity(cx, to)?;
    Ok(said.map(|s| service_line(&s)).filter(|s| !s.is_empty()))
}

/// [`still_there`], and the service that answers is the one the person
/// allowed, as far as it says which it is.
fn still_the_same(
    provider: &dyn ServiceProvider,
    cx: &CallContext,
    to: &ConnectionContext,
    known: Option<&str>,
) -> Result<Option<Moved>, ContractError> {
    if let Some(moved) = still_there(provider, cx, to)? {
        return Ok(Some(moved));
    }
    let Some(known) = known else { return Ok(None) };
    Ok((identity(provider, cx, to)?.as_deref() != Some(known)).then_some(Moved::Exchanged))
}

/// Look once more, just before an operation: it leads to the same place,
/// is about the same resources and does what the person was told.
fn checked_again(
    provider: &dyn ServiceProvider,
    kind: &ServiceKindDescriptor,
    cx: &CallContext,
    to: &ConnectionContext,
    plan: &PendingConfirmation,
) -> Result<Option<Moved>, ContractError> {
    if let Some(now) = still_the_same(provider, cx, to, plan.identity.as_deref())? {
        return Ok(Some(now));
    }
    let ids: Vec<NodeId> = plan.nodes.iter().map(|(id, ..)| id.clone()).collect();
    if plan.asks {
        let mut now = provider.nodes(cx, to, &ids)?;
        bound_nodes(&mut now, kind);
        let same = plan.nodes.iter().all(|(id, kind, label)| {
            now.iter()
                .any(|n| n.id == *id && n.kind == *kind && n.label == *label)
        });
        if !same {
            return Err(ContractError::Stale);
        }
    }
    if plan.prepares {
        let needs = provider.needs(cx, to, &plan.view.action, &ids)?;
        if needs.classes.iter().any(|c| !plan.view.classes.contains(c))
            || needs.elevated.as_deref().map(service_line) != plan.view.elevated
            || needs.plan.as_deref() != plan.plan.as_deref()
        {
            return Err(ContractError::Stale);
        }
    }
    if cx.cancel().is_cancelled() {
        return Err(ContractError::Cancelled);
    }
    Ok(None)
}

/// Carry out a call on a worker, after the checks that need the provider.
fn carry_out(
    provider: &dyn ServiceProvider,
    kind: &ServiceKindDescriptor,
    cx: &CallContext,
    to: &ConnectionContext,
    call: Call,
    known: Option<&str>,
) -> Carried {
    let check = match &call {
        // Which service it is, is compared with the answer.
        Call::Connect | Call::Test | Call::Look { .. } => still_there(provider, cx, to),
        Call::Needs { .. }
        | Call::PlanRun { .. }
        | Call::BeginRun { .. }
        | Call::CleanUp { .. } => still_the_same(provider, cx, to, known),
        Call::Invoke { plan, .. } => checked_again(provider, kind, cx, to, plan),
        _ => Ok(None),
    };
    match check {
        Ok(None) => Carried {
            reply: answer(provider, kind, cx, to, call),
            moved: None,
        },
        Ok(Some(now)) => Carried {
            reply: with_error(
                given_up(&call),
                ContractError::Denied {
                    reason: match now {
                        Moved::To(_) => "it leads somewhere else than you allowed".into(),
                        Moved::Exchanged => {
                            "another service answers there than the one you allowed".into()
                        }
                    },
                    needs: None,
                },
            ),
            moved: Some(now),
        },
        Err(err) => Carried {
            reply: with_error(given_up(&call), err),
            moved: None,
        },
    }
}

/// The reply is bounded here, off the owner thread.
fn answer(
    provider: &dyn ServiceProvider,
    kind: &ServiceKindDescriptor,
    cx: &CallContext,
    to: &ConnectionContext,
    call: Call,
) -> Reply {
    match call {
        Call::Connect => Reply::Connect(
            provider
                .test_connection(cx, to)
                .and_then(|info| Ok((info, identity(provider, cx, to)?))),
        ),
        Call::Test => Reply::Test(provider.test_connection(cx, to)),
        Call::Endpoint { ask } => {
            Reply::Endpoint(ask, connections::clean_endpoint(provider.endpoint(cx, to)))
        }
        Call::Needs { plan } => {
            let ids: Vec<NodeId> = plan.nodes.iter().map(|(id, ..)| id.clone()).collect();
            let result = provider.needs(cx, to, &plan.view.action, &ids);
            Reply::Needs(
                plan,
                result.and_then(|mut needs| {
                    needs.bound();
                    match &needs.plan {
                        Some(p) if p.is_empty() || p.len() > MAX_PLAN => {
                            Err(ContractError::limit("the plan of an action"))
                        }
                        _ => Ok(needs),
                    }
                }),
            )
        }
        Call::Children {
            parent,
            filter,
            from,
            want,
        } => {
            let appending = from.is_some();
            let mut read = Read {
                nodes: Vec::new(),
                next: None,
                total: None,
                truncated: false,
            };
            let mut page = from;
            let mut seen = HashSet::new();
            let result = loop {
                let request = ChildrenRequest {
                    parent: parent.clone(),
                    filter: filter.clone(),
                    page: page.take(),
                };
                match provider.children(cx, to, &request) {
                    Err(err) => break Err(err),
                    Ok(mut answer) => {
                        read.truncated |= answer.bound(kind);
                        read.total = answer.total;
                        read.next = answer.next;
                        let empty = answer.nodes.is_empty();
                        read.nodes.extend(
                            answer
                                .nodes
                                .into_iter()
                                .filter(|n| seen.insert(n.id.clone())),
                        );
                        if read.nodes.len() >= want || read.next.is_none() || empty {
                            break Ok(read);
                        }
                        if cx.cancel().is_cancelled() {
                            break Err(ContractError::Cancelled);
                        }
                        page.clone_from(&read.next);
                    }
                }
            };
            Reply::Children(parent, appending, result)
        }
        Call::Nodes { ids, operation } => {
            let mut result = provider.nodes(cx, to, &ids);
            if let Ok(nodes) = &mut result {
                bound_nodes(nodes, kind);
            }
            Reply::Nodes(ids, operation, result)
        }
        Call::Detail { node } => {
            let mut result = provider.detail(cx, to, &node);
            if let Ok(detail) = &mut result {
                detail.bound();
            }
            Reply::Detail(node, result)
        }
        Call::Invoke {
            operation,
            action,
            nodes,
            sink,
            plan,
        } => match nodes.first().filter(|_| plan.terminal) {
            Some(node) => Reply::Terminal(
                operation,
                provider.terminal(cx, to, &action, node).map(|t| t.call),
            ),
            None => Reply::Invoke(operation, provider.invoke(cx, to, &action, &nodes, &sink)),
        },
        Call::PlanRun { run, request, .. } => Reply::PlanRun(
            run,
            provider.plan_run(cx, to, &request).and_then(|mut plan| {
                plan.bound();
                let long = |text: &Option<String>| {
                    text.as_ref()
                        .is_some_and(|p| p.is_empty() || p.len() > MAX_PLAN)
                };
                if long(&plan.begins) || long(&plan.terms) {
                    return Err(ContractError::limit("the plan of a run"));
                }
                if plan
                    .input
                    .as_ref()
                    .is_some_and(|i| i.bytes().len() > ide_contracts::services::MAX_EXEC_INPUT)
                {
                    return Err(ContractError::limit("the input of a program"));
                }
                Ok(Box::new(plan))
            }),
        ),
        Call::BeginRun {
            operation,
            run,
            request,
            sink,
            ..
        } => Reply::BeginRun(
            operation,
            run,
            provider
                .begin_run(cx, to, &request, &sink)
                .and_then(|begun| {
                    if begun.about.len() > ide_contracts::MAX_SERVICE_PAGE {
                        return Err(ContractError::limit("what a run is about"));
                    }
                    Ok(begun)
                }),
        ),
        Call::Look { run, mark, ids } => {
            let mut found = match mark {
                Some(mark) => provider.created_by(cx, to, &mark),
                None => provider.nodes(cx, to, &ids),
            };
            if let Ok(nodes) = &mut found {
                bound_nodes(nodes, kind);
            }
            Reply::Look(run, found)
        }
        Call::CleanUp {
            operation, mark, ..
        } => match provider.created_by(cx, to, &mark) {
            Err(err) => Reply::CleanUp(operation, Vec::new(), Err(err)),
            Ok(mut made) => {
                let cut = bound_nodes(&mut made, kind);
                let ids: Vec<NodeId> = made.iter().map(|n| n.id.clone()).collect();
                let end = if ids.is_empty() {
                    Ok(OperationEnd::Completed {
                        message: String::new(),
                    })
                } else {
                    provider.clean_up(cx, to, &mark, &ids)
                };
                let end = match end {
                    Ok(OperationEnd::Completed { .. }) if cut => Ok(OperationEnd::Uncertain {
                        reason: "it created more than Sorite could list".into(),
                    }),
                    end => end,
                };
                Reply::CleanUp(operation, made, end)
            }
        },
    }
}

/// What a connection is reached with.
struct Reach<'a> {
    secrets: &'a Option<connections::SecretLookup>,
    /// The credential store was read.
    secrets_ready: bool,
    kinds: &'a BTreeMap<String, Kind>,
    tools: &'a exec::Tools,
    supervisor: &'a ide_process::Supervisor,
    slots: &'a Arc<exec::Slots>,
    files: &'a files::Files,
    /// The workspace folders.
    folders: Vec<PathBuf>,
}

impl Reach<'_> {
    /// What a provider is told about a connection, for one call. It can
    /// run its program for `classes`; without them, not at all.
    fn context(
        &self,
        id: ServiceConnectionId,
        c: &Connection,
        classes: Option<&[ServiceClass]>,
        purpose: exec::Purpose,
        cancel: &CancelToken,
        deadline: Option<Instant>,
    ) -> ConnectionContext {
        let names = c.secrets.clone();
        let endpoint: Arc<str> = c.allowed_place().into();
        let secrets = match self.secrets {
            Some(lookup) if !names.is_empty() => {
                let lookup = Arc::clone(lookup);
                CallSecrets::new(move |field| {
                    names
                        .contains(field)
                        .then(|| lookup(&connections::secret_name(id, field)))
                        .flatten()
                })
            }
            _ => CallSecrets::default(),
        };
        let places = Arc::clone(&c.sign_ins);
        let sign_ins = match self.secrets {
            Some(lookup) if !places.is_empty() => {
                let lookup = Arc::clone(lookup);
                CallSecrets::new(move |place| {
                    places
                        .contains_key(place)
                        .then(|| lookup(&connections::sign_in_name(id, place)))
                        .flatten()
                })
            }
            _ => CallSecrets::default(),
        };
        let program = match (classes, self.kinds.get(&c.kind)) {
            (Some(classes), Some(kind)) => exec::Broker {
                supervisor: self.supervisor.clone(),
                kind: Arc::clone(&kind.descriptor),
                tools: self.tools.get(&c.kind, kind.descriptor.program.as_ref()),
                connection: id,
                endpoint: Arc::clone(&endpoint),
                classes: classes.to_vec(),
                secrets: secrets.clone(),
                cancel: cancel.clone(),
                deadline,
                purpose,
                slots: Arc::clone(self.slots),
                sign_ins,
                secrets_ready: self.secrets_ready,
                folders: self.folders.clone(),
                signed_in: Mutex::default(),
                call_folders: self.tools.call_folders(),
            }
            .into_program(),
            _ => CallProgram::default(),
        };
        let files = self
            .kinds
            .get(&c.kind)
            .map(|k| self.files.of(&k.descriptor))
            .unwrap_or_default();
        ConnectionContext {
            files,
            input: Arc::default(),
            agreed: None,
            sign_ins: Arc::clone(&c.sign_ins),
            connection: id,
            connection_kind: c.connection_kind.clone(),
            settings: Arc::clone(&c.settings),
            endpoint,
            secrets,
            program,
        }
    }
}

fn stopped() -> ContractError {
    ContractError::Failed {
        reason: "the provider stopped unexpectedly".into(),
    }
}

impl ServicesState {
    fn id(&mut self) -> u64 {
        let id = self.next;
        self.next += 1;
        id
    }

    fn descriptor(&self, kind: &str) -> Option<&Arc<ServiceKindDescriptor>> {
        self.kinds.get(kind).map(|k| &k.descriptor)
    }

    /// Whether calls to the connection can be made: its kind is on and has
    /// a provider.
    fn usable(&self, kind: &str) -> Result<(), String> {
        let Some(k) = self.kinds.get(kind) else {
            return Err("its extension is not installed".into());
        };
        if let Some(why) = &k.off {
            return Err(why.clone());
        }
        if !self.providers.contains_key(kind) {
            return Err("this build of Sorite has no provider for it".into());
        }
        Ok(())
    }

    /// Whether something that runs in a service may go on.
    fn may_go_on(&self, id: ServiceConnectionId) -> bool {
        self.connections.get(&id).is_some_and(|c| {
            self.usable(&c.kind).is_ok() && c.may(&[ServiceClass::Execute]).is_ok()
        })
    }

    fn changed(cx: &mut Cx<'_>, connection: ServiceConnectionId, nodes: Vec<NodeId>) {
        cx.mark(Invalidation::Services { connection, nodes });
    }

    // ---- calls ------------------------------------------------------------

    fn call(
        &mut self,
        cx: &mut Cx<'_>,
        connection: ServiceConnectionId,
        call: Call,
    ) -> Result<u64, ContractError> {
        if self.pending.len() >= MAX_PENDING_CALLS {
            return Err(ContractError::limit("service calls waiting"));
        }
        let epoch = self
            .connections
            .get(&connection)
            .map(|c| c.epoch)
            .ok_or(ContractError::Stale)?;
        let ticket = self.id();
        self.pending.push_back(PendingCall {
            ticket,
            connection,
            epoch,
            call,
        });
        self.dispatch(cx);
        Ok(ticket)
    }

    /// Start waiting calls that have a place, oldest first; one connection
    /// at its limit does not hold up the others.
    fn dispatch(&mut self, cx: &mut Cx<'_>) {
        let mut at = 0;
        while self.running.len() < MAX_CALLS_ALL && at < self.pending.len() {
            let p = &self.pending[at];
            let operation = p.call.operation().is_some();
            let (mut calls, mut operations) = (0, 0);
            for r in self.running.values() {
                if r.connection == p.connection {
                    calls += 1;
                    operations += usize::from(r.operation);
                }
            }
            if calls >= MAX_CALLS || (operation && operations >= MAX_OPERATION_CALLS) {
                at += 1;
                continue;
            }
            let p = self.pending.remove(at).expect("in range");
            self.start(cx, p);
        }
    }

    fn start(&mut self, cx: &mut Cx<'_>, p: PendingCall) {
        let Some(connection) = self.connections.get_mut(&p.connection) else {
            return;
        };
        let (Some(kind), Some(provider)) = (
            self.kinds.get(&connection.kind),
            self.providers.get(&connection.kind),
        ) else {
            return;
        };
        if let Some(classes) = p.call.classes()
            && let Err(refused) = connection.may(classes)
        {
            let (id, epoch, ticket) = (p.connection, p.epoch, p.ticket);
            self.take(
                cx,
                id,
                epoch,
                ticket,
                with_error(given_up(&p.call), refused),
            );
            return;
        }
        let cancel = CancelToken::new();
        let operation = p.call.operation();
        let outlives = p.call.outlives_views();
        // An operation has no deadline: only the person, or the service,
        // ends it.
        let deadline = operation.is_none().then(|| cx.now + READ_TIME);
        let context = CallContext::new(
            Caller::User,
            cancel.clone(),
            deadline.map_or(Deadline::NONE, Deadline::at),
        );
        let mut to = Reach {
            secrets: &self.secrets,
            secrets_ready: self.secrets_ready,
            kinds: &self.kinds,
            tools: &self.tools,
            supervisor: &self.supervisor,
            slots: &self.slots,
            files: &self.files,
            folders: cx.root_paths(),
        }
        .context(
            p.connection,
            connection,
            // Where it leads is found out before anything is allowed: with
            // no place yet, only the program's local commands run.
            Some(p.call.classes().unwrap_or(&[ServiceClass::Inspect])),
            if operation.is_some() {
                exec::Purpose::Changing
            } else {
                exec::Purpose::Reading
            },
            &cancel,
            deadline,
        );
        if let Call::Needs { plan } | Call::Invoke { plan, .. } = &p.call {
            to.input = Arc::clone(&plan.input);
            to.agreed = plan.plan.clone();
        }
        if let Call::BeginRun { plan, .. } = &p.call {
            to.agreed = Some(plan.as_str().into());
        }
        let known = connection.access.as_ref().and_then(|a| a.identity.clone());
        let files = to.files.clone();
        if let Some(op) = operation
            && let Some(op) = connection.operations.iter_mut().find(|o| o.view.id == op)
        {
            op.view.state = OperationState::Running;
        }
        let provider = Arc::clone(provider);
        let kind = Arc::clone(&kind.descriptor);
        let (answers, waker) = (self.answers.0.clone(), Arc::clone(cx.waker));
        let what = given_up(&p.call);
        let on_panic = given_up(&p.call);
        let (ticket, id, epoch) = (p.ticket, p.connection, p.epoch);
        let call = p.call;
        let job = Box::new(move || {
            let done = catch_unwind(AssertUnwindSafe(|| {
                carry_out(&*provider, &kind, &context, &to, call, known.as_deref())
            }))
            .unwrap_or_else(|_| Carried {
                reply: with_error(on_panic, stopped()),
                moved: None,
            });
            to.secrets.end();
            to.program.end();
            to.files.end();
            let _ = answers.send(Answer {
                ticket,
                connection: id,
                epoch,
                reply: done.reply,
                moved: done.moved,
            });
            waker();
        });
        self.calls += 1;
        self.running.insert(
            ticket,
            Running {
                connection: id,
                cancel,
                operation: operation.is_some(),
                outlives,
                deadline,
                what: Some(what),
                files,
            },
        );
        if let Err(err) = self.workers.run(job) {
            let failed = ContractError::Failed {
                reason: format!("could not start a thread: {err}"),
            };
            if let Some(what) = self.running.remove(&ticket).and_then(|r| r.what) {
                self.take(cx, id, epoch, ticket, with_error(what, failed));
            }
        }
    }

    /// Cancel the reads of a connection, and its operations when asked.
    fn cancel_calls(&mut self, connection: ServiceConnectionId, operations: bool) {
        self.pending
            .retain(|p| p.connection != connection || (!operations && p.call.outlives_views()));
        for r in self.running.values_mut() {
            if r.connection == connection && (operations || !r.outlives) {
                if !r.operation {
                    r.what = None;
                }
                r.cancel.cancel();
            }
        }
    }

    // ---- connections ------------------------------------------------------

    /// Everything read from a connection is given up; its operations stay.
    fn let_go(&mut self, id: ServiceConnectionId, state: ConnectionState) {
        self.cancel_calls(id, false);
        if let Some(c) = self.connections.get_mut(&id) {
            c.state = state;
            c.epoch += 1;
            c.lists.clear();
            c.details.clear();
            c.unwatched = None;
            c.next_changes = None;
            c.reading_changes = false;
            c.changed_meanwhile.clear();
            if let Some((ticket, _)) = c.watch.take()
                && let Some(watch) = self.watches.get(&ticket)
            {
                watch.cancel.cancel();
            }
        }
        self.stop_measuring(id);
        self.close_streams(id);
        if self
            .confirmation
            .as_ref()
            .is_some_and(|p| p.view.connection == id)
        {
            self.confirmation = None;
        }
    }

    fn connected(&self) -> usize {
        self.connections
            .values()
            .filter(|c| {
                matches!(
                    c.state,
                    ConnectionState::Connecting | ConnectionState::Connected(_)
                )
            })
            .count()
    }

    fn connect(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId) {
        let Some(c) = self.connections.get_mut(&id) else {
            return;
        };
        c.retry_at = None;
        let (held, needs_secrets) = (c.held, !c.secrets.is_empty());
        let why = c.withdrawn.clone();
        let readable = c.holds(ServiceClass::Inspect);
        if let Some(why) = self.access_moved(id) {
            return self.withdraw(cx, id, why);
        }
        let state = if held {
            ConnectionState::Disconnected
        } else if let Some(state) = self.not_ready(id) {
            state
        } else if !readable {
            ConnectionState::NeedsAccess(why.unwrap_or_else(|| connections::NOT_ALLOWED.into()))
        } else if needs_secrets && !self.secrets_ready {
            // The credential store is opening; it says when it is ready.
            ConnectionState::Idle
        } else if self.connected() >= MAX_CONNECTED {
            ConnectionState::Unavailable(format!(
                "{MAX_CONNECTED} services are in use already; close one first"
            ))
        } else {
            ConnectionState::Connecting
        };
        self.let_go(id, state.clone());
        if state == ConnectionState::Connecting
            && let Err(err) = self.call(cx, id, Call::Connect)
        {
            self.let_go(id, ConnectionState::Unavailable(err.to_string()));
        }
        Self::changed(cx, id, Vec::new());
    }

    fn context(
        &self,
        id: ServiceConnectionId,
        c: &Connection,
        cancel: &CancelToken,
        folders: Vec<PathBuf>,
    ) -> ConnectionContext {
        Reach {
            secrets: &self.secrets,
            secrets_ready: self.secrets_ready,
            kinds: &self.kinds,
            tools: &self.tools,
            supervisor: &self.supervisor,
            slots: &self.slots,
            files: &self.files,
            folders,
        }
        .context(
            id,
            c,
            Some(&[ServiceClass::Inspect]),
            exec::Purpose::Following,
            cancel,
            None,
        )
    }

    /// Connect what is shown and not connected.
    fn connect_shown(&mut self, cx: &mut Cx<'_>) {
        let idle: Vec<_> = self
            .connections
            .iter()
            .filter(|(_, c)| c.state == ConnectionState::Idle)
            .map(|(id, _)| *id)
            .collect();
        for id in idle {
            self.connect(cx, id);
        }
    }

    /// Run `body` on a thread of its own for `id` until it returns; its
    /// end comes back as [`Reply::FollowEnded`]. Returns its ticket and
    /// what cancels it.
    fn follow(
        &mut self,
        cx: &Cx<'_>,
        id: ServiceConnectionId,
        follows: Follows,
        body: impl FnOnce(&dyn ServiceProvider, &CallContext, &ConnectionContext) -> Followed
        + Send
        + 'static,
    ) -> Result<(u64, CancelToken), ContractError> {
        let ticket = self.id();
        let c = self.connections.get(&id).ok_or(ContractError::Stale)?;
        c.may(&[ServiceClass::Inspect])?;
        let provider = Arc::clone(
            self.providers
                .get(&c.kind)
                .ok_or(ContractError::Unsupported)?,
        );
        let cancel = CancelToken::new();
        let context = CallContext::new(Caller::User, cancel.clone(), Deadline::NONE);
        let to = self.context(id, c, &cancel, cx.root_paths());
        let (answers, waker, epoch) = (self.answers.0.clone(), Arc::clone(cx.waker), c.epoch);
        std::thread::Builder::new()
            .name("services-follow".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| body(&*provider, &context, &to)))
                    .unwrap_or_else(|_| Err(stopped()));
                to.secrets.end();
                to.program.end();
                to.files.end();
                let _ = answers.send(Answer {
                    ticket,
                    connection: id,
                    epoch,
                    reply: Reply::FollowEnded(follows, result),
                    moved: None,
                });
                waker();
            })
            .map_err(|err| ContractError::Failed {
                reason: format!("could not start a thread: {err}"),
            })?;
        self.watches.insert(
            ticket,
            Watch {
                connection: id,
                cancel: cancel.clone(),
                follows,
            },
        );
        Ok((ticket, cancel))
    }

    fn following(&self, which: impl Fn(Follows) -> bool) -> usize {
        self.watches.values().filter(|w| which(w.follows)).count()
    }

    fn start_watch(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId) {
        let sink = ChangeSink::new(Arc::clone(cx.waker));
        let reports = sink.clone();
        let started = self.follow(cx, id, Follows::Changes, move |provider, context, to| {
            provider.watch(context, to, &reports)
        });
        if let Some(c) = self.connections.get_mut(&id) {
            match started {
                Ok((ticket, _)) => c.watch = Some((ticket, sink)),
                Err(err) => c.unwatched = Some(service_line(&err.to_string())),
            }
        }
    }

    // ---- replies ----------------------------------------------------------

    fn take(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        epoch: u64,
        ticket: u64,
        reply: Reply,
    ) {
        // An operation's end is recorded whatever happened to the
        // connection meanwhile.
        let reply = match reply {
            Reply::Invoke(operation, result) => {
                return self.operation_ended(cx, id, operation, result);
            }
            Reply::Terminal(operation, result) => {
                return self.open_terminal(cx, id, operation, result);
            }
            Reply::PlanRun(run, result) => return self.run_planned(cx, id, run, result),
            Reply::BeginRun(operation, run, result) => {
                return self.run_begun(cx, id, operation, run, result);
            }
            Reply::Look(run, result) => return self.run_looked(cx, run, result),
            Reply::CleanUp(operation, made, result) => {
                return self.cleaned_up(cx, id, operation, made, result);
            }
            other => other,
        };
        if let Reply::Nodes(_, Some(operation), result) = &reply
            && let Some(c) = self.connections.get_mut(&id)
            && let Some(op) = c.operations.iter_mut().find(|o| o.view.id == *operation)
        {
            op.view.reconciled = result.is_ok();
        }
        let Some(c) = self.connections.get_mut(&id).filter(|c| c.epoch == epoch) else {
            return;
        };
        match reply {
            // Taken above: they count whoever looks.
            Reply::Invoke(..)
            | Reply::Terminal(..)
            | Reply::PlanRun(..)
            | Reply::BeginRun(..)
            | Reply::Look(..)
            | Reply::CleanUp(..) => {}
            Reply::Endpoint(ask, result) => self.take_endpoint(cx, id, ask, result),
            Reply::Needs(plan, result) => self.prepared(cx, *plan, result),
            Reply::Test(result) => {
                c.tested = Some(
                    result
                        .map(|i| service_line(&i.summary))
                        .map_err(|e| service_line(&e.to_string())),
                );
                Self::changed(cx, id, Vec::new());
            }
            Reply::Connect(Ok((info, identity))) => {
                if !self.recognised(cx, id, identity) {
                    return;
                }
                let Some(c) = self.connections.get_mut(&id) else {
                    return;
                };
                c.tries = 0;
                c.state = ConnectionState::Connected(service_line(&info.summary));
                let kind = c.kind.clone();
                if self.reported.insert(kind.clone()) {
                    self.newly_reported.push(kind);
                }
                self.start_watch(cx, id);
                Self::changed(cx, id, Vec::new());
            }
            Reply::Connect(Err(err)) => {
                self.let_go(
                    id,
                    ConnectionState::Unavailable(service_line(&err.to_string())),
                );
                self.retry_later(cx.now, id);
                Self::changed(cx, id, Vec::new());
            }
            Reply::Children(parent, appending, result) => {
                self.take_children(cx, id, ticket, parent, appending, result);
            }
            Reply::Nodes(ids, operation, result) => {
                if operation.is_none() {
                    c.reading_changes = false;
                }
                match result {
                    Ok(nodes) => {
                        let mut fresh: HashMap<NodeId, ResourceNode> =
                            nodes.into_iter().map(|n| (n.id.clone(), n)).collect();
                        fresh.retain(|id, _| ids.contains(id));
                        let gone: HashSet<&NodeId> =
                            ids.iter().filter(|i| !fresh.contains_key(*i)).collect();
                        for list in c.lists.values_mut() {
                            let before = list.view.nodes.len();
                            list.view.nodes.retain_mut(|n| {
                                if let Some(new) = fresh.get(&n.id) {
                                    n.clone_from(new);
                                }
                                !gone.contains(&n.id)
                            });
                            let removed = (before - list.view.nodes.len()) as u64;
                            list.view.total = list.view.total.map(|t| t.saturating_sub(removed));
                        }
                        c.drop_below(gone.into_iter().cloned().collect());
                        for d in &mut c.details {
                            d.stale |= ids.contains(&d.node);
                        }
                        Self::changed(cx, id, ids);
                    }
                    Err(_) => {
                        // What changed is not known: read again what is
                        // shown.
                        c.all_stale();
                        Self::changed(cx, id, Vec::new());
                    }
                }
            }
            Reply::Detail(node, result) => {
                if let Some(d) = c
                    .details
                    .iter_mut()
                    .find(|d| d.node == node && d.ticket == Some(ticket))
                {
                    d.ticket = None;
                    match result {
                        Ok(detail) => {
                            // A value shown before may be another one now.
                            if d.raw.as_ref() != Some(&detail) {
                                d.revealed.clear();
                            }
                            d.view = DetailView::Ready(Arc::new(masked(&detail, &d.revealed)));
                            d.raw = Some(detail);
                        }
                        Err(err) => {
                            d.raw = None;
                            d.view = DetailView::Failed(service_line(&err.to_string()));
                        }
                    }
                    Self::changed(cx, id, vec![node]);
                }
            }
            Reply::FollowEnded(Follows::Stream(stream), result) => {
                self.stream_ended(cx, stream, ticket, result);
            }
            Reply::FollowEnded(Follows::Samples, result) => {
                self.measuring_ended(cx, id, ticket, result);
            }
            Reply::FollowEnded(Follows::Changes, result) => {
                if c.watch.as_ref().is_some_and(|(t, _)| *t == ticket) {
                    c.watch = None;
                    c.unwatched = Some(match result {
                        Err(ContractError::Unsupported) => {
                            "This service does not say what changes. Refresh to read it again."
                                .into()
                        }
                        Ok(()) => {
                            "The service stopped saying what changes. Refresh to read it again."
                                .into()
                        }
                        Err(err) => format!(
                            "Changes are no longer followed: {}. Refresh to read it again.",
                            service_line(&err.to_string())
                        ),
                    });
                    Self::changed(cx, id, Vec::new());
                }
            }
        }
    }

    fn take_children(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        ticket: u64,
        parent: Option<NodeId>,
        appending: bool,
        result: Result<Read, ContractError>,
    ) {
        let others: usize = self
            .connections
            .iter()
            .filter(|(c, _)| **c != id)
            .map(|(_, c)| c.cached())
            .sum();
        let Some(c) = self.connections.get_mut(&id) else {
            return;
        };
        if c.lists
            .get(&parent)
            .is_none_or(|l| l.ticket != Some(ticket))
        {
            return; // A newer read replaced it, or the list is gone.
        }
        let read = match result {
            Ok(read) => read,
            Err(err) => {
                let list = c.lists.get_mut(&parent).expect("checked above");
                list.ticket = None;
                list.view.loading = false;
                list.view.error = Some(service_line(&err.to_string()));
                Self::changed(cx, id, parent.into_iter().collect());
                return;
            }
        };
        let ids: Vec<NodeId> = read
            .nodes
            .iter()
            .filter(|n| c.changed_meanwhile.contains(&n.id))
            .map(|n| n.id.clone())
            .collect();
        if !ids.is_empty()
            && let Some((_, changes)) = &c.watch
        {
            changes.report(ide_contracts::ServiceChange::Nodes { ids });
        }
        let reading = |(key, l): (&Option<NodeId>, &List)| *key != parent && l.ticket.is_some();
        if !c.lists.iter().any(reading) {
            c.changed_meanwhile.clear();
        }
        // Make room: what has not been shown for the longest time goes
        // first, and what still does not fit is not kept.
        let kept = if appending {
            c.lists[&parent].view.nodes.len()
        } else {
            0
        };
        let need = kept + read.nodes.len();
        let limit = MAX_CACHED_NODES.min(MAX_CACHED_NODES_ALL.saturating_sub(others));
        let mut rest = c.cached() - c.lists[&parent].view.nodes.len();
        while rest + need > limit {
            // Shown lists say so on every frame that draws them.
            let Some(oldest) = c
                .lists
                .iter()
                .filter(|(k, l)| **k != parent && !l.view.nodes.is_empty())
                .filter(|(_, l)| cx.now.duration_since(l.shown) > CHANGE_INTERVAL * 8)
                .min_by_key(|(_, l)| l.shown)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(list) = c.lists.remove(&oldest) {
                c.drop_below(list.view.nodes.into_iter().map(|n| n.id).collect());
            }
            rest = c.cached() - c.lists.get(&parent).map_or(0, |l| l.view.nodes.len());
        }
        // The list itself may have been below what was dropped.
        let Some(list) = c.lists.get_mut(&parent) else {
            return;
        };
        let room = limit.saturating_sub(rest);
        let mut gone = Vec::new();
        if appending {
            let known: HashSet<NodeId> = list.view.nodes.iter().map(|n| n.id.clone()).collect();
            list.view
                .nodes
                .extend(read.nodes.into_iter().filter(|n| !known.contains(&n.id)));
        } else {
            let now: HashSet<&NodeId> = read.nodes.iter().map(|n| &n.id).collect();
            gone = list
                .view
                .nodes
                .iter()
                .filter(|n| !now.contains(&n.id))
                .map(|n| n.id.clone())
                .collect();
            list.view.nodes = read.nodes;
        }
        let full = list.view.nodes.len() > room;
        list.view.nodes.truncate(room);
        list.next = read.next.filter(|_| !full);
        list.ticket = None;
        list.read = true;
        list.view.loading = false;
        list.view.error = None;
        list.view.more = list.next.is_some();
        list.view.total = read.total;
        list.view.truncated = read.truncated || (appending && list.view.truncated);
        list.view.full = full;
        c.drop_below(gone);
        Self::changed(cx, id, parent.into_iter().collect());
    }

    // ---- reading ----------------------------------------------------------

    /// The list under `parent` is on screen: read it if it has not been,
    /// or again if it is out of date.
    fn expand(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId, parent: Option<&NodeId>) {
        let now = cx.now;
        let Some(c) = self.connections.get_mut(&id) else {
            return;
        };
        if !matches!(c.state, ConnectionState::Connected(_)) {
            return;
        }
        let key = parent.cloned();
        // A list that is there needs no look for its parent: this runs for
        // every open row while the window is drawn.
        if !c.lists.contains_key(&key) && key.as_ref().is_some_and(|p| c.node(p).is_none()) {
            return;
        }
        let list = c.lists.entry(key.clone()).or_insert_with(|| List {
            view: ChildList::default(),
            next: None,
            ticket: None,
            read: false,
            stale: true,
            shown: now,
        });
        list.shown = now;
        if !list.stale || list.ticket.is_some() {
            return;
        }
        let want = list.view.nodes.len().max(1);
        let filter = self.pushed_filter(id);
        let ticket = self.call(
            cx,
            id,
            Call::Children {
                parent: key.clone(),
                filter,
                from: None,
                want,
            },
        );
        self.asked(id, &key, ticket);
        Self::changed(cx, id, key.into_iter().collect());
    }

    fn asked(
        &mut self,
        id: ServiceConnectionId,
        parent: &Option<NodeId>,
        ticket: Result<u64, ContractError>,
    ) {
        if let Some(list) = self
            .connections
            .get_mut(&id)
            .and_then(|c| c.lists.get_mut(parent))
        {
            list.stale = false;
            match ticket {
                Ok(t) => {
                    list.ticket = Some(t);
                    list.view.loading = true;
                    list.view.error = None;
                }
                Err(err) => list.view.error = Some(err.to_string()),
            }
        }
    }

    /// The filter as far as the provider applies it; the rest is applied
    /// to what was read.
    fn pushed_filter(&self, id: ServiceConnectionId) -> ServiceFilter {
        let Some(c) = self.connections.get(&id) else {
            return ServiceFilter::default();
        };
        let mut filter = c.filter.clone();
        if !self.descriptor(&c.kind).is_some_and(|d| d.filters_text) {
            filter.text.clear();
        }
        filter
    }

    fn more(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId, parent: Option<&NodeId>) {
        let key = parent.cloned();
        let Some(next) = self
            .connections
            .get(&id)
            .and_then(|c| c.lists.get(&key))
            .filter(|l| l.ticket.is_none())
            .and_then(|l| l.next.clone())
        else {
            return;
        };
        let filter = self.pushed_filter(id);
        let ticket = self.call(
            cx,
            id,
            Call::Children {
                parent: key.clone(),
                filter,
                from: Some(next),
                want: 1,
            },
        );
        self.asked(id, &key, ticket);
        Self::changed(cx, id, key.into_iter().collect());
    }

    fn set_filter(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId, filter: ServiceFilter) {
        let before = self.pushed_filter(id);
        let Some(kind) = self
            .connections
            .get(&id)
            .and_then(|c| self.descriptor(&c.kind))
            .cloned()
        else {
            return;
        };
        let filter = kind.clean_filter(filter);
        let Some(c) = self.connections.get_mut(&id) else {
            return;
        };
        if c.filter == filter {
            return;
        }
        c.filter = filter;
        if self.pushed_filter(id) != before {
            // What was read answers another question. Reads on their way
            // are given up and the shown lists ask again.
            let c = self.connections.get_mut(&id).expect("found above");
            let mut old = Vec::new();
            for list in c.lists.values_mut() {
                old.extend(list.ticket.take());
                list.view.loading = false;
                list.stale = true;
                list.view.nodes.truncate(MAX_SERVICE_PAGE);
            }
            self.pending.retain(|p| !old.contains(&p.ticket));
            for ticket in old {
                if let Some(r) = self.running.get_mut(&ticket) {
                    r.what = None;
                    r.cancel.cancel();
                }
            }
        }
        Self::changed(cx, id, Vec::new());
    }

    fn refresh(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId) {
        let Some(c) = self.connections.get_mut(&id) else {
            return;
        };
        if !matches!(c.state, ConnectionState::Connected(_)) {
            if c.state != ConnectionState::Connecting {
                self.connect(cx, id);
            }
            return;
        }
        c.all_stale();
        let unwatched = c.watch.is_none();
        if unwatched {
            c.unwatched = None;
            self.start_watch(cx, id);
        }
        Self::changed(cx, id, Vec::new());
    }

    /// Take what a watch reported, at most once per [`CHANGE_INTERVAL`]
    /// and while no earlier batch is being read; what comes meanwhile is
    /// merged in the sink.
    fn take_changes(&mut self, cx: &mut Cx<'_>) {
        let ids: Vec<ServiceConnectionId> = self
            .connections
            .iter()
            .filter(|(_, c)| c.watch.as_ref().is_some_and(|(_, s)| s.has_changes()))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            // A changed resource may now belong in a narrowed list, or no
            // longer.
            let narrowed = !self.pushed_filter(id).facets.is_empty();
            let c = self.connections.get_mut(&id).expect("listed above");
            let due = *c.next_changes.get_or_insert(cx.now);
            if c.reading_changes || cx.now < due {
                continue;
            }
            c.next_changes = Some(cx.now + CHANGE_INTERVAL);
            let Some(changes) = c.watch.as_ref().map(|(_, s)| s.take()) else {
                continue;
            };
            if changes.all || narrowed && !changes.nodes.is_empty() {
                c.all_stale();
                Self::changed(cx, id, Vec::new());
                continue;
            }
            if c.lists.values().any(|l| l.ticket.is_some()) {
                c.changed_meanwhile.extend(changes.nodes.iter().cloned());
                if c.changed_meanwhile.len() > MAX_CHANGED_NODES {
                    c.changed_meanwhile.clear();
                    for list in c.lists.values_mut().filter(|l| l.ticket.is_some()) {
                        list.stale = true;
                    }
                }
            }
            let mut told: BTreeSet<NodeId> = BTreeSet::new();
            let mut whole = false;
            for root in changes.subtrees {
                match &root {
                    Some(r) => {
                        told.insert(r.clone());
                    }
                    None => whole = true,
                }
                c.stale_below(root);
            }
            // Only resources that were read, or whose details are open,
            // are read again.
            let known: Vec<NodeId> = c
                .lists
                .values()
                .flat_map(|l| l.view.nodes.iter().map(|n| &n.id))
                .chain(c.details.iter().map(|d| &d.node))
                .filter(|n| changes.nodes.contains(n) || told.contains(n))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .take(MAX_CHANGED_NODES)
                .cloned()
                .collect();
            if !known.is_empty() {
                c.reading_changes = true;
                if self
                    .call(
                        cx,
                        id,
                        Call::Nodes {
                            ids: known,
                            operation: None,
                        },
                    )
                    .is_err()
                    && let Some(c) = self.connections.get_mut(&id)
                {
                    c.reading_changes = false;
                    c.all_stale();
                    whole = true;
                }
            }
            if whole {
                Self::changed(cx, id, Vec::new());
            } else if !told.is_empty() {
                Self::changed(cx, id, told.into_iter().take(MAX_CHANGED_NODES).collect());
            }
        }
    }

    // ---- details ----------------------------------------------------------

    fn open_detail(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId, node: &NodeId) {
        let Some(c) = self.connections.get_mut(&id) else {
            return;
        };
        if !matches!(c.state, ConnectionState::Connected(_)) {
            return;
        }
        let at = c.details.iter().position(|d| d.node == *node);
        match at {
            Some(at) if !c.details[at].stale || c.details[at].ticket.is_some() => return,
            Some(at) => {
                // Moved to the back: the front is dropped first.
                let entry = c.details.remove(at).expect("found above");
                c.details.push_back(entry);
            }
            None => {
                if c.details.len() >= MAX_DETAILS {
                    c.details.pop_front();
                }
                c.details.push_back(DetailEntry {
                    node: node.clone(),
                    raw: None,
                    view: DetailView::Loading,
                    revealed: BTreeSet::new(),
                    ticket: None,
                    stale: false,
                });
            }
        }
        let ticket = self.call(cx, id, Call::Detail { node: node.clone() });
        if let Some(d) = self
            .connections
            .get_mut(&id)
            .and_then(|c| c.details.iter_mut().find(|d| d.node == *node))
        {
            d.stale = false;
            match ticket {
                Ok(t) => d.ticket = Some(t),
                Err(err) => d.view = DetailView::Failed(err.to_string()),
            }
        }
        Self::changed(cx, id, vec![node.clone()]);
    }

    fn reveal(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        node: &NodeId,
        field: (usize, usize),
        show: bool,
    ) {
        let Some(c) = self.connections.get_mut(&id) else {
            return;
        };
        if !c.holds(ServiceClass::Inspect) {
            return;
        }
        if let Some(d) = c.details.iter_mut().find(|d| d.node == *node)
            && let Some(raw) = &d.raw
        {
            if show {
                d.revealed.insert(field);
            } else {
                d.revealed.remove(&field);
            }
            d.view = DetailView::Ready(Arc::new(masked(raw, &d.revealed)));
            Self::changed(cx, id, vec![node.clone()]);
        }
    }

    // ---- operations -------------------------------------------------------

    /// Check an action against what its kind declares, the connection's
    /// permissions and the resources as they are known now.
    fn check(
        &self,
        id: ServiceConnectionId,
        action: &str,
        nodes: &[NodeId],
    ) -> Result<PendingConfirmation, ContractError> {
        let c = self.connections.get(&id).ok_or(ContractError::Stale)?;
        self.usable(&c.kind)
            .map_err(|reason| ContractError::Unavailable { reason })?;
        if !matches!(c.state, ConnectionState::Connected(_)) {
            return Err(ContractError::Unavailable {
                reason: format!("{} is not connected", c.name),
            });
        }
        let kind = self.descriptor(&c.kind).ok_or(ContractError::Unsupported)?;
        let action = kind.action(action).ok_or(ContractError::Unsupported)?;
        let unique: BTreeSet<&NodeId> = nodes.iter().collect();
        if unique.is_empty() || unique.len() > action.max_nodes as usize {
            return Err(ContractError::Limit {
                what: match action.max_nodes {
                    1 => format!("{} is for one at a time", named(action)),
                    n => format!("{} takes 1 to {n} at once", named(action)),
                },
            });
        }
        let mut known = Vec::new();
        for node in unique {
            known.push(c.node(node).ok_or(ContractError::Stale)?);
        }
        Self::planned(id, c, kind, action, &known)
    }

    /// What `action` on these resources would be, if it is allowed.
    fn planned(
        id: ServiceConnectionId,
        c: &Connection,
        kind: &ServiceKindDescriptor,
        action: &ServiceAction,
        nodes: &[&ResourceNode],
    ) -> Result<PendingConfirmation, ContractError> {
        if nodes.iter().any(|n| !action.kinds.contains(&n.kind)) {
            return Err(ContractError::Unsupported);
        }
        let known: Vec<_> = nodes
            .iter()
            .map(|n| (n.id.clone(), n.kind.clone(), n.label.clone()))
            .collect();
        c.may(&action.classes)?;
        Ok(PendingConfirmation {
            view: ServiceConfirmation {
                id: 0,
                connection: id,
                connection_name: c.name.clone(),
                service: kind.title.clone(),
                action: action.id.clone(),
                // The dots say that a question follows: this is it.
                title: named(action).to_owned(),
                text: action.confirm.clone(),
                classes: action.classes.clone(),
                elevated: None,
                endpoint: c.access.as_ref().and_then(|a| a.endpoint.clone()),
                targets: known
                    .iter()
                    .map(|(id, _, label)| {
                        if label == id.as_str() {
                            label.clone()
                        } else {
                            format!("{label} ({id})")
                        }
                    })
                    .collect(),
                changes: Vec::new(),
            },
            epoch: c.epoch,
            nodes: known,
            asks: action.needs_confirmation(),
            prepares: action.is_prepared(),
            terminal: action.terminal,
            input: Arc::default(),
            plan: None,
            identity: c.access.as_ref().and_then(|a| a.identity.clone()),
        })
    }

    fn invoke(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        action: &str,
        nodes: &[NodeId],
        input: &BTreeMap<String, String>,
    ) -> Result<Invoked, ContractError> {
        // Another window may have taken the permission back.
        self.follow_file(cx);
        let mut plan = self.check(id, action, nodes)?;
        let declared = self
            .connections
            .get(&id)
            .and_then(|c| self.descriptor(&c.kind))
            .and_then(|k| k.action(action))
            .ok_or(ContractError::Unsupported)?;
        if let Some(problem) = check_fields(&declared.title, &declared.fields, input)
            .into_iter()
            .next()
        {
            return Err(ContractError::Unavailable { reason: problem });
        }
        plan.input = Arc::new(input.clone());
        if plan.prepares {
            self.call(
                cx,
                id,
                Call::Needs {
                    plan: Box::new(plan),
                },
            )?;
            return Ok(Invoked::Preparing);
        }
        self.proceed(cx, plan)
    }

    /// Ask the person when needed, else start.
    fn proceed(
        &mut self,
        cx: &mut Cx<'_>,
        mut plan: PendingConfirmation,
    ) -> Result<Invoked, ContractError> {
        if plan.asks {
            plan.view.id = self.id();
            let view = plan.view.clone();
            // One question at a time: a newer one replaces it.
            self.confirmation = Some(plan);
            Self::changed(cx, view.connection, Vec::new());
            return Ok(Invoked::Confirm(Box::new(view)));
        }
        self.begin(cx, plan).map(Invoked::Started)
    }

    /// The provider said what an action would really do. It counts only
    /// within what the action declares.
    fn prepared(
        &mut self,
        cx: &mut Cx<'_>,
        plan: PendingConfirmation,
        needs: Result<ActionNeeds, ContractError>,
    ) {
        let id = plan.view.connection;
        let ids: Vec<NodeId> = plan.nodes.iter().map(|(n, ..)| n.clone()).collect();
        let result = needs.and_then(|needs| {
            let mut now = self.check(id, &plan.view.action, &ids)?;
            if now.nodes != plan.nodes || now.epoch != plan.epoch {
                return Err(ContractError::Stale);
            }
            let c = self.connections.get(&id).ok_or(ContractError::Stale)?;
            let action = self
                .descriptor(&c.kind)
                .and_then(|k| k.action(&plan.view.action))
                .ok_or(ContractError::Unsupported)?;
            if let Some(extra) = needs
                .classes
                .iter()
                .find(|k| !action.classes.contains(k) && !action.may_need.contains(k))
            {
                return Err(ContractError::Denied {
                    reason: format!(
                        "it would {} too, which its extension does not declare",
                        extra.label()
                    ),
                    needs: None,
                });
            }
            c.may(&needs.classes)?;
            for class in needs.classes {
                if !now.view.classes.contains(&class) {
                    now.view.classes.push(class);
                }
            }
            now.view.elevated = needs.elevated.as_deref().map(service_line);
            now.view.changes = needs.changes;
            now.plan = needs.plan.map(Into::into);
            now.input = Arc::clone(&plan.input);
            now.asks |= now.view.elevated.is_some()
                || now.view.classes.iter().any(|c| c.always_confirmed());
            Ok(now)
        });
        if let Err(err) = result.and_then(|now| self.proceed(cx, now)) {
            // The person asked for it and looked away: it is listed with
            // the operations.
            self.refused(cx, plan, &err);
        }
    }

    /// Record an operation that was never started.
    fn refused(&mut self, cx: &mut Cx<'_>, plan: PendingConfirmation, err: &ContractError) {
        let (id, operation) = (plan.view.connection, self.id());
        let Some(c) = self.connections.get_mut(&id) else {
            return;
        };
        if c.operations.len() >= MAX_OPERATIONS {
            c.operations.pop_front();
        }
        c.operations.push_back(Operation {
            view: OperationView {
                id: operation,
                connection: id,
                title: plan.view.title,
                targets: plan.nodes.into_iter().map(|(_, _, label)| label).collect(),
                state: OperationState::Failed(service_line(&err.to_string())),
                progress: OperationProgress::default(),
                reconciled: true,
            },
            nodes: Vec::new(),
            ticket: 0,
            sink: OperationSink::new(Arc::clone(cx.waker)),
        });
        Self::changed(cx, id, Vec::new());
    }

    /// The person said yes to exactly what [`Self::invoke`] described.
    fn confirm(&mut self, cx: &mut Cx<'_>, confirmation: u64) -> Result<u64, ContractError> {
        let Some(asked) = self.confirmation.take_if(|p| p.view.id == confirmation) else {
            return Err(ContractError::Stale);
        };
        self.follow_file(cx);
        let ids: Vec<NodeId> = asked.nodes.iter().map(|(id, ..)| id.clone()).collect();
        let now = self.check(asked.view.connection, &asked.view.action, &ids)?;
        if now.epoch != asked.epoch
            || now.nodes != asked.nodes
            || !now
                .view
                .classes
                .iter()
                .all(|c| asked.view.classes.contains(c))
            || now.view.text != asked.view.text
            || now.view.endpoint != asked.view.endpoint
            || now.identity != asked.identity
        {
            return Err(ContractError::Stale);
        }
        self.connections
            .get(&asked.view.connection)
            .ok_or(ContractError::Stale)?
            .may(&asked.view.classes)?;
        // What the provider said it does is asked again on the worker.
        self.begin(cx, asked)
    }

    fn begin(&mut self, cx: &mut Cx<'_>, plan: PendingConfirmation) -> Result<u64, ContractError> {
        let id = plan.view.connection;
        let operation = self.id();
        let nodes: Vec<NodeId> = plan.nodes.iter().map(|(n, ..)| n.clone()).collect();
        let sink = OperationSink::new(Arc::clone(cx.waker));
        let kept = Box::new(plan.clone());
        let c = self.connections.get_mut(&id).ok_or(ContractError::Stale)?;
        if c.operations.len() >= MAX_OPERATIONS {
            let Some(oldest) = c.operations.iter().position(|o| !o.view.state.is_live()) else {
                return Err(ContractError::limit("operations of this service"));
            };
            c.operations.remove(oldest);
        }
        c.operations.push_back(Operation {
            view: OperationView {
                id: operation,
                connection: id,
                title: plan.view.title,
                targets: plan.nodes.into_iter().map(|(_, _, label)| label).collect(),
                state: OperationState::Waiting,
                progress: OperationProgress::default(),
                reconciled: false,
            },
            nodes: nodes.clone(),
            ticket: 0,
            sink: sink.clone(),
        });
        let ticket = self.call(
            cx,
            id,
            Call::Invoke {
                operation,
                action: plan.view.action,
                nodes,
                sink,
                plan: kept,
            },
        );
        let c = self.connections.get_mut(&id).ok_or(ContractError::Stale)?;
        match ticket {
            Ok(t) => {
                if let Some(op) = c.operations.iter_mut().find(|o| o.view.id == operation) {
                    op.ticket = t;
                }
                self.started.push(operation);
                Self::changed(cx, id, Vec::new());
                Ok(operation)
            }
            Err(err) => {
                c.operations.retain(|o| o.view.id != operation);
                Err(err)
            }
        }
    }

    fn operation(&self, operation: u64) -> Option<&Operation> {
        self.connections
            .values()
            .find_map(|c| c.operations.iter().find(|o| o.view.id == operation))
    }

    /// Ask an operation to stop. What that achieved is what it reports.
    fn cancel_operation(&mut self, cx: &mut Cx<'_>, operation: u64) {
        let Some((id, ticket)) = self
            .operation(operation)
            .filter(|o| o.view.state.is_live())
            .map(|o| (o.view.connection, o.ticket))
        else {
            return;
        };
        let state = if let Some(r) = self.running.get(&ticket) {
            r.cancel.cancel();
            OperationState::Cancelling
        } else {
            // It never started.
            self.pending.retain(|p| p.ticket != ticket);
            OperationState::CancelledLocally
        };
        if let Some(op) = self
            .connections
            .get_mut(&id)
            .and_then(|c| c.operations.iter_mut().find(|o| o.view.id == operation))
        {
            // Nothing was done, so there is nothing to read again.
            op.view.reconciled = !state.is_live();
            op.view.state = state;
        }
        Self::changed(cx, id, Vec::new());
    }

    /// The provider named the command of a terminal: check it and hand it
    /// to the owner of the session, unless the person has turned back.
    fn open_terminal(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        operation: u64,
        call: Result<ProgramCall, ContractError>,
    ) {
        let line = call.and_then(|call| {
            let c = self.connections.get(&id).ok_or(ContractError::Stale)?;
            let op = self.operation(operation).ok_or(ContractError::Stale)?;
            if op.view.state != OperationState::Running {
                return Err(ContractError::Cancelled);
            }
            c.may(&[ServiceClass::Execute])?;
            let kind = self.descriptor(&c.kind).ok_or(ContractError::Unsupported)?;
            let line = exec::line(
                kind,
                &self.tools.get(&c.kind, kind.program.as_ref()),
                c.allowed_place(),
                &call,
                &[ServiceClass::Execute],
                None,
            )?;
            let target = op.view.targets.first().map_or("", String::as_str);
            Ok((line, format!("{target} · {}", c.name)))
        });
        match line {
            Ok((line, title)) => self.opening.push(Opening {
                operation,
                connection: id,
                line,
                title,
            }),
            Err(err) => self.operation_ended(cx, id, operation, Err(err)),
        }
    }

    fn operation_ended(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        operation: u64,
        result: Result<OperationEnd, ContractError>,
    ) {
        let state = match result {
            Ok(OperationEnd::Completed { message }) => {
                OperationState::Completed(service_line(&message))
            }
            Ok(OperationEnd::CancelledLocally) | Err(ContractError::Cancelled) => {
                OperationState::CancelledLocally
            }
            Ok(OperationEnd::CancelRequested) => OperationState::CancelRequested,
            Ok(OperationEnd::Uncertain { reason }) => {
                OperationState::Uncertain(service_line(&reason))
            }
            // The answer was lost, not the work.
            Err(
                err @ (ContractError::Interrupted
                | ContractError::Disconnected
                | ContractError::TimedOut),
            ) => OperationState::Uncertain(service_line(&err.to_string())),
            Err(err) if err == stopped() => {
                OperationState::Uncertain(service_line(&err.to_string()))
            }
            Err(err) => OperationState::Failed(service_line(&err.to_string())),
        };
        let Some(c) = self.connections.get_mut(&id) else {
            return;
        };
        let Some(op) = c.operations.iter_mut().find(|o| o.view.id == operation) else {
            return;
        };
        op.view.state = state;
        let mut nodes = op.nodes.clone();
        nodes.truncate(MAX_CHANGED_NODES);
        // Whatever it says, look at what is there now.
        let connected = matches!(c.state, ConnectionState::Connected(_));
        if c.watch.is_none() {
            c.all_stale();
        }
        if connected {
            let _ = self.call(
                cx,
                id,
                Call::Nodes {
                    ids: nodes,
                    operation: Some(operation),
                },
            );
        }
        Self::changed(cx, id, Vec::new());
    }

    /// When [`Subsystem::poll`] has something to do by itself.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        let reads = self
            .running
            .values()
            .filter(|r| r.what.is_some())
            .filter_map(|r| r.deadline);
        let changes = self.connections.values().filter_map(|c| {
            (!c.reading_changes && c.watch.as_ref().is_some_and(|(_, s)| s.has_changes()))
                .then_some(c.next_changes)
                .flatten()
        });
        reads
            .chain(changes)
            .chain(self.idle_at)
            .chain(
                self.connections
                    .values()
                    .filter(|_| self.shown)
                    .filter_map(|c| c.retry_at),
            )
            .chain(self.streams.next_deadline())
            .chain(self.runs.next_deadline())
            .min()
    }
}

/// The same reply, failed with `err`.
fn with_error(reply: Reply, err: ContractError) -> Reply {
    match reply {
        Reply::Connect(_) => Reply::Connect(Err(err)),
        Reply::Test(_) => Reply::Test(Err(err)),
        Reply::Endpoint(ask, _) => Reply::Endpoint(ask, Err(err)),
        Reply::Needs(plan, _) => Reply::Needs(plan, Err(err)),
        Reply::Children(p, a, _) => Reply::Children(p, a, Err(err)),
        Reply::Nodes(ids, op, _) => Reply::Nodes(ids, op, Err(err)),
        Reply::Detail(n, _) => Reply::Detail(n, Err(err)),
        Reply::Invoke(op, _) => Reply::Invoke(op, Err(err)),
        Reply::Terminal(op, _) => Reply::Terminal(op, Err(err)),
        Reply::PlanRun(run, _) => Reply::PlanRun(run, Err(err)),
        Reply::BeginRun(op, run, _) => Reply::BeginRun(op, run, Err(err)),
        Reply::Look(run, _) => Reply::Look(run, Err(err)),
        Reply::CleanUp(op, made, _) => Reply::CleanUp(op, made, Err(err)),
        Reply::FollowEnded(f, _) => Reply::FollowEnded(f, Err(err)),
    }
}

/// `detail` with the sensitive values nobody asked to see replaced.
fn masked(detail: &Detail, revealed: &BTreeSet<(usize, usize)>) -> Detail {
    let mut out = detail.clone();
    for (s, section) in out.sections.iter_mut().enumerate() {
        if let DetailSection::Fields { rows, .. } = section {
            for (r, row) in rows.iter_mut().enumerate() {
                if row.sensitive && !revealed.contains(&(s, r)) {
                    row.value = MASK.into();
                }
            }
        }
    }
    out
}

impl Subsystem for ServicesState {
    fn permission_changed(&mut self, cx: &mut Cx<'_>) {
        self.files_follow_permission(cx);
    }

    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        self.files_follow_permission(cx);
    }

    fn poll(&mut self, cx: &mut Cx<'_>) {
        while let Ok(answer) = self.answers.1.try_recv() {
            if let Reply::FollowEnded(..) = &answer.reply {
                self.watches.remove(&answer.ticket);
            } else if self
                .running
                .remove(&answer.ticket)
                .is_none_or(|r| r.what.is_none())
            {
                // Cancelled or given up: the place is free, the answer is
                // dropped.
                continue;
            }
            let current = self
                .connections
                .get(&answer.connection)
                .is_some_and(|c| c.epoch == answer.epoch);
            self.take(
                cx,
                answer.connection,
                answer.epoch,
                answer.ticket,
                answer.reply,
            );
            if let Some(now) = answer.moved.filter(|_| current) {
                match now {
                    Moved::To(now) => self.moved(cx, answer.connection, &now),
                    Moved::Exchanged => self.exchanged(cx, answer.connection),
                }
            }
        }
        // Reads past their deadline are given up now, whether or not the
        // provider returns.
        let late: Vec<u64> = self
            .running
            .iter()
            .filter(|(_, r)| r.what.is_some() && r.deadline.is_some_and(|d| cx.now >= d))
            .map(|(t, _)| *t)
            .collect();
        for ticket in late {
            let r = self.running.get_mut(&ticket).expect("listed above");
            r.cancel.cancel();
            let (id, what) = (r.connection, r.what.take());
            let epoch = self.connections.get(&id).map(|c| c.epoch);
            if let (Some(what), Some(epoch)) = (what, epoch) {
                self.take(cx, id, epoch, ticket, what);
            }
        }
        for c in self.connections.values_mut() {
            for op in c.operations.iter_mut().filter(|o| o.view.state.is_live()) {
                if let Some(progress) = op.sink.take() {
                    op.view.progress = progress;
                    cx.mark(Invalidation::Services {
                        connection: op.view.connection,
                        nodes: op.nodes.iter().take(MAX_CHANGED_NODES).cloned().collect(),
                    });
                }
            }
        }
        self.take_changes(cx);
        self.take_samples(cx);
        self.leave_streams(cx);
        self.dispatch(cx);
        self.retry(cx);
        if self.idle_at.is_some_and(|at| cx.now >= at) {
            self.idle_at = None;
            let ids: Vec<_> = self
                .connections
                .iter()
                .filter(|(id, _)| self.in_use(**id) && !self.streams.kept(**id))
                .map(|(id, _)| *id)
                .collect();
            for id in ids {
                self.let_go(id, ConnectionState::Idle);
                Self::changed(cx, id, Vec::new());
            }
        }
    }

    fn shutdown(&mut self) {
        self.pending.clear();
        for r in self.running.values() {
            r.cancel.cancel();
        }
        for w in self.watches.values() {
            w.cancel.cancel();
        }
        self.supervisor.shutdown(Duration::from_secs(2));
        self.tools.remove_settings();
    }
}

/// Also for a session that goes without being shut down: what follows a
/// service would go on otherwise.
impl Drop for ServicesState {
    fn drop(&mut self) {
        Subsystem::shutdown(self);
    }
}

impl std::fmt::Debug for ServicesState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServicesState")
            .field("kinds", &self.kinds.len())
            .field("connections", &self.connections.len())
            .field("running", &self.running.len())
            .finish_non_exhaustive()
    }
}

/// Calls and what is kept, for the measurements and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ServiceCounts {
    /// Calls made since the session started.
    pub calls: u64,
    pub running: usize,
    pub waiting: usize,
    pub watches: usize,
    pub streams: usize,
    pub samplers: usize,
    pub cached_nodes: usize,
}

impl Ide {
    /// Whatever runs under a permission that no longer counts ends now:
    /// terminals and runs, whoever took the permission back.
    fn services_end_unallowed(&mut self) {
        let terminals = self.terminals.of_services();
        let runs = self.tasks.of_services();
        if terminals.is_empty() && runs.is_empty() {
            return;
        }
        let state = &self.service_connections;
        let ended = |id: &ServiceConnectionId| !state.may_go_on(*id);
        let terminals: Vec<_> = terminals.into_iter().filter(|(_, c)| ended(c)).collect();
        let runs: BTreeSet<_> = runs.into_iter().filter(ended).collect();
        for (terminal, _) in terminals {
            self.close_terminal(terminal);
        }
        if !runs.is_empty() {
            let crate::session::Parts { mut cx, tasks, .. } = self.parts(Instant::now());
            tasks.end_services(&mut cx, &runs, "the service may no longer be used");
        }
    }

    /// Open the terminals the person agreed to.
    fn services_open_terminals(&mut self) {
        for o in std::mem::take(&mut self.service_connections.opening) {
            let allowed = self.service_connections.may_go_on(o.connection);
            let opened = if allowed {
                let crate::session::Parts {
                    mut cx, terminals, ..
                } = self.parts(Instant::now());
                terminals
                    .open_service(&mut cx, o.connection, o.title, &o.line.tool, o.line.args)
                    .map_err(|reason| ContractError::Failed { reason })
            } else {
                Err(ContractError::Cancelled)
            };
            let end = opened.map(|_| OperationEnd::Completed {
                message: "The terminal is open".into(),
            });
            self.with_services(|state, cx| {
                state.operation_ended(cx, o.connection, o.operation, end);
            });
        }
    }

    pub(crate) fn service_supervisor(&self) -> ide_process::Supervisor {
        self.service_connections.supervisor.clone()
    }

    pub(crate) fn with_services<R>(
        &mut self,
        step: impl FnOnce(&mut ServicesState, &mut Cx<'_>) -> R,
    ) -> R {
        self.services_follow_tools();
        let crate::session::Parts {
            mut cx,
            service_connections,
            ..
        } = self.parts(Instant::now());
        let out = step(service_connections, &mut cx);
        self.services_forget_output();
        self.services_end_unallowed();
        out
    }

    /// The service kinds extensions declare.
    pub fn service_kinds(&self) -> Vec<ServiceKindView> {
        let state = &self.service_connections;
        state
            .kinds
            .iter()
            .map(|(id, k)| ServiceKindView {
                descriptor: Arc::clone(&k.descriptor),
                off: state.usable(id).err(),
            })
            .collect()
    }

    /// Whether there is anything for the Services window to show.
    pub fn services_offered(&self) -> bool {
        self.service_connections
            .kinds
            .values()
            .any(|k| k.off.is_none())
            || !self.service_connections.connections.is_empty()
    }

    /// Give this build's code for the service kind `id`
    /// (`publisher.extension/name`). It is used while an enabled extension
    /// declares the kind.
    pub fn register_service_provider(&mut self, id: &str, provider: Arc<dyn ServiceProvider>) {
        self.service_connections
            .providers
            .insert(id.to_owned(), provider);
    }

    /// Declare a service kind that no manifest declares (tests, and
    /// first-party services that are not extensions).
    pub fn register_service_kind(
        &mut self,
        descriptor: ServiceKindDescriptor,
    ) -> Result<(), String> {
        if let Some((path, why)) = descriptor.problem() {
            return Err(format!("{path}: {why}"));
        }
        self.service_connections.kinds.insert(
            descriptor.id.as_str().to_owned(),
            Kind {
                descriptor: Arc::new(descriptor),
                declared: false,
                off: None,
                install: "sorite".into(),
            },
        );
        Ok(())
    }

    /// Follow the extensions: kinds of enabled ones are there, and those
    /// of others go with everything they were doing (ADR 0072). From
    /// [`Ide::extensions_changed`] and at start-up.
    pub(crate) fn services_follow_extensions(&mut self) {
        let mut declared: BTreeMap<String, (Arc<ServiceKindDescriptor>, String)> = BTreeMap::new();
        for record in self.extensions.records() {
            if let Some(m) = record.manifest.as_ref().filter(|_| record.is_enabled()) {
                for s in &m.contributes.services {
                    if let Some(d) = s.descriptor(&record.id) {
                        let install = record.install.as_ref().map(|i| i.key().to_owned());
                        declared.insert(
                            d.id.as_str().to_owned(),
                            (Arc::new(d), install.unwrap_or_default()),
                        );
                    }
                }
            }
        }
        let same = declared.iter().all(|(id, (d, install))| {
            self.service_connections
                .kinds
                .get(id)
                .is_some_and(|k| k.off.is_none() && k.descriptor == *d && k.install == *install)
        }) && self
            .service_connections
            .kinds
            .iter()
            .all(|(id, k)| !k.declared || k.off.is_some() || declared.contains_key(id));
        if same {
            return;
        }
        self.with_services(|state, cx| {
            let mut changed: BTreeSet<String> = BTreeSet::new();
            for (id, kind) in &mut state.kinds {
                if kind.declared && kind.off.is_none() && !declared.contains_key(id) {
                    kind.off = Some("its extension is off".into());
                    changed.insert(id.clone());
                }
            }
            for (id, (descriptor, install)) in declared {
                let kind = state.kinds.get(&id);
                if kind.is_none_or(|k| {
                    k.off.is_some() || k.descriptor != descriptor || k.install != install
                }) {
                    changed.insert(id.clone());
                    state.kinds.insert(
                        id,
                        Kind {
                            descriptor,
                            declared: true,
                            off: None,
                            install,
                        },
                    );
                }
            }
            let ids: Vec<_> = state
                .connections
                .iter()
                .filter(|(_, c)| changed.contains(&c.kind))
                .map(|(id, c)| (*id, c.kind.clone()))
                .collect();
            for (id, kind) in ids {
                let off = state.usable(&kind).err();
                if off.is_some() {
                    state.stop_everything(cx, id);
                }
                state.let_go(
                    id,
                    off.map_or(ConnectionState::Idle, ConnectionState::Unavailable),
                );
                ServicesState::changed(cx, id, Vec::new());
            }
            state.files.look_again();
            if state.shown {
                state.connect_shown(cx);
            }
            cx.mark(Invalidation::Presentation);
        });
    }

    /// Tell extensions about service kinds that answered for the first
    /// time (`onServiceKind`), and people about operations. Once per turn.
    pub(crate) fn services_tick(&mut self) {
        self.services_follow_tools();
        self.services_follow_session();
        self.services_files_tick();
        self.services_stream_output();
        self.services_end_unallowed();
        self.services_open_terminals();
        self.services_runs_tick();
        self.services_left_tick();
        let reported = std::mem::take(&mut self.service_connections.newly_reported);
        if !reported.is_empty() {
            self.extensions_services_found(&reported);
        }
        for operation in std::mem::take(&mut self.service_connections.started) {
            let Some(view) = self.service_operation(operation) else {
                continue;
            };
            let mut spec = crate::notifications::NotificationSpec::new(
                crate::notifications::NotificationLevel::Info,
                crate::notifications::NotificationSource::Subsystem("services"),
                view.title,
                view.targets.join(", "),
            );
            spec.key = Some(format!("service-operation-{operation}"));
            spec.awaited = true;
            spec.target = Some(crate::notifications::NotificationTarget::View(
                SERVICES_VIEW.into(),
            ));
            spec.progress = Some(crate::notifications::NotificationProgress {
                fraction: None,
                cancellable: true,
                steps: Vec::new(),
            });
            self.notify_operation(
                spec,
                Some(crate::notifications::Operation::Service(operation)),
            );
        }
    }

    /// The kinds that answered in this session.
    pub(crate) fn services_reported(&self) -> &BTreeSet<String> {
        &self.service_connections.reported
    }

    pub fn service_connections(&self) -> Vec<ConnectionView> {
        let state = &self.service_connections;
        state
            .connections
            .iter()
            .filter_map(|(id, c)| {
                Some(ConnectionView {
                    id: *id,
                    name: c.name.clone(),
                    kind: Arc::clone(state.descriptor(&c.kind)?),
                    connection_kind: c.connection_kind.clone(),
                    settings: Arc::clone(&c.settings),
                    secrets: c.secrets.clone(),
                    sign_ins: Arc::clone(&c.sign_ins),
                    access: c.access.clone(),
                    target: c.target.clone(),
                    tested: c.tested.clone(),
                    state: c.state.clone(),
                    filter: c.filter.clone(),
                    epoch: c.epoch,
                    unwatched: c.unwatched.clone(),
                })
            })
            .collect()
    }

    /// A Services view is on screen, or none is. Showing one connects;
    /// [`IDLE_GRACE`] after hiding the last, everything is let go. Running
    /// operations go on.
    pub fn services_shown(&mut self, shown: bool) {
        if self.service_connections.shown == shown {
            return;
        }
        if shown {
            self.activate_extensions(
                &ide_extensions::ActivationEvent::View(SERVICES_SURFACE.to_owned()),
                None,
            );
        }
        if shown {
            self.services_read_suggestions();
        }
        self.with_services(|state, cx| {
            state.shown = shown;
            if shown {
                state.files.look_again();
            }
            if !shown {
                state.stop_all_measuring(cx);
                state.view_streams(cx, &BTreeSet::new());
            }
            state.idle_at = (!shown).then(|| cx.now + IDLE_GRACE);
            if shown {
                state.follow_file(cx);
                state.connect_shown(cx);
            }
        });
    }

    /// The list under `parent` is drawn. Call it for every open node when
    /// drawing; it reads only what is missing or out of date.
    pub fn service_expand(&mut self, id: ServiceConnectionId, parent: Option<&NodeId>) {
        self.with_services(|state, cx| state.expand(cx, id, parent));
    }

    /// Read the next page under `parent`.
    pub fn service_more(&mut self, id: ServiceConnectionId, parent: Option<&NodeId>) {
        self.with_services(|state, cx| state.more(cx, id, parent));
    }

    pub fn service_children(
        &self,
        id: ServiceConnectionId,
        parent: Option<&NodeId>,
    ) -> Option<&ChildList> {
        self.service_connections
            .connections
            .get(&id)?
            .lists
            .get(&parent.cloned())
            .filter(|l| l.read || l.view.loading || l.view.error.is_some())
            .map(|l| &l.view)
    }

    /// Narrow a connection's tree. What the kind does not declare is
    /// left out.
    pub fn service_filter(&mut self, id: ServiceConnectionId, filter: ServiceFilter) {
        self.with_services(|state, cx| state.set_filter(cx, id, filter));
    }

    /// Read again what is shown, or try to connect again.
    pub fn service_refresh(&mut self, id: ServiceConnectionId) {
        self.with_services(|state, cx| state.refresh(cx, id));
    }

    /// The details of `node` are drawn: read them if they are missing or
    /// out of date.
    pub fn service_open_detail(&mut self, id: ServiceConnectionId, node: &NodeId) {
        self.with_services(|state, cx| state.open_detail(cx, id, node));
    }

    pub fn service_detail(&self, id: ServiceConnectionId, node: &NodeId) -> Option<&DetailView> {
        self.service_connections
            .connections
            .get(&id)?
            .details
            .iter()
            .find(|d| d.node == *node)
            .map(|d| &d.view)
    }

    /// Show or hide a sensitive value: field `row` of section `section`.
    pub fn service_reveal(
        &mut self,
        id: ServiceConnectionId,
        node: &NodeId,
        section: usize,
        row: usize,
        show: bool,
    ) {
        self.with_services(|state, cx| state.reveal(cx, id, node, (section, row), show));
    }

    /// Whether the action could be asked for now, and if not, why.
    pub fn service_action_check(
        &self,
        id: ServiceConnectionId,
        action: &str,
        nodes: &[NodeId],
    ) -> Result<(), ContractError> {
        self.service_connections.check(id, action, nodes).map(drop)
    }

    /// Ask for a declared action on resources that were read.
    pub fn service_invoke(
        &mut self,
        id: ServiceConnectionId,
        action: &str,
        nodes: &[NodeId],
    ) -> Result<Invoked, ContractError> {
        self.service_invoke_with(id, action, nodes, &BTreeMap::new())
    }

    /// [`Self::service_invoke`] with what the person filled in.
    pub fn service_invoke_with(
        &mut self,
        id: ServiceConnectionId,
        action: &str,
        nodes: &[NodeId],
        input: &BTreeMap<String, String>,
    ) -> Result<Invoked, ContractError> {
        self.with_services(|state, cx| state.invoke(cx, id, action, nodes, input))
    }

    /// The question waiting for the person.
    pub fn service_confirmation(&self) -> Option<&ServiceConfirmation> {
        self.service_connections
            .confirmation
            .as_ref()
            .map(|p| &p.view)
    }

    /// The person agreed. `Stale` when anything they were told is no
    /// longer so: ask again.
    pub fn service_confirm(&mut self, confirmation: u64) -> Result<u64, ContractError> {
        self.with_services(|state, cx| state.confirm(cx, confirmation))
    }

    /// The person said no.
    pub fn service_decline(&mut self) {
        self.service_connections.confirmation = None;
    }

    pub fn service_operations(&self, id: ServiceConnectionId) -> Vec<OperationView> {
        self.service_connections
            .connections
            .get(&id)
            .map(|c| c.operations.iter().map(|o| o.view.clone()).collect())
            .unwrap_or_default()
    }

    pub fn service_operation(&self, operation: u64) -> Option<OperationView> {
        self.service_connections
            .operation(operation)
            .map(|o| o.view.clone())
    }

    pub fn service_cancel_operation(&mut self, operation: u64) {
        self.with_services(|state, cx| state.cancel_operation(cx, operation));
    }

    pub fn service_counts(&self) -> ServiceCounts {
        let s = &self.service_connections;
        ServiceCounts {
            calls: s.calls,
            running: s.running.len(),
            waiting: s.pending.len(),
            watches: s.following(|f| f == Follows::Changes),
            streams: s.following(|f| matches!(f, Follows::Stream(_))),
            samplers: s.following(|f| f == Follows::Samples),
            cached_nodes: s.connections.values().map(Connection::cached).sum(),
        }
    }

    /// Operations and calls that belong to `extension` and have not ended.
    pub(crate) fn services_owned_operations(&self, extension: &str) -> Vec<(u64, String)> {
        self.service_connections
            .connections
            .values()
            .filter(|c| c.kind.split_once('/').is_some_and(|(e, _)| e == extension))
            .flat_map(|c| &c.operations)
            .filter(|o| o.view.state.is_live())
            .map(|o| (o.view.id, o.view.title.clone()))
            .collect()
    }

    /// Reads and watches of `extension` that were told to stop and have
    /// not returned, beside [`Self::services_owned_operations`].
    pub(crate) fn services_owned_reads(&self, extension: &str) -> usize {
        let s = &self.service_connections;
        let owned = |id: &ServiceConnectionId| {
            s.connections
                .get(id)
                .is_some_and(|c| c.kind.split_once('/').is_some_and(|(e, _)| e == extension))
        };
        s.running
            .values()
            .filter(|r| !r.operation && owned(&r.connection))
            .count()
            + s.watches.values().filter(|w| owned(&w.connection)).count()
    }

    /// End the grace after hiding now.
    #[cfg(any(test, feature = "testing"))]
    pub fn services_idle_now_for_test(&mut self) {
        if let Some(at) = &mut self.service_connections.idle_at {
            *at = Instant::now();
        }
    }

    /// Give up every read now, as if its deadline had passed.
    #[cfg(any(test, feature = "testing"))]
    pub fn services_deadline_now_for_test(&mut self) {
        for r in self.service_connections.running.values_mut() {
            if let Some(d) = &mut r.deadline {
                *d = Instant::now();
            }
        }
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn service_threads_for_test(&self) -> usize {
        self.service_connections.workers.threads()
    }
}
