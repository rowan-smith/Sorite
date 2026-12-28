//! Lazy, shared language-service lifecycle.
//!
//! One service exists per `(workspace root, server id)`. A service starts when
//! the first document that needs it is opened, is shared by every compatible
//! document, and is shut down only after it has had no documents for
//! [`ResourcePolicy::idle_grace`]. Crashed services restart with backoff while
//! documents still need them. Document text is never owned here: buffers
//! live in the core and survive any service eviction.
//!
//! The manager never blocks the caller except in [`LanguageServiceManager::shutdown_all`].
//! All server output is delivered through [`LanguageServiceManager::poll`].

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_text::{AppliedChange, Utf16Position};
use lsp_types::{
    ClientCapabilities, CodeActionCapabilityResolveSupport, CodeActionClientCapabilities,
    CodeActionKindLiteralSupport, CodeActionLiteralSupport, CodeLensWorkspaceClientCapabilities,
    CompletionClientCapabilities, CompletionItemCapability, CompletionItemCapabilityResolveSupport,
    Diagnostic, DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    DidSaveTextDocumentParams, FailureHandlingKind, GeneralClientCapabilities, GotoCapability,
    HoverClientCapabilities, InitializeParams, InitializeResult,
    InlayHintWorkspaceClientCapabilities, MarkupKind, ParameterInformationSettings, Position,
    PositionEncodingKind, PublishDiagnosticsClientCapabilities, Range, RenameClientCapabilities,
    ResourceOperationKind, SemanticTokensWorkspaceClientCapabilities, ServerCapabilities,
    SignatureHelpClientCapabilities, SignatureInformationSettings, TextDocumentClientCapabilities,
    TextDocumentContentChangeEvent, TextDocumentIdentifier, TextDocumentItem,
    TextDocumentSyncCapability, TextDocumentSyncClientCapabilities, TextDocumentSyncKind, Uri,
    VersionedTextDocumentIdentifier, WorkspaceClientCapabilities, WorkspaceEditClientCapabilities,
    WorkspaceFolder,
};
use serde_json::Value;

use ide_process::{Decision, ExecutionTarget, ServicePolicy, Stop, Supervision, Supervisor};

use super::client::{ClientError, LspClient, PendingKind, TransportEvent, TransportLimits};
use super::inbox::{InboundBudget, Inbox, Terminal};
use super::semantic::{SemanticOp, SemanticRequest, SemanticResponse, TriggerCharacters};
use super::start_watch::{self, CpuProbe, StartWatch, Verdict};
use super::{ServerConfig, path_to_uri};
use crate::{Capability, CapabilitySet};

/// Lines of a server's error output quoted when it does not finish
/// starting in time.
const STALL_TAIL_LINES: usize = 8;

/// Resource policy for language services. Values are deliberately modest;
/// see the lazy-loading documentation for the rationale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourcePolicy {
    /// How long a service with no open documents keeps running, so rapid tab
    /// switching does not cause restart churn.
    pub idle_grace: Duration,
    /// Soft cap on concurrently running services. When reached, the
    /// longest-idle service is stopped first; services with open documents
    /// are never evicted to satisfy the cap.
    pub max_running: usize,
    /// Automatic restarts after crashes before giving up.
    pub max_restarts: u32,
    pub restart_backoff: Duration,
    /// How long a server may take to answer `initialize` when it does
    /// nothing visible.
    pub init_timeout: Duration,
    /// The same for one that is at work (P4H-010): uses the processor or
    /// writes something.
    pub init_limit: Duration,
    /// How long a server that announces when its project is loaded
    /// ([`super::ServerStartup::ready`]) may take after `initialize`.
    pub project_load_timeout: Duration,
    pub request_timeout: Duration,
    /// `workspace/executeCommand` requests, which can wait for a project
    /// import (JDT LS starting a debug session on a cold workspace).
    pub command_timeout: Duration,
    pub shutdown_timeout: Duration,
    /// Queue and message limits of each connection.
    pub transport: TransportLimits,
    /// Inbound message memory shared by every connection (each connection
    /// also has its own limit in [`TransportLimits`]).
    pub max_inbound_bytes: usize,
    /// Events handled per [`LanguageServiceManager::poll`], shared fairly
    /// between services. Remaining events wait for the next poll.
    pub max_events_per_poll: usize,
    /// Cooperative time budget for handling events in one poll: checked
    /// between events, so one expensive event can overrun it. Not a
    /// frame-time guarantee.
    pub poll_budget: Duration,
}

impl ResourcePolicy {
    /// How long a request of `kind` may wait for its answer; `None` for
    /// one that only the person ends.
    pub fn timeout_for(&self, kind: &PendingKind) -> Option<Duration> {
        Some(match kind {
            PendingKind::Semantic { op, .. } if op.is_search() => return None,
            // The starting service's own deadline ends it, with the
            // server's last output; an answer before that still counts.
            PendingKind::Initialize => self
                .init_limit
                .max(self.init_timeout)
                .max(self.request_timeout),
            PendingKind::Command { .. } => self.command_timeout.max(self.request_timeout),
            // Asked for by the person, cancellable, and the first answer
            // compiles the project.
            PendingKind::Extension(_)
            | PendingKind::Semantic {
                op: SemanticOp::QueryFacts,
                ..
            } => self.command_timeout.max(self.request_timeout),
            _ => self.request_timeout,
        })
    }

    fn start_watch(&self) -> StartWatch {
        StartWatch::new(Instant::now(), self.init_timeout, self.init_limit)
    }

    /// The shared supervised-service policy with this policy's restart
    /// limits ([`ServicePolicy::LANGUAGE_SERVER`] by default).
    pub fn service_policy(&self) -> ServicePolicy {
        ServicePolicy {
            max_restarts: self.max_restarts,
            restart_backoff: self.restart_backoff,
            ..ServicePolicy::LANGUAGE_SERVER
        }
    }
}

