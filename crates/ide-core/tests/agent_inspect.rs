//! AG-014: an agent session profiles chartered profile configurations it
//! launches (bounded in time and size; never an attach), inspects their
//! outputs read-only and makes compiler listings of their sources. The
//! person's captures are never touched and cleanup stops the session's.

use std::fs;
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_contracts::wire::{AgentSessionId, CharterRequest, ContractError, EvidenceKind};
use ide_contracts::{AgentBinding, CallContext, Caller, CancelToken, Deadline};
use ide_core::agent_inspect::CaptureLimit;
use ide_core::agent_sessions::{OwnedResource, RouteBinding};
use ide_core::config::ConfigPaths;
use ide_core::debug::Holder;
use ide_core::languages::LanguageId;
use ide_core::languages::profiling::ProfileKind;
use ide_core::languages::profiling::{
    CAPTURE_PLACEHOLDER, CaptureFormat, ProfileConversion, ProfilePlan, ProfileRequest,
};
use ide_core::languages::provider::{
    CancelToken as ProviderCancel, LanguageProvider, ProjectDescriptor, ProviderError, ProviderId,
    ProviderRole, WorkspaceSnapshot,
};
use ide_core::profiling::{ProfileId, ProfileSource, ProfileState};
use ide_core::program_history::ProgramId;
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
use ide_core::{Ide, IdeOptions, ProjectsState};

const RUN: u64 = 7;
/// main 10 = hot 7 (+ leaf 3 of it) + cold 3.
const KNOWN: &str = "main;hot;leaf 3\nmain;hot 4\nmain;cold 3\n";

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

/// A profiler that has the fake process copy the project's
/// `known.folded` into the host's folder, before or after sleeping for the
/// milliseconds in `.sleep` (before when `.copy-first` exists).
#[derive(Debug)]
struct Prof {
    id: ProviderId,
    proc: PathBuf,
}

impl LanguageProvider for Prof {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project, ProviderRole::Profiling]
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        _: &ProviderCancel,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        Ok(snapshot
            .files()
            .filter(|e| e.file_name() == "profa.proj")
            .map(|e| ProjectDescriptor {
                id: format!("{}#{}", self.id, e.folder()),
                provider: self.id.clone(),
                root: snapshot.absolute(e.folder()),
                language: LanguageId::new("profa"),
                model: Default::default(),
                toolchain: None,
                targets: Vec::new(),
            })
            .collect())
    }
    fn profile(
        &self,
        project: &ProjectDescriptor,
        request: &ProfileRequest,
    ) -> Result<ProfilePlan, ProviderError> {
        let capture = request.folder.join("cap.folded");
        let sleep = fs::read_to_string(project.root.join(".sleep")).unwrap_or_default();
        let sleep = format!("sleep:{}", sleep.trim());
        let copy = format!(
            "copy:{}=>{}",
            project.root.join("known.folded").display(),
            capture.display()
        );
        let steps = if project.root.join(".copy-first").exists() {
            [copy, sleep]
        } else {
            [sleep, copy]
        };
        let mut args = vec!["script".to_owned()];
        args.extend(steps);
        Ok(ProfilePlan {
            profiler: "profa sampler".into(),
            program: self.proc.display().to_string(),
            args,
            env: Vec::new(),
            capture,
            format: CaptureFormat::Folded,
            capture_on_stop: false,
            requires: "nothing".into(),
            // Its converter prints the capture after a while.
            convert: (project.root.join(".convert").exists()).then(|| ProfileConversion {
                program: self.proc.display().to_string(),
                args: vec![
                    "script".into(),
                    "sleep:500".into(),
                    format!("cat:{CAPTURE_PLACEHOLDER}"),
                ],
                requires: "nothing".into(),
                output: None,
            }),
        })
    }
}

