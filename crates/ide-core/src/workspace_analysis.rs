//! Explicit workspace-wide analysis (P4-016).
//!
//! Sorite hosts the ecosystems' own analysers rather than writing one: a
//! run starts, for every discovered project, the first project-wide task
//! of the action its language module names
//! ([`LanguageProvider::workspace_analysis_action`]: `cargo check`, an
//! MSBuild build with its Roslyn analysers, a Maven compile, a package
//! `lint` script). The tasks run through the task runner, so the
//! execution permission, process supervision, cancellation and output
//! bounds are the task runner's. Nothing runs unless the person starts a
//! run; nothing is polled while no run is active.
//!
//! Findings keep the tool's own severity; the inspection settings that
//! apply to each file (user, folder and project rules) are applied when a
//! page is read, so one profile change alters the editor, the Problems
//! list and the workspace results alike. Results are bounded per project
//! ([`MAX_FINDINGS_PER_PROJECT`]) and read in pages ([`MAX_PAGE`]).
//!
//! Re-analysis is incremental: the watcher marks the projects whose files
//! changed since their last run as stale, and a run with
//! [`AnalysisScope::Changed`] starts only those, keeping the others'
//! results.
//!
//! [`LanguageProvider::workspace_analysis_action`]: ide_languages::provider::LanguageProvider::workspace_analysis_action

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ide_languages::inspections::{Certainty, family_of};
use ide_languages::provider::{TaskAction, TaskSeverity};

use crate::Ide;
use crate::documents::Severity;
use crate::tasks::{RunId, RunState, TaskCommand, TaskConfig};

/// Findings kept per project; more are counted as dropped.
pub const MAX_FINDINGS_PER_PROJECT: usize = 2_000;
/// Findings returned by one page.
pub const MAX_PAGE: usize = 500;
/// Projects analysed by one run; more are refused (the person can scope
/// a run to the changed projects).
pub const MAX_UNITS: usize = 256;

/// Which projects a run analyses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisScope {
    /// Every project that has an analysis task.
    All,
    /// Projects never analysed, or whose files changed since their last
    /// run.
    Changed,
}

/// Where one project's analysis is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnitState {
    Running,
    /// The task ended; findings are from its output.
    Done {
        success: bool,
        status: String,
    },
    Failed(String),
    Cancelled,
}

/// A finding as the tool reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RawFinding {
    path: Option<PathBuf>,
    line: u32,
    column: Option<u32>,
    severity: TaskSeverity,
    message: String,
    source: Option<String>,
    code: Option<String>,
}

#[derive(Debug)]
struct Unit {
    label: String,
    run: Option<RunId>,
    state: UnitState,
    findings: Vec<RawFinding>,
    dropped: usize,
    /// When the run started: only later changes make it stale.
    started: std::time::SystemTime,
}

#[derive(Debug, Default)]
pub(crate) struct AnalysisState {
    /// By project id.
    units: BTreeMap<String, Unit>,
    /// Projects whose files changed since their last run.
    stale: BTreeSet<String>,
}

/// One project's line in the status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitStatus {
    pub project: String,
    pub label: String,
    pub state: UnitState,
    pub findings: usize,
    pub dropped: usize,
    /// Files changed since this project's results.
    pub stale: bool,
}

/// A finding with the settings applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisFinding {
    pub project: String,
    /// `None`: the tool named no file inside the workspace.
    pub path: Option<PathBuf>,
    /// One-based, as tools print them (0: no position).
    pub line: u32,
    pub column: Option<u32>,
    pub severity: Severity,
    pub message: String,
    pub source: Option<String>,
    pub code: Option<String>,
    pub certainty: Option<Certainty>,
    /// Why an unused-code finding is not confirmed (P4-017).
    pub caveat: Option<&'static str>,
}

/// A page of findings: most severe first, then by file and line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AnalysisPage {
    pub findings: Vec<AnalysisFinding>,
    /// Findings shown after the settings, across all pages.
    pub total: usize,
}

fn tool_severity(s: TaskSeverity) -> Severity {
    match s {
        TaskSeverity::Error => Severity::Error,
        TaskSeverity::Warning => Severity::Warning,
        TaskSeverity::Note => Severity::Information,
    }
}

impl Ide {
    /// The task each project's analysis would run, for the action its
    /// language module names.
    pub fn workspace_analysis_tasks(&self) -> Vec<(String, TaskConfig)> {
        // Per project, the first task of the wanted action without a
        // target (the whole project), else its first task of that action
        // (a .NET folder's entry solution or project).
        let mut out: Vec<(String, TaskConfig)> = Vec::new();
        for whole in [true, false] {
            for config in self.task_configs() {
                let Some(project) = &config.project else {
                    continue;
                };
                if config.target.is_some() == whole || out.iter().any(|(p, _)| p == project) {
                    continue;
                }
                let TaskCommand::Provider { provider, task, .. } = &config.command else {
                    continue;
                };
                let analyses = self
                    .providers()
                    .get(provider)
                    .is_some_and(|p| p.is_analysis_task(task, config.action));
                if analyses && config.action != TaskAction::Run {
                    out.push((project.clone(), config.clone()));
                }
            }
        }
        out
    }

