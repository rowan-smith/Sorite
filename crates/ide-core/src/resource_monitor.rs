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

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use ide_languages::lsp::{ServiceKey, ServiceState};

use super::Ide;
use crate::invalidations::Invalidation;
use crate::metrics::{self, ProcessSample};
use crate::program_history::{ProgramHistory, ProgramId, Programs};
use crate::shared_ids::{RunId, TerminalId};
use crate::subsystem::{Cx, Subsystem};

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
    /// The extensions whose features started it (several share it; none
    /// for Sorite's own programs and the person's), EM-014.
    pub extensions: Vec<String>,
}

/// Memory of a row. Each is `None` where unavailable: on platforms that do
/// not report it, for a process the system refused, and for a sum when any
/// process in it lacks the measure. Which measures a platform reports, and
/// what each means, is [`MemoryMeasure`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Memory {
    /// Linux proportional set size: sums without counting shared pages
    /// twice.
    pub pss_kib: Option<u64>,
    /// Linux pages no other process maps.
    pub private_kib: Option<u64>,
    /// Resident set (Linux, macOS), only for a row of one process (a sum
    /// would count shared pages once per process).
    pub rss_kib: Option<u64>,
    /// Windows working set, only for a row of one process (shared pages
    /// count in every process).
    pub working_set_kib: Option<u64>,
    /// Windows private commit: sums, since no other process can use it;
    /// includes memory paged out.
    pub private_commit_kib: Option<u64>,
    /// macOS physical footprint, only for a row of one process.
    pub phys_footprint_kib: Option<u64>,
}

impl Memory {
    pub fn get(&self, measure: MemoryMeasure) -> Option<u64> {
        match measure {
            MemoryMeasure::Pss => self.pss_kib,
            MemoryMeasure::Private => self.private_kib,
            MemoryMeasure::Rss => self.rss_kib,
            MemoryMeasure::WorkingSet => self.working_set_kib,
            MemoryMeasure::PrivateCommit => self.private_commit_kib,
            MemoryMeasure::PhysFootprint => self.phys_footprint_kib,
        }
    }
}

/// A memory measure, named for what its platform means by it. None of the
/// non-Linux measures is PSS, and they are never shown as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MemoryMeasure {
    /// Linux proportional set size.
    Pss,
    /// Linux unique set (private clean and dirty pages).
    Private,
    /// Resident set size (Linux, macOS).
    Rss,
    /// Windows working set.
    WorkingSet,
    /// Windows private commit (`PrivateUsage`).
    PrivateCommit,
    /// macOS physical footprint.
    PhysFootprint,
}

impl MemoryMeasure {
    /// The measures this platform reports, in the order to show them.
    pub fn for_platform() -> &'static [Self] {
        if cfg!(windows) {
            &[Self::PrivateCommit, Self::WorkingSet]
        } else if cfg!(target_os = "macos") {
            &[Self::PhysFootprint, Self::Rss]
        } else {
            &[Self::Pss, Self::Private, Self::Rss]
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pss => "PSS",
            Self::Private => "Private",
            Self::Rss => "RSS",
            Self::WorkingSet => "Working set",
            Self::PrivateCommit => "Private commit",
            Self::PhysFootprint => "Footprint",
        }
    }

    /// One sentence on what it counts, for tooltips and accessible text.
    pub fn meaning(self) -> &'static str {
        match self {
            Self::Pss => {
                "Resident memory with shared pages divided among the processes sharing them"
            }
            Self::Private => "Resident pages no other process maps",
            Self::Rss => "Resident memory, counting shared pages in every process that maps them",
            Self::WorkingSet => {
                "Resident memory, counting shared pages in every process that maps them (Windows working set)"
            }
            Self::PrivateCommit => {
                "Memory only this process can use, whether resident or paged out (Windows private bytes)"
            }
            Self::PhysFootprint => {
                "Memory charged to the process by macOS (Activity Monitor's \"Memory\")"
            }
        }
    }

    /// Whether a sum over processes means something: shared pages are not
    /// counted twice. Measures that do not sum are shown for single
    /// processes only.
    pub fn sums(self) -> bool {
        matches!(self, Self::Pss | Self::Private | Self::PrivateCommit)
    }
}

