//! What a service provider implements (ADR 0067). Runtime types: a
//! provider crate depends on this crate only, and the host calls it.
//!
//! Every method runs on a worker of the host, never on the thread that
//! owns the session, and may block. It must return soon after
//! `cx.cancel()` is cancelled; the host stops waiting at the deadline and
//! drops what arrives later. A provider keeps nothing the host needs to
//! stay correct, and it starts no programs itself: it asks
//! for a declared one through [`CallProgram`].

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use crate::runtime::{CallContext, CancelToken};
use crate::wire::{
    ActionNeeds, ChildrenPage, ChildrenRequest, ContractError, Detail, LineLevel,
    MAX_CHANGED_NODES, NodeId, OperationEnd, ProgramCall, ResourceNode, RunPlan, RunRequest,
    Sample, ServiceChange, ServiceConnectionId, TerminalPlan, service_line,
};

/// The connection a call is for, built by the host for that call.
#[derive(Debug, Clone)]
pub struct ConnectionContext {
    pub connection: ServiceConnectionId,
    /// One of the kinds the service declares.
    pub connection_kind: String,
    /// The connection's settings, none of them secret.
    pub settings: Arc<BTreeMap<String, String>>,
    /// Where it leads, as [`ServiceProvider::endpoint`] said when the
    /// person allowed it: reach exactly this, whatever the environment or
    /// another program's configuration says now. Empty while it is being
    /// found out. Since 1.2.
    pub endpoint: Arc<str>,
    /// Since 1.2.
    pub secrets: CallSecrets,
    /// Runs the declared program, for this call only. Since 1.3.
    pub program: CallProgram,
    /// The files of the workspace the kind declares, in folders that may
    /// run programs now. Since 1.5.
    pub files: ServiceFiles,
    /// What the person filled in for the action, checked against its
    /// fields. Since 1.5.
    pub input: Arc<BTreeMap<String, String>>,
    /// The plan the person agreed to ([`ActionNeeds::plan`]). An action
    /// that says one carries out exactly this, or nothing
    /// (`ContractError::Stale`). Since 1.5.
    pub agreed: Option<Arc<str>>,
    /// Where the person is signed in, and as whom. A command that signs in
    /// is given the secret ([`ExecRequest::sign_in`]); a provider never
    /// is. Since 1.6.
    pub sign_ins: Arc<BTreeMap<String, String>>,
}

/// A file of the workspace, by name. Since 1.5.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceFile {
    /// Stays the same while the file is where it is.
    pub id: String,
    /// The [`crate::ServiceFileKind`].
    pub kind: String,
    /// Where it is, for people: inside its workspace folder.
    pub label: String,
}

/// Where a file is and what is read with it. Every path was checked: it is
/// inside the trusted folder, links followed. Since 1.5.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenedFile {
    pub path: PathBuf,
    /// The files read with it, in order.
    pub with: Vec<PathBuf>,
    /// What the person chose for it, but for fields that hold paths.
    pub settings: BTreeMap<String, String>,
    /// The other fields of kind `files` the person filled in, and since
    /// 1.6 those of kind `path`, which start at the workspace folder.
    pub files: BTreeMap<String, Vec<PathBuf>>,
}

type Opener = dyn Fn(&str) -> Result<OpenedFile, ContractError> + Send + Sync;

#[derive(Default)]
struct FilesState {
    list: Arc<[ServiceFile]>,
    open: Option<Arc<Opener>>,
    used: BTreeSet<String>,
}

/// The files of the workspace a call may use. The host notes which it did,
/// and cancels the call when one of their folders may no longer run
/// programs. Since 1.5.
#[derive(Clone, Default)]
pub struct ServiceFiles(Arc<Mutex<FilesState>>);

impl ServiceFiles {
    pub fn new(
        list: Arc<[ServiceFile]>,
        open: impl Fn(&str) -> Result<OpenedFile, ContractError> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Mutex::new(FilesState {
            list,
            open: Some(Arc::new(open)),
            used: BTreeSet::new(),
        })))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FilesState> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn list(&self) -> Arc<[ServiceFile]> {
        Arc::clone(&self.lock().list)
    }

    /// Use a file. Fails when it, or one read with it, is gone or leads
    /// out of its folder.
    pub fn open(&self, id: &str) -> Result<OpenedFile, ContractError> {
        let open = {
            let mut state = self.lock();
            if !state.list.iter().any(|f| f.id == id) {
                return Err(ContractError::Stale);
            }
            state.used.insert(id.to_owned());
            state.open.as_ref().map(Arc::clone)
        };
        open.ok_or(ContractError::Cancelled)?(id)
    }

    /// For the host: whether the call used this one.
    pub fn used(&self, id: &str) -> bool {
        self.lock().used.contains(id)
    }

    /// The host calls this when the call has ended.
    pub fn end(&self) {
        self.lock().open = None;
    }
}

