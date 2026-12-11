//! The toolbar's run controls (UI-005, interim until the run and debug
//! configurations of Phase 3 018): which target Run starts, and what Stop
//! and Restart act on.
//!
//! Targets are the tasks the core can already run: those the language
//! modules discovered for the workspace's projects and the user's own.
//! Their names come from the modules; the toolbar adds none. Run tasks
//! come first, then tests, builds, checks and restores.

use ide_core::debug::DebugSession;
use ide_core::languages::provider::TaskAction;
use ide_core::tasks::{RunId, RunView, TaskConfig, TaskId};

/// Targets listed in the selector, at most.
pub const MAX_TARGETS: usize = 200;

/// One entry of the run configuration selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub task: TaskId,
    pub label: String,
    pub action: TaskAction,
    /// The project it belongs to (a module's), for the selector's detail.
    pub project: Option<String>,
}

fn rank(action: TaskAction) -> u8 {
    match action {
        TaskAction::Run => 0,
        TaskAction::Test => 1,
        TaskAction::Build => 2,
        TaskAction::Check => 3,
        TaskAction::Restore => 4,
    }
}

/// The selector's entries, in order, bounded.
pub fn targets(configs: &[TaskConfig]) -> Vec<Target> {
    let mut out: Vec<Target> = configs
        .iter()
        .map(|c| Target {
            task: c.id.clone(),
            label: c.label.clone(),
            action: c.action,
            project: c.project.clone(),
        })
        .collect();
    out.sort_by(|a, b| (rank(a.action), &a.label).cmp(&(rank(b.action), &b.label)));
    out.truncate(MAX_TARGETS);
    out
}

/// What the run controls act on: the selection (kept for the session),
/// and the last run Run started.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunControls {
    pub selected: Option<TaskId>,
    /// The run Run or Restart started last.
    pub last: Option<RunId>,
}

/// What the toolbar shows and enables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controls {
    /// The selected target, or the first one (Run's default).
    pub target: Option<Target>,
    /// Run can start something.
    pub can_run: bool,
    /// Something runs: Stop and Restart are shown.
    pub running: Option<Running>,
}

/// What is running that Stop and Restart act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Running {
    /// A debug session (Stop ends it; Restart is Debug's own).
    Debug,
    /// A task run, and its task.
    Task(RunId, TaskId),
}

impl RunControls {
    /// The controls for `targets` and the core's runs and debug session.
    pub fn controls(
        &self,
        targets: &[Target],
        runs: &[RunView],
        debug: Option<&DebugSession>,
    ) -> Controls {
        let target = self
            .selected
            .as_ref()
            .and_then(|id| targets.iter().find(|t| &t.task == id))
            .or_else(|| targets.first())
            .cloned();
        let active = |id: RunId| runs.iter().find(|r| r.id == id && r.state.is_active());
        let running = if debug.is_some_and(|s| s.state().is_live()) {
            Some(Running::Debug)
        } else {
            // The run Run started, else the most recent active run.
            self.last
                .and_then(active)
                .or_else(|| runs.iter().rev().find(|r| r.state.is_active()))
                .map(|r| Running::Task(r.id, r.task.clone()))
        };
        Controls {
            can_run: target.is_some(),
            target,
            running,
        }
    }

    pub fn select(&mut self, task: TaskId) {
        self.selected = Some(task);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::tasks::TaskConfig;

    fn config(id: &str, label: &str, action: TaskAction) -> TaskConfig {
        let mut c = TaskConfig::custom(label, action, "true");
        c.id = TaskId(id.into());
        c
    }

    #[test]
    fn run_targets_come_first_and_the_list_is_bounded() {
        let configs = vec![
            config("b", "cargo build", TaskAction::Build),
            config("t", "cargo test", TaskAction::Test),
            config("r2", "run example", TaskAction::Run),
            config("r1", "run app", TaskAction::Run),
        ];
        let labels: Vec<_> = targets(&configs).into_iter().map(|t| t.label).collect();
        assert_eq!(
            labels,
            ["run app", "run example", "cargo test", "cargo build"]
        );
        let many: Vec<_> = (0..500)
            .map(|i| config(&i.to_string(), &format!("t{i}"), TaskAction::Run))
            .collect();
        assert_eq!(targets(&many).len(), MAX_TARGETS);
    }

    #[test]
    fn the_selection_or_the_first_target_is_run_and_nothing_runs_yet() {
        let t = targets(&[
            config("r", "run app", TaskAction::Run),
            config("t", "cargo test", TaskAction::Test),
        ]);
        let mut c = RunControls::default();
        let shown = c.controls(&t, &[], None);
        assert_eq!(shown.target.as_ref().unwrap().label, "run app");
        assert!(shown.can_run && shown.running.is_none());
        c.select(TaskId("t".into()));
        assert_eq!(
            c.controls(&t, &[], None).target.unwrap().label,
            "cargo test"
        );
        // A selection that is gone falls back to the first.
        c.select(TaskId("gone".into()));
        assert_eq!(c.controls(&t, &[], None).target.unwrap().label, "run app");
        // No targets: Run is off.
        assert!(!c.controls(&[], &[], None).can_run);
    }
}
