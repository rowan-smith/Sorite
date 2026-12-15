//! The resource monitor (Phase 3 030, ADR 0087).
//!
//! What Sorite and the processes it started use, attributed to the part of
//! Sorite that owns them, with each control going through that owner.
//!
//! - **No second accounting.** Processes are read from the operating
//!   system ([`crate::metrics::sample_tree`]) and attributed with what the
//!   owners already keep: the supervisors' live lists (owner and
//!   operation of every process they started), the language services'
//!   statuses, the terminals' shells. Work inside the Sorite process
//!   (extensions, version control, AI, managed toolchains) is reported
//!   from the counters the registries already keep; its CPU and memory are
//!   part of the Sorite process and are not split further.
//! - **Whole trees.** A process is attributed to the nearest ancestor an
//!   owner knows, so a build's compilers, a debugger's debuggee and a
//!   shell's commands count with the task, session or terminal that
//!   started them. A child nobody claims is shown as its own row under
//!   "Other processes", never hidden.
//! - **No double counting.** Memory is summed as PSS (shared pages divided
//!   among the processes sharing them) and private (unique) memory; RSS is
//!   shown only for a single process, because a sum of RSS counts every
//!   shared page once per process. A measure the system does not give is
//!   `None` ("unavailable"), never zero.
//! - **Owner-mediated controls.** A row's actions are owner operations
//!   (restart or unload a language service, cancel a task or package
//!   operation, stop a debug session, close a terminal). Nothing here
//!   signals a process id.
//! - **No sampling while hidden.** The sampler is a worker thread that
//!   exists only while the view is shown, or while the person has turned
//!   on `resources.sample_when_hidden`; it reads at most
//!   [`MAX_PROCESSES`] processes every [`SAMPLE_INTERVAL`], and measures
//!   its own cost.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use ide_languages::lsp::{ServiceKey, ServiceState};

use super::Ide;
use crate::invalidations::Invalidation;
use crate::metrics::{self, CPU_TICKS_PER_SECOND, ProcessSample};
use crate::subsystem::{Cx, Subsystem};
use crate::tasks::RunId;
use crate::terminals::TerminalId;

/// Time between samples while sampling.
pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
/// Most processes read per sample; the snapshot says when more exist.
pub const MAX_PROCESSES: usize = 512;
/// Most rows of in-process work (one per extension origin and so on).
pub const MAX_IN_PROCESS_ROWS: usize = 64;
/// Disk use is read on the first sample and then every this many samples.
pub const DISK_EVERY: u64 = 15;
/// Most directory entries one disk-use reading visits.
pub const MAX_DISK_ENTRIES: usize = 100_000;
/// Most ancestors followed when attributing a process.
const MAX_DEPTH: usize = 64;

/// What part of Sorite a row belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourceKind {
    /// The Sorite process itself (core and frontend).
    Sorite,
    LanguageService,
    Debugger,
    /// Tasks: builds, tests, runs.
    Task,
    Terminal,
    VersionControl,
    Dependencies,
    Packages,
    /// Toolchain discovery probes, downloads and installs.
    Toolchains,
    Artifacts,
    Requirements,
    Extension,
    Ai,
    /// A child process no owner claims.
    Other,
}

impl ResourceKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Sorite => "Sorite",
            Self::LanguageService => "Language services",
            Self::Debugger => "Debuggers",
            Self::Task => "Builds, tests and runs",
            Self::Terminal => "Terminals",
            Self::VersionControl => "Version control",
            Self::Dependencies => "Dependencies",
            Self::Packages => "Package operations",
            Self::Toolchains => "Toolchains",
            Self::Artifacts => "Artifact inspection",
            Self::Requirements => "Project requirements",
            Self::Extension => "Extensions",
            Self::Ai => "AI",
            Self::Other => "Other processes",
        }
    }
}

/// A control, carried out by the owner of the row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceAction {
    /// Stop and start the language service again.
    RestartLanguageService(ServiceKey),
    /// Stop the language service; it starts again when a file needs it.
    UnloadLanguageService(ServiceKey),
    CancelTask(RunId),
    StopDebugSession(u64),
    CloseTerminal(TerminalId),
    CancelPackageOperation(u64),
}

impl ResourceAction {
    pub fn title(&self) -> &'static str {
        match self {
            Self::RestartLanguageService(_) => "Restart",
            Self::UnloadLanguageService(_) => "Unload",
            Self::CancelTask(_) | Self::CancelPackageOperation(_) => "Cancel",
            Self::StopDebugSession(_) => "Stop",
            Self::CloseTerminal(_) => "Close",
        }
    }
}

/// A process an owner knows it started (the root of the tree it owns).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedProcess {
    pub pid: u32,
    pub kind: ResourceKind,
    /// Stable id of the owner (`lsp:<server>:<root>`, `task:<run>`): rows
    /// of the same owner are one row.
    pub owner: String,
    pub label: String,
    pub detail: String,
    pub facts: Vec<(String, String)>,
    pub actions: Vec<ResourceAction>,
}

