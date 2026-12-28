//! Agent profiles, output inspection and compiler listings (AG-014). Glue
//! at the composition root: it joins the agent sessions subsystem with the
//! profiling and artifact subsystems through their existing entry points.
//!
//! - `profile.capture`: a bounded profile of an approved profile
//!   configuration the agent launches (never an attach: a profile
//!   configuration always starts its program). The capture stops at the
//!   requested duration, at most [`MAX_AGENT_PROFILE_SECONDS`], and is
//!   cancelled past [`MAX_AGENT_CAPTURE_BYTES`].
//! - `artifacts.inspect`: read-only inspection of an approved
//!   configuration's program, and compiler listings of its project's
//!   sources through the installed listing providers (ADR 0075).
//!
//! Profiled programs and listing compilers run as the session's process
//! trees, contained under its supervisor (ADR 0102). What the agent reads
//! back is a bounded summary, recorded once as observed evidence.

use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use ide_contracts::CallContext;
use ide_contracts::wire::{AgentSessionId, ContractError, EvidenceId, OperationClass};
use serde::Serialize;

use crate::Ide;
use crate::access::{AccessClass, Privilege, Request, agent_refusal_error};
use crate::agent_sessions::{Acquire, AgentRefusal, OwnedResource};
use crate::artifacts::{ArtifactId, ArtifactView};
use crate::debug::Holder;
use crate::profiling::{ProfileId, ProfileState};
use crate::runconfig::RunKind;
use crate::trust::Permission;

/// Longest agent capture.
pub const MAX_AGENT_PROFILE_SECONDS: u32 = 60;
/// Largest capture an agent session keeps; a larger one is cancelled.
pub const MAX_AGENT_CAPTURE_BYTES: u64 = 32 * 1024 * 1024;
/// Agent captures running at once, over all sessions.
pub const MAX_LIVE_AGENT_CAPTURES: usize = 1;
/// Hot functions one profile summary lists.
pub const MAX_AGENT_HOTSPOTS: usize = 20;
/// Artifacts and listings one session keeps track of.
pub const MAX_AGENT_ARTIFACTS: usize = 16;
/// Summary lines, symbols and documents one artifact summary lists.
pub const MAX_AGENT_ARTIFACT_ITEMS: usize = 20;
/// How often a running capture's size is checked.
const SIZE_CHECK: Duration = Duration::from_secs(1);

/// Why an agent capture ended before the program did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CaptureLimit {
    /// The requested duration passed: stopped, the capture kept.
    Duration,
    /// The capture grew past [`MAX_AGENT_CAPTURE_BYTES`]: cancelled.
    Size,
}

/// An agent session's capture, as its session keeps it.
#[derive(Debug, Clone)]
pub(crate) struct AgentCapture {
    pub(crate) profile: ProfileId,
    pub(crate) configuration: String,
    pub(crate) deadline: Instant,
    pub(crate) checked: Option<Instant>,
    pub(crate) limit: Option<CaptureLimit>,
    pub(crate) evidence: Option<EvidenceId>,
}

/// An artifact or listing an agent session opened.
#[derive(Debug, Clone)]
pub(crate) struct AgentArtifact {
    pub(crate) artifact: ArtifactId,
    /// A listing the session's compiler run makes (owned, stopped at
    /// cleanup); an inspection is read-only and shared.
    pub(crate) listing: bool,
    pub(crate) evidence: Option<EvidenceId>,
}

/// One hot function of an agent profile summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentHotspot {
    pub name: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub self_weight: u64,
    pub total_weight: u64,
}

/// A profile as the agent is told: totals and the hottest functions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentProfileReport {
    pub capture: u64,
    pub configuration: String,
    /// `running`, `reading`, `ready`, `cancelled` or `failed: <reason>`.
    pub state: String,
    pub profiler: String,
    /// `samples`, `nanoseconds` or `bytes`.
    pub unit: Option<String>,
    pub total: Option<u64>,
    pub stacks: Option<u64>,
    /// Cut by a bound: the profile is incomplete when non-zero.
    pub dropped: Option<u64>,
    pub duration_ns: Option<u64>,
    pub hotspots: Vec<AgentHotspot>,
    pub limit: Option<CaptureLimit>,
    pub evidence: Option<EvidenceId>,
}

