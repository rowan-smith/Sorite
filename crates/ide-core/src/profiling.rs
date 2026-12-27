//! Profiling and benchmarks (Phase 3 031).
//!
//! **Profiles.** A run configuration of kind `profile` is started under
//! its ecosystem's profiler: the language's profiling provider (contract
//! 3.8) says how, the host runs that as a supervised task (trust,
//! output, cancellation) with the capture written into a private folder
//! made for it, then reads the capture with [`ide_profiling`] on a worker
//! thread. When the profiler writes a format only its own tools read,
//! the provider names a conversion (contract 3.9) that the host runs,
//! supervised and bounded, on that thread; frames that name no file are
//! then given to the provider to locate (contract 3.9), and only
//! locations inside the project are kept. A capture file can also be
//! imported. Each profile has
//! hotspots, a call tree and a flame-graph layout ([`ide_profiling`]);
//! two profiles that count the same thing can be compared.
//!
//! **Benchmarks.** Results files of established frameworks are read with
//! the workload, environment and configuration they ran under; a
//! benchmark run configuration can be run with its results file picked
//! up when it ends. Two runs are compared only when those match.
//!
//! **Privacy.** Captures hold function names, paths and arguments of the
//! person's code. They stay in private temporary folders for this session
//! (owner-only), are deleted when the person deletes the profile or
//! closes Sorite, are never uploaded, and leave the machine only when the
//! person exports one to a file they choose. A profile the person keeps
//! by name (P4-025, [`kept`]) is copied into an owner-only folder under
//! the cache until they delete it or it is older than
//! `profiling.kept_days`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::SystemTime;

use ide_languages::profiling::{
    CAPTURE_PLACEHOLDER, FrameQuery, MAX_LOCATED_FRAMES, MAX_PROFILE_ARGS, MAX_PROFILE_ENV,
    ProfilePlan, ProfileRequest,
};
use ide_languages::provider::{
    CancelToken, Invocation, LanguageProvider, ProjectDescriptor, ProviderRole, TaskAction,
};
use ide_profiling::bench::{self, BenchDelta, BenchmarkRun};
use ide_profiling::{FrameDelta, Profile};

use crate::Ide;
use crate::invalidations::Invalidation;
use crate::run_sessions::{RunMode, RunSessionId};
use crate::runconfig::RunKind;
use crate::shared_ids::RunId;
use crate::subsystem::{Cx, Subsystem};
use crate::task_requests::{EnvOverride, RunState, TaskCommand, TaskConfig, TaskId};

#[path = "profiling/kept.rs"]
pub mod kept;
#[path = "profiling/live.rs"]
mod live;

/// `[profiling]` settings (P4-025).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ProfilingSettings {
    /// Days a kept profile is kept; older ones are deleted when the list
    /// is next read.
    pub kept_days: u32,
}

/// The default of [`ProfilingSettings::kept_days`].
pub const DEFAULT_KEPT_DAYS: u32 = 30;

impl Default for ProfilingSettings {
    fn default() -> Self {
        Self {
            kept_days: DEFAULT_KEPT_DAYS,
        }
    }
}

/// Profiles kept; the oldest finished one (and its capture) goes first.
pub const MAX_PROFILES: usize = 16;
/// Benchmark runs kept.
pub const MAX_BENCHMARKS: usize = 32;
/// Largest benchmark results file read, in bytes.
pub const MAX_BENCHMARK_BYTES: u64 = 16 * 1024 * 1024;
/// File times are compared with this much slack.
const CLOCK_SLACK: std::time::Duration = std::time::Duration::from_secs(2);
/// How long a capture conversion may run.
const CONVERSION_TIME: std::time::Duration = std::time::Duration::from_secs(120);
/// Error lines of a failed conversion kept.
const CONVERSION_ERROR_LINES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProfileId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BenchmarkId(pub u64);

/// Where a profile came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileSource {
    /// A run configuration started under its profiler.
    Run { configuration: String, run: RunId },
    /// A program that ran already, recorded without restarting it
    /// (P4-037A).
    Attached {
        program: crate::shared_ids::ProgramId,
        pid: u32,
    },
    /// A capture file the person imported.
    Imported { path: PathBuf },
    /// A profile kept from an earlier session (P4-025); `from` says where
    /// it came from, in words.
    Kept { from: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileState {
    /// The program runs under the profiler.
    Running,
    /// The capture is being read.
    Reading,
    Ready,
    Failed(String),
    /// Cancelled: nothing was kept.
    Cancelled,
    /// Kept from an earlier session and not read yet: read when opened.
    Stored,
}

impl ProfileState {
    pub fn is_finished(&self) -> bool {
        !matches!(self, ProfileState::Running | ProfileState::Reading)
    }
}

/// A profile as listed.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileEntry {
    pub id: ProfileId,
    pub label: String,
    /// The profiler or format (`Node --cpu-prof`, `Folded stacks`).
    pub profiler: String,
    /// What a profiled run was asked to measure (P4-025); imported
    /// profiles say what they measure through their summary's unit.
    pub kind: Option<ide_languages::profiling::ProfileKind>,
    pub source: ProfileSource,
    pub state: ProfileState,
    pub started: SystemTime,
    /// Who answers for the capture (the person; an agent session once
    /// agents may profile, AG-014).
    pub holder: ide_process::Holder,
    /// Set once read.
    pub summary: Option<ProfileSummary>,
    /// Kept between sessions under this name (P4-025).
    pub kept: Option<KeptProfile>,
}

/// A profile the person keeps by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptProfile {
    pub name: String,
    pub at: SystemTime,
    /// The copy is written (`false` while it is being written).
    pub saved: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileSummary {
    pub format: ide_profiling::Format,
    pub unit: ide_profiling::Unit,
    pub total: u64,
    pub stacks: u64,
    pub frames: usize,
    /// Cut or dropped by a bound: the profile is incomplete when non-zero.
    pub dropped: u64,
    pub duration_ns: Option<u64>,
}

/// A benchmark run as listed.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchmarkEntry {
    pub id: BenchmarkId,
    pub label: String,
    /// The results file read (or to be read).
    pub path: PathBuf,
    pub state: ProfileState,
    pub framework: Option<bench::Framework>,
    pub results: usize,
}

struct Entry {
    view: ProfileEntry,
    profile: Option<Arc<Profile>>,
    /// The private folder of a profiled run; dropping it deletes the
    /// capture.
    folder: Option<tempfile::TempDir>,
    /// The capture file (inside `folder`, or the imported file).
    capture: Option<PathBuf>,
    plan: Option<ProfilePlan>,
    /// The folder the profiled program ran in (relative source paths).
    home: Option<PathBuf>,
    stopped: bool,
    reading: Option<Receiver<ReadResult>>,
    /// Frame locations the provider found (kept with the profile).
    located: Vec<kept::Located>,
    /// The provider and project of a profiled run, for conversion and
    /// frame locations.
    origin: Option<Origin>,
    /// Ends a conversion in progress when the profile is cancelled,
    /// deleted or dropped.
    cancel: CancelToken,
    /// The file the profile was read from: the converted capture when
    /// there was a conversion (inside `folder`), else the capture.
    readable: Option<PathBuf>,
    /// The kept copy's folder.
    kept_dir: Option<PathBuf>,
    /// The recording of a program that ran already, while it lasts.
    recording: Option<live::Recording>,
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Clone)]
struct Origin {
    provider: Arc<dyn LanguageProvider>,
    project: ProjectDescriptor,
    request: ProfileRequest,
}

