//! AG-009: evidence, prediction comparison and diagnosis for agents
//! (ADR 0077, specification sections 6.6 and 6.8). Reads are observed
//! records; Sorite's prediction for the agent's stop is a predicted
//! record, computed without touching the person's view; the core compares
//! a prediction with a later stop; a diagnosis is hypotheses citing
//! evidence, resolved again on every read (a resume makes a stop's
//! observations stale); a proposal carries the diagnosis and the agent
//! cannot apply it; test runs stay outside agent sessions until AG-013.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[allow(unused_imports)]
use StopCause as _;
use ide_contracts::wire::{
    AgentSessionId, CharterBudgets, CharterRequest, Citation, EvidenceId, Support,
};
use ide_core::access::{AgentBinding, CallContext, Caller, CancelToken, ContractError, Deadline};
use ide_core::agent_debug::{AgentBreakpointRequest, BreakpointAt, StopCause};
use ide_core::agent_evidence::ClaimRequest;
use ide_core::agent_observe::{Observation, ObserveRequest};
use ide_core::agent_sessions::RouteBinding;
use ide_core::config::ConfigPaths;
use ide_core::debug::{DebugTarget, Resume, SessionState};
use ide_core::languages::LanguageId;
use ide_core::languages::predict::{
    IntType, PredictEnd, PredictInput, PredictItem, PredictKind, PredictResult, Value as PValue,
};
use ide_core::languages::provider::{
    AdapterTransport, CancelToken as ProviderCancel, DebugConfig, DebugRequest, Invocation,
    LanguageProvider, LaunchPlan, ProjectDescriptor, ProjectTarget, ProviderError, ProviderId,
    ProviderRole, TargetKind, TaskDescriptor, TaskPlan, WorkspaceSnapshot,
};
use ide_core::run_sessions::RunMode;
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
use ide_core::{Ide, IdeOptions, ProjectsState};
use serde_json::{Value, json};

fn built(package: &str, bin: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("{bin}{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", package, "--bin", bin])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// How the fake debugger is started: extra arguments and the transport.
#[derive(Debug, Default)]
struct AdapterMode {
    args: Vec<String>,
    server: bool,
    /// `adapterID` (default `fake`) and version.
    adapter_id: Option<String>,
    version: Option<String>,
}

/// Language `apia`: one project marked by `apia.proj`, debugged by the
/// fake adapter, which "runs" the program text line by line.
#[derive(Debug)]
struct FakeLang {
    id: ProviderId,
    dap: PathBuf,
    mode: Arc<Mutex<AdapterMode>>,
    predict: Arc<Mutex<PredictMode>>,
}

#[derive(Debug, Default)]
struct PredictMode {
    wrong_at: Option<u32>,
    unknown_at: Option<u32>,
}