/// An artifact or listing as the agent is told: what it is and what is in
/// it, bounded. No document text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentArtifactReport {
    pub artifact: u64,
    pub name: String,
    pub listing: bool,
    /// `queued`, `inspecting`, `ready`, `cancelled` or `failed: <reason>`.
    pub state: String,
    pub kind: Option<String>,
    pub summary: Vec<(String, String)>,
    pub symbols: usize,
    pub symbol_names: Vec<String>,
    pub documents: Vec<(String, String)>,
    pub warnings: usize,
    pub truncated: bool,
    pub evidence: Option<EvidenceId>,
}

fn refused(why: impl Into<String>) -> ContractError {
    agent_refusal_error(&AgentRefusal::Denied(why.into()))
}

fn bound_session(cx: &CallContext) -> Result<AgentSessionId, ContractError> {
    cx.agent_session()
        .map(|b| b.session)
        .ok_or_else(|| refused("this is made only in an agent session"))
}

fn profile_state(state: &ProfileState) -> String {
    match state {
        ProfileState::Running => "running".into(),
        ProfileState::Reading => "reading".into(),
        ProfileState::Ready => "ready".into(),
        ProfileState::Failed(why) => format!("failed: {why}"),
        ProfileState::Cancelled => "cancelled".into(),
        ProfileState::Stored => "stored".into(),
    }
}

fn artifact_state(view: &ArtifactView) -> String {
    match view {
        ArtifactView::Queued => "queued".into(),
        ArtifactView::Inspecting => "inspecting".into(),
        ArtifactView::Ready(_) => "ready".into(),
        ArtifactView::Failed(why) => format!("failed: {why}"),
        ArtifactView::Cancelled => "cancelled".into(),
    }
}

/// Bytes in `folder` (one level and its subfolders), stopping past
/// `limit`. A capture folder holds a few files.
fn folder_bytes(folder: &Path, limit: u64) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![folder.to_path_buf()];
    let mut seen = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > 1024 || total > limit {
                return total;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// `rel` as a path below `root`, refused when absolute or climbing out.
fn below(root: &Path, rel: &str) -> Result<PathBuf, ContractError> {
    let path = Path::new(rel);
    if path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(refused(format!(
            "`{rel}` must be a relative path inside the project"
        )));
    }
    Ok(root.join(path))
}

impl Ide {
    // ---- profile.capture -------------------------------------------------