/// What a worker does with a capture: convert it if the plan says so,
/// read it, then have frames without a file located.
struct ReadJob {
    path: PathBuf,
    convert: Option<Conversion>,
    origin: Option<Origin>,
    /// Frame locations a provider found when the profile was first read,
    /// applied to a kept profile's frames (by index, when the name
    /// matches) since it is read without the provider.
    located: Vec<kept::Located>,
    waker: Arc<dyn Fn() + Send + Sync>,
}

/// What a reader returns: the profile, the file it can be read from
/// again, and the frame locations its provider found.
type ReadResult = Result<(Profile, PathBuf, Vec<kept::Located>), String>;

struct Conversion {
    invocation: Invocation,
    requires: String,
    /// The file the conversion writes, when it writes one rather than
    /// standard output (inside the private folder).
    output: Option<PathBuf>,
    /// The capture's private folder: the conversion runs there.
    folder: PathBuf,
    root: PathBuf,
    path: Vec<PathBuf>,
    homes: Vec<(String, PathBuf)>,
    supervisor: ide_process::Supervisor,
    cancel: CancelToken,
    owner: String,
    /// Who answers for the capture: what a program wrote under an agent
    /// session's limits is converted under them too.
    holder: ide_process::Holder,
}

struct BenchEntry {
    view: BenchmarkEntry,
    run: Option<BenchmarkRun>,
    /// A benchmark run configuration whose results file is read when its
    /// session ends.
    session: Option<RunSessionId>,
    workload: String,
    /// When the entry was made; a results file older than this is stale.
    started: SystemTime,
}

/// The capture folder of a cancelled run. Windows deletes no file a program
/// has open, so there the folder goes once the run has ended.
struct Leaving {
    run: RunId,
    folder: tempfile::TempDir,
}

impl Leaving {
    /// Delete what can be deleted. Whether something is left.
    fn remove(&self) -> bool {
        let _ = std::fs::remove_dir_all(self.folder.path());
        self.folder.path().exists()
    }
}

/// What a kept-profile file operation did, from its worker.
enum KeptDone {
    Kept(ProfileId, Result<PathBuf, String>),
    Renamed(ProfileId, String, Result<(), String>),
    Listed(Vec<(PathBuf, kept::Meta)>, usize),
    Removed(Result<(), String>),
}

/// The profiling subsystem: profiles and benchmark runs of this session.
pub(crate) struct ProfilingState {
    entries: Vec<Entry>,
    benchmarks: Vec<BenchEntry>,
    leaving: Vec<Leaving>,
    next: u64,
    /// Kept-profile file operations in flight.
    kept_ops: Vec<Receiver<KeptDone>>,
    /// The kept profiles were listed this session.
    restored: bool,
    /// The last kept-profile operation that failed.
    kept_error: Option<String>,
}

impl ProfilingState {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
            benchmarks: Vec::new(),
            leaving: Vec::new(),
            next: 1,
            kept_ops: Vec::new(),
            restored: false,
            kept_error: None,
        }
    }

    fn next_id(&mut self) -> u64 {
        let id = self.next;
        self.next += 1;
        id
    }

    fn entry(&self, id: ProfileId) -> Option<&Entry> {
        self.entries.iter().find(|e| e.view.id == id)
    }

    fn entry_mut(&mut self, id: ProfileId) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.view.id == id)
    }

    /// Make room for one more: the oldest finished profile goes. Kept
    /// profiles are bounded on their own ([`kept::MAX_KEPT`]).
    fn make_room(&mut self) -> Result<(), String> {
        if self.entries.iter().filter(|e| e.kept_dir.is_none()).count() < MAX_PROFILES {
            return Ok(());
        }
        let oldest = self
            .entries
            .iter()
            .position(|e| {
                e.view.state.is_finished() && e.kept_dir.is_none() && e.view.kept.is_none()
            })
            .ok_or_else(|| format!("{MAX_PROFILES} profiles are in progress; stop one first"))?;
        self.entries.remove(oldest);
        Ok(())
    }

    fn has_pending(&self) -> bool {
        !self.kept_ops.is_empty()
            || self.entries.iter().any(|e| !e.view.state.is_finished())
            || self.benchmarks.iter().any(|b| !b.view.state.is_finished())
    }
}

impl Subsystem for ProfilingState {
    fn poll(&mut self, _cx: &mut Cx<'_>) {
        // Runs and readings move on in `Ide::profiling_tick`, which needs
        // the task owner's view of each run.
    }

    fn shutdown(&mut self) {
        // Dropping the entries deletes every capture folder; readers own
        // their bytes and end on their own.
        self.entries.clear();
        self.benchmarks.clear();
        self.leaving.clear();
    }
}

/// Read a capture on a worker thread, bounded by its size; the waker
/// brings the owner back when it is done.
fn start_reading(job: ReadJob) -> Receiver<ReadResult> {
    let (tx, rx) = mpsc::channel();
    let waker = Arc::clone(&job.waker);
    let spawned = std::thread::Builder::new()
        .name("profile-reader".into())
        .spawn(move || {
            let result = read_job(&job);
            let _ = tx.send(result);
            (job.waker)();
        });
    if let Err(e) = spawned {
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(Err(format!("could not start reading: {e}")));
        waker();
        return rx;
    }
    rx
}

/// Read (converting first when the plan says so); also returns the file
/// the profile can be read from again: a converted capture is written
/// beside the original in its private folder, so a kept copy needs no
/// tool.
fn read_job(job: &ReadJob) -> ReadResult {
    let name = job
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (bytes, readable) = match &job.convert {
        Some(conversion) => {
            let bytes = convert(conversion, &job.path)?;
            let readable = match &conversion.output {
                Some(output) => output.clone(),
                None => {
                    let out = conversion.folder.join(format!("converted-{name}.txt"));
                    std::fs::write(&out, &bytes)
                        .map_err(|e| format!("could not keep the converted capture: {e}"))?;
                    out
                }
            };
            (bytes, readable)
        }
        None => (read_capture_bytes(&job.path)?, job.path.clone()),
    };
    let mut profile = ide_profiling::read(&bytes, &name).map_err(|e| e.0)?;
    drop(bytes);
    let mut located = Vec::new();
    if let Some(origin) = &job.origin {
        located = locate_frames(&mut profile, origin);
    }
    for l in &job.located {
        if let Some(frame) = profile.frames.get_mut(l.frame as usize)
            && frame.name == l.name
            && frame.known
        {
            frame.file = Some(l.file.clone());
            frame.line = l.line;
        }
    }
    if !job.located.is_empty() {
        located = job.located.clone();
    }
    Ok((profile, readable, located))
}

