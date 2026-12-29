//! Agentic debugging in a product build (owner decision 2026-12-22).
//!
//! `ide-core` is linked here without its `testing` feature, exactly as the
//! released application links it: no test adapter, no test policies, no
//! test hooks. The checks show that agentic debugging is available only on
//! Linux and Windows, only with an adapter, version and protocol request
//! the verified table names, never for an unauthorised operation, and
//! never while AI is off. With `SORITE_AGENT_PRODUCT_REAL=1` an agent
//! session also debugs a real C program with the platform's verified
//! lldb-dap (CI: debug acceptance on Linux, real tools on Windows).
//!
//! A plain `main` (no test harness): the same executable is the agent
//! process supervisor when started with `--process-supervisor`, as the
//! application is (ADR 0102). Prints `product checks: N passed` at the end;
//! CI requires that line.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_contracts::wire::{CharterRequest, OperationClass};
use ide_core::access::{
    AGENT_DEBUG_AVAILABLE, AGENT_DEBUG_PLATFORM, AGENT_TEST_BUILD, AgentBinding, CallContext,
    Caller, CancelToken, ContractError, Deadline, agent_class_allowed,
};
use ide_core::agent_builds::{AgentBuildStart, BuildApprovalState};
use ide_core::agent_debug_tools::AGENT_TOOLS;
use ide_core::agent_observe::{adapter_policies, verified_adapter};
use ide_core::agent_sessions::RouteBinding;
use ide_core::ai_session::StartRefusal;
use ide_core::ai_workbench::{ActivationCause, RunFiles};
use ide_core::build_records::ProgramState;
use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::provider::{
    AdapterTransport, CancelToken as ProviderCancel, DebugConfig, DebugRequest, Invocation,
    LanguageProvider, LaunchPlan, ProjectDescriptor, ProjectTarget, ProviderError, ProviderId,
    ProviderRole, TargetKind, TaskDescriptor, TaskPlan, WorkspaceSnapshot,
};
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
use ide_core::{Ide, IdeOptions, ProjectsState};

/// The classes of the packages that have landed.
const LANDED: &[OperationClass] = &[
    OperationClass::DebugObserve,
    OperationClass::DebugObserveUser,
    OperationClass::DebugLaunch,
    OperationClass::DebugBreakpoints,
    OperationClass::DebugExecution,
    OperationClass::DebugDisassembly,
    OperationClass::DebugTerminate,
    OperationClass::PredictionCompare,
    OperationClass::TestsRun,
    OperationClass::ProfileCapture,
    OperationClass::ArtifactsInspect,
    OperationClass::HttpSend,
    OperationClass::BuildRun,
];

/// Protocol requests no agent policy may ever allow: evaluation, attach,
/// memory, runtime modification and the like (ADR 0077, separately gated).
const NEVER: &[&str] = &[
    "evaluate",
    "setExpression",
    "setVariable",
    "completions",
    "attach",
    "readMemory",
    "writeMemory",
    "restartFrame",
    "goto",
    "stepBack",
    "reverseContinue",
    "runInTerminal",
    "startDebugging",
    "source",
    "modules",
    "loadedSources",
];