    /// Profile the chartered profile configuration `configuration` for at
    /// most `seconds` for the agent session `cx` is bound to. Returns the
    /// capture (profile) id.
    pub fn agent_profile_run(
        &mut self,
        cx: &CallContext,
        configuration: &str,
        seconds: u32,
    ) -> Result<u64, ContractError> {
        let session = bound_session(cx)?;
        let config = self
            .run_configuration(configuration)
            .map(|e| e.config.clone());
        let folder = config
            .as_ref()
            .and_then(|c| self.configuration_folder(c).ok());
        let mut request = Request::new(AccessClass::Privileged(Privilege::Process))
            .agent_operation(OperationClass::ProfileCapture)
            .needs(Permission::WorkspaceExecution);
        if let Some(folder) = folder.as_deref() {
            request = request.at(folder);
        }
        self.agent_call(cx, request, "profile.capture")?;
        let Some(config) = config.filter(|_| folder.is_some()) else {
            return Err(refused(format!(
                "there is no runnable configuration `{configuration}`"
            )));
        };
        self.agent_configuration_current(session, configuration)
            .map_err(|r| agent_refusal_error(&r))?;
        if config.kind != RunKind::Profile {
            return Err(refused(format!(
                "`{configuration}` is not a profile configuration; agents profile only programs they launch"
            )));
        }
        if !config.before.is_empty() {
            return Err(refused(format!(
                "`{configuration}` runs steps before it; tasks stay out of agent sessions"
            )));
        }
        if seconds == 0 || seconds > MAX_AGENT_PROFILE_SECONDS {
            return Err(refused(format!(
                "a capture lasts 1 to {MAX_AGENT_PROFILE_SECONDS} seconds"
            )));
        }
        let live = self
            .performance_profiles()
            .iter()
            .filter(|p| {
                p.state == ProfileState::Running && matches!(p.holder, Holder::AgentSession(_))
            })
            .count();
        if live >= MAX_LIVE_AGENT_CAPTURES {
            return Err(refused(
                "an agent capture is already running; wait for it or stop it",
            ));
        }
        self.with_agent_sessions(|a, _| a.acquire(session, Acquire::Launch))
            .unwrap_or(Err(AgentRefusal::NoSession))
            .map_err(|r| agent_refusal_error(&r))?;
        let profile = self
            .profile_run_configuration_held(configuration, Holder::AgentSession(session.0))
            .map_err(refused)?;
        let owned = self
            .with_agent_sessions(|a, _| a.own(session, OwnedResource::Capture(profile.0)))
            .unwrap_or(Err(AgentRefusal::NoSession));
        if let Err(refusal) = owned {
            let _ = self.cancel_profile(profile);
            return Err(agent_refusal_error(&refusal));
        }
        let deadline = Instant::now() + Duration::from_secs(u64::from(seconds));
        self.with_agent_sessions(|a, _| {
            if let Some(o) = a.observe_state_mut(session) {
                o.captures.push(AgentCapture {
                    profile,
                    configuration: configuration.to_owned(),
                    deadline,
                    checked: None,
                    limit: None,
                    evidence: None,
                });
            }
        });
        Ok(profile.0)
    }

    /// The request for an operation on the session's own capture.
    fn agent_capture_call(
        &mut self,
        cx: &CallContext,
        capture: u64,
        class: AccessClass,
        operation: &str,
    ) -> Result<AgentSessionId, ContractError> {
        let session = bound_session(cx)?;
        let target = OwnedResource::Capture(capture);
        let mut request = Request::new(class)
            .agent_operation(OperationClass::ProfileCapture)
            .acting_on(&target);
        if class == AccessClass::Privileged(Privilege::Process) {
            request = request.needs(Permission::WorkspaceExecution);
        }
        self.agent_call(cx, request, operation)?;
        Ok(session)
    }

    /// The summary of the session's own capture `capture`; a ready one is
    /// recorded once as observed evidence (subsystem `profiler`).
    pub fn agent_profile_read(
        &mut self,
        cx: &CallContext,
        capture: u64,
    ) -> Result<AgentProfileReport, ContractError> {
        let session = self.agent_capture_call(
            cx,
            capture,
            AccessClass::Query(ide_contracts::Sensitivity::Runtime),
            "profile.read",
        )?;
        self.agent_profile_now(session, capture)
    }

    /// Whether capture `capture` ended (or is gone).
    pub(crate) fn agent_profile_finished(&self, _: AgentSessionId, capture: u64) -> bool {
        self.performance_profiles()
            .into_iter()
            .find(|p| p.id.0 == capture)
            .is_none_or(|p| p.state.is_finished())
    }

    /// Whether artifact `artifact` is inspected (or gone).
    pub(crate) fn agent_artifact_finished(&self, _: AgentSessionId, artifact: u64) -> bool {
        self.artifact(ArtifactId(artifact))
            .is_none_or(|e| !matches!(e.view, ArtifactView::Queued | ArtifactView::Inspecting))
    }