/// Memory of a row. Each is `None` where unavailable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Memory {
    /// Proportional set size: sums without counting shared pages twice.
    pub pss_kib: Option<u64>,
    /// Pages no other process maps.
    pub private_kib: Option<u64>,
    /// Resident set, only for a row of one process (a sum would count
    /// shared pages once per process).
    pub rss_kib: Option<u64>,
}

/// One line of the monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceRow {
    pub id: String,
    pub kind: ResourceKind,
    pub label: String,
    pub detail: String,
    /// The processes counted, root first (at most 16 listed).
    pub pids: Vec<u32>,
    /// How many processes are counted (0 for in-process work).
    pub processes: usize,
    pub threads: Option<u64>,
    /// Percent of one CPU since the previous sample; `None` on the first
    /// sample, for in-process work and where unavailable.
    pub cpu_percent: Option<f64>,
    pub memory: Memory,
    pub facts: Vec<(String, String)>,
    pub actions: Vec<ResourceAction>,
}

/// Disk used by a store Sorite manages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskUse {
    pub label: String,
    pub path: PathBuf,
    /// `None` when the folder could not be read.
    pub bytes: Option<u64>,
    /// `false` when the walk stopped at [`MAX_DISK_ENTRIES`].
    pub complete: bool,
}

/// What sampling costs, measured by the sampler itself.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MonitorCost {
    /// Wall time of the last sample.
    pub last_sample: Duration,
    /// CPU time the sampler thread has used since it started (Linux), in
    /// milliseconds.
    pub cpu_ms: Option<u64>,
    /// Samples taken since the sampler started.
    pub samples: u64,
    /// Processes read by the last sample.
    pub processes_read: usize,
}

/// One sample of the process tree, attributed.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessSnapshot {
    pub taken: Instant,
    pub rows: Vec<ResourceRow>,
    /// Totals over every process read.
    pub total_cpu_percent: Option<f64>,
    pub total: Memory,
    pub processes: usize,
    /// More processes existed than [`MAX_PROCESSES`].
    pub truncated: bool,
    /// Why there are no per-process figures (other platforms).
    pub unavailable: Option<String>,
    pub disk: Vec<DiskUse>,
    pub cost: MonitorCost,
}

/// `[resources]` settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ResourceSettings {
    /// Keep sampling while the Resources view is hidden. Off by default:
    /// a hidden monitor takes no samples.
    pub sample_when_hidden: bool,
}

/// Why the monitor is or is not sampling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sampling {
    /// Hidden, and sampling while hidden is off: nothing runs.
    Off,
    /// The view is shown.
    Visible,
    /// The person turned on `resources.sample_when_hidden`.
    WhenHidden,
}

/// What the monitor shows.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceView {
    pub sampling: Sampling,
    /// The last sample, if any was taken (it may be old while `Off`).
    pub sample: Option<ProcessSnapshot>,
    /// Work inside the Sorite process, from the registries' counters:
    /// current whenever asked, with no CPU or memory of its own.
    pub in_process: Vec<ResourceRow>,
}

// ---------------------------------------------------------------------
// Attribution (pure; tested with synthetic trees)

/// CPU ticks seen per (pid, start), between samples.
pub type Ticks = HashMap<(u32, Option<u64>), u64>;

/// Attribute `samples` (the tree of `own`, root first) to `owned`. Returns
/// the rows and the ticks to compare with next time. `previous` and
/// `elapsed` give CPU; without them CPU is `None`.
pub fn attribute(
    own: u32,
    samples: &[ProcessSample],
    owned: &[OwnedProcess],
    previous: Option<(&Ticks, Duration)>,
) -> (Vec<ResourceRow>, Ticks) {
    let by_pid: HashMap<u32, &ProcessSample> = samples.iter().map(|s| (s.pid, s)).collect();
    let owner_of: HashMap<u32, usize> = owned.iter().enumerate().map(|(i, o)| (o.pid, i)).collect();
    let mut ticks = Ticks::new();
    let mut rows: Vec<ResourceRow> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut partial: HashMap<usize, Partial> = HashMap::new();

    for sample in samples {
        if let Some(t) = sample.cpu_ticks {
            ticks.insert((sample.pid, sample.start), t);
        }
        let row = row_for(own, sample, &by_pid, &owner_of);
        let key = match &row {
            Claim::Sorite => "sorite".to_owned(),
            Claim::Owned(i) => owned[*i].owner.clone(),
            Claim::Other(top) => format!("other:{top}"),
        };
        let at = *index.entry(key.clone()).or_insert_with(|| {
            rows.push(match &row {
                Claim::Sorite => ResourceRow {
                    id: key.clone(),
                    kind: ResourceKind::Sorite,
                    label: "Sorite".into(),
                    detail: "This process: the core, the frontend and work inside it".into(),
                    ..empty_row()
                },
                Claim::Owned(i) => {
                    let o = &owned[*i];
                    ResourceRow {
                        id: key.clone(),
                        kind: o.kind,
                        label: o.label.clone(),
                        detail: o.detail.clone(),
                        facts: o.facts.clone(),
                        actions: o.actions.clone(),
                        ..empty_row()
                    }
                }
                Claim::Other(top) => {
                    let name = by_pid.get(top).map_or("", |s| s.name.as_str());
                    ResourceRow {
                        id: key.clone(),
                        kind: ResourceKind::Other,
                        label: if name.is_empty() {
                            format!("Process {top}")
                        } else {
                            name.to_owned()
                        },
                        detail: "Started by Sorite; no part of Sorite claims it".into(),
                        ..empty_row()
                    }
                }
            });
            rows.len() - 1
        });
        let cpu = previous.and_then(|(before, elapsed)| {
            let now = sample.cpu_ticks?;
            // A process new since the last sample counts from its start.
            let then = before
                .get(&(sample.pid, sample.start))
                .copied()
                .unwrap_or(0);
            let secs = elapsed.as_secs_f64();
            (secs > 0.0).then(|| {
                now.saturating_sub(then) as f64 / CPU_TICKS_PER_SECOND as f64 / secs * 100.0
            })
        });
        partial
            .entry(at)
            .or_default()
            .add(sample, cpu, previous.is_some());
    }
    for (at, p) in partial {
        let row = &mut rows[at];
        row.processes = p.processes;
        row.pids = p.pids;
        row.threads = p.threads;
        row.cpu_percent = p.cpu;
        row.memory = Memory {
            pss_kib: p.pss,
            private_kib: p.private,
            rss_kib: if p.processes == 1 { p.rss } else { None },
        };
    }
    rows.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.label.cmp(&b.label)));
    (rows, ticks)
}

