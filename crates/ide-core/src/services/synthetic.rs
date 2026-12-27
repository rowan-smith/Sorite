//! A service that exists only in memory, for tests, screenshots and
//! measurements: groups of items, one of them as large as wanted, with
//! statuses that change, actions, and every way to misbehave a test needs.
//! Compiled with the `testing` feature only.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use ide_contracts::services::{
    CallProgram, CallSecrets, ChangeSink, ConnectionContext, ConnectionInfo, ExecEnd, ExecRequest,
    LineSink, OpenedFile, OperationSink, RunBegun, SampleSink, ServiceFile, ServiceProvider,
};
use ide_contracts::{
    ActionNeeds, ActionPlacement, CallContext, Cell, ChildrenPage, ChildrenRequest,
    ConnectionFieldKind, ContractError, Detail, DetailField, DetailSection, LineLevel, MetricUnit,
    NodeId, OperationEnd, ProgramCall, QualifiedId, ResourceNode, RunFieldKind, RunPlan,
    RunRequest, Sample, ServiceAction, ServiceChange, ServiceClass, ServiceCommand,
    ServiceConnectionField, ServiceConnectionKind, ServiceFacet, ServiceFacetValue,
    ServiceFileKind, ServiceKindDescriptor, ServiceMetric, ServiceProgram, ServiceResourceKind,
    ServiceRunField, ServiceRunType, ServiceStream, Status, TerminalPlan, Tone,
};

/// The kind the synthetic service is registered under.
pub const KIND: &str = "sorite.example/farm";
/// Items under the `jobs` group unless a test wants more.
pub const JOBS: u64 = 60;

/// What a person filled in, and the plan they agreed to.
pub type Filled = (BTreeMap<String, String>, Option<String>);