impl LanguageProvider for FakeLang {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[
            ProviderRole::Project,
            ProviderRole::Debug,
            ProviderRole::Prediction,
        ]
    }
    fn prediction_value(&self, _: &str, ty: Option<&str>, value: &str) -> Result<PValue, String> {
        match ty {
            Some("int") => value
                .parse()
                .map(|v| PValue::Int {
                    value: v,
                    ty: IntType::Unbounded,
                })
                .map_err(|_| "not a number".into()),
            _ => Err("not analysed".into()),
        }
    }
    /// The fake program sets `line` to the next line number: predicted
    /// for the paused statement and the next one, plus `ghost` (never a
    /// local). `wrong_at` predicts 99 at that line instead; `unknown_at`
    /// stops deciding there.
    fn predict(
        &self,
        input: &PredictInput,
        _: &ProviderCancel,
    ) -> Result<PredictResult, ProviderError> {
        let p = self.predict.lock().unwrap();
        let l = input.line;
        let mut items = Vec::new();
        for at in [l, l + 1] {
            if p.unknown_at == Some(at) {
                items.push(PredictItem {
                    line: at,
                    range: 0..0,
                    kind: PredictKind::Unknown("a call".into()),
                });
                continue;
            }
            let value = if p.wrong_at == Some(at) { 99 } else { at + 1 };
            items.push(PredictItem {
                line: at,
                range: 0..0,
                kind: PredictKind::Assigned {
                    name: "line".into(),
                    value: value.to_string(),
                },
            });
        }
        items.push(PredictItem {
            line: l,
            range: 0..0,
            kind: PredictKind::Assigned {
                name: "ghost".into(),
                value: "1".into(),
            },
        });
        Ok(PredictResult {
            items,
            path: vec![l, l + 1, l + 2],
            end: PredictEnd::EndOfCode { line: l + 2 },
            evidence: Vec::new(),
            assumptions: Vec::new(),
            truncated: false,
        })
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        _: &ProviderCancel,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        Ok(snapshot
            .files()
            .filter(|e| e.file_name() == "apia.proj")
            .map(|e| ProjectDescriptor {
                id: format!("{}#{}", self.id, e.folder()),
                provider: self.id.clone(),
                root: snapshot.absolute(e.folder()),
                language: LanguageId::new("apia"),
                model: Default::default(),
                toolchain: None,
                targets: vec![ProjectTarget {
                    name: "app".into(),
                    kind: TargetKind::Package,
                    package: None,
                    ..Default::default()
                }],
            })
            .collect())
    }
    fn tasks(&self, _: &ProjectDescriptor) -> Result<Vec<TaskDescriptor>, ProviderError> {
        Ok(Vec::new())
    }
    fn resolve_task(
        &self,
        _: &ProjectDescriptor,
        _: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        Err(ProviderError::Unsupported {
            provider: self.id.clone(),
            role: "tasks",
        })
    }
    fn debug_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        let DebugRequest::Launch { program, args } = &config.request else {
            return Err(ProviderError::Unsupported {
                provider: self.id.clone(),
                role: "attach",
            });
        };
        let cwd = program.parent().unwrap().to_path_buf();
        let mode = self.mode.lock().unwrap();
        Ok(LaunchPlan {
            adapter: Invocation {
                program: self.dap.clone(),
                args: mode.args.clone(),
                cwd: cwd.clone(),
                env: BTreeMap::new(),
            },
            adapter_id: mode.adapter_id.clone().unwrap_or_else(|| "fake".into()),
            adapter_version: mode.version.clone(),
            request: config.request.clone(),
            arguments: serde_json::json!({ "program": program, "args": args, "cwd": cwd }),
            cwd,
            locals_without_side_effects: false,
            transport: if mode.server {
                AdapterTransport::Server
            } else {
                AdapterTransport::Stdio
            },
        })
    }
}

const MANIFEST: &str = "manifest_version = 2\nid = \"test.apia\"\nname = \"apia\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
     [[contributes.languages]]\nid = \"apia\"\nname = \"apia\"\nextensions = [\"apia\"]\n\
     providers = { project = \"test.apia/p\", debug = \"test.apia/p\", prediction = \"test.apia/p\" }\n";

/// Lines: 2 and 4 are the person's (2 conditional), 5 is `fn work`.
const PROGRAM: &str = "a = 1\nb = 2\nc = 3\nd = 4\nfn work\nprint(d)\n";

struct Fixture {
    _dir: tempfile::TempDir,
    program: PathBuf,
    predict: Arc<Mutex<PredictMode>>,
    ide: Ide,
}

