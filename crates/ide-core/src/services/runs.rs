//! Services in run configurations (DS-005, ADR 0063): start something in
//! a service, or do something with what is already there, and say when it
//! is ready.
//!
//! A provider only plans: it names a command its kind declares. The task
//! runner runs it, like every other program of a configuration. What a run
//! creates carries its mark, and when the run ends exactly that is removed
//! again. What an action works on existed before, so stopping leaves it.
//!
//! Some commands need something first: an image that is built, a project
//! that is started. The plan says so, the person agrees to it, and the
//! provider does exactly that once, as an operation, before the command
//! (DS-015). Whatever becomes of it, what carries the mark is removed.
//!
//! ```text
//! started:  Preparing [-> an operation] -> Running (a task) -> Done | Failed | Stopped, then cleaned up
//! action:   Preparing -> Running (an operation) -> Done | Failed | Stopped
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_contracts::services::RunBegun;
use ide_contracts::{
    ContractError, NodeId, OperationEnd, ResourceNode, RunPlan, RunRequest, ServiceClass,
    ServiceConnectionId, ServiceKindDescriptor, Tone, service_line,
};
use ide_languages::provider::TaskAction;

use super::left::{Held, Record};
use super::{
    Call, Invoked, MAX_OPERATIONS, Operation, OperationSink, OperationState, OperationView,
    ServicesState, exec,
};
use crate::Ide;
use crate::invalidations::Invalidation;
use crate::runconfig::{EnvEntry, RunConfiguration, ServiceRun, Until};
use crate::shared_ids::RunId;
use crate::subsystem::Cx;

/// Runs in services going on at once.
pub const MAX_SERVICE_RUNS: usize = 32;
/// Previews kept.
const MAX_PREVIEWS: usize = 16;
/// Between two looks at whether something is well.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// A preview nobody looked at for this long is asked for again.
const PREVIEW_STAYS: Duration = Duration::from_secs(2);
/// What a preview shows instead of the mark of a run.
const PREVIEW_MARK: &str = "sorite-run";

/// Who asked how a configuration would start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Asked {
    Run(u64),
    /// The preview of a configuration, by its id and what it said then.
    Preview(String, String),
}

/// How something started in a service stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceRunState {
    /// The service is asked how.
    Preparing,
    Running,
    /// It ended, or was carried out, as it should.
    Done,
    Failed(String),
    /// Somebody stopped it.
    Stopped,
}

impl ServiceRunState {
    pub fn is_over(&self) -> bool {
        !matches!(self, Self::Preparing | Self::Running)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceRunView {
    pub state: ServiceRunState,
    /// The task that runs it.
    pub task: Option<RunId>,
    /// The service says that it is well. Looked at only when asked for.
    pub healthy: bool,
    /// What it created and Sorite removed, by name.
    pub removed: Vec<String>,
}

enum What {
    Start {
        config: Box<RunConfiguration>,
        folder: PathBuf,
        request: Box<RunRequest>,
        /// What the preview of the same thing is known by.
        same: String,
        planned: Option<Box<RunPlan>>,
        /// The operation that does what comes before the command.
        begun: Option<u64>,
        /// What the run is about, when that is not only what carries its
        /// mark.
        about: Vec<NodeId>,
        task: Option<RunId>,
        /// Something may have been created.
        started: bool,
        /// The command ended well, and what it was about is looked at
        /// once more: whether that was done.
        ended: Option<bool>,
        cleaning: Option<u64>,
        /// The record of it, for a later Sorite when this one cannot clean
        /// up.
        kept: Option<Held>,
    },
    Act {
        action: String,
        resources: Vec<NodeId>,
        operation: Option<u64>,
    },
}

struct Run {
    name: String,
    connection: ServiceConnectionId,
    classes: Vec<ServiceClass>,
    what: What,
    state: ServiceRunState,
    /// The service was asked how, or what the resources are.
    asked: bool,
    wants_health: bool,
    healthy: bool,
    looking: bool,
    next_look: Option<Instant>,
    removed: Vec<String>,
}

impl Run {
    /// Nothing about it is waited for any more.
    fn settled(&self) -> bool {
        self.state.is_over()
            && match &self.what {
                What::Start {
                    started, cleaning, ..
                } => !started && cleaning.is_none(),
                What::Act { .. } => true,
            }
    }
}

/// What the person has to agree to before something is started in a
/// service: more than usual, or something done before the command.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ServiceRunTerms {
    /// In the service's words.
    pub words: String,
    /// What exactly they stand for, for comparing.
    pub exactly: Option<String>,
}

impl ServiceRunTerms {
    fn of(plan: &RunPlan) -> Option<Self> {
        plan.elevated.as_ref().map(|words| Self {
            words: words.clone(),
            exactly: plan.terms.clone(),
        })
    }
}

enum Preview {
    Asking,
    Ready {
        program: PathBuf,
        args: Vec<String>,
        terms: Option<ServiceRunTerms>,
        changes: Vec<String>,
    },
    Failed(String),
}

struct Previewed {
    /// What the configuration was.
    same: String,
    now: Preview,
    /// Somebody looked at it, or it changed.
    seen: Instant,
}

/// What a preview shows of a configuration in a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ServicePreview {
    /// The service has not said yet.
    Asking,
    Line {
        program: String,
        args: Vec<String>,
        /// What the person has to agree to first.
        agree: Option<ServiceRunTerms>,
        /// What it does, one line each.
        changes: Vec<String>,
    },
}

#[derive(Default)]
pub(super) struct Runs {
    all: BTreeMap<u64, Run>,
    previews: BTreeMap<String, Previewed>,
    /// What the person agreed to: a run as it was, and the terms.
    agreed: BTreeSet<(String, ServiceRunTerms)>,
}

impl Runs {
    pub fn active(&self) -> bool {
        self.all.values().any(|r| !r.settled())
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.all.values().filter_map(|r| r.next_look).min()
    }
}

/// Which connection a configuration means, and what its kind declares.
struct Meant {
    id: ServiceConnectionId,
    kind: std::sync::Arc<ServiceKindDescriptor>,
}