/// Sums of one row; a sum is `None` when any process lacks the measure
/// (a partial sum would read as the whole).
struct Partial {
    processes: usize,
    pids: Vec<u32>,
    threads: Option<u64>,
    cpu: Option<f64>,
    pss: Option<u64>,
    private: Option<u64>,
    rss: Option<u64>,
}

impl Default for Partial {
    fn default() -> Self {
        Self {
            processes: 0,
            pids: Vec::new(),
            threads: Some(0),
            cpu: Some(0.0),
            pss: Some(0),
            private: Some(0),
            rss: Some(0),
        }
    }
}

impl Partial {
    fn add(&mut self, s: &ProcessSample, cpu: Option<f64>, have_previous: bool) {
        self.processes += 1;
        if self.pids.len() < 16 {
            self.pids.push(s.pid);
        }
        fn sum<T: std::ops::Add<Output = T>>(a: Option<T>, b: Option<T>) -> Option<T> {
            Some(a? + b?)
        }
        self.threads = sum(self.threads, s.threads.map(u64::from));
        self.cpu = if have_previous {
            sum(self.cpu, cpu)
        } else {
            None
        };
        self.pss = sum(self.pss, s.pss_kib);
        self.private = sum(self.private, s.private_kib);
        self.rss = sum(self.rss, s.rss_kib);
    }
}

enum Claim {
    Sorite,
    Owned(usize),
    /// Nobody claims it: grouped under the child of Sorite it descends
    /// from.
    Other(u32),
}

fn row_for(
    own: u32,
    sample: &ProcessSample,
    by_pid: &HashMap<u32, &ProcessSample>,
    owner_of: &HashMap<u32, usize>,
) -> Claim {
    if sample.pid == own {
        return Claim::Sorite;
    }
    let mut pid = sample.pid;
    let mut top = sample.pid;
    for _ in 0..MAX_DEPTH {
        if let Some(i) = owner_of.get(&pid) {
            return Claim::Owned(*i);
        }
        match by_pid.get(&pid).and_then(|s| s.parent) {
            Some(parent) if parent == own => return Claim::Other(pid),
            Some(parent) if by_pid.contains_key(&parent) => {
                top = parent;
                pid = parent;
            }
            _ => break,
        }
    }
    Claim::Other(top)
}

fn empty_row() -> ResourceRow {
    ResourceRow {
        id: String::new(),
        kind: ResourceKind::Other,
        label: String::new(),
        detail: String::new(),
        pids: Vec::new(),
        processes: 0,
        threads: None,
        cpu_percent: None,
        memory: Memory::default(),
        facts: Vec::new(),
        actions: Vec::new(),
    }
}

/// Totals over every process: PSS and private memory sum correctly; RSS
/// does not, so it is left out.
fn totals(samples: &[ProcessSample], rows: &[ResourceRow]) -> (Memory, Option<f64>) {
    let mut pss = Some(0u64);
    let mut private = Some(0u64);
    for s in samples {
        pss = pss.zip(s.pss_kib).map(|(a, b)| a + b);
        private = private.zip(s.private_kib).map(|(a, b)| a + b);
    }
    let cpu = rows
        .iter()
        .try_fold(0.0, |acc, r| r.cpu_percent.map(|c| acc + c));
    (
        Memory {
            pss_kib: pss,
            private_kib: private,
            rss_kib: None,
        },
        cpu,
    )
}

// ---------------------------------------------------------------------
// The sampler

struct Request {
    owned: Vec<OwnedProcess>,
    disk: Vec<(String, PathBuf)>,
    not_before: Instant,
}

enum Message {
    Sample(Request),
}