fn read_capture_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    if meta.len() > ide_profiling::MAX_CAPTURE_BYTES as u64 {
        return Err(format!(
            "the capture is {} MiB; at most {} MiB is read",
            meta.len() / (1024 * 1024),
            ide_profiling::MAX_CAPTURE_BYTES / (1024 * 1024)
        ));
    }
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Run the provider's conversion on `capture`: supervised, in the
/// capture's folder, with output bounded like a capture.
fn convert(c: &Conversion, capture: &Path) -> Result<Vec<u8>, String> {
    use crate::tool_runs::{ToolError, ToolRun, run_tool};
    let capture = capture.to_string_lossy();
    let mut invocation = c.invocation.clone();
    for arg in &mut invocation.args {
        *arg = arg.replace(CAPTURE_PLACEHOLDER, &capture);
    }
    let report = run_tool(&ToolRun {
        invocation: &invocation,
        root: &c.root,
        cwd_base: &c.folder,
        path: &c.path,
        homes: &c.homes,
        supervisor: &c.supervisor,
        cancel: &c.cancel,
        owner: c.owner.clone(),
        operation: 0,
        holder: c.holder,
        deadline: CONVERSION_TIME,
        limit: ide_profiling::MAX_CAPTURE_BYTES,
        stderr_lines: CONVERSION_ERROR_LINES,
    })
    .map_err(|e| match e {
        ToolError::Cancelled => "cancelled".to_owned(),
        ToolError::Missing(why) => format!("{why}; converting the capture needs {}", c.requires),
        ToolError::Refused(why) | ToolError::Failed(why) => {
            format!("the capture could not be converted: {why}")
        }
    })?;
    if !report.success {
        let why = report
            .stderr_tail
            .iter()
            .map(|l| l.trim())
            .find(|l| !l.is_empty())
            .unwrap_or("no message");
        return Err(format!(
            "the capture could not be converted ({}): {why}",
            report.status
        ));
    }
    if let Some(output) = &c.output {
        return read_capture_bytes(output)
            .map_err(|why| format!("the converted capture could not be read: {why}"));
    }
    if report.stdout_truncated {
        return Err(format!(
            "the converted capture is larger than the {} MiB that is read",
            ide_profiling::MAX_CAPTURE_BYTES / (1024 * 1024)
        ));
    }
    Ok(report.stdout)
}

/// Give frames that name no file to the provider; keep only locations
/// inside the project (absolute, without `..`).
fn locate_frames(profile: &mut Profile, origin: &Origin) -> Vec<kept::Located> {
    let wanted: Vec<usize> = profile
        .frames
        .iter()
        .enumerate()
        .filter(|(_, f)| f.known && f.file.is_none())
        .map(|(i, _)| i)
        .take(MAX_LOCATED_FRAMES)
        .collect();
    let mut located = Vec::new();
    if wanted.is_empty() {
        return located;
    }
    let queries: Vec<FrameQuery> = wanted
        .iter()
        .map(|&i| FrameQuery {
            name: profile.frames[i].name.clone(),
            line: profile.frames[i].line,
        })
        .collect();
    let found = origin
        .provider
        .locate_profile_frames(&origin.project, &origin.request, &queries);
    for (&i, source) in wanted.iter().zip(found) {
        let Some(source) = source else { continue };
        let inside = source.path.is_absolute()
            && source.path.starts_with(&origin.project.root)
            && !source
                .path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir));
        if !inside {
            continue;
        }
        let frame = &mut profile.frames[i];
        frame.file = Some(source.path.to_string_lossy().into_owned());
        if source.line.is_some() {
            frame.line = source.line;
        }
        located.push(kept::Located {
            frame: i as u32,
            name: frame.name.clone(),
            file: frame.file.clone().unwrap_or_default(),
            line: frame.line,
        });
    }
    located
}

fn summary(p: &Profile) -> ProfileSummary {
    ProfileSummary {
        format: p.format,
        unit: p.unit,
        total: p.total(),
        stacks: p.stacks,
        frames: p.frames.len().saturating_sub(1),
        dropped: p.dropped,
        duration_ns: p.duration_ns,
    }
}

/// The newest file at `capture` (a file, or a folder's files) written at
/// or after `since`.
fn fresh_capture(capture: &Path, since: SystemTime) -> Option<PathBuf> {
    let fresh = |p: &Path| {
        std::fs::metadata(p)
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .filter(|t| *t + CLOCK_SLACK >= since)
    };
    if capture.is_file() {
        return fresh(capture).map(|_| capture.to_path_buf());
    }
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(capture).ok()?.flatten().take(1_000) {
        let path = entry.path();
        if let Some(t) = fresh(&path)
            && best.as_ref().is_none_or(|(b, _)| t > *b)
        {
            best = Some((t, path));
        }
    }
    best.map(|(_, p)| p)
}

impl Ide {
    // ---- profiles ---------------------------------------------------------------

    /// Profiles of this session, newest last.
    pub fn performance_profiles(&self) -> Vec<ProfileEntry> {
        self.profiling
            .entries
            .iter()
            .map(|e| e.view.clone())
            .collect()
    }

    /// A profile that has been read.
    pub fn performance_profile(&self, id: ProfileId) -> Option<Arc<Profile>> {
        self.profiling.entry(id).and_then(|e| e.profile.clone())
    }

    /// The private folder a profiled run writes its capture into, while
    /// it is kept (gone once the profile is cancelled, failed or deleted).
    pub fn profile_capture_folder(&self, id: ProfileId) -> Option<PathBuf> {
        self.profiling
            .entry(id)
            .and_then(|e| e.folder.as_ref())
            .map(|f| f.path().to_path_buf())
    }

    /// Start the run configuration `id` (of kind `profile`) under its
    /// language's profiler. Refused before anything starts when the
    /// configuration is not a profile one, names no project, its language
    /// has no profiler or the provider refuses the target; the task
    /// subsystem then checks trust as for any run.
    pub fn profile_run_configuration(&mut self, id: &str) -> Result<ProfileId, String> {
        self.profile_run_configuration_held(id, ide_process::Holder::Person)
    }

