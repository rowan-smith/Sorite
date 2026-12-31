//! Builds an agent session starts (AG-020, ADR 0118), and what holds them
//! to the plan the person approved. Glue at the composition root: it joins
//! the agent sessions subsystem with the task runner, whose runs, output
//! readers and supervisor it uses.
//!
//! - **One program.** An agent names a run configuration of its charter.
//!   What is built is the program that configuration launches, in the form
//!   its language's provider states for agents. Nothing else can be named.
//! - **The plan is approved, not the name.** The core finds out what the
//!   build would run and shows it to the person. Each build is compared
//!   with that right before it starts, right after and when it ended
//!   ([`crate::build_fingerprint`]); a difference asks again.
//! - **Building runs code.** Build scripts, procedural macros and wrappers
//!   are ordinary programs with the person's rights. The process limits are
//!   those of every agent-held tree; they do not contain what it reads,
//!   changes or reaches.
//! - **Nothing is installed.** The build tool itself neither downloads nor
//!   changes the lock file. That is a setting of the tool, not a wall: a
//!   build script can still open a connection.
//! - **The person's work comes first.** No build with unsaved files, none
//!   beside a build, test or program of the person in the same folder.
//!
//! On Linux and Windows since the owner's decision of 2026-12-29
//! ([`crate::access::AGENT_DEBUG_PLATFORM`]), never in macOS product builds.
//! The same comparison holds agent test runs (AG-013) to the build
//! definition of the charter's approval.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_contracts::CallContext;
use ide_contracts::wire::{AgentSessionId, ContractError, EvidenceId, OperationClass};
use ide_languages::provider::{BuildBlocked, OutputStream, TaskAction, TaskSeverity};
use ide_process::redaction::{Profile, redact};
use serde::Serialize;

use crate::Ide;
use crate::access::{AccessClass, Privilege, Request, agent_refusal_error};
use crate::agent_sessions::{Acquire, AgentRefusal, AgentSessionState, OwnedResource};
use crate::build_outputs::{AgentOutput, MAX_FOLDERS};
use crate::build_records::{Looking, ProgramCheck, ProgramState};
use crate::debug::Holder;
use crate::invalidations::Invalidation;
use crate::runconfig::RunKind;
use crate::shared_ids::RunId;
use crate::task_requests::{RunState, TaskCommand, TaskConfig, TaskId};
use crate::tasks::{AgentForm, AgentKind, AgentPlan, Reading};
use crate::trust::Permission;

/// Agent builds running at once, over all agent sessions.
pub const MAX_LIVE_AGENT_BUILDS: usize = 1;
/// Builds one approval allows: unless the person chooses, and at most.
pub const DEFAULT_BUILDS: u32 = 5;
pub const MAX_BUILDS: u32 = 10;
/// How long one build may take, in minutes: unless the person chooses, and
/// at most.
pub const DEFAULT_BUILD_MINUTES: u32 = 10;
pub const MAX_BUILD_MINUTES: u32 = 30;
/// Approvals one session keeps; the oldest decided one goes first.
pub const MAX_BUILD_APPROVALS: usize = 16;
/// Builds one session keeps for reading.
const MAX_KEPT_BUILDS: usize = 16;
/// Problems one result has, and characters of one message.
pub const MAX_BUILD_PROBLEMS: usize = 32;
const MAX_MESSAGE: usize = 300;
/// The end of the error output a failed build without problems has.
const ERROR_TAIL: usize = 4 * 1024;
/// Names of build-time code one approval lists.
const MAX_SHOWN_CODE: usize = 64;

/// What the person is told, word for word (ADR 0118 section 3).
pub const BUILDING_RUNS_CODE: &str = "Building runs code of this project and its dependencies with your rights. Sorite limits how long it runs and how much it uses. It does not limit what it can read, change or reach.";
/// Why offline is not the same as cut off.
pub const OFFLINE_IS_NOT_ISOLATION: &str = "The build tool downloads nothing and leaves the lock file as it is. Code that runs during the build can still use the network.";

/// Where an approval is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BuildApprovalState {
    /// Sorite is finding out what the build would run.
    Reading,
    Waiting,
    Approved,
    Declined,
    /// What it would run changed; a new approval was asked for.
    Superseded,
    /// It cannot be built this way.
    Refused,
}

/// What an approval is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum BuildSubject {
    /// The program this run configuration launches.
    Build { configuration: String },
    /// The tests of a project, whose build definition changed since the
    /// charter was approved.
    Tests { project: String },
}

/// Code a build runs before the program exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShownCode {
    pub kind: String,
    pub name: String,
    pub path: PathBuf,
}

/// What would run, as the person sees it. Variables are not listed: their
/// values can be secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShownPlan {
    /// The program and its arguments.
    pub command: Vec<String>,
    pub folder: PathBuf,
    /// The program it is to make.
    pub program: Option<PathBuf>,
    /// Where it writes.
    pub output: Option<PathBuf>,
    /// The programs it starts, by role.
    pub tools: Vec<(String, PathBuf)>,
    pub code: Vec<ShownCode>,
    /// More of it than is listed.
    pub more_code: usize,
    /// Packages from elsewhere whose code can run too.
    pub external_packages: Option<usize>,
    /// Files whose content is part of the approval.
    pub files: usize,
    pub digest: String,
}

/// A build an agent asked for, as the person approves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BuildApproval {
    pub id: u64,
    pub subject: BuildSubject,
    /// The configuration's or project's name.
    pub name: String,
    pub state: BuildApprovalState,
    pub plan: Option<ShownPlan>,
    /// What is different from what was approved before.
    pub changed: Vec<String>,
    /// Why it was refused.
    pub reason: Option<String>,
    /// Builds it allows, and those already used.
    pub builds: u32,
    pub used: u32,
    /// How long one may take.
    pub minutes: u32,
}

/// A build of a session.
#[derive(Debug, Clone)]
struct SessionBuild {
    run: RunId,
    approval: u64,
    configuration: String,
    project: String,
    root: PathBuf,
    program: PathBuf,
    target: String,
    kind: String,
    /// Proposals applied while it ran, once the person was told.
    noticed: bool,
    /// Proposals applied before it was started.
    applied: Vec<u64>,
    /// The program after it ended.
    checked: Option<ProgramCheck>,
    checking: Option<Arc<Looking>>,
    evidence: Option<EvidenceId>,
    settled: bool,
}

/// What the last call for a configuration led to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum AgentBuildStart {
    /// Sorite is finding out what it would run.
    Reading {
        approval: u64,
    },
    /// The person has to approve it first.
    Waiting {
        approval: u64,
    },
    Started {
        build: u64,
    },
}