/// A mark nobody else used.
fn new_mark() -> String {
    let random = || RandomState::new().build_hasher().finish();
    format!("sorite-{:016x}{:016x}", random(), random())
}

impl ServicesState {
    /// Everything wrong with what a configuration asks of its service.
    fn run_problems(&self, service: &ServiceRun, env: &[EnvEntry]) -> Vec<String> {
        let Some(kind) = self.descriptor(&service.service) else {
            return vec![format!(
                "no extension that is installed has the service `{}`",
                service.service
            )];
        };
        let mut out = Vec::new();
        if let Some(id) = &service.run {
            match kind.run_type(id) {
                None => out.push(format!("{} cannot start `{id}`", kind.title)),
                Some(run) => out.extend(run.check(&service.settings)),
            }
            if let Some(program) = &kind.program {
                out.extend(
                    env.iter()
                        .filter(|e| !program.takes_variable(&e.name))
                        .map(|e| {
                            format!(
                                "{} cannot be set: it changes where the program goes or what it loads",
                                e.name
                            )
                        }),
                );
            }
        }
        if let Some(id) = &service.action {
            match kind.action(id) {
                None => out.push(format!("{} has no action `{id}`", kind.title)),
                Some(a) if a.needs_confirmation() || !a.may_need.is_empty() => out.push(format!(
                    "{} asks you each time, so it cannot be part of a run",
                    a.title
                )),
                Some(a) if service.resources.len() > a.max_nodes as usize => {
                    out.push(format!(
                        "{} takes at most {} at once",
                        super::named(a),
                        a.max_nodes
                    ));
                }
                Some(_) => {}
            }
        }
        out
    }

    /// The connection a configuration means.
    fn meant(&self, service: &ServiceRun) -> Result<Meant, String> {
        self.usable(&service.service)?;
        let kind = self
            .descriptor(&service.service)
            .ok_or("its extension is not installed")?;
        let mut found = self.connections.iter().filter(|(_, c)| {
            c.kind == service.service && service.connection.as_ref().is_none_or(|n| *n == c.name)
        });
        let (id, _) = found.next().ok_or_else(|| match &service.connection {
            Some(name) => format!("you have no connection named `{name}` for {}", kind.title),
            None => format!("you have no connection for {}", kind.title),
        })?;
        if found.next().is_some() {
            return Err(match &service.connection {
                Some(name) => format!("more than one connection is named `{name}`"),
                None => format!("name one of your connections for {}", kind.title),
            });
        }
        Ok(Meant {
            id: *id,
            kind: std::sync::Arc::clone(kind),
        })
    }

    /// What it may do, once everything that can be checked here is right.
    fn run_allowed(
        &self,
        service: &ServiceRun,
        env: &[EnvEntry],
    ) -> Result<(Meant, Vec<ServiceClass>), String> {
        if let Some(problem) = self.run_problems(service, env).into_iter().next() {
            return Err(problem);
        }
        let meant = self.meant(service)?;
        let c = &self.connections[&meant.id];
        if c.held {
            return Err(format!("you disconnected {}", c.name));
        }
        if let Some(super::ConnectionState::Unavailable(why)) = self.not_ready(meant.id) {
            return Err(format!("{}: {why}", c.name));
        }
        if let Some(why) = self.access_moved(meant.id) {
            return Err(format!("{}: {why}", c.name));
        }
        let classes = match (&service.run, &service.action) {
            (Some(run), _) => meant.kind.run_type(run).map(|r| r.classes.clone()),
            (_, Some(action)) => meant.kind.action(action).map(|a| a.classes.clone()),
            _ => None,
        }
        .ok_or("it names nothing to do")?;
        c.may(&classes).map_err(|e| service_line(&e.to_string()))?;
        if service.run.is_some() {
            self.tools.get(&c.kind, meant.kind.program.as_ref()).main?;
        }
        Ok((meant, classes))
    }

    /// What a run is, for recognising the same thing again.
    fn same(&self, id: ServiceConnectionId, config: &RunConfiguration) -> String {
        let place = self
            .connections
            .get(&id)
            .map(super::Connection::allowed_place);
        let names: Vec<&str> = config.env.iter().map(|e| e.name.as_str()).collect();
        format!("{:?}", (id, place, &config.service, &config.root, names))
    }

    pub(super) fn secrets_wait(&self, id: ServiceConnectionId) -> bool {
        !self.secrets_ready
            && self
                .connections
                .get(&id)
                .is_some_and(|c| !c.secrets.is_empty())
    }

    /// The provider said how a run starts.
    pub(super) fn run_planned(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        asked: Asked,
        plan: Result<Box<RunPlan>, ContractError>,
    ) {
        cx.mark(Invalidation::RunConfigurations);
        let line = plan.and_then(|plan| {
            let c = self.connections.get(&id).ok_or(ContractError::Stale)?;
            let kind = self.descriptor(&c.kind).ok_or(ContractError::Unsupported)?;
            Ok((kind, c, plan))
        });
        match asked {
            Asked::Preview(config, same) => {
                let now = line.and_then(|(kind, c, plan)| {
                    let classes = &c.access.as_ref().map(|a| &a.classes);
                    let classes: Vec<_> = classes.iter().flat_map(|c| c.iter().copied()).collect();
                    let line = exec::line(
                        kind,
                        &self.tools.get(&c.kind, kind.program.as_ref()),
                        c.allowed_place(),
                        &plan.call,
                        &classes,
                        None,
                    )?;
                    Ok(Preview::Ready {
                        program: line.tool.program.clone(),
                        args: line.args,
                        terms: ServiceRunTerms::of(&plan),
                        changes: plan.changes,
                    })
                });
                if let Some(preview) = self.runs.previews.get_mut(&config)
                    && preview.same == same
                {
                    preview.now =
                        now.unwrap_or_else(|e| Preview::Failed(service_line(&e.to_string())));
                    preview.seen = Instant::now();
                }
            }
            Asked::Run(run) => {
                let plan = line.map(|(_, _, plan)| plan);
                let Some(r) = self.runs.all.get_mut(&run) else {
                    return;
                };
                if r.state != ServiceRunState::Preparing {
                    return;
                }
                match (plan, &mut r.what) {
                    (Ok(plan), What::Start { planned, .. }) => *planned = Some(plan),
                    (Err(e), _) => {
                        r.state = ServiceRunState::Failed(service_line(&e.to_string()));
                    }
                    _ => {}
                }
            }
        }
    }