    /// [`Ide::profile_run_configuration`] for `holder` (an agent session's
    /// capture, AG-014): the profiled program's tree and the profile
    /// answer to it.
    pub(crate) fn profile_run_configuration_held(
        &mut self,
        id: &str,
        holder: ide_process::Holder,
    ) -> Result<ProfileId, String> {
        let config = self
            .run_configuration(id)
            .ok_or("no such configuration")?
            .config
            .clone();
        if config.kind != RunKind::Profile {
            return Err(format!(
                "{} is not a profile configuration (its type is `{}`)",
                config.name, config.kind
            ));
        }
        let project_id = config
            .project
            .clone()
            .ok_or_else(|| format!("{} names no project", config.name))?;
        if self.current_or_stale_projects().is_none() {
            return Err("projects have not been discovered yet; open the project first".into());
        }
        let project = self
            .project(&project_id)
            .cloned()
            .ok_or_else(|| format!("the project `{project_id}` is not open"))?;
        let provider = self
            .languages
            .get(&project.language)
            .and_then(|l| l.providers.get(ProviderRole::Profiling))
            .and_then(|id| self.providers.get(id))
            .filter(|p| p.roles().contains(&ProviderRole::Profiling))
            .cloned()
            .ok_or_else(|| {
                format!(
                    "{} has no profiler in Sorite yet",
                    project.language.as_str()
                )
            })?;
        self.launch_toolchain(&project)?;
        let home = self.configuration_folder(&config)?;
        let cwd = config
            .cwd
            .as_deref()
            .map_or_else(|| project.root.clone(), |c| home.join(c));
        let folder =
            crate::tool_runs::private_folder(&self.config_paths().cache_base(), "sorite-profile-")
                .map_err(|e| format!("could not make a private folder for the capture: {e}"))?;
        let request = ProfileRequest {
            target: config.target.clone().or(config.program.clone()),
            args: config.args.clone(),
            cwd: cwd.clone(),
            folder: folder.path().to_path_buf(),
            kind: config.profile_kind.into(),
        };
        let plan = provider
            .profile(&project, &request)
            .map_err(|e| e.to_string())?;
        if plan.args.len() > MAX_PROFILE_ARGS
            || plan.env.len() > MAX_PROFILE_ENV
            || plan
                .convert
                .as_ref()
                .is_some_and(|c| c.args.len() > MAX_PROFILE_ARGS)
        {
            return Err("the profiler's command is larger than the contract allows".into());
        }
        if !plan.capture.starts_with(folder.path())
            || plan
                .convert
                .as_ref()
                .and_then(|c| c.output.as_ref())
                .is_some_and(|o| !o.starts_with(folder.path()))
        {
            return Err("the profiler would write its capture outside the private folder".into());
        }
        let mut env = self.resolved_env(&config)?;
        self.add_project_env(Some(&project.id), &mut env)?;
        env.extend(plan.env.iter().map(|(name, value)| EnvOverride {
            name: name.clone(),
            value: value.clone(),
            secret: false,
        }));
        let task = TaskConfig {
            id: TaskId(format!("profile:{}", config.id)),
            label: format!("Profile {}", config.name),
            action: TaskAction::Run,
            project: None,
            target: None,
            command: TaskCommand::Custom {
                program: plan.program.clone(),
                args: plan.args.clone(),
            },
            extra_args: Vec::new(),
            // Relative to `home`, the folder the task runs from.
            cwd: Some(
                cwd.strip_prefix(&home)
                    .map_err(|_| {
                        format!(
                            "{} is outside the configuration's folder {}",
                            cwd.display(),
                            home.display()
                        )
                    })?
                    .to_path_buf(),
            ),
            env,
            configuration: None,
            terminal: false,
            problems: None,
        };
        self.profiling.make_room()?;
        let started = SystemTime::now();
        let run = self.run_task_config_held(task, Some(&home), holder)?;
        let pid = ProfileId(self.profiling.next_id());
        self.profiling.entries.push(Entry {
            view: ProfileEntry {
                id: pid,
                label: config.name.clone(),
                profiler: plan.profiler.clone(),
                kind: Some(request.kind),
                source: ProfileSource::Run {
                    configuration: config.id.clone(),
                    run,
                },
                state: ProfileState::Running,
                started,
                holder,
                summary: None,
                kept: None,
            },
            profile: None,
            folder: Some(folder),
            capture: None,
            plan: Some(plan),
            home: Some(home),
            stopped: false,
            reading: None,
            located: Vec::new(),
            origin: Some(Origin {
                provider,
                project,
                request,
            }),
            cancel: CancelToken::new(),
            readable: None,
            kept_dir: None,
            recording: None,
        });
        self.mark(Invalidation::Profiling);
        self.notify_profile(pid, &format!("Profile {}", config.name));
        Ok(pid)
    }

    /// Progress and the outcome of a profile go through the notification
    /// service; cancelling the notification cancels the profile.
    fn notify_profile(&mut self, id: ProfileId, title: &str) {
        use crate::notifications as n;
        let mut spec = n::NotificationSpec::new(
            n::NotificationLevel::Info,
            n::NotificationSource::Subsystem("profiling"),
            title,
            "Running",
        );
        spec.progress = Some(n::NotificationProgress {
            fraction: None,
            cancellable: true,
            steps: Vec::new(),
        });
        spec.target = Some(n::NotificationTarget::View("profiler".into()));
        spec.awaited = true;
        spec.key = Some(format!("profile:{}", id.0));
        self.notify_operation(spec, Some(n::Operation::Profile(id)));
    }

    /// Finish a profile's notification once it has an outcome.
    pub(crate) fn sync_profile_notification(
        &mut self,
        id: crate::notifications::NotificationId,
        profile: ProfileId,
    ) {
        use crate::notifications::NotificationLevel as L;
        let Some(entry) = self.profiling.entry(profile) else {
            self.finish_notification(id, L::Info, "No longer kept");
            return;
        };
        let (level, text) = match &entry.view.state {
            ProfileState::Running => return,
            ProfileState::Reading => {
                const READING: &str = "Reading the capture";
                if self.notification(id).is_some_and(|n| n.text != READING) {
                    self.notification_progress(id, None, Some(READING));
                }
                return;
            }
            ProfileState::Ready => match &entry.view.summary {
                Some(s) if s.dropped > 0 => (
                    L::Warning,
                    format!(
                        "Incomplete: {} stacks over a bound were left out",
                        s.dropped
                    ),
                ),
                _ => (L::Success, "Ready".to_owned()),
            },
            ProfileState::Failed(why) => (L::Error, why.clone()),
            ProfileState::Cancelled => (L::Info, "Cancelled".to_owned()),
            ProfileState::Stored => (L::Info, "Kept".to_owned()),
        };
        self.finish_notification(id, level, &text);
    }

    /// Whether profile `id` runs, answered for by `holder` (AG-014).
    pub(crate) fn profiling_entry_running(
        &self,
        id: ProfileId,
        holder: ide_process::Holder,
    ) -> bool {
        self.profiling
            .entry(id)
            .is_some_and(|e| e.view.state == ProfileState::Running && e.view.holder == holder)
    }

    /// Who answers for profile `id` (the person again after an agent
    /// session ends, AG-014).
    pub(crate) fn set_profile_holder(&mut self, id: ProfileId, holder: ide_process::Holder) {
        if let Some(e) = self.profiling.entry_mut(id) {
            e.view.holder = holder;
            self.mark(Invalidation::Profiling);
        }
    }

    /// Stop a profiled program and keep what the profiler wrote (some
    /// profilers write nothing when stopped early; the profile then says
    /// so).
    pub fn stop_profile(&mut self, id: ProfileId) -> Result<(), String> {
        let entry = self.profiling.entry_mut(id).ok_or("no such profile")?;
        if entry.view.state != ProfileState::Running {
            return Err("the profiled program is not running".into());
        }
        if let Some(recording) = &mut entry.recording {
            // The program goes on; the next turn ends the recording.
            recording.request_stop();
            (self.waker)();
            return Ok(());
        }
        let ProfileSource::Run { run, .. } = entry.view.source else {
            return Err("an imported profile has nothing running".into());
        };
        entry.stopped = true;
        self.cancel_task(run);
        Ok(())
    }