/// How the service behaves, changed by tests while it runs.
#[derive(Debug, Default)]
pub struct Control {
    /// Items in the `jobs` group (0 means [`JOBS`]).
    pub jobs: AtomicU64,
    /// Where the service is now, when not in memory.
    pub endpoint: Mutex<Option<String>>,
    /// It cannot say where it is.
    pub nowhere: AtomicBool,
    /// Which service answers, when it says so.
    pub identity: Mutex<Option<String>>,
    /// The workspace file the first worker is described by.
    pub file: Mutex<Option<String>>,
    /// Use every workspace file while a detail is read, and what came of it.
    pub open_files: AtomicBool,
    pub opened: Mutex<Vec<(ServiceFile, Result<OpenedFile, ContractError>)>>,
    /// What was filled in for each operation, and the plan it was given.
    pub inputs: Mutex<Vec<Filled>>,
    /// What `clean` would really do.
    pub needs: Mutex<ActionNeeds>,
    /// The endpoint and the secret `token` each connection was made with.
    pub reached: Mutex<Vec<(String, Option<String>)>>,
    /// The secrets a call got, kept beyond it as a bad provider would.
    pub kept_secrets: Mutex<Option<CallSecrets>>,
    /// Run this while the next detail is read, and how that went.
    pub exec: Mutex<Option<ExecRequest>>,
    pub exec_end: Mutex<Option<Result<ExecEnd, ContractError>>>,
    /// Run before `exec` in the same call, and how each ended.
    pub exec_first: Mutex<Vec<ExecRequest>>,
    pub exec_ends: Mutex<Vec<Result<ExecEnd, ContractError>>>,
    /// The program a call got, kept beyond it as a bad provider would.
    pub kept_program: Mutex<Option<CallProgram>>,
    /// The command a terminal or a run asks for, when not the usual one.
    pub command: Mutex<Option<ProgramCall>>,
    /// Why a run can do more than usual.
    pub elevated: Mutex<Option<String>>,
    /// The whole plan of a run instead, with `{mark}` for its mark.
    pub plan: Mutex<Option<RunPlan>>,
    /// The runs that were begun: their marks, and what was agreed.
    pub begun: Mutex<Vec<(String, Option<String>)>>,
    /// How beginning a run ends, when not well.
    pub begin_end: Mutex<Option<Result<RunBegun, ContractError>>>,
    /// Beginning a run takes until it is cancelled.
    pub begin_stays: AtomicBool,
    /// What the provider was asked to start.
    pub planned: Mutex<Vec<RunRequest>>,
    /// The marks whose resources were asked to be removed, and which.
    pub cleaned: Mutex<Vec<(String, Vec<String>)>>,
    /// Things made by runs are well.
    pub well: AtomicBool,
    /// They are broken.
    pub ill: AtomicBool,
    /// Items that were removed.
    pub removed: Mutex<BTreeSet<String>>,
    /// Items that are stopped.
    pub stopped: Mutex<BTreeSet<String>>,
    /// Refuse to connect.
    pub unreachable: AtomicBool,
    /// Fail every read of children.
    pub broken: AtomicBool,
    /// Do not follow changes.
    pub unwatched: AtomicBool,
    /// Panic instead of answering the next detail.
    pub panics: AtomicBool,
    /// Do not look at cancellation while held.
    pub deaf: AtomicBool,
    /// How the next operation ends, when not as asked.
    pub outcome: Mutex<Option<Result<OperationEnd, ContractError>>>,
    /// Lines a new stream writes at once, after its usual start.
    pub flood: AtomicU64,
    /// Streams and samplers that were started.
    pub stream_calls: AtomicU64,
    pub sample_calls: AtomicU64,
    streams: Mutex<BTreeMap<u64, LineSink>>,
    samplers: Mutex<BTreeMap<u64, (Vec<NodeId>, SampleSink)>>,
    follows: AtomicU64,
    rounds: AtomicU64,
    /// Reads and operations wait while held.
    held: Mutex<bool>,
    released: Condvar,
    changes: Mutex<BTreeMap<u64, ChangeSink>>,
    pub children_calls: AtomicU64,
    pub nodes_calls: AtomicU64,
    pub detail_calls: AtomicU64,
    pub invocations: Mutex<Vec<(String, Vec<String>)>>,
    pub most_at_once: AtomicU64,
    now: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Control {
    /// Make every call wait until [`Self::release`].
    pub fn hold(&self) {
        *lock(&self.held) = true;
    }

    pub fn release(&self) {
        *lock(&self.held) = false;
        self.released.notify_all();
    }

    /// Say that something changed, to every watch.
    pub fn report(&self, change: &ServiceChange) {
        for sink in lock(&self.changes).values() {
            sink.report(change.clone());
        }
    }

    /// Write a line to every open stream.
    pub fn write(&self, text: &str) {
        for sink in lock(&self.streams).values() {
            sink.push(LineLevel::Normal, None, text);
        }
    }

    pub fn open_streams(&self) -> usize {
        lock(&self.streams).len()
    }

    /// One round of measurements from every sampler.
    pub fn measure(&self) {
        let round = self.rounds.fetch_add(1, Ordering::SeqCst) as f64;
        for (nodes, sink) in lock(&self.samplers).values() {
            sink.report(nodes.iter().flat_map(|node| {
                let sample = |metric: &str, value| Sample {
                    node: node.clone(),
                    metric: metric.into(),
                    value,
                };
                [
                    sample("load", 45.0 + 30.0 * (round / 7.0).sin()),
                    sample("memory", (180.0 + round) * 1024.0 * 1024.0),
                ]
            }));
        }
    }

    pub fn samplers(&self) -> usize {
        lock(&self.samplers).len()
    }

    pub fn watches(&self) -> usize {
        lock(&self.changes).len()
    }

    /// Stop or start an item and say so.
    pub fn set_stopped(&self, id: &str, stopped: bool) {
        if stopped {
            lock(&self.stopped).insert(id.to_owned());
        } else {
            lock(&self.stopped).remove(id);
        }
        self.report(&ServiceChange::Nodes {
            ids: vec![NodeId::parse(id).expect("an id of this service")],
        });
    }

    fn wait(&self, cx: &CallContext) -> Result<(), ContractError> {
        let mut held = lock(&self.held);
        while *held {
            if cx.cancel().is_cancelled() && !self.deaf.load(Ordering::SeqCst) {
                return Err(ContractError::Cancelled);
            }
            held = self
                .released
                .wait_timeout(held, Duration::from_millis(5))
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        Ok(())
    }
}

/// Counts a call while it runs.
struct Counted<'a>(&'a Control);

impl<'a> Counted<'a> {
    fn new(c: &'a Control) -> Self {
        let now = c.now.fetch_add(1, Ordering::SeqCst) + 1;
        c.most_at_once.fetch_max(now, Ordering::SeqCst);
        Self(c)
    }
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.now.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Debug)]
pub struct Synthetic(pub Arc<Control>);