    /// The resources a run is about, as they are now.
    pub(super) fn run_looked(
        &mut self,
        cx: &mut Cx<'_>,
        run: u64,
        nodes: Result<Vec<ResourceNode>, ContractError>,
    ) {
        if self.left_looked(run, &nodes) {
            return;
        }
        cx.mark(Invalidation::RunConfigurations);
        let Some(r) = self.runs.all.get_mut(&run) else {
            return;
        };
        r.looking = false;
        if r.state.is_over() {
            return;
        }
        if let What::Start {
            ended: Some(looked),
            ..
        } = &mut r.what
        {
            *looked = true;
        }
        let begin = r.state == ServiceRunState::Preparing;
        let nodes = match nodes {
            Ok(nodes) => nodes,
            Err(err) if begin => {
                r.state = ServiceRunState::Failed(service_line(&err.to_string()));
                return;
            }
            // It may answer the next time; how long is waited for it is
            // the configuration's rule.
            Err(_) => return,
        };
        if begin {
            if let Err(err) = self.act(cx, run, &nodes) {
                let state = ServiceRunState::Failed(service_line(&err.to_string()));
                if let Some(r) = self.runs.all.get_mut(&run) {
                    r.state = state;
                }
            }
            return;
        }
        let ill = nodes.iter().find_map(|n| {
            let status = n.status.as_ref().filter(|s| s.tone == Tone::Error)?;
            Some(format!("{} is {}", n.label, status.label.to_lowercase()))
        });
        if let Some(ill) = ill {
            r.state = ServiceRunState::Failed(ill);
            r.next_look = None;
            return;
        }
        let all = match &r.what {
            What::Start { about, .. } => about.len() <= nodes.len(),
            What::Act { resources, .. } => resources.len() == nodes.len(),
        };
        let mut said = nodes.iter().filter_map(|n| n.status.as_ref()).peekable();
        r.healthy = all
            && said.peek().is_some()
            && said.all(|s| matches!(s.tone, Tone::Active | Tone::Success));
        if r.healthy {
            r.next_look = None;
        }
    }

    /// Carry out the action of a run on the resources as they are now.
    fn act(
        &mut self,
        cx: &mut Cx<'_>,
        run: u64,
        nodes: &[ResourceNode],
    ) -> Result<(), ContractError> {
        self.follow_file(cx);
        let r = self.runs.all.get(&run).ok_or(ContractError::Stale)?;
        let id = r.connection;
        let What::Act {
            action, resources, ..
        } = &r.what
        else {
            return Err(ContractError::Unsupported);
        };
        if let Some(gone) = resources
            .iter()
            .find(|i| !nodes.iter().any(|n| n.id == **i))
        {
            return Err(ContractError::Unavailable {
                reason: format!("there is no `{gone}` in the service"),
            });
        }
        let c = self.connections.get(&id).ok_or(ContractError::Stale)?;
        let kind = self.descriptor(&c.kind).ok_or(ContractError::Unsupported)?;
        let action = kind.action(action).ok_or(ContractError::Unsupported)?;
        let nodes: Vec<&ResourceNode> = nodes.iter().collect();
        let plan = Self::planned(id, c, kind, action, &nodes)?;
        // Nobody is there to answer: what asks is refused before.
        if plan.asks || plan.prepares {
            return Err(ContractError::Unsupported);
        }
        let Invoked::Started(operation) = self.proceed(cx, plan)? else {
            return Err(ContractError::Unsupported);
        };
        if let Some(r) = self.runs.all.get_mut(&run) {
            r.state = ServiceRunState::Running;
            if let What::Act { operation: at, .. } = &mut r.what {
                *at = Some(operation);
            }
        }
        Ok(())
    }

    /// Ask the service what a run still needs to know.
    fn run_asks(&mut self, cx: &mut Cx<'_>, run: u64) {
        let Some(r) = self.runs.all.get(&run) else {
            return;
        };
        let connection = r.connection;
        let look = |mark: Option<String>, ids: Vec<NodeId>| Call::Look { run, mark, ids };
        let call = if r.state == ServiceRunState::Preparing {
            if r.asked || self.secrets_wait(connection) {
                return;
            }
            match &r.what {
                What::Start { request, .. } => Call::PlanRun {
                    run: Asked::Run(run),
                    request: request.clone(),
                    classes: r.classes.clone(),
                },
                What::Act { resources, .. } => look(None, resources.clone()),
            }
        } else if r.next_look.is_some_and(|at| cx.now >= at) && !r.looking {
            match &r.what {
                What::Start { about, .. } if !about.is_empty() => look(None, about.clone()),
                What::Start { request, .. } => look(Some(request.mark.clone()), Vec::new()),
                What::Act { resources, .. } => look(None, resources.clone()),
            }
        } else {
            return;
        };
        let asked = self.call(cx, connection, call);
        let Some(r) = self.runs.all.get_mut(&run) else {
            return;
        };
        match (&r.state, asked) {
            (ServiceRunState::Preparing, Err(err)) => {
                r.state = ServiceRunState::Failed(service_line(&err.to_string()));
            }
            (ServiceRunState::Preparing, Ok(_)) => r.asked = true,
            (_, asked) => {
                r.looking = asked.is_ok();
                r.next_look = (!r.healthy && !r.state.is_over()).then(|| cx.now + LOOK_EVERY);
                if let What::Start {
                    ended: Some(looked),
                    ..
                } = &mut r.what
                {
                    r.next_look = None;
                    *looked |= !r.looking;
                }
            }
        }
    }