impl std::fmt::Debug for ServiceFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ServiceFiles")
    }
}

/// Most of a program's output one call keeps. With more, the call fails:
/// half an answer is not an answer.
pub const MAX_EXEC_OUTPUT: usize = 8 * 1024 * 1024;

/// Where a program's output goes.
#[derive(Debug, Clone)]
pub enum ExecOutput {
    /// Into [`ExecEnd::output`], at most [`MAX_EXEC_OUTPUT`].
    Collect,
    /// Line by line, both outputs, for as long as it runs.
    Lines(LineSink),
}

/// Most a provider writes to the input of a program.
pub const MAX_EXEC_INPUT: usize = MAX_EXEC_OUTPUT;

/// Text for the input of a program. It may hold secrets, so it is never
/// printed. Since 1.5.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ExecBody(Arc<[u8]>);

impl ExecBody {
    pub fn new(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self(bytes.into())
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for ExecBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ExecBody({} bytes)", self.0.len())
    }
}

/// Run a declared command for this call.
#[derive(Debug, Clone)]
pub struct ExecRequest {
    pub call: ProgramCall,
    /// A secret field of the connection whose value the program reads from
    /// its input. The provider never sees it in an argument.
    pub input: Option<String>,
    /// What the program reads from its input instead, at most
    /// [`MAX_EXEC_INPUT`]. Since 1.5.
    pub body: Option<ExecBody>,
    /// One of [`ConnectionContext::sign_ins`], for a command that signs
    /// in. Since 1.6.
    pub sign_in: Option<String>,
    pub output: ExecOutput,
    /// Ends this program and not the call, which then answers
    /// [`ContractError::Cancelled`] for it. Since 1.8.
    pub stop: Option<CancelToken>,
}

impl ExecRequest {
    pub fn new(call: ProgramCall) -> Self {
        Self {
            call,
            input: None,
            body: None,
            sign_in: None,
            output: ExecOutput::Collect,
            stop: None,
        }
    }
}

/// How the program ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecEnd {
    pub code: Option<i32>,
    pub output: Vec<u8>,
    /// The end of its error output, without secrets.
    pub errors: Vec<String>,
}

type Runner = dyn Fn(ExecRequest) -> Result<ExecEnd, ContractError> + Send + Sync;

/// The one way a provider runs anything: through the host, for one call.
/// The host finds the program, says where the service is, gives it a clean
/// environment, checks that the call was allowed for what the command does
/// and stops it when the call is cancelled.
#[derive(Clone, Default)]
pub struct CallProgram(Arc<Mutex<Option<Arc<Runner>>>>);

impl CallProgram {
    pub fn new(
        run: impl Fn(ExecRequest) -> Result<ExecEnd, ContractError> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Mutex::new(Some(Arc::new(run)))))
    }

    /// Waits until the program has ended. A program that ended with an
    /// error is an answer, not an error.
    pub fn run(&self, request: ExecRequest) -> Result<ExecEnd, ContractError> {
        let run = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or(ContractError::Unsupported)?;
        run(request)
    }

    /// The host calls this when the call has ended.
    pub fn end(&self) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}

impl std::fmt::Debug for CallProgram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CallProgram")
    }
}

type Lookup = dyn Fn(&str) -> Option<String> + Send + Sync;

/// The secrets of a connection, for one call: when the call has ended they
/// are no longer given out. Never printed.
#[derive(Clone, Default)]
pub struct CallSecrets(Arc<Mutex<Option<Arc<Lookup>>>>);

impl CallSecrets {
    pub fn new(lookup: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Self {
        Self(Arc::new(Mutex::new(Some(Arc::new(lookup)))))
    }

    /// The value of a declared secret field.
    pub fn get(&self, field: &str) -> Option<String> {
        let lookup = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map(Arc::clone)?;
        lookup(field)
    }

    /// The host calls this when the call has ended.
    pub fn end(&self) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}

impl std::fmt::Debug for CallSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CallSecrets")
    }
}