/// One process of a task or debug session.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessFigure {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    /// The process Sorite started itself; the others are below it.
    pub started_by_sorite: bool,
    pub threads: Option<u64>,
    /// Percent of one CPU since the previous sample. `None` also where the
    /// system gives only the CPU of the whole tree (Windows), which is then
    /// the row's.
    pub cpu_percent: Option<f64>,
    pub memory: Memory,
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
    /// The extensions whose features started it (EM-015): one owns it,
    /// several share it, none for Sorite's own and the person's.
    pub extensions: Vec<String>,
    /// Each process of a task or debug session (P4-037A); empty for the
    /// other kinds.
    pub members: Vec<ProcessFigure>,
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
    /// The memory measures this platform reports ([`MemoryMeasure`]).
    pub measures: &'static [MemoryMeasure],
    /// What this sample could not measure, in words (for example terminals
    /// on Windows, or a tree whose process list was refused).
    pub limitations: Vec<String>,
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

/// The latest sample's totals ([`Ide::resource_summary`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResourceSummary {
    pub taken: Instant,
    /// Totals of the measures that sum ([`MemoryMeasure::sums`]); `None`
    /// where any process lacked one.
    pub total: Memory,
    pub total_cpu_percent: Option<f64>,
    pub processes: usize,
    pub measures: &'static [MemoryMeasure],
}

impl ResourceSummary {
    /// The first of the platform's summable measures with a total, for a
    /// one-figure display (`None` where no total is meaningful).
    pub fn headline(&self) -> Option<(MemoryMeasure, u64)> {
        self.measures
            .iter()
            .filter(|m| m.sums())
            .find_map(|m| self.total.get(*m).map(|v| (*m, v)))
    }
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
    // Rows whose processes' CPU is known only together.
    let mut together: HashSet<usize> = HashSet::new();