    /// Remove what a run created, listed like every other operation.
    fn clean_up(&mut self, cx: &mut Cx<'_>, run: u64) -> Result<u64, ContractError> {
        let r = self.runs.all.get(&run).ok_or(ContractError::Stale)?;
        let What::Start { request, .. } = &r.what else {
            return Err(ContractError::Unsupported);
        };
        let (id, mark) = (r.connection, request.mark.clone());
        let (title, classes) = (format!("Clean up after {}", r.name), r.classes.clone());
        self.run_operation(cx, id, title, &classes, |operation, _| Call::CleanUp {
            operation,
            mark,
            classes: classes.clone(),
        })
    }

    /// Do what comes before the command of a run, as it was planned.
    fn begin_run(&mut self, cx: &mut Cx<'_>, run: u64) -> Result<u64, ContractError> {
        let r = self.runs.all.get(&run).ok_or(ContractError::Stale)?;
        let What::Start {
            request,
            planned: Some(plan),
            ..
        } = &r.what
        else {
            return Err(ContractError::Unsupported);
        };
        let plan = plan.begins.clone().ok_or(ContractError::Unsupported)?;
        let (id, request) = (r.connection, request.clone());
        let (title, classes) = (format!("Prepare {}", r.name), r.classes.clone());
        self.run_operation(cx, id, title, &classes, |operation, sink| Call::BeginRun {
            operation,
            run,
            request,
            plan,
            classes: classes.clone(),
            sink,
        })
    }

    /// What came before the command of a run ended.
    pub(super) fn run_begun(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        operation: u64,
        run: u64,
        result: Result<RunBegun, ContractError>,
    ) {
        cx.mark(Invalidation::RunConfigurations);
        if let Ok(begun) = &result
            && let Some(op) = self
                .connections
                .get_mut(&id)
                .and_then(|c| c.operations.iter_mut().find(|o| o.view.id == operation))
        {
            op.nodes.clone_from(&begun.about);
        }
        let end = result.map(|begun| {
            if let Some(r) = self.runs.all.get_mut(&run)
                && let What::Start { about, .. } = &mut r.what
            {
                *about = begun.about;
            }
            begun.end
        });
        self.operation_ended(cx, id, operation, end);
    }

    /// An operation of a run, listed like every other one.
    pub(super) fn run_operation(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        title: String,
        classes: &[ServiceClass],
        call: impl FnOnce(u64, OperationSink) -> Call,
    ) -> Result<u64, ContractError> {
        self.follow_file(cx);
        let operation = self.id();
        let c = self.connections.get_mut(&id).ok_or(ContractError::Stale)?;
        c.may(classes)?;
        let sink = OperationSink::new(std::sync::Arc::clone(cx.waker));
        if c.operations.len() >= MAX_OPERATIONS
            && let Some(oldest) = c.operations.iter().position(|o| !o.view.state.is_live())
        {
            c.operations.remove(oldest);
        }
        c.operations.push_back(Operation {
            view: OperationView {
                id: operation,
                connection: id,
                title,
                targets: Vec::new(),
                state: OperationState::Waiting,
                progress: super::OperationProgress::default(),
                reconciled: false,
            },
            nodes: Vec::new(),
            ticket: 0,
            sink: sink.clone(),
        });
        let ticket = self.call(cx, id, call(operation, sink));
        let c = self.connections.get_mut(&id).ok_or(ContractError::Stale)?;
        match ticket {
            Ok(t) => {
                if let Some(op) = c.operations.iter_mut().find(|o| o.view.id == operation) {
                    op.ticket = t;
                }
                Ok(operation)
            }
            Err(err) => {
                c.operations.retain(|o| o.view.id != operation);
                Err(err)
            }
        }
    }

    pub(super) fn cleaned_up(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        operation: u64,
        made: Vec<ResourceNode>,
        end: Result<OperationEnd, ContractError>,
    ) {
        let nothing = made.is_empty() && matches!(end, Ok(OperationEnd::Completed { .. }));
        if let Some(c) = self.connections.get_mut(&id) {
            if nothing {
                // There was nothing to do, so there is nothing to tell.
                c.operations.retain(|o| o.view.id != operation);
            } else if let Some(op) = c.operations.iter_mut().find(|o| o.view.id == operation) {
                op.view.targets = made.iter().map(|n| n.label.clone()).collect();
                op.nodes = made.into_iter().map(|n| n.id).collect();
            }
        }
        if nothing {
            Self::changed(cx, id, Vec::new());
        } else {
            self.operation_ended(cx, id, operation, end);
        }
    }

    /// How an operation stands, and what it is about.
    pub(super) fn operation_now(&self, operation: u64) -> Option<(OperationState, Vec<String>)> {
        let view = &self.operation(operation)?.view;
        Some((view.state.clone(), view.targets.clone()))
    }
}

/// How a run looks to the owner of the session, for one step of it.
enum Step {
    Begin,
    /// See how what comes before the command is doing.
    Begun(u64),
    Launch,
    Follow(RunId),
    Cleaning(u64),
    Operation(u64),
    Wait,
}

impl Ide {
    /// What is wrong with a configuration of type `service`, as its
    /// service declares it. For the editor; checked again when it runs.
    pub fn service_run_problems(&self, config: &RunConfiguration) -> Vec<String> {
        config
            .service
            .as_ref()
            .map(|s| self.service_connections.run_problems(s, &config.env))
            .unwrap_or_default()
    }

    /// Why a service configuration cannot start now.
    pub(crate) fn service_run_ready(&self, config: &RunConfiguration) -> Result<(), String> {
        let service = config.service.as_ref().ok_or("it names no service")?;
        self.service_connections
            .run_allowed(service, &config.env)
            .map(|_| ())
    }

    fn service_request(
        &self,
        config: &RunConfiguration,
        folder: &Path,
        mark: String,
    ) -> RunRequest {
        let service = config.service.clone().unwrap_or_default();
        RunRequest {
            run: service.run.unwrap_or_default(),
            settings: service
                .settings
                .into_iter()
                .filter(|(_, v)| !v.trim().is_empty())
                .collect(),
            variables: config.env.iter().map(|e| e.name.clone()).collect(),
            folder: folder.to_path_buf(),
            mark,
        }
    }