fn main() -> std::process::ExitCode {
    #[cfg(unix)]
    {
        let mut argv = std::env::args_os().skip(1);
        if argv.next().as_deref() == Some(std::ffi::OsStr::new("--process-supervisor"))
            && argv.next().is_none()
        {
            let code = ide_core::containment::supervisor_main();
            return std::process::ExitCode::from(u8::try_from(code).unwrap_or(1));
        }
        let program = std::env::current_exe().expect("this executable");
        ide_core::containment::set_supervisor_program(Some(
            ide_core::containment::SupervisorProgram {
                program,
                args: vec!["--process-supervisor".into()],
            },
        ));
    }
    if AGENT_TEST_BUILD {
        // Cargo unified ide-core's features with a crate that enables
        // `testing` (a workspace-wide run): this is no product build.
        println!(
            "product checks: skipped (ide-core was built with `testing`; run this crate on its own)"
        );
        return std::process::ExitCode::SUCCESS;
    }
    let real = std::env::var_os("SORITE_AGENT_PRODUCT_REAL").is_some_and(|v| v == "1");
    let mut checks: Vec<(&str, fn())> = vec![
        (
            "the build is a product build authorised by platform",
            build_facts,
        ),
        ("only landed classes, only where authorised", classes),
        (
            "only verified adapters, versions and requests",
            adapter_table,
        ),
        (
            "an unsupported adapter is refused before anything starts",
            unsupported_adapter,
        ),
        (
            "unauthorised operations are refused",
            unauthorised_operations,
        ),
        ("AI switched off: no session, no tools, no process", ai_off),
        (
            "project files go with a run only after their review, personal ones never",
            run_files,
        ),
        (
            "an agent's build waits for its approval, and is made from nothing",
            agent_build,
        ),
    ];
    if real {
        checks.push((
            "a real lldb-dap agent session on this platform",
            real_lldb_dap,
        ));
    }
    let mut passed = 0;
    for (name, check) in &checks {
        let started = Instant::now();
        check();
        passed += 1;
        println!("ok   {name} ({} ms)", started.elapsed().as_millis());
    }
    println!(
        "product checks: {passed} passed on {} (real adapter: {})",
        std::env::consts::OS,
        if real { "yes" } else { "no" }
    );
    std::process::ExitCode::SUCCESS
}

// ---- compile-time facts and tables -----------------------------------------

fn build_facts() {
    // Read at run time: a const assertion would also stop unified builds,
    // which skip the checks instead.
    let fact = std::hint::black_box;
    assert!(!fact(AGENT_TEST_BUILD));
    let authorised = cfg!(any(target_os = "linux", target_os = "windows"));
    assert_eq!(fact(AGENT_DEBUG_PLATFORM), authorised);
    assert_eq!(
        fact(AGENT_DEBUG_AVAILABLE),
        authorised,
        "no test build widens it"
    );
}

fn classes() {
    for class in OperationClass::ALL {
        let want = AGENT_DEBUG_PLATFORM && LANDED.contains(&class);
        assert_eq!(agent_class_allowed(class), want, "{}", class.id());
    }
}

/// AW-015, on in product builds since the owner's decision of 2026-12-27.
/// The full set of its tests is `ide-core`'s `agent_guidance`.
fn run_files() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (root, config) = (base.join("work"), base.join("config"));
    // A personal folder in the open one, so that only its being personal
    // keeps it back.
    let personal = root.join("me");
    for folder in [&root, &personal, &config] {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join("AGENTS.md"), "Use tabs.\n").unwrap();
    }
    // Nobody listens there: a request would fail, and there must be none.
    fs::write(
        config.join("settings.toml"),
        format!(
            "[ai]\n\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"m\"]\n\n[ai.providers.model_options.\"m\"]\ntools = true\n\n[ai.routes]\nchat = \"local/m\"\nagent = \"local/m\"\n\n[ai.guidance]\nuser_folders = ['{}']\n",
            personal.display()
        ),
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    ide.activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    let mut start = |file: PathBuf| {
        let files = RunFiles {
            chosen: vec![file],
            approved: None,
        };
        ide.conversation_new_run_with("Look", true, true, &files)
    };
    let Err(StartRefusal::Review(review)) = start(root.join("AGENTS.md")) else {
        panic!("a run with a file starts with its review");
    };
    assert!(review.request.contains("Use tabs."));
    assert!(matches!(
        start(personal.join("AGENTS.md")),
        Err(StartRefusal::Other(_))
    ));
    assert_eq!(ide.ai().agent_runs().count(), 0, "nothing was started");
}

fn adapter_table() {
    let ids: Vec<&str> = adapter_policies().map(|p| p.adapter_id).collect();
    assert!(ids.iter().all(|id| *id == "lldb-dap"), "{ids:?}");
    for policy in adapter_policies() {
        assert!(!policy.os.is_empty(), "every product policy names its OS");
        assert!(!policy.os.contains(&"macos"), "macOS stays off");
        for request in NEVER {
            assert!(!policy.requests.contains(request), "{request} allowed");
        }
    }
    // The test adapter does not exist in a product build.
    assert!(verified_adapter("fake", None).is_err());
    assert!(verified_adapter("fake-versioned", Some("1.5")).is_err());
    for other in [
        "debugpy",
        "netcoredbg",
        "codelldb",
        "pwa-node",
        "java",
        "cppvsdbg",
    ] {
        assert!(verified_adapter(other, Some("1.0")).is_err(), "{other}");
    }
    // Unknown versions fail closed everywhere.
    assert!(verified_adapter("lldb-dap", None).is_err());
    let at = |v| verified_adapter("lldb-dap", Some(v)).is_ok();
    match std::env::consts::OS {
        "linux" => {
            assert!(at("18.1.3"));
            assert!(!at("17.0.6") && !at("19.1.0") && !at("22.1.0"));
        }
        "windows" => {
            assert!(at("22.1.0"));
            assert!(!at("18.1.3") && !at("21.1.8") && !at("23.0.0"));
        }
        _ => assert!(!at("18.1.3") && !at("22.1.0") && !at("17.0.0")),
    }
}