/// What answered, for people.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectionInfo {
    /// Product and version (`Example Engine 4.2`).
    pub summary: String,
}

/// How the first part of a run ended. Since 1.7.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunBegun {
    pub end: OperationEnd,
    /// What the run is about, when it is not only what it created: these
    /// tell whether it is well.
    pub about: Vec<NodeId>,
}

/// A service.
pub trait ServiceProvider: Send + Sync {
    /// Where the connection leads right now, in words that change when it
    /// leads somewhere else: an address, with the identity of what secures
    /// it. Found out without contacting the service. The host compares it
    /// with what the person allowed each time it connects and before every
    /// operation, and takes the permission back when it differs. Without
    /// it, a connection can only be read. Since 1.2.
    fn endpoint(
        &self,
        _cx: &CallContext,
        _connection: &ConnectionContext,
    ) -> Result<String, ContractError> {
        Err(ContractError::Unsupported)
    }

    /// Which service answers there: a text that is another one when another
    /// service has taken its place at the same address. It is no proof, for
    /// the service itself says it. The host remembers it with the
    /// permission and asks the person again when it changes. `None`: the
    /// service has no such thing. Since 1.5.
    fn identity(
        &self,
        _cx: &CallContext,
        _connection: &ConnectionContext,
    ) -> Result<Option<String>, ContractError> {
        Ok(None)
    }

    /// What `action` on these resources really does. Asked before it is
    /// carried out, for actions that declare `may_need`, and once more
    /// just before. Since 1.2.
    fn needs(
        &self,
        _cx: &CallContext,
        _connection: &ConnectionContext,
        _action: &str,
        _nodes: &[NodeId],
    ) -> Result<ActionNeeds, ContractError> {
        Err(ContractError::Unsupported)
    }

    /// Reach the service and say what answered.
    fn test_connection(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
    ) -> Result<ConnectionInfo, ContractError>;

    /// One page of the resources under a node.
    fn children(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
        request: &ChildrenRequest,
    ) -> Result<ChildrenPage, ContractError>;

    /// These resources as they are now, leaving out those that are gone.
    /// Asked with at most [`crate::MAX_CHANGED_NODES`] ids.
    fn nodes(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
        ids: &[NodeId],
    ) -> Result<Vec<ResourceNode>, ContractError>;

    fn detail(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
        node: &NodeId,
    ) -> Result<Detail, ContractError>;

    /// Carry out a declared action, once. Returns when it has ended.
    fn invoke(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
        action: &str,
        nodes: &[NodeId],
        progress: &OperationSink,
    ) -> Result<OperationEnd, ContractError>;

    /// Report changes until cancelled. Runs on a thread of its own, one
    /// per shown connection. Returning `Unsupported` means the person
    /// refreshes by hand.
    fn watch(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
        changes: &ChangeSink,
    ) -> Result<(), ContractError>;

    /// Follow a declared stream of a resource until it ends or is
    /// cancelled, on a thread of its own. Start with what is worth
    /// seeing of the past. Pushing never waits: the oldest lines go when
    /// the host cannot keep up. Since 1.1.
    fn stream(
        &self,
        _cx: &CallContext,
        _connection: &ConnectionContext,
        _node: &NodeId,
        _stream: &str,
        _lines: &LineSink,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported)
    }

    /// Measure the declared metrics of these resources, about once a
    /// second, until cancelled, on a thread of its own: one for each
    /// connection, and only while somebody looks. Since 1.1.
    fn sample(
        &self,
        _cx: &CallContext,
        _connection: &ConnectionContext,
        _nodes: &[NodeId],
        _samples: &SampleSink,
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported)
    }

    /// The declared command that opens a terminal in this resource, for an
    /// action declared with `terminal`. The person has agreed. Since 1.3.
    fn terminal(
        &self,
        _cx: &CallContext,
        _connection: &ConnectionContext,
        _action: &str,
        _node: &NodeId,
    ) -> Result<TerminalPlan, ContractError> {
        Err(ContractError::Unsupported)
    }

    /// How a run configuration of a declared type starts. Changes nothing:
    /// it is asked for the preview too. Since 1.3.
    fn plan_run(
        &self,
        _cx: &CallContext,
        _connection: &ConnectionContext,
        _request: &RunRequest,
    ) -> Result<RunPlan, ContractError> {
        Err(ContractError::Unsupported)
    }

    /// Do what has to be done before the command of a run whose plan says
    /// so ([`RunPlan::begins`], in [`ConnectionContext::agreed`]), once.
    /// Everything it creates carries the mark. The command runs only after
    /// it completed. Since 1.7.
    fn begin_run(
        &self,
        _cx: &CallContext,
        _connection: &ConnectionContext,
        _request: &RunRequest,
        _progress: &OperationSink,
    ) -> Result<RunBegun, ContractError> {
        Err(ContractError::Unsupported)
    }

    /// The resources that carry the mark of a run, and no others. Since
    /// 1.3.
    fn created_by(
        &self,
        _cx: &CallContext,
        _connection: &ConnectionContext,
        _mark: &str,
    ) -> Result<Vec<ResourceNode>, ContractError> {
        Err(ContractError::Unsupported)
    }

    /// The run has ended: stop and remove these, which
    /// [`Self::created_by`] named just before. Nothing else is touched,
    /// whatever it is called. Since 1.3.
    fn clean_up(
        &self,
        _cx: &CallContext,
        _connection: &ConnectionContext,
        _mark: &str,
        _nodes: &[NodeId],
    ) -> Result<OperationEnd, ContractError> {
        Err(ContractError::Unsupported)
    }
}