fn id(text: &str) -> NodeId {
    NodeId::parse(text).expect("ids of this service are valid")
}

const GROUPS: [(&str, &str, u64); 3] = [
    ("workers", "Workers", 4),
    ("stores", "Stores", 3),
    ("jobs", "Jobs", JOBS),
];
const NAMES: [&str; 4] = ["mailer", "indexer", "thumbnails", "billing-export"];

impl Synthetic {
    fn count(&self, group: &str) -> u64 {
        match self.0.jobs.load(Ordering::SeqCst) {
            n if n > 0 && group == "jobs" => n,
            _ => GROUPS
                .iter()
                .find(|(g, ..)| *g == group)
                .map_or(0, |(.., n)| *n),
        }
    }

    fn node(&self, text: &str) -> Option<ResourceNode> {
        let plain = |kind: &str, label: String| ResourceNode {
            id: id(text),
            kind: kind.into(),
            label,
            description: None,
            status: None,
            cells: Vec::new(),
            has_children: false,
            file: None,
        };
        if let Some((_, label, _)) = GROUPS.iter().find(|(g, ..)| *g == text) {
            return Some(ResourceNode {
                cells: vec![Cell::Number(self.count(text) as f64)],
                has_children: true,
                ..plain("group", (*label).into())
            });
        }
        if let Some(mark) = text.strip_prefix("made/") {
            let tone = if self.0.ill.load(Ordering::SeqCst) {
                ("Broken", Tone::Error)
            } else if self.0.well.load(Ordering::SeqCst) {
                ("Running", Tone::Success)
            } else {
                ("Starting", Tone::Busy)
            };
            return (!lock(&self.0.removed).contains(text)).then(|| ResourceNode {
                description: Some(mark.to_owned()),
                status: Some(Status {
                    label: tone.0.into(),
                    tone: tone.1,
                }),
                ..plain("worker", "temporary worker".into())
            });
        }
        let (group, n) = text.split_once('/')?;
        let n: u64 = n.parse().ok().filter(|n| *n < self.count(group))?;
        if lock(&self.0.removed).contains(text) {
            return None;
        }
        let stopped = lock(&self.0.stopped).contains(text);
        let status = |label: &str, tone| {
            Some(Status {
                label: label.into(),
                tone,
            })
        };
        Some(match group {
            "workers" => ResourceNode {
                description: Some(format!("queue-{}", n + 1)),
                status: if stopped {
                    status("Stopped", Tone::Neutral)
                } else if n == 3 {
                    status("Restarting", Tone::Warning)
                } else {
                    status("Running", Tone::Success)
                },
                cells: vec![Cell::Badge(format!("{} jobs", (n + 1) * 7))],
                file: lock(&self.0.file).clone().filter(|_| n == 0),
                ..plain("worker", NAMES[n as usize].into())
            },
            "stores" => ResourceNode {
                description: Some(format!("{} MB", (n + 2) * 128)),
                ..plain("store", format!("store-{}", n + 1))
            },
            _ => ResourceNode {
                status: if stopped {
                    status("Cancelled", Tone::Neutral)
                } else {
                    match n % 5 {
                        0 => status("Failed", Tone::Error),
                        1 => status("Running", Tone::Busy),
                        _ => status("Done", Tone::Success),
                    }
                },
                ..plain("job", format!("job {n:05}"))
            },
        })
    }
}

impl ServiceProvider for Synthetic {
    fn endpoint(&self, _: &CallContext, to: &ConnectionContext) -> Result<String, ContractError> {
        if self.0.nowhere.load(Ordering::SeqCst) {
            return Err(ContractError::Unsupported);
        }
        if let Some(at) = &*lock(&self.0.endpoint) {
            return Ok(at.clone());
        }
        Ok(to
            .settings
            .get("address")
            .map_or_else(|| "the memory of Sorite".into(), Clone::clone))
    }

    fn identity(
        &self,
        _: &CallContext,
        _: &ConnectionContext,
    ) -> Result<Option<String>, ContractError> {
        Ok(lock(&self.0.identity).clone())
    }

