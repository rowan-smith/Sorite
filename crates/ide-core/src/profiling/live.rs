//! Recording a program that runs already (P4-037A part 3): the CPU time or
//! the allocations of one process of a program the person runs or debugs,
//! through a tool the language's provider names.
//!
//! - **Only the person's own programs.** The process must be in the
//!   monitor's latest sample below a task or debug session that still
//!   runs, and the person, not an agent session, must answer for it. A
//!   worker then reads the process again: it must be the person's, not
//!   elevated, and of the kind the provider named ([`crate::attach`]).
//! - **The program goes on.** Ending or cancelling a recording runs the
//!   plan's `stop`; the process is never signalled.
//! - Everything else is an ordinary profile: the private folder, the
//!   conversion, the reader and its bounds.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, SystemTime};

use ide_languages::profiling::{
    AttachCommand, AttachPlan, AttachRequest, MAX_PROFILE_ARGS, ProfileKind, ProfileRequest,
};
use ide_languages::provider::{
    CancelToken, Invocation, LanguageProvider, ProjectDescriptor, ProviderRole,
};

use super::{
    Entry, Origin, ProfileEntry, ProfileId, ProfileSource, ProfileState, ReadJob, fresh_capture,
    start_reading,
};
use crate::Ide;
use crate::attach::{AttachTarget, inspect, inspect_again};
use crate::invalidations::Invalidation;
use crate::shared_ids::ProgramId;
use crate::trust::Permission;
use ide_process::Holder;

/// How long one command of a plan may run.
const COMMAND_TIME: Duration = Duration::from_secs(30);
/// Output of a command kept to see what it said.
const COMMAND_OUTPUT: usize = 64 * 1024;

/// A recording in progress.
pub(super) struct Recording {
    program: ProgramId,
    plan: AttachPlan,
    /// The process as it was when the recording started.
    target: Option<AttachTarget>,
    step: Option<Step>,
    /// The person ended it; the stop command runs once the start has.
    stop: bool,
    /// Runs the plan's commands.
    tool: Tool,
}

enum Step {
    Start(Receiver<Result<AttachTarget, String>>),
    Stop(Receiver<Result<(), String>>),
}

/// What a worker needs to run one command of a plan.
#[derive(Clone)]
struct Tool {
    folder: PathBuf,
    path: Vec<PathBuf>,
    homes: Vec<(String, PathBuf)>,
    supervisor: ide_process::Supervisor,
    owner: String,
    requires: String,
}

impl Tool {
    /// Run `command`; what it printed, or why it did not work.
    fn run(&self, command: &AttachCommand, cancel: &CancelToken) -> Result<String, String> {
        use crate::tool_runs::{ToolError, ToolRun, run_tool};
        let invocation = Invocation {
            program: PathBuf::from(&command.program),
            args: command.args.clone(),
            cwd: PathBuf::new(),
            env: Default::default(),
        };
        let report = run_tool(&ToolRun {
            invocation: &invocation,
            root: &self.folder,
            cwd_base: &self.folder,
            path: &self.path,
            homes: &self.homes,
            supervisor: &self.supervisor,
            cancel,
            owner: self.owner.clone(),
            operation: 0,
            holder: ide_process::Holder::Person,
            deadline: COMMAND_TIME,
            limit: COMMAND_OUTPUT,
            stderr_lines: 40,
        })
        .map_err(|e| match e {
            ToolError::Cancelled => "cancelled".to_owned(),
            ToolError::Missing(why) => format!("{why}; recording needs {}", self.requires),
            ToolError::Refused(why) | ToolError::Failed(why) => why,
        })?;
        let said = String::from_utf8_lossy(&report.stdout).into_owned();
        if report.success {
            return Ok(said);
        }
        // Tools print notices first and their reason among a trace.
        let lines = report.stderr_tail.iter().map(|l| l.trim());
        let why = lines
            .clone()
            .find(|l| l.contains("Exception:") || l.contains("Error:"))
            .or_else(|| lines.clone().rfind(|l| !l.is_empty()))
            .unwrap_or("no message");
        Err(format!(
            "{} ended with {}: {why}",
            command.program, report.status
        ))
    }
}

/// The last line `text` says, for a command that reports a refusal with a
/// successful exit.
fn last_said(text: &str) -> &str {
    text.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("it said nothing")
}