    /// Start a service configuration in `folder`, which may run programs.
    pub(crate) fn service_run_start(
        &mut self,
        config: &RunConfiguration,
        folder: &Path,
    ) -> Result<u64, String> {
        // The file says what is done with the service, so its folder has
        // to be trusted, whoever may use the connection.
        self.authorize_scope(crate::trust::Permission::WorkspaceExecution, folder)?;
        // Another window may have taken the permission back.
        self.with_services(|state, cx| state.follow_file(cx));
        let state = &self.service_connections;
        if state.runs.all.values().filter(|r| !r.settled()).count() >= MAX_SERVICE_RUNS {
            return Err(format!("{MAX_SERVICE_RUNS} runs use services already"));
        }
        let service = config.service.as_ref().ok_or("it names no service")?;
        let (meant, classes) = state.run_allowed(service, &config.env)?;
        let what = if let Some(action) = &service.action {
            What::Act {
                action: action.clone(),
                resources: service
                    .resources
                    .iter()
                    .map(|r| NodeId::parse(r).map_err(|e| e.to_string()))
                    .collect::<Result<BTreeSet<_>, _>>()?
                    .into_iter()
                    .collect(),
                operation: None,
            }
        } else {
            What::Start {
                config: Box::new(config.clone()),
                folder: folder.to_path_buf(),
                request: Box::new(self.service_request(config, folder, new_mark())),
                same: state.same(meant.id, config),
                planned: None,
                begun: None,
                about: Vec::new(),
                task: None,
                started: false,
                ended: None,
                cleaning: None,
                kept: None,
            }
        };
        let run = Run {
            name: config.name.clone(),
            connection: meant.id,
            classes,
            what,
            state: ServiceRunState::Preparing,
            asked: false,
            wants_health: service.until == Until::Healthy,
            healthy: false,
            looking: false,
            next_look: None,
            removed: Vec::new(),
        };
        let id = self.with_services(|state, cx| {
            let id = state.id();
            state.runs.all.insert(id, run);
            state.run_asks(cx, id);
            id
        });
        // The oldest that are over make room.
        let all = &mut self.service_connections.runs.all;
        while all.len() > MAX_SERVICE_RUNS * 2 {
            let Some(old) = all.iter().find(|(_, r)| r.settled()).map(|(id, _)| *id) else {
                break;
            };
            all.remove(&old);
        }
        Ok(id)
    }

    pub fn service_run(&self, run: u64) -> Option<ServiceRunView> {
        let r = self.service_connections.runs.all.get(&run)?;
        Some(ServiceRunView {
            state: r.state.clone(),
            task: match &r.what {
                What::Start { task, .. } => *task,
                What::Act { .. } => None,
            },
            healthy: r.healthy,
            removed: r.removed.clone(),
        })
    }

    /// Look at whether what `run` created is well, until it is.
    pub(crate) fn service_run_watch_health(&mut self, run: u64) {
        if let Some(r) = self.service_connections.runs.all.get_mut(&run)
            && !r.wants_health
        {
            r.wants_health = true;
            r.next_look = Some(Instant::now());
        }
    }

    /// Stop a run: what it runs, then what it created. An action that is
    /// being carried out is asked to stop; one that was, stays.
    pub(crate) fn service_run_stop(&mut self, run: u64) {
        let Some(r) = self.service_connections.runs.all.get_mut(&run) else {
            return;
        };
        if r.state.is_over() {
            return;
        }
        r.state = ServiceRunState::Stopped;
        r.next_look = None;
        let (task, operation) = match &r.what {
            What::Start { task, begun, .. } => (*task, begun.filter(|_| task.is_none())),
            What::Act { operation, .. } => (None, *operation),
        };
        if let Some(task) = task {
            self.cancel_task(task);
        }
        if let Some(operation) = operation {
            self.with_services(|state, cx| state.cancel_operation(cx, operation));
        }
        self.mark(Invalidation::RunConfigurations);
    }

    /// Move every run on by what happened since.
    pub(super) fn services_runs_tick(&mut self) {
        if !self.service_connections.runs.active() {
            return;
        }
        let ids: Vec<u64> = self
            .service_connections
            .runs
            .all
            .iter()
            .filter(|(_, r)| !r.settled())
            .map(|(id, _)| *id)
            .collect();
        let mut moved = false;
        for id in ids {
            let before = self.service_run(id);
            self.service_run_step(id);
            self.with_services(|state, cx| state.run_asks(cx, id));
            moved |= self.service_run(id) != before;
        }
        if moved {
            // The sessions look at it in the next turn, which nothing
            // else might bring.
            self.mark(Invalidation::RunConfigurations);
            (self.waker)();
        }
    }