    fn needs(
        &self,
        _: &CallContext,
        _: &ConnectionContext,
        _: &str,
        _: &[NodeId],
    ) -> Result<ActionNeeds, ContractError> {
        Ok(lock(&self.0.needs).clone())
    }

    fn test_connection(
        &self,
        cx: &CallContext,
        to: &ConnectionContext,
    ) -> Result<ConnectionInfo, ContractError> {
        lock(&self.0.reached).push((to.endpoint.to_string(), to.secrets.get("token")));
        *lock(&self.0.kept_secrets) = Some(to.secrets.clone());
        self.0.wait(cx)?;
        if self.0.unreachable.load(Ordering::SeqCst) {
            return Err(ContractError::Unavailable {
                reason: "nothing answers at this address".into(),
            });
        }
        Ok(ConnectionInfo {
            summary: "Example farm 4.2".into(),
        })
    }

    fn children(
        &self,
        cx: &CallContext,
        _: &ConnectionContext,
        request: &ChildrenRequest,
    ) -> Result<ChildrenPage, ContractError> {
        self.0.children_calls.fetch_add(1, Ordering::SeqCst);
        let _counted = Counted::new(&self.0);
        self.0.wait(cx)?;
        if self.0.broken.load(Ordering::SeqCst) {
            return Err(ContractError::Failed {
                reason: "the service answered with an error".into(),
            });
        }
        let Some(parent) = &request.parent else {
            return Ok(ChildrenPage {
                nodes: GROUPS.iter().filter_map(|(g, ..)| self.node(g)).collect(),
                next: None,
                total: Some(3),
            });
        };
        let text = request.filter.text.to_lowercase();
        let status = request.filter.facets.get("status");
        let keep = |n: &ResourceNode| {
            (text.is_empty() || n.label.to_lowercase().contains(&text))
                && status.is_none_or(|s| {
                    n.status
                        .as_ref()
                        .is_some_and(|x| x.label.eq_ignore_ascii_case(s))
                })
        };
        let from: u64 = match &request.page {
            Some(p) => p
                .parse()
                .map_err(|_| ContractError::invalid("page", "not from this service"))?,
            None => 0,
        };
        let count = self.count(parent.as_str());
        let mut nodes = Vec::new();
        let mut at = from;
        while at < count && nodes.len() < 500 {
            nodes.extend(self.node(&format!("{parent}/{at}")).filter(|n| keep(n)));
            at += 1;
        }
        Ok(ChildrenPage {
            nodes,
            next: (at < count).then(|| at.to_string()),
            total: request.filter.is_empty().then_some(count),
        })
    }

    fn nodes(
        &self,
        cx: &CallContext,
        _: &ConnectionContext,
        ids: &[NodeId],
    ) -> Result<Vec<ResourceNode>, ContractError> {
        self.0.nodes_calls.fetch_add(1, Ordering::SeqCst);
        let _counted = Counted::new(&self.0);
        self.0.wait(cx)?;
        Ok(ids.iter().filter_map(|i| self.node(i.as_str())).collect())
    }

    fn detail(
        &self,
        cx: &CallContext,
        to: &ConnectionContext,
        node: &NodeId,
    ) -> Result<Detail, ContractError> {
        if let Some(request) = lock(&self.0.exec).take() {
            for first in std::mem::take(&mut *lock(&self.0.exec_first)) {
                let end = to.program.run(first);
                lock(&self.0.exec_ends).push(end);
            }
            *lock(&self.0.kept_program) = Some(to.program.clone());
            let end = to.program.run(request);
            *lock(&self.0.exec_end) = Some(end);
        }
        if self.0.open_files.load(Ordering::SeqCst) {
            for file in to.files.list().iter() {
                let opened = to.files.open(&file.id);
                lock(&self.0.opened).push((file.clone(), opened));
            }
        }
        self.0.detail_calls.fetch_add(1, Ordering::SeqCst);
        let _counted = Counted::new(&self.0);
        self.0.wait(cx)?;
        assert!(
            !self.0.panics.swap(false, Ordering::SeqCst),
            "asked to panic by a test"
        );
        let n = self.node(node.as_str()).ok_or(ContractError::Stale)?;
        let field = |key: &str, value: &str, sensitive| DetailField {
            key: key.into(),
            value: value.into(),
            sensitive,
        };
        Ok(Detail {
            title: n.label.clone(),
            sections: vec![
                DetailSection::Fields {
                    title: "Overview".into(),
                    rows: vec![
                        field("Name", &n.label, false),
                        field(
                            "Status",
                            n.status.as_ref().map_or("None", |s| &s.label),
                            false,
                        ),
                        field("Started", "2026-12-25 08:30", false),
                        field("Access key", "example-only-key", true),
                    ],
                },
                DetailSection::Table {
                    title: "Queues".into(),
                    columns: vec!["Queue".into(), "Waiting".into(), "Done".into()],
                    rows: (1..=3)
                        .map(|i| {
                            vec![
                                Cell::Text(format!("queue-{i}")),
                                Cell::Number(f64::from(i * 4)),
                                Cell::Number(f64::from(i * 120)),
                            ]
                        })
                        .collect(),
                },
                DetailSection::Markdown {
                    title: "Notes".into(),
                    text: "Sends **outgoing mail** in batches.\n\n- Retries three times\n- Keeps \
                           failed jobs for `7 days`\n"
                        .into(),
                },
                DetailSection::Text {
                    title: "Definition".into(),
                    text: "worker: mailer\nreplicas: 2\nqueues:\n  - queue-1\n".into(),
                },
            ],
            truncated: false,
        })
    }

