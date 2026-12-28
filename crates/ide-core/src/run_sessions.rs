//! Running and debugging configurations (Phase 3 018): the invocation
//! preview, sessions with their steps, compound start order with
//! readiness, Stop and Rerun.
//!
//! A session never starts a process itself: every step is a task run
//! ([`Ide::run_task_config`], with the task subsystem's trust checks,
//! supervision and output) or a debug session ([`Ide::debug_program_with`],
//! [`Ide::debug_artifact`], [`Ide::debug_attach`]). Stopping a session
//! cancels the runs and the debug session it owns, and nothing else.
//!
//! ```text
//! component: Waiting -> Before(i) ... -> Building (debug of a target)
//!            -> Started -> Ready -> Exited / Failed / Cancelled
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_languages::provider::TaskAction;

use crate::Ide;
use crate::invalidations::Invalidation;
use crate::runconfig::{
    Console, EnvEntry, EnvEntryValue, Readiness, RunConfiguration, RunKind, Until,
};
use crate::services::ServiceRunState;
use crate::tasks::{EnvOverride, RunId, RunState, TaskCommand, TaskConfig, TaskId};

/// Sessions kept (running ones plus the most recent finished).
pub const MAX_SESSIONS: usize = 16;
/// How long something in a service is waited for when nothing else says.
const LONGEST_STEP: Duration = Duration::from_secs(crate::runconfig::DEFAULT_READY_TIMEOUT_SECS);

/// Run without the debugger, or debug.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    Run,
    Debug,
}

impl RunMode {
    pub fn label(self) -> &'static str {
        match self {
            RunMode::Run => "Run",
            RunMode::Debug => "Debug",
        }
    }
}

/// What starting a configuration would do, for the person to check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPreview {
    pub id: String,
    pub mode: RunMode,
    /// Components (one for a plain configuration), in start order.
    pub components: Vec<PreviewComponent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewComponent {
    pub configuration: String,
    pub name: String,
    /// Steps before it, as named.
    pub before: Vec<String>,
    /// Whether it runs under the debugger.
    pub debugger: bool,
    /// What starts: program, arguments, folder.
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// Variables the configuration sets; secrets shown as `••••••`.
    pub env: Vec<(String, String)>,
    /// The installation the toolchain requirement resolved to.
    pub toolchain: Option<String>,
    /// Components it waits for, and when it counts as ready.
    pub after: Vec<String>,
    pub ready: Readiness,
    /// How long it may take to become ready before it fails and is stopped.
    pub ready_within: Option<Duration>,
    /// Things the preview could not settle (shown, not refused).
    pub notes: Vec<String>,
    /// An endpoint from a shared file the person must confirm before a
    /// debugger attaches to it (P4-026).
    pub confirm_endpoint: Option<String>,
    /// What it can do more than usual in its service, in the service's
    /// words, which the person has to agree to first (DS-005).
    pub agree: Option<crate::services::ServiceRunTerms>,
    /// What it does in its service, one line each (DS-015).
    pub does: Vec<String>,
}

/// What a person reads before a debugger attaches to an endpoint.
pub const ENDPOINT_NOTICE: &str = "The debugger connects to whatever program listens at this endpoint and can run code in it. Any program on this computer can listen on a port: attach only to a program you started.";

/// One session (one Run or Debug of a configuration).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunSessionId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComponentState {
    /// Waiting for the components it starts after.
    Waiting,
    /// Running step `n` of its `before` list.
    Before(usize),
    /// Building the target to debug.
    Building,
    /// Started; not yet ready by its rule.
    Started,
    /// Ready (components after it may start).
    Ready,
    /// Finished successfully.
    Exited,
    Failed(String),
    Cancelled,
}

impl ComponentState {
    pub fn is_finished(&self) -> bool {
        matches!(self, Self::Exited | Self::Failed(_) | Self::Cancelled)
    }