/// A session's build approvals and builds.
#[derive(Debug, Default)]
pub(crate) struct SessionBuilds {
    pub(crate) approvals: Vec<BuildApproval>,
    /// What each approval was made from.
    plans: BTreeMap<u64, Arc<Reading>>,
    /// The build definition of each chartered test project, as it was when
    /// the charter was approved.
    baselines: BTreeMap<String, Arc<Reading>>,
    builds: Vec<SessionBuild>,
    /// Refused test runs that were already asked about.
    asked: BTreeSet<RunId>,
    last: BTreeMap<String, AgentBuildStart>,
    /// Where it builds each project, the newest last.
    outputs: Vec<(String, Arc<AgentOutput>)>,
    /// Debug sessions it started, with the program of its own each runs.
    debugged: Vec<(u64, PathBuf)>,
    /// Looks at the program of a configuration before it is debugged.
    looks: BTreeMap<String, (PathBuf, Arc<Looking>)>,
    /// The session's own, for digests of variables.
    key: std::hash::RandomState,
    #[cfg(any(test, feature = "testing"))]
    limit_for_test: Option<Duration>,
}

/// A problem a build reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BuildProblem {
    pub severity: String,
    pub code: Option<String>,
    /// Inside the workspace only.
    pub file: Option<String>,
    pub line: Option<u32>,
    pub message: String,
}

/// What a build of the session came to, as the agent is told. Text in it
/// was written by the project and its tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentBuildReport {
    pub build: u64,
    pub configuration: String,
    /// `running`, `built`, `failed`, `stopped`, `changed`, `blocked` or
    /// `other-program`.
    pub state: String,
    /// Why, unless it was built.
    pub reason: Option<String>,
    /// The approval asked for because something changed.
    pub approval: Option<u64>,
    pub program: Option<ProgramCheck>,
    pub errors: usize,
    pub warnings: usize,
    /// Errors first, at most [`MAX_BUILD_PROBLEMS`].
    pub problems: Vec<BuildProblem>,
    /// The end of the error output, when no problem was recognised.
    pub output: Option<String>,
    /// Applied proposals the program was built with. Only for a program
    /// that is up to date.
    pub includes: Vec<u64>,
    /// Applied proposals with files that the build tool did not name.
    pub not_named: Vec<ChangeNotNamed>,
    pub plan: Option<String>,
    pub seconds: u64,
    pub evidence: Option<EvidenceId>,
}

/// An applied proposal with files that the build tool did not name as read.
/// Whether they are in the program is not known: a script can read a file
/// without saying so, and one that was removed cannot be named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangeNotNamed {
    pub proposal: u64,
    pub files: Vec<String>,
}

/// Files named of one such proposal.
const MAX_NOT_NAMED: usize = 8;

/// The same, for the summary of a piece of evidence.
pub(crate) fn not_named_text(not_named: &[ChangeNotNamed]) -> String {
    if not_named.is_empty() {
        return String::new();
    }
    let ids: Vec<String> = not_named.iter().map(|u| u.proposal.to_string()).collect();
    format!(
        "; the build tool does not name every file of proposal {}",
        ids.join(", ")
    )
}

fn refused(why: impl Into<String>) -> ContractError {
    agent_refusal_error(&AgentRefusal::Denied(why.into()))
}

fn bound_session(cx: &CallContext) -> Result<AgentSessionId, ContractError> {
    cx.agent_session()
        .map(|b| b.session)
        .ok_or_else(|| refused("this is made only in an agent session"))
}

fn clip(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if out.len() < text.len() {
        out.push('…');
    }
    out
}

fn shown(plan: &AgentPlan) -> ShownPlan {
    let d = &plan.definition;
    ShownPlan {
        command: plan.command.clone(),
        folder: plan.cwd.clone(),
        program: plan.made.as_ref().map(|m| m.program.clone()),
        output: plan.made.as_ref().map(|m| m.output.clone()),
        tools: d.programs.clone().into_iter().collect(),
        code: d
            .code
            .iter()
            .take(MAX_SHOWN_CODE)
            .map(|c| ShownCode {
                kind: c.kind.label().to_owned(),
                name: c.name.clone(),
                path: c.path.clone(),
            })
            .collect(),
        more_code: d.code.len().saturating_sub(MAX_SHOWN_CODE),
        external_packages: d.external_packages,
        files: d.files.len(),
        digest: plan.fingerprint.id(),
    }
}

impl SessionBuilds {
    /// The session is over: its folders go.
    pub(crate) fn close(&mut self) {
        self.outputs.clear();
    }

    /// The view of this session keeps no more than this many approvals: the
    /// oldest decided one makes room.
    fn add(&mut self, mut approval: BuildApproval) -> Option<u64> {
        if self.approvals.len() >= MAX_BUILD_APPROVALS {
            let done = self.approvals.iter().position(|a| {
                !matches!(
                    a.state,
                    BuildApprovalState::Waiting | BuildApprovalState::Reading
                )
            })?;
            let gone = self.approvals.remove(done);
            self.plans.remove(&gone.id);
        }
        let id = self.approvals.iter().map(|a| a.id).max().unwrap_or(0) + 1;
        approval.id = id;
        self.approvals.push(approval);
        Some(id)
    }

    fn approval(&mut self, id: u64) -> Option<&mut BuildApproval> {
        self.approvals.iter_mut().find(|a| a.id == id)
    }

    /// What was approved, or asked for, for `subject` does not hold any
    /// more.
    fn supersede(&mut self, subject: &BuildSubject) {
        for a in self.approvals.iter_mut().filter(|a| {
            a.subject == *subject
                && matches!(
                    a.state,
                    BuildApprovalState::Approved | BuildApprovalState::Waiting
                )
        }) {
            a.state = BuildApprovalState::Superseded;
        }
    }
}

/// What a build is asked for: checked, and nothing started.
struct Target {
    configuration: String,
    name: String,
    project: String,
    root: PathBuf,
    program: PathBuf,
}

impl Ide {
    /// Whether any agent session is live.
    pub(crate) fn agent_session_live(&self) -> bool {
        self.agent_sessions
            .as_ref()
            .is_some_and(crate::agent_sessions::AgentSessions::any_live)
    }

    fn session_builds(&self, session: AgentSessionId) -> Option<&SessionBuilds> {
        self.agent_sessions.as_ref()?.builds_of(session)
    }

    fn with_builds<R>(
        &mut self,
        session: AgentSessionId,
        step: impl FnOnce(&mut SessionBuilds) -> R,
    ) -> Option<R> {
        self.with_agent_sessions(|a, cx| {
            let done = step(a.builds_mut(session)?);
            cx.mark(Invalidation::AgentSessions);
            Some(done)
        })
        .flatten()
    }

    // ---- asking for a build ----------------------------------------------