fn on_worker<T: Send + 'static>(
    name: &str,
    waker: Arc<dyn Fn() + Send + Sync>,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<Receiver<T>, String> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = tx.send(work());
            waker();
        })
        .map(|_| rx)
        .map_err(|e| format!("could not start {name}: {e}"))
}

impl Ide {
    /// The processes of `program` a profiler can record while they run:
    /// their ids and names. Empty for a program an agent session started.
    pub fn recordable_processes(&self, program: ProgramId) -> Vec<(u32, String)> {
        if !self.program_is_persons(program) || !self.program_running(program) {
            return Vec::new();
        }
        let Some((provider, _)) = self.recorder_of(program) else {
            return Vec::new();
        };
        self.program_members(program)
            .iter()
            .filter(|p| provider.records_running(&p.name))
            .map(|p| (p.pid, p.name.clone()))
            .collect()
    }

    /// Whether `program`'s language has a profiler, though none that
    /// records it while it runs: a profile configuration starts it under
    /// that one.
    pub fn profiled_only_from_start(&self, program: ProgramId) -> bool {
        self.program_is_persons(program)
            && self.program_running(program)
            && !self.program_members(program).is_empty()
            && self.recorder_of(program).is_some()
            && self.recordable_processes(program).is_empty()
    }

    /// The recording of `program` in progress.
    pub fn recording_of(&self, program: ProgramId) -> Option<ProfileId> {
        self.profiling
            .entries
            .iter()
            .find(|e| {
                e.view.state == ProfileState::Running
                    && e.recording.as_ref().is_some_and(|r| r.program == program)
            })
            .map(|e| e.view.id)
    }

    /// Whether recording `id` is under way: its start is through and
    /// nothing has ended it.
    pub fn profile_records(&self, id: ProfileId) -> bool {
        self.profiling.entries.iter().any(|e| {
            let recording = e.recording.as_ref();
            e.view.id == id && recording.is_some_and(|r| r.target.is_some() && !r.stop)
        })
    }