    /// Cancel a profile: stop its program if it runs, stop reading, and
    /// delete its capture.
    pub fn cancel_profile(&mut self, id: ProfileId) -> Result<(), String> {
        let entry = self.profiling.entry_mut(id).ok_or("no such profile")?;
        if entry.view.state.is_finished() {
            return Err("the profile has finished; delete it instead".into());
        }
        let run = match entry.view.source {
            ProfileSource::Run { run, .. } if entry.view.state == ProfileState::Running => {
                Some(run)
            }
            _ => None,
        };
        entry.view.state = ProfileState::Cancelled;
        entry.cancel.cancel();
        entry.reading = None;
        entry.profile = None;
        entry.capture = None;
        let folder = entry.folder.take();
        if let Some(recording) = entry.recording.take() {
            live::discard(recording, folder);
        } else if let (Some(run), Some(folder)) = (run, folder) {
            let leaving = Leaving { run, folder };
            if leaving.remove() {
                self.profiling.leaving.push(leaving);
            }
        } // else dropping the folder deletes the capture
        if let Some(run) = run {
            self.cancel_task(run);
        }
        self.mark(Invalidation::Profiling);
        Ok(())
    }

    /// Forget a profile and delete its capture (an imported file is the
    /// person's and stays). A running profile is cancelled first.
    pub fn delete_profile(&mut self, id: ProfileId) -> Result<(), String> {
        if self
            .profiling
            .entry(id)
            .is_some_and(|e| !e.view.state.is_finished())
        {
            self.cancel_profile(id)?;
        }
        let pos = self
            .profiling
            .entries
            .iter()
            .position(|e| e.view.id == id)
            .ok_or("no such profile")?;
        let entry = self.profiling.entries.remove(pos);
        if let Some(dir) = entry.kept_dir.clone() {
            self.spawn_kept("profile-delete", move || {
                KeptDone::Removed(kept::remove(&dir))
            });
        }
        self.mark(Invalidation::Profiling);
        Ok(())
    }

    fn kept_base(&self) -> PathBuf {
        self.config_paths().cache_base().join("profiles")
    }