    /// Build the program run configuration `configuration` launches, as the
    /// person approved it; otherwise find out what that would run and ask.
    pub fn agent_build_run(
        &mut self,
        cx: &CallContext,
        configuration: &str,
    ) -> Result<AgentBuildStart, ContractError> {
        let session = bound_session(cx)?;
        let folder = self
            .run_configuration(configuration)
            .map(|e| e.config.clone())
            .and_then(|c| self.configuration_folder(&c).ok());
        let mut request = Request::new(AccessClass::Privileged(Privilege::Process))
            .agent_operation(OperationClass::BuildRun)
            .needs(Permission::WorkspaceExecution);
        if let Some(folder) = folder.as_deref() {
            request = request.at(folder);
        }
        self.agent_call(cx, request, "build.run")?;
        let target = self.agent_build_target(session, configuration)?;
        let subject = BuildSubject::Build {
            configuration: configuration.to_owned(),
        };
        let found = self.session_builds(session).and_then(|b| {
            b.approvals
                .iter()
                .rev()
                .find(|a| {
                    a.subject == subject
                        && matches!(
                            a.state,
                            BuildApprovalState::Reading
                                | BuildApprovalState::Waiting
                                | BuildApprovalState::Approved
                        )
                })
                .cloned()
        });
        // Local packages can lie outside the project's folder.
        let folders = found
            .as_ref()
            .and_then(|a| self.session_builds(session)?.plans.get(&a.id)?.now()?.ok())
            .map(|plan| plan.definition.folders.clone())
            .unwrap_or_default();
        self.agent_build_room(&target, &folders)?;
        let start = match found {
            Some(a) if a.state == BuildApprovalState::Reading => {
                AgentBuildStart::Reading { approval: a.id }
            }
            Some(a) if a.state == BuildApprovalState::Waiting => {
                AgentBuildStart::Waiting { approval: a.id }
            }
            Some(a) if a.used < a.builds => self.agent_build_start(session, &target, &a)?,
            // Its builds are used up: the person decides again.
            _ => self.agent_build_ask(session, &target, subject)?,
        };
        self.with_builds(session, |b| b.last.insert(configuration.to_owned(), start));
        Ok(start)
    }

    /// What the last [`Ide::agent_build_run`] for `configuration` led to.
    pub(crate) fn agent_build_last(
        &self,
        session: AgentSessionId,
        configuration: &str,
    ) -> Option<AgentBuildStart> {
        self.session_builds(session)?
            .last
            .get(configuration)
            .copied()
    }

    /// Refuse a build while the project's own files ask for a toolchain and
    /// none can be named: the person's tasks take another one then, and the
    /// person sees which. An agent's build would say that its program is
    /// what the project makes.
    fn agent_toolchain_known(&self, project: &str) -> Result<(), ContractError> {
        let Some(descriptor) = self.project_descriptor(project) else {
            return Ok(());
        };
        let Some(tool) = self.selection_tool_of(descriptor) else {
            return Ok(());
        };
        if self.effective_toolchain(descriptor).is_some() {
            return Ok(());
        }
        if self.requirements_read(project).is_none() {
            return Err(refused(
                "Sorite is still reading which toolchain the project asks for; ask again",
            ));
        }
        match self.unresolved_requirement(descriptor, tool) {
            Some(why) => Err(refused(format!(
                "the toolchain is not known: {why} The person has to choose one for the project first"
            ))),
            None => Ok(()),
        }
    }