    pub fn label(&self) -> String {
        match self {
            Self::Waiting => "waiting".into(),
            Self::Before(n) => format!("step {} before", n + 1),
            Self::Building => "building".into(),
            Self::Started => "starting".into(),
            Self::Ready => "running".into(),
            Self::Exited => "exited".into(),
            Self::Failed(why) => format!("failed: {why}"),
            Self::Cancelled => "stopped".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentRun {
    pub configuration: String,
    pub name: String,
    pub state: ComponentState,
    pub debugger: bool,
    pub after: Vec<String>,
    pub ready: Readiness,
    /// How long it may take to become ready (output and exited rules).
    pub ready_within: Option<Duration>,
    /// Task runs it owns, oldest first (steps before, build, the program).
    pub runs: Vec<RunId>,
    /// The debug session it owns.
    pub debug: Option<u64>,
    /// What it started in services, oldest first.
    pub services: Vec<u64>,
    started: Option<Instant>,
    /// The page to open, until it was asked for.
    page: Option<String>,
    /// When the step before that runs in a service began.
    step_started: Option<Instant>,
    /// Steps before it that were started.
    reached: usize,
    /// It got past its steps before (the program, build or debugger was
    /// asked for).
    launched: bool,
    /// The resolved configuration (platform applied).
    config: RunConfiguration,
    /// Who its debug session answers to (the session's holder).
    holder: ide_process::Holder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSession {
    pub id: RunSessionId,
    pub configuration: String,
    pub name: String,
    pub mode: RunMode,
    pub components: Vec<ComponentRun>,
    /// Asked to stop.
    pub stopping: bool,
    /// Who it answers to: the person, or an agent session (AG-007).
    pub holder: ide_process::Holder,
    /// Its notification with the plan's steps, for a session of more than
    /// one step (ADR 0080 decision 6).
    notice: Option<crate::notifications::NotificationId>,
}

impl RunSession {
    pub fn is_finished(&self) -> bool {
        self.components.iter().all(|c| c.state.is_finished())
    }

    /// One line: "2 running, 1 failed".
    pub fn summary(&self) -> String {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for c in &self.components {
            let label = match &c.state {
                ComponentState::Failed(_) => "failed".to_owned(),
                other => other.label(),
            };
            match counts.iter_mut().find(|(l, _)| *l == label) {
                Some((_, n)) => *n += 1,
                None => counts.push((label, 1)),
            }
        }
        counts
            .iter()
            .map(|(l, n)| format!("{n} {l}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// A session's plan: each component's steps before it, then the
/// component, with their states.
/// `name` gives a step's configuration name by id.
fn session_steps(
    session: &RunSession,
    name: &dyn Fn(&str) -> String,
) -> Vec<crate::notifications::ProgressStep> {
    use crate::notifications::{ProgressStep, StepState as S};
    let mut steps = Vec::new();
    let several = session.components.len() > 1;
    for c in &session.components {
        for (i, step) in c.config.before.iter().enumerate() {
            let title = name(step);
            let state = if c.launched {
                S::Done
            } else {
                match &c.state {
                    ComponentState::Waiting => S::Pending,
                    ComponentState::Before(n) if i < *n => S::Done,
                    ComponentState::Before(n) if i == *n => S::Running,
                    ComponentState::Before(_) => S::Pending,
                    ComponentState::Failed(_) if i + 1 < c.reached => S::Done,
                    ComponentState::Failed(_) if i + 1 == c.reached => S::Failed,
                    ComponentState::Cancelled if i + 1 < c.reached => S::Done,
                    _ => S::Skipped,
                }
            };
            let title = if several {
                format!("{}: {title}", c.name)
            } else {
                title
            };
            steps.push(ProgressStep { title, state });
        }
        let state = match &c.state {
            ComponentState::Waiting | ComponentState::Before(_) => S::Pending,
            ComponentState::Building | ComponentState::Started => S::Running,
            ComponentState::Ready | ComponentState::Exited => S::Done,
            ComponentState::Failed(_) if c.launched => S::Failed,
            ComponentState::Cancelled if c.started.is_some() => S::Done,
            ComponentState::Failed(_) | ComponentState::Cancelled => S::Skipped,
        };
        steps.push(ProgressStep {
            title: format!("{} {}", if c.debugger { "Debug" } else { "Start" }, c.name),
            state,
        });
    }
    steps
}

/// Mask for secret values in previews.
pub(crate) const MASK: &str = "••••••";

/// The readiness rule in words, for a failure message.
fn ready_rule(ready: &Readiness) -> String {
    match ready {
        Readiness::Started => "started".into(),
        Readiness::Exited => "waiting for it to exit".into(),
        Readiness::Output(text) => format!("waiting for output `{text}`"),
        Readiness::Delay(ms) => format!("{ms} ms after it started"),
        Readiness::Healthy => "waiting for the service to say that it is well".into(),
    }
}

fn not_ready(within: Duration, rule: &Readiness) -> String {
    format!(
        "not ready within {} s ({})",
        within.as_secs(),
        ready_rule(rule)
    )
}

/// One component as planned: the configuration (platform applied), what
/// it waits for, when it is ready and whether it is debugged.
pub(crate) struct Planned {
    pub(crate) config: RunConfiguration,
    after: Vec<String>,
    ready: Readiness,
    ready_within: Option<Duration>,
    pub(crate) debugger: bool,
}

impl Ide {
    // ---- preview --------------------------------------------------------------

    /// What Run or Debug of `id` would start, without starting anything
    /// (provider commands are resolved; nothing runs).
    pub fn run_configuration_preview(&self, id: &str, mode: RunMode) -> Result<RunPreview, String> {
        let components = self.plan_components(id, mode)?;
        let mut out = Vec::new();
        for Planned {
            config,
            after,
            ready,
            ready_within,
            debugger,
        } in components
        {
            let mut notes = Vec::new();
            if let (Some(profile), RunKind::Launch) = (&config.launch_profile, &config.kind) {
                notes.push(format!(
                    "The launch profile `{profile}` is read when it starts: its variables, and its arguments when none are set here."
                ));
            }
            notes.extend(config.unused_settings());
            if let Err(e) = self.settings_supported(&config, debugger) {
                notes.push(e);
            }
            if config.console == Console::Terminal && debugger {
                notes.push(
                    "Under the debugger its output goes to the debug console, and it cannot read input. Run it to use the terminal.".to_owned(),
                );
            }
            if config.kind == RunKind::Page {
                notes.push(PAGE_NOTICE.to_owned());
            } else if let Some(page) = &config.browser {
                notes.push(format!(
                    "Opens {page} in your browser once the program listens there."
                ));
            }
            let toolchain = match &config.toolchain {
                Some(req) => match self.run_toolchain(req) {
                    Ok((described, _)) => Some(described),
                    Err(e) => {
                        notes.push(format!("toolchain `{req}`: {e}"));
                        None
                    }
                },
                None => None,
            };
            let mut env = config.env.clone();
            for entry in
                (config.project.as_deref()).map_or(&[][..], |p| self.project_environment(p))
            {
                if !env
                    .iter()
                    .any(|e| crate::project_env::same_name(&e.name, &entry.name))
                {
                    env.push(entry.clone());
                }
            }
            let env = env
                .iter()
                .map(|e| {
                    let value = match &e.value {
                        EnvEntryValue::Value(v) => v.clone(),
                        EnvEntryValue::Secret(_) => MASK.to_owned(),
                    };
                    (e.name.clone(), value)
                })
                .collect();
            let (mut agree, mut does) = (None, Vec::new());
            let command = if config.kind == RunKind::Service {
                match self.service_run_preview(&config) {
                    Ok(crate::services::ServicePreview::Asking) => {
                        notes.push("The service is asked for the command.".to_owned());
                        Ok((String::new(), Vec::new(), None))
                    }
                    Ok(crate::services::ServicePreview::Line {
                        program,
                        args,
                        agree: terms,
                        changes,
                    }) => {
                        (agree, does) = (terms, changes);
                        Ok((program, args, None))
                    }
                    Err(e) => Err(e),
                }
            } else {
                self.preview_command(&config, debugger)
            };
            let (program, args, cwd) = match command {
                Ok(found) => found,
                Err(e) => {
                    notes.push(e);
                    (String::new(), config.args.clone(), None)
                }
            };
            if debugger && let Err(e) = self.debug_options_supported(&config) {
                notes.push(e);
            }
            let confirm_endpoint = self.endpoint_to_confirm(&config);
            if debugger && config.kind == RunKind::Attach && config.endpoint.is_some() {
                notes.push(ENDPOINT_NOTICE.to_owned());
                if cfg!(not(target_os = "linux")) {
                    notes.push(
                        "On this system Sorite cannot read whose program listens there.".to_owned(),
                    );
                }
                if let Some(endpoint) = &confirm_endpoint {
                    notes.push(format!(
                        "{endpoint} comes from a shared file: confirm it before attaching."
                    ));
                }
            }
            out.push(PreviewComponent {
                configuration: config.id.clone(),
                name: config.name.clone(),
                before: config.before.clone(),
                debugger,
                program,
                args,
                cwd,
                env,
                toolchain,
                after,
                ready,
                ready_within,
                notes,
                confirm_endpoint,
                agree,
                does,
            });
        }
        Ok(RunPreview {
            id: id.to_owned(),
            mode,
            components: out,
        })
    }

    fn preview_command(
        &self,
        config: &RunConfiguration,
        debugger: bool,
    ) -> Result<(String, Vec<String>, Option<PathBuf>), String> {
        let folder = self.configuration_folder(config)?;
        let cwd = config.cwd.as_deref().map(|c| folder.join(c));
        if debugger {
            let what = match (
                &config.kind,
                &config.program,
                &config.target,
                config.process,
            ) {
                (RunKind::Attach, _, _, _) if config.endpoint.is_some() => {
                    format!(
                        "attach to {}",
                        config.endpoint.as_deref().unwrap_or_default()
                    )
                }
                (RunKind::Attach, _, _, Some(pid)) => format!("attach to process {pid}"),
                (RunKind::Page, _, _, _) => format!(
                    "open {} in a browser",
                    config.browser.as_deref().unwrap_or_default()
                ),
                _ if config.module.is_some() => {
                    format!("module `{}`", config.module.as_deref().unwrap_or_default())
                }
                (_, Some(program), _, _) => program_path(&folder, program).display().to_string(),
                (_, None, Some(target), _) => format!("build, then debug `{target}`"),
                _ => String::new(),
            };
            return Ok((what, config.args.clone(), cwd));
        }
        let task = self.task_for(config, &folder)?;
        let (program, mut args) = match &task.command {
            TaskCommand::Custom { program, args } => (program.clone(), args.clone()),
            TaskCommand::Provider { task: name, .. } => {
                (format!("{} task `{name}`", config.kind), Vec::new())
            }
            TaskCommand::Service { program, args, .. } => {
                (program.display().to_string(), args.clone())
            }
        };
        args.extend(task.extra_args.iter().cloned());
        Ok((program, args, cwd))
    }

    // ---- starting ---------------------------------------------------------------

    /// Run or debug `id`. Validated again here (the execution boundary):
    /// an invalid or unrunnable configuration, a restricted folder or a
    /// missing tool refuses before anything starts.
    pub fn start_run_configuration(
        &mut self,
        id: &str,
        mode: RunMode,
    ) -> Result<RunSessionId, String> {
        self.start_run_configuration_held(id, mode, ide_process::Holder::Person)
    }

    /// [`Ide::start_run_configuration`] for `holder`. An agent session's
    /// run is never the person's last run (Rerun Last does not repeat it).
    pub(crate) fn start_run_configuration_held(
        &mut self,
        id: &str,
        mode: RunMode,
        holder: ide_process::Holder,
    ) -> Result<RunSessionId, String> {
        let mut components = self.plan_components(id, mode)?;
        for c in &mut components {
            c.config = self.with_launch_profile(c.config.clone(), c.debugger)?;
        }
        for c in &components {
            self.settings_supported(&c.config, c.debugger)
                .map_err(|e| format!("{}: {e}", c.config.name))?;
            if c.config.console == Console::Terminal && !c.debugger {
                if holder != ide_process::Holder::Person {
                    return Err(format!(
                        "{} runs in a terminal, which only you can use",
                        c.config.name
                    ));
                }
                if matches!(c.ready, Readiness::Output(_)) {
                    return Err(format!(
                        "{} runs in a terminal, whose output Sorite does not read: choose another readiness rule",
                        c.config.name
                    ));
                }
            }
        }
        // Nothing starts when a debugger cannot take what a configuration
        // sets (the preview lists the same reasons).
        for c in components.iter().filter(|c| c.debugger) {
            self.debug_options_supported(&c.config)?;
            if c.config.kind == RunKind::Page && holder != ide_process::Holder::Person {
                return Err("only you can open a page in a browser".into());
            }
            if c.config.kind == RunKind::Attach && c.config.endpoint.is_some() {
                // Attaching is the person's own action (019 attach policy).
                if holder != ide_process::Holder::Person {
                    return Err("only you can attach a debugger to an endpoint".into());
                }
                if let Some(endpoint) = self.endpoint_to_confirm(&c.config) {
                    return Err(format!(
                        "{} attaches to {endpoint}, which comes from a shared file: confirm the endpoint first",
                        c.config.name
                    ));
                }
            }
        }
        if holder != ide_process::Holder::Person
            && components.iter().any(|c| self.uses_a_service(&c.config))
        {
            // The permission to use a service is the person's (ADR 0068).
            return Err("only you can use a service".into());
        }
        let entry = self.run_configuration(id).ok_or("no such configuration")?;
        let name = entry.config.name.clone();
        let session_id = RunSessionId(self.run_configs.next_session);
        self.run_configs.next_session += 1;
        let mut session = RunSession {
            id: session_id.clone(),
            configuration: id.to_owned(),
            name,
            mode,
            components: components
                .into_iter()
                .map(|p| ComponentRun {
                    configuration: p.config.id.clone(),
                    name: p.config.name.clone(),
                    state: ComponentState::Waiting,
                    debugger: p.debugger,
                    after: p.after,
                    ready: p.ready,
                    ready_within: p.ready_within,
                    runs: Vec::new(),
                    debug: None,
                    services: Vec::new(),
                    started: None,
                    step_started: None,
                    reached: 0,
                    launched: false,
                    page: (p.config.kind != RunKind::Page)
                        .then(|| p.config.browser.clone())
                        .flatten(),
                    config: p.config,
                    holder,
                })
                .collect(),
            stopping: false,
            holder,
            notice: None,
        };
        // Refuse everything the first step would refuse, before starting.
        for c in &session.components {
            self.check_component_start(&c.config)?;
        }
        self.advance_session(&mut session);
        let failed_at_once = session.components.iter().find_map(|c| match &c.state {
            ComponentState::Failed(why) if c.runs.is_empty() && c.debug.is_none() => {
                Some(why.clone())
            }
            _ => None,
        });
        if let Some(why) = failed_at_once
            && session.components.len() == 1
        {
            return Err(why);
        }
        let finished: Vec<usize> = self
            .run_configs
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| s.is_finished())
            .map(|(i, _)| i)
            .collect();
        if self.run_configs.sessions.len() >= MAX_SESSIONS {
            match finished.first() {
                Some(&i) => {
                    self.run_configs.sessions.remove(i);
                }
                None => {
                    self.cancel_session_parts(&mut session);
                    return Err(format!(
                        "{MAX_SESSIONS} sessions are running; stop one first"
                    ));
                }
            }
        }
        self.session_notice(&mut session);
        self.run_configs.sessions.push(session);
        if holder == ide_process::Holder::Person {
            self.run_configs.last = Some((id.to_owned(), mode));
        }
        self.mark(Invalidation::RunConfigurations);
        Ok(session_id)
    }

    /// Stop a session: its runs are cancelled and its debug session ended;
    /// nothing it does not own is touched.
    pub fn stop_run_session(&mut self, id: &RunSessionId) -> Result<(), String> {
        let pos = self
            .run_configs
            .sessions
            .iter()
            .position(|s| &s.id == id)
            .ok_or("no such session")?;
        let mut session = self.run_configs.sessions.remove(pos);
        session.stopping = true;
        self.cancel_session_parts(&mut session);
        self.session_notice(&mut session);
        self.run_configs.sessions.insert(pos, session);
        self.mark(Invalidation::RunConfigurations);
        Ok(())
    }

    /// Stop `id` (if running) and start its configuration again in the
    /// same mode.
    pub fn rerun_session(&mut self, id: &RunSessionId) -> Result<RunSessionId, String> {
        let (config, mode) = self
            .run_session(id)
            .map(|s| (s.configuration.clone(), s.mode))
            .ok_or("no such session")?;
        let _ = self.stop_run_session(id);
        self.start_run_configuration(&config, mode)
    }

    /// Start the most recent configuration and mode again (stopping its
    /// session if one is running). Only the person's own sessions are
    /// stopped: an agent session's run of the same configuration is not
    /// the person's last run (AG-011 review F9).
    pub fn rerun_last(&mut self) -> Result<RunSessionId, String> {
        let (config, mode) = self.run_configs.last.clone().ok_or("nothing has run yet")?;
        if let Some(id) = self
            .run_configs
            .sessions
            .iter()
            .rev()
            .find(|s| {
                s.configuration == config
                    && s.holder == ide_process::Holder::Person
                    && !s.is_finished()
            })
            .map(|s| s.id.clone())
        {
            let _ = self.stop_run_session(&id);
        }
        self.start_run_configuration(&config, mode)
    }

    /// Takeover (ADR 0102 section 7, step 5): every run session `from`
    /// holds, and each of its components, answers to the person from now
    /// on, in the same owner-thread step as its debug sessions. Returns
    /// how many sessions moved.
    pub(crate) fn run_sessions_transfer_to_person(&mut self, from: ide_process::Holder) -> usize {
        let mut moved = 0;
        for session in &mut self.run_configs.sessions {
            if session.holder != from {
                continue;
            }
            session.holder = ide_process::Holder::Person;
            for c in &mut session.components {
                if c.holder == from {
                    c.holder = ide_process::Holder::Person;
                }
            }
            moved += 1;
        }
        if moved > 0 {
            self.mark(Invalidation::RunConfigurations);
        }
        moved
    }

    pub fn run_sessions(&self) -> &[RunSession] {
        &self.run_configs.sessions
    }

    pub fn run_session(&self, id: &RunSessionId) -> Option<&RunSession> {
        self.run_configs.sessions.iter().find(|s| &s.id == id)
    }

    /// When a component's readiness delay ends.
    pub(crate) fn run_sessions_deadline(&self) -> Option<Instant> {
        self.run_configs
            .sessions
            .iter()
            .flat_map(|s| &s.components)
            .filter(|c| c.state == ComponentState::Started && c.config.kind == RunKind::Service)
            .filter_map(|c| Some(c.started? + c.ready_within.unwrap_or(LONGEST_STEP)))
            .chain(self.steps_deadline())
            .chain(self.starts_deadline())
            .min()
    }

    /// When the step before that runs in a service has taken too long.
    fn steps_deadline(&self) -> Option<Instant> {
        self.run_configs
            .sessions
            .iter()
            .flat_map(|s| &s.components)
            .filter(|c| matches!(c.state, ComponentState::Before(_)) && !c.services.is_empty())
            .filter_map(|c| Some(c.step_started? + LONGEST_STEP))
            .min()
    }

    fn starts_deadline(&self) -> Option<Instant> {
        self.run_configs
            .sessions
            .iter()
            .flat_map(|s| &s.components)
            .filter(|c| c.state == ComponentState::Started)
            .filter_map(|c| match (&c.ready, c.ready_within) {
                (Readiness::Delay(ms), _) => c.started.map(|t| t + Duration::from_millis(*ms)),
                (_, Some(within)) => c.started.map(|t| t + within),
                _ => None,
            })
            .min()
    }

    pub(crate) fn run_sessions_active(&self) -> bool {
        self.run_configs.sessions.iter().any(|s| !s.is_finished())
    }

    /// Move every running session on (called by the owner loop while one
    /// is active).
    pub(crate) fn sync_run_sessions(&mut self) {
        let mut sessions = std::mem::take(&mut self.run_configs.sessions);
        let mut changed = false;
        for session in &mut sessions {
            if session.is_finished() {
                continue;
            }
            let before: Vec<ComponentState> =
                session.components.iter().map(|c| c.state.clone()).collect();
            self.advance_session(session);
            for c in &mut session.components {
                if matches!(c.state, ComponentState::Started | ComponentState::Ready)
                    && c.holder == ide_process::Holder::Person
                    && let Some(page) = c.page.take()
                {
                    self.page_wanted(&session.id, &c.configuration, &page);
                }
            }
            let moved = session
                .components
                .iter()
                .zip(&before)
                .any(|(c, b)| c.state != *b);
            if moved {
                self.session_notice(session);
            }
            changed |= moved;
        }
        // Sessions started meanwhile (none: this runs on the owner thread).
        sessions.append(&mut self.run_configs.sessions);
        self.run_configs.sessions = sessions;
        self.sync_run_pages();
        if changed {
            self.mark(Invalidation::RunConfigurations);
        }
    }

    // ---- planning ---------------------------------------------------------------

    /// The components to start for `id` in `mode`, in start order, each
    /// with what it waits for, its readiness and whether it is debugged.
    #[allow(clippy::type_complexity)]
    pub(crate) fn plan_components(&self, id: &str, mode: RunMode) -> Result<Vec<Planned>, String> {
        let entry = self
            .run_configuration(id)
            .ok_or_else(|| format!("no configuration `{id}`"))?;
        if let Some(issue) = entry
            .issues
            .iter()
            .find(|i| i.severity == crate::runconfig::Severity::Error)
        {
            return Err(format!("{}: {}", entry.config.name, issue.message));
        }
        let platform = crate::runconfig::current_platform();
        let config = entry.config.for_platform(platform);
        let usable = |config: &RunConfiguration| -> Result<(), String> {
            match mode {
                RunMode::Run if !config.kind.runnable() => {
                    Err(format!("{} can only be debugged", config.name))
                }
                RunMode::Debug if !config.kind.debuggable() => Err(format!(
                    "{} ({}) cannot be debugged; use Run",
                    config.name, config.kind
                )),
                _ => Ok(()),
            }
        };
        if config.kind != RunKind::Compound {
            usable(&config)?;
            return Ok(vec![Planned {
                config,
                after: Vec::new(),
                ready: Readiness::Started,
                ready_within: None,
                debugger: mode == RunMode::Debug,
            }]);
        }
        let order = crate::runconfig::component_order(&config)
            .ok_or("the components wait for each other in a loop")?;
        let mut out = Vec::new();
        for component in order {
            let child = self
                .run_configuration(&component.configuration)
                .ok_or_else(|| format!("component `{}` does not exist", component.configuration))?;
            if let Some(issue) = child
                .issues
                .iter()
                .find(|i| i.severity == crate::runconfig::Severity::Error)
            {
                return Err(format!("{}: {}", child.config.name, issue.message));
            }
            let child = child.config.for_platform(platform);
            let debugger = mode == RunMode::Debug && child.kind.debuggable();
            if !debugger && !child.kind.runnable() {
                return Err(format!("{} can only be debugged", child.name));
            }
            out.push(Planned {
                ready_within: component.ready_within(),
                config: child,
                after: component.after.clone(),
                ready: component.ready.clone(),
                debugger,
            });
        }
        let lasting = out.iter().filter(|c| c.ready != Readiness::Exited).count();
        if lasting > self.max_running_tasks() {
            return Err(format!(
                "{lasting} components keep running, but only {} tasks run at once",
                self.max_running_tasks()
            ));
        }
        let debugged = out.iter().filter(|c| c.debugger).count();
        if debugged > crate::debug::MAX_LIVE_SESSIONS {
            return Err(format!(
                "{debugged} components would be debugged at once, but only {} debug sessions run at once",
                crate::debug::MAX_LIVE_SESSIONS
            ));
        }
        Ok(out)
    }

    /// The folder a configuration runs in: its `root` label, else the
    /// folder whose file holds it.
    pub(crate) fn configuration_folder(
        &self,
        config: &RunConfiguration,
    ) -> Result<PathBuf, String> {
        if let Some(label) = &config.root {
            return self
                .roots()
                .iter()
                .find(|r| r.label() == label.as_str())
                .map(|r| r.root().to_path_buf())
                .ok_or_else(|| format!("no open folder is labelled `{label}`"));
        }
        self.run_configs
            .entries
            .iter()
            .find(|e| e.config.id == config.id)
            .map(|e| e.folder.clone())
            .or_else(|| self.workspace().map(|w| w.root().to_path_buf()))
            .ok_or_else(|| "no workspace is open".into())
    }

    /// The endpoint of `config` the person still has to confirm: one
    /// written in a shared (workspace) file and not confirmed this
    /// session. The person's own configurations need none.
    fn endpoint_to_confirm(&self, config: &RunConfiguration) -> Option<String> {
        let endpoint = config.endpoint.clone()?;
        let entry = self.run_configuration(&config.id)?;
        let key = (config.id.clone(), endpoint.clone());
        (entry.scope == crate::runconfig::Scope::Shared
            && !self.run_configs.confirmed_endpoints.contains(&key))
        .then_some(endpoint)
    }

    /// The person confirms configuration `id`'s endpoint (from a shared
    /// file) for this session. A changed endpoint needs confirming again.
    pub fn confirm_attach_endpoint(&mut self, id: &str) -> Result<String, String> {
        let entry = self.run_configuration(id).ok_or("no such configuration")?;
        let endpoint = entry
            .config
            .endpoint
            .clone()
            .ok_or("the configuration attaches to no endpoint")?;
        crate::attach::parse_endpoint(&endpoint)?;
        self.run_configs
            .confirmed_endpoints
            .insert((id.to_owned(), endpoint.clone()));
        self.mark(Invalidation::RunConfigurations);
        Ok(endpoint)
    }

    /// Whether a debug session of `config` can take everything it sets:
    /// attach takes no arguments, variables or folder, and a provider
    /// written before contract 3.1 takes no variables or folder.
    fn debug_options_supported(&self, config: &RunConfiguration) -> Result<(), String> {
        if config.kind == RunKind::Attach {
            return attach_takes_nothing(config);
        }
        if config.kind == RunKind::Page {
            return page_takes_nothing(config);
        }
        let wants = !config.env.is_empty() || config.cwd.is_some() || config.toolchain.is_some();
        let provider = config
            .project
            .as_deref()
            .and_then(|id| self.debug_provider_contract(id));
        match provider {
            Some((id, version)) if wants && version < ide_contracts::ContractVersion::new(3, 1) => {
                Err(format!(
                    "the debugger of {id} cannot take environment variables or a working folder (it was written for provider contract {version})"
                ))
            }
            _ => Ok(()),
        }
    }

    /// The build configurations a run configuration of `project` can
    /// choose; none when its language's tasks follow none.
    pub fn run_build_configurations(&self, project: &str) -> Vec<String> {
        let Some(project) = self.project(project) else {
            return Vec::new();
        };
        self.tasks_provider_id_of(&project.id)
            .and_then(|id| self.providers().get(&id))
            .filter(|p| p.builds_configurations(project))
            .map(|_| project.model.configurations.clone())
            .unwrap_or_default()
    }

    /// The debug adapters a run configuration of `project` can choose
    /// between; none when there is only one.
    pub fn run_debug_adapters(&self, project: &str) -> &'static [&'static str] {
        self.debug_provider_of(project)
            .and_then(|id| self.providers().get(&id))
            .map_or(&[], |p| p.debug_adapters())
    }

    /// Whether the project's language can follow the build configuration
    /// and the debug adapter `config` names. Neither is ever dropped.
    fn settings_supported(&self, config: &RunConfiguration, debugger: bool) -> Result<(), String> {
        let not_one_of = |what: &str, wanted: &str, known: &[String]| {
            if known.is_empty() {
                format!("this project offers no {what} to choose; clear `{wanted}`")
            } else {
                format!(
                    "this project has no {what} `{wanted}` (it has {})",
                    known.join(", ")
                )
            }
        };
        // Without its project nothing starts, which is said elsewhere.
        let Some(project) = config
            .project
            .as_deref()
            .filter(|id| self.project(id).is_some())
        else {
            return Ok(());
        };
        if config.unused_settings().is_none()
            && let Some(wanted) = &config.build_configuration
        {
            if config.module.is_some() || (debugger && config.program.is_some()) {
                return Err(format!(
                    "nothing is built here, so the build configuration `{wanted}` cannot be used; clear it"
                ));
            }
            let known = self.run_build_configurations(project);
            if !known.contains(wanted) {
                return Err(not_one_of("build configuration", wanted, &known));
            }
        }
        if debugger && let Some(wanted) = &config.adapter {
            let known: Vec<String> = (self.run_debug_adapters(project).iter())
                .map(|a| (*a).to_owned())
                .collect();
            if !known.contains(wanted) {
                return Err(not_one_of("debug adapter", wanted, &known));
            }
        }
        Ok(())
    }

    /// `config` with the values its launch profile sets, read from the
    /// project's files now: variables the configuration does not set
    /// itself, and arguments when it has none. Run and Debug start with
    /// the same values.
    fn with_launch_profile(
        &self,
        mut config: RunConfiguration,
        debugger: bool,
    ) -> Result<RunConfiguration, String> {
        let (Some(name), RunKind::Launch) = (&config.launch_profile, &config.kind) else {
            return Ok(config);
        };
        let project = config
            .project
            .as_deref()
            .and_then(|id| self.project(id))
            .ok_or_else(|| format!("{}: a launch profile needs its project", config.name))?;
        let provider = self
            .tasks_provider_id_of(&project.id)
            .and_then(|id| self.providers().get(&id).cloned())
            .ok_or_else(|| format!("{} has no tasks provider", config.name))?;
        let profile = provider
            .launch_profile(project, config.target.as_deref(), name)
            .map_err(|e| format!("{}: {e}", config.name))?;
        for (name, value) in profile.env {
            // Windows compares names without case.
            if !config
                .env
                .iter()
                .any(|e| e.name.eq_ignore_ascii_case(&name))
            {
                config.env.push(EnvEntry::text(name, value));
            }
        }
        if config.args.is_empty() {
            config.args = profile.args;
        }
        if !debugger {
            config.args.splice(0..0, profile.run_args);
        }
        // Checked again: these values come from a file of the project.
        match crate::runconfig::check(&config, crate::runconfig::Scope::Private)
            .into_iter()
            .find(|i| i.severity == crate::runconfig::Severity::Error)
        {
            Some(issue) => Err(format!("{}: {}", config.name, issue.message)),
            None => Ok(config),
        }
    }

    /// A variable with its value; a secret is read now.
    pub(crate) fn env_override(
        &self,
        entry: &crate::runconfig::EnvEntry,
    ) -> Result<EnvOverride, String> {
        let (value, secret) = match &entry.value {
            EnvEntryValue::Value(v) => (v.clone(), false),
            EnvEntryValue::Secret(name) => (self.run_secret(name)?.to_owned(), true),
        };
        Ok(EnvOverride {
            name: entry.name.clone(),
            value,
            secret,
        })
    }

    /// A configuration's variables as Run and Debug both pass them:
    /// values, secrets read now (marked secret), then the toolchain's
    /// variables (its `PATH` first) unless the configuration sets them.
    pub(crate) fn resolved_env(
        &self,
        config: &RunConfiguration,
    ) -> Result<Vec<EnvOverride>, String> {
        let mut env: Vec<EnvOverride> = Vec::new();
        for entry in &config.env {
            env.push(self.env_override(entry)?);
        }
        if let Some(req) = &config.toolchain {
            let (_, variables) = self.run_toolchain(req)?;
            for (name, value) in variables {
                let value = if name == "PATH" {
                    let mut dirs = vec![PathBuf::from(&value)];
                    dirs.extend(self.task_environment(None).path);
                    std::env::join_paths(dirs)
                        .map_err(|e| e.to_string())?
                        .to_string_lossy()
                        .into_owned()
                } else {
                    value
                };
                if !env.iter().any(|e| e.name == name) {
                    env.push(EnvOverride {
                        name,
                        value,
                        secret: false,
                    });
                }
            }
        }
        Ok(env)
    }

    /// What a debug session of `config` launches with: the same
    /// arguments, variables (secrets masked in the console) and working
    /// folder Run uses (ADR 0063, amendment 2). The working folder is
    /// relative to the project's folder, as for Run.
    fn debug_options(
        &self,
        config: &RunConfiguration,
        folder: &Path,
    ) -> Result<crate::debug::LaunchOptions, String> {
        let env = self.resolved_env(config)?;
        let base = config
            .project
            .as_deref()
            .and_then(|id| self.project(id).map(|p| p.root.clone()))
            .unwrap_or_else(|| folder.to_path_buf());
        let cwd = config.cwd.as_deref().map(|c| base.join(c));
        if let Some(cwd) = &cwd
            && !cwd.is_dir()
        {
            return Err(format!(
                "the working folder {} does not exist",
                cwd.display()
            ));
        }
        Ok(crate::debug::LaunchOptions {
            args: config.args.clone(),
            secret_values: env
                .iter()
                .filter(|e| e.secret)
                .map(|e| e.value.clone())
                .collect(),
            env: env.into_iter().map(|e| (e.name, e.value)).collect(),
            cwd,
            adapter: config.adapter.clone(),
            project_env: Vec::new(),
            built: None,
        })
    }

    /// The target whose artifact is debugged: a configuration may name one
    /// of its target's tasks by id.
    fn built_target(&self, config: &RunConfiguration) -> String {
        let wanted = config.target.clone().unwrap_or_default();
        self.current_or_stale_projects()
            .and_then(|r| {
                r.tasks
                    .iter()
                    .find(|t| Some(&t.project) == config.project.as_ref() && t.id == wanted)
            })
            .and_then(|t| t.target.clone())
            .unwrap_or(wanted)
    }

    /// The task a configuration runs (Run mode, or a step before).
    fn task_for(&self, config: &RunConfiguration, folder: &Path) -> Result<TaskConfig, String> {
        let env = self.resolved_env(config)?;
        // Relative to the folder the task runs in: the project's folder
        // for a project's task, the configuration's folder for a custom command.
        let cwd = config.cwd.clone().map(PathBuf::from);
        let label = format!("{} ({})", config.name, config.id);
        let id = TaskId(format!("run:{}", config.id));
        let terminal = config.console == Console::Terminal
            && matches!(config.kind, RunKind::Launch | RunKind::Custom);
        if config.kind == RunKind::Custom {
            // Runs in `folder` (the configuration's own folder, or the one
            // its `root` names): see `run_task_config_in`.
            let _ = folder;
            let program = config.program.clone().ok_or("no program")?;
            return Ok(TaskConfig {
                id,
                label,
                action: TaskAction::Run,
                project: None,
                target: None,
                command: TaskCommand::Custom {
                    program,
                    args: config.args.clone(),
                },
                extra_args: Vec::new(),
                cwd,
                env,
                configuration: None,
                terminal,
                problems: config.problems,
            });
        }
        let project = config
            .project
            .clone()
            .ok_or_else(|| format!("{} names no project", config.name))?;
        // A module by name: the project's tasks provider runs it
        // (`python -m`), whether or not discovery listed it.
        if let Some(module) = &config.module
            && matches!(config.kind, RunKind::Launch)
        {
            let provider = self
                .tasks_provider_id_of(&project)
                .ok_or_else(|| format!("{project} has no tasks provider to run a module"))?;
            return Ok(TaskConfig {
                id,
                label,
                action: TaskAction::Run,
                project: Some(project.clone()),
                target: Some(module.clone()),
                command: TaskCommand::Provider {
                    provider,
                    project,
                    task: format!("module:{module}"),
                },
                extra_args: config.args.clone(),
                cwd,
                env,
                configuration: config.build_configuration.clone(),
                terminal,
                problems: None,
            });
        }
        let report = self
            .current_or_stale_projects()
            .ok_or("projects have not been discovered yet; open the project first")?;
        let action = match &config.kind {
            RunKind::Launch | RunKind::Profile => TaskAction::Run,
            RunKind::Test | RunKind::Benchmark => TaskAction::Test,
            RunKind::Build => TaskAction::Build,
            _ => TaskAction::Run,
        };
        let wanted_target = config.target.as_deref().or(config.program.as_deref());
        let task = report
            .tasks
            .iter()
            .filter(|t| t.project == project)
            .find(|t| match &config.kind {
                RunKind::Provider(name) => t.id == *name,
                _ => {
                    t.action == action
                        && (wanted_target.is_none()
                            || t.target.as_deref() == wanted_target
                            || Some(t.id.as_str()) == wanted_target)
                }
            })
            .ok_or_else(|| {
                format!(
                    "the project offers no {} task for `{}`",
                    action.label().to_lowercase(),
                    wanted_target.unwrap_or("it")
                )
            })?;
        Ok(TaskConfig {
            id,
            label,
            action: task.action,
            project: Some(project),
            target: task.target.clone(),
            command: TaskCommand::Provider {
                provider: task.provider.clone(),
                project: task.project.clone(),
                task: task.id.clone(),
            },
            extra_args: config.args.clone(),
            cwd,
            env,
            configuration: config.build_configuration.clone(),
            terminal,
            problems: None,
        })
    }

    /// A step before a component: a task id from the task list, or a
    /// configuration id run as a task.
    fn before_task(&self, step: &str) -> Result<(TaskConfig, Option<PathBuf>), String> {
        if let Some(task) = self.task_configs().iter().find(|t| t.id.0 == step) {
            return Ok((task.clone(), None));
        }
        let entry = self
            .run_configuration(step)
            .ok_or_else(|| format!("`{step}` is neither a task nor a configuration"))?;
        let config = entry
            .config
            .for_platform(crate::runconfig::current_platform());
        if matches!(
            config.kind,
            RunKind::Compound | RunKind::Attach | RunKind::Page
        ) {
            return Err(format!("`{step}` cannot run as a step before"));
        }
        let folder = self.configuration_folder(&config)?;
        Ok((self.task_for(&config, &folder)?, Some(folder)))
    }

    // ---- the state machine -----------------------------------------------------

    fn advance_session(&mut self, session: &mut RunSession) {
        if session.stopping {
            return;
        }
        let mut index = 0;
        while index < session.components.len() {
            let ready_ids: Vec<String> = session
                .components
                .iter()
                .filter(|c| matches!(c.state, ComponentState::Ready | ComponentState::Exited))
                .map(|c| c.configuration.clone())
                .collect();
            let blocked = session.components.iter().any(|c| {
                matches!(
                    c.state,
                    ComponentState::Failed(_) | ComponentState::Cancelled
                ) && session.components[index].after.contains(&c.configuration)
            });
            let component = &mut session.components[index];
            if component.state == ComponentState::Waiting && blocked {
                component.state = ComponentState::Cancelled;
            }
            let waits = component.after.iter().any(|a| !ready_ids.contains(a));
            if component.state == ComponentState::Waiting && !waits {
                self.begin_component(component);
            } else if !component.state.is_finished() && component.state != ComponentState::Waiting {
                self.check_component(component);
            }
            index += 1;
        }
    }

    fn begin_component(&mut self, c: &mut ComponentRun) {
        if c.config.before.is_empty() {
            self.launch_component(c);
        } else {
            self.start_before(c, 0);
        }
    }

    fn start_before(&mut self, c: &mut ComponentRun, step: usize) {
        c.reached = step + 1;
        if let Some(config) = self.before_service(&c.config.before[step]) {
            c.state = match self.start_service(c, &config) {
                Ok(()) => ComponentState::Before(step),
                Err(e) => ComponentState::Failed(format!("{}: {e}", c.config.before[step])),
            };
            return;
        }
        let result = self
            .before_task(&c.config.before[step])
            .and_then(|(task, folder)| self.run_task_config_in(task, folder.as_deref()));
        match result {
            Ok(run) => {
                c.runs.push(run);
                c.state = ComponentState::Before(step);
            }
            Err(e) => c.state = ComponentState::Failed(format!("{}: {e}", c.config.before[step])),
        }
    }

    /// A step before that is a service configuration.
    fn before_service(&self, step: &str) -> Option<RunConfiguration> {
        if self.task_configs().iter().any(|t| t.id.0 == step) {
            return None;
        }
        let config = &self.run_configuration(step)?.config;
        (config.kind == RunKind::Service)
            .then(|| config.for_platform(crate::runconfig::current_platform()))
    }

    /// Whether it, or a step before it, uses a service.
    fn uses_a_service(&self, config: &RunConfiguration) -> bool {
        config.kind == RunKind::Service
            || config
                .before
                .iter()
                .any(|step| self.before_service(step).is_some())
    }

    fn start_service(
        &mut self,
        c: &mut ComponentRun,
        config: &RunConfiguration,
    ) -> Result<(), String> {
        let folder = self.configuration_folder(config)?;
        c.step_started = Some(Instant::now());
        c.services.push(self.service_run_start(config, &folder)?);
        Ok(())
    }

    /// Follow a component in a service.
    fn check_service_component(&mut self, c: &mut ComponentRun, run: u64) {
        let Some(view) = self.service_run(run) else {
            c.state = ComponentState::Failed("the run was lost".into());
            return;
        };
        if let Some(task) = view.task.filter(|t| !c.runs.contains(t)) {
            c.runs.push(task);
            // Delays count from its start, not from the question before.
            c.started = Some(Instant::now());
        }
        let acts = c
            .config
            .service
            .as_ref()
            .is_some_and(|s| s.action.is_some());
        match view.state {
            ServiceRunState::Done => c.state = ComponentState::Exited,
            ServiceRunState::Stopped => c.state = ComponentState::Cancelled,
            ServiceRunState::Failed(why) => c.state = ComponentState::Failed(why),
            ServiceRunState::Running if acts || c.state != ComponentState::Started => {}
            ServiceRunState::Running => {
                let ready = match &c.ready {
                    Readiness::Healthy => {
                        self.service_run_watch_health(run);
                        view.healthy
                    }
                    rule => view
                        .task
                        .is_some_and(|t| self.task_ready(t, rule, c.started)),
                };
                if ready {
                    c.state = ComponentState::Ready;
                }
            }
            ServiceRunState::Preparing => {}
        }
        // An action that waits for health is bounded too.
        let healthy =
            acts && (c.config.service.as_ref()).is_some_and(|s| s.until == Until::Healthy);
        let within = c.ready_within.or_else(|| healthy.then_some(LONGEST_STEP));
        if c.state == ComponentState::Started
            && let (Some(within), Some(started)) = (within, c.started)
            && started.elapsed() >= within
        {
            self.service_run_stop(run);
            let rule = if healthy {
                &Readiness::Healthy
            } else {
                &c.ready
            };
            c.state = ComponentState::Failed(not_ready(within, rule));
        }
    }

    /// Whether a running task counts as ready by `rule`.
    fn task_ready(&self, run: RunId, rule: &Readiness, started: Option<Instant>) -> bool {
        match rule {
            Readiness::Started => true,
            Readiness::Exited | Readiness::Healthy => false,
            Readiness::Delay(ms) => {
                started.is_some_and(|t| t.elapsed() >= Duration::from_millis(*ms))
            }
            Readiness::Output(text) => [
                ide_languages::provider::OutputStream::Stdout,
                ide_languages::provider::OutputStream::Stderr,
            ]
            .iter()
            .any(|s| {
                self.task_output(run, *s)
                    .is_some_and(|o| o.contains(text.as_str()))
            }),
        }
    }

    fn launch_component(&mut self, c: &mut ComponentRun) {
        c.launched = true;
        let result: Result<(), String> = (|| {
            if c.config.kind == RunKind::Service {
                let config = c.config.clone();
                self.start_service(c, &config)?;
                c.state = ComponentState::Started;
                c.started = Some(Instant::now());
                return Ok(());
            }
            let folder = self.configuration_folder(&c.config)?;
            if !c.debugger {
                let task = self.task_for(&c.config, &folder)?;
                c.runs.push(self.run_task_config_in(task, Some(&folder))?);
                c.state = ComponentState::Started;
                c.started = Some(Instant::now());
                return Ok(());
            }
            let project = c.config.project.clone();
            match (&c.config.kind, &c.config.program, c.config.process) {
                (RunKind::Attach, _, _) if c.config.endpoint.is_some() => {
                    let project = project.ok_or("an attach needs a project (its debugger)")?;
                    attach_takes_nothing(&c.config)?;
                    let endpoint = c.config.endpoint.clone().unwrap_or_default();
                    if let Some(endpoint) = self.endpoint_to_confirm(&c.config) {
                        return Err(format!("confirm the endpoint {endpoint} first"));
                    }
                    c.debug = Some(self.debug_attach_endpoint(&project, &endpoint)?);
                }
                (RunKind::Attach, _, Some(pid)) => {
                    let project = project.ok_or("an attach needs a project (its debugger)")?;
                    attach_takes_nothing(&c.config)?;
                    c.debug =
                        Some(self.debug_attach_with(&project, pid, c.config.adapter.clone())?);
                }
                (RunKind::Page, _, _) => {
                    let project = project.ok_or("a page needs a project (its debugger)")?;
                    page_takes_nothing(&c.config)?;
                    let url = c.config.browser.clone().unwrap_or_default();
                    let root = match &c.config.cwd {
                        Some(cwd) => folder.join(cwd),
                        None => (self.project(&project))
                            .map(|p| p.root.clone())
                            .ok_or_else(|| format!("unknown project `{project}`"))?,
                    };
                    c.debug = Some(self.debug_page(&project, &url, &root)?);
                }
                (RunKind::Launch, _, _) if c.config.module.is_some() => {
                    let project = project.ok_or("debugging a module needs its project")?;
                    let module = c.config.module.clone().unwrap_or_default();
                    let options = self.debug_options(&c.config, &folder)?;
                    c.debug =
                        Some(self.debug_module_options(&project, &module, options, c.holder)?);
                }
                (_, Some(program), _) => {
                    let project = project.ok_or("debugging a program needs its project")?;
                    let path = program_path(&folder, program);
                    let mut options = self.debug_options(&c.config, &folder)?;
                    if let ide_process::Holder::AgentSession(session) = c.holder {
                        options.built = self.agent_built_program(
                            ide_contracts::wire::AgentSessionId(session),
                            &c.configuration,
                        );
                    }
                    c.debug = Some(self.debug_program_options(&project, &path, options, c.holder)?);
                }
                (_, None, _) => {
                    // Build the project, then debug the target it built.
                    let mut build = c.config.clone();
                    build.kind = RunKind::Build;
                    build.target = None;
                    build.args = Vec::new();
                    let task = self.task_for(&build, &folder)?;
                    c.runs.push(self.run_task_config(task)?);
                    c.state = ComponentState::Building;
                    return Ok(());
                }
            }
            c.state = ComponentState::Started;
            c.started = Some(Instant::now());
            Ok(())
        })();
        if let Err(e) = result {
            c.state = ComponentState::Failed(e);
        }
    }

    /// Post or update `session`'s notification with its steps: the steps
    /// before each component, then the component itself. A session of one
    /// step gets none (its task's own notification says it all).
    fn session_notice(&mut self, session: &mut RunSession) {
        use crate::notifications as n;
        let steps = session_steps(session, &|id| {
            self.run_configuration(id)
                .map_or_else(|| id.to_owned(), |e| e.config.name.clone())
        });
        if steps.len() < 2 {
            return;
        }
        // Over the bound, the plan is not listed (the summary still is).
        let steps = if steps.len() > n::MAX_PROGRESS_STEPS {
            Vec::new()
        } else {
            steps
        };
        let id = match session.notice {
            Some(id) => id,
            None => {
                let mut spec = n::NotificationSpec::new(
                    n::NotificationLevel::Info,
                    n::NotificationSource::Subsystem("run"),
                    format!("{} {}", session.mode.label(), session.name),
                    session.summary(),
                );
                spec.progress = Some(n::NotificationProgress::default());
                spec.target = Some(n::NotificationTarget::View("debug".into()));
                spec.awaited = true;
                let id = self.notify(spec);
                session.notice = Some(id);
                id
            }
        };
        let _ = self.notification_steps(id, steps);
        if session.is_finished() {
            // The plan goes with the progress; the first failure stays in
            // the text.
            let failed = session.components.iter().find_map(|c| match &c.state {
                ComponentState::Failed(why) => Some(format!("{}: {why}", c.name)),
                _ => None,
            });
            let (level, text) = match failed {
                Some(why) => (
                    n::NotificationLevel::Error,
                    format!("{}. {why}", session.summary()),
                ),
                None => (n::NotificationLevel::Success, session.summary()),
            };
            self.finish_notification(id, level, &text);
        } else {
            self.notification_progress(id, None, Some(&session.summary()));
        }
    }

    fn check_component(&mut self, c: &mut ComponentRun) {
        let last = c
            .runs
            .last()
            .and_then(|r| self.task_run(*r))
            .map(|v| v.state);
        let service = c.services.last().copied();
        match c.state.clone() {
            ComponentState::Before(step)
                if self.before_service(&c.config.before[step]).is_some() =>
            {
                match service.and_then(|s| self.service_run(s)).map(|v| v.state) {
                    Some(ServiceRunState::Done) => {
                        if step + 1 < c.config.before.len() {
                            self.start_before(c, step + 1);
                        } else {
                            self.launch_component(c);
                        }
                    }
                    Some(ServiceRunState::Failed(why)) => {
                        c.state =
                            ComponentState::Failed(format!("{}: {why}", c.config.before[step]));
                    }
                    Some(ServiceRunState::Stopped) | None => {
                        c.state =
                            ComponentState::Failed(format!("{} stopped", c.config.before[step]));
                    }
                    Some(_) if c.step_started.is_some_and(|t| t.elapsed() >= LONGEST_STEP) => {
                        if let Some(run) = service {
                            self.service_run_stop(run);
                        }
                        c.state = ComponentState::Failed(format!(
                            "{} did not finish within {} s",
                            c.config.before[step],
                            LONGEST_STEP.as_secs()
                        ));
                    }
                    Some(_) => {}
                }
            }
            ComponentState::Before(step) => match last {
                Some(RunState::Exited { success: true, .. }) => {
                    if step + 1 < c.config.before.len() {
                        self.start_before(c, step + 1);
                    } else {
                        self.launch_component(c);
                    }
                }
                Some(state) if state.is_finished() => {
                    c.state = ComponentState::Failed(format!(
                        "{} {}",
                        c.config.before[step],
                        state.label()
                    ));
                }
                None => c.state = ComponentState::Failed("a step before was lost".into()),
                _ => {}
            },
            ComponentState::Building => match last {
                Some(RunState::Exited { success: true, .. }) => {
                    let run = *c.runs.last().expect("a build run");
                    let target = self.built_target(&c.config);
                    let started = self
                        .configuration_folder(&c.config)
                        .and_then(|folder| self.debug_options(&c.config, &folder))
                        .and_then(|options| self.debug_artifact_options(run, &target, options));
                    match started {
                        Ok(id) => {
                            c.debug = Some(id);
                            c.state = ComponentState::Started;
                            c.started = Some(Instant::now());
                        }
                        Err(e) => c.state = ComponentState::Failed(e),
                    }
                }
                Some(state) if state.is_finished() => {
                    c.state = ComponentState::Failed(format!("the build {}", state.label()));
                }
                None => c.state = ComponentState::Failed("the build run was lost".into()),
                _ => {}
            },
            ComponentState::Started | ComponentState::Ready
                if c.config.kind == RunKind::Service =>
            {
                match service {
                    Some(run) => self.check_service_component(c, run),
                    None => c.state = ComponentState::Failed("nothing was started".into()),
                }
            }
            ComponentState::Started | ComponentState::Ready => {
                if let Some(id) = c.debug {
                    match self.debug_session_by_id(id).map(|s| s.state().clone()) {
                        Some(ide_debug::SessionState::Ended) => c.state = ComponentState::Exited,
                        Some(ide_debug::SessionState::Failed(why)) => {
                            c.state = ComponentState::Failed(why)
                        }
                        Some(_) => c.state = ComponentState::Ready,
                        // Dropped to make room for newer sessions.
                        None => c.state = ComponentState::Exited,
                    }
                    return;
                }
                let Some(run) = c.runs.last().copied() else {
                    c.state = ComponentState::Failed("nothing was started".into());
                    return;
                };
                match last {
                    Some(RunState::Exited { success: true, .. }) => {
                        c.state = ComponentState::Exited
                    }
                    Some(RunState::Cancelled) => c.state = ComponentState::Cancelled,
                    Some(state) if state.is_finished() => {
                        c.state = ComponentState::Failed(state.label())
                    }
                    None => c.state = ComponentState::Failed("the run was lost".into()),
                    Some(RunState::Running) if c.state == ComponentState::Started => {
                        let ready = self.task_ready(run, &c.ready, c.started);
                        if ready {
                            c.state = ComponentState::Ready;
                        } else if let (Some(within), Some(started)) = (c.ready_within, c.started)
                            && started.elapsed() >= within
                        {
                            // Bounded: stop what it started and say why.
                            self.cancel_task(run);
                            c.state = ComponentState::Failed(not_ready(within, &c.ready));
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn cancel_session_parts(&mut self, session: &mut RunSession) {
        for c in &mut session.components {
            for run in c.runs.clone() {
                if self.task_run(run).is_some_and(|v| v.state.is_active()) {
                    self.cancel_task(run);
                }
            }
            // Each removes what it created, and nothing else.
            for run in c.services.clone() {
                self.service_run_stop(run);
            }
            if let Some(id) = c.debug {
                // Only this session's own debug session; others keep going.
                self.debug_stop_session(id);
            }
            if !c.state.is_finished() {
                c.state = ComponentState::Cancelled;
            }
        }
    }

    /// What every start of `config` needs: an open, trusted folder and a
    /// toolchain that resolves.
    fn check_component_start(&self, config: &RunConfiguration) -> Result<(), String> {
        let folder = self.configuration_folder(config)?;
        self.authorize_scope(crate::trust::Permission::WorkspaceExecution, &folder)?;
        if let Some(req) = &config.toolchain {
            self.run_toolchain(req)
                .map_err(|e| format!("{}: toolchain `{req}`: {e}", config.name))?;
        }
        if config.kind == RunKind::Service {
            self.service_run_ready(config)
                .map_err(|e| format!("{}: {e}", config.name))?;
        }
        for step in config.before.iter().filter_map(|s| self.before_service(s)) {
            self.service_run_ready(&step)
                .map_err(|e| format!("{}: {e}", step.name))?;
        }
        Ok(())
    }

    /// The run status item's text: the selected configuration and how
    /// many sessions are running (`None` without configurations).
    pub fn run_status(&self) -> Option<String> {
        let selected = self.selected_run_configuration()?;
        let running = self
            .run_configs
            .sessions
            .iter()
            .filter(|s| !s.is_finished())
            .count();
        Some(match running {
            0 => selected.config.name.clone(),
            n => format!("{} · {n} running", selected.config.name),
        })
    }

    /// The selection with why Run and Debug are off, for the toolbar.
    pub fn run_selection(&self) -> Option<crate::run_configs::RunSelection> {
        let entry = self.selected_run_configuration()?;
        let reason = |mode: RunMode| -> Option<String> {
            if self.workspace().is_none() {
                return Some("open a folder first".into());
            }
            match self.plan_components(&entry.config.id, mode) {
                Err(e) => Some(e),
                Ok(components) => components
                    .iter()
                    .find_map(|p| self.check_component_start(&p.config).err()),
            }
        };
        Some(crate::run_configs::RunSelection {
            id: entry.config.id.clone(),
            name: entry.config.name.clone(),
            kind: entry.config.kind.clone(),
            run_disabled: reason(RunMode::Run),
            debug_disabled: reason(RunMode::Debug),
        })
    }
}

/// Attaching joins a process that is already running: its arguments,
/// variables and folder were set when it started.
fn attach_takes_nothing(config: &RunConfiguration) -> Result<(), String> {
    let set: Vec<&str> = [
        (!config.args.is_empty()).then_some("arguments"),
        (!config.env.is_empty()).then_some("environment variables"),
        config.cwd.is_some().then_some("a working folder"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if set.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} attaches to a running process, which cannot take {}",
            config.name,
            set.join(", ")
        ))
    }
}

/// Said in the preview of every page that is debugged.
const PAGE_NOTICE: &str = "Starts a Chromium-based browser with an empty temporary profile: you are not signed in there, and what it saves is deleted afterwards. The page's program must already be listening.";

/// A page runs in a browser Sorite starts: it takes no arguments or
/// variables, and its folder says where its files are served from.
fn page_takes_nothing(config: &RunConfiguration) -> Result<(), String> {
    let set: Vec<&str> = [
        (!config.args.is_empty()).then_some("arguments"),
        (!config.env.is_empty()).then_some("environment variables"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if set.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} opens a page in a browser, which cannot take {}",
            config.name,
            set.join(" or ")
        ))
    }
}

/// A configuration's program in its folder, in the platform's own form:
/// `api/script.apia` gives `api\script.apia` on Windows, so it compares
/// equal to the same file named by an editor or a breakpoint.
fn program_path(
    folder: &std::path::Path,
    program: impl AsRef<std::path::Path>,
) -> std::path::PathBuf {
    folder.join(
        program
            .as_ref()
            .components()
            .collect::<std::path::PathBuf>(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runconfig::Scope;

    /// A terminal and a page are for the person: an agent's start of a
    /// configuration in a terminal is refused, and one with a page opens
    /// none.
    #[test]
    fn an_agent_gets_no_terminal_and_opens_no_page() {
        let agent = ide_process::Holder::AgentSession(1);
        let dir = tempfile::tempdir().unwrap();
        let root = crate::workspace::canonicalize(dir.path())
            .unwrap()
            .join("work");
        std::fs::create_dir_all(&root).unwrap();
        let mut ide = Ide::new(crate::IdeOptions::new(crate::config::ConfigPaths::at(
            dir.path().join("config"),
        )));
        ide.open_workspace(&root).unwrap();
        ide.set_workspace_trust(true).unwrap();
        let mut config = RunConfiguration::new("tool", "Tool", RunKind::Custom);
        config.program = Some("rustc".into());
        config.args = vec!["--version".into()];
        // Not on this computer, so it would open at once.
        config.browser = Some("https://sorite.invalid/".into());
        ide.save_run_configuration(config.clone(), Scope::Private, None)
            .unwrap();
        for (holder, pages) in [(agent, 0), (ide_process::Holder::Person, 1)] {
            let session = ide
                .start_run_configuration_held("tool", RunMode::Run, holder)
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(20);
            while !ide.run_session(&session).unwrap().is_finished() {
                assert!(Instant::now() < deadline);
                ide.poll(Instant::now());
                ide.wait_for_background(Duration::from_millis(10));
            }
            assert_eq!(ide.take_run_pages().len(), pages, "{holder:?}");
        }
        config.console = Console::Terminal;
        ide.save_run_configuration(config, Scope::Private, Some("tool"))
            .unwrap();
        let why = ide
            .start_run_configuration_held("tool", RunMode::Run, agent)
            .unwrap_err();
        assert!(why.contains("only you"), "{why}");
        assert!(ide.terminals().is_empty());
    }
}