impl Default for ResourcePolicy {
    fn default() -> Self {
        Self {
            idle_grace: Duration::from_secs(30),
            max_running: 4,
            max_restarts: 3,
            restart_backoff: Duration::from_secs(2),
            init_timeout: Duration::from_secs(60),
            init_limit: Duration::from_secs(300),
            project_load_timeout: Duration::from_secs(600),
            request_timeout: Duration::from_secs(10),
            command_timeout: Duration::from_secs(60),
            shutdown_timeout: Duration::from_secs(2),
            transport: TransportLimits::default(),
            max_inbound_bytes: 256 * 1024 * 1024,
            max_events_per_poll: 256,
            poll_budget: Duration::from_millis(4),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ServiceKey {
    pub root: PathBuf,
    pub server_id: String,
    /// Where the server runs (PF-011). Only `Local` starts; a service of
    /// any other target is refused at launch, never run here instead.
    pub target: ExecutionTarget,
}

/// What a running service is used for ([`LanguageServiceManager::uses`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceUse {
    pub key: ServiceKey,
    pub ready_since: Instant,
    pub has_documents: bool,
    /// A request is unanswered, or something such as a debug session holds
    /// the server.
    pub waited_for: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceState {
    Starting,
    Running,
    Stopping,
    Stopped,
    /// Crashed; restarts at `restart_at` if documents still need it.
    Crashed {
        message: String,
    },
    /// Will not be restarted automatically (missing binary, repeated crashes,
    /// failed initialisation).
    Failed {
        message: String,
    },
}

impl ServiceState {
    pub fn label(&self) -> &'static str {
        match self {
            ServiceState::Starting => "starting",
            ServiceState::Running => "running",
            ServiceState::Stopping => "stopping",
            ServiceState::Stopped => "stopped",
            ServiceState::Crashed { .. } => "crashed",
            ServiceState::Failed { .. } => "unavailable",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ServiceStatus {
    pub key: ServiceKey,
    pub state: ServiceState,
    pub documents: usize,
    pub pid: Option<u32>,
    pub capabilities: CapabilitySet,
}

#[derive(Debug, Clone)]
pub enum ManagerEvent {
    /// Regions of a document the active configuration does not compile
    /// (clangd's skipped preprocessor branches), replacing earlier ones.
    InactiveRegions {
        key: ServiceKey,
        uri: Uri,
        version: Option<i32>,
        regions: Vec<Range>,
    },
    /// The server is initialised. Send `didOpen` for every document returned
    /// by [`LanguageServiceManager::documents_awaiting_open`].
    Ready { key: ServiceKey },
    StateChanged {
        key: ServiceKey,
        state: ServiceState,
    },
    Diagnostics {
        key: ServiceKey,
        uri: Uri,
        version: Option<i32>,
        diagnostics: Vec<Diagnostic>,
    },
    /// The answer to [`LanguageServiceManager::request`], or why there is
    /// none (cancelled, timed out, server gone). Every request completes
    /// exactly once.
    Semantic {
        tag: u64,
        op: SemanticOp,
        /// The service generation that answered; compare with the one
        /// recorded when the request was sent.
        generation: u64,
        result: Result<SemanticResponse, String>,
    },
    /// The answer to [`LanguageServiceManager::execute_command`], or why
    /// there is none. Every command completes exactly once.
    Command {
        key: ServiceKey,
        tag: u64,
        generation: u64,
        result: Result<Value, String>,
    },
    /// The server is past its ordinary time to start and goes on because
    /// it is at work ([`LanguageServiceManager::is_starting_slowly`]).
    StartingSlowly { key: ServiceKey },
    /// `window/showMessage` from the server.
    Message { key: ServiceKey, message: String },
    /// The server sent an edit (`workspace/applyEdit`). It was not
    /// applied: the client answered `applied: false`, and the host decides
    /// whether to show it for review (only while it runs an allowlisted
    /// refactoring command on that server).
    ApplyEdit {
        key: ServiceKey,
        generation: u64,
        label: Option<String>,
        edit: lsp_types::WorkspaceEdit,
    },
    /// The server asked for results of `kind` to be fetched again for
    /// every document it serves (`workspace/*/refresh`).
    Refresh {
        key: ServiceKey,
        kind: super::client::RefreshKind,
    },
    /// The server's semantic readiness changed (contract 3.29): it started
    /// or finished loading or indexing its project.
    Readiness {
        key: ServiceKey,
        readiness: super::readiness::SemanticReadiness,
    },
    /// A line for the server's output log: `window/logMessage`, or a
    /// (redacted) line the server wrote to stderr.
    Log {
        key: ServiceKey,
        level: LogLevel,
        message: String,
    },
}

/// Where a server log line came from, and its severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Error,
    Warning,
    Info,
    Log,
    Stderr,
}

impl LogLevel {
    /// The `window/logMessage` `type` (1 error .. 4 log, 5 debug).
    fn from_lsp(kind: Option<u64>) -> Self {
        match kind {
            Some(1) => LogLevel::Error,
            Some(2) => LogLevel::Warning,
            Some(3) => LogLevel::Info,
            _ => LogLevel::Log,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error("language service is unavailable: {0}")]
    Unavailable(String),
    #[error("language service is not ready")]
    NotReady,
    #[error("the language server does not support {0}")]
    Unsupported(&'static str),
    #[error(
        "the limit of {0} running language services is reached and every one is in use; close files using another language or raise the limit in your profile"
    )]
    LimitReached(usize),
    #[error(transparent)]
    Client(#[from] ClientError),
}

#[derive(Debug)]
struct TrackedDocument {
    uri: Uri,
    language_id: String,
    version: i32,
    opened_on_server: bool,
    /// Pull diagnostics (servers in [`PULL_DIAGNOSTICS_SERVERS`]): when
    /// the request in flight was sent, and whether the text changed since
    /// (ask again on the answer, so at most one is in flight).
    pulling: Option<Instant>,
    pull_again: bool,
    /// The last pulled and pushed diagnostics, merged into one event, so
    /// one never replaces the other (rust-analyzer pulls its own and
    /// pushes `cargo check`'s).
    pulled: Vec<Diagnostic>,
    pushed: Vec<Diagnostic>,
    /// The build it is answered for ([`super::DocumentContexts`]).
    context: super::contexts::State,
}

/// Servers that report their own diagnostics only when the client pulls
/// them (`textDocument/diagnostic`), by server id: rust-analyzer since it
/// moved its native diagnostics (type errors, inactive code) to pull, and
/// Microsoft's Roslyn language server, which never pushes any.
/// Others keep pushing; offering pull to all would change how every server
/// reports.
pub const PULL_DIAGNOSTICS_SERVERS: &[&str] = &["rust-analyzer", "roslyn-language-server"];
/// A pull unanswered this long is given up, so a lost answer never stops
/// later pulls.
const PULL_STALE: Duration = Duration::from_secs(30);

#[derive(Debug)]
struct Service {
    /// Its own key, for events about it.
    key: ServiceKey,
    config: ServerConfig,
    state: ServiceState,
    client: Option<LspClient>,
    generation: u64,
    /// Keyed by the URI string: `Uri` caches parsed parts internally and is
    /// not a suitable map key.
    documents: HashMap<String, TrackedDocument>,
    idle_since: Option<Instant>,
    /// Holders that need the server running without a document (a debug
    /// session whose adapter lives in the server); never idle while held.
    holds: u32,
    /// Crash budget and scheduled restart (the shared policy).
    supervision: Supervision,
    /// Stderr lines of this connection already reported as `Log`.
    stderr_seen: u64,
    /// Whether it still starts or hangs, until `initialize` is answered.
    start: StartWatch,
    /// Messages received from this process.
    heard: u64,
    /// Initialised and loading its project since then: still `Starting`
    /// until the server says it is loaded ([`super::ServerStartup::ready`]).
    loading_since: Option<Instant>,
    /// How far Sorite's extension is loaded in this process.
    extension: super::extension::State,
    /// Whether the server's answers cover its project (contract 3.29).
    readiness: super::readiness::Tracker,
    /// The check it runs after a save (contract 3.31).
    save_check: super::save_check::Tracker,
    stop_deadline: Option<Instant>,
    /// When it last became usable.
    ready_since: Option<Instant>,
    capabilities: Option<ServerCapabilities>,
    /// The `serverInfo` name and version from `initialize`, when sent.
    server_info: Option<(String, Option<String>)>,
    /// Pull diagnostics in flight: tag to (document, version asked).
    pulls: HashMap<u64, (String, i32)>,
    next_pull: u64,
    /// Events from this generation's connection (bounded in count and
    /// bytes, per service so one noisy server cannot starve another). A
    /// new generation gets a new inbox, so late messages from a retired
    /// connection can never be read.
    inbox: Arc<Inbox>,
}

impl Drop for Service {
    fn drop(&mut self) {
        // Wake and stop the reader if it is waiting for room.
        self.inbox.cancel();
    }
}

/// The event that completes a request the host is waiting for, when it
/// ends without an answer.
fn unanswered(
    key: &ServiceKey,
    kind: PendingKind,
    generation: u64,
    reason: &str,
) -> Option<ManagerEvent> {
    match kind {
        PendingKind::Semantic { tag, op } => Some(ManagerEvent::Semantic {
            tag,
            op,
            generation,
            result: Err(reason.to_owned()),
        }),
        PendingKind::Command { tag } => Some(ManagerEvent::Command {
            key: key.clone(),
            tag,
            generation,
            result: Err(reason.to_owned()),
        }),
        PendingKind::Initialize
        | PendingKind::Shutdown
        | PendingKind::PullDiagnostics { .. }
        | PendingKind::Contexts { .. }
        | PendingKind::Extension(_) => None,
    }
}

/// Retire a service's connection: kill the process, stop its reader and
/// complete every outstanding request exactly once with `reason`.
fn retire(service: &mut Service, reason: &str, events: &mut Vec<ManagerEvent>) {
    if let Some(client) = service.client.take() {
        client.kill();
        for kind in client.take_all_pending() {
            events.extend(unanswered(&service.key, kind, service.generation, reason));
        }
    }
    service.inbox.cancel();
}

impl Service {
    /// When a starting service may have taken too long: to initialise, or
    /// to load its project.
    fn start_deadline(&self, policy: &ResourcePolicy) -> Instant {
        match self.loading_since {
            Some(since) => since + policy.project_load_timeout,
            None => self.start.deadline(),
        }
    }

    /// Initialised, and loaded where the server says so: usable now.
    fn became_ready(&mut self, events: &mut Vec<ManagerEvent>) {
        self.loading_since = None;
        self.ready_since = Some(Instant::now());
        self.state = ServiceState::Running;
        if self.documents.is_empty() {
            self.idle_since = Some(Instant::now());
        }
        events.push(ManagerEvent::StateChanged {
            key: self.key.clone(),
            state: ServiceState::Running,
        });
        events.push(ManagerEvent::Ready {
            key: self.key.clone(),
        });
        if self.readiness.running() {
            events.push(ManagerEvent::Readiness {
                key: self.key.clone(),
                readiness: self.readiness.readiness(),
            });
        }
    }

    fn extension_config(&self) -> Option<&super::ServerExtension> {
        self.config.startup.as_ref()?.extension.as_ref()
    }

    /// Whether Sorite's extension can be asked now. The first use loads
    /// it (`false`: loading); an extension that failed stays unused until
    /// the server restarts.
    fn extension_ready(&mut self) -> Result<bool, String> {
        use super::extension::{ACTIVATE, State, Step};
        match &self.extension {
            State::Ready => Ok(true),
            State::Loading => Ok(false),
            State::Failed(why) => Err(why.clone()),
            State::Unused => {
                let path = self
                    .extension_config()
                    .and_then(|e| e.path.as_ref())
                    .and_then(|p| p.to_str())
                    .ok_or("Sorite's extension for this server is not installed")?
                    .to_owned();
                self.extension_request(
                    ACTIVATE,
                    serde_json::json!({ "assemblyFilePath": path }),
                    Step::Activate,
                );
                match &self.extension {
                    State::Failed(why) => Err(why.clone()),
                    _ => Ok(false),
                }
            }
        }
    }

    fn extension_request(&mut self, method: &str, params: Value, step: super::extension::Step) {
        use super::extension::State;
        let sent = match &mut self.client {
            Some(client) => client
                .request(method, params, PendingKind::Extension(step))
                .map_err(|e| e.to_string()),
            None => Err("the language server is not running".into()),
        };
        self.extension = match sent {
            Ok(_) => State::Loading,
            Err(why) => State::Failed(why),
        };
    }

    /// An answer while loading the extension: loaded, then the right
    /// versions, then usable. Anything else ends its use, and the server
    /// goes on without it.
    fn extension_answered(&mut self, step: super::extension::Step, result: Result<Value, String>) {
        use super::extension::{self, State, Step};
        let Some(config) = self.extension_config().cloned() else {
            return;
        };
        let checked = result.and_then(|value| match step {
            Step::Activate => extension::loaded(&config, &value),
            Step::Hello => extension::versions(&config, &value),
        });
        match (step, checked) {
            (Step::Activate, Ok(())) => self.extension_request(
                extension::DISPATCH_WORKSPACE,
                serde_json::json!({
                    "messageName": config.hello,
                    "message": serde_json::json!({ "contract": config.contract }).to_string(),
                }),
                Step::Hello,
            ),
            (Step::Hello, Ok(())) => self.extension = State::Ready,
            (_, Err(why)) => {
                if let Some(client) = &self.client
                    && let Some(path) = config.path.as_ref().and_then(|p| p.to_str())
                {
                    let _ = client.notify(
                        extension::DEACTIVATE,
                        serde_json::json!({ "assemblyFilePath": path }),
                    );
                }
                self.extension = State::Failed(format!(
                    "Sorite's extension {} is not used: {why}",
                    config.id
                ));
            }
        }
    }

    fn sync_kind(&self) -> TextDocumentSyncKind {
        match self
            .capabilities
            .as_ref()
            .and_then(|c| c.text_document_sync.as_ref())
        {
            Some(TextDocumentSyncCapability::Kind(kind)) => *kind,
            Some(TextDocumentSyncCapability::Options(options)) => {
                options.change.unwrap_or(TextDocumentSyncKind::NONE)
            }
            None => TextDocumentSyncKind::NONE,
        }
    }

    fn capability_set(&self) -> CapabilitySet {
        let Some(caps) = &self.capabilities else {
            return CapabilitySet::empty();
        };
        let mut set = CapabilitySet::empty().with(Capability::Diagnostics);
        for (op, capability) in [
            (SemanticOp::Definition, Capability::Definition),
            (SemanticOp::Hover, Capability::Hover),
            (SemanticOp::Completion, Capability::Completion),
            (SemanticOp::References, Capability::References),
            (SemanticOp::Rename, Capability::Rename),
            (SemanticOp::Formatting, Capability::Formatting),
            (SemanticOp::CodeActions, Capability::CodeActions),
            (SemanticOp::SignatureHelp, Capability::SignatureHelp),
        ] {
            if op.supported_by(caps) {
                set.insert(capability);
            }
        }
        set
    }
}

/// No open documents and no outstanding requests (operation leases).
fn is_idle(service: &Service) -> bool {
    service.holds == 0
        && service.documents.is_empty()
        && service
            .client
            .as_ref()
            .is_none_or(|c| c.pending_count() == 0)
}

/// `message`, and what the server lacks to run at all when the host knows.
fn with_gap(message: String, config: &ServerConfig) -> String {
    match &config.runtime_gap {
        Some(gap) => format!("{message}. {gap}"),
        None => message,
    }
}

/// The meaningful start of a server's stderr: up to eight non-empty lines,
/// at most 700 bytes, joined with `; `.
fn stderr_cause(stderr: &str) -> String {
    let mut out = String::new();
    for line in stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("Learn more") && !l.starts_with("https://"))
        .take(8)
    {
        if out.len() + line.len() > 700 {
            break;
        }
        if !out.is_empty() {
            out.push_str("; ");
        }
        out.push_str(line);
    }
    out
}

type Waker = Arc<dyn Fn() + Send + Sync>;

pub struct LanguageServiceManager {
    policy: ResourcePolicy,
    services: HashMap<ServiceKey, Service>,
    waker: Waker,
    cpu_probe: Option<CpuProbe>,
    /// Round-robin start position for fair polling.
    poll_cursor: usize,
    /// Events left in a queue after the last poll's budget ran out.
    backlog: bool,
    /// Completions produced outside `poll` (cancellation, restart, stop),
    /// delivered by the next `poll`.
    outbox: Vec<ManagerEvent>,
    /// Inbound memory shared by every connection.
    inbound: Arc<InboundBudget>,
    next_generation: u64,
    /// Send the first message only once the connection has ended.
    #[cfg(test)]
    wait_for_the_end_first: bool,
    spawn_count: u64,
    supervisor: Supervisor,
    /// Semantic requests made while their server was starting (for
    /// example the first request after an idle unload), sent once it is
    /// running and the document is open on it. Bounded; each completes
    /// exactly once.
    queued: Vec<QueuedRequest>,
}

/// The most requests held for starting servers, across all services.
pub const MAX_QUEUED_REQUESTS: usize = 32;
/// Searches of the whole solution one server works on at a time; more wait
/// in the queue, so that they never hold up what the person types.
pub const MAX_SEARCHES: usize = 2;

#[derive(Debug)]
struct QueuedRequest {
    key: ServiceKey,
    generation: u64,
    uri: String,
    op: SemanticOp,
    params: Value,
    tag: u64,
}

impl std::fmt::Debug for LanguageServiceManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanguageServiceManager")
            .field("policy", &self.policy)
            .field("services", &self.services.len())
            .finish()
    }
}

impl LanguageServiceManager {
    /// `waker` is invoked from transport threads whenever an event is queued,
    /// so a UI can schedule a `poll` without busy-waiting.
    pub fn new(policy: ResourcePolicy, waker: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            inbound: InboundBudget::new(policy.max_inbound_bytes),
            policy,
            services: HashMap::new(),
            poll_cursor: 0,
            backlog: false,
            outbox: Vec::new(),
            queued: Vec::new(),
            waker: Arc::new(waker),
            cpu_probe: None,
            next_generation: 0,
            #[cfg(test)]
            wait_for_the_end_first: false,
            spawn_count: 0,
            supervisor: Supervisor::new(),
        }
    }

    pub fn policy(&self) -> &ResourcePolicy {
        &self.policy
    }

    pub fn set_policy(&mut self, policy: ResourcePolicy) {
        self.policy = policy;
    }

    /// The shared inbound memory budget (instrumentation and tests).
    pub fn inbound_budget(&self) -> &Arc<InboundBudget> {
        &self.inbound
    }

    /// Number of server processes started since creation (instrumentation).
    pub fn spawn_count(&self) -> u64 {
        self.spawn_count
    }

    /// The supervisor of every server process (the resource monitor
    /// reads what it reports about them).
    pub fn supervisor(&self) -> &Supervisor {
        &self.supervisor
    }

    pub fn statuses(&self) -> Vec<ServiceStatus> {
        let mut statuses: Vec<_> = self
            .services
            .iter()
            .map(|(key, service)| ServiceStatus {
                key: key.clone(),
                state: service.state.clone(),
                documents: service.documents.len(),
                pid: service.client.as_ref().and_then(LspClient::pid),
                capabilities: service.capability_set(),
            })
            .collect();
        statuses.sort_by(|a, b| a.key.cmp(&b.key));
        statuses
    }

    /// What each running service is used for, by key.
    pub fn uses(&self) -> Vec<ServiceUse> {
        let mut uses: Vec<_> = self
            .services
            .iter()
            .filter(|(_, s)| s.state == ServiceState::Running)
            .filter_map(|(key, s)| {
                Some(ServiceUse {
                    key: key.clone(),
                    ready_since: s.ready_since?,
                    has_documents: !s.documents.is_empty(),
                    waited_for: s.holds > 0
                        || s.client.as_ref().is_some_and(|c| c.pending_count() > 0),
                })
            })
            .collect();
        uses.sort_by(|a, b| a.key.cmp(&b.key));
        uses
    }

    /// The executables of services with a live process (starting,
    /// running or stopping), for "in use" checks.
    pub fn live_commands(&self) -> Vec<(ServiceKey, PathBuf)> {
        self.services
            .iter()
            .filter(|(_, s)| s.client.is_some())
            .filter(|(_, s)| {
                matches!(
                    s.state,
                    ServiceState::Starting | ServiceState::Running | ServiceState::Stopping
                )
            })
            .map(|(k, s)| (k.clone(), s.config.command.clone()))
            .collect()
    }

    pub fn status(&self, key: &ServiceKey) -> Option<ServiceStatus> {
        self.statuses().into_iter().find(|s| &s.key == key)
    }

    /// Process ids of running servers, for process-tree measurements.
    pub fn pids(&self) -> Vec<u32> {
        self.services
            .values()
            .filter_map(|s| s.client.as_ref().and_then(LspClient::pid))
            .collect()
    }

    /// Register a document with the service for `key`, starting the service
    /// if needed. If the server is already initialised, `didOpen` is sent
    /// immediately using `text`; otherwise it is sent after `Ready`.
    pub fn open_document(
        &mut self,
        key: &ServiceKey,
        config: &ServerConfig,
        uri: Uri,
        language_id: &str,
        version: i32,
        text: impl FnOnce() -> String,
    ) -> Result<(), ServiceError> {
        if let Some(service) = self.services.get(key)
            && let ServiceState::Failed { message } = &service.state
        {
            return Err(ServiceError::Unavailable(message.clone()));
        }
        if !self.services.contains_key(key) {
            self.make_room()?;
            let service = self.start(key, config)?;
            self.services.insert(key.clone(), service);
        }
        let service = self.services.get_mut(key).expect("inserted above");
        service.idle_since = None;
        service.documents.insert(
            uri.as_str().to_owned(),
            TrackedDocument {
                uri: uri.clone(),
                language_id: language_id.to_owned(),
                version,
                opened_on_server: false,
                pulling: None,
                pull_again: false,
                pulled: Vec::new(),
                pushed: Vec::new(),
                context: Default::default(),
            },
        );
        if service.state == ServiceState::Running {
            self.send_open(key, &uri, version, text())?;
        }
        Ok(())
    }

    /// Documents registered with `key` whose `didOpen` has not been sent.
    pub fn documents_awaiting_open(&self, key: &ServiceKey) -> Vec<Uri> {
        self.services.get(key).map_or_else(Vec::new, |service| {
            service
                .documents
                .values()
                .filter(|d| !d.opened_on_server)
                .map(|d| d.uri.clone())
                .collect()
        })
    }

    /// Send `didOpen` for a registered document.
    pub fn send_open(
        &mut self,
        key: &ServiceKey,
        uri: &Uri,
        version: i32,
        text: String,
    ) -> Result<(), ServiceError> {
        let service = self.services.get_mut(key).ok_or(ServiceError::NotReady)?;
        let client = service.client.as_ref().ok_or(ServiceError::NotReady)?;
        let document = service
            .documents
            .get_mut(uri.as_str())
            .ok_or(ServiceError::NotReady)?;
        client.notify(
            "textDocument/didOpen",
            DidOpenTextDocumentParams {
                text_document: TextDocumentItem {
                    uri: uri.clone(),
                    language_id: document.language_id.clone(),
                    version,
                    text,
                },
            },
        )?;
        document.version = version;
        document.opened_on_server = true;
        document.context = Default::default();
        // A pull that the previous process never answered is not pending in
        // this one; waiting for it would keep the old diagnostics.
        document.pulling = None;
        document.pull_again = false;
        // The first file of a further project (contract 3.49).
        if super::uri_to_path(uri).is_some_and(|path| service.readiness.opened(&path)) {
            self.outbox.push(ManagerEvent::Readiness {
                key: key.clone(),
                readiness: service.readiness.readiness(),
            });
        }
        service.ask_context(uri.as_str());
        service.pull(uri.as_str());
        self.dispatch_queued();
        Ok(())
    }

    /// Send, keep or end each queued request: sent once its server runs
    /// and the document is open on it (or not tracked), kept while the
    /// server starts, and completed with an error once that generation is
    /// gone or the server does not support the request.
    fn dispatch_queued(&mut self) {
        if self.queued.is_empty() {
            return;
        }
        let queued = std::mem::take(&mut self.queued);
        for q in queued {
            let Some(service) = self
                .services
                .get_mut(&q.key)
                .filter(|s| s.generation == q.generation && s.client.is_some())
            else {
                self.outbox.push(ManagerEvent::Semantic {
                    tag: q.tag,
                    op: q.op,
                    generation: q.generation,
                    result: Err("the language server stopped before answering".into()),
                });
                continue;
            };
            match service.state {
                ServiceState::Starting => self.queued.push(q),
                ServiceState::Running => {
                    // Kept while the extension it is for is loading.
                    if q.op == SemanticOp::QueryFacts {
                        match service.extension_ready() {
                            Ok(true) => {}
                            Ok(false) => {
                                self.queued.push(q);
                                continue;
                            }
                            Err(why) => {
                                self.outbox.push(ManagerEvent::Semantic {
                                    tag: q.tag,
                                    op: q.op,
                                    generation: q.generation,
                                    result: Err(why),
                                });
                                continue;
                            }
                        }
                    }
                    let open = service
                        .documents
                        .get(&q.uri)
                        .is_none_or(|d| d.opened_on_server);
                    if !open {
                        self.queued.push(q);
                        continue;
                    }
                    let searches = service.client.as_ref().map_or(0, LspClient::searches);
                    if q.op.is_search() && searches >= MAX_SEARCHES {
                        self.queued.push(q);
                        continue;
                    }
                    let mut params = q.params;
                    if !service.with_context(q.op, &q.uri, &mut params) {
                        self.queued.push(QueuedRequest { params, ..q });
                        continue;
                    }
                    let supported = service
                        .capabilities
                        .as_ref()
                        .is_some_and(|caps| q.op.supported_by(caps));
                    let sent = if supported {
                        let client = service.client.as_mut().expect("checked above");
                        client
                            .request(
                                q.op.method(),
                                params,
                                PendingKind::Semantic {
                                    tag: q.tag,
                                    op: q.op,
                                },
                            )
                            .map_err(|e| e.to_string())
                    } else {
                        Err(ServiceError::Unsupported(q.op.label()).to_string())
                    };
                    if let Err(message) = sent {
                        self.outbox.push(ManagerEvent::Semantic {
                            tag: q.tag,
                            op: q.op,
                            generation: q.generation,
                            result: Err(message),
                        });
                    }
                }
                _ => self.outbox.push(ManagerEvent::Semantic {
                    tag: q.tag,
                    op: q.op,
                    generation: q.generation,
                    result: Err("the language server stopped before answering".into()),
                }),
            }
        }
    }

    /// Forward edits. Uses incremental sync when the server supports it;
    /// otherwise `full_text` is called once to produce the whole document.
    pub fn change_document(
        &mut self,
        key: &ServiceKey,
        uri: &Uri,
        version: i32,
        changes: &[AppliedChange],
        full_text: impl FnOnce() -> String,
    ) -> Result<(), ServiceError> {
        let Some(service) = self.services.get_mut(key) else {
            return Ok(());
        };
        let sync = service.sync_kind();
        let Some(document) = service.documents.get_mut(uri.as_str()) else {
            return Ok(());
        };
        document.version = version;
        service.save_check.text_changed();
        if !document.opened_on_server || sync == TextDocumentSyncKind::NONE {
            // The pending didOpen will carry the latest text.
            return Ok(());
        }
        let Some(client) = &service.client else {
            return Ok(());
        };
        let content_changes = if sync == TextDocumentSyncKind::INCREMENTAL {
            changes
                .iter()
                .map(|change| TextDocumentContentChangeEvent {
                    range: Some(Range::new(
                        lsp_position(change.start_utf16),
                        lsp_position(change.old_end_utf16),
                    )),
                    range_length: None,
                    text: change.inserted_text.clone(),
                })
                .collect()
        } else {
            vec![TextDocumentContentChangeEvent {
                range: None,
                range_length: None,
                text: full_text(),
            }]
        };
        client.notify(
            "textDocument/didChange",
            DidChangeTextDocumentParams {
                text_document: VersionedTextDocumentIdentifier {
                    uri: uri.clone(),
                    version,
                },
                content_changes,
            },
        )?;
        service.pull(uri.as_str());
        Ok(())
    }

    pub fn save_document(&mut self, key: &ServiceKey, uri: &Uri) {
        if let Some(service) = self.services.get_mut(key)
            && let (Some(client), Some(doc)) =
                (&service.client, service.documents.get(uri.as_str()))
            && doc.opened_on_server
            && client
                .notify(
                    "textDocument/didSave",
                    DidSaveTextDocumentParams {
                        text_document: TextDocumentIdentifier { uri: uri.clone() },
                        text: None,
                    },
                )
                .is_ok()
        {
            service.save_check.saved();
        }
    }

    /// Whether the check the server at `key` runs after a save covers its
    /// documents as they are, and what it is called (contract 3.31).
    /// `None` for a server without one, or not running.
    pub fn save_check(&self, key: &ServiceKey) -> Option<(super::CheckState, &str)> {
        let service = self.services.get(key)?;
        (service.state == ServiceState::Running)
            .then(|| service.save_check.state())
            .flatten()
    }

    /// Whether diagnostics asked for from the server are still to come for
    /// document `uri` of `key`.
    pub fn awaits_diagnostics(&self, key: &ServiceKey, uri: &Uri) -> bool {
        self.services
            .get(key)
            .and_then(|s| s.documents.get(uri.as_str()))
            .is_some_and(|d| d.pulling.is_some_and(|at| at.elapsed() < PULL_STALE))
    }

    /// The server's name and version as `initialize` reported them.
    pub fn server_info(&self, key: &ServiceKey) -> Option<(&str, Option<&str>)> {
        self.services
            .get(key)
            .and_then(|s| s.server_info.as_ref())
            .map(|(name, version)| (name.as_str(), version.as_deref()))
    }

    /// The code action kinds the server advertised (`None`: it did not
    /// say, so any kind may come).
    pub fn code_action_kinds(&self, key: &ServiceKey) -> Option<Vec<String>> {
        match self
            .services
            .get(key)?
            .capabilities
            .as_ref()?
            .code_action_provider
            .as_ref()?
        {
            lsp_types::CodeActionProviderCapability::Options(o) => o
                .code_action_kinds
                .as_ref()
                .map(|k| k.iter().map(|k| k.as_str().to_owned()).collect()),
            lsp_types::CodeActionProviderCapability::Simple(_) => None,
        }
    }

    /// The filters of the server's `willRename` file operation: the files
    /// and folders whose moves it updates references for. Empty when it
    /// does not offer it.
    pub fn will_rename_filters(&self, key: &ServiceKey) -> Vec<lsp_types::FileOperationFilter> {
        self.services
            .get(key)
            .and_then(|s| s.capabilities.as_ref())
            .and_then(|c| c.workspace.as_ref())
            .and_then(|w| w.file_operations.as_ref())
            .and_then(|f| f.will_rename.as_ref())
            .map(|r| r.filters.clone())
            .unwrap_or_default()
    }

    /// Tell the server files moved (`workspace/didRenameFiles`), when it
    /// asked to be told.
    pub fn did_rename_files(&mut self, key: &ServiceKey, files: &[(Uri, Uri)]) {
        let Some(service) = self.services.get(key) else {
            return;
        };
        let wanted = service
            .capabilities
            .as_ref()
            .and_then(|c| c.workspace.as_ref())
            .and_then(|w| w.file_operations.as_ref())
            .is_some_and(|f| f.did_rename.is_some());
        if let (true, Some(client)) = (wanted, &service.client) {
            let _ = client.notify(
                "workspace/didRenameFiles",
                lsp_types::RenameFilesParams {
                    files: files
                        .iter()
                        .map(|(old, new)| lsp_types::FileRename {
                            old_uri: old.to_string(),
                            new_uri: new.to_string(),
                        })
                        .collect(),
                },
            );
        }
    }

    /// Unregister a document. The service keeps running for the idle grace
    /// period after its last document closes.
    pub fn close_document(&mut self, key: &ServiceKey, uri: &Uri) {
        let Some(service) = self.services.get_mut(key) else {
            return;
        };
        if let Some(document) = service.documents.remove(uri.as_str())
            && document.opened_on_server
            && let Some(client) = &service.client
        {
            let _ = client.notify(
                "textDocument/didClose",
                DidCloseTextDocumentParams {
                    text_document: TextDocumentIdentifier { uri: uri.clone() },
                },
            );
        }
        if service.documents.is_empty() {
            service.idle_since = Some(Instant::now());
        }
    }

    /// The generation of the running process for `key`. Results carry the
    /// generation that produced them; a restart changes it.
    pub fn generation(&self, key: &ServiceKey) -> Option<u64> {
        self.services.get(key).map(|s| s.generation)
    }

    /// Cancel an outstanding semantic request (`$/cancelRequest`); a late
    /// answer is dropped. The request completes with "cancelled" in the
    /// next poll. Does nothing if it already completed.
    pub fn cancel(&mut self, key: &ServiceKey, tag: u64) {
        if let Some(at) = self
            .queued
            .iter()
            .position(|q| q.tag == tag && &q.key == key)
        {
            let q = self.queued.remove(at);
            self.outbox.push(ManagerEvent::Semantic {
                tag,
                op: q.op,
                generation: q.generation,
                result: Err("cancelled".into()),
            });
            return;
        }
        let Some(service) = self.services.get(key) else {
            return;
        };
        let Some(client) = &service.client else {
            return;
        };
        for op in client.cancel_semantic(tag) {
            // Completed here, exactly once; reported by the next poll.
            self.outbox.push(ManagerEvent::Semantic {
                tag,
                op,
                generation: service.generation,
                result: Err("cancelled".into()),
            });
        }
    }

    /// Whether the running server for `key` supports `op` (advertised in
    /// its capabilities). `false` while it is starting.
    pub fn supports(&self, key: &ServiceKey, op: SemanticOp) -> bool {
        self.services
            .get(key)
            .and_then(|s| s.capabilities.as_ref())
            .is_some_and(|caps| op.supported_by(caps))
    }

    /// [`Self::supports`] for an optional service (`None`: never).
    pub fn supports_opt(&self, key: Option<&ServiceKey>, op: SemanticOp) -> bool {
        key.is_some_and(|k| self.supports(k, op))
    }

    /// The running server's semantic token legend (type and modifier names).
    pub fn token_legend(&self, key: &ServiceKey) -> Option<(Vec<String>, Vec<String>)> {
        self.services
            .get(key)
            .and_then(|s| s.capabilities.as_ref())
            .and_then(super::semantic::token_legend)
    }

    /// Characters that start completion or signature help on this server.
    pub fn trigger_characters(&self, key: &ServiceKey) -> TriggerCharacters {
        self.services
            .get(key)
            .and_then(|s| s.capabilities.as_ref())
            .map(TriggerCharacters::from_capabilities)
            .unwrap_or_default()
    }

    /// Send a semantic request about `uri`; the answer arrives as
    /// [`ManagerEvent::Semantic`] with the same `tag`. Refused without
    /// sending anything if the server did not advertise it. Returns the
    /// generation of the service that will answer.
    pub fn request(
        &mut self,
        key: &ServiceKey,
        uri: &Uri,
        request: &SemanticRequest,
        tag: u64,
    ) -> Result<u64, ServiceError> {
        let service = self.services.get_mut(key).ok_or(ServiceError::NotReady)?;
        let op = request.op();
        if service.state == ServiceState::Starting && service.client.is_some() {
            // Held until the server is ready: the next use after an idle
            // unload or a restart needs no action from the person.
            if self.queued.len() >= MAX_QUEUED_REQUESTS {
                return Err(ServiceError::NotReady);
            }
            self.queued.push(QueuedRequest {
                key: key.clone(),
                generation: service.generation,
                uri: uri.as_str().to_owned(),
                op,
                params: request.params(uri),
                tag,
            });
            return Ok(service.generation);
        }
        if service.state != ServiceState::Running {
            return Err(ServiceError::NotReady);
        }
        if !service
            .capabilities
            .as_ref()
            .is_some_and(|caps| op.supported_by(caps))
        {
            return Err(ServiceError::Unsupported(op.label()));
        }
        if op == SemanticOp::QueryFacts
            && !service
                .extension_ready()
                .map_err(ServiceError::Unavailable)?
        {
            // Held until the extension is loaded and its versions checked.
            if self.queued.len() >= MAX_QUEUED_REQUESTS {
                return Err(ServiceError::NotReady);
            }
            self.queued.push(QueuedRequest {
                key: key.clone(),
                generation: service.generation,
                uri: uri.as_str().to_owned(),
                op,
                params: request.params(uri),
                tag,
            });
            return Ok(service.generation);
        }
        let mut params = request.params(uri);
        if !service.with_context(op, uri.as_str(), &mut params) {
            // Held until the server says which builds the file is in.
            if self.queued.len() >= MAX_QUEUED_REQUESTS {
                return Err(ServiceError::NotReady);
            }
            self.queued.push(QueuedRequest {
                key: key.clone(),
                generation: service.generation,
                uri: uri.as_str().to_owned(),
                op,
                params,
                tag,
            });
            return Ok(service.generation);
        }
        let client = service.client.as_mut().ok_or(ServiceError::NotReady)?;
        if op.is_search() && client.searches() >= MAX_SEARCHES {
            if self.queued.len() >= MAX_QUEUED_REQUESTS {
                return Err(ServiceError::NotReady);
            }
            self.queued.push(QueuedRequest {
                key: key.clone(),
                generation: service.generation,
                uri: uri.as_str().to_owned(),
                op,
                params,
                tag,
            });
            return Ok(service.generation);
        }
        client.request(op.method(), params, PendingKind::Semantic { tag, op })?;
        Ok(service.generation)
    }

    /// Keep the server at `key` running (starting it if needed) without a
    /// document open in it, until [`LanguageServiceManager::release`].
    pub fn hold(&mut self, key: &ServiceKey, config: &ServerConfig) -> Result<(), ServiceError> {
        if let Some(service) = self.services.get(key)
            && let ServiceState::Failed { message } = &service.state
        {
            return Err(ServiceError::Unavailable(message.clone()));
        }
        if !self.services.contains_key(key) {
            self.make_room()?;
            let service = self.start(key, config)?;
            self.services.insert(key.clone(), service);
        }
        let service = self.services.get_mut(key).expect("inserted above");
        service.holds += 1;
        service.idle_since = None;
        Ok(())
    }

    /// Undo one [`LanguageServiceManager::hold`].
    pub fn release(&mut self, key: &ServiceKey) {
        if let Some(service) = self.services.get_mut(key) {
            service.holds = service.holds.saturating_sub(1);
            if service.holds == 0 && service.documents.is_empty() {
                service.idle_since = Some(Instant::now());
            }
        }
    }

    /// The state of the server at `key`, if it is known.
    /// Whether the server at `key` still starts after its ordinary time.
    pub fn is_starting_slowly(&self, key: &ServiceKey) -> bool {
        self.services
            .get(key)
            .is_some_and(|s| s.state == ServiceState::Starting && s.start.is_late())
    }

    /// How the processor time of a server is read; where this gives
    /// nothing, its process tree is asked (Windows).
    pub fn set_cpu_probe(&mut self, probe: CpuProbe) {
        self.cpu_probe = Some(probe);
    }

    pub fn state(&self, key: &ServiceKey) -> Option<&ServiceState> {
        self.services.get(key).map(|s| &s.state)
    }

    /// Whether the answers of the server at `key` cover its project now
    /// (contract 3.29), with the epoch they belong to. `None` when no
    /// process of it runs or starts.
    pub fn semantic_readiness(
        &self,
        key: &ServiceKey,
    ) -> Option<super::readiness::SemanticReadiness> {
        let service = self.services.get(key)?;
        match service.state {
            ServiceState::Starting | ServiceState::Running => Some(service.readiness.readiness()),
            _ => None,
        }
    }

    /// The launch configuration of the server at `key`: the one its
    /// current process was started from while it is starting or running
    /// (a changed configuration restarts it, [`Self::reconfigure`]).
    pub fn launched_config(&self, key: &ServiceKey) -> Option<&ServerConfig> {
        self.services.get(key).map(|s| &s.config)
    }

    /// Run a command on a running server (`workspace/executeCommand`); the
    /// answer arrives as [`ManagerEvent::Command`] with the same `tag`.
    /// The host decides which commands it runs; servers register many
    /// dynamically, so the advertised list is not checked. Returns the
    /// generation of the service that will answer.
    pub fn execute_command(
        &mut self,
        key: &ServiceKey,
        command: &str,
        arguments: Vec<Value>,
        tag: u64,
    ) -> Result<u64, ServiceError> {
        let service = self.services.get_mut(key).ok_or(ServiceError::NotReady)?;
        if service.state != ServiceState::Running {
            return Err(ServiceError::NotReady);
        }
        let client = service.client.as_mut().ok_or(ServiceError::NotReady)?;
        client.request(
            "workspace/executeCommand",
            serde_json::json!({ "command": command, "arguments": arguments }),
            PendingKind::Command { tag },
        )?;
        Ok(service.generation)
    }

    /// Stop a service now, regardless of open documents (for example when
    /// workspace trust is revoked). Documents stay registered as closed.
    pub fn stop(&mut self, key: &ServiceKey) {
        if let Some(service) = self.services.get_mut(key) {
            service.documents.clear();
            service.idle_since = Some(Instant::now());
        }
        self.begin_stop(key, Instant::now());
    }

    /// Begin stopping every service (workspace switch). Does not wait:
    /// stragglers are killed by [`poll`](Self::poll) after the shutdown
    /// timeout.
    pub fn stop_all(&mut self) {
        let keys: Vec<_> = self.services.keys().cloned().collect();
        for key in keys {
            self.stop(&key);
        }
    }

    /// Use `config` for the service at `key` from now on. A running service
    /// whose configuration changed (for example the interpreter its
    /// settings name) is restarted; other services are untouched.
    pub fn reconfigure(
        &mut self,
        key: &ServiceKey,
        config: &ServerConfig,
    ) -> Result<(), ServiceError> {
        let Some(service) = self.services.get_mut(key) else {
            return Ok(());
        };
        if &service.config == config {
            return Ok(());
        }
        let same_launch = service.config.launch_only() == config.launch_only();
        service.config = config.clone();
        if same_launch && service.state == ServiceState::Running {
            // Another build of the same files: the server has it loaded.
            service.contexts_changed();
            return Ok(());
        }
        self.restart(key)
    }

    /// The documents open on the server at `key` that are answered for the
    /// wanted build ([`super::DocumentContexts`]), and those that are not in
    /// it. Documents the server has not placed yet are in neither count.
    pub fn context_counts(&self, key: &ServiceKey) -> (usize, usize) {
        let states = self
            .services
            .get(key)
            .into_iter()
            .flat_map(|s| s.documents.values().map(|d| &d.context));
        states.fold((0, 0), |(found, missing), s| match s.placed() {
            Some(true) => (found + 1, missing),
            Some(false) => (found, missing + 1),
            None => (found, missing),
        })
    }

    /// Restart a failed or crashed service on explicit user request.
    pub fn restart(&mut self, key: &ServiceKey) -> Result<(), ServiceError> {
        let Some(service) = self.services.get_mut(key) else {
            return Ok(());
        };
        retire(
            service,
            "the language server was restarted",
            &mut self.outbox,
        );
        service.state = ServiceState::Stopped;
        service.supervision.reset();
        for document in service.documents.values_mut() {
            document.opened_on_server = false;
        }
        if !service.documents.is_empty() {
            let config = service.config.clone();
            let documents = std::mem::take(&mut service.documents);
            let mut fresh = self.start(key, &config)?;
            fresh.documents = documents;
            self.services.insert(key.clone(), fresh);
        }
        Ok(())
    }

    /// The services of `target` cannot be reached: their connections end,
    /// each is marked unavailable and none restarts until
    /// [`Self::target_reconnected`] (no restart loop while away).
    pub fn target_disconnected(&mut self, target: &ExecutionTarget) {
        let mut events = std::mem::take(&mut self.outbox);
        for (key, service) in self
            .services
            .iter_mut()
            .filter(|(k, _)| &k.target == target)
        {
            service.supervision.suspend();
            if matches!(
                service.state,
                ServiceState::Stopped | ServiceState::Failed { .. }
            ) && service.client.is_none()
            {
                continue;
            }
            retire(
                service,
                "the target of the language server disconnected",
                &mut events,
            );
            for document in service.documents.values_mut() {
                document.opened_on_server = false;
            }
            let state = ServiceState::Failed {
                message: "its target disconnected; it starts again when the target is back".into(),
            };
            service.state = state.clone();
            events.push(ManagerEvent::StateChanged {
                key: key.clone(),
                state,
            });
        }
        self.outbox = events;
    }

    /// `target` is back: services suspended by its disconnection start
    /// again (with a fresh budget) if documents still need them.
    pub fn target_reconnected(&mut self, target: &ExecutionTarget) -> Result<(), ServiceError> {
        let keys: Vec<ServiceKey> = self
            .services
            .iter_mut()
            .filter(|(k, _)| &k.target == target)
            .filter_map(|(k, s)| s.supervision.resume().then(|| k.clone()))
            .collect();
        for key in keys {
            self.restart(&key)?;
            if let Some(service) = self.services.get(&key) {
                self.outbox.push(ManagerEvent::StateChanged {
                    key: key.clone(),
                    state: service.state.clone(),
                });
            }
        }
        Ok(())
    }

    /// Drain transport events and apply lifecycle timers. Call from the UI
    /// loop whenever the waker fires, and periodically for idle eviction.
    pub fn poll(&mut self, now: Instant) -> Vec<ManagerEvent> {
        let mut events = std::mem::take(&mut self.outbox);
        let started = Instant::now();
        let mut keys: Vec<ServiceKey> = self.services.keys().cloned().collect();
        keys.sort();
        // New stderr lines (bounded by the client's stderr tail), before a
        // terminal state retires the connection.
        for key in &keys {
            if let Some(service) = self.services.get_mut(key)
                && let Some(client) = &service.client
            {
                let (lines, seen) = client.stderr_since(service.stderr_seen);
                service.stderr_seen = seen;
                events.extend(lines.into_iter().map(|message| ManagerEvent::Log {
                    key: key.clone(),
                    level: LogLevel::Stderr,
                    message,
                }));
            }
        }
        // Terminal states first, outside the queues: a full queue cannot
        // hide a dead connection.
        for key in &keys {
            let terminal = self.services.get(key).and_then(|s| s.inbox.take_terminal());
            if let Some(terminal) = terminal {
                self.handle_terminal(key, terminal, &mut events);
            }
        }
        if !keys.is_empty() {
            let rotation = self.poll_cursor % keys.len();
            keys.rotate_left(rotation);
        }
        self.poll_cursor = self.poll_cursor.wrapping_add(1);
        let mut handled = 0;
        // Cooperative budget: checked between events, so one expensive
        // event may overrun it; payloads are decoded on reader threads.
        'fair: loop {
            let mut progressed = false;
            for key in &keys {
                if handled >= self.policy.max_events_per_poll
                    || started.elapsed() >= self.policy.poll_budget
                {
                    break 'fair;
                }
                let next = self
                    .services
                    .get(key)
                    .and_then(|s| s.inbox.pop().map(|e| (s.generation, e)));
                if let Some((generation, (event, reservation))) = next {
                    handled += 1;
                    progressed = true;
                    if let Some(service) = self.services.get_mut(key) {
                        service.heard += 1;
                    }
                    self.handle_transport(key, generation, event, &mut events);
                    // The event's memory is released once it is applied.
                    drop(reservation);
                }
            }
            if !progressed {
                break;
            }
        }
        self.backlog = self.services.values().any(|s| !s.inbox.is_empty());
        // Timers and control (timeouts, stop deadlines, restarts) run even
        // when a service is flooding.
        self.tick(now, &mut events);
        // Queued requests whose server became ready, or went away, this poll.
        self.dispatch_queued();
        events.append(&mut self.outbox);
        events
    }