fn fixture() -> Fixture {
    ide_core::containment::use_test_supervisor();
    // Windows: agent-held trees need the suspended start (E-02, test
    // builds only until it is approved).
    #[cfg(windows)]
    ide_process::set_suspended_spawner(Some(ide_sys_job::spawn_suspended));
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(root.join("api")).unwrap();
    fs::write(root.join("api/apia.proj"), "").unwrap();
    let program = root.join("api").join("script.apia");
    fs::write(&program, PROGRAM).unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = true\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n",
    )
    .unwrap();
    let mode = Arc::new(Mutex::new(AdapterMode::default()));
    let predict = Arc::new(Mutex::new(PredictMode::default()));
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.credentials = ide_core::credentials::CredentialChoice::Store(Arc::new(
        ide_core::credentials::MemoryStore::default(),
    ));
    options.extra_extensions = vec![MANIFEST.to_owned()];
    options.providers = vec![Arc::new(FakeLang {
        id: ProviderId::parse("test.apia/p").unwrap(),
        dap: built("ide-debug", "ide-fake-dap"),
        mode: mode.clone(),
        predict: predict.clone(),
    }) as Arc<dyn LanguageProvider>];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let project = match ide.projects() {
        ProjectsState::Ready(report) => report.projects[0].id.clone(),
        _ => unreachable!(),
    };
    for (id, args) in [("script", vec!["one".to_owned()]), ("other", Vec::new())] {
        let mut c = RunConfiguration::new(id, id, RunKind::Launch);
        c.project = Some(project.clone());
        c.program = Some("api/script.apia".into());
        c.args = args;
        ide.save_run_configuration(c, Scope::Private, None).unwrap();
    }
    Fixture {
        _dir: dir,
        program,
        predict,
        ide,
    }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
}

const RUN: u64 = 7;

fn route() -> RouteBinding {
    RouteBinding {
        provider: "p".into(),
        model: "m".into(),
        endpoint: "http://127.0.0.1:9/v1".into(),
    }
}

/// Approve a charter for the open folder, `script` and the two AG-007
/// classes.
fn approve(ide: &mut Ide, budgets: Option<CharterBudgets>) -> CallContext {
    approve_for(ide, RUN, budgets)
}

fn approve_for(ide: &mut Ide, run: u64, budgets: Option<CharterBudgets>) -> CallContext {
    let request = CharterRequest {
        roots: ide
            .roots()
            .iter()
            .map(|w| ide_contracts::wire::RootId(w.id().0))
            .collect(),
        configurations: vec!["script".into()],
        tests: Vec::new(),
        classes: [
            "debug.launch",
            "debug.breakpoints",
            "debug.execution",
            "debug.observe",
            "debug.observe.user",
            "debug.disassembly",
            "debug.terminate",
            "prediction.compare",
        ]
        .map(String::from)
        .to_vec(),
        budgets,
        purpose: "find the bug".into(),
    };
    let draft = ide.agent_charter_draft(run, route(), &request).unwrap();
    let session = ide.approve_agent_charter(draft).unwrap();
    let binding = AgentBinding {
        session,
        generation: ide.agent_session(session).unwrap().generation,
    };
    CallContext::new(
        Caller::Agent {
            run,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
    .in_agent_session(binding)
    .with_route_endpoint("http://127.0.0.1:9/v1")
}

fn reason<T: std::fmt::Debug>(result: Result<T, ContractError>) -> String {
    match result {
        Ok(ok) => panic!("allowed: {ok:?}"),
        Err(ContractError::Denied { reason, .. }) => reason,
        Err(other) => format!("{other:?}"),
    }
}

fn at_line(f: &Fixture, line: u32) -> AgentBreakpointRequest {
    AgentBreakpointRequest {
        at: Some(BreakpointAt::Source {
            path: f.program.clone(),
            line,
        }),
        ..Default::default()
    }
}

fn line_of(ide: &Ide, id: u64) -> Option<u32> {
    let session = ide.debug_session_by_id(id)?;
    if *session.state() != SessionState::Stopped {
        return None;
    }
    session.frames().first().map(|f| f.line)
}

fn binding(cx: &CallContext) -> AgentBinding {
    cx.agent_session().unwrap()
}

/// The agent's debug session, stopped at its breakpoint on line 3.
fn stop_of(ide: &Ide, id: u64) -> u64 {
    ide.debug_session_by_id(id).unwrap().suspend_generation()
}

fn thread_of(ide: &Ide, id: u64) -> i64 {
    ide.debug_session_by_id(id)
        .unwrap()
        .stop_info()
        .and_then(|s| s.thread)
        .unwrap()
}

fn here(ide: &Ide, id: u64) -> DebugTarget {
    DebugTarget::session(id)
        .thread(thread_of(ide, id))
        .at_stop(stop_of(ide, id))
}

/// Ask until complete (each ask is counted).
fn until_complete(
    f: &mut Fixture,
    mut ask: impl FnMut(&mut Ide) -> Result<Observation, ContractError>,
) -> Observation {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let got = ask(&mut f.ide).unwrap();
        if got.complete {
            return got;
        }
        assert!(Instant::now() < deadline, "never complete");
        for _ in 0..10 {
            f.ide.poll(Instant::now());
            f.ide.wait_for_background(Duration::from_millis(5));
        }
    }
}

/// The agent at line 2 (its own breakpoint), with the prediction made
/// there.
fn predicted_at_2(f: &mut Fixture, cx: &CallContext) -> (u64, EvidenceId) {
    f.ide.agent_set_breakpoint(cx, at_line(f, 2)).unwrap();
    let id = f.ide.agent_debug_launch(cx, "script").unwrap();
    wait(&mut f.ide, "the agent's stop", |ide| {
        line_of(ide, id) == Some(2)
    });
    let stop = stop_of(&f.ide, id);
    let got = until_complete(f, |ide| ide.agent_predict(cx, id, stop));
    assert_eq!(got.value["line"], 2, "{}", got.value);
    assert_eq!(got.value["lines"], json!([2, 3, 4]));
    let evidence = EvidenceId(got.value["evidence"].as_u64().unwrap());
    (id, evidence)
}

fn step(f: &mut Fixture, cx: &CallContext, id: u64, to: u32) -> u64 {
    let at = here(&f.ide, id);
    f.ide.agent_resume(cx, at, Resume::StepOver).unwrap();
    wait(&mut f.ide, "the step", |ide| line_of(ide, id) == Some(to));
    stop_of(&f.ide, id)
}

fn compare(f: &mut Fixture, cx: &CallContext, id: u64, p: EvidenceId) -> Value {
    let stop = stop_of(&f.ide, id);
    until_complete(f, |ide| ide.agent_compare(cx, id, p, stop)).value
}

fn outcome<'a>(cmp: &'a Value, name: &str) -> &'a Value {
    cmp["variables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == name)
        .unwrap_or_else(|| panic!("{name} in {cmp}"))
}