// ---- an IDE with the fake adapter (not verified in product builds) ---------

#[derive(Debug)]
struct FakeLang {
    id: ProviderId,
    dap: PathBuf,
}

impl LanguageProvider for FakeLang {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project, ProviderRole::Debug]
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
        let cwd = program.parent().expect("program folder").to_path_buf();
        Ok(LaunchPlan {
            adapter: Invocation {
                program: self.dap.clone(),
                args: Vec::new(),
                cwd: cwd.clone(),
                env: BTreeMap::new(),
            },
            adapter_id: "fake".into(),
            adapter_version: None,
            request: config.request.clone(),
            arguments: serde_json::json!({ "program": program, "args": args, "cwd": cwd }),
            cwd,
            locals_without_side_effects: false,
            transport: AdapterTransport::Stdio,
        })
    }
}

const MANIFEST: &str = "manifest_version = 2\nid = \"test.apia\"\nname = \"apia\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
     [[contributes.languages]]\nid = \"apia\"\nname = \"apia\"\nextensions = [\"apia\"]\n\
     providers = { project = \"test.apia/p\", debug = \"test.apia/p\" }\n";

const RUN: u64 = 7;
const ENDPOINT: &str = "http://127.0.0.1:9/v1";

/// The workspace's target folder (this executable is in `<target>/<profile>/deps`).
fn target_profile_dir() -> PathBuf {
    let exe = std::env::current_exe().expect("this executable");
    exe.parent()
        .and_then(Path::parent)
        .expect("target folder")
        .to_path_buf()
}

/// The fake adapter binary of this build (built on first use). It only
/// has to exist: a product build refuses it before starting it.
fn fake_dap() -> PathBuf {
    let path = target_profile_dir().join(format!("ide-fake-dap{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let status = std::process::Command::new(cargo)
            .args(["build", "-p", "ide-debug", "--bin", "ide-fake-dap"])
            .status()
            .expect("cargo");
        assert!(status.success(), "could not build the fake adapter");
    }
    path
}

struct Fixture {
    _dir: tempfile::TempDir,
    ide: Ide,
}

fn settings(config: &Path, ai: bool) {
    fs::create_dir_all(config).unwrap();
    fs::write(
        config.join("settings.toml"),
        format!("[ai]\nenabled = {ai}\nbase_url = \"{ENDPOINT}\"\nmodel = \"m\"\n"),
    )
    .unwrap();
}

fn fake_fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(root.join("api")).unwrap();
    fs::write(root.join("api/apia.proj"), "").unwrap();
    fs::write(root.join("api/script.apia"), "a = 1\nb = 2\n").unwrap();
    let config = base.join("config");
    settings(&config, true);
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.credentials = ide_core::credentials::CredentialChoice::Store(Arc::new(
        ide_core::credentials::MemoryStore::default(),
    ));
    options.extra_extensions = vec![MANIFEST.to_owned()];
    options.providers = vec![Arc::new(FakeLang {
        id: ProviderId::parse("test.apia/p").unwrap(),
        dap: fake_dap(),
    }) as Arc<dyn LanguageProvider>];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", Duration::from_secs(30), |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let project = match ide.projects() {
        ProjectsState::Ready(report) => report.projects[0].id.clone(),
        _ => unreachable!(),
    };
    let mut script = RunConfiguration::new("script", "script", RunKind::Launch);
    script.project = Some(project.clone());
    script.program = Some("api/script.apia".into());
    ide.save_run_configuration(script, Scope::Private, None)
        .unwrap();
    let mut attach = RunConfiguration::new("attach", "attach", RunKind::Attach);
    attach.project = Some(project);
    attach.process = Some(std::process::id());
    ide.save_run_configuration(attach, Scope::Private, None)
        .unwrap();
    Fixture { _dir: dir, ide }
}