    fn service_run_step(&mut self, id: u64) {
        let state = &mut self.service_connections;
        let allowed = state.runs.all.get(&id).is_some_and(|r| {
            state
                .connections
                .get(&r.connection)
                .is_some_and(|c| state.usable(&c.kind).is_ok() && c.may(&r.classes).is_ok())
        });
        let Some(r) = state.runs.all.get_mut(&id) else {
            return;
        };
        if !allowed && !r.state.is_over() {
            r.state = ServiceRunState::Failed("the service may no longer be used".into());
            r.next_look = None;
        }
        let step = match &r.what {
            What::Start {
                cleaning: Some(op), ..
            } => Step::Cleaning(*op),
            What::Start {
                task: Some(task),
                started: true,
                ..
            } => Step::Follow(*task),
            What::Start {
                begun: Some(op),
                started: true,
                ..
            } => Step::Begun(*op),
            What::Start {
                planned: Some(plan),
                ..
            } if r.state == ServiceRunState::Preparing => {
                if plan.begins.is_some() {
                    Step::Begin
                } else {
                    Step::Launch
                }
            }
            What::Act {
                operation: Some(op),
                ..
            } if !r.state.is_over() => Step::Operation(*op),
            _ => Step::Wait,
        };
        match step {
            Step::Wait => {}
            Step::Begin => {
                let begun = self.service_run_agreed(id).and_then(|()| {
                    self.service_run_keep(id);
                    self.with_services(|state, cx| state.begin_run(cx, id))
                        .map_err(|e| service_line(&e.to_string()))
                });
                let Some(r) = self.service_connections.runs.all.get_mut(&id) else {
                    return;
                };
                match (begun, &mut r.what) {
                    (Ok(op), What::Start { begun, started, .. }) => {
                        *begun = Some(op);
                        *started = true;
                    }
                    (Err(why), _) => {
                        r.state = ServiceRunState::Failed(why);
                        self.service_run_forget(id);
                    }
                    _ => {}
                }
            }
            Step::Begun(op) => self.service_run_begun(id, op),
            Step::Launch => {
                let launched = self.service_run_agreed(id).and_then(|()| {
                    self.service_run_keep(id);
                    self.service_run_launch(id)
                });
                if let Err(why) = launched {
                    if let Some(r) = self.service_connections.runs.all.get_mut(&id) {
                        r.state = ServiceRunState::Failed(why);
                    }
                    self.service_run_forget(id);
                }
            }
            Step::Follow(task) => self.service_run_follow(id, task),
            Step::Cleaning(op) => {
                let now = self.service_connections.operation_now(op);
                let (over, removed, left) = match now {
                    // Nothing was there to remove.
                    None => (true, Vec::new(), None),
                    Some((s, _)) if s.is_live() => (false, Vec::new(), None),
                    Some((OperationState::Completed(_), names)) => (true, names, None),
                    Some((s, _)) => (true, Vec::new(), Some(s.text())),
                };
                if !over {
                    return;
                }
                if let Some(r) = self.service_connections.runs.all.get_mut(&id) {
                    r.removed = removed;
                    if let What::Start { cleaning, .. } = &mut r.what {
                        *cleaning = None;
                    }
                }
                match left {
                    Some(why) => self.service_run_left(id, &why),
                    None => self.service_run_forget(id),
                }
            }
            Step::Operation(op) => {
                let now = self.service_connections.operation_now(op).map(|(s, _)| s);
                let Some(r) = self.service_connections.runs.all.get_mut(&id) else {
                    return;
                };
                match now {
                    Some(s) if s.is_live() => {}
                    Some(OperationState::Completed(_)) if !r.wants_health || r.healthy => {
                        r.state = ServiceRunState::Done;
                        r.next_look = None;
                    }
                    Some(OperationState::Completed(_)) => {
                        if r.next_look.is_none() && !r.looking {
                            r.next_look = Some(Instant::now());
                        }
                    }
                    Some(s) => r.state = ServiceRunState::Failed(s.text()),
                    None => {
                        r.state = ServiceRunState::Failed("what became of it is not known".into());
                    }
                }
            }
        }
    }

    /// Keep a record of a run before it creates anything. Without one it
    /// runs all the same: only a crash would leave something nobody offers
    /// to remove.
    fn service_run_keep(&mut self, id: u64) {
        let state = &mut self.service_connections;
        let Some(r) = state.runs.all.get_mut(&id) else {
            return;
        };
        let (Some(c), What::Start { request, kept, .. }) =
            (state.connections.get(&r.connection), &mut r.what)
        else {
            return;
        };
        let record = Record::new(
            &r.name,
            r.connection,
            &c.kind,
            c.allowed_place(),
            &request.run,
        );
        *kept = Held::write(&state.left.folder, &request.mark, &record).ok();
    }

    /// What a run created is gone, or nothing was created.
    fn service_run_forget(&mut self, id: u64) {
        if let Some(r) = self.service_connections.runs.all.get_mut(&id)
            && let What::Start { kept, .. } = &mut r.what
            && let Some(kept) = kept.take()
        {
            kept.forget();
        }
    }

    /// Whether the person agreed to what a run would do, as it would do it
    /// now.
    fn service_run_agreed(&mut self, id: u64) -> Result<(), String> {
        let runs = &mut self.service_connections.runs;
        let r = runs.all.get(&id).ok_or("it is gone")?;
        let What::Start {
            config,
            same,
            planned: Some(plan),
            ..
        } = &r.what
        else {
            return Ok(());
        };
        let Some(terms) = ServiceRunTerms::of(plan) else {
            return Ok(());
        };
        let key = (same.clone(), terms);
        if runs.agreed.contains(&key) {
            return Ok(());
        }
        // A preview from before this changed has nothing to agree to.
        let shows =
            |p: &Previewed| matches!(&p.now, Preview::Ready { terms: Some(t), .. } if *t == key.1);
        if !runs.previews.get(&config.id).is_some_and(shows) {
            runs.previews.remove(&config.id);
        }
        Err(format!(
            "{}. Agree to that in the preview of the configuration first",
            key.1.words
        ))
    }

    /// See how what comes before the command is doing; the command starts
    /// when it is done, and nothing else does.
    fn service_run_begun(&mut self, id: u64, op: u64) {
        let now = self.service_connections.operation_now(op).map(|(s, _)| s);
        let Some(r) = self.service_connections.runs.all.get_mut(&id) else {
            return;
        };
        let over = r.state.is_over();
        match now {
            Some(s) if s.is_live() => {
                if over && s != OperationState::Cancelling {
                    self.with_services(|state, cx| state.cancel_operation(cx, op));
                }
                return;
            }
            Some(OperationState::Completed(_)) if !over => {
                if let Err(why) = self.service_run_launch(id)
                    && let Some(r) = self.service_connections.runs.all.get_mut(&id)
                {
                    r.state = ServiceRunState::Failed(why);
                } else {
                    return;
                }
            }
            _ if over => {}
            Some(s) => r.state = ServiceRunState::Failed(s.text()),
            None => r.state = ServiceRunState::Failed("what became of it is not known".into()),
        }
        self.service_run_clean(id);
    }

