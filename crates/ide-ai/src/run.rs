//! One run state machine for every AI run (PF-015, ADR 0056).
//!
//! Chat answers, workflows, edits, inline suggestions and agent runs are
//! all runs in one table that the core's AI session owns and polls. A run
//! moves only along the transitions below; a terminal state is final, so
//! a late event after cancellation cannot revive it.
//!
//! ```text
//! Queued -> Running | Cancelled | Failed
//! Running -> AwaitingApproval | AwaitingTool | Completed | Cancelled | Failed
//! AwaitingApproval | AwaitingTool -> Running | Cancelled | Failed
//! ```
//!
//! Observers get a bounded summary after every change. They receive a
//! shared reference to a copy: nothing they do can change a run.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use ide_contracts::wire::Origin;

/// Finished runs kept for display.
pub const MAX_FINISHED_RUNS: usize = 32;
/// Most registered observers.
pub const MAX_OBSERVERS: usize = 8;
/// Longest reason kept on a run or in a summary.
pub const MAX_REASON_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunState {
    Queued,
    Running,
    /// The person is asked: a request preview, a plan, an execution plan
    /// or a proposal review.
    AwaitingApproval,
    /// A tool call runs in the host.
    AwaitingTool,
    Cancelled,
    Failed,
    Completed,
}

impl RunState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            RunState::Cancelled | RunState::Failed | RunState::Completed
        )
    }

    /// Whether a run may move from `self` to `next`.
    pub fn can_move_to(self, next: RunState) -> bool {
        use RunState::*;
        match self {
            Queued => matches!(next, Running | AwaitingApproval | Cancelled | Failed),
            Running => matches!(
                next,
                AwaitingApproval | AwaitingTool | Completed | Cancelled | Failed
            ),
            AwaitingApproval | AwaitingTool => matches!(next, Running | Cancelled | Failed),
            Cancelled | Failed | Completed => false,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RunState::Queued => "queued",
            RunState::Running => "running",
            RunState::AwaitingApproval => "awaiting approval",
            RunState::AwaitingTool => "awaiting tool",
            RunState::Cancelled => "cancelled",
            RunState::Failed => "failed",
            RunState::Completed => "completed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunKind {
    Chat,
    Workflow,
    Edit,
    Inline,
    Agent,
}

/// Bounds on one run, set by the host (never by a model or adapter).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunLimits {
    /// Model turns.
    pub max_turns: u32,
    pub max_tool_calls: u32,
    /// Bytes received (streamed text and tool results).
    pub max_bytes: u64,
    pub max_wall: Duration,
}

impl Default for RunLimits {
    fn default() -> Self {
        Self {
            max_turns: 64,
            max_tool_calls: 256,
            max_bytes: 8 * 1024 * 1024,
            max_wall: Duration::from_secs(30 * 60),
        }
    }
}

/// Table-wide bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunsLimits {
    /// Runs not yet in a terminal state.
    pub max_concurrent: usize,
}

impl Default for RunsLimits {
    fn default() -> Self {
        Self { max_concurrent: 8 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    pub id: RunId,
    pub kind: RunKind,
    pub title: String,
    /// Who the run's work comes from (built in, or an adapter).
    pub origin: Origin,
    pub state: RunState,
    pub started: Instant,
    pub limits: RunLimits,
    pub turns: u32,
    pub tool_calls: u32,
    pub bytes: u64,
    /// Why it failed or was cancelled.
    pub reason: Option<String>,
}

/// What observers see: counts and a bounded reason, no content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSummary {
    pub id: RunId,
    pub kind: RunKind,
    pub state: RunState,
    pub turns: u32,
    pub tool_calls: u32,
    pub bytes: u64,
    pub reason: Option<String>,
}

/// Receives a summary after each change. Cannot modify a run; runs on the
/// owner thread, so it must be cheap.
pub trait RunObserver: Send {
    fn observe(&mut self, summary: &RunSummary);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    Unknown(RunId),
    /// The transition is not in the table (includes any move out of a
    /// terminal state).
    Illegal {
        from: RunState,
        to: RunState,
    },
    TooManyRuns,
    TooManyObservers,
    /// A limit was reached; the run failed.
    Limit(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Unknown(id) => write!(f, "no run {}", id.0),
            RunError::Illegal { from, to } => {
                write!(
                    f,
                    "a run cannot move from {} to {}",
                    from.label(),
                    to.label()
                )
            }
            RunError::TooManyRuns => f.write_str("too many AI runs at once"),
            RunError::TooManyObservers => f.write_str("too many run observers"),
            RunError::Limit(what) => write!(f, "the run reached its {what} limit"),
        }
    }
}