fn kinds(ide: &Ide, session: AgentSessionId) -> Vec<(u64, &'static str)> {
    ide.agent_evidence(session)
        .0
        .into_iter()
        .map(|r| (r.id.0, r.kind.role()))
        .collect()
}

#[test]
fn the_core_compares_a_prediction_with_what_ran() {
    let mut f = fixture();
    f.predict.lock().unwrap().wrong_at = Some(3);
    let cx = approve(&mut f.ide, None);
    let (id, p) = predicted_at_2(&mut f, &cx);
    // The person's view never shows the agent's prediction.
    assert_eq!(
        *f.ide.prediction(),
        ide_core::prediction::PredictionView::Hidden
    );
    // At the same stop nothing has run yet.
    let same = compare(&mut f, &cx, id, p);
    assert_eq!(outcome(&same, "line")["outcome"], "predictedUnknown");
    // Line 2 ran: `line` is 3, as predicted; `ghost` is no local.
    step(&mut f, &cx, id, 3);
    let cmp = compare(&mut f, &cx, id, p);
    assert_eq!(outcome(&cmp, "line")["outcome"], "agrees", "{cmp}");
    assert_eq!(outcome(&cmp, "line")["value"], "3");
    assert_eq!(outcome(&cmp, "ghost")["outcome"], "notObserved");
    // Line 3 ran too: predicted 99, observed 4.
    step(&mut f, &cx, id, 4);
    let cmp = compare(&mut f, &cx, id, p);
    let line = outcome(&cmp, "line");
    assert_eq!(line["outcome"], "differs", "{cmp}");
    assert_eq!(
        (&line["predicted"], &line["observed"]),
        (&json!("99"), &json!("4"))
    );
    // The comparison is an observed record; the prediction a predicted one.
    let session = binding(&cx).session;
    let roles = kinds(&f.ide, session);
    assert!(roles.contains(&(p.0, "predicted")));
    let cmp_id = cmp["evidence"].as_u64().unwrap();
    assert!(roles.contains(&(cmp_id, "observed")));
    // Past the predicted path: undecided, not "differs".
    step(&mut f, &cx, id, 5);
    let cmp = compare(&mut f, &cx, id, p);
    assert_eq!(
        outcome(&cmp, "line")["outcome"],
        "predictedUnknown",
        "{cmp}"
    );
}