    fn invoke(
        &self,
        cx: &CallContext,
        to: &ConnectionContext,
        action: &str,
        nodes: &[NodeId],
        progress: &OperationSink,
    ) -> Result<OperationEnd, ContractError> {
        let _counted = Counted::new(&self.0);
        let names: Vec<String> = nodes.iter().map(|n| n.as_str().to_owned()).collect();
        lock(&self.0.invocations).push((action.to_owned(), names.clone()));
        lock(&self.0.inputs).push(((*to.input).clone(), to.agreed.as_deref().map(str::to_owned)));
        progress.progress(Some(0.5), "Half way");
        if self.0.wait(cx).is_err() {
            return Ok(OperationEnd::CancelRequested);
        }
        if let Some(outcome) = lock(&self.0.outcome).take() {
            return outcome;
        }
        for name in &names {
            match action {
                "stop" => self.0.set_stopped(name, true),
                "start" => self.0.set_stopped(name, false),
                "remove" => {
                    lock(&self.0.removed).insert(name.clone());
                }
                _ => {}
            }
        }
        Ok(OperationEnd::Completed {
            message: String::new(),
        })
    }

    fn watch(
        &self,
        cx: &CallContext,
        to: &ConnectionContext,
        changes: &ChangeSink,
    ) -> Result<(), ContractError> {
        if self.0.unwatched.load(Ordering::SeqCst) {
            return Err(ContractError::Unsupported);
        }
        lock(&self.0.changes).insert(to.connection.0, changes.clone());
        until_cancelled(cx);
        lock(&self.0.changes).remove(&to.connection.0);
        Ok(())
    }

    /// `log` starts with some lines and goes on; `history` ends.
    fn stream(
        &self,
        cx: &CallContext,
        _: &ConnectionContext,
        node: &NodeId,
        stream: &str,
        lines: &LineSink,
    ) -> Result<(), ContractError> {
        self.0.stream_calls.fetch_add(1, Ordering::SeqCst);
        if self.0.broken.load(Ordering::SeqCst) {
            return Err(ContractError::Failed {
                reason: "the log could not be opened".into(),
            });
        }
        // 2026-12-25 08:30:00 UTC.
        let start = std::time::UNIX_EPOCH + Duration::from_secs(1_798_187_400);
        for i in 0..40u64 {
            let at = Some(start + Duration::from_millis(i * 1370));
            if stream == "log" && i % 13 == 9 {
                let text = format!("could not reach queue-{}, trying again", i % 4);
                lines.push(LineLevel::Error, at, &text);
            } else {
                let text = format!(
                    "{node}: handled job {:05} in {} ms",
                    700 + i,
                    12 + i * 7 % 40
                );
                lines.push(LineLevel::Normal, at, &text);
            }
        }
        if stream != "log" {
            return Ok(());
        }
        for i in 0..self.0.flood.load(Ordering::SeqCst) {
            lines.push(LineLevel::Normal, None, &format!("flood line {i:06}"));
        }
        let number = self.0.follows.fetch_add(1, Ordering::SeqCst);
        lock(&self.0.streams).insert(number, lines.clone());
        until_cancelled(cx);
        lock(&self.0.streams).remove(&number);
        let _ = self.0.wait(cx);
        Ok(())
    }

