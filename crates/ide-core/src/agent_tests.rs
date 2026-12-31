//! Agent test runs (AG-013): an agent session runs the tests its charter
//! names, with or without coverage, reads their results as observed
//! evidence and cancels its own runs. Glue at the composition root: it
//! joins the agent sessions subsystem with the test explorer and coverage
//! subsystems through their existing entry points, so the person's test
//! runs, the task queue and the process supervisor stay what they are.
//!
//! What an agent can name is only data the core already has: a project's
//! id and test ids that discovery found in it. The provider builds the
//! command line from those, exactly as for the person; there are no
//! arguments, filters or environment in the request (spec section 11,
//! "free-form test arguments" prohibited).

use ide_contracts::CallContext;
use ide_contracts::wire::{AgentSessionId, ContractError, EvidenceId, OperationClass};
use ide_languages::testing::{TestRef, TestSelection};
use serde::Serialize;
use serde_json::json;

use crate::Ide;
use crate::access::{AccessClass, Privilege, Request, agent_refusal_error};
use crate::agent_sessions::{Acquire, AgentRefusal, OwnedResource};
use crate::debug::Holder;
use crate::test_explorer::{TestRunId, TestRunState};
use crate::trust::Permission;

/// Agent test runs running at once, over all agent sessions.
pub const MAX_LIVE_AGENT_TEST_RUNS: usize = 1;
/// Test ids one agent test run may name.
pub const MAX_AGENT_TEST_IDS: usize = 64;
/// Failing test names one result lists (the count is always given).
pub const MAX_REPORTED_FAILURES: usize = 32;

/// An agent session's test run, as its session keeps it.
#[derive(Debug, Clone)]
pub(crate) struct AgentTestRun {
    pub(crate) run: TestRunId,
    pub(crate) project: String,
    pub(crate) selection: TestSelection,
    pub(crate) coverage: bool,
    /// Proposals of this session the person had applied when the run
    /// started: the run is their verification.
    pub(crate) verifies: Vec<u64>,
    /// The evidence record of its results, once it finished and was read.
    pub(crate) evidence: Option<EvidenceId>,
}

/// Coverage of an agent test run, as the agent is told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentCoverage {
    pub state: String,
    pub lines: (u64, u64),
    pub branches: (u64, u64),
    pub functions: (u64, u64),
    pub files: usize,
}

/// An agent test run's results, as the agent is told. Counts and test
/// names only: no output, messages or details (they are program data the
/// person reads in the Tests view).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentTestReport {
    pub run: u64,
    pub project: String,
    /// `running`, `finished`, `cancelled` or `failed: <reason>`.
    pub state: String,
    pub passed: usize,
    pub failed: usize,
    pub errored: usize,
    pub skipped: usize,
    pub without_result: usize,
    /// Failing tests of the selection by their latest result, at most
    /// [`MAX_REPORTED_FAILURES`]; `failing_total` counts all of them.
    pub failing: Vec<String>,
    pub failing_total: usize,
    pub coverage: Option<AgentCoverage>,
    /// Applied proposals this run verifies.
    pub verifies: Vec<u64>,
    /// Why it verifies none, when some were applied.
    pub note: Option<String>,
    /// The approval asked for because what decides which code the tests'
    /// build runs is not what it was when the charter was approved.
    pub approval: Option<u64>,
    /// The observed-evidence record of the results, once finished.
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

fn state_label(state: &TestRunState) -> String {
    match state {
        TestRunState::Running => "running".into(),
        TestRunState::Finished => "finished".into(),
        TestRunState::Cancelled => "cancelled".into(),
        TestRunState::Failed(why) => format!("failed: {why}"),
    }
}