#[test]
fn an_undecided_statement_leaves_what_follows_undecided() {
    let mut f = fixture();
    f.predict.lock().unwrap().unknown_at = Some(2);
    let cx = approve(&mut f.ide, None);
    let (id, p) = predicted_at_2(&mut f, &cx);
    step(&mut f, &cx, id, 3);
    step(&mut f, &cx, id, 4);
    let cmp = compare(&mut f, &cx, id, p);
    let line = outcome(&cmp, "line");
    assert_eq!(line["outcome"], "predictedUnknown", "{cmp}");
    assert!(line["reason"].as_str().unwrap().contains("line 2"), "{cmp}");
}

#[test]
fn a_hypothesis_is_never_stored_or_reported_as_observed() {
    let mut f = fixture();
    let cx = approve(&mut f.ide, None);
    let session = binding(&cx).session;
    let (id, p) = predicted_at_2(&mut f, &cx);
    let threads = read_threads(&mut f, &cx, id);
    let report = f
        .ide
        .agent_diagnose(
            &cx,
            vec![
                claim("the prediction says line becomes 3", &[p]),
                claim("thread list seen", &[threads]),
                claim("no citation", &[]),
                claim("cites nothing real", &[EvidenceId(9999)]),
            ],
        )
        .unwrap();
    let support: Vec<&str> = report
        .claims
        .iter()
        .map(|c| match &c.support {
            Support::Supported => "supported",
            Support::PredictionOnly => "prediction",
            Support::Unsupported { .. } => "unsupported",
        })
        .collect();
    assert_eq!(
        support,
        ["prediction", "supported", "unsupported", "unsupported"]
    );
    // Each claim is a hypothesis record, whatever it agrees with.
    let roles = kinds(&f.ide, session);
    for c in &report.claims {
        assert!(roles.contains(&(c.hypothesis.0, "hypothesis")), "{roles:?}");
    }
    // Citing a hypothesis supports nothing.
    let again = f
        .ide
        .agent_diagnose(&cx, vec![claim("as said", &[report.claims[1].hypothesis])])
        .unwrap();
    assert!(matches!(
        again.claims[0].support,
        Support::Unsupported { .. }
    ));
    // Bounds.
    let long = "x".repeat(1025);
    assert!(f.ide.agent_diagnose(&cx, vec![claim(&long, &[p])]).is_err());
    assert!(f.ide.agent_diagnose(&cx, Vec::new()).is_err());
    let many: Vec<ClaimRequest> = (0..17).map(|_| claim("c", &[p])).collect();
    assert!(f.ide.agent_diagnose(&cx, many).is_err());
}

fn claim(text: &str, cites: &[EvidenceId]) -> ClaimRequest {
    ClaimRequest {
        claim: text.into(),
        cites: cites.to_vec(),
    }
}

fn read_threads(f: &mut Fixture, cx: &CallContext, id: u64) -> EvidenceId {
    let got = until_complete(f, |ide| {
        ide.agent_observe(cx, ObserveRequest::Threads { session: id })
    });
    EvidenceId(got.value["evidence"].as_u64().unwrap())
}