    fn terminal(
        &self,
        _: &CallContext,
        _: &ConnectionContext,
        _: &str,
        node: &NodeId,
    ) -> Result<TerminalPlan, ContractError> {
        let call = lock(&self.0.command).clone().unwrap_or_else(|| {
            let inside = format!("out:{node} $ ");
            ProgramCall::new("console", [inside.as_str(), "sleep:600000"])
        });
        Ok(TerminalPlan { call })
    }

    fn plan_run(
        &self,
        _: &CallContext,
        _: &ConnectionContext,
        request: &RunRequest,
    ) -> Result<RunPlan, ContractError> {
        lock(&self.0.planned).push(request.clone());
        if let Some(mut plan) = lock(&self.0.plan).clone() {
            for arg in &mut plan.call.args {
                *arg = arg.replace("{mark}", &request.mark);
            }
            return Ok(plan);
        }
        let call = lock(&self.0.command).clone().unwrap_or_else(|| {
            let queue = request.settings.get("queue").map_or("", String::as_str);
            let up = format!("out:worker for {queue} is up ({})", request.mark);
            ProgramCall::new("run", [up.as_str(), "sleep:600000"])
        });
        Ok(RunPlan {
            elevated: lock(&self.0.elevated).clone(),
            ..RunPlan::new(call)
        })
    }

    fn begin_run(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
        request: &RunRequest,
        _: &OperationSink,
    ) -> Result<RunBegun, ContractError> {
        let agreed = connection.agreed.as_deref().map(str::to_owned);
        lock(&self.0.begun).push((request.mark.clone(), agreed));
        if self.0.begin_stays.load(Ordering::SeqCst) {
            until_cancelled(cx);
            return Err(ContractError::Cancelled);
        }
        let end = lock(&self.0.begin_end).clone();
        end.unwrap_or_else(|| {
            Ok(RunBegun {
                end: OperationEnd::Completed {
                    message: "Ready".into(),
                },
                about: Vec::new(),
            })
        })
    }

    fn created_by(
        &self,
        _: &CallContext,
        _: &ConnectionContext,
        mark: &str,
    ) -> Result<Vec<ResourceNode>, ContractError> {
        Ok(self.node(&format!("made/{mark}")).into_iter().collect())
    }

    fn clean_up(
        &self,
        _: &CallContext,
        _: &ConnectionContext,
        mark: &str,
        nodes: &[NodeId],
    ) -> Result<OperationEnd, ContractError> {
        let names: Vec<String> = nodes.iter().map(|n| n.as_str().to_owned()).collect();
        lock(&self.0.cleaned).push((mark.to_owned(), names.clone()));
        if let Some(outcome) = lock(&self.0.outcome).take() {
            return outcome;
        }
        lock(&self.0.removed).extend(names);
        Ok(OperationEnd::Completed {
            message: "Removed".into(),
        })
    }

    fn sample(
        &self,
        cx: &CallContext,
        _: &ConnectionContext,
        nodes: &[NodeId],
        samples: &SampleSink,
    ) -> Result<(), ContractError> {
        self.0.sample_calls.fetch_add(1, Ordering::SeqCst);
        let number = self.0.follows.fetch_add(1, Ordering::SeqCst);
        lock(&self.0.samplers).insert(number, (nodes.to_vec(), samples.clone()));
        until_cancelled(cx);
        lock(&self.0.samplers).remove(&number);
        Ok(())
    }
}

/// What the program of this service does: `ide-fake-proc script`, whose
/// steps are the arguments.
const SCRIPT: [&str; 2] = ["script", "out:at {endpoint}"];

/// Wait until `cx` is cancelled.
fn until_cancelled(cx: &CallContext) {
    let (done, ended) = std::sync::mpsc::channel::<()>();
    cx.cancel().on_cancel(move || drop(done));
    let _ = ended.recv();
}