fn bounded(reason: &str) -> String {
    if reason.chars().count() <= MAX_REASON_CHARS {
        reason.to_owned()
    } else {
        let mut cut: String = reason.chars().take(MAX_REASON_CHARS - 1).collect();
        cut.push('…');
        cut
    }
}

/// The table of runs.
#[derive(Default)]
pub struct Runs {
    runs: VecDeque<RunRecord>,
    observers: Vec<Box<dyn RunObserver>>,
    next: u64,
    limits: RunsLimits,
    /// Moves with every change.
    version: u64,
}

impl std::fmt::Debug for Runs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runs")
            .field("runs", &self.runs)
            .field("observers", &self.observers.len())
            .finish()
    }
}

impl Runs {
    pub fn new(limits: RunsLimits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn observe(&mut self, observer: Box<dyn RunObserver>) -> Result<(), RunError> {
        if self.observers.len() >= MAX_OBSERVERS {
            return Err(RunError::TooManyObservers);
        }
        self.observers.push(observer);
        Ok(())
    }

    /// Start a run in `state` (queued, running or awaiting approval).
    pub fn start(
        &mut self,
        kind: RunKind,
        title: &str,
        origin: Origin,
        limits: RunLimits,
        state: RunState,
        now: Instant,
    ) -> Result<RunId, RunError> {
        if state.is_terminal() || state == RunState::AwaitingTool {
            return Err(RunError::Illegal {
                from: RunState::Queued,
                to: state,
            });
        }
        if self.active().count() >= self.limits.max_concurrent {
            return Err(RunError::TooManyRuns);
        }
        self.next += 1;
        let id = RunId(self.next);
        self.runs.push_back(RunRecord {
            id,
            kind,
            title: bounded(title),
            origin,
            state,
            started: now,
            limits,
            turns: 0,
            tool_calls: 0,
            bytes: 0,
            reason: None,
        });
        self.trim();
        self.changed(id);
        Ok(id)
    }

    /// Move a run. Moving to the state it is in is a no-op.
    pub fn transition(&mut self, id: RunId, to: RunState) -> Result<(), RunError> {
        self.finish(id, to, None)
    }

    /// Move a run to a terminal or other state with a reason.
    pub fn finish(
        &mut self,
        id: RunId,
        to: RunState,
        reason: Option<&str>,
    ) -> Result<(), RunError> {
        let run = self.get_mut(id)?;
        if run.state == to {
            return Ok(());
        }
        if !run.state.can_move_to(to) {
            return Err(RunError::Illegal {
                from: run.state,
                to,
            });
        }
        run.state = to;
        if let Some(reason) = reason {
            run.reason = Some(bounded(reason));
        }
        self.trim();
        self.changed(id);
        Ok(())
    }

    /// Cancel a run that has not ended. Returns whether it moved.
    pub fn cancel(&mut self, id: RunId, reason: &str) -> bool {
        self.get(id).is_some_and(|r| !r.state.is_terminal())
            && self.finish(id, RunState::Cancelled, Some(reason)).is_ok()
    }

    /// Count work against the run's limits; reaching one fails the run.
    pub fn account(
        &mut self,
        id: RunId,
        turns: u32,
        tool_calls: u32,
        bytes: u64,
    ) -> Result<(), RunError> {
        let run = self.get_mut(id)?;
        if run.state.is_terminal() {
            return Err(RunError::Illegal {
                from: run.state,
                to: run.state,
            });
        }
        run.turns = run.turns.saturating_add(turns);
        run.tool_calls = run.tool_calls.saturating_add(tool_calls);
        run.bytes = run.bytes.saturating_add(bytes);
        let over = if run.turns > run.limits.max_turns {
            Some("turn")
        } else if run.tool_calls > run.limits.max_tool_calls {
            Some("tool call")
        } else if run.bytes > run.limits.max_bytes {
            Some("size")
        } else {
            None
        };
        if let Some(what) = over {
            let reason = format!("the run reached its {what} limit");
            self.finish(id, RunState::Failed, Some(&reason))?;
            return Err(RunError::Limit(what.to_owned()));
        }
        self.changed(id);
        Ok(())
    }

    /// Fail runs past their wall-clock limit. Returns the runs that failed.
    pub fn expire(&mut self, now: Instant) -> Vec<RunId> {
        let late: Vec<RunId> = self
            .runs
            .iter()
            .filter(|r| !r.state.is_terminal() && now.duration_since(r.started) > r.limits.max_wall)
            .map(|r| r.id)
            .collect();
        for id in &late {
            let _ = self.finish(
                *id,
                RunState::Failed,
                Some("the run reached its time limit"),
            );
        }
        late
    }

    /// When the next run reaches its wall-clock limit.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.active().map(|r| r.started + r.limits.max_wall).min()
    }