/// Lines a stream keeps for the host, and the bytes of their text. As much
/// as an output channel holds.
pub const MAX_STREAM_LINES: usize = 2000;
pub const MAX_STREAM_BYTES: usize = 512 * 1024;
/// Measurements waiting for the host.
pub const MAX_WAITING_SAMPLES: usize = 256;

/// A line of a stream, cleaned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamLine {
    pub level: LineLevel,
    /// When the service says it was written.
    pub at: Option<SystemTime>,
    pub text: String,
}

/// Lines nobody took yet.
#[derive(Debug, Default)]
pub struct PendingLines {
    pub lines: VecDeque<StreamLine>,
    bytes: usize,
    /// Older lines that were dropped to make room.
    pub dropped: u64,
}

impl PendingLines {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.dropped == 0
    }
}

/// Cleans a line before anything keeps it, or drops it (`None`).
pub type LineCleaner = Box<dyn FnMut(&str) -> Option<String> + Send>;

struct LineState {
    pending: PendingLines,
    clean: LineCleaner,
}

/// Where a stream writes. Never waits and never grows: when the host is
/// slow the oldest lines go, and their number is told.
#[derive(Clone)]
pub struct LineSink {
    state: Arc<Mutex<LineState>>,
    wake: Wake,
}

impl std::fmt::Debug for LineSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LineSink").finish_non_exhaustive()
    }
}

impl LineSink {
    /// `clean` runs on the provider's thread. The host hides secrets and
    /// cuts long lines there.
    pub fn new(wake: Wake, clean: LineCleaner) -> Self {
        Self {
            state: Arc::new(Mutex::new(LineState {
                pending: PendingLines::default(),
                clean,
            })),
            wake,
        }
    }

    pub fn push(&self, level: LineLevel, at: Option<SystemTime>, text: &str) {
        let first = {
            let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
            let Some(text) = (state.clean)(text) else {
                return;
            };
            let pending = &mut state.pending;
            let first = pending.is_empty();
            pending.bytes += text.len();
            pending.lines.push_back(StreamLine { level, at, text });
            while pending.lines.len() > MAX_STREAM_LINES || pending.bytes > MAX_STREAM_BYTES {
                let Some(old) = pending.lines.pop_front() else {
                    break;
                };
                pending.bytes -= old.text.len();
                pending.dropped += 1;
            }
            first
        };
        if first {
            (self.wake)();
        }
    }

    /// For the host: the lines since the last call.
    pub fn take(&self) -> PendingLines {
        std::mem::take(&mut self.state.lock().unwrap_or_else(|p| p.into_inner()).pending)
    }

    /// For the host: whether [`Self::take`] would return anything.
    pub fn has_lines(&self) -> bool {
        !self
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .pending
            .is_empty()
    }
}

/// Where a sampler reports. Keeps the newest [`MAX_WAITING_SAMPLES`].
#[derive(Clone)]
pub struct SampleSink {
    waiting: Arc<Mutex<VecDeque<Sample>>>,
    wake: Wake,
}

impl std::fmt::Debug for SampleSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SampleSink").finish_non_exhaustive()
    }
}

impl SampleSink {
    pub fn new(wake: Wake) -> Self {
        Self {
            waiting: Arc::default(),
            wake,
        }
    }