/// What the synthetic service declares, as a manifest would.
pub fn descriptor() -> ServiceKindDescriptor {
    let kind = |id: &str, title: &str, icon: &str| ServiceResourceKind {
        id: id.into(),
        title: title.into(),
        icon: Some(icon.into()),
    };
    let action = |id: &str, title: &str, icon: &str, class, max_nodes| ServiceAction {
        id: id.into(),
        title: title.into(),
        icon: Some(icon.into()),
        kinds: vec!["worker".into(), "job".into()],
        classes: vec![class],
        may_need: Vec::new(),
        placement: vec![ActionPlacement::Toolbar, ActionPlacement::ContextMenu],
        confirm: None,
        max_nodes,
        terminal: false,
        fields: Vec::new(),
        plans: false,
    };
    let field = |id: &str, title: &str, kind, required| ServiceConnectionField {
        id: id.into(),
        title: title.into(),
        kind,
        values: Vec::new(),
        required,
        hint: (id == "address").then(|| "For example farm.example:7000".into()),
    };
    let run_field = |id: &str, title: &str, kind, hint: &str| ServiceRunField {
        id: id.into(),
        title: title.into(),
        kind,
        values: Vec::new(),
        required: false,
        hint: Some(hint.into()),
    };
    let command = |id: &str, class| ServiceCommand {
        id: id.into(),
        words: vec![format!("out:{id}")],
        classes: vec![class],
        refuse: vec!["--at".into(), "-A".into()],
        local: false,
        tool: None,
        then: Vec::new(),
        signs_in: false,
        own_settings: false,
        ends_options: false,
    };
    ServiceKindDescriptor {
        program: Some(ServiceProgram {
            tool: "git".into(),
            endpoint_args: SCRIPT.map(str::to_owned).to_vec(),
            settings_args: Vec::new(),
            refuse_env: vec!["FARM_*".into()],
            tools: Vec::new(),
            commands: vec![
                command("look", ServiceClass::Inspect),
                command("change", ServiceClass::Operate),
                command("console", ServiceClass::Execute),
                command("run", ServiceClass::Execute),
            ],
        }),
        run_types: vec![ServiceRunType {
            id: "worker".into(),
            title: "Temporary worker".into(),
            classes: vec![ServiceClass::Operate, ServiceClass::Execute],
            fields: vec![
                ServiceRunField {
                    required: true,
                    ..run_field("queue", "Queue", RunFieldKind::Text, "For example queue-1")
                },
                ServiceRunField {
                    values: ["small", "large"]
                        .into_iter()
                        .map(|v| ServiceFacetValue {
                            id: v.into(),
                            title: format!("{}{}", v[..1].to_uppercase(), &v[1..]),
                        })
                        .collect(),
                    ..run_field("size", "Size", RunFieldKind::Choice, "Small")
                },
                run_field("retry", "Retry failed jobs", RunFieldKind::Flag, "No"),
                run_field(
                    "definition",
                    "Definition",
                    RunFieldKind::Path,
                    "A file in the folder",
                ),
                run_field("labels", "Labels", RunFieldKind::Lines, "One on each line"),
            ],
        }],
        access_note: Some(
            "Somebody who can use the farm can read the files its workers can read.".into(),
        ),
        id: QualifiedId::parse(KIND).expect("valid"),
        title: "Example farm".into(),
        icon: None,
        connection_kinds: vec![
            ServiceConnectionKind {
                id: "local".into(),
                title: "This computer".into(),
                fields: Vec::new(),
                remote: false,
            },
            ServiceConnectionKind {
                id: "address".into(),
                title: "An address".into(),
                fields: vec![
                    field("address", "Address", ConnectionFieldKind::Text, true),
                    ServiceConnectionField {
                        values: ["plain", "sealed"]
                            .into_iter()
                            .map(|v| ServiceFacetValue {
                                id: v.into(),
                                title: format!("{}{}", v[..1].to_uppercase(), &v[1..]),
                            })
                            .collect(),
                        ..field("transport", "Transport", ConnectionFieldKind::Choice, false)
                    },
                    field("token", "Token", ConnectionFieldKind::Secret, false),
                ],
                remote: false,
            },
            ServiceConnectionKind {
                id: "elsewhere".into(),
                title: "Another computer".into(),
                fields: Vec::new(),
                remote: true,
            },
        ],
        resource_kinds: vec![
            kind("group", "Group", "folder"),
            kind("worker", "Worker", "gear"),
            kind("store", "Store", "list"),
            kind("job", "Job", "play"),
        ],
        actions: vec![
            action("start", "Start", "play", ServiceClass::Operate, 20),
            ServiceAction {
                placement: vec![
                    ActionPlacement::Toolbar,
                    ActionPlacement::ContextMenu,
                    ActionPlacement::Inline,
                ],
                ..action("stop", "Stop", "stop", ServiceClass::Operate, 20)
            },
            ServiceAction {
                confirm: Some("Its history goes too. This cannot be undone.".into()),
                ..action("remove", "Remove", "close", ServiceClass::Destroy, 5)
            },
            ServiceAction {
                placement: Vec::new(),
                may_need: vec![ServiceClass::Destroy, ServiceClass::Execute],
                ..action("clean", "Clean Up", "refresh", ServiceClass::Operate, 5)
            },
            ServiceAction {
                kinds: vec!["worker".into()],
                placement: vec![ActionPlacement::ContextMenu],
                fields: vec![ServiceRunField {
                    required: true,
                    ..run_field("count", "Workers", RunFieldKind::Number, "For example 3")
                }],
                ..action("scale", "Scale", "list", ServiceClass::Operate, 1)
            },
            ServiceAction {
                kinds: vec!["worker".into()],
                terminal: true,
                ..action(
                    "terminal",
                    "Open Terminal",
                    "terminal",
                    ServiceClass::Execute,
                    1,
                )
            },
        ],
        files: vec![ServiceFileKind {
            id: "farm".into(),
            title: "Farm file".into(),
            names: vec!["farm.plan".into(), "farm.txt".into()],
            every: Vec::new(),
            with: vec!["farm.local.plan".into()],
            with_field: Some("more".into()),
            fields: vec![
                run_field(
                    "more",
                    "Other files",
                    RunFieldKind::Files,
                    "One on each line",
                ),
                run_field("season", "Season", RunFieldKind::Text, "For example spring"),
            ],
        }],
        facets: vec![ServiceFacet {
            id: "status".into(),
            title: "Status".into(),
            values: ["running", "done", "failed"]
                .into_iter()
                .map(|v| ServiceFacetValue {
                    id: v.into(),
                    title: format!("{}{}", v[..1].to_uppercase(), &v[1..]),
                })
                .collect(),
        }],
        filters_text: true,
        sign_ins: None,
        streams: vec![
            ServiceStream {
                id: "log".into(),
                title: "Log".into(),
                kinds: vec!["worker".into(), "job".into()],
            },
            ServiceStream {
                id: "history".into(),
                title: "History".into(),
                kinds: vec!["worker".into()],
            },
        ],
        metrics: vec![
            ServiceMetric {
                id: "load".into(),
                title: "Processor".into(),
                unit: MetricUnit::Percent,
                kinds: vec!["worker".into()],
            },
            ServiceMetric {
                id: "memory".into(),
                title: "Memory".into(),
                unit: MetricUnit::Bytes,
                kinds: vec!["worker".into()],
            },
        ],
    }
}