    /// Hand the planned command to the task runner.
    fn service_run_launch(&mut self, id: u64) -> Result<(), String> {
        use crate::tasks::{TaskCommand, TaskConfig, TaskId};
        let state = &self.service_connections;
        let r = state.runs.all.get(&id).ok_or("it is gone")?;
        let What::Start {
            config,
            folder,
            planned: Some(plan),
            ..
        } = &r.what
        else {
            return Ok(());
        };
        let c = state.connections.get(&r.connection).ok_or("it is gone")?;
        let kind = state.descriptor(&c.kind).ok_or("it is gone")?;
        let line = exec::line(
            kind,
            &state.tools.get(&c.kind, kind.program.as_ref()),
            c.allowed_place(),
            &plan.call,
            &r.classes,
            None,
        )
        .map_err(|e| service_line(&e.to_string()))?;
        let task = TaskConfig {
            id: TaskId(format!("run:{}", config.id)),
            label: format!("{} ({})", config.name, config.id),
            action: TaskAction::Run,
            project: None,
            target: None,
            command: TaskCommand::Service {
                connection: r.connection,
                service: c.kind.clone(),
                program: line.tool.program.clone(),
                args: line.args,
                env: line.tool.env.iter().cloned().chain(line.env).collect(),
                input: plan.input.clone(),
                folders: plan.folders.clone(),
            },
            extra_args: Vec::new(),
            cwd: None,
            env: self.resolved_env(config)?,
            configuration: None,
            terminal: false,
            problems: config.problems,
        };
        let folder = folder.clone();
        let run = self.run_task_config_in(task, Some(&folder))?;
        if let Some(r) = self.service_connections.runs.all.get_mut(&id) {
            r.state = ServiceRunState::Running;
            if let What::Start { task, started, .. } = &mut r.what {
                *task = Some(run);
                *started = true;
            }
            if r.wants_health {
                r.next_look = Some(Instant::now());
            }
        }
        Ok(())
    }

    /// See how the program of a run is doing; when it has ended, what it
    /// created goes too.
    fn service_run_follow(&mut self, id: u64, task: RunId) {
        use crate::tasks::RunState;
        let now = self.task_run(task).map(|v| v.state);
        if now.as_ref().is_some_and(RunState::is_active) {
            // Ill, or no longer allowed: its program ends with it.
            if self
                .service_run(id)
                .is_some_and(|v| matches!(v.state, ServiceRunState::Failed(_)))
                && now != Some(RunState::Cancelling)
            {
                self.cancel_task(task);
            }
            return;
        }
        if let Some(r) = self.service_connections.runs.all.get_mut(&id) {
            // A command that only follows something ends well also when
            // that did not: look once more before it goes.
            if !r.state.is_over()
                && matches!(now, Some(RunState::Exited { success: true, .. }))
                && let What::Start {
                    begun: Some(_),
                    ended,
                    ..
                } = &mut r.what
            {
                match ended {
                    // One that is on its way says how it was before.
                    None if r.looking => return,
                    None => {
                        *ended = Some(false);
                        r.next_look = Some(Instant::now());
                        return;
                    }
                    Some(false) => return,
                    Some(true) => {}
                }
            }
            r.next_look = None;
            if !r.state.is_over() {
                r.state = match now {
                    Some(RunState::Exited { success: true, .. }) => ServiceRunState::Done,
                    Some(RunState::Cancelled) => ServiceRunState::Stopped,
                    Some(other) => ServiceRunState::Failed(other.label()),
                    None => ServiceRunState::Failed("the run was lost".into()),
                };
            }
        }
        self.service_run_clean(id);
    }

    fn service_run_clean(&mut self, id: u64) {
        let started = self.with_services(|state, cx| state.clean_up(cx, id));
        if let Some(r) = self.service_connections.runs.all.get_mut(&id)
            && let What::Start {
                started: at,
                cleaning,
                ..
            } = &mut r.what
        {
            *at = false;
            *cleaning = started.as_ref().ok().copied();
        }
        if let Err(err) = started {
            self.service_run_left(id, &err.to_string());
        }
    }

    /// Something a run created may still be there: that is for the person
    /// to know.
    fn service_run_left(&mut self, id: u64, why: &str) {
        let Some(r) = self.service_connections.runs.all.get(&id) else {
            return;
        };
        let mut spec = crate::notifications::NotificationSpec::new(
            crate::notifications::NotificationLevel::Warning,
            crate::notifications::NotificationSource::Subsystem("services"),
            format!("{} may have left something behind", r.name),
            format!(
                "What it created was not removed: {}. Look for it in Services.",
                service_line(why)
            ),
        );
        spec.key = Some(format!("service-run-left-{id}"));
        spec.target = Some(crate::notifications::NotificationTarget::View(
            super::SERVICES_VIEW.into(),
        ));
        self.notify(spec);
    }

    /// Lose what is going on, as a crash would: what runs created is found
    /// again by its record.
    #[cfg(any(test, feature = "testing"))]
    pub fn services_lose_runs_for_test(&mut self) {
        let state = &mut self.service_connections;
        for (id, run) in std::mem::take(&mut state.runs.all) {
            if let What::Start {
                kept: Some(held),
                request,
                ..
            } = run.what
            {
                let record = &state.connections[&run.connection];
                let record = Record::new(
                    &run.name,
                    run.connection,
                    &record.kind,
                    record.allowed_place(),
                    &request.run,
                );
                state.left.found(id, request.mark, record, held);
            }
        }
    }

    // ---- preview ----------------------------------------------------------