impl Ide {
    /// Run tests of `project` for the agent session `cx` is bound to:
    /// `tests` names discovered test or suite ids, or is empty for all of
    /// the project's tests. The charter must name the project, or each
    /// test or a suite above it. With `coverage`, the project's coverage
    /// setup runs them. Returns the test run id.
    pub fn agent_tests_run(
        &mut self,
        cx: &CallContext,
        project: &str,
        tests: &[String],
        coverage: bool,
    ) -> Result<u64, ContractError> {
        let session = bound_session(cx)?;
        let folder = self.project(project).map(|p| p.root.clone());
        let mut request = Request::new(AccessClass::Privileged(Privilege::Process))
            .agent_operation(OperationClass::TestsRun)
            .needs(Permission::WorkspaceExecution);
        if let Some(folder) = folder.as_deref() {
            request = request.at(folder);
        }
        self.agent_call(cx, request, "tests.run")?;
        if folder.is_none() {
            return Err(refused(format!("there is no project `{project}`")));
        }
        let selection = self.agent_test_selection(session, project, tests)?;
        self.agent_files_in_place()?;
        let live = self
            .test_explorer
            .runs()
            .iter()
            .filter(|r| {
                r.state == TestRunState::Running && matches!(r.holder, Holder::AgentSession(_))
            })
            .count();
        if live >= MAX_LIVE_AGENT_TEST_RUNS {
            return Err(refused(
                "an agent test run is already running; wait for it or cancel it",
            ));
        }
        self.with_agent_sessions(|a, _| a.acquire(session, Acquire::Launch))
            .unwrap_or(Err(AgentRefusal::NoSession))
            .map_err(|r| agent_refusal_error(&r))?;
        let verifies: Vec<u64> = self
            .agent_proposals(session)
            .into_iter()
            .map(|(_, proposal)| proposal)
            .filter(|p| self.proposals.was_applied(crate::proposals::ProposalId(*p)))
            .collect();
        let holder = Holder::AgentSession(session.0);
        let started = if coverage {
            self.run_tests_with_coverage_held(project, selection.clone(), holder)
                .and_then(|c| match self.coverage_run(c).map(|r| r.source) {
                    Some(crate::coverage::CoverageSource::Run { test_run, .. }) => Ok(test_run),
                    _ => Err("the coverage run has no test run".to_string()),
                })
        } else {
            self.run_tests_held(project, selection.clone(), holder)
        };
        let run = started.map_err(refused)?;
        let owned = self
            .with_agent_sessions(|a, _| a.own(session, OwnedResource::TestRun(run.0)))
            .unwrap_or(Err(AgentRefusal::NoSession));
        if let Err(refusal) = owned {
            // Not in the ledger means nothing would end it: stop it now.
            self.agent_stop_test_run(run);
            return Err(agent_refusal_error(&refusal));
        }
        self.with_agent_sessions(|a, _| {
            if let Some(o) = a.observe_state_mut(session) {
                o.test_runs.push(AgentTestRun {
                    run,
                    project: project.to_owned(),
                    selection,
                    coverage,
                    verifies,
                    evidence: None,
                });
            }
        });
        Ok(run.0)
    }