#[test]
fn stale_evidence_after_resume_is_marked_stale() {
    let mut f = fixture();
    let cx = approve(&mut f.ide, None);
    let session = binding(&cx).session;
    let (id, _) = predicted_at_2(&mut f, &cx);
    let seen = read_threads(&mut f, &cx, id);
    let report = f
        .ide
        .agent_diagnose(&cx, vec![claim("seen at line 2", &[seen])])
        .unwrap();
    assert_eq!(report.claims[0].support, Support::Supported);
    step(&mut f, &cx, id, 3);
    let now = f.ide.agent_diagnosis(session, report.id).unwrap();
    assert_eq!(now.claims[0].citations, [Citation::Stale { id: seen }]);
    assert!(matches!(
        &now.claims[0].support,
        Support::Unsupported { reason } if reason.contains("stale")
    ));
}

#[test]
fn a_proposal_carries_the_diagnosis_and_the_agent_cannot_apply_it() {
    let mut f = fixture();
    let cx = approve(&mut f.ide, None);
    let session = binding(&cx).session;
    let (id, p) = predicted_at_2(&mut f, &cx);
    let seen = read_threads(&mut f, &cx, id);
    let report = f
        .ide
        .agent_diagnose(
            &cx,
            vec![
                claim("line advances by one", &[seen]),
                claim("probably fine", &[p]),
            ],
        )
        .unwrap();
    let root = ide_contracts::wire::RootId(f.ide.roots()[0].id().0);
    let proposal = ide_contracts::wire::Proposal {
        title: "Add a folder".into(),
        source: ide_contracts::wire::CallerRecord::User,
        explanation: "a fix".into(),
        evidence: vec!["the agent's own note".into()],
        changes: vec![ide_contracts::wire::Change::CreateFolder {
            path: ide_contracts::wire::WorkspacePath {
                root,
                path: ide_contracts::wire::RelPath::parse("fix").unwrap(),
            },
        }],
    };
    let pid = f
        .ide
        .agent_propose(&cx, proposal, report.id, Instant::now())
        .unwrap();
    let pending = f
        .ide
        .pending_proposals()
        .iter()
        .find(|q| q.id == pid)
        .unwrap()
        .clone();
    let evidence = &pending.proposal.evidence;
    assert_eq!(
        evidence[0],
        "Agent hypothesis (supported by current observations): line advances by one"
    );
    assert_eq!(
        evidence[1],
        "Agent hypothesis (supported by a prediction only): probably fine"
    );
    assert_eq!(evidence[2], "the agent's own note");
    assert_eq!(
        f.ide.agent_diagnosis(session, report.id).unwrap().proposal,
        Some(pid.0)
    );
    // The agent cannot apply it.
    let (files, ops) = f.ide.review_proposal(pid).unwrap();
    let err = f
        .ide
        .approve_proposal(&cx, pid, &|_, _| true, &files, &ops, Instant::now())
        .unwrap_err();
    assert!(matches!(err.error, ContractError::Denied { .. }), "{err:?}");
    let root = f.program.parent().unwrap().parent().unwrap();
    assert!(!root.join("fix").exists());
}

#[test]
fn prediction_is_refused_outside_the_charter_and_test_runs_stay_out() {
    let mut f = fixture();
    // A charter without prediction.compare.
    let request = CharterRequest {
        roots: f
            .ide
            .roots()
            .iter()
            .map(|w| ide_contracts::wire::RootId(w.id().0))
            .collect(),
        configurations: vec!["script".into()],
        tests: vec!["api#all".into()],
        classes: ["debug.launch", "debug.breakpoints", "tests.run"]
            .map(String::from)
            .to_vec(),
        budgets: None,
        purpose: "p".into(),
    };
    let draft = f.ide.agent_charter_draft(RUN, route(), &request).unwrap();
    let session = f.ide.approve_agent_charter(draft).unwrap();
    let cx = cx_for(&f.ide, session);
    f.ide.agent_set_breakpoint(&cx, at_line(&f, 2)).unwrap();
    let id = f.ide.agent_debug_launch(&cx, "script").unwrap();
    wait(&mut f.ide, "the stop", |ide| line_of(ide, id) == Some(2));
    let stop = stop_of(&f.ide, id);
    let why = reason(f.ide.agent_predict(&cx, id, stop));
    assert!(why.contains("does not allow prediction.compare"), "{why}");
    // tests.run: denied by the access policy in every build until AG-013.
    let why = reason(
        f.ide.agent_call(
            &cx,
            ide_core::access::Request::new(ide_core::access::AccessClass::Privileged(
                ide_core::access::Privilege::DebuggerControl,
            ))
            .agent_operation(ide_contracts::wire::OperationClass::TestsRun),
            "tests.run",
        ),
    );
    assert!(why.contains("tests.run"), "{why}");
}