    /// Run a kept-profile file operation on a worker.
    fn spawn_kept(&mut self, name: &str, work: impl FnOnce() -> KeptDone + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let waker = Arc::clone(&self.waker);
        match std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let _ = tx.send(work());
                waker();
            }) {
            Ok(_) => self.profiling.kept_ops.push(rx),
            Err(e) => {
                self.profiling.kept_error = Some(format!("could not start {name}: {e}"));
            }
        }
    }

    /// Keep a read profile between sessions under `name` (P4-025): its
    /// readable capture is copied, on a worker, into an owner-only folder
    /// under the cache.
    pub fn keep_profile(&mut self, id: ProfileId, name: &str) -> Result<(), String> {
        let name = kept::name(name)?;
        let base = self.kept_base();
        let entry = self.profiling.entry_mut(id).ok_or("no such profile")?;
        if entry.view.kept.is_some() {
            return Err("the profile is already kept; rename it instead".into());
        }
        if entry.view.state != ProfileState::Ready {
            return Err("only a read profile can be kept".into());
        }
        let readable = entry
            .readable
            .clone()
            .ok_or("the profile has no capture to keep")?;
        let kind = entry.view.kind.map(|k| match k {
            ide_languages::profiling::ProfileKind::Cpu => "cpu",
            ide_languages::profiling::ProfileKind::Allocations => "allocations",
        });
        let mut meta = kept::new_meta(
            name.clone(),
            entry.view.profiler.clone(),
            kind,
            source_text(&entry.view.source),
        );
        meta.home = entry.home.clone();
        meta.located = entry.located.clone();
        entry.view.kept = Some(KeptProfile {
            name,
            at: meta.kept_time(),
            saved: false,
        });
        self.spawn_kept("profile-keep", move || {
            KeptDone::Kept(id, kept::keep(&base, &readable, meta))
        });
        self.mark(Invalidation::Profiling);
        Ok(())
    }

    /// Give a kept profile a new name.
    pub fn rename_kept_profile(&mut self, id: ProfileId, name: &str) -> Result<(), String> {
        let name = kept::name(name)?;
        let entry = self.profiling.entry(id).ok_or("no such profile")?;
        let dir = entry
            .kept_dir
            .clone()
            .ok_or("the profile is not kept (or its copy is still being written)")?;
        self.spawn_kept("profile-rename", move || {
            let result = kept::rename(&dir, &name);
            KeptDone::Renamed(id, name, result)
        });
        Ok(())
    }

    /// List the kept profiles once this session (when the Profiler is
    /// first shown), deleting those past `profiling.kept_days` or
    /// [`kept::MAX_KEPT`]. They are read only when opened.
    pub fn restore_kept_profiles(&mut self) {
        if self.profiling.restored {
            return;
        }
        self.profiling.restored = true;
        let base = self.kept_base();
        let days = self.settings.profiling.kept_days;
        self.spawn_kept("profile-list", move || {
            let (list, removed) = kept::list(&base, days, kept::now_secs());
            KeptDone::Listed(list, removed)
        });
    }

    /// Read a kept profile listed from an earlier session.
    pub fn open_kept_profile(&mut self, id: ProfileId) -> Result<(), String> {
        let waker = Arc::clone(&self.waker);
        let entry = self.profiling.entry_mut(id).ok_or("no such profile")?;
        if entry.view.state != ProfileState::Stored {
            return Ok(());
        }
        let path = entry
            .capture
            .clone()
            .ok_or("the kept profile has no capture")?;
        let located = entry.located.clone();
        entry.view.state = ProfileState::Reading;
        entry.reading = Some(start_reading(ReadJob {
            path,
            convert: None,
            origin: None,
            located,
            waker,
        }));
        self.mark(Invalidation::Profiling);
        Ok(())
    }

    /// The last kept-profile file operation that failed, if any.
    pub fn kept_profiles_error(&self) -> Option<&str> {
        self.profiling.kept_error.as_deref()
    }

    /// What makes two read profiles hard to compare, without refusing
    /// (P4-025): different profilers or configurations, incomplete
    /// profiles. [`Ide::compare_profiles`] refuses what cannot be compared.
    pub fn profile_comparison_notes(&self, before: ProfileId, after: ProfileId) -> Vec<String> {
        let (Some(a), Some(b)) = (self.profiling.entry(before), self.profiling.entry(after)) else {
            return Vec::new();
        };
        let mut notes = Vec::new();
        if a.view.profiler != b.view.profiler {
            notes.push(format!(
                "recorded with different profilers ({} and {})",
                a.view.profiler, b.view.profiler
            ));
        }
        let configuration = |s: &ProfileSource| match s {
            ProfileSource::Run { configuration, .. } => Some(configuration.clone()),
            _ => None,
        };
        if let (Some(x), Some(y)) = (configuration(&a.view.source), configuration(&b.view.source))
            && x != y
        {
            notes.push(format!("from different run configurations ({x} and {y})"));
        }
        for (which, e) in [("first", a), ("second", b)] {
            if let Some(s) = e.view.summary.as_ref().filter(|s| s.dropped > 0) {
                notes.push(format!(
                    "the {which} profile is incomplete ({} stacks cut by a bound)",
                    s.dropped
                ));
            }
        }
        notes
    }

    /// Read a capture file (folded stacks, Chrome `.cpuprofile`,
    /// speedscope). Reading happens on a worker thread; runs nothing.
    pub fn import_profile(&mut self, path: &Path) -> Result<ProfileId, String> {
        if !path.is_file() {
            return Err(format!("{} is not a file", path.display()));
        }
        self.profiling.make_room()?;
        let id = ProfileId(self.profiling.next_id());
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        self.profiling.entries.push(Entry {
            view: ProfileEntry {
                id,
                label,
                profiler: "Imported".into(),
                kind: None,
                source: ProfileSource::Imported {
                    path: path.to_path_buf(),
                },
                state: ProfileState::Reading,
                started: SystemTime::now(),
                holder: ide_process::Holder::Person,
                summary: None,
                kept: None,
            },
            profile: None,
            folder: None,
            capture: Some(path.to_path_buf()),
            plan: None,
            home: path.parent().map(Path::to_path_buf),
            stopped: false,
            located: Vec::new(),
            reading: Some(start_reading(ReadJob {
                path: path.to_path_buf(),
                convert: None,
                origin: None,
                located: Vec::new(),
                waker: Arc::clone(&self.waker),
            })),
            origin: None,
            cancel: CancelToken::new(),
            readable: None,
            kept_dir: None,
            recording: None,
        });
        self.mark(Invalidation::Profiling);
        let title = format!(
            "Import {}",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        );
        self.notify_profile(id, &title);
        Ok(id)
    }

    /// Copy a profile's capture to `dest`, a file the person chose: the
    /// only way a capture leaves Sorite. An existing file is not replaced.
    pub fn export_profile(&self, id: ProfileId, dest: &Path) -> Result<(), String> {
        let entry = self.profiling.entry(id).ok_or("no such profile")?;
        let capture = entry.capture.as_ref().ok_or("the profile has no capture")?;
        if dest.exists() {
            return Err(format!("{} exists; choose another name", dest.display()));
        }
        std::fs::copy(capture, dest)
            .map(|_| ())
            .map_err(|e| format!("could not copy the capture: {e}"))
    }

    /// Compare two read profiles by each function's share of its total.
    pub fn compare_profiles(
        &self,
        before: ProfileId,
        after: ProfileId,
    ) -> Result<Vec<FrameDelta>, String> {
        let a = self
            .performance_profile(before)
            .ok_or("the first profile is not read")?;
        let b = self
            .performance_profile(after)
            .ok_or("the second profile is not read")?;
        // Allocation formats count different things (live at exit, at the
        // peak, sampled allocations): bytes of one are not bytes of the
        // other.
        if a.unit == ide_profiling::Unit::Bytes && a.format != b.format {
            return Err(format!(
                "a {} profile and a {} profile count different bytes",
                a.format.label(),
                b.format.label()
            ));
        }
        ide_profiling::compare(&a, &b).map_err(|e| e.to_string())
    }

    /// Where `frame` of profile `id` is in the workspace: a known frame
    /// whose file is (after removing a `file://` prefix, and relative to
    /// the folder the program ran in) a file inside an open folder.
    /// Refused otherwise, with the reason: frames are never guessed.
    pub fn profile_frame_location(
        &self,
        id: ProfileId,
        frame: u32,
    ) -> Result<(PathBuf, Option<u32>), String> {
        let entry = self.profiling.entry(id).ok_or("no such profile")?;
        let profile = entry.profile.as_ref().ok_or("the profile is not read")?;
        let f = profile.frames.get(frame as usize).ok_or("no such frame")?;
        if !f.known {
            return Err("the profiler could not name this frame".into());
        }
        let file = f
            .file
            .as_deref()
            .ok_or("the profiler gave no file for this frame")?;
        let file = file_url_path(file).ok_or("the profiler's file name is not a local file")?;
        let path = Path::new(&file);
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            entry
                .home
                .as_ref()
                .map(|h| h.join(path))
                .ok_or("the profile has no folder to resolve relative paths in")?
        };
        let path = crate::workspace::canonicalize(&path)
            .map_err(|_| format!("{} does not exist here", path.display()))?;
        if self.owner_root(&path).is_none() {
            return Err(format!("{} is outside the open folders", path.display()));
        }
        if !path.is_file() {
            return Err(format!("{} is not a file", path.display()));
        }
        Ok((path, f.line))
    }

    // ---- benchmarks ---------------------------------------------------------------

    pub fn benchmarks(&self) -> Vec<BenchmarkEntry> {
        self.profiling
            .benchmarks
            .iter()
            .map(|b| b.view.clone())
            .collect()
    }

    pub fn benchmark_run(&self, id: BenchmarkId) -> Option<&BenchmarkRun> {
        self.profiling
            .benchmarks
            .iter()
            .find(|b| b.view.id == id)
            .and_then(|b| b.run.as_ref())
    }

    /// Read a benchmark results file (Google Benchmark or pytest-benchmark
    /// JSON, or a Criterion `estimates.json`). `workload` names what ran;
    /// runs are compared only with runs of the same workload.
    pub fn import_benchmark(&mut self, path: &Path, workload: &str) -> Result<BenchmarkId, String> {
        let run = read_benchmark(path, workload)?;
        let id = self.push_benchmark(path, workload, Some(run), None)?;
        Ok(id)
    }

    /// Run the benchmark configuration `id` and read `results` (the file
    /// its framework writes) when it ends. The run goes through the run
    /// configuration's own checks; a file not written by this run is
    /// never read as its result.
    pub fn run_benchmark(&mut self, id: &str, results: &Path) -> Result<BenchmarkId, String> {
        let config = self
            .run_configuration(id)
            .ok_or("no such configuration")?
            .config
            .clone();
        if config.kind != RunKind::Benchmark {
            return Err(format!("{} is not a benchmark configuration", config.name));
        }
        let session = self.start_run_configuration(id, RunMode::Run)?;
        self.push_benchmark(results, &config.name, None, Some(session))
    }

    fn push_benchmark(
        &mut self,
        path: &Path,
        workload: &str,
        run: Option<BenchmarkRun>,
        session: Option<RunSessionId>,
    ) -> Result<BenchmarkId, String> {
        let b = &mut self.profiling.benchmarks;
        if b.len() >= MAX_BENCHMARKS {
            let oldest = b
                .iter()
                .position(|e| e.view.state.is_finished())
                .ok_or("too many benchmark runs are in progress")?;
            b.remove(oldest);
        }
        let id = BenchmarkId(self.profiling.next_id());
        let view = BenchmarkEntry {
            id,
            label: format!(
                "{workload} ({})",
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ),
            path: path.to_path_buf(),
            state: if run.is_some() {
                ProfileState::Ready
            } else {
                ProfileState::Running
            },
            framework: run.as_ref().map(|r| r.framework),
            results: run.as_ref().map_or(0, |r| r.results.len()),
        };
        self.profiling.benchmarks.push(BenchEntry {
            view,
            run,
            session,
            workload: workload.to_owned(),
            started: SystemTime::now(),
        });
        self.mark(Invalidation::Profiling);
        Ok(id)
    }

    pub fn delete_benchmark(&mut self, id: BenchmarkId) -> Result<(), String> {
        let pos = self
            .profiling
            .benchmarks
            .iter()
            .position(|b| b.view.id == id)
            .ok_or("no such benchmark run")?;
        self.profiling.benchmarks.remove(pos);
        self.mark(Invalidation::Profiling);
        Ok(())
    }

    /// Compare two benchmark runs; refused with every difference in
    /// framework, workload, environment or configuration listed.
    pub fn compare_benchmarks(
        &self,
        before: BenchmarkId,
        after: BenchmarkId,
    ) -> Result<Vec<BenchDelta>, Vec<String>> {
        let a = self
            .benchmark_run(before)
            .ok_or_else(|| vec!["the first run has no results".to_owned()])?;
        let b = self
            .benchmark_run(after)
            .ok_or_else(|| vec!["the second run has no results".to_owned()])?;
        bench::compare(a, b).map_err(|e| e.0)
    }

    // ---- the owner turn -------------------------------------------------------------

    /// Conversions running now that `holder` answers for (tests).
    #[cfg(any(test, feature = "testing"))]
    pub fn conversions_held(&self, holder: ide_process::Holder) -> usize {
        self.dependency_supervisor().held(holder).len()
    }

    /// How to run a plan's conversion of `capture`: in its folder, with the
    /// project's tools on the PATH, under the dependency supervisor.
    fn conversion(
        &self,
        convert: &ide_languages::profiling::ProfileConversion,
        origin: &Origin,
        capture: &Path,
        cancel: CancelToken,
        holder: ide_process::Holder,
    ) -> Conversion {
        let environment = self.task_environment(Some(&origin.project));
        Conversion {
            invocation: Invocation {
                program: PathBuf::from(&convert.program),
                args: convert.args.clone(),
                cwd: PathBuf::new(),
                env: Default::default(),
            },
            requires: convert.requires.clone(),
            output: convert.output.clone(),
            folder: capture
                .parent()
                .map_or_else(|| origin.request.folder.clone(), Path::to_path_buf),
            root: origin.project.root.clone(),
            path: environment.path,
            homes: environment.homes,
            supervisor: self.dependency_supervisor(),
            cancel,
            owner: format!("profiling:{}", origin.provider.id()),
            holder,
        }
    }

    /// Owner turn: finished profiled runs move to reading, readings
    /// arrive, benchmark sessions that ended have their results read.
    pub(crate) fn profiling_tick(&mut self) {
        let tasks = &self.tasks;
        self.profiling
            .leaving
            .retain(|l| tasks.is_active(l.run) || l.remove());
        if !self.profiling.has_pending() {
            return;
        }
        let mut changed = false;
        let running: Vec<(ProfileId, RunId)> = self
            .profiling
            .entries
            .iter()
            .filter(|e| e.view.state == ProfileState::Running)
            .filter_map(|e| match e.view.source {
                ProfileSource::Run { run, .. } => Some((e.view.id, run)),
                ProfileSource::Attached { .. }
                | ProfileSource::Imported { .. }
                | ProfileSource::Kept { .. } => None,
            })
            .collect();
        for (id, run) in running {
            let Some(state) = self.task_run(run).map(|r| r.state) else {
                continue;
            };
            if state.is_active() {
                continue;
            }
            let Some(entry) = self.profiling.entry(id) else {
                continue;
            };
            let plan = entry.plan.clone();
            let origin = entry.origin.clone();
            let cancel = entry.cancel.clone();
            let holder = entry.view.holder;
            let found = plan
                .as_ref()
                .and_then(|p| fresh_capture(&p.capture, entry.view.started));
            // A recorder that failed can leave an empty file behind; say
            // what it said rather than failing later in the conversion.
            let empty = found
                .as_ref()
                .is_some_and(|p| std::fs::metadata(p).is_ok_and(|m| m.len() == 0));
            let said = if empty {
                last_line(&self.task_output(run, ide_languages::provider::OutputStream::Stderr))
            } else {
                None
            };
            let job = match (&found, &plan) {
                (Some(path), Some(plan)) => Some(ReadJob {
                    path: path.clone(),
                    convert: plan
                        .convert
                        .as_ref()
                        .zip(origin.as_ref())
                        .map(|(c, o)| self.conversion(c, o, path, cancel, holder)),
                    origin,
                    located: Vec::new(),
                    waker: Arc::clone(&self.waker),
                }),
                _ => None,
            };
            let Some(entry) = self.profiling.entry_mut(id) else {
                continue;
            };
            changed = true;
            match (found, plan) {
                (Some(_), Some(plan)) if empty => {
                    entry.view.state = ProfileState::Failed(format!(
                        "{} recorded nothing (the run ended: {}){}",
                        plan.profiler,
                        state.label(),
                        said.map(|s| format!(": {s}")).unwrap_or_default()
                    ));
                    entry.folder = None;
                }
                (Some(path), _) => {
                    entry.capture = Some(path);
                    entry.view.state = ProfileState::Reading;
                    entry.reading = job.map(start_reading);
                }
                (None, Some(plan)) => {
                    let stopped = entry.stopped && state == RunState::Cancelled;
                    let why = if stopped && !plan.capture_on_stop {
                        format!(
                            "{} writes its capture only when the program exits by itself; it was stopped",
                            plan.profiler
                        )
                    } else {
                        format!(
                            "no capture appeared (the run ended: {}); needs {}",
                            state.label(),
                            plan.requires
                        )
                    };
                    entry.view.state = ProfileState::Failed(why);
                    entry.folder = None;
                }
                (None, None) => entry.view.state = ProfileState::Failed("no capture".into()),
            }
        }
        changed |= self.recordings_tick();
        for entry in &mut self.profiling.entries {
            let Some(rx) = &entry.reading else { continue };
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => Err("the reader stopped".into()),
            };
            entry.reading = None;
            changed = true;
            match result {
                Ok((profile, readable, located)) => {
                    entry.readable = Some(readable);
                    entry.located = located;
                    entry.view.summary = Some(summary(&profile));
                    if entry.view.profiler == "Imported" {
                        entry.view.profiler = profile.format.label().to_owned();
                    }
                    entry.profile = Some(Arc::new(profile));
                    entry.view.state = ProfileState::Ready;
                }
                Err(why) => {
                    entry.view.state = ProfileState::Failed(why);
                    entry.folder = None;
                }
            }
        }
        changed |= self.kept_tick();
        let sessions: Vec<(BenchmarkId, RunSessionId)> = self
            .profiling
            .benchmarks
            .iter()
            .filter(|b| b.view.state == ProfileState::Running)
            .filter_map(|b| b.session.clone().map(|s| (b.view.id, s)))
            .collect();
        for (id, session) in sessions {
            let ended = self.run_session(&session).is_none_or(|s| s.is_finished());
            if !ended {
                continue;
            }
            let Some(b) = self
                .profiling
                .benchmarks
                .iter_mut()
                .find(|b| b.view.id == id)
            else {
                continue;
            };
            changed = true;
            let since = b.started;
            let fresh = fresh_capture(&b.view.path, since).is_some();
            let result = if fresh {
                read_benchmark(&b.view.path, &b.workload)
            } else {
                Err(format!("the run did not write {}", b.view.path.display()))
            };
            match result {
                Ok(run) => {
                    b.view.framework = Some(run.framework);
                    b.view.results = run.results.len();
                    b.run = Some(run);
                    b.view.state = ProfileState::Ready;
                }
                Err(why) => b.view.state = ProfileState::Failed(why),
            }
        }
        if changed {
            self.mark(Invalidation::Profiling);
        }
    }
}