    /// Start recording what the process `pid` of `program` does. The
    /// program is not restarted and goes on when the recording ends
    /// ([`Ide::stop_profile`]). The person's own action only.
    pub fn record_process(
        &mut self,
        program: ProgramId,
        pid: u32,
        kind: ProfileKind,
    ) -> Result<ProfileId, String> {
        if !self.program_is_persons(program) {
            return Err("an agent session answers for that program".into());
        }
        if !self.program_running(program) {
            return Err("that program is no longer running".into());
        }
        if self.recording_of(program).is_some() {
            return Err("it is being recorded already; stop that recording first".into());
        }
        let (provider, project) = self
            .recorder_of(program)
            .ok_or("no profiler can record this program while it runs")?;
        let label = self
            .program_members(program)
            .iter()
            .find(|p| p.pid == pid)
            .filter(|p| provider.records_running(&p.name))
            .and_then(|_| {
                let list = self.program_histories();
                list.iter()
                    .find(|h| h.id == program)
                    .map(|h| h.label.clone())
            })
            .ok_or("that process is not one of the program's that can be recorded")?;
        self.authorize_in(Permission::WorkspaceExecution, &project.root)?;
        let folder =
            crate::tool_runs::private_folder(&self.config_paths().cache_base(), "sorite-profile-")
                .map_err(|e| format!("could not make a private folder for the capture: {e}"))?;
        let plan = provider
            .attach_profile(
                &project,
                &AttachRequest {
                    process: pid,
                    kind,
                    folder: folder.path().to_path_buf(),
                },
            )
            .map_err(|e| e.to_string())?;
        let commands = [&plan.start, &plan.stop];
        if commands.iter().any(|c| c.args.len() > MAX_PROFILE_ARGS)
            || (plan.convert.as_ref()).is_some_and(|c| c.args.len() > MAX_PROFILE_ARGS)
        {
            return Err("the profiler's command is larger than the contract allows".into());
        }
        let output = plan.convert.as_ref().and_then(|c| c.output.as_ref());
        if !plan.capture.starts_with(folder.path())
            || output.is_some_and(|o| !o.starts_with(folder.path()))
        {
            return Err("the profiler would write its capture outside the private folder".into());
        }
        self.profiling.make_room()?;
        let environment = self.task_environment(Some(&project));
        let tool = Tool {
            folder: folder.path().to_path_buf(),
            path: environment.path,
            homes: environment.homes,
            supervisor: self.dependency_supervisor(),
            owner: format!("profiling:{}", provider.id()),
            requires: plan.requires.clone(),
        };
        let cancel = CancelToken::new();
        let start = {
            let (tool, plan) = (tool.clone(), plan.clone());
            let provider = Arc::clone(&provider);
            on_worker("profile-attach", Arc::clone(&self.waker), move || {
                let target = inspect(pid, &tool.supervisor)?;
                if !provider.records_running(&target.name) {
                    return Err(format!("process {pid} is now {}", target.name));
                }
                // Never cut short: a cancelled profile could not tell whether
                // the program records already ([`discard`] ends it).
                let said = tool.run(&plan.start, &CancelToken::new())?;
                if said.contains(&plan.started) {
                    Ok(target)
                } else {
                    Err(last_said(&said).to_owned())
                }
            })?
        };
        let id = ProfileId(self.profiling.next_id());
        let request = ProfileRequest {
            target: None,
            args: Vec::new(),
            cwd: project.root.clone(),
            folder: folder.path().to_path_buf(),
            kind,
        };
        let title = format!("Record {label}");
        self.profiling.entries.push(Entry {
            view: ProfileEntry {
                id,
                label,
                profiler: plan.profiler.clone(),
                kind: Some(kind),
                source: ProfileSource::Attached { program, pid },
                state: ProfileState::Running,
                started: SystemTime::now(),
                holder: Holder::Person,
                summary: None,
                kept: None,
            },
            profile: None,
            folder: Some(folder),
            capture: None,
            plan: None,
            home: Some(project.root.clone()),
            stopped: false,
            reading: None,
            located: Vec::new(),
            origin: Some(Origin {
                provider,
                project,
                request,
            }),
            cancel,
            readable: None,
            kept_dir: None,
            recording: Some(Recording {
                program,
                plan,
                target: None,
                step: Some(Step::Start(start)),
                stop: false,
                tool,
            }),
        });
        self.mark(Invalidation::Profiling);
        self.mark(Invalidation::Resources);
        self.notify_profile(id, &title);
        Ok(id)
    }

    /// The profiler for `program`, and the project its frames are looked up
    /// in: the run's own project, else those whose folder holds the
    /// folder it runs in, the closest first. A folder can hold projects of
    /// several languages, so one that can record a process of the program
    /// goes before one that cannot.
    fn recorder_of(
        &self,
        program: ProgramId,
    ) -> Option<(Arc<dyn LanguageProvider>, ProjectDescriptor)> {
        let (own, cwd) = match program {
            ProgramId::Task(run) => (
                self.tasks.run_project(run),
                self.task_launch(run)?.cwd.clone(),
            ),
            ProgramId::Debug(id) => (None, self.debug_launch(id)?.cwd.clone()),
        };
        let mut projects: Vec<&ProjectDescriptor> = match own {
            Some(id) => self.project(&id).into_iter().collect(),
            None => (self.project_model.model().projects.iter())
                .map(|p| &p.descriptor)
                .filter(|p| cwd.starts_with(&p.root))
                .collect(),
        };
        projects.sort_by_key(|p| std::cmp::Reverse(p.root.components().count()));
        let with_profiler = || {
            projects.iter().filter_map(|project| {
                let language = self.languages.get(&project.language)?;
                let id = language.providers.get(ProviderRole::Profiling)?;
                Some((self.providers.get(id)?, *project))
            })
        };
        let members = self.program_members(program);
        with_profiler()
            .find(|(provider, _)| members.iter().any(|m| provider.records_running(&m.name)))
            .or_else(|| with_profiler().next())
            .map(|(provider, project)| (Arc::clone(provider), project.clone()))
    }