    /// Ask the service how `config` would start, when that is not known.
    /// Views call this while they show the preview; asking twice costs
    /// nothing.
    pub fn prepare_run_preview(&mut self, id: &str) {
        let Some(entry) = self.run_configuration(id) else {
            return;
        };
        let config = entry
            .config
            .for_platform(crate::runconfig::current_platform());
        let Some(service) = config.service.as_ref().filter(|s| s.run.is_some()) else {
            return;
        };
        let Ok(folder) = self.configuration_folder(&config) else {
            return;
        };
        if self
            .authorize_scope(crate::trust::Permission::WorkspaceExecution, &folder)
            .is_err()
        {
            return;
        }
        let state = &self.service_connections;
        let Ok((meant, classes)) = state.run_allowed(service, &config.env) else {
            return;
        };
        if state.secrets_wait(meant.id) {
            self.credentials.ensure_started();
            return;
        }
        let same = state.same(meant.id, &config);
        let runs = &mut self.service_connections.runs;
        let known = runs.previews.get_mut(id).filter(|p| p.same == same);
        let again = known.is_some();
        if let Some(known) = known {
            // What it would do can change without the configuration: ask
            // again when somebody comes back to it.
            let away = known.seen.elapsed() >= PREVIEW_STAYS;
            known.seen = Instant::now();
            if !away || matches!(known.now, Preview::Asking) {
                return;
            }
        }
        let request = Box::new(self.service_request(&config, &folder, PREVIEW_MARK.into()));
        let id = id.to_owned();
        self.with_services(|state, cx| {
            let asked = state.call(
                cx,
                meant.id,
                Call::PlanRun {
                    run: Asked::Preview(id.clone(), same.clone()),
                    request,
                    classes,
                },
            );
            let previews = &mut state.runs.previews;
            // What was known stays until the answer.
            if again && asked.is_ok() {
                return;
            }
            if previews.len() >= MAX_PREVIEWS && !previews.contains_key(&id) {
                previews.pop_first();
            }
            // Only waiting: what can answer at once has done so already.
            let now = match asked {
                Ok(_) => Preview::Asking,
                Err(err) => Preview::Failed(service_line(&err.to_string())),
            };
            let seen = Instant::now();
            previews.insert(id, Previewed { same, now, seen });
        });
    }

    /// The command a service configuration would run, as far as it is
    /// known.
    pub(crate) fn service_run_preview(
        &self,
        config: &RunConfiguration,
    ) -> Result<ServicePreview, String> {
        let service = config.service.as_ref().ok_or("it names no service")?;
        let state = &self.service_connections;
        let (meant, _) = state.run_allowed(service, &config.env)?;
        if let Some(action) = service.action.as_ref().and_then(|a| meant.kind.action(a)) {
            return Ok(ServicePreview::Line {
                program: format!(
                    "{} in {}",
                    super::named(action),
                    state.connections[&meant.id].name
                ),
                args: service.resources.clone(),
                agree: None,
                changes: Vec::new(),
            });
        }
        let same = state.same(meant.id, config);
        let known = state.runs.previews.get(&config.id);
        match known.filter(|p| p.same == same).map(|p| &p.now) {
            Some(Preview::Ready {
                program,
                args,
                terms,
                changes,
            }) => Ok(ServicePreview::Line {
                program: program.display().to_string(),
                args: args.clone(),
                agree: terms
                    .clone()
                    .filter(|t| !state.runs.agreed.contains(&(same, t.clone()))),
                changes: changes.clone(),
            }),
            Some(Preview::Failed(why)) => Err(why.clone()),
            Some(Preview::Asking) | None => Ok(ServicePreview::Asking),
        }
    }

    /// The person agrees to what the preview of `id` says it can do more
    /// than usual, in exactly those `terms`, until Sorite ends or the
    /// configuration changes.
    pub fn agree_to_service_run(
        &mut self,
        id: &str,
        terms: &ServiceRunTerms,
    ) -> Result<(), String> {
        let config = self
            .run_configuration(id)
            .map(|e| e.config.for_platform(crate::runconfig::current_platform()))
            .ok_or("no such configuration")?;
        match self.service_run_preview(&config)? {
            ServicePreview::Line { agree: Some(t), .. } if t == *terms => {}
            _ => return Err("the preview says something else now".into()),
        }
        let service = config.service.as_ref().ok_or("it names no service")?;
        let state = &mut self.service_connections;
        let same = state.same(state.meant(service)?.id, &config);
        state.runs.agreed.insert((same, terms.clone()));
        self.mark(Invalidation::RunConfigurations);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigPaths;
    use crate::run_sessions::RunMode;
    use crate::services::synthetic::KIND;

    /// The permission to use a service is the person's: an agent that may
    /// run configurations still cannot start one that uses a service, nor
    /// one with a step in a service before it.
    #[test]
    fn an_agent_starts_nothing_in_a_service() {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::workspace::canonicalize(dir.path())
            .unwrap()
            .join("work");
        std::fs::create_dir_all(root.join(".sorite")).unwrap();
        std::fs::write(
            root.join(".sorite/run.toml"),
            format!(
                "version = 1\n[[configuration]]\nid = \"up\"\nname = \"Up\"\ntype = \"service\"\n\
                 [configuration.service]\nservice = \"{KIND}\"\naction = \"start\"\n\
                 resources = [\"workers/1\"]\n\
                 [[configuration]]\nid = \"api\"\nname = \"API\"\ntype = \"custom\"\n\
                 program = \"api\"\nbefore = [\"up\"]\n"
            ),
        )
        .unwrap();
        let mut ide = Ide::new(crate::IdeOptions::new(ConfigPaths::at(
            dir.path().join("config"),
        )));
        let control = ide.register_synthetic_service();
        ide.open_workspace(&root).unwrap();
        ide.set_workspace_trust(true).unwrap();
        let farm = ide.connect_synthetic_service("Farm");
        for class in ServiceClass::ALL {
            ide.service_allow_for_test(farm, class);
        }
        for id in ["up", "api"] {
            let why = ide
                .start_run_configuration_held(
                    id,
                    RunMode::Run,
                    ide_process::Holder::AgentSession(1),
                )
                .unwrap_err();
            assert!(why.contains("only you"), "{id}: {why}");
        }
        ide.poll(Instant::now());
        assert!(control.invocations.lock().unwrap().is_empty());
        ide.start_run_configuration("up", RunMode::Run).unwrap();
    }
}