#[test]
fn the_persons_session_is_never_predicted_for_an_agent() {
    let mut f = fixture();
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    let run = f
        .ide
        .start_run_configuration("other", RunMode::Debug)
        .unwrap();
    let person = f.ide.run_session(&run).unwrap().components[0]
        .debug
        .unwrap();
    wait(&mut f.ide, "the person's stop", |ide| {
        line_of(ide, person) == Some(2)
    });
    let cx = approve(&mut f.ide, None);
    f.ide
        .grant_agent_observe(binding(&cx).session, person)
        .unwrap();
    let stop = stop_of(&f.ide, person);
    let why = reason(f.ide.agent_predict(&cx, person, stop));
    assert!(why.contains("does not own"), "{why}");
}

fn cx_for(ide: &Ide, session: AgentSessionId) -> CallContext {
    CallContext::new(
        Caller::Agent {
            run: RUN,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
    .in_agent_session(AgentBinding {
        session,
        generation: ide.agent_session(session).unwrap().generation,
    })
    .with_route_endpoint("http://127.0.0.1:9/v1")
}

#[test]
fn the_fix_tool_carries_the_diagnosis_into_the_review() {
    use ide_core::ai_tools::{AgentTools, ToolSession};
    let mut f = fixture();
    let mut tools = AgentTools::new("p/m");
    let cx = approve_for(&mut f.ide, tools.run(), None);
    let (id, p) = predicted_at_2(&mut f, &cx);
    let seen = read_threads(&mut f, &cx, id);
    tools.bind_agent_session(Some(binding(&cx)));
    tools.set_endpoint(&route().endpoint);
    let registry = f.ide.tool_registry();
    let mut start = |ide: &mut Ide, tool: &str, args: Value, call: u64| {
        let def = registry
            .tools()
            .iter()
            .find(|d| d.id == tool)
            .unwrap()
            .clone();
        let input = ide_ai::tools::check_call(&def, &args).unwrap();
        let mut s = ToolSession {
            ide,
            tools: &mut tools,
        };
        ide_ai::tools::ToolHost::start_tool(&mut s, call, &input, &def.limits, None)
    };
    let diagnosed = match start(
        &mut f.ide,
        "sorite.diagnose",
        json!({ "claims": [
            { "claim": "seen", "cites": [seen.0] },
            { "claim": "guessed", "cites": [p.0] }
        ] }),
        1,
    )
    .unwrap()
    {
        ide_ai::tools::ToolStart::Done(out) => serde_json::from_str::<Value>(&out.content).unwrap(),
        ide_ai::tools::ToolStart::Pending => panic!("pending"),
    };
    assert_eq!(diagnosed["claims"][0]["support"], "supported");
    assert_eq!(diagnosed["claims"][1]["support"], "predictionOnly");
    let diagnosis = diagnosed["id"].as_u64().unwrap();
    let started = start(
        &mut f.ide,
        "sorite.propose_fix",
        json!({
            "diagnosis": diagnosis,
            "explanation": "add a note",
            "new_files": [{ "path": "api/note.txt", "text": "x\n" }]
        }),
        2,
    )
    .unwrap();
    assert!(matches!(started, ide_ai::tools::ToolStart::Pending));
    let (_, proposal) = tools.proposal_for_review().unwrap();
    assert_eq!(
        proposal.evidence[..2],
        [
            "Agent hypothesis (supported by current observations): seen".to_owned(),
            "Agent hypothesis (supported by a prediction only): guessed".to_owned(),
        ]
    );
    let root = f.program.parent().unwrap();
    assert!(!root.join("note.txt").exists(), "nothing applied");
}