    /// Owner turn: recordings move on.
    pub(super) fn recordings_tick(&mut self) -> bool {
        let running: Vec<(ProfileId, ProgramId)> = self
            .profiling
            .entries
            .iter()
            .filter(|e| e.view.state == ProfileState::Running)
            .filter_map(|e| Some((e.view.id, e.recording.as_ref()?.program)))
            .collect();
        let mut changed = false;
        for (id, program) in running {
            let alive = self.program_running(program);
            let waker = Arc::clone(&self.waker);
            let Some(entry) = self.profiling.entry_mut(id) else {
                continue;
            };
            let Some(r) = entry.recording.as_mut() else {
                continue;
            };
            // What the recording ended with, once it has.
            let mut over: Option<Result<(), String>> = None;
            match &r.step {
                Some(Step::Start(rx)) => match rx.try_recv() {
                    Ok(Ok(target)) => {
                        r.target = Some(target);
                        r.step = None;
                    }
                    Ok(Err(why)) => over = Some(Err(why)),
                    Err(TryRecvError::Empty) => continue,
                    Err(TryRecvError::Disconnected) => {
                        over = Some(Err("the recording could not start".into()));
                    }
                },
                Some(Step::Stop(rx)) => match rx.try_recv() {
                    Ok(result) => over = Some(result),
                    Err(TryRecvError::Empty) => continue,
                    Err(TryRecvError::Disconnected) => over = Some(Ok(())),
                },
                None => {}
            }
            if over.is_none() && !alive {
                over = Some(Err(
                    "the program ended before the recording was written".into()
                ));
            }
            if over.is_none() && r.stop {
                let (tool, command, cancel) =
                    (r.tool.clone(), r.plan.stop.clone(), entry.cancel.clone());
                let target = r.target.clone();
                let stopped = on_worker("profile-stop", waker, move || {
                    if let Some(target) = target {
                        inspect_again(&target, &tool.supervisor)?;
                    }
                    tool.run(&command, &cancel).map(drop)
                });
                match stopped {
                    Ok(rx) => r.step = Some(Step::Stop(rx)),
                    Err(why) => over = Some(Err(why)),
                }
            }
            if let Some(result) = over {
                changed = true;
                self.recording_over(id, result);
            }
        }
        changed
    }

    /// Read what a recording left. A program that ended first may have
    /// written it all the same, so the file decides, not `result`.
    fn recording_over(&mut self, id: ProfileId, result: Result<(), String>) {
        let Some(entry) = self.profiling.entry_mut(id) else {
            return;
        };
        let Some(recording) = entry.recording.take() else {
            return;
        };
        let written = fresh_capture(&recording.plan.capture, entry.view.started)
            .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() > 0));
        let origin = entry.origin.clone();
        let cancel = entry.cancel.clone();
        let job = written.clone().map(|path| ReadJob {
            convert: (recording.plan.convert.as_ref())
                .zip(origin.as_ref())
                .map(|(c, o)| self.conversion(c, o, &path, cancel, Holder::Person)),
            path,
            origin,
            located: Vec::new(),
            waker: Arc::clone(&self.waker),
        });
        self.mark(Invalidation::Profiling);
        self.mark(Invalidation::Resources);
        let Some(entry) = self.profiling.entry_mut(id) else {
            return;
        };
        match job {
            Some(job) => {
                entry.capture = written;
                entry.view.state = ProfileState::Reading;
                entry.reading = Some(start_reading(job));
            }
            None => {
                let why = result
                    .err()
                    .unwrap_or_else(|| "the profiler wrote no recording".into());
                entry.view.state = ProfileState::Failed(why);
                entry.folder = None;
            }
        }
    }
}

/// End a cancelled recording in the program and delete what it wrote. A
/// start that is still on its way is waited for: it may have begun.
pub(super) fn discard(recording: Recording, folder: Option<tempfile::TempDir>) {
    let work = move || {
        let target = match (recording.target, recording.step) {
            (Some(target), _) => Some(target),
            (None, Some(Step::Start(rx))) => rx.recv().ok().and_then(Result::ok),
            _ => None,
        };
        if let Some(target) = target
            && inspect_again(&target, &recording.tool.supervisor).is_ok()
        {
            let _ = recording
                .tool
                .run(&recording.plan.stop, &CancelToken::new());
        }
        drop(folder);
    };
    // Without a worker the folder is deleted by its own drop.
    let _ = std::thread::Builder::new()
        .name("profile-discard".into())
        .spawn(work);
}

impl Recording {
    pub(super) fn request_stop(&mut self) {
        self.stop = true;
    }
}