    /// Whether events are still queued after the last poll's budget.
    pub fn has_backlog(&self) -> bool {
        self.backlog
    }

    /// The earliest instant at which [`poll`](Self::poll) has timer work to do.
    /// Includes request deadlines, so requests expire without any other
    /// poll or user input.
    pub fn next_deadline(&self) -> Option<Instant> {
        if self.backlog || !self.outbox.is_empty() {
            return Some(Instant::now());
        }
        let lifecycle = self.services.values().filter_map(|s| match &s.state {
            ServiceState::Running if s.documents.is_empty() => {
                s.idle_since.map(|t| t + self.policy.idle_grace)
            }
            ServiceState::Stopping => s.stop_deadline,
            ServiceState::Crashed { .. } => s.supervision.restart_at(),
            ServiceState::Starting => Some(s.start_deadline(&self.policy)),
            _ => None,
        });
        let requests = self.services.values().filter_map(|s| {
            s.client
                .as_ref()
                .and_then(|c| c.next_expiry(|kind| self.policy.timeout_for(kind)))
        });
        lifecycle.chain(requests).min()
    }

    /// Stop every service, waiting at most `timeout` for orderly exits before
    /// killing the processes.
    pub fn shutdown_all(&mut self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mut waiting = 0;
        for service in self.services.values_mut() {
            if let Some(client) = &mut service.client {
                if service.state == ServiceState::Running {
                    if client
                        .request("shutdown", Value::Null, PendingKind::Shutdown)
                        .is_ok()
                    {
                        waiting += 1;
                    }
                } else {
                    client.kill();
                }
                service.state = ServiceState::Stopping;
            }
        }
        while waiting > 0 && Instant::now() < deadline {
            let mut progressed = false;
            for service in self.services.values() {
                while let Some((event, _reservation)) = service.inbox.pop() {
                    progressed = true;
                    if let TransportEvent::Response {
                        kind: PendingKind::Shutdown,
                        ..
                    } = event
                    {
                        if let Some(client) = &service.client {
                            let _ = client.notify("exit", Value::Null);
                        }
                        waiting -= 1;
                    }
                }
            }
            if !progressed {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        // Give servers that received `exit` a moment to terminate cleanly,
        // then kill whatever is left of every tree and wait (bounded) for
        // the supervisor to reap it.
        let grace_end = Instant::now() + Duration::from_millis(200).min(timeout);
        for q in std::mem::take(&mut self.queued) {
            self.outbox.push(ManagerEvent::Semantic {
                tag: q.tag,
                op: q.op,
                generation: q.generation,
                result: Err("shutting down".into()),
            });
        }
        let outbox = &mut self.outbox;
        let clients: Vec<LspClient> = self
            .services
            .values_mut()
            .filter_map(|s| {
                s.state = ServiceState::Stopped;
                s.inbox.cancel();
                let client = s.client.take()?;
                // Every outstanding request completes exactly once.
                for kind in client.take_all_pending() {
                    outbox.extend(unanswered(&s.key, kind, s.generation, "shutting down"));
                }
                Some(client)
            })
            .collect();
        for client in &clients {
            client.wait_timeout(grace_end.saturating_duration_since(Instant::now()));
            client.kill();
        }
        let reap_deadline = deadline.max(Instant::now() + Duration::from_millis(500));
        for client in &clients {
            if !client.wait_timeout(reap_deadline.saturating_duration_since(Instant::now())) {
                log::warn!("language server {:?} was not reaped in time", client.pid());
            }
        }
        self.services.clear();
    }

    // ---- internals --------------------------------------------------------

    fn start(&mut self, key: &ServiceKey, config: &ServerConfig) -> Result<Service, ServiceError> {
        self.next_generation += 1;
        let generation = self.next_generation;
        let inbox = Inbox::new(
            self.policy.transport.max_queued_events,
            self.policy.transport.max_inbound_bytes,
            Arc::clone(&self.inbound),
            Arc::clone(&self.waker),
        );
        // A program a manifest declared starts only while it is the one
        // the user approved; this covers automatic restarts too (PF-014).
        let changed = config
            .approved
            .as_deref()
            .filter(|approved| !ide_process::identity::still_approved(&config.command, approved))
            .map(|_| {
                format!(
                    "`{}` changed since it was approved; approve the extension again to start it",
                    config.command.display()
                )
            });
        let spawned = match changed {
            Some(message) => Err(message),
            None => LspClient::spawn(
                config,
                &key.root,
                &key.target,
                &self.supervisor,
                generation,
                self.policy.transport,
                Arc::clone(&inbox),
            )
            .map_err(|e| e.to_string()),
        };
        let mut client = match spawned {
            Ok(client) => client,
            Err(message) => {
                // Remember the failure so we do not retry on every open.
                self.services.insert(
                    key.clone(),
                    Service {
                        key: key.clone(),
                        config: config.clone(),
                        state: ServiceState::Failed {
                            message: message.clone(),
                        },
                        client: None,
                        generation,
                        documents: HashMap::new(),
                        idle_since: None,
                        holds: 0,
                        supervision: Supervision::new(),
                        stderr_seen: 0,
                        start: self.policy.start_watch(),
                        heard: 0,
                        loading_since: None,
                        extension: Default::default(),
                        readiness: super::readiness::Tracker::new(&config.readiness, &config.id),
                        save_check: super::save_check::Tracker::new(&config.save_check),
                        stop_deadline: None,
                        ready_since: None,
                        capabilities: None,
                        server_info: None,
                        pulls: HashMap::new(),
                        next_pull: 0,
                        inbox,
                    },
                );
                return Err(ServiceError::Unavailable(message));
            }
        };
        self.spawn_count += 1;
        log::info!(
            "starting language server `{}` for {}",
            config.id,
            key.root.display()
        );
        #[cfg(test)]
        if self.wait_for_the_end_first {
            while !inbox.has_terminal() {
                std::thread::yield_now();
            }
        }
        let greeted = client.request(
            "initialize",
            with_extensions(
                initialize_params(
                    &key.root,
                    config.initialization_options.clone(),
                    &config.client_commands,
                    super::readiness::Tracker::capability(&config.readiness),
                ),
                PULL_DIAGNOSTICS_SERVERS.contains(&config.id.as_str()),
            ),
            PendingKind::Initialize,
        );
        match greeted {
            // A program that cannot be started may have been given up
            // before the message was sent. Its inbox says why: keep the
            // service, so that the next poll reports it, once.
            Ok(_) | Err(ClientError::Disconnected) => {}
            Err(e) => return Err(e.into()),
        }
        Ok(Service {
            key: key.clone(),
            config: config.clone(),
            state: ServiceState::Starting,
            client: Some(client),
            generation,
            documents: HashMap::new(),
            idle_since: None,
            holds: 0,
            supervision: {
                let mut supervision = Supervision::new();
                supervision.started(Instant::now());
                supervision
            },
            stderr_seen: 0,
            start: self.policy.start_watch(),
            heard: 0,
            loading_since: None,
            extension: Default::default(),
            readiness: super::readiness::Tracker::new(&config.readiness, &config.id),
            save_check: super::save_check::Tracker::new(&config.save_check),
            stop_deadline: None,
            ready_since: None,
            capabilities: None,
            server_info: None,
            pulls: HashMap::new(),
            next_pull: 0,
            inbox,
        })
    }

    /// Enforce `max_running` by stopping the longest-idle eligible service
    /// (no documents, no outstanding requests). If none is eligible, the
    /// new service is refused rather than exceeding the limit.
    fn make_room(&mut self) -> Result<(), ServiceError> {
        let running = self
            .services
            .values()
            .filter(|s| matches!(s.state, ServiceState::Starting | ServiceState::Running))
            .count();
        if running < self.policy.max_running {
            return Ok(());
        }
        let victim = self
            .services
            .iter()
            .filter(|(_, s)| s.state == ServiceState::Running && is_idle(s))
            .min_by_key(|(_, s)| s.idle_since)
            .map(|(k, _)| k.clone());
        match victim {
            Some(key) => {
                self.begin_stop(&key, Instant::now());
                Ok(())
            }
            None => {
                log::warn!(
                    "language service limit ({}) reached and every service is in use",
                    self.policy.max_running
                );
                Err(ServiceError::LimitReached(self.policy.max_running))
            }
        }
    }

    fn begin_stop(&mut self, key: &ServiceKey, now: Instant) {
        let deadline = now + self.policy.shutdown_timeout;
        let Some(service) = self.services.get_mut(key) else {
            return;
        };
        if let Some(client) = &mut service.client
            && client
                .request("shutdown", Value::Null, PendingKind::Shutdown)
                .is_ok()
        {
            service.state = ServiceState::Stopping;
            service.stop_deadline = Some(deadline);
        } else {
            retire(service, "the language server was stopped", &mut self.outbox);
            service.state = ServiceState::Stopped;
        }
    }

    fn handle_transport(
        &mut self,
        key: &ServiceKey,
        generation: u64,
        event: TransportEvent,
        events: &mut Vec<ManagerEvent>,
    ) {
        let Some(service) = self.services.get_mut(key) else {
            return;
        };
        if service.generation != generation {
            return; // stale event from a previous process
        }
        match event {
            TransportEvent::Response { kind, result, .. } => {
                match kind {
                    PendingKind::Initialize => match result.map_err(|e| e.message).and_then(|v| {
                        let type_hierarchy = !matches!(
                            v["capabilities"].get("typeHierarchyProvider"),
                            None | Some(Value::Null) | Some(Value::Bool(false))
                        );
                        let mut init = serde_json::from_value::<InitializeResult>(v)
                            .map_err(|e| e.to_string())?;
                        if type_hierarchy {
                            record_type_hierarchy(&mut init.capabilities);
                        }
                        record_extensions(&mut init);
                        Ok(init)
                    }) {
                        // Stopped while starting: the stop stands. The
                        // shutdown already sent ends the connection, which
                        // then reads as stopped, never as a crash.
                        _ if service.state == ServiceState::Stopping => {}
                        Ok(init)
                            if init.capabilities.position_encoding.as_ref().is_some_and(
                                |encoding| *encoding != PositionEncodingKind::UTF16,
                            ) =>
                        {
                            // Only UTF-16 is offered; positions in any other
                            // encoding would be misapplied, so refuse the server.
                            retire(service, "the language server was refused", events);
                            let state = ServiceState::Failed {
                                message: format!(
                                    "the server chose position encoding `{}`, but only UTF-16 was offered",
                                    init.capabilities
                                        .position_encoding
                                        .as_ref()
                                        .map_or("", |e| e.as_str())
                                ),
                            };
                            service.state = state.clone();
                            events.push(ManagerEvent::StateChanged {
                                key: key.clone(),
                                state,
                            });
                        }
                        Ok(init) => {
                            let mut capabilities = init.capabilities;
                            if service.extension_config().is_some_and(|e| e.path.is_some()) {
                                mark_experimental(
                                    &mut capabilities,
                                    super::extension::QUERY_FACTS_KEY,
                                );
                            }
                            service.capabilities = Some(capabilities);
                            service.server_info = init.server_info.map(|i| (i.name, i.version));
                            if let Some(client) = &service.client {
                                let _ = client.notify("initialized", serde_json::json!({}));
                                for (method, params) in
                                    service.config.startup.iter().flat_map(|s| &s.notify)
                                {
                                    let _ = client.notify(method, params);
                                }
                            }
                            if service.config.startup.iter().any(|s| s.ready.is_some()) {
                                service.loading_since = Some(Instant::now());
                            } else {
                                service.became_ready(events);
                            }
                        }
                        Err(message) => {
                            retire(service, "the language server failed to initialise", events);
                            let state = ServiceState::Failed {
                                message: with_gap(
                                    format!("initialisation failed: {message}"),
                                    &service.config,
                                ),
                            };
                            service.state = state.clone();
                            events.push(ManagerEvent::StateChanged {
                                key: key.clone(),
                                state,
                            });
                        }
                    },
                    PendingKind::Shutdown => {
                        if let Some(client) = &service.client {
                            let _ = client.notify("exit", Value::Null);
                        }
                    }
                    // Decoded by the reader into `TransportEvent::Semantic`.
                    PendingKind::Semantic { .. } => {}
                    PendingKind::Command { tag } => events.push(ManagerEvent::Command {
                        key: key.clone(),
                        tag,
                        generation,
                        result: result.map_err(|e| e.message),
                    }),
                    PendingKind::PullDiagnostics { tag } => {
                        service.pulled(tag, result.map_err(|e| e.message), events);
                    }
                    PendingKind::Extension(step) => {
                        service.extension_answered(step, result.map_err(|e| e.message));
                        self.dispatch_queued();
                    }
                    PendingKind::Contexts { tag } => {
                        if service.context_answered(tag, result.ok()) {
                            use super::client::RefreshKind::*;
                            // What is on screen came from another build.
                            for kind in [SemanticTokens, InlayHints, CodeLenses] {
                                events.push(ManagerEvent::Refresh {
                                    key: key.clone(),
                                    kind,
                                });
                            }
                        }
                        self.dispatch_queued();
                    }
                }
            }
            TransportEvent::Semantic { tag, op, result } => {
                if op == SemanticOp::QueryFacts
                    && let Err(why) = &result
                    && why.starts_with(super::extension::UNLOADED)
                {
                    service.extension = super::extension::State::Failed(why.clone());
                }
                events.push(ManagerEvent::Semantic {
                    tag,
                    op,
                    generation,
                    result,
                });
            }
            TransportEvent::Diagnostics(params) => {
                let uri = super::uri::normalize_uri(params.uri);
                // A pulling server's pushed diagnostics join its pulled ones.
                if service.pulls_diagnostics()
                    && let Some(document) = service.documents.get_mut(uri.as_str())
                {
                    document.pushed = params.diagnostics;
                    if let Some(event) = service.merged(uri.as_str(), params.version) {
                        events.push(event);
                    }
                } else {
                    events.push(ManagerEvent::Diagnostics {
                        key: key.clone(),
                        uri,
                        version: params.version,
                        diagnostics: params.diagnostics,
                    });
                }
            }
            TransportEvent::ApplyEdit(params) => {
                events.push(ManagerEvent::ApplyEdit {
                    key: key.clone(),
                    generation: service.generation,
                    label: params.label,
                    edit: params.edit,
                });
            }
            TransportEvent::Refresh(kind) => {
                if kind == super::client::RefreshKind::Diagnostics {
                    let uris: Vec<String> = service.documents.keys().cloned().collect();
                    for uri in uris {
                        // The projects may have been loaded again.
                        service.ask_context(&uri);
                        service.pull(&uri);
                    }
                }
                events.push(ManagerEvent::Refresh {
                    key: key.clone(),
                    kind,
                });
            }
            TransportEvent::Notification(notification) => {
                if service
                    .save_check
                    .notification(&notification.method, &notification.params)
                {
                    return;
                }
                let signal = service
                    .readiness
                    .notification(&notification.method, &notification.params);
                if signal == Some(true) {
                    events.push(ManagerEvent::Readiness {
                        key: key.clone(),
                        readiness: service.readiness.readiness(),
                    });
                }
                // A readiness signal is consumed, except a message, which
                // still reaches the person (contract 3.30).
                let message = matches!(
                    notification.method.as_str(),
                    "window/logMessage" | "window/showMessage"
                );
                if signal.is_some() && !message {
                } else if service.loading_since.is_some()
                    && service.state == ServiceState::Starting
                    && service
                        .config
                        .startup
                        .as_ref()
                        .and_then(|s| s.ready.as_ref())
                        .is_some_and(|ready| *ready == notification.method)
                {
                    service.became_ready(events);
                } else if notification.method == "window/showMessage"
                    && let Some(message) =
                        notification.params.get("message").and_then(Value::as_str)
                {
                    events.push(ManagerEvent::Message {
                        key: key.clone(),
                        message: message.to_owned(),
                    });
                } else if notification.method == INACTIVE_REGIONS {
                    if let Some(event) = inactive_regions(key, &notification.params) {
                        events.push(event);
                    }
                } else if notification.method == "window/logMessage"
                    && let Some(message) =
                        notification.params.get("message").and_then(Value::as_str)
                {
                    let kind = notification.params.get("type").and_then(Value::as_u64);
                    events.push(ManagerEvent::Log {
                        key: key.clone(),
                        level: LogLevel::from_lsp(kind),
                        message: message.to_owned(),
                    });
                }
            }
        }
    }

    /// How a connection ended, reported out of band so it is seen even
    /// when the event queue is full. Queued events of that connection are
    /// discarded (their memory released) and every outstanding request is
    /// completed with an error.
    fn handle_terminal(
        &mut self,
        key: &ServiceKey,
        terminal: Terminal,
        events: &mut Vec<ManagerEvent>,
    ) {
        let policy = self.policy.clone();
        let Some(service) = self.services.get_mut(key) else {
            return;
        };
        let stderr = service
            .client
            .as_ref()
            .map(|c| c.stderr_tail().join("\n"))
            .unwrap_or_default();
        for document in service.documents.values_mut() {
            document.opened_on_server = false;
        }
        let (exit, protocol_error) = match terminal {
            Terminal::StartFailed { message } => {
                // Never started: not a crash, so no automatic restart.
                retire(service, &message, events);
                self.spawn_count = self.spawn_count.saturating_sub(1);
                let state = ServiceState::Failed { message };
                service.state = state.clone();
                events.push(ManagerEvent::StateChanged {
                    key: key.clone(),
                    state,
                });
                return;
            }
            Terminal::Closed { status, error } => (status, error),
        };
        retire(service, "the language server connection closed", events);
        let state = if service.state == ServiceState::Stopping {
            ServiceState::Stopped
        } else {
            let status = exit.clone().unwrap_or_else(|| "unknown status".to_owned());
            let mut message = match &protocol_error {
                Some(error) => format!("language server connection closed: {error}"),
                None => format!("language server exited unexpectedly ({status})"),
            };
            // The first meaningful stderr lines name the cause (a missing
            // toolchain component, a panic, the .NET host's "Framework:
            // 'Microsoft.NETCore.App', version '11.0.0'" and what it found).
            let cause = stderr_cause(&stderr);
            if !cause.is_empty() {
                message.push_str(": ");
                message.push_str(&cause);
            }
            log::warn!("{message}\n{stderr}");
            // Exiting on its own (an exit code) before the handshake
            // finished is a launch problem (wrong runtime, bad arguments),
            // not a crash: restarting would fail the same way. It is
            // retried when the toolchains change or on request. A server
            // killed by a signal while starting (OOM, `kill`) is a crash.
            let ended_itself = exit.as_deref().is_some_and(|s| s.starts_with("exit code"));
            let never_started = service.state == ServiceState::Starting && ended_itself;
            if never_started {
                message.push_str(
                    " (it exited before it finished starting; not restarted automatically)",
                );
            }
            // What it lacks explains more than what it printed (JDT LS on
            // an older Java writes a warning where a message belongs).
            message = with_gap(message, &service.config);
            // The shared policy: a stable run earns a fresh budget, a
            // crash right after start (e.g. on didOpen) does not; capped
            // backoff; no restart nobody needs.
            let stop = if never_started {
                Stop::LaunchFailure
            } else {
                Stop::Crash
            };
            match service.supervision.stopped(
                &policy.service_policy(),
                stop,
                !service.documents.is_empty(),
                Instant::now(),
            ) {
                Decision::Restart { .. } => ServiceState::Crashed { message },
                Decision::GiveUp => ServiceState::Failed { message },
            }
        };
        service.state = state.clone();
        events.push(ManagerEvent::StateChanged {
            key: key.clone(),
            state,
        });
    }

    fn tick(&mut self, now: Instant, events: &mut Vec<ManagerEvent>) {
        let policy = self.policy.clone();
        let mut to_stop = Vec::new();
        let mut to_restart = Vec::new();
        let mut to_remove = Vec::new();
        let next_generation = &mut self.next_generation;
        for (key, service) in &mut self.services {
            // A refused message broke ordered document sync: restart and
            // reopen documents from current snapshots instead of letting
            // the server work on text that silently diverged.
            if matches!(
                service.state,
                ServiceState::Running | ServiceState::Starting
            ) && service.client.as_ref().is_some_and(LspClient::sync_lost)
            {
                retire(
                    service,
                    "the language server fell behind and is being restarted",
                    events,
                );
                for document in service.documents.values_mut() {
                    document.opened_on_server = false;
                }
                let message =
                    "language server fell behind; restarting it to resynchronise".to_owned();
                let state = match service.supervision.stopped(
                    &policy.service_policy(),
                    Stop::LostSync,
                    !service.documents.is_empty(),
                    now,
                ) {
                    Decision::Restart { .. } => ServiceState::Crashed { message },
                    Decision::GiveUp => ServiceState::Failed { message },
                };
                service.state = state.clone();
                // Late events of the old connection are ignored.
                *next_generation += 1;
                service.generation = *next_generation;
                events.push(ManagerEvent::StateChanged {
                    key: key.clone(),
                    state,
                });
                continue;
            }
            match &service.state {
                ServiceState::Running if is_idle(service) => {
                    if service
                        .idle_since
                        .is_some_and(|since| now.duration_since(since) >= policy.idle_grace)
                    {
                        to_stop.push(key.clone());
                    }
                }
                ServiceState::Stopping => {
                    if service.stop_deadline.is_some_and(|d| now >= d) {
                        retire(service, "the language server was stopped", events);
                        service.state = ServiceState::Stopped;
                        events.push(ManagerEvent::StateChanged {
                            key: key.clone(),
                            state: ServiceState::Stopped,
                        });
                    }
                }
                ServiceState::Starting => {
                    let too_long = if service.loading_since.is_some() {
                        now > service.start_deadline(&policy)
                    } else {
                        let was_late = service.start.is_late();
                        let heard = service.stderr_seen + service.heard;
                        let pid = service.client.as_ref().and_then(LspClient::pid);
                        let verdict = service.start.step(now, heard, || {
                            start_watch::read_cpu(
                                pid,
                                self.supervisor.clone(),
                                self.cpu_probe.clone(),
                                Arc::clone(&self.waker),
                            )
                        });
                        if verdict == Verdict::Working && !was_late {
                            events.push(ManagerEvent::StartingSlowly { key: key.clone() });
                        }
                        verdict == Verdict::GiveUp
                    };
                    if too_long {
                        // What the server last wrote says why (a missing
                        // runtime, a locked index, a slow import).
                        let tail: Vec<String> = service
                            .client
                            .as_ref()
                            .map(|c| c.stderr_tail())
                            .unwrap_or_default();
                        let tail = tail[tail.len().saturating_sub(STALL_TAIL_LINES)..].join("\n");
                        retire(service, "the language server did not start in time", events);
                        let mut message = String::from(if service.loading_since.is_some() {
                            "language server did not finish loading the project in time"
                        } else {
                            "language server did not finish initialising in time"
                        });
                        if !tail.trim().is_empty() {
                            message.push_str("; its last output: ");
                            message.push_str(tail.trim());
                        }
                        let state = ServiceState::Failed { message };
                        service.state = state.clone();
                        events.push(ManagerEvent::StateChanged {
                            key: key.clone(),
                            state,
                        });
                    }
                }
                ServiceState::Crashed { .. } => {
                    if service.documents.is_empty() {
                        to_remove.push(key.clone());
                    } else if service.supervision.restart_due(now) {
                        to_restart.push(key.clone());
                    }
                }
                ServiceState::Stopped => {
                    if service.documents.is_empty() {
                        to_remove.push(key.clone());
                    } else {
                        // A document was opened while the service was stopping.
                        to_restart.push(key.clone());
                    }
                }
                _ => {}
            }
            if let Some(client) = &service.client {
                let expired = client.take_expired(now, |kind| policy.timeout_for(kind));
                let why = if !expired.is_empty() && client.searches() > 0 {
                    "the language server did not answer in time; it is still searching, and restarting it ends that"
                } else {
                    "the language server did not answer in time"
                };
                for (_, kind) in expired {
                    events.extend(unanswered(key, kind, service.generation, why));
                }
            }
        }
        for key in to_stop {
            self.begin_stop(&key, now);
            if let Some(service) = self.services.get(&key) {
                events.push(ManagerEvent::StateChanged {
                    key,
                    state: service.state.clone(),
                });
            }
        }
        for key in to_remove {
            self.services.remove(&key);
        }
        for key in to_restart {
            let Some(mut old) = self.services.remove(&key) else {
                continue;
            };
            let supervision = old.supervision.clone();
            let mut documents = std::mem::take(&mut old.documents);
            match self.start(&key, &old.config) {
                Ok(mut service) => {
                    for document in documents.values_mut() {
                        document.opened_on_server = false;
                    }
                    service.documents = documents;
                    // The budget carries over; the new start is recorded.
                    service.supervision = supervision;
                    service.supervision.started(Instant::now());
                    self.services.insert(key.clone(), service);
                    events.push(ManagerEvent::StateChanged {
                        key,
                        state: ServiceState::Starting,
                    });
                }
                Err(err) => {
                    if let Some(service) = self.services.get_mut(&key) {
                        service.documents = documents;
                    }
                    events.push(ManagerEvent::StateChanged {
                        key,
                        state: ServiceState::Failed {
                            message: err.to_string(),
                        },
                    });
                }
            }
        }
    }
}

impl Drop for LanguageServiceManager {
    fn drop(&mut self) {
        // Never leak server processes; LspClient::drop kills each one.
        self.services.clear();
    }
}

fn lsp_position(position: Utf16Position) -> Position {
    Position::new(position.line, position.character)
}

/// The initialize parameters with the client capabilities that only
/// some servers define (not in the typed capabilities): clangd's
/// `textDocument/inactiveRegions` notifications (clangd 17 and later),
/// which mark preprocessor branches the active configuration skips.
///
/// With `pull`, it also offers pull diagnostics (servers in
/// [`PULL_DIAGNOSTICS_SERVERS`]).
fn with_extensions(params: InitializeParams, pull: bool) -> Value {
    let mut value = serde_json::to_value(params).unwrap_or(Value::Null);
    if let Some(text) = value
        .pointer_mut("/capabilities/textDocument")
        .and_then(Value::as_object_mut)
    {
        text.insert(
            "inactiveRegionsCapabilities".into(),
            serde_json::json!({ "inactiveRegions": true }),
        );
        if pull {
            text.insert(
                "diagnostic".into(),
                serde_json::json!({ "dynamicRegistration": false, "relatedDocumentSupport": false }),
            );
        }
    }
    if pull
        && let Some(workspace) = value
            .pointer_mut("/capabilities/workspace")
            .and_then(Value::as_object_mut)
    {
        workspace.insert(
            "diagnostics".into(),
            serde_json::json!({ "refreshSupport": true }),
        );
    }
    value
}

impl Service {
    fn wanted_context(&self) -> Option<&super::DocumentContexts> {
        self.config.startup.as_ref()?.context.as_ref()
    }

    /// Ask in which builds document `uri` is, when one was chosen.
    fn ask_context(&mut self, uri: &str) {
        let Some(contexts) = self.wanted_context().cloned() else {
            return;
        };
        let (Some(document), Some(client)) = (self.documents.get_mut(uri), self.client.as_mut())
        else {
            return;
        };
        if !document.opened_on_server {
            return;
        }
        self.next_pull += 1;
        let tag = self.next_pull;
        let params = serde_json::json!({ &contexts.parameter: { "uri": document.uri.as_str() } });
        let sent = client.request(&contexts.list, params, PendingKind::Contexts { tag });
        document.context.asked(sent.is_ok().then_some(tag));
    }

    /// Another build was chosen, or none.
    fn contexts_changed(&mut self) {
        let uris: Vec<String> = self.documents.keys().cloned().collect();
        let wanted = self.wanted_context().is_some();
        for uri in uris {
            if let Some(document) = self.documents.get_mut(&uri) {
                document.context = Default::default();
            }
            if wanted {
                self.ask_context(&uri);
            } else {
                self.pull(&uri);
            }
        }
    }

    /// The builds of a document arrived (`None`: refused or lost). Whether
    /// its answers now come from another build than before.
    fn context_answered(&mut self, tag: u64, answer: Option<Value>) -> bool {
        let Some(contexts) = self.wanted_context().cloned() else {
            return false;
        };
        let Some((uri, document)) = self
            .documents
            .iter_mut()
            .find(|(_, d)| d.context.waits_for(tag))
        else {
            return false;
        };
        let uri = uri.clone();
        let changed = document.context.answered(&contexts, answer.as_ref());
        if changed {
            self.pull(&uri);
        }
        changed
    }

    /// Name the chosen build in the parameters of a request about `uri`.
    /// `false` while the server has not said which builds the file is in.
    fn with_context(&self, op: SemanticOp, uri: &str, params: &mut Value) -> bool {
        // The query reader takes the framework in its own message.
        let Some(contexts) = self
            .wanted_context()
            .filter(|_| op != SemanticOp::QueryFacts)
        else {
            return true;
        };
        self.documents
            .get(uri)
            .is_none_or(|d| d.context.add_to(contexts, params))
    }

    /// Whether this server's own diagnostics are pulled.
    fn pulls_diagnostics(&self) -> bool {
        PULL_DIAGNOSTICS_SERVERS.contains(&self.config.id.as_str())
            && self
                .capabilities
                .as_ref()
                .is_some_and(|c| c.diagnostic_provider.is_some())
    }

    /// Ask for the diagnostics of document `uri` (keyed by its string),
    /// or note that its text changed while a pull is in flight.
    fn pull(&mut self, uri: &str) {
        if !self.pulls_diagnostics() || self.state != ServiceState::Running {
            return;
        }
        let Some(document) = self.documents.get_mut(uri) else {
            return;
        };
        if !document.opened_on_server {
            return;
        }
        if document.pulling.is_some_and(|at| at.elapsed() < PULL_STALE) {
            document.pull_again = true;
            return;
        }
        let Some(client) = self.client.as_mut() else {
            return;
        };
        let mut params = serde_json::json!({ "textDocument": { "uri": document.uri.as_str() } });
        if self
            .config
            .startup
            .as_ref()
            .and_then(|s| s.context.as_ref())
            .is_some_and(|c| !document.context.add_to(c, &mut params))
        {
            // Pulled when the server has said which builds the file is in.
            return;
        }
        self.next_pull += 1;
        let tag = self.next_pull;
        if client
            .request(
                "textDocument/diagnostic",
                params,
                PendingKind::PullDiagnostics { tag },
            )
            .is_ok()
        {
            document.pulling = Some(Instant::now());
            document.pull_again = false;
            self.pulls.retain(|_, (u, _)| u != uri);
            self.pulls.insert(tag, (uri.to_owned(), document.version));
        }
    }

    /// The pushed and pulled diagnostics of a document as one event.
    fn merged(&self, uri: &str, version: Option<i32>) -> Option<ManagerEvent> {
        let document = self.documents.get(uri)?;
        let mut diagnostics = document.pulled.clone();
        diagnostics.extend(document.pushed.iter().cloned());
        Some(ManagerEvent::Diagnostics {
            key: self.key.clone(),
            uri: document.uri.clone(),
            version,
            diagnostics,
        })
    }

    /// A pull answered: keep a full report and ask again if the text
    /// changed meanwhile.
    fn pulled(&mut self, tag: u64, result: Result<Value, String>, events: &mut Vec<ManagerEvent>) {
        let Some((uri, version)) = self.pulls.remove(&tag) else {
            return;
        };
        let Some(document) = self.documents.get_mut(&uri) else {
            return;
        };
        document.pulling = None;
        let again = std::mem::take(&mut document.pull_again);
        if let Ok(report) = result
            && report["kind"] == "full"
        {
            let items: Vec<Diagnostic> = report
                .get("items")
                .cloned()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            document.pulled = items;
            if let Some(event) = self.merged(&uri, Some(version)) {
                events.push(event);
            }
        }
        if again {
            self.pull(&uri);
        }
    }
}

/// The client's `experimental` capabilities: the server-specific commands
/// the editor carries out, and the status notification a server sends only
/// when asked (rust-analyzer's `serverStatusNotification`).
fn experimental_capabilities(commands: &[String], status: Option<&str>) -> Option<Value> {
    let mut out = serde_json::Map::new();
    if !commands.is_empty() {
        out.insert(
            "commands".into(),
            serde_json::json!({ "commands": commands }),
        );
    }
    if let Some(status) = status {
        out.insert(status.into(), Value::Bool(true));
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

#[allow(deprecated)] // root_uri is deprecated but still read by many servers.
fn initialize_params(
    root: &std::path::Path,
    options: Option<Value>,
    commands: &[String],
    status: Option<&str>,
) -> InitializeParams {
    let root_uri = path_to_uri(root);
    InitializeParams {
        process_id: Some(std::process::id()),
        root_uri: root_uri.clone(),
        workspace_folders: root_uri.map(|uri| {
            vec![WorkspaceFolder {
                uri,
                name: root
                    .file_name()
                    .map_or_else(|| "workspace".into(), |n| n.to_string_lossy().into_owned()),
            }]
        }),
        capabilities: ClientCapabilities {
            general: Some(GeneralClientCapabilities {
                position_encodings: Some(vec![PositionEncodingKind::UTF16]),
                ..Default::default()
            }),
            text_document: Some(text_document_capabilities()),
            workspace: Some(WorkspaceClientCapabilities {
                // Edits are reviewed and applied by the IDE; servers cannot
                // apply edits on their own. File operations in an edit (a
                // rename that moves a module, say) are reviewed with it and
                // run as one checked, undoable resource transaction.
                // `workspace/applyEdit` is answered `applied: false`; the
                // host shows the edit for review only while it runs an
                // allowlisted refactoring command (P4-014), which needs the
                // capability to send it at all.
                apply_edit: Some(true),
                file_operations: Some(lsp_types::WorkspaceFileOperationsClientCapabilities {
                    will_rename: Some(true),
                    did_rename: Some(true),
                    ..Default::default()
                }),
                workspace_edit: Some(WorkspaceEditClientCapabilities {
                    document_changes: Some(true),
                    resource_operations: Some(vec![
                        ResourceOperationKind::Create,
                        ResourceOperationKind::Rename,
                        ResourceOperationKind::Delete,
                    ]),
                    failure_handling: Some(FailureHandlingKind::Abort),
                    normalizes_line_endings: Some(false),
                    change_annotation_support: None,
                }),
                configuration: Some(true),
                workspace_folders: Some(true),
                // Servers only send `workspace/*/refresh` to clients that
                // say they handle it (rust-analyzer included); held
                // results are then dropped and asked for again.
                inlay_hint: Some(InlayHintWorkspaceClientCapabilities {
                    refresh_support: Some(true),
                }),
                code_lens: Some(CodeLensWorkspaceClientCapabilities {
                    refresh_support: Some(true),
                }),
                semantic_tokens: Some(SemanticTokensWorkspaceClientCapabilities {
                    refresh_support: Some(true),
                }),
                ..Default::default()
            }),
            // The server-specific commands the editor carries out (code
            // lens commands); servers may leave out lenses otherwise.
            experimental: experimental_capabilities(commands, status),
            // Servers report loading and indexing as work-done progress
            // only to clients that say they show it; Sorite reads it as a
            // readiness signal (contract 3.29).
            window: Some(lsp_types::WindowClientCapabilities {
                work_done_progress: Some(true),
                ..Default::default()
            }),
            ..Default::default()
        },
        client_info: Some(lsp_types::ClientInfo {
            name: "sorite".into(),
            version: Some(env!("CARGO_PKG_VERSION").into()),
        }),
        initialization_options: options,
        ..Default::default()
    }
}

/// clangd's notification of a document's skipped preprocessor regions.
pub const INACTIVE_REGIONS: &str = "textDocument/inactiveRegions";

/// Regions kept of one notification, at most.
pub const MAX_INACTIVE_REGIONS: usize = 4096;

fn inactive_regions(key: &ServiceKey, params: &Value) -> Option<ManagerEvent> {
    let document = params.get("textDocument")?;
    let uri: Uri = serde_json::from_value(document.get("uri")?.clone()).ok()?;
    let version = document
        .get("version")
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok());
    let regions: Vec<Range> = params
        .get("regions")?
        .as_array()?
        .iter()
        .take(MAX_INACTIVE_REGIONS)
        .filter_map(|r| serde_json::from_value(r.clone()).ok())
        .collect();
    Some(ManagerEvent::InactiveRegions {
        key: key.clone(),
        uri: super::uri::normalize_uri(uri),
        version,
        regions,
    })
}

/// Note `typeHierarchyProvider` (missing from the typed capabilities)
/// under [`super::semantic::TYPE_HIERARCHY_KEY`] in `experimental`.
fn record_type_hierarchy(caps: &mut lsp_types::ServerCapabilities) {
    mark_experimental(caps, super::semantic::TYPE_HIERARCHY_KEY);
}

/// Mark the protocol extensions a server answers without advertising
/// them, by the server's name: rust-analyzer's macro expansion and
/// clangd's header and source switching.
fn record_extensions(init: &mut InitializeResult) {
    let key = match init.server_info.as_ref().map(|i| i.name.as_str()) {
        Some("rust-analyzer") => super::semantic::EXPAND_MACRO_KEY,
        Some("clangd") => super::semantic::SWITCH_SOURCE_HEADER_KEY,
        _ => return,
    };
    mark_experimental(&mut init.capabilities, key);
}

/// Record a request the server answers without advertising it.
fn mark_experimental(caps: &mut lsp_types::ServerCapabilities, key: &str) {
    match &mut caps.experimental {
        Some(Value::Object(map)) => {
            map.insert(key.to_owned(), Value::Bool(true));
        }
        other => {
            let mut map = serde_json::Map::new();
            map.insert(key.to_owned(), Value::Bool(true));
            *other = Some(Value::Object(map));
        }
    }
}

/// What the editor can do with each semantic answer. Every capability
/// announced here is implemented; see the capability matrix in the docs.
fn text_document_capabilities() -> TextDocumentClientCapabilities {
    let markup = Some(vec![MarkupKind::Markdown, MarkupKind::PlainText]);
    TextDocumentClientCapabilities {
        synchronization: Some(TextDocumentSyncClientCapabilities {
            did_save: Some(true),
            ..Default::default()
        }),
        publish_diagnostics: Some(PublishDiagnosticsClientCapabilities {
            version_support: Some(true),
            ..Default::default()
        }),
        definition: Some(GotoCapability {
            link_support: Some(true),
            ..Default::default()
        }),
        references: Some(Default::default()),
        hover: Some(HoverClientCapabilities {
            content_format: markup.clone(),
            ..Default::default()
        }),
        completion: Some(CompletionClientCapabilities {
            completion_item: Some(CompletionItemCapability {
                // Snippets are expanded to plain text (a documented subset),
                // so servers are asked for plain text in the first place.
                snippet_support: Some(true),
                documentation_format: markup.clone(),
                deprecated_support: Some(true),
                insert_replace_support: Some(true),
                resolve_support: Some(CompletionItemCapabilityResolveSupport {
                    properties: vec![
                        "documentation".into(),
                        "detail".into(),
                        "additionalTextEdits".into(),
                    ],
                }),
                label_details_support: Some(true),
                ..Default::default()
            }),
            context_support: Some(true),
            ..Default::default()
        }),
        signature_help: Some(SignatureHelpClientCapabilities {
            signature_information: Some(SignatureInformationSettings {
                documentation_format: markup,
                parameter_information: Some(ParameterInformationSettings {
                    label_offset_support: Some(true),
                }),
                active_parameter_support: Some(true),
            }),
            context_support: Some(true),
            ..Default::default()
        }),
        formatting: Some(Default::default()),
        range_formatting: Some(Default::default()),
        document_symbol: Some(lsp_types::DocumentSymbolClientCapabilities {
            hierarchical_document_symbol_support: Some(true),
            ..Default::default()
        }),
        document_highlight: Some(Default::default()),
        selection_range: Some(Default::default()),
        folding_range: Some(lsp_types::FoldingRangeClientCapabilities {
            line_folding_only: Some(true),
            range_limit: Some(super::semantic::MAX_FOLDING_RANGES as u32),
            ..Default::default()
        }),
        implementation: Some(GotoCapability {
            link_support: Some(true),
            ..Default::default()
        }),
        call_hierarchy: Some(Default::default()),
        code_lens: Some(Default::default()),
        type_hierarchy: Some(Default::default()),
        semantic_tokens: Some(lsp_types::SemanticTokensClientCapabilities {
            requests: lsp_types::SemanticTokensClientCapabilitiesRequests {
                range: Some(false),
                full: Some(lsp_types::SemanticTokensFullOptions::Delta { delta: Some(true) }),
            },
            token_types: [
                "namespace",
                "type",
                "class",
                "enum",
                "interface",
                "struct",
                "typeParameter",
                "parameter",
                "variable",
                "property",
                "enumMember",
                "event",
                "function",
                "method",
                "macro",
                "keyword",
                "modifier",
                "comment",
                "string",
                "number",
                "regexp",
                "operator",
                "decorator",
            ]
            .into_iter()
            .map(lsp_types::SemanticTokenType::new)
            .collect(),
            token_modifiers: [
                "declaration",
                "definition",
                "readonly",
                "static",
                "deprecated",
                "abstract",
                "async",
                "modification",
                "documentation",
                "defaultLibrary",
            ]
            .into_iter()
            .map(lsp_types::SemanticTokenModifier::new)
            .collect(),
            formats: vec![lsp_types::TokenFormat::RELATIVE],
            overlapping_token_support: Some(false),
            multiline_token_support: Some(false),
            server_cancel_support: Some(true),
            augments_syntax_tokens: Some(true),
            dynamic_registration: Some(false),
        }),
        inlay_hint: Some(lsp_types::InlayHintClientCapabilities {
            dynamic_registration: Some(false),
            resolve_support: None,
        }),
        rename: Some(RenameClientCapabilities {
            prepare_support: Some(true),
            ..Default::default()
        }),
        code_action: Some(CodeActionClientCapabilities {
            code_action_literal_support: Some(CodeActionLiteralSupport {
                code_action_kind: CodeActionKindLiteralSupport {
                    value_set: [
                        "",
                        "quickfix",
                        "refactor",
                        "refactor.extract",
                        "refactor.inline",
                        "refactor.rewrite",
                        "refactor.move",
                        "source",
                        "source.organizeImports",
                        "source.fixAll",
                    ]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                },
            }),
            is_preferred_support: Some(true),
            disabled_support: Some(true),
            data_support: Some(true),
            resolve_support: Some(CodeActionCapabilityResolveSupport {
                properties: vec!["edit".into()],
            }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The thread that starts a missing program can give up before the
    /// first message is sent. The failure is reported all the same, once.
    #[test]
    fn a_server_that_ends_before_the_first_message_is_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        let config = ServerConfig {
            id: "fake".into(),
            command: "definitely-not-an-installed-language-server".into(),
            args: Vec::new(),
            settings: None,
            inherit_env: Vec::new(),
            runtimes: Vec::new(),
            runtime_gap: None,
            env: Vec::new(),
            initialization_options: None,
            approved: None,
            client_commands: Vec::new(),
            startup: None,
            save_check: None,
            readiness: super::super::ServerReadiness::Running,
        };
        let key = ServiceKey {
            target: ExecutionTarget::Local,
            root: dir.path().to_path_buf(),
            server_id: "fake".into(),
        };
        let uri: Uri = "file:///a.rs".parse().unwrap();
        let mut manager = LanguageServiceManager::new(ResourcePolicy::default(), || {});
        manager.wait_for_the_end_first = true;
        let open = |m: &mut LanguageServiceManager| {
            m.open_document(&key, &config, uri.clone(), "rust", 0, String::new)
        };
        open(&mut manager).unwrap();
        let failures = |events: Vec<ManagerEvent>| {
            events
                .into_iter()
                .filter_map(|e| match e {
                    ManagerEvent::StateChanged {
                        state: ServiceState::Failed { message },
                        ..
                    } => Some(message),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let first = failures(manager.poll(Instant::now()));
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(first[0].contains("not found"), "{first:?}");
        assert!(open(&mut manager).is_err(), "not tried on every file");
        assert!(failures(manager.poll(Instant::now())).is_empty());
        assert_eq!(manager.spawn_count(), 0);
    }
}