impl crate::Ide {
    /// Register the synthetic service and return what controls it.
    pub fn register_synthetic_service(&mut self) -> Arc<Control> {
        let control = Arc::new(Control::default());
        self.register_service_provider(KIND, Arc::new(Synthetic(Arc::clone(&control))));
        self.register_service_kind(descriptor())
            .expect("the descriptor is valid");
        control
    }

    /// Turn the extensions off whose services this build contains, for
    /// tests of what is there without any.
    pub fn turn_off_bundled_services(&mut self) {
        let bundled: Vec<String> = self
            .extensions()
            .records()
            .iter()
            .filter(|r| {
                let declares = |m: &ide_extensions::Manifest| !m.contributes.services.is_empty();
                r.manifest.as_ref().is_some_and(declares)
            })
            .map(|r| r.id.clone())
            .collect();
        for id in bundled {
            self.set_extension_enabled(&id, false)
                .expect("a bundled extension can be turned off");
        }
    }

    /// Add a connection to the synthetic service that may be read.
    pub fn connect_synthetic_service(&mut self, name: &str) -> ide_contracts::ServiceConnectionId {
        let id = self
            .add_service_connection(KIND, "local", name, BTreeMap::new())
            .expect("the kind is registered");
        self.service_allow_for_test(id, ServiceClass::Inspect);
        id
    }
}