fn wait(ide: &mut Ide, what: &str, limit: Duration, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + limit;
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(10));
    }
}

fn route() -> RouteBinding {
    RouteBinding {
        provider: "p".into(),
        model: "m".into(),
        endpoint: ENDPOINT.into(),
    }
}

fn request(ide: &Ide, configurations: &[&str], classes: &[&str]) -> CharterRequest {
    CharterRequest {
        roots: ide
            .roots()
            .iter()
            .map(|w| ide_contracts::wire::RootId(w.id().0))
            .collect(),
        configurations: configurations.iter().map(|c| (*c).to_owned()).collect(),
        tests: Vec::new(),
        classes: classes.iter().map(|c| (*c).to_owned()).collect(),
        budgets: None,
        purpose: "find the bug".into(),
    }
}

/// Approve a charter the way the dialog does; `Err` with the reason.
fn approve(
    ide: &mut Ide,
    configurations: &[&str],
    classes: &[&str],
) -> Result<CallContext, String> {
    let request = request(ide, configurations, classes);
    let draft = ide.agent_charter_draft(RUN, route(), &request)?;
    let session = ide.approve_agent_charter(draft)?;
    let binding = AgentBinding {
        session,
        generation: ide.agent_session(session).expect("session").generation,
    };
    Ok(CallContext::new(
        Caller::Agent {
            run: RUN,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
    .in_agent_session(binding)
    .with_route_endpoint(ENDPOINT))
}

fn reason<T: std::fmt::Debug>(result: Result<T, ContractError>) -> String {
    match result {
        Ok(v) => panic!("allowed: {v:?}"),
        Err(e) => e.to_string(),
    }
}

fn tools_registered(ide: &Ide) -> bool {
    ide.capability_registry().get(AGENT_TOOLS[0]).is_some()
}

fn unsupported_adapter() {
    let mut f = fake_fixture();
    let approved = approve(
        &mut f.ide,
        &["script"],
        &["debug.launch", "debug.breakpoints"],
    );
    if !AGENT_DEBUG_PLATFORM {
        let why = approved.expect_err("refused on this platform");
        assert_eq!(why, ide_core::agent_sessions::UNAVAILABLE);
        assert!(!tools_registered(&f.ide));
        return;
    }
    let cx = approved.expect("approved on an authorised platform");
    assert!(tools_registered(&f.ide), "the agent's tools are offered");
    let why = reason(f.ide.agent_debug_launch(&cx, "script"));
    assert!(why.contains("agents cannot debug with `fake`"), "{why}");
    assert!(f.ide.debug_sessions().is_empty(), "nothing started");
}

fn unauthorised_operations() {
    let mut f = fake_fixture();
    let Ok(cx) = approve(&mut f.ide, &["script"], &["debug.launch"]) else {
        assert!(!std::hint::black_box(AGENT_DEBUG_PLATFORM));
        return;
    };
    // A configuration the charter does not name.
    let why = reason(f.ide.agent_debug_launch(&cx, "attach"));
    assert!(why.contains("attach") || why.contains("charter"), "{why}");
    // A class the charter does not name.
    let target = ide_core::debug::DebugTarget {
        session: 1,
        thread: Some(1),
        stop: Some(1),
    };
    let why = reason(
        f.ide
            .agent_resume(&cx, target, ide_core::debug::Resume::Continue),
    );
    assert!(why.contains("does not allow debug.execution"), "{why}");
    // A task outside a test run is refused even with tests.run chartered,
    // and a class that does not exist (evaluation) is shown as unknown.
    let request = request(&f.ide, &["script"], &["tests.run", "debug.evaluate"]);
    let draft = f
        .ide
        .agent_charter_draft(RUN, route(), &request)
        .expect("draft");
    assert!(
        draft.unknown.iter().any(|u| u.contains("debug.evaluate")),
        "{:?}",
        draft.unknown
    );
    let tests = approve(&mut f.ide, &["script"], &["tests.run"]).expect("chartered");
    let why = reason(f.ide.agent_call(
        &tests,
        ide_core::access::Request::new(ide_core::access::AccessClass::Privileged(
            ide_core::access::Privilege::Process,
        )),
        "run_task",
    ));
    assert!(why.contains("tasks run only through the charter"), "{why}");
    // An attach configuration, even when chartered.
    let Ok(cx) = approve(&mut f.ide, &["attach"], &["debug.launch"]) else {
        return;
    };
    let why = reason(f.ide.agent_debug_launch(&cx, "attach"));
    assert!(why.contains("never attach"), "{why}");
}

fn ai_off() {
    let mut f = fake_fixture();
    let cx = approve(&mut f.ide, &["script"], &["debug.launch"]);
    f.ide.set_ai_enabled(false);
    assert!(!tools_registered(&f.ide), "no agent tools while AI is off");
    let why = approve(&mut f.ide, &["script"], &["debug.launch"]).expect_err("refused");
    if AGENT_DEBUG_PLATFORM {
        assert!(why.contains("AI is switched off"), "{why}");
        let why = reason(
            f.ide
                .agent_debug_launch(&cx.expect("approved before"), "script"),
        );
        assert!(!why.is_empty());
    } else {
        assert_eq!(why, ide_core::agent_sessions::UNAVAILABLE);
    }
    assert!(f.ide.debug_sessions().is_empty());
}

/// AG-020, on in product builds since the owner's decision of 2026-12-29.
/// The full set of its tests is `ide-core`'s `agent_builds`.
fn agent_build() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (root, config) = (base.join("work"), base.join("config"));
    fs::create_dir_all(root.join("src")).unwrap();
    for (file, text) in [
        (
            "Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "Cargo.lock",
            "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n",
        ),
        (
            "build.rs",
            "fn main() {\n    println!(\"cargo:rustc-env=MADE=by the script\");\n}\n",
        ),
        (
            "src/main.rs",
            "fn main() {\n    println!(\"{}\", env!(\"MADE\"));\n}\n",
        ),
    ] {
        fs::write(root.join(file), text).unwrap();
    }
    settings(&config, true);
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", Duration::from_secs(60), |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let project = match ide.projects() {
        ProjectsState::Ready(report) => report.projects[0].id.clone(),
        _ => unreachable!(),
    };
    let mut c = RunConfiguration::new("app", "app", RunKind::Launch);
    c.project = Some(project);
    c.program = Some(format!("target/debug/app{}", std::env::consts::EXE_SUFFIX));
    ide.save_run_configuration(c, Scope::Private, None).unwrap();

    // Being allowed to debug the program is not being allowed to build it.
    let without = approve(&mut ide, &["app"], &["debug.launch"]);
    if !AGENT_DEBUG_PLATFORM {
        let why = without.expect_err("refused on this platform");
        assert_eq!(why, ide_core::agent_sessions::UNAVAILABLE);
        let why = approve(&mut ide, &["app"], &["build.run"]).expect_err("refused");
        assert_eq!(why, ide_core::agent_sessions::UNAVAILABLE);
        assert!(!tools_registered(&ide));
        return;
    }
    let why = reason(ide.agent_build_run(&without.expect("approved"), "app"));
    assert!(why.contains("does not allow build.run"), "{why}");

    let cx = approve(&mut ide, &["app"], &["build.run"]).expect("approved");
    for tool in [
        "sorite.build_run",
        "sorite.build_approval",
        "sorite.build_result",
    ] {
        assert!(ide.capability_registry().get(tool).is_some(), "{tool}");
    }
    let session = cx.agent_session().unwrap().session;
    // What the project asks for is read first.
    let deadline = Instant::now() + Duration::from_secs(60);
    let asked = loop {
        match ide.agent_build_run(&cx, "app") {
            Ok(AgentBuildStart::Reading { approval } | AgentBuildStart::Waiting { approval }) => {
                break approval;
            }
            Ok(started) => panic!("started without an approval: {started:?}"),
            Err(why) => assert!(Instant::now() < deadline, "{why}"),
        }
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(10));
    };
    let approval = |ide: &Ide| {
        let session = ide.agent_session(session).expect("the session");
        let found = session.build_approvals.into_iter().find(|a| a.id == asked);
        found.expect("the approval")
    };
    wait(&mut ide, "the plan", Duration::from_secs(120), |ide| {
        approval(ide).state != BuildApprovalState::Reading
    });
    let shown = approval(&ide);
    assert_eq!(shown.state, BuildApprovalState::Waiting, "{shown:?}");
    let plan = shown.plan.expect("what it would run");
    assert!(plan.command.iter().any(|a| a == "--frozen"), "{plan:?}");
    assert!(
        plan.code.iter().any(|c| c.path.ends_with("build.rs")),
        "{plan:?}"
    );
    assert!(matches!(
        ide.agent_build_run(&cx, "app"),
        Ok(AgentBuildStart::Waiting { .. })
    ));
    assert_eq!(ide.task_runs().len(), 0, "nothing ran before the approval");

    assert!(ide.approve_agent_build(session, asked, 1, 10));
    let build = match ide.agent_build_run(&cx, "app") {
        Ok(AgentBuildStart::Started { build }) => build,
        other => panic!("not started: {other:?}"),
    };
    wait(&mut ide, "the build", Duration::from_secs(300), |ide| {
        ide.agent_build_settled(session, build)
    });
    let report = ide.agent_build_result(&cx, build).unwrap();
    let program = report.program.as_ref().expect("looked at");
    assert_eq!(program.state, ProgramState::Current, "{report:?}");
    assert!(!root.join("target").exists(), "the person's output folder");
    // The approval was for one build.
    assert!(!matches!(
        ide.agent_build_run(&cx, "app"),
        Ok(AgentBuildStart::Started { .. })
    ));
}