    /// One round of measurements. Values that are not numbers are left
    /// out.
    pub fn report(&self, samples: impl IntoIterator<Item = Sample>) {
        let first = {
            let mut waiting = self.waiting.lock().unwrap_or_else(|p| p.into_inner());
            let empty = waiting.is_empty();
            for sample in samples.into_iter().take(MAX_WAITING_SAMPLES) {
                if !sample.value.is_finite() {
                    continue;
                }
                if waiting.len() == MAX_WAITING_SAMPLES {
                    waiting.pop_front();
                }
                waiting.push_back(sample);
            }
            empty && !waiting.is_empty()
        };
        if first {
            (self.wake)();
        }
    }

    /// For the host: the measurements since the last call, oldest first.
    pub fn take(&self) -> VecDeque<Sample> {
        std::mem::take(&mut *self.waiting.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

/// The changes a watch reported and nobody took yet, at most
/// [`MAX_CHANGED_NODES`] ids of each sort before it becomes "everything".
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PendingChanges {
    pub all: bool,
    pub nodes: std::collections::BTreeSet<NodeId>,
    pub subtrees: std::collections::BTreeSet<Option<NodeId>>,
    /// Reports merged into this one.
    pub reports: u64,
}

impl PendingChanges {
    pub fn is_empty(&self) -> bool {
        self.reports == 0
    }

    fn add(&mut self, change: ServiceChange) {
        self.reports += 1;
        if self.all {
            return;
        }
        match change {
            ServiceChange::All => self.everything(),
            ServiceChange::Nodes { ids } => {
                for id in ids {
                    self.nodes.insert(id);
                    if self.nodes.len() > MAX_CHANGED_NODES {
                        self.everything();
                        break;
                    }
                }
            }
            ServiceChange::Subtree { root } => {
                self.subtrees.insert(root);
                if self.subtrees.len() > MAX_CHANGED_NODES {
                    self.everything();
                }
            }
        }
    }

    fn everything(&mut self) {
        self.all = true;
        self.nodes.clear();
        self.subtrees.clear();
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Where a watch reports. Bounded: a flood is merged, never queued, and
/// the host is woken once per batch it has not taken.
#[derive(Clone)]
pub struct ChangeSink {
    pending: Arc<Mutex<PendingChanges>>,
    wake: Wake,
}

impl std::fmt::Debug for ChangeSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangeSink").finish_non_exhaustive()
    }
}

impl ChangeSink {
    pub fn new(wake: Wake) -> Self {
        Self {
            pending: Arc::default(),
            wake,
        }
    }

    pub fn report(&self, change: ServiceChange) {
        let first = {
            let mut pending = self.pending.lock().unwrap_or_else(|p| p.into_inner());
            let first = pending.is_empty();
            pending.add(change);
            first
        };
        if first {
            (self.wake)();
        }
    }

    /// For the host: what was reported since the last call.
    pub fn take(&self) -> PendingChanges {
        std::mem::take(&mut *self.pending.lock().unwrap_or_else(|p| p.into_inner()))
    }

    /// For the host: whether [`Self::take`] would return anything.
    pub fn has_changes(&self) -> bool {
        !self
            .pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_empty()
    }
}

/// How far an operation is: the latest report only.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OperationProgress {
    /// 0.0 to 1.0, when known.
    pub fraction: Option<f32>,
    pub text: String,
}

/// Where an operation reports how far it is. Keeps the latest report.
#[derive(Clone)]
pub struct OperationSink {
    latest: Arc<Mutex<Option<OperationProgress>>>,
    wake: Wake,
}

impl std::fmt::Debug for OperationSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OperationSink").finish_non_exhaustive()
    }
}

impl OperationSink {
    pub fn new(wake: Wake) -> Self {
        Self {
            latest: Arc::default(),
            wake,
        }
    }

    pub fn progress(&self, fraction: Option<f32>, text: &str) {
        let report = OperationProgress {
            fraction: fraction
                .filter(|f| f.is_finite())
                .map(|f| f.clamp(0.0, 1.0)),
            text: service_line(text),
        };
        let first = {
            let mut latest = self.latest.lock().unwrap_or_else(|p| p.into_inner());
            latest.replace(report).is_none()
        };
        if first {
            (self.wake)();
        }
    }

    /// For the host: the latest report not taken yet.
    pub fn take(&self) -> Option<OperationProgress> {
        self.latest.lock().unwrap_or_else(|p| p.into_inner()).take()
    }
}