    pub fn get(&self, id: RunId) -> Option<&RunRecord> {
        self.runs.iter().find(|r| r.id == id)
    }

    fn get_mut(&mut self, id: RunId) -> Result<&mut RunRecord, RunError> {
        self.runs
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or(RunError::Unknown(id))
    }

    /// Runs not in a terminal state.
    pub fn active(&self) -> impl Iterator<Item = &RunRecord> {
        self.runs.iter().filter(|r| !r.state.is_terminal())
    }

    /// Every run kept, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &RunRecord> {
        self.runs.iter()
    }

    fn trim(&mut self) {
        while self.runs.iter().filter(|r| r.state.is_terminal()).count() > MAX_FINISHED_RUNS {
            let at = self
                .runs
                .iter()
                .position(|r| r.state.is_terminal())
                .expect("counted above");
            self.runs.remove(at);
        }
    }

    fn changed(&mut self, id: RunId) {
        self.version += 1;
        let Some(run) = self.get(id) else { return };
        let summary = RunSummary {
            id: run.id,
            kind: run.kind,
            state: run.state,
            turns: run.turns,
            tool_calls: run.tool_calls,
            bytes: run.bytes,
            reason: run.reason.clone(),
        };
        for observer in &mut self.observers {
            observer.observe(&summary);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    const ALL: [RunState; 7] = [
        RunState::Queued,
        RunState::Running,
        RunState::AwaitingApproval,
        RunState::AwaitingTool,
        RunState::Cancelled,
        RunState::Failed,
        RunState::Completed,
    ];

    fn start(runs: &mut Runs, now: Instant) -> RunId {
        runs.start(
            RunKind::Chat,
            "t",
            Origin::BuiltIn,
            RunLimits::default(),
            RunState::Queued,
            now,
        )
        .unwrap()
    }

    /// Drive a fresh run into `state` along legal moves.
    fn reach(runs: &mut Runs, state: RunState, now: Instant) -> RunId {
        let id = start(runs, now);
        let path: &[RunState] = match state {
            RunState::Queued => &[],
            RunState::Running => &[RunState::Running],
            RunState::AwaitingApproval => &[RunState::Running, RunState::AwaitingApproval],
            RunState::AwaitingTool => &[RunState::Running, RunState::AwaitingTool],
            RunState::Cancelled => &[RunState::Cancelled],
            RunState::Failed => &[RunState::Failed],
            RunState::Completed => &[RunState::Running, RunState::Completed],
        };
        for s in path {
            runs.transition(id, *s).unwrap();
        }
        id
    }

    #[test]
    fn cancellation_works_from_every_live_state_and_terminal_states_are_final() {
        let now = Instant::now();
        let mut runs = Runs::new(RunsLimits { max_concurrent: 64 });
        for state in ALL {
            let id = reach(&mut runs, state, now);
            let moved = runs.cancel(id, "stopped by the person");
            assert_eq!(moved, !state.is_terminal(), "{state:?}");
            let after = runs.get(id).unwrap().state;
            if state.is_terminal() {
                assert_eq!(after, state);
                for to in ALL {
                    if to != state {
                        assert!(runs.transition(id, to).is_err(), "{state:?} -> {to:?}");
                    }
                }
                assert!(runs.account(id, 1, 0, 0).is_err(), "no work after the end");
            } else {
                assert_eq!(after, RunState::Cancelled);
                // A late event cannot revive it.
                assert!(runs.transition(id, RunState::Running).is_err());
                assert!(runs.transition(id, RunState::Completed).is_err());
            }
        }
    }

    #[test]
    fn the_transition_table_is_exactly_the_documented_one() {
        let mut allowed = Vec::new();
        for from in ALL {
            for to in ALL {
                if from.can_move_to(to) {
                    allowed.push(format!("{} -> {}", from.label(), to.label()));
                }
            }
        }
        assert_eq!(
            allowed,
            [
                "queued -> running",
                "queued -> awaiting approval",
                "queued -> cancelled",
                "queued -> failed",
                "running -> awaiting approval",
                "running -> awaiting tool",
                "running -> cancelled",
                "running -> failed",
                "running -> completed",
                "awaiting approval -> running",
                "awaiting approval -> cancelled",
                "awaiting approval -> failed",
                "awaiting tool -> running",
                "awaiting tool -> cancelled",
                "awaiting tool -> failed",
            ]
        );
    }

    #[test]
    fn limits_fail_the_run_and_concurrency_is_bounded() {
        let now = Instant::now();
        let mut runs = Runs::new(RunsLimits { max_concurrent: 2 });
        let limits = RunLimits {
            max_turns: 2,
            max_tool_calls: 1,
            max_bytes: 100,
            max_wall: Duration::from_secs(5),
        };
        let a = runs
            .start(
                RunKind::Agent,
                "a",
                Origin::BuiltIn,
                limits,
                RunState::Running,
                now,
            )
            .unwrap();
        let b = runs
            .start(
                RunKind::Agent,
                "b",
                Origin::BuiltIn,
                limits,
                RunState::Running,
                now,
            )
            .unwrap();
        assert_eq!(
            runs.start(
                RunKind::Chat,
                "c",
                Origin::BuiltIn,
                limits,
                RunState::Queued,
                now
            ),
            Err(RunError::TooManyRuns)
        );
        runs.account(a, 1, 1, 10).unwrap();
        assert_eq!(
            runs.account(a, 0, 1, 0),
            Err(RunError::Limit("tool call".into()))
        );
        assert_eq!(runs.get(a).unwrap().state, RunState::Failed);
        assert_eq!(
            runs.account(b, 0, 0, 101),
            Err(RunError::Limit("size".into()))
        );
        let c = runs
            .start(
                RunKind::Chat,
                "c",
                Origin::BuiltIn,
                limits,
                RunState::Queued,
                now,
            )
            .unwrap();
        assert_eq!(runs.next_deadline(), Some(now + Duration::from_secs(5)));
        assert_eq!(runs.expire(now + Duration::from_secs(6)), vec![c]);
        assert_eq!(runs.get(c).unwrap().state, RunState::Failed);
    }

    #[test]
    fn observers_see_bounded_summaries_and_cannot_change_runs() {
        struct Log(Arc<Mutex<Vec<RunSummary>>>);
        impl RunObserver for Log {
            fn observe(&mut self, summary: &RunSummary) {
                self.0.lock().unwrap().push(summary.clone());
            }
        }
        let seen = Arc::new(Mutex::new(Vec::new()));
        let now = Instant::now();
        let mut runs = Runs::default();
        for _ in 0..MAX_OBSERVERS {
            runs.observe(Box::new(Log(Arc::clone(&seen)))).unwrap();
        }
        assert_eq!(
            runs.observe(Box::new(Log(Arc::clone(&seen)))).unwrap_err(),
            RunError::TooManyObservers
        );
        let id = start(&mut runs, now);
        runs.transition(id, RunState::Running).unwrap();
        runs.finish(id, RunState::Failed, Some(&"x".repeat(5000)))
            .unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 3 * MAX_OBSERVERS);
        let last = seen.last().unwrap();
        assert_eq!(last.state, RunState::Failed);
        assert_eq!(
            last.reason.as_ref().unwrap().chars().count(),
            MAX_REASON_CHARS
        );
    }

    #[test]
    fn finished_runs_are_bounded() {
        let now = Instant::now();
        let mut runs = Runs::default();
        for _ in 0..100 {
            let id = start(&mut runs, now);
            runs.cancel(id, "x");
        }
        assert_eq!(runs.iter().count(), MAX_FINISHED_RUNS);
    }
}