fn zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in members {
        w.start_file(*name, options).unwrap();
        w.write_all(bytes).unwrap();
    }
    w.finish().unwrap().into_inner()
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    ide_core::containment::use_test_supervisor();
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("w");
    for (path, text) in [
        ("a/profa.proj", ""),
        ("a/known.folded", KNOWN),
        (
            "a/lib.rs",
            "pub fn total(a: u32, b: u32) -> u32 { a + b }\n",
        ),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::write(
        root.join("a/app.jar"),
        zip(&[
            (
                "META-INF/MANIFEST.MF",
                b"Manifest-Version: 1.0\nImplementation-Version: 2.1\n",
            ),
            ("com/acme/App.class", b"\xca\xfe\xba\xbe\0\0\0\x41"),
        ]),
    )
    .unwrap();
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = true\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n",
    )
    .unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.extra_extensions = vec![
        "manifest_version = 2\nid = \"test.profa\"\nname = \"profa\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
         [[contributes.languages]]\nid = \"profa\"\nname = \"profa\"\nextensions = [\"profax\"]\n\
         providers = { project = \"test.profa/p\", profiling = \"test.profa/p\" }\n"
            .to_owned(),
    ];
    options.providers = vec![Arc::new(Prof {
        id: ProviderId::parse("test.profa/p").unwrap(),
        proc: built("ide-process", "ide-fake-proc"),
    }) as Arc<dyn LanguageProvider>];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(
        &mut ide,
        "projects",
        |ide| matches!(ide.projects(), ProjectsState::Ready(r) if r.projects.len() == 1),
    );
    for (id, kind) in [
        ("profa", RunKind::Profile),
        ("other", RunKind::Profile),
        ("launch", RunKind::Launch),
    ] {
        let mut c = RunConfiguration::new(id, id, kind);
        c.project = Some("test.profa/p#a".into());
        c.program = Some("a/app.jar".into());
        ide.save_run_configuration(c, Scope::Private, None).unwrap();
    }
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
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
        endpoint: "http://127.0.0.1:9/v1".into(),
    }
}

fn approve(f: &mut Fixture, configurations: &[&str], classes: &[&str]) -> CallContext {
    let request = CharterRequest {
        roots: f
            .ide
            .roots()
            .iter()
            .map(|w| ide_contracts::wire::RootId(w.id().0))
            .collect(),
        configurations: configurations.iter().map(|c| (*c).to_owned()).collect(),
        tests: Vec::new(),
        classes: classes.iter().map(|c| (*c).to_owned()).collect(),
        budgets: None,
        purpose: "find the slow path".into(),
    };
    let draft = f.ide.agent_charter_draft(RUN, route(), &request).unwrap();
    let session = f.ide.approve_agent_charter(draft).unwrap();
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
        generation: f.ide.agent_session(session).unwrap().generation,
    })
    .with_route_endpoint("http://127.0.0.1:9/v1")
}

fn session_of(cx: &CallContext) -> AgentSessionId {
    cx.agent_session().unwrap().session
}

fn reason<T: std::fmt::Debug>(result: Result<T, ContractError>) -> String {
    match result {
        Ok(ok) => panic!("allowed: {ok:?}"),
        Err(ContractError::Denied { reason, .. }) => reason,
        Err(other) => format!("{other:?}"),
    }
}

fn state(f: &Fixture, id: u64) -> ProfileState {
    f.ide
        .performance_profiles()
        .into_iter()
        .find(|p| p.id == ProfileId(id))
        .unwrap()
        .state
}

fn finished(f: &mut Fixture, id: u64) -> ProfileState {
    wait(&mut f.ide, "the capture", |ide| {
        ide.performance_profiles()
            .iter()
            .any(|p| p.id == ProfileId(id) && p.state.is_finished())
    });
    state(f, id)
}