    for sample in samples {
        if let Some(t) = sample.cpu_ns {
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
                        extensions: o.extensions.clone(),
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
        let cpu = if sample.cpu_counted_with.is_some() {
            // Counted in the job's first process.
            Some(0.0)
        } else {
            previous.and_then(|(before, elapsed)| {
                let now = sample.cpu_ns?;
                // A process new since the last sample counts from its start.
                let then = before
                    .get(&(sample.pid, sample.start))
                    .copied()
                    .unwrap_or(0);
                let secs = elapsed.as_secs_f64();
                (secs > 0.0).then(|| now.saturating_sub(then) as f64 / 1e9 / secs * 100.0)
            })
        };
        if let Claim::Owned(i) = &row
            && matches!(rows[at].kind, ResourceKind::Task | ResourceKind::Debugger)
        {
            rows[at].members.push(ProcessFigure {
                pid: sample.pid,
                parent: sample.parent,
                name: sample.name.clone(),
                started_by_sorite: sample.pid == owned[*i].pid,
                threads: sample.threads.map(u64::from),
                // Decided below for a tree whose CPU is counted together.
                cpu_percent: cpu,
                memory: Memory {
                    pss_kib: sample.pss_kib,
                    private_kib: sample.private_kib,
                    rss_kib: sample.rss_kib,
                    working_set_kib: sample.working_set_kib,
                    private_commit_kib: sample.private_commit_kib,
                    phys_footprint_kib: sample.phys_footprint_kib,
                },
            });
            if sample.cpu_counted_with.is_some() {
                together.insert(at);
            }
        }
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
        let single = |v: Option<u64>| if p.processes == 1 { v } else { None };
        row.memory = Memory {
            pss_kib: p.pss,
            private_kib: p.private,
            rss_kib: single(p.rss),
            working_set_kib: single(p.working_set),
            private_commit_kib: p.private_commit,
            phys_footprint_kib: single(p.footprint),
        };
    }
    for at in together {
        for member in &mut rows[at].members {
            member.cpu_percent = None;
        }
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
    working_set: Option<u64>,
    private_commit: Option<u64>,
    footprint: Option<u64>,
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
            working_set: Some(0),
            private_commit: Some(0),
            footprint: Some(0),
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
        self.working_set = sum(self.working_set, s.working_set_kib);
        self.private_commit = sum(self.private_commit, s.private_commit_kib);
        self.footprint = sum(self.footprint, s.phys_footprint_kib);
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
        extensions: Vec::new(),
        members: Vec::new(),
    }
}

/// Totals over every process: only measures that sum ([`MemoryMeasure::
/// sums`]: PSS, private, private commit), and only when every process
/// reported them; resident set, working set and footprint are left out.
fn totals(samples: &[ProcessSample], rows: &[ResourceRow]) -> (Memory, Option<f64>) {
    let mut pss = Some(0u64);
    let mut private = Some(0u64);
    let mut commit = Some(0u64);
    for s in samples {
        pss = pss.zip(s.pss_kib).map(|(a, b)| a + b);
        private = private.zip(s.private_kib).map(|(a, b)| a + b);
        commit = commit.zip(s.private_commit_kib).map(|(a, b)| a + b);
    }
    let cpu = rows
        .iter()
        .try_fold(0.0, |acc, r| r.cpu_percent.map(|c| acc + c));
    (
        Memory {
            pss_kib: pss,
            private_kib: private,
            private_commit_kib: commit,
            ..Memory::default()
        },
        cpu,
    )
}

// ---------------------------------------------------------------------
// The sampler

struct Request {
    owned: Vec<OwnedProcess>,
    /// Where Windows reads each supervised tree (job objects).
    supervisors: Vec<ide_process::Supervisor>,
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
    let started = metrics::thread_cpu_ns();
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
        let (read, limitations, missing) = read_processes(own, &request);
        let taken = Instant::now();
        let (rows, ticks, total, cpu, processes, truncated, unavailable) = match &read {
            Some((tree, truncated)) => {
                let before = previous
                    .as_ref()
                    .map(|(t, at)| (t, taken.saturating_duration_since(*at)));
                let (rows, ticks) = attribute(own, tree, &request.owned, before);
                // No total claims to be complete when processes are
                // missing from the samples (cut at the limit, unreadable,
                // or unmeasured terminals on Windows).
                let (total, cpu) = if missing || *truncated {
                    (Memory::default(), None)
                } else {
                    totals(tree, &rows)
                };
                (rows, Some(ticks), total, cpu, tree.len(), *truncated, None)
            }
            None => (
                Vec::new(),
                None,
                Memory::default(),
                None,
                0,
                false,
                Some(
                    "Per-process figures are not available on this platform in this build"
                        .to_owned(),
                ),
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
                .zip(metrics::thread_cpu_ns())
                .map(|(a, b)| b.saturating_sub(a) / 1_000_000),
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
            measures: MemoryMeasure::for_platform(),
            limitations,
        };
        if results.send(snapshot).is_err() {
            return;
        }
        waker();
    }
}

/// What [`read_processes`] read: the samples and whether the process
/// limit cut them short, what could not be measured (in words), and
/// whether processes are missing from the samples altogether (so no total
/// may claim to be complete).
type Read = (Option<(Vec<ProcessSample>, bool)>, Vec<String>, bool);

/// Read the processes: Linux walks `/proc` from this process; macOS walks
/// this process's children through E-06 (`ide-sys`); Windows reads each
/// supervised tree through its job object, and each member's own memory
/// through E-06 once the job confirms it after opening. Also says, in
/// words, what could not be measured.
fn read_processes(own: u32, request: &Request) -> Read {
    if let Some(tree) = metrics::sample_tree(own, MAX_PROCESSES) {
        return (Some(tree), Vec::new(), false);
    }
    if cfg!(target_os = "macos") {
        return read_macos(own);
    }
    if !cfg!(windows) {
        return (
            None,
            vec![
                "Per-process CPU and memory are not read on this platform; only Sorite's own work \
                 is shown"
                    .to_owned(),
            ],
            true,
        );
    }
    let trees: Vec<ide_process::TreeUsage> =
        request.supervisors.iter().flat_map(|s| s.usage()).collect();
    let mut limitations = Vec::new();
    let unlisted = trees
        .iter()
        .filter(|t| t.members.is_none() && t.active.unwrap_or(0) > 1)
        .count();
    if unlisted > 0 {
        limitations.push(format!(
            "{unlisted} process trees did not list their processes; only their first process is counted"
        ));
    }
    let measured: std::collections::HashSet<u32> = trees.iter().map(|t| t.pid).collect();
    let terminals = request
        .owned
        .iter()
        .filter(|o| o.kind == ResourceKind::Terminal && !measured.contains(&o.pid))
        .count();
    if terminals > 0 {
        limitations.push(format!(
            "{terminals} terminals are not measured on Windows (their shells are not in a job object)"
        ));
    }
    let mut read =
        metrics::samples_from_jobs(own, ide_process::current_memory(), &trees, MAX_PROCESSES);
    windows_details(request, &trees, &mut read.0, &mut limitations);
    // Terminals and unlisted trees have no samples at all: a sum would
    // leave them out without showing it.
    (Some(read), limitations, terminals > 0 || unlisted > 0)
}

/// macOS: this process and its descendants through E-06.
fn read_macos(own: u32) -> Read {
    use ide_sys::process_metrics as pm;
    let mut read = pm::read;
    let mut children = pm::children;
    let Some((samples, gaps)) = metrics::walk_tree(own, MAX_PROCESSES, &mut read, &mut children)
    else {
        return (
            None,
            vec!["This process's figures could not be read".to_owned()],
            true,
        );
    };
    let mut limitations = Vec::new();
    if gaps.unreadable > 0 {
        limitations.push(format!(
            "{} processes or child lists could not be read (refused or failed); figures are incomplete",
            gaps.unreadable
        ));
    }
    if gaps.changed > 0 {
        limitations.push(format!(
            "{} listed processes had changed when read (ended and replaced, or moved away) and are not counted",
            gaps.changed
        ));
    }
    // An unreadable child list hides processes; an unreadable process has
    // no sample. Changed ones are no longer Sorite's and are not missing.
    (
        Some((samples, gaps.truncated)),
        limitations,
        gaps.unreadable > 0,
    )
}

/// Windows, E-06: Sorite's own CPU time, and the memory of each job member
/// other than a tree's first process. A member's handle is opened, then
/// the job is asked again; only a pid the same tree still lists is read
/// (the open handle pins it, so it is the job's process). CPU stays the
/// job's total on the first process, never added per member.
#[cfg(windows)]
fn windows_details(
    request: &Request,
    trees: &[ide_process::TreeUsage],
    samples: &mut [ProcessSample],
    limitations: &mut Vec<String>,
) {
    use ide_sys::process_metrics::{Process, Unavailable};
    match Process::current().and_then(|p| p.read()) {
        Ok(own) if own.cpu_ns.is_some() => {
            if let Some(first) = samples.first_mut() {
                first.cpu_ns = own.cpu_ns;
            }
        }
        _ => limitations
            .push("Sorite's own CPU time could not be read; totals leave CPU out".to_owned()),
    }
    let mut opened = Vec::new();
    let mut unopened = 0usize;
    for tree in trees {
        for &pid in tree.members.iter().flatten() {
            if pid == tree.pid || opened.len() >= MAX_PROCESSES {
                continue;
            }
            match Process::open(pid) {
                Ok(handle) => opened.push((tree.serial, pid, handle)),
                Err(Unavailable::Exited) => {}
                Err(_) => unopened += 1,
            }
        }
    }
    if opened.is_empty() && unopened == 0 {
        return;
    }
    let after: Vec<ide_process::TreeUsage> =
        request.supervisors.iter().flat_map(|s| s.usage()).collect();
    let (confirmed, dropped) = metrics::confirmed_members(opened, &after);
    let mut readings = HashMap::new();
    let mut unread = unopened;
    for (pid, handle) in confirmed {
        match handle.read() {
            Ok(usage) => {
                readings.insert(pid, usage.memory);
            }
            Err(Unavailable::Exited) => {}
            Err(_) => unread += 1,
        }
    }
    metrics::apply_member_memory(samples, &readings);
    if unread > 0 {
        limitations.push(format!(
            "{unread} processes in Sorite's jobs could not be read; their memory is not shown"
        ));
    }
    if dropped > 0 {
        limitations.push(format!(
            "{dropped} processes left their job while being read; their memory is not shown"
        ));
    }
}

#[cfg(not(windows))]
fn windows_details(
    _: &Request,
    _: &[ide_process::TreeUsage],
    _: &mut [ProcessSample],
    _: &mut Vec<String>,
) {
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
    /// The Extensions window shows an extension's processes (EM-015).
    extensions_visible: bool,
    /// When sampling last turned on: older samples describe a time nobody
    /// was looking and are not shown as current.
    since: Option<Instant>,
    sampler: Option<Sampler>,
    /// A request is with the sampler.
    waiting: bool,
    latest: Option<ProcessSnapshot>,
    /// Ask for a sample now rather than after the interval.
    now: bool,
    /// Samplers started (tests: hidden starts none).
    started: u64,
    /// What the samples said about each task and debug session (P4-037A).
    programs: Programs,
    /// Servers that give way when memory is short (P4H-010).
    pub(super) reclaim: super::service_reclaim::Reclaim,
}

impl ResourceMonitor {
    pub(crate) fn new() -> Self {
        Self {
            visible: false,
            extensions_visible: false,
            since: None,
            sampler: None,
            waiting: false,
            latest: None,
            now: false,
            started: 0,
            programs: Programs::default(),
            reclaim: Default::default(),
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

/// How long a sample says which processes a program has.
const MEMBERS_VALID: Duration = Duration::from_secs(10);

/// The task or debug session a row is of.
fn program_of(row: &ResourceRow) -> Option<ProgramId> {
    row.actions.iter().find_map(|a| match a {
        ResourceAction::CancelTask(run) => Some(ProgramId::Task(*run)),
        ResourceAction::StopDebugSession(id) => Some(ProgramId::Debug(*id)),
        _ => None,
    })
}

impl Ide {
    fn resource_sampling(&self) -> Sampling {
        if self.resource_monitor.visible || self.resource_monitor.extensions_visible {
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

    /// The frontend shows or hides an extension's memory and CPU (or a
    /// list sorted by them): the same sampler as the Resources view, and
    /// the same rule that it runs only while something shows it.
    pub fn set_extension_resources_visible(&mut self, visible: bool) {
        if self.resource_monitor.extensions_visible != visible {
            self.resource_monitor.extensions_visible = visible;
            self.resource_monitor.now |= visible;
            self.resources_tick();
        }
    }

    /// The last sample, when it was taken since sampling last turned on.
    pub(crate) fn current_resource_sample(&self) -> Option<&ProcessSnapshot> {
        let since = self.resource_monitor.since?;
        self.resource_monitor
            .latest
            .as_ref()
            .filter(|s| s.taken >= since)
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

    /// The latest sample's totals, for a compact display such as a status
    /// bar: `None` while the monitor is not sampling (hidden, with sampling
    /// while hidden off) or before its first sample. It reads what the
    /// monitor already sampled and never samples itself, so a status bar
    /// shows memory only when the person shows the monitor or turns on
    /// `resources.sample_when_hidden`.
    pub fn resource_summary(&self) -> Option<ResourceSummary> {
        if self.resource_sampling() == Sampling::Off {
            return None;
        }
        let sample = self.resource_monitor.latest.as_ref()?;
        Some(ResourceSummary {
            taken: sample.taken,
            total: sample.total,
            total_cpu_percent: sample.total_cpu_percent,
            processes: sample.processes,
            measures: sample.measures,
        })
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
        self.programs_tick();
        if self.resource_sampling() == Sampling::Off {
            self.resource_monitor.halt();
            self.resource_monitor.since = None;
            return;
        }
        if self.resource_monitor.since.is_none() {
            self.resource_monitor.since = Some(Instant::now());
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
            supervisors: self.process_supervisors(),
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

    /// Keep what a new sample says about each task and debug session, and
    /// note those that ended. Costs nothing while there are none.
    fn programs_tick(&mut self) {
        let ResourceMonitor {
            latest, programs, ..
        } = &mut self.resource_monitor;
        if let Some(sample) = latest
            && programs.is_new(sample.taken)
        {
            let rows = sample.rows.iter();
            programs.record(
                sample.taken,
                rows.filter_map(|r| Some((program_of(r)?, r.label.as_str(), &r.members[..]))),
            );
        }
        let open = programs.list().iter().filter(|p| p.ended.is_none());
        let mut running: Vec<ProgramId> = open.map(|p| p.id).collect();
        if running.is_empty() {
            return;
        }
        running.retain(|id| self.program_running(*id));
        let programs = &mut self.resource_monitor.programs;
        if programs.settle(Instant::now(), |id| running.contains(&id)) {
            self.mark(Invalidation::Resources);
        }
    }

    /// Whether the task or debug session `id` still runs.
    pub(crate) fn program_running(&self, id: ProgramId) -> bool {
        match id {
            ProgramId::Task(run) => self.tasks.is_active(run),
            ProgramId::Debug(id) => {
                (self.debug.sessions.iter()).any(|s| s.id == id && s.session.state().is_live())
            }
        }
    }

    /// Whether the person, not an agent session, answers for `id`.
    pub(crate) fn program_is_persons(&self, id: ProgramId) -> bool {
        let holder = match id {
            ProgramId::Task(run) => self.tasks.run_holder(run),
            ProgramId::Debug(id) => self.debug_holder(id),
        };
        holder == Some(ide_process::Holder::Person)
    }

    /// The processes of `id` in the latest sample, while that is recent.
    pub(crate) fn program_members(&self, id: ProgramId) -> &[ProcessFigure] {
        self.resource_monitor
            .latest
            .as_ref()
            .filter(|s| s.taken.elapsed() < MEMBERS_VALID)
            .and_then(|s| s.rows.iter().find(|r| program_of(r) == Some(id)))
            .map_or(&[], |r| &r.members)
    }

    /// What each task and debug session has used since the monitor first
    /// saw it, oldest first (P4-037A).
    pub fn program_histories(&self) -> &[ProgramHistory] {
        self.resource_monitor.programs.list()
    }

    /// Forget the programs that ended.
    pub fn clear_ended_programs(&mut self) {
        self.resource_monitor.programs.clear_ended();
        self.mark(Invalidation::Resources);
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
                for doc in self.documents.values_mut() {
                    if doc.unloaded.as_ref() == Some(key) {
                        doc.unloaded = None;
                    }
                    doc.reclaimed = false;
                }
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
                        doc.unloaded = doc.service.take();
                        doc.diagnostics.clear();
                        doc.inactive.clear();
                    }
                }
                self.mark(Invalidation::Diagnostics { doc: None });
                self.services.stop(key);
            }
            ResourceAction::CancelTask(run) => {
                if self.task_run(*run).is_none_or(|r| r.state.is_finished()) {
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
        let owners = self.extension_owners();
        let mut out = Vec::new();
        for status in self.services.statuses() {
            let Some(pid) = status.pid else { continue };
            let key = status.key;
            let mut facts = vec![
                ("State".to_owned(), state_text(&status.state)),
                ("Open documents".to_owned(), status.documents.to_string()),
            ];
            facts.extend(starts(&key.server_id));
            let extensions = owners.of_server(&key.server_id);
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
                extensions,
            });
        }
        for (pid, owner) in self.task_supervisor().live() {
            let run = self.task_run(RunId(owner.operation));
            out.push(OwnedProcess {
                pid,
                kind: ResourceKind::Task,
                owner: format!("task:{}", owner.operation),
                label: run
                    .as_ref()
                    .map_or_else(|| owner.provider.clone(), |r| r.label.clone()),
                detail: owner.workspace.display().to_string(),
                facts: Vec::new(),
                actions: vec![ResourceAction::CancelTask(RunId(owner.operation))],
                extensions: run.map_or_else(Vec::new, |r| match &r.provenance {
                    crate::tasks::Provenance::Provider(p) => owners.of_provider(p.as_str()),
                    crate::tasks::Provenance::Custom => Vec::new(),
                    crate::tasks::Provenance::Service(kind) => extension_of(kind),
                }),
            });
        }
        let sessions = self.debug_sessions();
        for (pid, owner) in self.debug_supervisor().live() {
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
                extensions: self
                    .debug
                    .sessions
                    .iter()
                    .find(|a| a.id == owner.operation)
                    .and_then(|a| a.owner.clone())
                    .into_iter()
                    .collect(),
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
                extensions: owner
                    .provider
                    .split_once(':')
                    .map(|(_, provider)| owners.of_provider(provider))
                    .unwrap_or_default(),
            });
        }
        let plain = [
            (ResourceKind::VersionControl, self.vcs_supervisor().live()),
            (ResourceKind::Artifacts, self.artifact_supervisor().live()),
            (
                ResourceKind::Requirements,
                self.requirement_supervisor().live(),
            ),
            (ResourceKind::Toolchains, self.probe_supervisor().live()),
        ];
        // Code of extensions (EM-017), a process for each.
        for (pid, owner) in self.module_supervisor().into_iter().flat_map(|s| s.live()) {
            let id = owner.provider.strip_prefix("extension ");
            let id = id.unwrap_or(&owner.provider).to_owned();
            let facts = self.module_code(&id).map_or_else(Vec::new, |code| {
                vec![
                    ("Started".to_owned(), code.starts.to_string()),
                    ("Calls".to_owned(), code.calls.to_string()),
                ]
            });
            out.push(OwnedProcess {
                pid,
                kind: ResourceKind::Extension,
                owner: format!("extension:{id}:{pid}"),
                label: self
                    .extensions
                    .get(&id)
                    .and_then(|r| r.manifest.as_ref())
                    .map_or_else(|| id.clone(), |m| m.name.clone()),
                detail: "Code of the extension, in a process of its own".into(),
                facts,
                actions: Vec::new(),
                extensions: vec![id],
            });
        }
        // What service providers run (DS-005), each for one call.
        for (pid, owner) in self.service_supervisor().live() {
            let kind = owner.provider.strip_prefix("service:").unwrap_or_default();
            out.push(OwnedProcess {
                pid,
                kind: ResourceKind::Extension,
                owner: format!("{}:{pid}", owner.provider),
                label: self
                    .service_kinds()
                    .iter()
                    .find(|k| k.descriptor.id.as_str() == kind)
                    .map_or_else(|| kind.to_owned(), |k| k.descriptor.title.clone()),
                detail: owner.workspace.display().to_string(),
                facts: Vec::new(),
                actions: Vec::new(),
                extensions: extension_of(kind),
            });
        }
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
                    extensions: if kind == ResourceKind::VersionControl {
                        owners.of_vcs(&owner.provider)
                    } else {
                        Vec::new()
                    },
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
                extensions: Vec::new(),
            });
        }
        out
    }