impl Ide {
    /// Finished kept-profile operations; `true` when the list changed.
    fn kept_tick(&mut self) -> bool {
        let mut done = Vec::new();
        self.profiling.kept_ops.retain(|rx| match rx.try_recv() {
            Ok(d) => {
                done.push(d);
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        let changed = !done.is_empty();
        for d in done {
            match d {
                KeptDone::Kept(id, result) => {
                    let Some(entry) = self.profiling.entry_mut(id) else {
                        // Deleted while it was copied: delete the copy too.
                        if let Ok(dir) = result {
                            let _ = kept::remove(&dir);
                        }
                        continue;
                    };
                    match result {
                        Ok(dir) => {
                            entry.kept_dir = Some(dir);
                            if let Some(k) = &mut entry.view.kept {
                                k.saved = true;
                            }
                        }
                        Err(why) => {
                            entry.view.kept = None;
                            self.profiling.kept_error =
                                Some(format!("the profile was not kept: {why}"));
                        }
                    }
                }
                KeptDone::Renamed(id, name, result) => match result {
                    Ok(()) => {
                        if let Some(k) = self
                            .profiling
                            .entry_mut(id)
                            .and_then(|e| e.view.kept.as_mut())
                        {
                            k.name = name.clone();
                        }
                        if let Some(e) = self.profiling.entry_mut(id) {
                            e.view.label = name;
                        }
                    }
                    Err(why) => {
                        self.profiling.kept_error = Some(format!("not renamed: {why}"));
                    }
                },
                KeptDone::Removed(result) => {
                    if let Err(why) = result {
                        self.profiling.kept_error =
                            Some(format!("the kept copy was not deleted: {why}"));
                    }
                }
                KeptDone::Listed(list, _removed) => {
                    for (dir, meta) in list {
                        if self
                            .profiling
                            .entries
                            .iter()
                            .any(|e| e.kept_dir.as_ref() == Some(&dir))
                        {
                            continue;
                        }
                        let id = ProfileId(self.profiling.next_id());
                        let kind = match meta.kind.as_deref() {
                            Some("cpu") => Some(ide_languages::profiling::ProfileKind::Cpu),
                            Some("allocations") => {
                                Some(ide_languages::profiling::ProfileKind::Allocations)
                            }
                            _ => None,
                        };
                        self.profiling.entries.push(Entry {
                            view: ProfileEntry {
                                id,
                                label: meta.name.clone(),
                                profiler: meta.profiler.clone(),
                                kind,
                                source: ProfileSource::Kept {
                                    from: meta.from.clone(),
                                },
                                state: ProfileState::Stored,
                                started: meta.kept_time(),
                                holder: ide_process::Holder::Person,
                                summary: None,
                                kept: Some(KeptProfile {
                                    name: meta.name.clone(),
                                    at: meta.kept_time(),
                                    saved: true,
                                }),
                            },
                            profile: None,
                            folder: None,
                            capture: Some(dir.join(&meta.capture)),
                            plan: None,
                            home: meta.home.clone(),
                            stopped: false,
                            reading: None,
                            located: meta.located.clone(),
                            origin: None,
                            cancel: CancelToken::new(),
                            readable: Some(dir.join(&meta.capture)),
                            kept_dir: Some(dir),
                            recording: None,
                        });
                    }
                }
            }
        }
        changed
    }
}

/// Where a profile came from, in words.
pub fn source_text(source: &ProfileSource) -> String {
    match source {
        ProfileSource::Run { configuration, .. } => format!("run {configuration}"),
        ProfileSource::Imported { path } => format!(
            "imported {}",
            path.file_name()
                .map_or_else(|| path.display().to_string(), |n| n.display().to_string())
        ),
        ProfileSource::Kept { from } => format!("kept, {from}"),
        ProfileSource::Attached { pid, .. } => format!("recorded while running, process {pid}"),
    }
}

/// A frame's file as a path: a `file:` URL (percent-decoded, a Windows
/// drive kept) or a plain path. Other URLs (`node:internal`, `http:`) are
/// not local files.
fn file_url_path(file: &str) -> Option<String> {
    let Some(rest) = file.strip_prefix("file://") else {
        return (!file.contains("://") && !file.starts_with("node:")).then(|| file.to_owned());
    };
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(h) = rest.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(h, 16)
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let path = String::from_utf8(out).ok()?;
    // `/C:/x` is the Windows path `C:/x`.
    let drive = path.len() > 2
        && path.as_bytes()[0] == b'/'
        && path.as_bytes()[1].is_ascii_alphabetic()
        && path.as_bytes()[2] == b':';
    Some(if drive { path[1..].to_owned() } else { path })
}

/// Read a benchmark results file, bounded by its size.
fn read_benchmark(path: &Path, workload: &str) -> Result<BenchmarkRun, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_BENCHMARK_BYTES {
        return Err(format!(
            "{} is larger than {} MiB",
            path.display(),
            MAX_BENCHMARK_BYTES / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Criterion: `<criterion>/<group>/<bench>/new/estimates.json` names
    // the benchmark by the folders between.
    let criterion_id = (path.file_name().is_some_and(|n| n == "estimates.json")).then(|| {
        let parts: Vec<String> = path
            .iter()
            .map(|c| c.to_string_lossy().into_owned())
            .collect();
        let start = parts
            .iter()
            .rposition(|p| p == "criterion")
            .map_or(0, |i| i + 1);
        let end = parts.len().saturating_sub(2);
        parts
            .get(start..end)
            .map(|s| s.join("/"))
            .unwrap_or_default()
    });
    bench::read(
        &bytes,
        workload,
        criterion_id.as_deref().filter(|s| !s.is_empty()),
    )
    .map_err(|e| e.0)
}

/// The last non-empty line of `text`, cut to 300 characters.
fn last_line(text: &Option<String>) -> Option<String> {
    let line = text
        .as_deref()?
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())?;
    Some(line.trim().chars().take(300).collect())
}

#[cfg(test)]
mod tests {
    use super::file_url_path;

    #[test]
    fn file_urls_become_paths_and_other_urls_do_not() {
        assert_eq!(
            file_url_path("file:///w/app.js").as_deref(),
            Some("/w/app.js")
        );
        assert_eq!(
            file_url_path("file:///C:/w/my%20app.js").as_deref(),
            Some("C:/w/my app.js")
        );
        assert_eq!(
            file_url_path("file://localhost/w/a.js").as_deref(),
            Some("/w/a.js")
        );
        assert_eq!(file_url_path("src/a.js").as_deref(), Some("src/a.js"));
        assert_eq!(file_url_path("node:internal/main"), None);
        assert_eq!(file_url_path("https://example.com/a.js"), None);
    }

    /// A capture a program still writes is deleted once it is closed
    /// (Windows CI 51934386120: the capture of a cancelled .NET trace stayed).
    #[test]
    #[cfg(windows)]
    fn a_capture_that_is_open_is_deleted_later() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().to_path_buf();
        let open = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(path.join("trace.nettrace"))
            .unwrap();
        let leaving = super::Leaving {
            run: super::RunId(1),
            folder,
        };
        assert!(leaving.remove());
        drop(open);
        assert!(!leaving.remove());
        assert!(!path.exists());
    }
}