fn evidence_summary(
    f: &Fixture,
    session: AgentSessionId,
    id: ide_contracts::wire::EvidenceId,
) -> (String, String) {
    let (records, _) = f.ide.agent_evidence(session);
    match &records.iter().find(|r| r.id == id).unwrap().kind {
        EvidenceKind::Observed(o) => (o.subsystem.clone(), o.summary.clone()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_capture_of_an_agent_launch_is_read_as_evidence() {
    let mut f = fixture();
    let cx = approve(&mut f, &["profa"], &["profile.capture"]);
    let session = session_of(&cx);
    let capture = f.ide.agent_profile_run(&cx, "profa", 30).unwrap();
    let entry = f
        .ide
        .performance_profiles()
        .into_iter()
        .find(|p| p.id == ProfileId(capture))
        .unwrap();
    assert_eq!(entry.holder, Holder::AgentSession(session.0));
    // The person's recording of a running program is for their own only.
    let ProfileSource::Run { run, .. } = entry.source else {
        panic!("{:?}", entry.source);
    };
    let program = ProgramId::Task(run);
    let why = f.ide.record_process(program, 1, ProfileKind::Cpu);
    assert!(why.unwrap_err().contains("an agent session answers"));
    assert!(f.ide.recordable_processes(program).is_empty());
    assert!(
        f.ide
            .agent_session(session)
            .unwrap()
            .ledger
            .contains(&OwnedResource::Capture(capture))
    );
    assert_eq!(finished(&mut f, capture), ProfileState::Ready);
    let report = f.ide.agent_profile_read(&cx, capture).unwrap();
    assert_eq!(report.total, Some(10));
    assert_eq!(report.limit, None);
    let hot = report.hotspots.iter().find(|h| h.name == "hot").unwrap();
    assert_eq!((hot.self_weight, hot.total_weight), (4, 7));
    let (subsystem, summary) = evidence_summary(&f, session, report.evidence.unwrap());
    assert_eq!(subsystem, "profiler");
    assert!(summary.contains("total 10"), "{summary}");
    assert_eq!(
        f.ide.agent_profile_read(&cx, capture).unwrap().evidence,
        report.evidence,
        "recorded once"
    );
}

/// The converter reads what a program wrote under the session's limits, so
/// it runs under them too, not as a process of the person.
#[test]
fn an_agents_capture_is_converted_under_its_sessions_limits() {
    let mut f = fixture();
    fs::write(f.root.join("a/.convert"), "").unwrap();
    let cx = approve(&mut f, &["profa"], &["profile.capture"]);
    let holder = Holder::AgentSession(session_of(&cx).0);
    let capture = f.ide.agent_profile_run(&cx, "profa", 30).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while f.ide.conversions_held(holder) == 0 {
        assert_eq!(f.ide.conversions_held(Holder::Person), 0);
        assert!(Instant::now() < deadline, "no conversion of the session's");
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(finished(&mut f, capture), ProfileState::Ready);
    let report = f.ide.agent_profile_read(&cx, capture).unwrap();
    assert_eq!(report.total, Some(10));
}

#[test]
fn the_duration_budget_stops_a_capture() {
    let mut f = fixture();
    fs::write(f.root.join("a/.sleep"), "15000").unwrap();
    let cx = approve(&mut f, &["profa"], &["profile.capture"]);
    for bad in [0, 61] {
        let why = reason(f.ide.agent_profile_run(&cx, "profa", bad));
        assert!(why.contains("1 to 60 seconds"), "{why}");
    }
    let started = Instant::now();
    let capture = f.ide.agent_profile_run(&cx, "profa", 1).unwrap();
    // The poll's next wake-up is the capture's limit.
    let wake = f.ide.next_wakeup().expect("a wake-up for the limit");
    assert!(wake <= Instant::now() + Duration::from_secs(1));
    finished(&mut f, capture);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "stopped at its limit, not at the program's end"
    );
    let report = f.ide.agent_profile_read(&cx, capture).unwrap();
    assert_eq!(report.limit, Some(CaptureLimit::Duration));
}

#[test]
fn the_size_budget_cancels_a_capture() {
    let mut f = fixture();
    let line = "main;hot 1\n";
    let big = line.repeat((33 * 1024 * 1024) / line.len() + 1);
    fs::write(f.root.join("a/known.folded"), big).unwrap();
    fs::write(f.root.join("a/.copy-first"), "").unwrap();
    fs::write(f.root.join("a/.sleep"), "15000").unwrap();
    let cx = approve(&mut f, &["profa"], &["profile.capture"]);
    let capture = f.ide.agent_profile_run(&cx, "profa", 30).unwrap();
    let ended = finished(&mut f, capture);
    assert_eq!(ended, ProfileState::Cancelled);
    let report = f.ide.agent_profile_read(&cx, capture).unwrap();
    assert_eq!(report.limit, Some(CaptureLimit::Size));
    assert!(report.hotspots.is_empty());
}

#[test]
fn there_is_no_attach_path_and_the_class_and_charter_are_needed() {
    let mut f = fixture();
    let cx = approve(&mut f, &["profa", "launch"], &["profile.capture"]);
    // A launch (or attach) configuration is never profiled by an agent.
    let why = reason(f.ide.agent_profile_run(&cx, "launch", 5));
    assert!(why.contains("not a profile configuration"), "{why}");
    let why = reason(f.ide.agent_profile_run(&cx, "other", 5));
    assert!(why.contains("does not name the configuration"), "{why}");
    // The tool takes a configuration and seconds: no process id.
    let entry = f
        .ide
        .capability_registry()
        .get("sorite.profile_run")
        .unwrap();
    let fields: Vec<&String> = entry.descriptor.input_schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(fields, ["configuration", "seconds"]);
    assert_eq!(entry.descriptor.input_schema["additionalProperties"], false);
    // A charter without profile.capture.
    let cx = approve(&mut f, &["profa"], &["artifacts.inspect"]);
    let why = reason(f.ide.agent_profile_run(&cx, "profa", 5));
    assert!(why.contains("profile.capture"), "{why}");
    assert!(f.ide.performance_profiles().is_empty());
}

#[test]
fn the_persons_captures_are_never_touched_and_cleanup_stops_the_sessions() {
    let mut f = fixture();
    fs::write(f.root.join("a/.sleep"), "15000").unwrap();
    let person = f.ide.profile_run_configuration("other").unwrap();
    let cx = approve(&mut f, &["profa"], &["profile.capture"]);
    let session = session_of(&cx);
    let why = reason(f.ide.agent_profile_read(&cx, person.0));
    assert!(why.contains("does not own"), "{why}");
    let why = reason(f.ide.agent_profile_stop(&cx, person.0));
    assert!(why.contains("does not own"), "{why}");
    // One agent capture at a time; the person's does not count.
    let own = f.ide.agent_profile_run(&cx, "profa", 30).unwrap();
    let why = reason(f.ide.agent_profile_run(&cx, "profa", 30));
    assert!(why.contains("already running"), "{why}");
    f.ide.end_agent_session(session);
    f.ide.agent_cleanup_at(Instant::now());
    finished(&mut f, own);
    wait(&mut f.ide, "the cleanup report", |ide| {
        ide.agent_session(session)
            .is_some_and(|s| s.state.is_closed())
    });
    let report = f.ide.agent_session(session).unwrap().cleanup_report;
    assert!(
        report
            .iter()
            .any(|l| l.starts_with(&format!("capture {own}: stopped"))),
        "{report:?}"
    );
    let entry = f
        .ide
        .performance_profiles()
        .into_iter()
        .find(|p| p.id == ProfileId(own))
        .unwrap();
    assert_eq!(entry.holder, Holder::Person, "the person keeps the result");
    // The person's capture runs on, theirs.
    assert_eq!(state(&f, person.0), ProfileState::Running);
    f.ide.cancel_profile(person).unwrap();
}

/// `wait` on a capture and on an artifact: one operation each, answered
/// when it has ended (P4-034B).
#[test]
fn waiting_for_a_capture_and_an_artifact_is_one_operation_each() {
    let mut f = fixture();
    let cx = approve(
        &mut f,
        &["profa"],
        &["profile.capture", "artifacts.inspect"],
    );
    let session = session_of(&cx);
    let capture = f.ide.agent_profile_run(&cx, "profa", 30).unwrap();
    let artifact = f.ide.agent_inspect_output(&cx, "profa").unwrap();
    for (tool, args, done) in [
        (
            "sorite.profile_read",
            serde_json::json!({"capture": capture, "wait": true}),
            "\"total\":10",
        ),
        (
            "sorite.artifact_read",
            serde_json::json!({"artifact": artifact, "wait": true}),
            "\"state\":\"ready\"",
        ),
    ] {
        let before = f.ide.agent_session(session).unwrap().counters.operations;
        let ticket = f.ide.call_capability(&cx, tool, args).unwrap();
        let mut answer = None;
        let deadline = Instant::now() + Duration::from_secs(20);
        while answer.is_none() {
            assert!(Instant::now() < deadline, "{tool} never answered");
            f.ide.poll(Instant::now());
            f.ide.wait_for_background(Duration::from_millis(5));
            answer = f.ide.poll_capability(ticket);
        }
        let text = answer.unwrap().unwrap().content;
        assert!(text.contains(done), "{text}");
        assert_eq!(
            f.ide.agent_session(session).unwrap().counters.operations,
            before + 1,
            "{tool}"
        );
    }
}

#[test]
fn a_configurations_output_is_inspected_read_only() {
    let mut f = fixture();
    let cx = approve(&mut f, &["profa"], &["artifacts.inspect"]);
    let session = session_of(&cx);
    let id = f.ide.agent_inspect_output(&cx, "profa").unwrap();
    wait(&mut f.ide, "the inspection", |ide| {
        ide.artifact(ide_core::artifacts::ArtifactId(id))
            .is_some_and(|e| !e.busy())
    });
    let report = f.ide.agent_artifact_read(&cx, id).unwrap();
    assert_eq!(report.state, "ready", "{report:?}");
    assert!(!report.listing);
    assert!(report.kind.is_some());
    let (subsystem, _) = evidence_summary(&f, session, report.evidence.unwrap());
    assert_eq!(subsystem, "artifacts");
    // Not chartered; not opened by this session.
    let why = reason(f.ide.agent_inspect_output(&cx, "other"));
    assert!(why.contains("does not name the configuration"), "{why}");
    let why = reason(f.ide.agent_artifact_read(&cx, 999));
    assert!(why.contains("not opened by this session"), "{why}");
}

#[test]
fn listings_are_made_only_of_the_projects_sources() {
    let mut f = fixture();
    let cx = approve(&mut f, &["profa"], &["artifacts.inspect"]);
    for bad in ["../outside.rs", "/etc/passwd", "a/../../x.rs"] {
        let why = reason(f.ide.agent_listing(&cx, "profa", bad, "mir", false));
        assert!(
            why.contains("relative path inside the project"),
            "{bad}: {why}"
        );
    }
    let why = reason(
        f.ide
            .agent_listing(&cx, "profa", "missing.rs", "mir", false),
    );
    assert!(why.contains("not a file of the project"), "{why}");
    // P4E-057: it would hold files that the agent may not read.
    let why = reason(
        f.ide
            .agent_listing(&cx, "profa", "lib.rs", "preprocessed", false),
    );
    assert!(why.contains("only a person"), "{why}");
    let name = if cfg!(windows) { "rustc.exe" } else { "rustc" };
    let Some(rustc) = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join(name))
        .find(|p| p.is_file())
    else {
        eprintln!("skipped the compile: no rustc on PATH");
        return;
    };
    f.ide.set_tool_override("rustc", Some(&rustc)).unwrap();
    let session = session_of(&cx);
    let id = f
        .ide
        .agent_listing(&cx, "profa", "lib.rs", "mir", false)
        .unwrap();
    assert!(
        f.ide
            .agent_session(session)
            .unwrap()
            .ledger
            .contains(&OwnedResource::Listing(id))
    );
    wait(&mut f.ide, "the listing", |ide| {
        ide.artifact(ide_core::artifacts::ArtifactId(id))
            .is_some_and(|e| !e.busy())
    });
    let report = f.ide.agent_artifact_read(&cx, id).unwrap();
    assert!(report.listing);
    assert_eq!(report.state, "ready", "{report:?}");
}