    /// Every supervisor whose processes the monitor attributes.
    fn process_supervisors(&self) -> Vec<ide_process::Supervisor> {
        let mut all = vec![
            self.services.supervisor().clone(),
            self.task_supervisor(),
            self.debug_supervisor(),
            self.dependency_supervisor(),
            self.vcs_supervisor(),
            self.artifact_supervisor(),
            self.requirement_supervisor(),
            self.probe_supervisor(),
            self.service_supervisor(),
        ];
        all.extend(self.module_supervisor());
        all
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

/// The extension that declares a service, from the service's full id.
fn extension_of(service: &str) -> Vec<String> {
    service
        .split_once('/')
        .map(|(extension, _)| vec![extension.to_owned()])
        .unwrap_or_default()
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
            cpu_ns: Some(ticks * TICK),
            ..ProcessSample::default()
        }
    }

    /// One `USER_HZ` tick in nanoseconds, as Linux samples convert.
    const TICK: u64 = 10_000_000;

    fn owned(pid: u32, kind: ResourceKind, owner: &str) -> OwnedProcess {
        OwnedProcess {
            pid,
            kind,
            owner: owner.into(),
            label: owner.into(),
            detail: String::new(),
            facts: Vec::new(),
            actions: Vec::new(),
            extensions: Vec::new(),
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
            s.cpu_ns = s.cpu_ns.map(|t| t + 100 * TICK);
        }
        // pid 22 is a new process with the old number.
        later[5].start = Some(9999);
        later[5].cpu_ns = Some(50 * TICK);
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
        samples[2].cpu_ns = None;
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

    fn job(
        pid: u32,
        serial: u64,
        members: Option<Vec<u32>>,
        cpu_ms: u64,
    ) -> ide_process::TreeUsage {
        ide_process::TreeUsage {
            pid,
            serial,
            program: Some("java.exe".into()),
            active: Some(members.as_ref().map_or(1, |m| m.len() as u32)),
            members,
            cpu_ns: Some(cpu_ms * 1_000_000),
            root_working_set_kib: Some(4096),
            root_private_commit_kib: Some(1024),
        }
    }

    fn own_memory() -> ide_process::ProcessMemory {
        ide_process::ProcessMemory {
            working_set_kib: Some(90_000),
            private_commit_kib: Some(60_000),
        }
    }

    /// Windows: a job reports CPU for all its processes on its first one;
    /// memory is known for the first process only, so a row of several
    /// processes shows no memory sum rather than a partial one.
    #[test]
    fn job_trees_count_cpu_once_and_never_sum_partial_memory() {
        let owners = [
            owned(10, ResourceKind::LanguageService, "lsp:ra"),
            owned(20, ResourceKind::Task, "task:1"),
        ];
        let trees = [
            job(10, 1, Some(vec![10]), 0),
            job(20, 2, Some(vec![20, 21, 22]), 0),
        ];
        let (samples, truncated) = metrics::samples_from_jobs(1, own_memory(), &trees, 512);
        assert!(!truncated);
        assert_eq!(samples.len(), 5, "{samples:#?}");
        let (_, before) = attribute(1, &samples, &owners, None);
        let later_trees = [
            job(10, 1, Some(vec![10]), 500),
            job(20, 2, Some(vec![20, 21, 22]), 3000),
        ];
        let (later, _) = metrics::samples_from_jobs(1, own_memory(), &later_trees, 512);
        let (rows, _) = attribute(1, &later, &owners, Some((&before, Duration::from_secs(2))));
        let lsp = row(&rows, "lsp:ra");
        assert_eq!(lsp.processes, 1);
        assert_eq!(lsp.memory.working_set_kib, Some(4096));
        assert_eq!(lsp.memory.private_commit_kib, Some(1024));
        assert_eq!(lsp.memory.pss_kib, None, "never labelled PSS");
        assert!((lsp.cpu_percent.unwrap() - 25.0).abs() < 1e-6);
        let task = row(&rows, "task:1");
        assert_eq!(task.processes, 3);
        // The profilers tell a program they can record by its name.
        let names: Vec<&str> = task.members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["java.exe", "", ""]);
        // 3 s of CPU over 2 s for the whole job: counted once.
        assert!((task.cpu_percent.unwrap() - 150.0).abs() < 1e-6);
        assert_eq!(task.memory.working_set_kib, None, "no working-set sum");
        assert_eq!(task.memory.private_commit_kib, None, "members unmeasured");
        let sorite = row(&rows, "sorite");
        assert_eq!(sorite.memory.private_commit_kib, Some(60_000));
        assert_eq!(sorite.cpu_percent, None, "own CPU has no safe source");
        let (total, cpu) = totals(&later, &rows);
        assert_eq!(total, Memory::default(), "no misleading total");
        assert_eq!(cpu, None);
    }