    /// The program an agent may build under `configuration`, refused unless
    /// it launches one program of a project and does nothing else.
    fn agent_build_target(
        &mut self,
        session: AgentSessionId,
        configuration: &str,
    ) -> Result<Target, ContractError> {
        self.agent_configuration_current(session, configuration)
            .map_err(|r| agent_refusal_error(&r))?;
        let components = self
            .plan_components(configuration, crate::run_sessions::RunMode::Debug)
            .map_err(refused)?;
        let [one] = components.as_slice() else {
            return Err(refused(
                "agents build one program at a time, not several configurations together",
            ));
        };
        let config = &one.config;
        if config.kind != RunKind::Launch || config.module.is_some() || !one.debugger {
            return Err(refused(format!(
                "`{}` does not launch a program that is built",
                config.name
            )));
        }
        if !config.before.is_empty() {
            return Err(refused(format!(
                "`{}` runs steps before it, which stay out of agent sessions",
                config.name
            )));
        }
        let program = config.program.as_deref().ok_or_else(|| {
            refused(format!(
                "`{}` does not name the program it launches",
                config.name
            ))
        })?;
        let project = config
            .project
            .clone()
            .ok_or_else(|| refused(format!("`{}` names no project", config.name)))?;
        let folder = self.configuration_folder(config).map_err(refused)?;
        let owner = self
            .project(&project)
            .and_then(|p| self.owner_root(&p.root))
            .map(|r| r.root().to_path_buf())
            .ok_or_else(|| refused(format!("there is no project `{project}`")))?;
        self.agent_toolchain_known(&project)?;
        let program: PathBuf = folder
            .join(Path::new(program).components().collect::<PathBuf>())
            .components()
            .collect();
        if !program.starts_with(&owner)
            || program
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(refused("the program is outside its project's folder"));
        }
        Ok(Target {
            configuration: configuration.to_owned(),
            name: config.name.clone(),
            project,
            root: owner,
            program,
        })
    }

    /// Refuse a run while the files of an applied proposal are still being
    /// put in place: it would run the code from before.
    pub(crate) fn agent_files_in_place(&self) -> Result<(), ContractError> {
        if self.proposal_in_progress() {
            return Err(refused(
                "the files of an applied proposal are still being put in place; ask again in a moment",
            ));
        }
        Ok(())
    }

    /// Refuse a build that would disturb the person's work, or whose result
    /// would not match what they see. `folders`: where the packages it
    /// compiles lie, once they are known.
    fn agent_build_room(
        &self,
        target: &Target,
        folders: &std::collections::BTreeSet<PathBuf>,
    ) -> Result<(), ContractError> {
        // A package can be reached through a link, and the document too.
        let real = |p: &Path| crate::workspace::canonicalize(p).unwrap_or_else(|_| p.into());
        let mut within: Vec<PathBuf> = folders.iter().cloned().collect();
        within.push(target.root.clone());
        within.extend(within.clone().iter().map(|f| real(f)));
        let unsaved: Vec<String> = self
            .documents()
            .filter(|d| {
                d.is_dirty() && {
                    let place = real(&d.path);
                    within
                        .iter()
                        .any(|f| d.path.starts_with(f) || place.starts_with(f))
                }
            })
            .map(|d| {
                self.relative_in_root(&d.path)
                    .unwrap_or_else(|| d.path.display().to_string())
            })
            .collect();
        if !unsaved.is_empty() {
            let more = unsaved.len().saturating_sub(8);
            let mut names = unsaved.into_iter().take(8).collect::<Vec<_>>().join(", ");
            if more > 0 {
                names.push_str(&format!(" and {more} more"));
            }
            return Err(refused(format!(
                "the person has unsaved changes in {names}; the build would not have them"
            )));
        }
        self.agent_files_in_place()?;
        if let Some((_, holder, label)) = self.tasks_building_in(&target.root).into_iter().next() {
            let who = match holder {
                Holder::Person => "the person",
                Holder::AgentSession(_) => "an agent",
            };
            return Err(refused(format!(
                "{who} is running `{label}` in this folder; wait until it ended"
            )));
        }
        if self.agent_live_builds().next().is_some() {
            return Err(refused("an agent's build is running; wait until it ended"));
        }
        if self.debugging_in(&target.root) {
            return Err(refused(
                "a program of this folder is being debugged; end that first, because the build would replace it",
            ));
        }
        Ok(())
    }

    /// Agent builds that have not ended: session, run and folder.
    fn agent_live_builds(&self) -> impl Iterator<Item = (AgentSessionId, RunId, PathBuf)> + '_ {
        self.agent_sessions
            .iter()
            .flat_map(|a| a.all_builds())
            .flat_map(|(id, b)| b.builds.iter().map(move |x| (id, x)))
            .filter(|(_, x)| self.task_active(x.run))
            .map(|(id, x)| (id, x.run, x.root.clone()))
    }

    /// The person starts something in `root`: refused, with a notice, while
    /// an agent builds there. Their view of it has the button to stop it.
    pub(crate) fn agent_build_in_the_way(
        &mut self,
        root: &Path,
        holder: Holder,
    ) -> Result<(), String> {
        let Some((_, run, _)) = self.agent_live_builds().find(|(_, _, r)| r == root) else {
            return Ok(());
        };
        if holder != Holder::Person {
            return Err("an agent's build of this folder is running; wait until it ended".into());
        }
        let mut spec = crate::notifications::NotificationSpec::new(
            crate::notifications::NotificationLevel::Warning,
            crate::notifications::NotificationSource::Subsystem("tasks"),
            "An agent is building this project",
            "Stop its build in the Agents window, or wait until it ended.",
        );
        spec.target = Some(crate::notifications::NotificationTarget::View(
            "agents".into(),
        ));
        self.notify(spec);
        log::info!("a start was refused while agent build {} runs", run.0);
        Err("an agent is building this project: stop its build in the Agents window, or wait until it ended".into())
    }

    fn agent_build_task(
        target: &Target,
        provider: ide_languages::provider::ProviderId,
    ) -> TaskConfig {
        TaskConfig {
            id: TaskId(format!("agent-build:{}", target.project)),
            label: format!("Build {} for an agent", target.name),
            action: TaskAction::Build,
            project: Some(target.project.clone()),
            target: None,
            command: TaskCommand::Provider {
                provider,
                project: target.project.clone(),
                task: "agent-build".into(),
            },
            extra_args: Vec::new(),
            cwd: None,
            env: Vec::new(),
            configuration: None,
            terminal: false,
            problems: None,
        }
    }

    /// Find out what the build would run, to ask the person.
    fn agent_build_ask(
        &mut self,
        session: AgentSessionId,
        target: &Target,
        subject: BuildSubject,
    ) -> Result<AgentBuildStart, ContractError> {
        let provider = self
            .tasks_provider_id_of(&target.project)
            .ok_or_else(|| refused("this project has no build tool Sorite knows"))?;
        let key = self
            .session_builds(session)
            .map(|b| b.key.clone())
            .ok_or_else(|| agent_refusal_error(&AgentRefusal::NoSession))?;
        let output = self.agent_build_output(session, &target.project)?;
        let reading = self
            .read_agent_plan(
                Self::agent_build_task(target, provider),
                AgentKind::Build {
                    program: target.program.clone(),
                    output: Arc::downgrade(&output),
                },
                key,
            )
            .map_err(refused)?;
        let approval = BuildApproval {
            id: 0,
            subject: subject.clone(),
            name: target.name.clone(),
            state: BuildApprovalState::Reading,
            plan: None,
            changed: Vec::new(),
            reason: None,
            builds: DEFAULT_BUILDS,
            used: 0,
            minutes: DEFAULT_BUILD_MINUTES,
        };
        self.with_builds(session, |b| {
            b.supersede(&subject);
            let id = b.add(approval)?;
            b.plans.insert(id, reading);
            Some(AgentBuildStart::Reading { approval: id })
        })
        .flatten()
        .ok_or_else(|| {
            refused(format!(
                "{MAX_BUILD_APPROVALS} builds are waiting for the person's approval"
            ))
        })
    }

    /// The folder of this session's own that `project` is built in. Past
    /// the limit, over every session, the oldest folder goes first.
    fn agent_build_output(
        &mut self,
        session: AgentSessionId,
        project: &str,
    ) -> Result<Arc<AgentOutput>, ContractError> {
        let kept = self
            .session_builds(session)
            .and_then(|b| b.outputs.iter().find(|(p, _)| p == project))
            .map(|(_, o)| Arc::clone(o));
        if let Some(output) = kept {
            if self.agent_output_runs(&output) {
                return Err(refused(
                    "the program of the last build is being debugged; end that debug session first",
                ));
            }
            return Ok(output);
        }
        // One that is built in or whose program runs stays.
        let mut held: Vec<(Instant, AgentSessionId, bool)> = self
            .agent_sessions
            .iter()
            .flat_map(|a| a.all_builds())
            .flat_map(|(id, b)| b.outputs.iter().map(move |(_, o)| (id, o)))
            // A build holds its folder too.
            .map(|(id, o)| {
                let busy = Arc::strong_count(o) > 1 || self.agent_output_runs(o);
                (o.made_at(), id, busy)
            })
            .collect();
        held.sort();
        let extra = (held.len() + 1).saturating_sub(MAX_FOLDERS);
        held.retain(|(.., busy)| !busy);
        if held.len() < extra {
            return Err(refused(format!(
                "agents have programs of {MAX_FOLDERS} other builds in use; end one of those builds or debug sessions first"
            )));
        }
        let output = AgentOutput::new(&self.config_paths().cache_base())
            .map(Arc::new)
            .map_err(refused)?;
        self.with_agent_sessions(|a, _| {
            for (made_at, id, _) in held.into_iter().take(extra) {
                if let Some(b) = a.builds_mut(id) {
                    b.outputs.retain(|(_, o)| o.made_at() != made_at);
                }
            }
        });
        self.with_builds(session, |b| {
            b.outputs.push((project.to_owned(), Arc::clone(&output)));
        })
        .ok_or_else(|| agent_refusal_error(&AgentRefusal::NoSession))?;
        Ok(output)
    }

    /// Whether a debug session runs a program in `output`.
    fn agent_output_runs(&self, output: &AgentOutput) -> bool {
        self.agent_sessions
            .iter()
            .flat_map(|a| a.all_builds())
            .flat_map(|(_, b)| &b.debugged)
            .any(|(debug, program)| {
                program.starts_with(output.path()) && self.debug_session_live(*debug)
            })
    }

    /// Debug session `debug` was started for `configuration`.
    pub(crate) fn agent_debugs(
        &mut self,
        session: AgentSessionId,
        configuration: &str,
        debug: u64,
    ) {
        let Some(program) = self.agent_built_program(session, configuration) else {
            return;
        };
        self.with_builds(session, |b| b.debugged.push((debug, program)));
    }

    /// The program this session's last build for `configuration` was to
    /// make: that one is debugged, not the person's.
    pub(crate) fn agent_built_program(
        &self,
        session: AgentSessionId,
        configuration: &str,
    ) -> Option<PathBuf> {
        let builds = self.session_builds(session)?;
        let last = builds.builds.iter().rfind(|b| {
            b.configuration == configuration
                && b.checked.as_ref().is_some_and(|c| c.stamp.is_some())
        })?;
        Some(last.program.clone())
    }

    fn agent_build_start(
        &mut self,
        session: AgentSessionId,
        target: &Target,
        approval: &BuildApproval,
    ) -> Result<AgentBuildStart, ContractError> {
        let provider = self
            .tasks_provider_id_of(&target.project)
            .ok_or_else(|| refused("this project has no build tool Sorite knows"))?;
        let (key, plan) = self
            .session_builds(session)
            .and_then(|b| Some((b.key.clone(), b.plans.get(&approval.id)?.clone())))
            .ok_or_else(|| refused("the approval is no longer kept; ask again"))?;
        let made = plan
            .now()
            .and_then(Result::ok)
            .and_then(|p| p.made.clone())
            .ok_or_else(|| refused("the approval is no longer kept; ask again"))?;
        let output = self.agent_build_output(session, &target.project)?;
        self.with_agent_sessions(|a, _| a.acquire(session, Acquire::Launch))
            .unwrap_or(Err(AgentRefusal::NoSession))
            .map_err(|r| agent_refusal_error(&r))?;
        let limit = Duration::from_secs(u64::from(approval.minutes) * 60);
        #[cfg(any(test, feature = "testing"))]
        let limit = self
            .session_builds(session)
            .and_then(|b| b.limit_for_test)
            .unwrap_or(limit);
        let run = self
            .run_agent_build(
                Self::agent_build_task(target, provider),
                Holder::AgentSession(session.0),
                AgentForm {
                    kind: AgentKind::Build {
                        program: target.program.clone(),
                        output: Arc::downgrade(&output),
                    },
                    approved: plan,
                    key,
                    limit: Some(limit),
                },
            )
            .map_err(refused)?;
        let owned = self
            .with_agent_sessions(|a, _| a.own(session, OwnedResource::Build(run.0)))
            .unwrap_or(Err(AgentRefusal::NoSession));
        if let Err(refusal) = owned {
            // Not in the ledger means nothing would end it: stop it now.
            self.cancel_task(run);
            return Err(agent_refusal_error(&refusal));
        }
        let applied = self.proposals.applied();
        let build = SessionBuild {
            run,
            approval: approval.id,
            configuration: target.configuration.clone(),
            project: target.project.clone(),
            root: target.root.clone(),
            program: made.program,
            target: made.target,
            kind: made.kind,
            noticed: false,
            applied,
            checked: None,
            checking: None,
            evidence: None,
            settled: false,
        };
        let id = approval.id;
        self.with_builds(session, |b| {
            if b.builds.len() >= MAX_KEPT_BUILDS {
                b.builds.remove(0);
            }
            b.builds.push(build);
            if let Some(a) = b.approval(id) {
                a.used += 1;
            }
        });
        Ok(AgentBuildStart::Started { build: run.0 })
    }

    // ---- the person's decision -------------------------------------------

    /// The state of approval `id`, for the agent.
    pub fn agent_build_approval_state(
        &mut self,
        cx: &CallContext,
        id: u64,
    ) -> Result<BuildApproval, ContractError> {
        let session = bound_session(cx)?;
        self.agent_call(
            cx,
            Request::new(AccessClass::Query(ide_contracts::Sensitivity::Structure)),
            "build.approvalState",
        )?;
        self.agent_build_approval_now(session, id)
    }

    pub(crate) fn agent_build_approval_now(
        &self,
        session: AgentSessionId,
        id: u64,
    ) -> Result<BuildApproval, ContractError> {
        self.session_builds(session)
            .and_then(|b| b.approvals.iter().find(|a| a.id == id).cloned())
            .ok_or_else(|| refused(format!("no build approval {id} in this session")))
    }

    /// Whether approval `id` left `Reading` (or is gone).
    pub(crate) fn agent_build_read(&self, session: AgentSessionId, id: u64) -> bool {
        self.agent_build_approval_now(session, id)
            .map_or(true, |a| a.state != BuildApprovalState::Reading)
    }

    /// Whether the person decided on approval `id` (or it is gone).
    pub(crate) fn agent_build_decided(&self, session: AgentSessionId, id: u64) -> bool {
        self.agent_build_approval_now(session, id)
            .map_or(true, |a| {
                !matches!(
                    a.state,
                    BuildApprovalState::Reading | BuildApprovalState::Waiting
                )
            })
    }

    /// The person approves `id`: up to `builds` builds, each of at most
    /// `minutes`, of exactly what the approval shows. For the tests of a
    /// project: the build definition as it is now.
    pub fn approve_agent_build(
        &mut self,
        session: AgentSessionId,
        id: u64,
        builds: u32,
        minutes: u32,
    ) -> bool {
        self.with_builds(session, |b| {
            let Some(a) = b
                .approval(id)
                .filter(|a| a.state == BuildApprovalState::Waiting)
            else {
                return false;
            };
            a.state = BuildApprovalState::Approved;
            a.builds = builds.clamp(1, MAX_BUILDS);
            a.minutes = minutes.clamp(1, MAX_BUILD_MINUTES);
            if let BuildSubject::Tests { project } = a.subject.clone()
                && let Some(plan) = b.plans.get(&id).cloned()
            {
                b.baselines.insert(project, plan);
            }
            true
        })
        .unwrap_or(false)
    }

    /// A shorter time limit than a person can choose, for tests.
    #[cfg(any(test, feature = "testing"))]
    pub fn limit_agent_builds_for_test(&mut self, session: AgentSessionId, limit: Duration) {
        self.with_builds(session, |b| b.limit_for_test = Some(limit));
    }

    /// What is known now of the program of `configuration`, as before it is
    /// debugged.
    #[cfg(any(test, feature = "testing"))]
    pub fn agent_program_now_for_test(
        &mut self,
        session: AgentSessionId,
        configuration: &str,
    ) -> Option<ProgramCheck> {
        self.agent_look_at_program(session, configuration)?;
        for _ in 0..2_000 {
            if let Some(found) = self.agent_program_seen(session, configuration) {
                return Some(found);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// Less room than a build has, for the folders `session` has now.
    #[cfg(any(test, feature = "testing"))]
    pub fn limit_agent_output_for_test(&mut self, session: AgentSessionId, bytes: u64) {
        self.with_builds(session, |b| {
            b.outputs.iter().for_each(|(_, o)| o.limit_for_test(bytes));
        });
    }

    /// The person declines it.
    pub fn decline_agent_build(&mut self, session: AgentSessionId, id: u64) -> bool {
        self.with_builds(session, |b| {
            let Some(a) = b
                .approval(id)
                .filter(|a| a.state == BuildApprovalState::Waiting)
            else {
                return false;
            };
            a.state = BuildApprovalState::Declined;
            true
        })
        .unwrap_or(false)
    }

    /// The person stops an agent's build.
    pub fn stop_agent_build(&mut self, session: AgentSessionId, build: u64) -> bool {
        let live = self
            .agent_live_builds()
            .any(|(id, run, _)| id == session && run.0 == build);
        if live {
            self.cancel_task(RunId(build));
        }
        live
    }

    // ---- results ----------------------------------------------------------

    /// The result of the session's own build `build`. A finished one is
    /// recorded once as observed evidence (subsystem `build`).
    pub fn agent_build_result(
        &mut self,
        cx: &CallContext,
        build: u64,
    ) -> Result<AgentBuildReport, ContractError> {
        let session = bound_session(cx)?;
        let target = OwnedResource::Build(build);
        self.agent_call(
            cx,
            Request::new(AccessClass::Query(ide_contracts::Sensitivity::Runtime))
                .agent_operation(OperationClass::BuildRun)
                .acting_on(&target),
            "build.result",
        )?;
        self.agent_build_report(session, build)
    }

    /// Whether `build` ended and its program was looked at (or it is gone).
    pub fn agent_build_settled(&self, session: AgentSessionId, build: u64) -> bool {
        self.session_builds(session)
            .and_then(|b| b.builds.iter().find(|x| x.run.0 == build))
            .is_none_or(|x| x.settled)
    }

    /// The report of `build`, for an admitted call or the person's view.
    pub fn agent_build_report(
        &mut self,
        session: AgentSessionId,
        build: u64,
    ) -> Result<AgentBuildReport, ContractError> {
        let mut report = self
            .agent_build_view(session, build)
            .ok_or_else(|| refused(format!("build {build} is not this session's")))?;
        if report.state == "running" || report.evidence.is_some() {
            return Ok(report);
        }
        let program = report.program.as_ref().map_or_else(String::new, |p| {
            format!("; the program is {}", p.state.label())
        });
        let includes = if report.includes.is_empty() {
            String::new()
        } else {
            let ids: Vec<String> = report.includes.iter().map(u64::to_string).collect();
            format!("; built with applied proposal {}", ids.join(", "))
        };
        let not_named = not_named_text(&report.not_named);
        let summary = format!(
            "build {build} of {}: {}, {} errors, {} warnings{program}{includes}{not_named}",
            report.configuration, report.state, report.errors, report.warnings
        );
        let value = serde_json::to_value(&report).unwrap_or(serde_json::Value::Null);
        report.evidence = self.record_observation(
            session,
            "build",
            &format!("build {build}"),
            build,
            &summary,
            &value,
        );
        let evidence = report.evidence;
        self.with_builds(session, |b| {
            if let Some(x) = b.builds.iter_mut().find(|x| x.run.0 == build) {
                x.evidence = evidence;
            }
        });
        Ok(report)
    }

    /// The session's builds, newest last, for the person's view.
    pub fn agent_builds(&self, session: AgentSessionId) -> Vec<AgentBuildReport> {
        let runs: Vec<u64> = self
            .session_builds(session)
            .map(|b| b.builds.iter().map(|x| x.run.0).collect())
            .unwrap_or_default();
        runs.into_iter()
            .filter_map(|run| self.agent_build_view(session, run))
            .collect()
    }

    fn agent_build_view(&self, session: AgentSessionId, build: u64) -> Option<AgentBuildReport> {
        let kept = self
            .session_builds(session)?
            .builds
            .iter()
            .find(|x| x.run.0 == build)?;
        let view = self.task_run(kept.run)?;
        let start = self.agent_start(kept.run);
        let count = |s: TaskSeverity| {
            view.problems
                .iter()
                .filter(|p| p.diagnostic.severity == s)
                .count()
        };
        let mut report = AgentBuildReport {
            build,
            configuration: kept.configuration.clone(),
            state: String::new(),
            reason: None,
            approval: None,
            program: kept.checked.clone(),
            errors: count(TaskSeverity::Error),
            warnings: count(TaskSeverity::Warning),
            problems: Vec::new(),
            output: None,
            includes: Vec::new(),
            not_named: Vec::new(),
            plan: start.as_ref().map(|s| s.plan.clone()),
            seconds: view.duration.map_or(0, |d| d.as_secs()),
            evidence: kept.evidence,
        };
        if !kept.settled {
            report.state = "running".into();
            return Some(report);
        }
        let artifact = view
            .artifacts
            .iter()
            .find(|a| a.target == kept.target && a.kind == kept.kind && !a.test);
        let (state, reason) = match &view.state {
            RunState::Exited { success: true, .. } => match artifact {
                Some(a) if a.executable == kept.program => ("built", None),
                Some(a) => (
                    "other-program",
                    Some(format!(
                        "it was built, but not to the place the configuration launches: {}",
                        self.shown_path(&a.executable)
                    )),
                ),
                None => (
                    "other-program",
                    Some(format!(
                        "it was built, but the build tool reported no program `{}`",
                        kept.target
                    )),
                ),
            },
            RunState::Failed(why) if start.as_ref().is_some_and(|s| {
                s.refused.is_some() || !s.raced.is_empty()
            }) =>
            {
                ("changed", Some(why.clone()))
            }
            RunState::Failed(why) => ("failed", Some(why.clone())),
            RunState::Exited { status, .. } => match self.agent_build_blocked(kept.run, &kept.project) {
                Some(BuildBlocked::DependenciesMissing) => (
                    "blocked",
                    Some("dependencies are missing on this computer; the person has to restore them first".to_owned()),
                ),
                Some(BuildBlocked::LockFileOutdated) => (
                    "blocked",
                    Some("the lock file does not fit the manifests; the person has to update it first".to_owned()),
                ),
                None => ("failed", Some(status.clone())),
            },
            _ => ("stopped", Some("it was stopped before it ended".to_owned())),
        };
        report.state = state.to_owned();
        report.reason = reason;
        if state == "changed" {
            let subject = BuildSubject::Build {
                configuration: kept.configuration.clone(),
            };
            report.approval = self.session_builds(session).and_then(|b| {
                b.approvals
                    .iter()
                    .rev()
                    .find(|a| a.subject == subject && a.state == BuildApprovalState::Waiting)
                    .map(|a| a.id)
            });
        }
        if state == "built"
            && let Some(check) = &report.program
            && check.state == ProgramState::Current
        {
            report.includes = self.agent_included(session, check);
            report.not_named = self.agent_not_named(session, check);
        }
        report.problems = self.agent_build_problems(&view.problems);
        if state != "built" && view.problems.is_empty() {
            report.output = self
                .task_output(kept.run, OutputStream::Stderr)
                .map(|text| self.agent_output_tail(&text))
                .filter(|t| !t.is_empty());
        }
        Some(report)
    }

    /// The session's applied proposals that were in place when the program
    /// `check` looked at was built, and of which the build tool did not name every file.
    pub(crate) fn agent_not_named(
        &self,
        session: AgentSessionId,
        check: &ProgramCheck,
    ) -> Vec<ChangeNotNamed> {
        if check.state != ProgramState::Current {
            return Vec::new();
        }
        let own: BTreeSet<u64> = self
            .agent_proposals(session)
            .into_iter()
            .map(|(_, proposal)| proposal)
            .collect();
        check
            .not_named
            .iter()
            .filter(|(proposal, _)| own.contains(proposal))
            .map(|(proposal, files)| ChangeNotNamed {
                proposal: *proposal,
                files: files
                    .iter()
                    .take(MAX_NOT_NAMED)
                    .map(|file| self.shown_path(file))
                    .collect(),
            })
            .collect()
    }

    /// The session's applied proposals that were in place when the program
    /// `check` looked at was built, and whose files the build read. Nothing
    /// for one that is not current.
    pub(crate) fn agent_included(&self, session: AgentSessionId, check: &ProgramCheck) -> Vec<u64> {
        if check.state != ProgramState::Current {
            return Vec::new();
        }
        self.agent_proposals(session)
            .into_iter()
            .map(|(_, proposal)| proposal)
            .filter(|p| check.applied.contains(p))
            .collect()
    }

    /// `path` for an agent: relative to its folder, or only its name.
    fn shown_path(&self, path: &Path) -> String {
        self.relative_in_root(path).unwrap_or_else(|| {
            path.file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
        })
    }

    fn agent_build_problems(&self, problems: &[crate::tasks::TaskProblem]) -> Vec<BuildProblem> {
        problems
            .iter()
            .filter_map(|p| {
                let file = p
                    .location
                    .as_deref()
                    .and_then(|path| self.relative_in_root(path));
                // A message can quote the file it is about.
                if file
                    .as_deref()
                    .is_some_and(|f| self.ai_exclusion(f).is_some())
                    || p.location
                        .as_deref()
                        .is_some_and(|path| self.not_personal(path).is_err())
                {
                    return None;
                }
                let d = &p.diagnostic;
                Some(BuildProblem {
                    severity: format!("{:?}", d.severity).to_lowercase(),
                    code: d.code.clone().map(|c| clip(&c, 64)),
                    line: (file.is_some() && d.line > 0).then_some(d.line),
                    file,
                    message: clip(
                        &self.without_paths(&redact(&d.message, Profile::ModelContext).0),
                        MAX_MESSAGE,
                    ),
                })
            })
            .take(MAX_BUILD_PROBLEMS)
            .collect()
    }

    fn agent_output_tail(&self, text: &str) -> String {
        // As a whole: a private key is several lines.
        let (text, _) = redact(text, Profile::ModelContext);
        let text = self.without_paths(&text);
        let mut start = text.len().saturating_sub(ERROR_TAIL);
        while !text.is_char_boundary(start) {
            start += 1;
        }
        text[start..].trim().to_owned()
    }

    /// `text` without the open folders' and the person's own folder.
    fn without_paths(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for root in self.roots() {
            let root = root.root().display().to_string();
            text = text
                .replace(&format!("{root}{}", std::path::MAIN_SEPARATOR), "")
                .replace(&root, ".");
        }
        let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        match home {
            Ok(home) if home.len() > 1 => text.replace(&home, "~"),
            _ => text,
        }
    }

    // ---- test runs ---------------------------------------------------------

    /// Read what the tests of `session`'s charter are built from, as it is
    /// now that the person approved them.
    pub(crate) fn agent_tests_baselines(&mut self, session: AgentSessionId) {
        let entries: Vec<String> = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.charter_of(session))
            .filter(|c| c.classes().contains(&OperationClass::TestsRun))
            .map(|c| c.tests().to_vec())
            .unwrap_or_default();
        let projects: BTreeSet<String> = entries
            .iter()
            .filter_map(|entry| {
                if self.project(entry).is_some() {
                    return Some(entry.clone());
                }
                self.test_explorer
                    .project_ids()
                    .find(|p| self.test_explorer.node(p, entry).is_some())
                    .cloned()
            })
            .collect();
        let Some(key) = self.session_builds(session).map(|b| b.key.clone()) else {
            return;
        };
        for project in projects {
            let reading = self
                .tests_task(&project, "Tests".into())
                .and_then(|task| self.read_agent_plan(task, AgentKind::Tests, key.clone()))
                .unwrap_or_else(Reading::failed);
            self.with_builds(session, |b| b.baselines.insert(project, reading));
        }
    }

    /// What holds a test run of `session` to the approved build definition.
    pub(crate) fn agent_tests_form(
        &self,
        session: AgentSessionId,
        project: &str,
    ) -> Result<AgentForm, String> {
        let builds = self
            .session_builds(session)
            .ok_or("no such agent session")?;
        let approved = builds
            .baselines
            .get(project)
            .cloned()
            .ok_or("the charter names no tests of this project")?;
        Ok(AgentForm {
            kind: AgentKind::Tests,
            approved,
            key: builds.key.clone(),
            limit: None,
        })
    }

    // ---- before a program is debugged -------------------------------------

    /// Look at the program `configuration` launches, on another thread:
    /// `None` when there is nothing to look at.
    pub(crate) fn agent_look_at_program(
        &mut self,
        session: AgentSessionId,
        configuration: &str,
    ) -> Option<()> {
        // The launch says why another one is refused.
        if !self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.charter_of(session))
            .is_some_and(|c| c.configurations().iter().any(|c| c.id == configuration))
        {
            return None;
        }
        let components = self
            .plan_components(configuration, crate::run_sessions::RunMode::Debug)
            .ok()?;
        let config = components.iter().find(|c| c.debugger).map(|c| &c.config)?;
        let program = config.program.as_deref()?;
        let folder = self.configuration_folder(config).ok()?;
        let program: PathBuf = folder
            .join(Path::new(program).components().collect::<PathBuf>())
            .components()
            .collect();
        let program = self
            .agent_built_program(session, &config.id)
            .unwrap_or(program);
        let project = config.project.clone()?;
        let looking = self.look_at_program(&project, &program);
        self.with_builds(session, |b| {
            b.looks.insert(configuration.to_owned(), (program, looking));
        })
    }

    /// What the look at `configuration`'s program found, once it did.
    pub(crate) fn agent_program_seen(
        &self,
        session: AgentSessionId,
        configuration: &str,
    ) -> Option<ProgramCheck> {
        let looking = &self.session_builds(session)?.looks.get(configuration)?.1;
        looking.now().map(ProgramCheck::for_an_agent)
    }

    /// Refuse to start a program an agent built and something else wrote
    /// since. `Ok` says what is known about the program.
    pub(crate) fn agent_program_ready(
        &mut self,
        session: AgentSessionId,
        configuration: &str,
    ) -> Result<Option<ProgramCheck>, String> {
        let Some((program, looking)) = self
            .with_builds(session, |b| b.looks.remove(configuration))
            .flatten()
        else {
            return Ok(None);
        };
        let Some(check) = looking.now().map(ProgramCheck::for_an_agent) else {
            return Err("the program was still being looked at; ask again".into());
        };
        if check.replaced {
            return Err(
                "the program is not the one the agent built: something else wrote it since; build it again".into(),
            );
        }
        if crate::build_fingerprint::Stamp::of(&program) != check.stamp {
            return Err("the program changed while it was looked at; ask again".into());
        }
        Ok(Some(check))
    }

    // ---- ending --------------------------------------------------------------

    /// Cleanup's and take-over's line for an agent's build: a running one is
    /// stopped, never handed over.
    pub(crate) fn agent_end_build(&mut self, build: u64) -> String {
        if self.task_active(RunId(build)) {
            self.cancel_task(RunId(build));
            format!("build {build}: stopped; what it had made is removed")
        } else {
            format!("build {build}: finished; its output stays in Tasks")
        }
    }

    /// A paused session changes nothing: its build ends, whoever paused it.
    pub(crate) fn agent_stop_paused_builds(&mut self) {
        let paused: Vec<RunId> = self
            .agent_live_builds()
            .filter(|(id, ..)| {
                matches!(
                    self.agent_session(*id).map(|s| s.state),
                    Some(AgentSessionState::Paused { .. })
                )
            })
            .map(|(_, run, _)| run)
            .collect();
        for run in paused {
            self.cancel_task(run);
        }
    }

    /// From the agent sessions' tick: take what other threads found, ask
    /// again where something changed, and settle builds that ended.
    pub(crate) fn agent_builds_tick(&mut self) {
        self.agent_stop_paused_builds();
        let Some(agents) = self.agent_sessions.as_ref() else {
            return;
        };
        if !agents.any_live() {
            self.forget_build_records();
        }
        let sessions: Vec<AgentSessionId> = agents.all_builds().map(|(id, _)| id).collect();
        for id in sessions {
            self.agent_build_plans_read(id);
            self.agent_builds_ended(id);
            self.agent_tests_changed(id);
        }
    }

    /// Plans that were read: show them to the person.
    fn agent_build_plans_read(&mut self, session: AgentSessionId) {
        let Some(builds) = self.session_builds(session) else {
            return;
        };
        let found: Vec<(u64, Result<ShownPlan, String>)> = builds
            .approvals
            .iter()
            .filter(|a| a.state == BuildApprovalState::Reading)
            .filter_map(|a| {
                let plan = builds.plans.get(&a.id)?.now()?;
                Some((a.id, plan.map(|p| shown(&p))))
            })
            .collect();
        if found.is_empty() {
            return;
        }
        self.with_builds(session, |b| {
            for (id, plan) in found {
                let Some(a) = b.approval(id) else { continue };
                match plan {
                    Ok(plan) => {
                        a.state = BuildApprovalState::Waiting;
                        a.plan = Some(plan);
                    }
                    Err(why) => {
                        a.state = BuildApprovalState::Refused;
                        a.reason = Some(why);
                    }
                }
            }
        });
    }

    /// Ask again about `subject`, whose plan is now `plan`.
    fn agent_ask_again(
        &mut self,
        session: AgentSessionId,
        subject: BuildSubject,
        name: String,
        changed: Vec<String>,
        plan: Arc<AgentPlan>,
    ) {
        self.with_builds(session, |b| {
            let before = b
                .approvals
                .iter()
                .rev()
                .find(|a| a.subject == subject)
                .map_or((DEFAULT_BUILDS, DEFAULT_BUILD_MINUTES), |a| {
                    (a.builds, a.minutes)
                });
            b.supersede(&subject);
            let id = b.add(BuildApproval {
                id: 0,
                subject,
                name,
                state: BuildApprovalState::Waiting,
                plan: Some(shown(&plan)),
                changed,
                reason: None,
                builds: before.0,
                used: 0,
                minutes: before.1,
            });
            if let Some(id) = id {
                b.plans.insert(id, Reading::done(plan));
            }
        });
    }

    fn agent_builds_ended(&mut self, session: AgentSessionId) {
        let open: Vec<SessionBuild> = self
            .session_builds(session)
            .map(|b| b.builds.iter().filter(|x| !x.settled).cloned().collect())
            .unwrap_or_default();
        for build in open {
            if self.task_active(build.run) {
                self.agent_build_overtaken(session, &build);
                continue;
            }
            // Asked again before the build counts as settled, so that its
            // result can name the new approval.
            if build.checking.is_none()
                && let Some((changed, plan)) = self.agent_start(build.run).and_then(|s| s.refused)
            {
                let name = self
                    .agent_build_approval_now(session, build.approval)
                    .map_or_else(|_| build.configuration.clone(), |a| a.name);
                self.agent_ask_again(
                    session,
                    BuildSubject::Build {
                        configuration: build.configuration.clone(),
                    },
                    name,
                    changed,
                    plan,
                );
            }
            match &build.checking {
                None => {
                    let looking = self.look_at_program(&build.project, &build.program);
                    self.with_builds(session, |b| {
                        if let Some(x) = b.builds.iter_mut().find(|x| x.run == build.run) {
                            x.checking = Some(looking);
                        }
                    });
                }
                Some(looking) => {
                    let Some(check) = looking.now() else { continue };
                    self.with_builds(session, |b| {
                        if let Some(x) = b.builds.iter_mut().find(|x| x.run == build.run) {
                            x.checked = Some(check);
                            x.settled = true;
                        }
                    });
                }
            }
        }
    }

    /// Tell the person, once, that a proposal they applied is not in the
    /// build that runs.
    fn agent_build_overtaken(&mut self, session: AgentSessionId, build: &SessionBuild) {
        if build.noticed
            || self
                .proposals
                .applied()
                .iter()
                .all(|p| build.applied.contains(p))
        {
            return;
        }
        let mut spec = crate::notifications::NotificationSpec::new(
            crate::notifications::NotificationLevel::Info,
            crate::notifications::NotificationSource::Subsystem("tasks"),
            "The agent's build is out of date",
            "You applied a change while an agent was building. The program it makes may not have that change.",
        );
        spec.target = Some(crate::notifications::NotificationTarget::View(
            "agents".into(),
        ));
        self.notify(spec);
        let run = build.run;
        self.with_builds(session, |b| {
            if let Some(x) = b.builds.iter_mut().find(|x| x.run == run) {
                x.noticed = true;
            }
        });
    }

    /// Test runs refused because the build definition changed: ask the
    /// person about it as it is now.
    fn agent_tests_changed(&mut self, session: AgentSessionId) {
        let runs: Vec<(String, RunId)> = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.observe_state(session))
            .map(|o| {
                o.test_runs
                    .iter()
                    .filter_map(|t| {
                        let task = self.test_explorer.run(t.run)?.task?;
                        Some((t.project.clone(), task))
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (project, run) in runs {
            if self
                .session_builds(session)
                .is_none_or(|b| b.asked.contains(&run))
            {
                continue;
            }
            let Some((changed, plan)) = self.agent_start(run).and_then(|s| s.refused) else {
                continue;
            };
            self.with_builds(session, |b| b.asked.insert(run));
            self.agent_ask_again(
                session,
                BuildSubject::Tests {
                    project: project.clone(),
                },
                crate::roots::local_project_id(&project).to_owned(),
                changed,
                plan,
            );
        }
    }

    /// Whether test run task `run` was refused and the person not yet asked.
    pub(crate) fn agent_tests_to_ask(&self, session: AgentSessionId, run: RunId) -> bool {
        self.agent_start(run).is_some_and(|s| s.refused.is_some())
            && self
                .session_builds(session)
                .is_some_and(|b| !b.asked.contains(&run))
    }

    /// The approval waiting for the tests of `project`, if the last run was
    /// refused because their build definition changed.
    pub(crate) fn agent_tests_approval(
        &self,
        session: AgentSessionId,
        project: &str,
    ) -> Option<u64> {
        let subject = BuildSubject::Tests {
            project: project.to_owned(),
        };
        self.session_builds(session)?
            .approvals
            .iter()
            .rev()
            .find(|a| a.subject == subject && a.state == BuildApprovalState::Waiting)
            .map(|a| a.id)
    }
}