    /// Start an explicit analysis run. Refused while one is running, when
    /// no project has an analysis task, or when the task runner refuses
    /// (an untrusted folder, say). Returns the projects started.
    pub fn start_workspace_analysis(&mut self, scope: AnalysisScope) -> Result<usize, String> {
        if self.workspace_analysis_running() {
            return Err("a workspace analysis is already running".into());
        }
        let tasks = self.workspace_analysis_tasks();
        if tasks.is_empty() {
            return Err("no project has a task that runs its analysers".into());
        }
        let chosen: Vec<(String, TaskConfig)> = tasks
            .into_iter()
            .filter(|(project, _)| {
                scope == AnalysisScope::All
                    || self.semantic.analysis_runs.stale.contains(project)
                    || !self.semantic.analysis_runs.units.contains_key(project)
            })
            .collect();
        if chosen.len() > MAX_UNITS {
            return Err(format!(
                "{} projects is more than one run analyses ({MAX_UNITS})",
                chosen.len()
            ));
        }
        let mut started = 0;
        for (project, config) in chosen {
            let label = config.label.clone();
            let run = self.run_task_config(config);
            let state = &mut self.semantic.analysis_runs;
            state.stale.remove(&project);
            let unit = match run {
                Ok(run) => {
                    started += 1;
                    Unit {
                        label,
                        run: Some(run),
                        state: UnitState::Running,
                        findings: Vec::new(),
                        dropped: 0,
                        started: std::time::SystemTime::now(),
                    }
                }
                Err(e) => Unit {
                    label,
                    run: None,
                    state: UnitState::Failed(e),
                    findings: Vec::new(),
                    dropped: 0,
                    started: std::time::SystemTime::now(),
                },
            };
            state.units.insert(project, unit);
        }
        self.mark(crate::invalidations::Invalidation::Tasks);
        if started == 0 {
            let why = self
                .semantic
                .analysis_runs
                .units
                .values()
                .find_map(|u| match &u.state {
                    UnitState::Failed(e) => Some(e.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| "nothing to analyse".into());
            return Err(why);
        }
        Ok(started)
    }

    /// Whether a run is going.
    pub fn workspace_analysis_running(&self) -> bool {
        self.semantic
            .analysis_runs
            .units
            .values()
            .any(|u| u.state == UnitState::Running)
    }

    /// Stop the run: every running project's task is cancelled; findings
    /// read so far are kept and marked as from a cancelled run.
    pub fn cancel_workspace_analysis(&mut self) {
        let runs: Vec<RunId> = self
            .semantic
            .analysis_runs
            .units
            .values()
            .filter(|u| u.state == UnitState::Running)
            .filter_map(|u| u.run)
            .collect();
        for run in runs {
            self.cancel_task(run);
        }
        for unit in self.semantic.analysis_runs.units.values_mut() {
            if unit.state == UnitState::Running {
                unit.state = UnitState::Cancelled;
            }
        }
        self.mark(crate::invalidations::Invalidation::Tasks);
    }

    /// From [`Ide::poll`]: take the results of finished tasks. Returns at
    /// once while no run is active.
    pub(crate) fn workspace_analysis_tick(&mut self) {
        if !self.workspace_analysis_running() {
            return;
        }
        let running: Vec<(String, RunId)> = self
            .semantic
            .analysis_runs
            .units
            .iter()
            .filter(|(_, u)| u.state == UnitState::Running)
            .filter_map(|(p, u)| u.run.map(|r| (p.clone(), r)))
            .collect();
        let mut changed = false;
        for (project, run) in running {
            let Some(view) = self.task_run(run) else {
                if let Some(unit) = self.semantic.analysis_runs.units.get_mut(&project) {
                    unit.state = UnitState::Failed("the task's run is gone".into());
                }
                changed = true;
                continue;
            };
            let state = match &view.state {
                RunState::Exited {
                    success, status, ..
                } => UnitState::Done {
                    success: *success,
                    status: status.clone(),
                },
                RunState::Cancelled => UnitState::Cancelled,
                RunState::Failed(e) => UnitState::Failed(e.clone()),
                _ => continue,
            };
            let mut findings: Vec<RawFinding> = view
                .problems
                .iter()
                .map(|p| RawFinding {
                    path: p.location.clone(),
                    line: p.diagnostic.line,
                    column: p.diagnostic.column,
                    severity: p.diagnostic.severity,
                    message: p.diagnostic.message.clone(),
                    source: p.diagnostic.source.clone(),
                    code: p.diagnostic.code.clone(),
                })
                .collect();
            // A build reports a finding once for each target that holds
            // the file (a crate's library and its tests).
            let mut seen = std::collections::HashSet::new();
            findings.retain(|f| {
                let place = (f.path.clone(), f.line, f.column);
                let what = (f.message.clone(), f.source.clone(), f.code.clone());
                seen.insert((place, what))
            });
            let mut dropped = view.dropped_items;
            if findings.len() > MAX_FINDINGS_PER_PROJECT {
                dropped += findings.len() - MAX_FINDINGS_PER_PROJECT;
                findings.truncate(MAX_FINDINGS_PER_PROJECT);
            }
            if let Some(unit) = self.semantic.analysis_runs.units.get_mut(&project) {
                unit.state = state;
                unit.findings = findings;
                unit.dropped = dropped;
            }
            changed = true;
        }
        if changed {
            self.mark(crate::invalidations::Invalidation::Tasks);
        }
    }

    /// The watcher saw these paths change: their projects' results are
    /// stale (bookkeeping only; nothing is started).
    pub(crate) fn workspace_analysis_paths_changed(&mut self, paths: &[PathBuf]) {
        if self.semantic.analysis_runs.units.is_empty() {
            return;
        }
        let mut stale = Vec::new();
        for path in paths.iter().take(1024) {
            let Some(project) = self.project_context_for(path) else {
                continue;
            };
            let Some(unit) = self.semantic.analysis_runs.units.get(&project.id) else {
                continue;
            };
            // The watcher also reports folders it re-reads; only a change
            // after the run started counts (a removed path always does).
            let changed = std::fs::symlink_metadata(path)
                .and_then(|m| m.modified())
                .map_or(true, |t| t >= unit.started);
            if changed {
                stale.push(project.id.clone());
            }
        }
        if !stale.is_empty() {
            self.semantic.analysis_runs.stale.extend(stale);
            self.mark(crate::invalidations::Invalidation::Tasks);
        }
    }

    /// Each project's state, in project order.
    pub fn workspace_analysis_status(&self) -> Vec<UnitStatus> {
        let state = &self.semantic.analysis_runs;
        state
            .units
            .iter()
            .map(|(project, u)| UnitStatus {
                project: project.clone(),
                label: u.label.clone(),
                state: u.state.clone(),
                findings: u.findings.len(),
                dropped: u.dropped,
                stale: state.stale.contains(project),
            })
            .collect()
    }

    /// A page of findings (of one project, or all), with the inspection
    /// settings of each file applied: findings turned off are left out.
    pub fn workspace_analysis_page(
        &self,
        project: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> AnalysisPage {
        let families = self.inspection_families();
        let mut all: Vec<AnalysisFinding> = Vec::new();
        let mut settings: BTreeMap<PathBuf, crate::inspections::Inspections> = BTreeMap::new();
        for (id, unit) in &self.semantic.analysis_runs.units {
            if project.is_some_and(|p| p != id) {
                continue;
            }
            for f in &unit.findings {
                let severity = match &f.path {
                    Some(path) => {
                        let root = self.owner_root(path).map(|r| r.root().to_path_buf());
                        let relative = root
                            .as_deref()
                            .and_then(|r| path.strip_prefix(r).ok())
                            .unwrap_or(path)
                            .to_path_buf();
                        let key = root.unwrap_or_default();
                        let inspections = settings
                            .entry(key)
                            .or_insert_with(|| self.inspections_for(path));
                        inspections.severity(
                            tool_severity(f.severity),
                            f.source.as_deref(),
                            f.code.as_deref(),
                            &relative,
                        )
                    }
                    None => Some(tool_severity(f.severity)),
                };
                let Some(severity) = severity else { continue };
                all.push(AnalysisFinding {
                    project: id.clone(),
                    path: f.path.clone(),
                    line: f.line,
                    column: f.column,
                    severity,
                    message: f.message.clone(),
                    source: f.source.clone(),
                    code: f.code.clone(),
                    certainty: family_of(&families, f.source.as_deref(), f.code.as_deref())
                        .map(|fam| fam.certainty),
                    caveat: None,
                });
            }
        }
        all.sort_by(|a, b| {
            a.severity
                .rank()
                .cmp(&b.severity.rank())
                .then_with(|| a.path.cmp(&b.path))
                .then(a.line.cmp(&b.line))
        });
        let total = all.len();
        let findings = all
            .into_iter()
            .skip(offset)
            .take(limit.min(MAX_PAGE))
            .map(|mut f| {
                // Only the page's own unused-code findings are checked.
                if let Some(path) = &f.path {
                    let trust =
                        self.unused_trust(path, None, f.source.as_deref(), f.code.as_deref());
                    (f.certainty, f.caveat) = crate::semantics::trusted(f.certainty, trust);
                }
                f
            })
            .collect();
        AnalysisPage { findings, total }
    }

    /// Forget the results (closing the folder does this too).
    pub fn clear_workspace_analysis(&mut self) {
        self.cancel_workspace_analysis();
        self.semantic.analysis_runs = AnalysisState::default();
        self.mark(crate::invalidations::Invalidation::Tasks);
    }
}