    /// The selection `tests` stands for, refused unless every id is a test
    /// or suite discovery found in `project` and the charter covers it.
    fn agent_test_selection(
        &self,
        session: AgentSessionId,
        project: &str,
        tests: &[String],
    ) -> Result<TestSelection, ContractError> {
        let chartered: Vec<String> = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.charter_of(session))
            .map(|c| c.tests().to_vec())
            .unwrap_or_default();
        let whole_project = chartered.iter().any(|t| t == project);
        if tests.is_empty() {
            return if whole_project {
                Ok(TestSelection::All)
            } else {
                Err(refused(format!(
                    "the charter does not name all tests of `{project}`; name chartered tests"
                )))
            };
        }
        if tests.len() > MAX_AGENT_TEST_IDS {
            return Err(refused(format!(
                "a test run names at most {MAX_AGENT_TEST_IDS} tests"
            )));
        }
        let mut refs: Vec<TestRef> = Vec::new();
        for id in tests {
            let Some(node) = self.test_explorer.node(project, id) else {
                return Err(refused(format!(
                    "`{id}` is not a test discovered in `{project}`"
                )));
            };
            if !whole_project && !self.agent_test_chartered(project, id, &chartered) {
                return Err(refused(format!("the test `{id}` is not in the charter")));
            }
            if !refs.iter().any(|r| &r.id == id) {
                refs.push(TestRef {
                    id: id.clone(),
                    kind: node.item.kind,
                });
            }
        }
        Ok(TestSelection::Items(refs))
    }

    /// Whether `id`, or a suite above it, is a chartered test id.
    fn agent_test_chartered(&self, project: &str, id: &str, chartered: &[String]) -> bool {
        let mut at = Some(id.to_owned());
        for _ in 0..64 {
            let Some(current) = at else {
                return false;
            };
            if chartered.contains(&current) {
                return true;
            }
            at = self
                .test_explorer
                .node(project, &current)
                .and_then(|n| n.item.parent.clone());
        }
        false
    }

    /// Whether `entry` names something a charter's tests can name: a
    /// project with a tests provider, or a test or suite discovery found.
    pub(crate) fn charter_test_known(&self, entry: &str) -> bool {
        if self.project(entry).is_some() && self.tests_provider_of(entry).is_some() {
            return true;
        }
        self.test_explorer
            .project_ids()
            .any(|p| self.test_explorer.node(p, entry).is_some())
    }

    /// The results of the agent session's own test run `run`. A finished
    /// run's results are recorded once as observed evidence (subsystem
    /// `tests`), linked to the applied proposals it verifies.
    pub fn agent_test_results(
        &mut self,
        cx: &CallContext,
        run: u64,
    ) -> Result<AgentTestReport, ContractError> {
        let session = bound_session(cx)?;
        let target = OwnedResource::TestRun(run);
        let folder = self
            .test_explorer
            .run(TestRunId(run))
            .and_then(|r| self.project(&r.project))
            .map(|p| p.root.clone());
        let mut request = Request::new(AccessClass::Query(ide_contracts::Sensitivity::Runtime))
            .agent_operation(OperationClass::TestsRun)
            .acting_on(&target);
        if let Some(folder) = folder.as_deref() {
            request = request.at(folder);
        }
        self.agent_call(cx, request, "tests.results")?;
        self.agent_test_report(session, run)
    }

    /// Whether `run` of `session` has settled: its tests finished and any
    /// coverage report step is read. A state read for waiting callers (no
    /// access check, no operation counted).
    pub fn agent_test_settled(&self, session: AgentSessionId, run: u64) -> bool {
        let Some(kept) = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.observe_state(session))
            .and_then(|o| o.test_runs.iter().find(|t| t.run.0 == run))
        else {
            // Unknown or no longer kept: the report says why at once.
            return true;
        };
        let Some(state) = self.test_explorer.run(kept.run) else {
            return true;
        };
        if state.state == TestRunState::Running
            || (state.task).is_some_and(|task| self.agent_tests_to_ask(session, task))
        {
            return false;
        }
        !kept
            .coverage
            .then(|| self.coverage_of_test_run(kept.run))
            .flatten()
            .and_then(|(id, _)| self.coverage_run(id))
            .is_some_and(|c| {
                let label = format!("{:?}", c.state).to_lowercase();
                label == "running" || label == "reading"
            })
    }

    /// The report of `run` for `session`, after the caller's admission
    /// (records the observation once it has settled).
    pub(crate) fn agent_test_report(
        &mut self,
        session: AgentSessionId,
        run: u64,
    ) -> Result<AgentTestReport, ContractError> {
        let kept = self
            .agent_sessions
            .as_ref()
            .and_then(|a| a.observe_state(session))
            .and_then(|o| o.test_runs.iter().find(|t| t.run.0 == run).cloned())
            .ok_or_else(|| refused(format!("test run {run} is not this session's")))?;
        let Some(state) = self.test_explorer.run(kept.run).cloned() else {
            return Err(refused(format!(
                "test run {run} is no longer kept; run it again"
            )));
        };
        let (failing, failing_total) = if state.state == TestRunState::Running {
            (Vec::new(), 0)
        } else {
            self.test_explorer
                .failing_in(&kept.project, &kept.selection, MAX_REPORTED_FAILURES)
        };
        let coverage = kept
            .coverage
            .then(|| self.coverage_of_test_run(kept.run))
            .flatten()
            .and_then(|(id, _)| self.coverage_run(id))
            .map(|c| AgentCoverage {
                state: format!("{:?}", c.state).to_lowercase(),
                lines: (c.totals.lines.covered, c.totals.lines.total),
                branches: (c.totals.branches.covered, c.totals.branches.total),
                functions: (c.totals.functions.covered, c.totals.functions.total),
                files: c.files,
            });
        // A run counts for a change only when it surely ran the changed
        // code (ADR 0118).
        let start = state.task.and_then(|task| self.agent_start(task));
        // What the person approved is not what was started: results of it are
        // no results of the approved run, whatever it still said.
        let other_start = start
            .as_ref()
            .is_some_and(|s| s.refused.is_some() || !s.raced.is_empty());
        let note = start
            .as_ref()
            .filter(|_| other_start || !kept.verifies.is_empty())
            .and_then(|start| {
                if start.refused.is_some() {
                    match &state.state {
                        TestRunState::Failed(why) => Some(why.clone()),
                        _ => None,
                    }
                } else if !start.builds {
                    Some("these tests run programs built earlier, so they say nothing about the applied proposals: the person has to build first".to_owned())
                } else if !(start.raced.is_empty() && start.changed.is_empty()) {
                    let changed = if start.changed.is_empty() {
                        &start.raced
                    } else {
                        &start.changed
                    };
                    Some(format!(
                        "what decides which code the build runs changed during the run ({}), so it verifies nothing",
                        changed.join(", ")
                    ))
                } else {
                    None
                }
            });
        // Applied in the editor is not yet in the files the tests ran on.
        let in_place = state
            .task
            .map(|t| self.task_in_place(t))
            .unwrap_or_default();
        let (verifies, missing): (Vec<u64>, Vec<u64>) = if note.is_some() {
            (Vec::new(), Vec::new())
        } else {
            kept.verifies.iter().partition(|p| in_place.contains(p))
        };
        let note = note.or_else(|| {
            (state.state != TestRunState::Running && !missing.is_empty()).then(|| {
                let ids: Vec<String> = missing.iter().map(u64::to_string).collect();
                format!(
                    "the files on disk did not hold applied proposal {} as it was applied (not saved, undone, or changed since, also by a later proposal), so this run says nothing about it",
                    ids.join(", ")
                )
            })
        });
        let mut report = AgentTestReport {
            run,
            project: kept.project.clone(),
            state: if other_start && state.state != TestRunState::Running {
                "changed".to_owned()
            } else {
                state_label(&state.state)
            },
            passed: state.passed,
            failed: state.failed,
            errored: state.errored,
            skipped: state.skipped,
            without_result: state.without_result,
            failing,
            failing_total,
            coverage,
            verifies,
            note,
            approval: start
                .is_some_and(|s| s.refused.is_some())
                .then(|| self.agent_tests_approval(session, &kept.project))
                .flatten(),
            evidence: kept.evidence,
        };
        // Coverage is read after its tests: record once it is settled too.
        let coverage_settled = report
            .coverage
            .as_ref()
            .is_none_or(|c| c.state != "running" && c.state != "reading");
        if state.state != TestRunState::Running && coverage_settled && kept.evidence.is_none() {
            let value = serde_json::to_value(&report).unwrap_or(serde_json::Value::Null);
            let verifies = if report.verifies.is_empty() {
                String::new()
            } else {
                let ids: Vec<String> = report.verifies.iter().map(u64::to_string).collect();
                format!("; verifies applied proposal {}", ids.join(", "))
            };
            let summary = format!(
                "test run {run} of {}: {}, {} passed, {} failed, {} errored, {} skipped{verifies}",
                crate::roots::local_project_id(&kept.project),
                report.state,
                report.passed,
                report.failed,
                report.errored,
                report.skipped,
            );
            let id = self.record_test_observation(session, run, &summary, &value);
            report.evidence = id;
            self.with_agent_sessions(|a, _| {
                if let Some(t) = a
                    .observe_state_mut(session)
                    .and_then(|o| o.test_runs.iter_mut().find(|t| t.run.0 == run))
                {
                    t.evidence = id;
                }
            });
        }
        Ok(report)
    }

    /// Cancel the agent session's own test run `run` (and its coverage
    /// report step). The person's runs are refused: the session does not
    /// own them.
    pub fn agent_tests_cancel(&mut self, cx: &CallContext, run: u64) -> Result<(), ContractError> {
        let session = bound_session(cx)?;
        let target = OwnedResource::TestRun(run);
        let folder = self
            .test_explorer
            .run(TestRunId(run))
            .and_then(|r| self.project(&r.project))
            .map(|p| p.root.clone());
        let mut request = Request::new(AccessClass::Privileged(Privilege::Process))
            .agent_operation(OperationClass::TestsRun)
            .acting_on(&target);
        if let Some(folder) = folder.as_deref() {
            request = request.at(folder);
        }
        self.agent_call(cx, request, "tests.cancel")?;
        let held = self
            .test_explorer
            .run(TestRunId(run))
            .is_some_and(|r| r.holder == Holder::AgentSession(session.0));
        if !held {
            return Err(refused(format!("test run {run} is not this session's")));
        }
        self.agent_stop_test_run(TestRunId(run));
        Ok(())
    }

    /// Stop test run `run` and its coverage report step, if running.
    /// True when anything was asked to stop.
    pub(crate) fn agent_stop_test_run(&mut self, run: TestRunId) -> bool {
        let mut stopped = false;
        if self
            .test_explorer
            .run(run)
            .is_some_and(|r| r.state == TestRunState::Running)
        {
            self.cancel_test_run(run);
            stopped = true;
        }
        if let Some((_, Some(report))) = self.coverage_of_test_run(run) {
            self.cancel_task(report);
            stopped = true;
        }
        stopped
    }

    /// Cleanup's and take-over's line for an agent test run: a running run
    /// (or its coverage report step) is stopped; a finished one's results
    /// stay in the Tests view. Only a run the session holds is touched.
    pub(crate) fn agent_end_test_run(&mut self, session: AgentSessionId, run: u64) -> String {
        let id = TestRunId(run);
        let held = self
            .test_explorer
            .run(id)
            .is_some_and(|r| r.holder == Holder::AgentSession(session.0));
        if !held {
            return format!("test run {run}: had ended");
        }
        let line = if self.agent_stop_test_run(id) {
            format!("test run {run}: stopped")
        } else {
            format!("test run {run}: finished; its results stay in Tests")
        };
        self.test_explorer.set_holder(id, Holder::Person);
        line
    }
}

/// The JSON an agent gets for a started run.
pub(crate) fn started_json(run: u64) -> serde_json::Value {
    json!({ "run": run, "note": "read sorite.tests_results for its results once it finished" })
}