    /// A job whose root pid was reused by a later tree starts its CPU
    /// again (the tree serial differs), and the process bound holds.
    #[test]
    fn a_reused_root_pid_is_a_new_tree_and_the_bound_holds() {
        let owners = [owned(20, ResourceKind::Task, "task:1")];
        let (first, _) =
            metrics::samples_from_jobs(1, own_memory(), &[job(20, 2, Some(vec![20]), 9000)], 512);
        let (_, before) = attribute(1, &first, &owners, None);
        let (second, _) =
            metrics::samples_from_jobs(1, own_memory(), &[job(20, 3, Some(vec![20]), 1000)], 512);
        let (rows, _) = attribute(1, &second, &owners, Some((&before, Duration::from_secs(1))));
        // Counted from the new tree's start, not 1000 - 9000 (or zero).
        assert!((row(&rows, "task:1").cpu_percent.unwrap() - 100.0).abs() < 1e-6);
        let many: Vec<u32> = (100..200).collect();
        let (bounded, truncated) =
            metrics::samples_from_jobs(1, own_memory(), &[job(100, 4, Some(many), 0)], 10);
        assert!(truncated);
        assert_eq!(bounded.len(), 10);
        // A process listed by two jobs (nested jobs) is counted once.
        let (once, _) = metrics::samples_from_jobs(
            1,
            own_memory(),
            &[
                job(20, 2, Some(vec![20, 21]), 0),
                job(30, 5, Some(vec![30, 21]), 0),
            ],
            512,
        );
        assert_eq!(once.iter().filter(|s| s.pid == 21).count(), 1);
    }

    #[test]
    fn measures_name_their_platform_and_only_summable_ones_total() {
        let measures = MemoryMeasure::for_platform();
        if cfg!(windows) {
            assert_eq!(
                measures,
                [MemoryMeasure::PrivateCommit, MemoryMeasure::WorkingSet]
            );
        } else if cfg!(target_os = "macos") {
            assert_eq!(measures, [MemoryMeasure::PhysFootprint, MemoryMeasure::Rss]);
        } else {
            assert_eq!(
                measures,
                [
                    MemoryMeasure::Pss,
                    MemoryMeasure::Private,
                    MemoryMeasure::Rss
                ]
            );
        }
        assert!(!MemoryMeasure::WorkingSet.label().contains("PSS"));
        assert!(!MemoryMeasure::PhysFootprint.label().contains("PSS"));
        for m in [
            MemoryMeasure::Rss,
            MemoryMeasure::WorkingSet,
            MemoryMeasure::PhysFootprint,
        ] {
            assert!(!m.sums(), "{m:?} counts shared pages more than once");
        }
    }
}