    /// The capture's summary, for an admitted call.
    pub(crate) fn agent_profile_now(
        &mut self,
        session: AgentSessionId,
        capture: u64,
    ) -> Result<AgentProfileReport, ContractError> {
        let kept = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.observe_state(session))
            .and_then(|o| o.captures.iter().find(|c| c.profile.0 == capture).cloned())
            .ok_or_else(|| refused(format!("capture {capture} is not this session's")))?;
        let entry = self
            .performance_profiles()
            .into_iter()
            .find(|p| p.id == kept.profile)
            .ok_or_else(|| refused(format!("capture {capture} is no longer kept")))?;
        let profile = (entry.state == ProfileState::Ready)
            .then(|| self.performance_profile(kept.profile))
            .flatten();
        let hotspots = profile.as_ref().map_or_else(Vec::new, |p| {
            p.hotspots(MAX_AGENT_HOTSPOTS)
                .into_iter()
                .map(|h| {
                    let f = p.frame(h.frame);
                    AgentHotspot {
                        name: f.name.chars().take(256).collect(),
                        file: f.file.clone(),
                        line: f.line,
                        self_weight: h.self_weight,
                        total_weight: h.total_weight,
                    }
                })
                .collect()
        });
        let summary = entry.summary.as_ref();
        let mut report = AgentProfileReport {
            capture,
            configuration: kept.configuration.clone(),
            state: profile_state(&entry.state),
            profiler: entry.profiler.clone(),
            unit: summary.map(|s| format!("{:?}", s.unit).to_lowercase()),
            total: summary.map(|s| s.total),
            stacks: summary.map(|s| s.stacks),
            dropped: summary.map(|s| s.dropped),
            duration_ns: summary.and_then(|s| s.duration_ns),
            hotspots,
            limit: kept.limit,
            evidence: kept.evidence,
        };
        if entry.state.is_finished() && kept.evidence.is_none() {
            let value = serde_json::to_value(&report).unwrap_or(serde_json::Value::Null);
            let top = report
                .hotspots
                .first()
                .map(|h| format!("; hottest {} ({} self)", h.name, h.self_weight))
                .unwrap_or_default();
            let text = format!(
                "profile {capture} of {}: {}, total {}{top}",
                kept.configuration,
                report.state,
                report
                    .total
                    .map_or_else(|| "unknown".into(), |t| t.to_string()),
            );
            let id = self.record_observation(
                session,
                "profiler",
                &format!("profile {capture}"),
                capture,
                &text,
                &value,
            );
            report.evidence = id;
            self.with_agent_sessions(|a, _| {
                if let Some(c) = a
                    .observe_state_mut(session)
                    .and_then(|o| o.captures.iter_mut().find(|c| c.profile.0 == capture))
                {
                    c.evidence = id;
                }
            });
        }
        Ok(report)
    }

    /// Stop the session's own capture: the program ends and what the
    /// profiler wrote is read.
    pub fn agent_profile_stop(
        &mut self,
        cx: &CallContext,
        capture: u64,
    ) -> Result<(), ContractError> {
        let session = self.agent_capture_call(
            cx,
            capture,
            AccessClass::Privileged(Privilege::Process),
            "profile.stop",
        )?;
        let held = self
            .performance_profiles()
            .iter()
            .any(|p| p.id.0 == capture && p.holder == Holder::AgentSession(session.0));
        if !held {
            return Err(refused(format!("capture {capture} is not this session's")));
        }
        self.stop_profile(ProfileId(capture)).map_err(refused)
    }

    /// Enforce the agent captures' duration and size budgets. Runs only
    /// while an agent session has a running capture.
    pub(crate) fn agent_capture_tick(&mut self, now: Instant) {
        let Some(agents) = self.agent_sessions.as_ref() else {
            return;
        };
        let captures = agents.captures_all();
        for (session, c) in captures {
            if c.limit.is_some() {
                continue;
            }
            let running = self.performance_profiles().iter().any(|p| {
                p.id == c.profile
                    && p.state == ProfileState::Running
                    && p.holder == Holder::AgentSession(session.0)
            });
            if !running {
                continue;
            }
            let limit = if now >= c.deadline {
                let _ = self.stop_profile(c.profile);
                Some(CaptureLimit::Duration)
            } else if c
                .checked
                .is_none_or(|t| now.saturating_duration_since(t) >= SIZE_CHECK)
            {
                let over = self.profile_capture_folder(c.profile).is_some_and(|f| {
                    folder_bytes(&f, MAX_AGENT_CAPTURE_BYTES) > MAX_AGENT_CAPTURE_BYTES
                });
                if over {
                    let _ = self.cancel_profile(c.profile);
                    Some(CaptureLimit::Size)
                } else {
                    None
                }
            } else {
                continue;
            };
            self.with_agent_sessions(|a, _| {
                if let Some(k) = a
                    .observe_state_mut(session)
                    .and_then(|o| o.captures.iter_mut().find(|k| k.profile == c.profile))
                {
                    k.checked = Some(now);
                    k.limit = limit;
                }
            });
        }
    }

    /// When the capture budgets next need a look: the nearest deadline,
    /// and the size check while a capture runs.
    pub(crate) fn agent_capture_deadline(&self) -> Option<Instant> {
        let agents = self.agent_sessions.as_ref()?;
        let running: Vec<Instant> = agents
            .captures_all()
            .into_iter()
            .filter(|(_, c)| c.limit.is_none())
            .filter(|(s, c)| self.profiling_entry_running(c.profile, Holder::AgentSession(s.0)))
            .map(|(_, c)| c.deadline.min(Instant::now() + SIZE_CHECK))
            .collect();
        running.into_iter().min()
    }

    /// Cleanup's and take-over's line for an agent capture: a running one
    /// is stopped (the person keeps what was captured).
    pub(crate) fn agent_end_capture(&mut self, session: AgentSessionId, capture: u64) -> String {
        let id = ProfileId(capture);
        let holder = Holder::AgentSession(session.0);
        if !self.profiling_entry_running(id, holder)
            && !self
                .performance_profiles()
                .iter()
                .any(|p| p.id == id && p.holder == holder)
        {
            return format!("capture {capture}: had ended");
        }
        let line = if self.profiling_entry_running(id, holder) {
            let _ = self.stop_profile(id);
            format!("capture {capture}: stopped; what it captured stays in Profiler")
        } else {
            format!("capture {capture}: finished; it stays in Profiler")
        };
        self.set_profile_holder(id, Holder::Person);
        line
    }

    // ---- artifacts.inspect ------------------------------------------------

    /// The chartered configuration's folder and program, checked current.
    fn agent_configuration_program(
        &mut self,
        session: AgentSessionId,
        configuration: &str,
    ) -> Result<(crate::runconfig::RunConfiguration, PathBuf), ContractError> {
        let config = self
            .run_configuration(configuration)
            .map(|e| e.config.clone())
            .ok_or_else(|| refused(format!("there is no configuration `{configuration}`")))?;
        self.agent_configuration_current(session, configuration)
            .map_err(|r| agent_refusal_error(&r))?;
        let folder = self.configuration_folder(&config).map_err(refused)?;
        Ok((config, folder))
    }

    /// Inspect the program of the chartered configuration `configuration`
    /// (its built output), read-only. Returns the artifact id.
    pub fn agent_inspect_output(
        &mut self,
        cx: &CallContext,
        configuration: &str,
    ) -> Result<u64, ContractError> {
        let session = bound_session(cx)?;
        let program = self
            .run_configuration(configuration)
            .map(|e| e.config.clone())
            .and_then(|c| Some((self.configuration_folder(&c).ok()?, c.program?)))
            .map(|(folder, program)| folder.join(program));
        let mut request = Request::new(crate::artifacts::INSPECT_ACCESS)
            .agent_operation(OperationClass::ArtifactsInspect);
        if let Some(path) = program.as_deref() {
            request = request.at(path);
        }
        self.agent_call(cx, request, "artifacts.inspect")?;
        let (config, folder) = self.agent_configuration_program(session, configuration)?;
        let Some(rel) = config.program.as_deref() else {
            return Err(refused(format!("`{configuration}` names no program")));
        };
        if self.agent_built_program(session, configuration).is_some() {
            // The person's file is another one, and may be older.
            return Err(refused(format!(
                "this session built its own program for `{configuration}`, and only programs in the open folders can be inspected"
            )));
        }
        let path = below(&folder, rel)?;
        self.agent_artifact_room(session)?;
        let id = self.inspect_artifact(&path).map_err(refused)?;
        self.agent_track_artifact(session, id, false);
        Ok(id.0)
    }

    /// A compiler listing of `source` (relative to the chartered
    /// configuration's project) of kind `kind`, through the installed
    /// listing provider. The compiler runs contained, as the session's.
    pub fn agent_listing(
        &mut self,
        cx: &CallContext,
        configuration: &str,
        source: &str,
        kind: &str,
        release: bool,
    ) -> Result<u64, ContractError> {
        let session = bound_session(cx)?;
        let project_root = self
            .run_configuration(configuration)
            .and_then(|e| e.config.project.clone())
            .and_then(|p| self.project(&p).map(|d| d.root.clone()));
        let mut request = Request::new(AccessClass::Privileged(Privilege::Process))
            .agent_operation(OperationClass::ArtifactsInspect)
            .needs(Permission::WorkspaceExecution);
        if let Some(root) = project_root.as_deref() {
            request = request.at(root);
        }
        self.agent_call(cx, request, "artifacts.listing")?;
        self.agent_configuration_program(session, configuration)?;
        let Some(root) = project_root else {
            return Err(refused(format!(
                "`{configuration}` names no open project to list sources of"
            )));
        };
        let path = below(&root, source)?;
        if !path.is_file() {
            return Err(refused(format!("`{source}` is not a file of the project")));
        }
        self.agent_artifact_room(session)?;
        let profile = if release {
            ide_artifacts::BuildProfile::Release
        } else {
            ide_artifacts::BuildProfile::Debug
        };
        let id = self
            .generate_listing_held(
                &path,
                ide_artifacts::ListingRequest::new(kind, profile),
                Holder::AgentSession(session.0),
            )
            .map_err(refused)?;
        let owned = self
            .with_agent_sessions(|a, _| a.own(session, OwnedResource::Listing(id.0)))
            .unwrap_or(Err(AgentRefusal::NoSession));
        if let Err(refusal) = owned {
            self.cancel_artifact(id);
            return Err(agent_refusal_error(&refusal));
        }
        self.agent_track_artifact(session, id, true);
        Ok(id.0)
    }

    fn agent_artifact_room(&self, session: AgentSessionId) -> Result<(), ContractError> {
        let n = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.observe_state(session))
            .map_or(0, |o| o.artifacts.len());
        if n >= MAX_AGENT_ARTIFACTS {
            return Err(refused(format!(
                "a session opens at most {MAX_AGENT_ARTIFACTS} artifacts and listings"
            )));
        }
        Ok(())
    }

    fn agent_track_artifact(&mut self, session: AgentSessionId, id: ArtifactId, listing: bool) {
        self.with_agent_sessions(|a, _| {
            if let Some(o) = a.observe_state_mut(session)
                && !o.artifacts.iter().any(|t| t.artifact == id)
            {
                o.artifacts.push(AgentArtifact {
                    artifact: id,
                    listing,
                    evidence: None,
                });
            }
        });
    }

    /// A bounded summary of an artifact or listing the session opened; a
    /// finished one is recorded once as observed evidence (subsystem
    /// `artifacts`).
    pub fn agent_artifact_read(
        &mut self,
        cx: &CallContext,
        artifact: u64,
    ) -> Result<AgentArtifactReport, ContractError> {
        let session = bound_session(cx)?;
        let path = self.artifact(ArtifactId(artifact)).map(|e| e.path.clone());
        let mut request = Request::new(crate::artifacts::INSPECT_ACCESS)
            .agent_operation(OperationClass::ArtifactsInspect);
        if let Some(path) = path.as_deref() {
            request = request.at(path);
        }
        self.agent_call(cx, request, "artifacts.read")?;
        self.agent_artifact_now(session, artifact)
    }

    /// The artifact's summary, for an admitted call.
    pub(crate) fn agent_artifact_now(
        &mut self,
        session: AgentSessionId,
        artifact: u64,
    ) -> Result<AgentArtifactReport, ContractError> {
        let kept = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.observe_state(session))
            .and_then(|o| {
                o.artifacts
                    .iter()
                    .find(|t| t.artifact.0 == artifact)
                    .cloned()
            })
            .ok_or_else(|| {
                refused(format!(
                    "artifact {artifact} was not opened by this session"
                ))
            })?;
        let entry = self
            .artifact(kept.artifact)
            .ok_or_else(|| refused(format!("artifact {artifact} is no longer open")))?;
        let inspection = entry.inspection().cloned();
        let take = MAX_AGENT_ARTIFACT_ITEMS;
        let mut report = AgentArtifactReport {
            artifact,
            name: entry.name.clone(),
            listing: kept.listing,
            state: artifact_state(&entry.view),
            kind: inspection.as_ref().map(|i| i.kind.clone()),
            summary: inspection
                .as_ref()
                .map(|i| i.summary.iter().take(take).cloned().collect())
                .unwrap_or_default(),
            symbols: inspection.as_ref().map_or(0, |i| i.symbols.len()),
            symbol_names: inspection
                .as_ref()
                .map(|i| {
                    i.symbols
                        .iter()
                        .take(take)
                        .map(|s| s.name.clone())
                        .collect()
                })
                .unwrap_or_default(),
            documents: inspection
                .as_ref()
                .map(|i| {
                    i.documents
                        .iter()
                        .take(take)
                        .map(|d| (d.key.clone(), d.title.clone()))
                        .collect()
                })
                .unwrap_or_default(),
            warnings: inspection.as_ref().map_or(0, |i| i.warnings.len()),
            truncated: inspection.as_ref().is_some_and(|i| i.truncated),
            evidence: kept.evidence,
        };
        let finished = !matches!(entry.view, ArtifactView::Queued | ArtifactView::Inspecting);
        if finished && kept.evidence.is_none() {
            let value = serde_json::to_value(&report).unwrap_or(serde_json::Value::Null);
            let text = format!(
                "{} {artifact} ({}): {}, {} symbols",
                if kept.listing { "listing" } else { "artifact" },
                report.name,
                report.state,
                report.symbols
            );
            let id = self.record_observation(
                session,
                "artifacts",
                &format!("artifact {artifact}"),
                artifact,
                &text,
                &value,
            );
            report.evidence = id;
            self.with_agent_sessions(|a, _| {
                if let Some(t) = a
                    .observe_state_mut(session)
                    .and_then(|o| o.artifacts.iter_mut().find(|t| t.artifact.0 == artifact))
                {
                    t.evidence = id;
                }
            });
        }
        Ok(report)
    }

    /// Cleanup's and take-over's line for an agent listing: one still
    /// compiling is cancelled; a finished one stays open for the person.
    pub(crate) fn agent_end_listing(&mut self, listing: u64) -> String {
        let id = ArtifactId(listing);
        match self.artifact(id).map(crate::artifacts::ArtifactEntry::busy) {
            None => format!("listing {listing}: had been closed"),
            Some(true) => {
                self.cancel_artifact(id);
                format!("listing {listing}: stopped")
            }
            Some(false) => format!("listing {listing}: finished; it stays open"),
        }
    }
}