// ---- a real adapter ----------------------------------------------------------

fn real_lldb_dap() {
    real::run();
}

mod real {
    //! A C++ program built by CMake, debugged by an agent session with the
    //! platform's verified lldb-dap, in this product build. The person's
    //! own tasks build it; the agent launches, stops at its breakpoint,
    //! reads a local, is refused unverified reads, and ends its session.

    use super::*;
    use ide_core::agent_debug::{AgentBreakpointRequest, BreakpointAt};
    use ide_core::agent_observe::ObserveRequest;
    use ide_core::debug::{Holder, SessionState};
    use ide_core::languages::provider::OutputStream;
    use ide_core::tasks::{RunState, TaskId};

    const SOURCE: &str = "#include <cstdio>\nint compute(int a) {\n    int doubled = a * 2;\n    return doubled + 1;\n}\nint main() {\n    int value = 20;\n    std::printf(\"%d\\n\", compute(value));\n    return 0;\n}\n";
    const LINE: u32 = 4;

    fn run_task(ide: &mut Ide, suffix: &str) {
        let id: TaskId = ide
            .task_configs()
            .iter()
            .map(|c| c.id.clone())
            .find(|id| id.0.ends_with(&format!("#{suffix}")))
            .unwrap_or_else(|| panic!("no task {suffix}"));
        let run = ide.run_task(&id).unwrap();
        wait(ide, suffix, Duration::from_secs(600), |ide| {
            !ide.task_run(run).unwrap().state.is_active()
        });
        let state = ide.task_run(run).unwrap().state;
        assert!(
            matches!(state, RunState::Exited { success: true, .. }),
            "{state:?}\n{}\n{}",
            ide.task_output(run, OutputStream::Stdout).unwrap(),
            ide.task_output(run, OutputStream::Stderr).unwrap()
        );
    }

