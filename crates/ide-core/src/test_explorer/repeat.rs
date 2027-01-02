//! Running a selection of tests several times, one run after the other, to
//! gather evidence about a test that passes and fails (P4E-014). Every run
//! is an ordinary test run: the same permission, task, results and history.

use ide_languages::testing::TestSelection;

use super::{MAX_RECORDS, TestRunId, TestRunState};
use crate::invalidations::Invalidation;
use crate::notifications::{NotificationLevel, NotificationSource, NotificationSpec};

/// The most runs one request makes: more results than that are not kept.
pub const MAX_REPEATS: usize = MAX_RECORDS;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepeatState {
    Running,
    Finished,
    /// It ended early, and why.
    Stopped(String),
}

/// Tests that run several times.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repeated {
    pub project: String,
    pub selection: TestSelection,
    pub times: usize,
    /// Runs that ended with results.
    pub done: usize,
    /// Of those, the runs in which a test failed.
    pub failed: usize,
    pub state: RepeatState,
    /// The run that goes on.
    pub current: Option<TestRunId>,
}

impl Repeated {
    /// How far it is, in words.
    pub fn text(&self) -> String {
        let failed = match self.failed {
            0 => "no failure".to_owned(),
            1 => "1 run with a failure".to_owned(),
            n => format!("{n} runs with a failure"),
        };
        let (done, times) = (self.done, self.times);
        match &self.state {
            RepeatState::Running => format!("Run {} of {times}, {failed} so far", done + 1),
            RepeatState::Finished => format!("Ran {done} times: {failed}"),
            RepeatState::Stopped(why) => {
                format!("Ended after {done} of {times} runs ({why}): {failed}")
            }
        }
    }
}

impl crate::Ide {
    /// Run `selection` of `project`'s tests `times` times. Nothing else may
    /// be repeating.
    pub fn repeat_tests(
        &mut self,
        project: &str,
        selection: TestSelection,
        times: usize,
    ) -> Result<(), String> {
        if !(2..=MAX_REPEATS).contains(&times) {
            return Err(format!("tests can run again 2 to {MAX_REPEATS} times"));
        }
        if (self.test_explorer.repeated.as_ref()).is_some_and(|r| r.state == RepeatState::Running) {
            return Err("tests are already running again and again; stop them first".into());
        }
        let run = self.run_quietly(project, selection.clone())?;
        self.test_explorer.repeated = Some(Repeated {
            project: project.to_owned(),
            selection,
            times,
            done: 0,
            failed: 0,
            state: RepeatState::Running,
            current: Some(run),
        });
        Ok(())
    }

    /// The tests that run several times, or last did.
    pub fn repeated_tests(&self) -> Option<&Repeated> {
        self.test_explorer.repeated.as_ref()
    }

    /// Stop the repeated runs, the one that goes on included.
    pub fn stop_repeated_tests(&mut self) {
        let Some(repeated) = &mut self.test_explorer.repeated else {
            return;
        };
        if repeated.state != RepeatState::Running {
            return;
        }
        repeated.state = RepeatState::Stopped("stopped".into());
        if let Some(run) = repeated.current.take() {
            self.cancel_test_run(run);
        }
        self.repeat_changed();
    }

    /// Start the next run once one has ended.
    pub(super) fn repeat_tick(&mut self) {
        let Some(repeated) = &self.test_explorer.repeated else {
            return;
        };
        if repeated.state != RepeatState::Running {
            return;
        }
        let run = repeated.current.and_then(|id| self.test_explorer.run(id));
        // `true` when a test failed.
        let ended = match run.map(|r| &r.state) {
            Some(TestRunState::Running) => return,
            Some(TestRunState::Finished) => match run.map(|r| (r.passed, r.failed + r.errored)) {
                None | Some((0, 0)) => Err("the run gave no result for these tests".to_owned()),
                Some((_, failed)) => Ok(failed > 0),
            },
            Some(TestRunState::Failed(why)) => Err(why.clone()),
            Some(TestRunState::Cancelled) | None => Err("a run was stopped".to_owned()),
        };
        let mut repeated = repeated.clone();
        repeated.current = None;
        match ended {
            Err(why) => repeated.state = RepeatState::Stopped(why),
            Ok(failed) => {
                repeated.done += 1;
                repeated.failed += usize::from(failed);
                if repeated.done >= repeated.times {
                    repeated.state = RepeatState::Finished;
                } else {
                    match self.run_quietly(&repeated.project, repeated.selection.clone()) {
                        Ok(run) => repeated.current = Some(run),
                        Err(why) => repeated.state = RepeatState::Stopped(why),
                    }
                }
            }
        }
        if repeated.state != RepeatState::Running {
            self.notify(NotificationSpec::new(
                NotificationLevel::Info,
                NotificationSource::Subsystem("tests"),
                "Repeated tests",
                repeated.text(),
            ));
        }
        self.test_explorer.repeated = Some(repeated);
        self.repeat_changed();
    }

    /// One of many runs: a notification for each would bury the others.
    fn run_quietly(
        &mut self,
        project: &str,
        selection: TestSelection,
    ) -> Result<TestRunId, String> {
        let run = self.run_tests(project, selection)?;
        if let Some(task) = self.test_explorer.run(run).and_then(|r| r.task) {
            self.quiet_task(task);
        }
        Ok(run)
    }

    fn repeat_changed(&mut self) {
        let parts = self.parts(std::time::Instant::now());
        let mut cx = parts.cx;
        cx.mark(Invalidation::Tests);
    }
}