struct Sampler {
    tx: Sender<Message>,
    rx: Receiver<ProcessSnapshot>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Sampler {
    fn start(waker: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        let (tx, requests) = mpsc::channel::<Message>();
        let (results, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("resource-monitor".into())
            .spawn(move || sampler_loop(&requests, &results, &flag, &waker))
            .map_err(|e| log::warn!("resource monitor: could not start: {e}"))
            .ok()?;
        Some(Self {
            tx,
            rx,
            stop,
            thread: Some(thread),
        })
    }

    /// Stop the thread: it is waiting or mid-sample; either way it ends
    /// without another sample.
    fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        drop(self.tx);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn sampler_loop(
    requests: &Receiver<Message>,
    results: &Sender<ProcessSnapshot>,
    stop: &AtomicBool,
    waker: &Arc<dyn Fn() + Send + Sync>,
) {
    let started = metrics::thread_cpu_ticks();
    let own = std::process::id();
    let mut previous: Option<(Ticks, Instant)> = None;
    let mut disk: Vec<DiskUse> = Vec::new();
    let mut samples = 0u64;
    // Wait for a request; a newer one replaces the one waiting.
    while let Ok(Message::Sample(mut request)) = requests.recv() {
        loop {
            let left = request.not_before.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match requests.recv_timeout(left) {
                Ok(Message::Sample(newer)) => request = newer,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let began = Instant::now();
        let read = metrics::sample_tree(own, MAX_PROCESSES);
        let taken = Instant::now();
        let (rows, ticks, total, cpu, processes, truncated, unavailable) = match &read {
            Some((tree, truncated)) => {
                let before = previous
                    .as_ref()
                    .map(|(t, at)| (t, taken.saturating_duration_since(*at)));
                let (rows, ticks) = attribute(own, tree, &request.owned, before);
                let (total, cpu) = totals(tree, &rows);
                (rows, Some(ticks), total, cpu, tree.len(), *truncated, None)
            }
            None => (
                Vec::new(),
                None,
                Memory::default(),
                None,
                0,
                false,
                Some("Per-process figures are read on Linux only so far".to_owned()),
            ),
        };
        previous = ticks.map(|t| (t, taken));
        if samples.is_multiple_of(DISK_EVERY) || disk.len() != request.disk.len() {
            disk = request
                .disk
                .iter()
                .map(|(label, path)| disk_use(label, path, stop))
                .collect();
        }
        samples += 1;
        let cost = MonitorCost {
            last_sample: began.elapsed(),
            cpu_ms: started
                .zip(metrics::thread_cpu_ticks())
                .map(|(a, b)| b.saturating_sub(a) * 1000 / CPU_TICKS_PER_SECOND),
            samples,
            processes_read: processes,
        };
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let snapshot = ProcessSnapshot {
            taken,
            rows,
            total_cpu_percent: cpu,
            total,
            processes,
            truncated,
            unavailable,
            disk: disk.clone(),
            cost,
        };
        if results.send(snapshot).is_err() {
            return;
        }
        waker();
    }
}

/// Bytes under `path`, without following links, visiting at most
/// [`MAX_DISK_ENTRIES`] entries.
fn disk_use(label: &str, path: &Path, stop: &AtomicBool) -> DiskUse {
    let mut bytes = 0u64;
    let mut visited = 0usize;
    let mut complete = true;
    let mut stack = vec![path.to_path_buf()];
    // No folder yet means nothing stored: zero, not unavailable.
    if !path.exists() {
        return DiskUse {
            label: label.to_owned(),
            path: path.to_path_buf(),
            bytes: Some(0),
            complete: true,
        };
    }
    let mut readable = true;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            if dir == path {
                readable = false;
            }
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_DISK_ENTRIES || stop.load(Ordering::Relaxed) {
                complete = false;
                stack.clear();
                break;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                bytes += meta.len();
            }
        }
    }
    DiskUse {
        label: label.to_owned(),
        path: path.to_path_buf(),
        bytes: readable.then_some(bytes),
        complete,
    }
}

// ---------------------------------------------------------------------
// The subsystem

/// The monitor's state on the owner thread.
pub(crate) struct ResourceMonitor {
    visible: bool,
    sampler: Option<Sampler>,
    /// A request is with the sampler.
    waiting: bool,
    latest: Option<ProcessSnapshot>,
    /// Ask for a sample now rather than after the interval.
    now: bool,
    /// Samplers started (tests: hidden starts none).
    started: u64,
}

impl ResourceMonitor {
    pub(crate) fn new() -> Self {
        Self {
            visible: false,
            sampler: None,
            waiting: false,
            latest: None,
            now: false,
            started: 0,
        }
    }

    fn halt(&mut self) {
        if let Some(sampler) = self.sampler.take() {
            sampler.stop();
        }
        self.waiting = false;
    }
}

impl Subsystem for ResourceMonitor {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        let Some(sampler) = &self.sampler else {
            return;
        };
        let mut got = false;
        while let Ok(snapshot) = sampler.rx.try_recv() {
            self.latest = Some(snapshot);
            got = true;
        }
        if got {
            self.waiting = false;
            cx.mark(Invalidation::Resources);
        }
    }

    fn shutdown(&mut self) {
        self.halt();
    }
}

impl Ide {
    fn resource_sampling(&self) -> Sampling {
        if self.resource_monitor.visible {
            Sampling::Visible
        } else if self.settings.resources.sample_when_hidden {
            Sampling::WhenHidden
        } else {
            Sampling::Off
        }
    }

    /// The frontend shows or hides the Resources view. Sampling runs only
    /// while it is shown (or the person turned on sampling while hidden).
    pub fn set_resource_monitor_visible(&mut self, visible: bool) {
        if self.resource_monitor.visible != visible {
            self.resource_monitor.visible = visible;
            self.resource_monitor.now = visible;
            self.resources_tick();
        }
    }

    /// Turn sampling while hidden on or off (`resources.sample_when_hidden`)
    /// and save it.
    pub fn set_resource_sampling_when_hidden(&mut self, on: bool) -> Result<(), String> {
        let mut next = self.settings.clone();
        next.resources.sample_when_hidden = on;
        next.save(&self.config_paths().settings())
            .map_err(|e| e.to_string())?;
        self.settings = next;
        self.resources_tick();
        Ok(())
    }

    /// Take a sample now (while sampling).
    pub fn refresh_resources(&mut self) {
        self.resource_monitor.now = true;
        self.resource_monitor.waiting = false;
        self.resources_tick();
    }

    /// Samplers started so far (a hidden monitor starts none).
    pub fn resource_samplers_started(&self) -> u64 {
        self.resource_monitor.started
    }

    /// Whether a sampler thread is running now.
    pub fn resource_sampler_running(&self) -> bool {
        self.resource_monitor.sampler.is_some()
    }

    /// Once per turn, after the subsystems polled: start or stop the
    /// sampler, and hand it the next request with the owners' processes.
    pub(crate) fn resources_tick(&mut self) {
        if self.resource_sampling() == Sampling::Off {
            self.resource_monitor.halt();
            return;
        }
        if self.resource_monitor.waiting {
            return;
        }
        if self.resource_monitor.sampler.is_none() {
            let Some(sampler) = Sampler::start(Arc::clone(&self.waker)) else {
                return;
            };
            self.resource_monitor.sampler = Some(sampler);
            self.resource_monitor.started += 1;
            self.resource_monitor.now = true;
        }
        let not_before = if std::mem::take(&mut self.resource_monitor.now) {
            Instant::now()
        } else {
            Instant::now() + SAMPLE_INTERVAL
        };
        let request = Request {
            owned: self.owned_processes(),
            disk: self.managed_stores(),
            not_before,
        };
        let sent = self
            .resource_monitor
            .sampler
            .as_ref()
            .is_some_and(|s| s.tx.send(Message::Sample(request)).is_ok());
        if sent {
            self.resource_monitor.waiting = true;
        } else {
            self.resource_monitor.halt();
        }
    }

    /// What the monitor shows: the last sample and the in-process work.
    pub fn resource_view(&self) -> ResourceView {
        ResourceView {
            sampling: self.resource_sampling(),
            sample: self.resource_monitor.latest.clone(),
            in_process: self.in_process_rows(),
        }
    }

    /// Carry out a row's action through its owner. Refuses when the owner
    /// no longer has what the action names; never signals a process.
    pub fn resource_action(&mut self, action: &ResourceAction) -> Result<(), String> {
        match action {
            ResourceAction::RestartLanguageService(key) => {
                // A stopped or failed service may be started again.
                if !self.services.statuses().iter().any(|s| &s.key == key) {
                    return Err("that language service is no longer known".into());
                }
                self.reset_semantics();
                self.reported_failures.remove(key);
                self.services.restart(key).map_err(|e| e.to_string())?;
                self.attach_unattached();
            }
            ResourceAction::UnloadLanguageService(key) => {
                let running = self.services.statuses().into_iter().any(|s| {
                    &s.key == key
                        && !matches!(s.state, ServiceState::Stopping | ServiceState::Stopped)
                });
                if !running {
                    return Err("that language service is no longer running".into());
                }
                self.reset_semantics();
                for doc in self.documents.values_mut() {
                    if doc.service.as_ref() == Some(key) {
                        doc.service = None;
                        doc.diagnostics.clear();
                    }
                }
                self.mark(Invalidation::Diagnostics { doc: None });
                self.services.stop(key);
            }
            ResourceAction::CancelTask(run) => {
                if !self
                    .task_runs()
                    .iter()
                    .any(|r| r.id == *run && !r.state.is_finished())
                {
                    return Err("that task is no longer running".into());
                }
                self.cancel_task(*run);
            }
            ResourceAction::StopDebugSession(id) => {
                if !self.debug_sessions().iter().any(|s| s.id == *id) {
                    return Err("that debug session has ended".into());
                }
                self.debug_stop_session(*id);
            }
            ResourceAction::CloseTerminal(id) => {
                if self.terminal(*id).is_none() {
                    return Err("that terminal is closed".into());
                }
                self.close_terminal(*id);
            }
            ResourceAction::CancelPackageOperation(id) => {
                if !self
                    .package_runs()
                    .iter()
                    .any(|r| r.id == *id && r.state == crate::package_ops::PackageRunState::Running)
                {
                    return Err("that package operation is no longer running".into());
                }
                self.cancel_package_operation(*id);
            }
        }
        self.refresh_resources();
        Ok(())
    }

    /// The roots of every process tree an owner knows, from the owners'
    /// own records.
    pub(crate) fn owned_processes(&self) -> Vec<OwnedProcess> {
        let launches = ide_process::launch_stats();
        let starts = |provider: &str| {
            launches
                .by_provider
                .get(provider)
                .map(|c| vec![("Started".to_owned(), c.launched.to_string())])
                .unwrap_or_default()
        };
        let mut out = Vec::new();
        for status in self.services.statuses() {
            let Some(pid) = status.pid else { continue };
            let key = status.key;
            let mut facts = vec![
                ("State".to_owned(), state_text(&status.state)),
                ("Open documents".to_owned(), status.documents.to_string()),
            ];
            facts.extend(starts(&key.server_id));
            out.push(OwnedProcess {
                pid,
                kind: ResourceKind::LanguageService,
                owner: format!("lsp:{}:{}", key.server_id, key.root.display()),
                label: key.server_id.clone(),
                detail: key.root.display().to_string(),
                facts,
                actions: vec![
                    ResourceAction::RestartLanguageService(key.clone()),
                    ResourceAction::UnloadLanguageService(key),
                ],
            });
        }
        let runs = self.task_runs();
        for (pid, owner) in self.task_processes() {
            let run = runs.iter().find(|r| r.id.0 == owner.operation);
            out.push(OwnedProcess {
                pid,
                kind: ResourceKind::Task,
                owner: format!("task:{}", owner.operation),
                label: run.map_or_else(|| owner.provider.clone(), |r| r.label.clone()),
                detail: owner.workspace.display().to_string(),
                facts: Vec::new(),
                actions: vec![ResourceAction::CancelTask(RunId(owner.operation))],
            });
        }
        let sessions = self.debug_sessions();
        for (pid, owner) in self.debug_processes() {
            let session = sessions.iter().find(|s| s.id == owner.operation);
            let adapter = owner
                .provider
                .strip_prefix("debug:")
                .unwrap_or(&owner.provider);
            out.push(OwnedProcess {
                pid,
                kind: ResourceKind::Debugger,
                owner: format!("debug:{}", owner.operation),
                label: session.map_or_else(|| adapter.to_owned(), |s| s.label.clone()),
                detail: format!("{adapter} · {}", owner.workspace.display()),
                facts: starts(&owner.provider),
                actions: session
                    .map(|s| vec![ResourceAction::StopDebugSession(s.id)])
                    .unwrap_or_default(),
            });
        }
        for (pid, owner) in self.dependency_supervisor().live() {
            let (kind, actions) = match owner.provider.strip_prefix("packages:") {
                Some(_) => (
                    ResourceKind::Packages,
                    vec![ResourceAction::CancelPackageOperation(owner.operation)],
                ),
                None => (ResourceKind::Dependencies, Vec::new()),
            };
            out.push(OwnedProcess {
                pid,
                kind,
                owner: format!("{}:{}:{}", owner.provider, owner.operation, pid),
                label: owner.provider.clone(),
                detail: owner.workspace.display().to_string(),
                facts: Vec::new(),
                actions,
            });
        }
        let plain = [
            (ResourceKind::VersionControl, self.vcs_processes()),
            (ResourceKind::Artifacts, self.artifact_processes()),
            (ResourceKind::Requirements, self.requirement_processes()),
            (ResourceKind::Toolchains, self.probe_processes()),
        ];
        for (kind, live) in plain {
            for (pid, owner) in live {
                out.push(OwnedProcess {
                    pid,
                    kind,
                    owner: format!("{}:{pid}", owner.provider),
                    label: owner.provider.clone(),
                    detail: owner.workspace.display().to_string(),
                    facts: Vec::new(),
                    actions: Vec::new(),
                });
            }
        }
        for (id, name) in self.terminals() {
            let Some(pid) = self.terminal(id).and_then(|t| t.pid()) else {
                continue;
            };
            out.push(OwnedProcess {
                pid,
                kind: ResourceKind::Terminal,
                owner: format!("terminal:{id:?}"),
                label: name,
                detail: self
                    .terminal_root(id)
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                facts: Vec::new(),
                actions: vec![ResourceAction::CloseTerminal(id)],
            });
        }
        out
    }

    /// Stores whose disk use is reported.
    fn managed_stores(&self) -> Vec<(String, PathBuf)> {
        vec![
            (
                "Managed toolchains".into(),
                self.managed.layout.root.clone(),
            ),
            (
                "Toolchain downloads".into(),
                self.managed.layout.cache.clone(),
            ),
        ]
    }

    /// Work inside the Sorite process, from the counters its registries
    /// keep. CPU and memory are part of the Sorite row.
    fn in_process_rows(&self) -> Vec<ResourceRow> {
        let mut rows = Vec::new();
        let in_process = "Inside the Sorite process: its CPU and memory are counted there";
        let mut origins: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for (origin, c) in self.capabilities.registry.origin_counters() {
            let facts = origins.entry(origin).or_default();
            facts.push(("Capability calls".into(), c.calls.to_string()));
            facts.push(("Denied".into(), c.denials.to_string()));
            facts.push(("Failed".into(), c.failures.to_string()));
            facts.push(("Call time".into(), format!("{} ms", c.micros / 1000)));
            facts.push(("Result bytes".into(), c.bytes.to_string()));
        }
        for (origin, c) in self.commands.counters() {
            let facts = origins.entry(origin.clone()).or_default();
            facts.push(("Commands registered".into(), c.registrations.to_string()));
            facts.push(("Commands run".into(), c.invocations.to_string()));
        }
        for (origin, facts) in origins {
            rows.push(ResourceRow {
                id: format!("extension:{origin}"),
                kind: ResourceKind::Extension,
                label: origin,
                detail: in_process.into(),
                facts,
                ..empty_row()
            });
        }
        let vcs = self.vcs_counters();
        rows.push(ResourceRow {
            id: "vcs".into(),
            kind: ResourceKind::VersionControl,
            label: "Version control status".into(),
            detail: in_process.into(),
            facts: vec![
                ("Status reads".into(), vcs.status_reads.to_string()),
                ("Coalesced".into(), vcs.coalesced.to_string()),
                ("Retries".into(), vcs.retries.to_string()),
                ("Gave up".into(), vcs.gave_up.to_string()),
            ],
            ..empty_row()
        });
        if self.ai_enabled() {
            let usage = self.ai().chat.usage.as_ref();
            let count = |c: Option<&ide_ai::model::Count>| match c {
                Some(ide_ai::model::Count::Actual(n)) => n.to_string(),
                Some(ide_ai::model::Count::Estimated(n)) => format!("about {n}"),
                _ => "unknown".into(),
            };
            rows.push(ResourceRow {
                id: "ai".into(),
                kind: ResourceKind::Ai,
                label: "AI chat".into(),
                detail: "Tokens of the last answer, as the provider reported them".into(),
                facts: vec![
                    ("Input tokens".into(), count(usage.map(|u| &u.input))),
                    ("Output tokens".into(), count(usage.map(|u| &u.output))),
                ],
                ..empty_row()
            });
        }
        let jobs = self.managed_jobs_running();
        rows.push(ResourceRow {
            id: "toolchains".into(),
            kind: ResourceKind::Toolchains,
            label: "Toolchain downloads and installs".into(),
            detail: in_process.into(),
            facts: vec![("Running".into(), jobs.to_string())],
            ..empty_row()
        });
        let launches = ide_process::launch_stats();
        rows.push(ResourceRow {
            id: "processes".into(),
            kind: ResourceKind::Sorite,
            label: "Processes started".into(),
            detail: "Every process Sorite started this session".into(),
            facts: vec![
                ("Started".into(), launches.launched.to_string()),
                ("Running".into(), launches.running.to_string()),
                ("Most at once".into(), launches.peak_running.to_string()),
                (
                    "Could not start".into(),
                    launches.failed_to_start.to_string(),
                ),
                ("Failed".into(), launches.failed.to_string()),
            ],
            ..empty_row()
        });
        rows.truncate(MAX_IN_PROCESS_ROWS);
        rows
    }
}

fn state_text(state: &ServiceState) -> String {
    match state {
        ServiceState::Starting => "Starting".into(),
        ServiceState::Running => "Running".into(),
        ServiceState::Stopping => "Stopping".into(),
        ServiceState::Stopped => "Stopped".into(),
        ServiceState::Crashed { message } => format!("Crashed: {message}"),
        ServiceState::Failed { message } => format!("Failed: {message}"),
        #[allow(unreachable_patterns)]
        _ => "Unknown".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: u32, name: &str, pss: u64, private: u64, ticks: u64) -> ProcessSample {
        ProcessSample {
            pid,
            parent: Some(parent),
            name: name.into(),
            start: Some(u64::from(pid) * 10),
            rss_kib: Some(pss * 2),
            pss_kib: Some(pss),
            private_kib: Some(private),
            threads: Some(2),
            cpu_ticks: Some(ticks),
        }
    }

    fn owned(pid: u32, kind: ResourceKind, owner: &str) -> OwnedProcess {
        OwnedProcess {
            pid,
            kind,
            owner: owner.into(),
            label: owner.into(),
            detail: String::new(),
            facts: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// Sorite (1) started a language server (10, which forked 11), a task
    /// (20) whose compiler (21) ran a linker (22), and a child nobody
    /// claims (30, with 31 below it).
    fn tree() -> Vec<ProcessSample> {
        vec![
            p(1, 0, "sorite", 100, 60, 1000),
            p(10, 1, "rust-analyzer", 50, 40, 500),
            p(11, 10, "proc-macro-srv", 10, 8, 100),
            p(20, 1, "cargo", 20, 10, 50),
            p(21, 20, "rustc", 200, 180, 300),
            p(22, 21, "cc", 5, 4, 10),
            p(30, 1, "WebKitWebProcess", 70, 30, 40),
            p(31, 30, "WebKitNetworkProcess", 15, 5, 20),
        ]
    }

    fn row<'a>(rows: &'a [ResourceRow], id: &str) -> &'a ResourceRow {
        rows.iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("no row {id}: {rows:#?}"))
    }

    #[test]
    fn whole_trees_count_with_their_owner() {
        let owners = [
            owned(10, ResourceKind::LanguageService, "lsp:ra"),
            owned(20, ResourceKind::Task, "task:1"),
        ];
        let (rows, _) = attribute(1, &tree(), &owners, None);
        let lsp = row(&rows, "lsp:ra");
        assert_eq!((lsp.processes, lsp.pids.clone()), (2, vec![10, 11]));
        assert_eq!(lsp.memory.pss_kib, Some(60));
        assert_eq!(lsp.memory.private_kib, Some(48));
        assert_eq!(
            lsp.memory.rss_kib, None,
            "no RSS sum over several processes"
        );
        let task = row(&rows, "task:1");
        assert_eq!(task.processes, 3);
        assert_eq!(task.memory.pss_kib, Some(225));
        assert_eq!(task.threads, Some(6));
        let sorite = row(&rows, "sorite");
        assert_eq!(sorite.processes, 1);
        assert_eq!(sorite.memory.rss_kib, Some(200), "one process shows RSS");
        // Unclaimed children stay visible, grouped under the child of Sorite.
        let other = row(&rows, "other:30");
        assert_eq!((other.kind, other.processes), (ResourceKind::Other, 2));
        assert_eq!(other.label, "WebKitWebProcess");
        // Nothing is counted twice: the rows' PSS adds up to the tree's.
        let sum: u64 = rows.iter().filter_map(|r| r.memory.pss_kib).sum();
        let (total, _) = totals(&tree(), &rows);
        assert_eq!(Some(sum), total.pss_kib);
        assert_eq!(total.rss_kib, None);
        assert_eq!(sorite.cpu_percent, None, "no CPU on the first sample");
    }

    #[test]
    fn cpu_is_the_tick_difference_and_a_reused_pid_starts_again() {
        let owners = [owned(20, ResourceKind::Task, "task:1")];
        let (_, before) = attribute(1, &tree(), &owners, None);
        let mut later = tree();
        for s in &mut later {
            s.cpu_ticks = s.cpu_ticks.map(|t| t + 100);
        }
        // pid 22 is a new process with the old number.
        later[5].start = Some(9999);
        later[5].cpu_ticks = Some(50);
        let (rows, _) = attribute(1, &later, &owners, Some((&before, Duration::from_secs(2))));
        let task = row(&rows, "task:1");
        // 20 and 21: 100 ticks each over 2 s = 50 % each; 22 counts its
        // 50 ticks from its start = 25 %.
        let cpu = task.cpu_percent.unwrap();
        assert!((cpu - 125.0).abs() < 1e-6, "{cpu}");
        let (_, total) = totals(&later, &rows);
        assert!(total.unwrap() > cpu);
    }

    #[test]
    fn a_missing_measure_is_unavailable_not_zero() {
        let mut samples = tree();
        samples[2].pss_kib = None; // 11: smaps_rollup unreadable
        samples[2].cpu_ticks = None;
        let owners = [owned(10, ResourceKind::LanguageService, "lsp:ra")];
        let (_, before) = attribute(1, &tree(), &owners, None);
        let (rows, _) = attribute(
            1,
            &samples,
            &owners,
            Some((&before, Duration::from_secs(1))),
        );
        let lsp = row(&rows, "lsp:ra");
        assert_eq!(lsp.memory.pss_kib, None);
        assert_eq!(lsp.memory.private_kib, Some(48));
        assert_eq!(lsp.cpu_percent, None);
        let (total, cpu) = totals(&samples, &rows);
        assert_eq!(total.pss_kib, None);
        assert_eq!(cpu, None);
    }

    #[test]
    fn an_owner_with_several_roots_is_one_row() {
        let owners = [
            owned(10, ResourceKind::Task, "task:7"),
            owned(20, ResourceKind::Task, "task:7"),
        ];
        let (rows, _) = attribute(1, &tree(), &owners, None);
        assert_eq!(row(&rows, "task:7").processes, 5);
    }

    #[test]
    fn disk_use_sums_files_is_zero_before_anything_is_stored_and_says_when_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("a")).unwrap();
        std::fs::write(dir.path().join("a/x"), [0u8; 100]).unwrap();
        std::fs::write(dir.path().join("y"), [0u8; 23]).unwrap();
        let stop = AtomicBool::new(false);
        let used = disk_use("t", dir.path(), &stop);
        assert_eq!((used.bytes, used.complete), (Some(123), true));
        let missing = disk_use("t", &dir.path().join("none"), &stop);
        assert_eq!(missing.bytes, Some(0), "nothing stored yet");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let locked = dir.path().join("locked");
            std::fs::create_dir(&locked).unwrap();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
            // Root reads it anyway; otherwise it is unavailable.
            if std::fs::read_dir(&locked).is_err() {
                assert_eq!(disk_use("t", &locked, &stop).bytes, None);
            }
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}