    fn find(dir: &Path, name: &str) -> Option<PathBuf> {
        for entry in fs::read_dir(dir).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(found) = find(&path, name) {
                    return Some(found);
                }
            } else if path.file_name().is_some_and(|n| n == name) {
                return Some(path);
            }
        }
        None
    }

    fn read(ide: &mut Ide, cx: &CallContext, asked: ObserveRequest) -> serde_json::Value {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let got = ide.agent_observe(cx, asked.clone()).unwrap();
            if got.complete {
                return got.value;
            }
            assert!(Instant::now() < deadline, "never complete: {asked:?}");
            for _ in 0..10 {
                ide.poll(Instant::now());
                ide.wait_for_background(Duration::from_millis(10));
            }
        }
    }

    pub fn run() {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let root = base.join("project");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("CMakeLists.txt"),
            "cmake_minimum_required(VERSION 3.21)\nproject(agent CXX)\nadd_executable(agentprog main.cpp)\n",
        )
        .unwrap();
        let main = root.join("main.cpp");
        fs::write(&main, SOURCE).unwrap();
        let config = base.join("config");
        settings(&config, true);
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
        ide.open_workspace(&root).unwrap();
        ide.set_workspace_trust(true).unwrap();
        ide.request_projects().unwrap();
        wait(&mut ide, "discovery", Duration::from_secs(60), |ide| {
            matches!(ide.projects(), ProjectsState::Ready(_))
        });
        let project = match ide.projects() {
            ProjectsState::Ready(report) => report
                .projects
                .iter()
                .find(|p| p.root == root)
                .map(|p| p.id.clone())
                .expect("the CMake project"),
            _ => unreachable!(),
        };
        run_task(&mut ide, "cmake:configure:Debug");
        run_task(&mut ide, "cmake:build:Debug");
        // Agents are refused until the full tool discovery confirms the
        // adapter's version.
        wait(
            &mut ide,
            "tool discovery",
            Duration::from_secs(180),
            |ide| ide.toolchains().is_some() && !ide.toolchains_discovering(),
        );
        let exe = find(&root, &format!("agentprog{}", std::env::consts::EXE_SUFFIX))
            .expect("the built program");
        let program = exe
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let mut c = RunConfiguration::new("prog", "prog", RunKind::Launch);
        c.project = Some(project);
        c.program = Some(program);
        ide.save_run_configuration(c, Scope::Private, None).unwrap();

        let cx = approve(
            &mut ide,
            &["prog"],
            &[
                "debug.launch",
                "debug.breakpoints",
                "debug.execution",
                "debug.observe",
                "debug.disassembly",
                "debug.terminate",
            ],
        )
        .expect("approved");
        ide.agent_set_breakpoint(
            &cx,
            AgentBreakpointRequest {
                at: Some(BreakpointAt::Source {
                    path: main.clone(),
                    line: LINE,
                }),
                condition: None,
                hit_condition: None,
                log_message: None,
            },
        )
        .unwrap();
        let id = ide.agent_debug_launch(&cx, "prog").expect("agent launch");
        let session = cx.agent_session().unwrap().session;
        assert_eq!(ide.debug_holder(id), Some(Holder::AgentSession(session.0)));
        wait(
            &mut ide,
            "the agent's stop",
            Duration::from_secs(120),
            |ide| {
                ide.debug_session_by_id(id).is_some_and(|s| {
                    *s.state() == SessionState::Stopped
                        && s.frames().first().is_some_and(|f| f.line == LINE)
                })
            },
        );
        let (adapter, version) = ide.debug_adapter_of(id).unwrap();
        println!("     adapter {adapter} {version:?}");
        let stop = ide.debug_session_by_id(id).unwrap().suspend_generation();
        let frames = read(
            &mut ide,
            &cx,
            ObserveRequest::Stack {
                session: id,
                stop,
                start: 0,
                count: 10,
            },
        );
        let frame = frames["items"][0]["id"].as_i64().expect("a frame");
        let scopes = read(
            &mut ide,
            &cx,
            ObserveRequest::Scopes {
                session: id,
                stop,
                frame,
            },
        );
        let reference = scopes["items"]
            .as_array()
            .and_then(|s| s.first())
            .and_then(|s| s["reference"].as_i64())
            .expect("a scope");
        let vars = read(
            &mut ide,
            &cx,
            ObserveRequest::Variables {
                session: id,
                stop,
                reference,
                start: 0,
                count: 50,
            },
        );
        let doubled = vars["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|v| v["name"] == "doubled")
            .map(|v| v["value"].clone());
        assert_eq!(doubled, Some(serde_json::json!("40")), "{vars}");
        // Reads the table does not verify for lldb-dap are refused.
        for asked in [
            ObserveRequest::Disassembly {
                session: id,
                stop,
                frame,
                offset: 0,
                count: 8,
            },
            ObserveRequest::LoadedSources { session: id },
        ] {
            let why = reason(ide.agent_observe(&cx, asked));
            assert!(why.contains("not verified"), "{why}");
        }
        ide.agent_terminate(&cx, id).unwrap();
        wait(&mut ide, "the end", Duration::from_secs(60), |ide| {
            ide.debug_session_by_id(id)
                .is_none_or(|s| !s.state().is_live())
        });
    }
}
