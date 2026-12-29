//! What runs in a service (DS-005, ADR 0069): only commands its extension
//! declares, only where the person allowed, only for as long as they allow
//! it, and nothing a run created stays behind.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::services::{ExecBody, ExecEnd, ExecRequest, RunBegun};
use ide_core::contracts::{
    ContractError, NodeId, OperationEnd, ProgramCall, RunPlan, ServiceClass, ServiceConnectionId,
    ServiceKindDescriptor,
};
use ide_core::credentials::{CredentialChoice, MemoryStore};
use ide_core::run_sessions::{ComponentState, RunMode, RunSessionId};
use ide_core::services::synthetic::{Control, KIND};
use ide_core::services::{Invoked, OperationState, ServiceRunTerms};
use ide_core::{Ide, IdeOptions, terminals::TerminalId};
use ide_languages::provider::OutputStream;

const HERE: &str = "at the memory of Sorite";
const WORKER: &[ServiceClass] = &[
    ServiceClass::Inspect,
    ServiceClass::Operate,
    ServiceClass::Execute,
];

fn fake_proc() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-proc{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-process", "--bin", "ide-fake-proc"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
    control: Arc<Control>,
    farm: ServiceConnectionId,
}

/// A trusted folder with these configurations and one connection that may
/// be used for `classes`.
fn fixture(run: &str, classes: &[ServiceClass]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    std::fs::create_dir_all(root.join(".sorite")).unwrap();
    // A shared configuration may only run what is inside the folder.
    let program = format!("api{}", std::env::consts::EXE_SUFFIX);
    std::fs::copy(fake_proc(), root.join(&program)).unwrap();
    std::fs::write(
        root.join(".sorite/run.toml"),
        run.replace("PROC", &format!("./{program}")),
    )
    .unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.credentials = CredentialChoice::Store(Arc::new(MemoryStore::default()));
    let mut ide = Ide::new(options);
    let control = ide.register_synthetic_service();
    ide.service_program_for_test(KIND, fake_proc());
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let farm = ide.connect_synthetic_service("Farm");
    for class in classes {
        ide.service_allow_for_test(farm, *class);
    }
    Fixture {
        _dir: dir,
        root,
        ide,
        control,
        farm,
    }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(
            Instant::now() < deadline,
            "never: {what}; {:?} {:?}",
            ide.run_sessions(),
            ide.service_connections()
        );
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(10));
    }
}

/// Only Linux says so without asking a program.
fn alive(pid: u32) -> bool {
    !cfg!(target_os = "linux") || std::path::Path::new(&format!("/proc/{pid}/stat")).exists()
}

fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

fn terms(words: &str, exactly: Option<&str>) -> ServiceRunTerms {
    ServiceRunTerms {
        words: words.into(),
        exactly: exactly.map(str::to_owned),
    }
}

fn read(ide: &mut Ide, c: ServiceConnectionId) {
    ide.services_shown(true);
    for parent in [None, Some(id("workers"))] {
        wait(ide, "a list", |ide| {
            ide.service_expand(c, parent.as_ref());
            ide.service_children(c, parent.as_ref())
                .is_some_and(|l| !l.loading && !l.nodes.is_empty())
        });
    }
}

fn states(ide: &Ide, session: &RunSessionId) -> Vec<ComponentState> {
    ide.run_session(session)
        .unwrap()
        .components
        .iter()
        .map(|c| c.state.clone())
        .collect()
}

fn start(f: &mut Fixture, id: &str) -> RunSessionId {
    f.ide.start_run_configuration(id, RunMode::Run).unwrap()
}

fn finished(f: &mut Fixture, session: &RunSessionId) -> Vec<ComponentState> {
    wait(&mut f.ide, "the run to end", |ide| {
        ide.run_session(session).unwrap().is_finished()
    });
    states(&f.ide, session)
}

/// Nothing of the services runs any more.
fn nothing_left(f: &mut Fixture) {
    wait(&mut f.ide, "everything to end", |ide| {
        let n = ide.service_counts();
        ide.task_runs().iter().all(|r| r.state.is_finished()) && (n.running, n.waiting) == (0, 0)
    });
}

/// What a run created was asked to be removed, and that is over.
fn cleaned(f: &mut Fixture) -> Vec<(String, Vec<String>)> {
    let control = Arc::clone(&f.control);
    wait(&mut f.ide, "the clean-up", |_| {
        !control.cleaned.lock().unwrap().is_empty()
    });
    nothing_left(f);
    f.control.cleaned.lock().unwrap().clone()
}

/// Run a command during a call that may only look, and say how that went.
fn exec(f: &mut Fixture, node: &str, request: ExecRequest) -> Result<ExecEnd, ContractError> {
    *f.control.exec.lock().unwrap() = Some(request);
    *f.control.exec_end.lock().unwrap() = None;
    let (farm, control) = (f.farm, Arc::clone(&f.control));
    f.ide.service_open_detail(farm, &id(node));
    wait(&mut f.ide, "the program to end", |_| {
        control.exec_end.lock().unwrap().is_some()
    });
    f.control.exec_end.lock().unwrap().take().unwrap()
}

fn output(end: &ExecEnd) -> Vec<String> {
    String::from_utf8_lossy(&end.output)
        .lines()
        .map(str::to_owned)
        .collect()
}

// ---- the program a provider can run --------------------------------------

#[test]
fn a_provider_runs_only_what_it_declares_and_only_where_the_person_allowed() {
    let mut f = fixture("", &[]);
    read(&mut f.ide, f.farm);
    let names = ["env:HOME", "env:CARGO_MANIFEST_DIR", "exit:3"];
    let end = exec(
        &mut f,
        "workers/0",
        ExecRequest::new(ProgramCall::new("look", names)),
    )
    .unwrap();
    assert_eq!(end.code, Some(3), "an error of the program is an answer");
    let lines = output(&end);
    assert_eq!(lines[..2], [HERE, "look"]);
    assert_eq!(
        lines[3], "CARGO_MANIFEST_DIR=unset",
        "what Sorite was started with is not passed on"
    );

    // Not declared, for more than the call was allowed, or elsewhere.
    for (n, (call, why)) in [
        (ProgramCall::new("other", ["out:x"]), "undeclared"),
        (ProgramCall::new("change", ["out:x"]), "a class it lacks"),
        (ProgramCall::new("console", ["out:x"]), "a class it lacks"),
        (ProgramCall::new("look", ["--at", "elsewhere"]), "place"),
        (ProgramCall::new("look", ["--at=elsewhere"]), "place"),
        (ProgramCall::new("look", ["-Aelsewhere"]), "place"),
        (ProgramCall::new("look", ["out:a\0b"]), "not text"),
    ]
    .into_iter()
    .enumerate()
    {
        let node = format!("workers/{}", n + 1);
        let end = exec(&mut f, &node, ExecRequest::new(call.clone()));
        assert!(end.is_err(), "{why}: {call:?} gave {end:?}");
    }

    // Kept beyond its call, it runs nothing.
    let kept = f.control.kept_program.lock().unwrap().clone().unwrap();
    wait(&mut f.ide, "the call to end", |ide| {
        ide.service_counts().running == 0
    });
    assert_eq!(
        kept.run(ExecRequest::new(ProgramCall::new("look", ["out:x"]))),
        Err(ContractError::Unsupported)
    );
}

#[test]
fn a_program_ends_with_its_call_and_its_output_is_bounded() {
    let mut f = fixture("", &[]);
    read(&mut f.ide, f.farm);
    let secret = ExecRequest {
        input: Some("token".into()),
        ..ExecRequest::new(ProgramCall::new("look", ["input:"]))
    };
    assert!(
        matches!(
            exec(&mut f, "workers/0", secret),
            Err(ContractError::Unavailable { .. })
        ),
        "the connection has no such secret"
    );

    *f.control.exec.lock().unwrap() =
        Some(ExecRequest::new(ProgramCall::new("look", ["sleep:600000"])));
    f.ide.service_open_detail(f.farm, &id("workers/1"));
    wait(&mut f.ide, "the program", |ide| {
        ide.service_programs_for_test() == 1
    });
    let started = Instant::now();
    f.ide.service_withdraw_access(f.farm);
    let control = Arc::clone(&f.control);
    wait(&mut f.ide, "the program to be stopped", |_| {
        control.exec_end.lock().unwrap().is_some()
    });
    assert_eq!(
        f.control.exec_end.lock().unwrap().take(),
        Some(Err(ContractError::Cancelled))
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(f.ide.service_programs_for_test(), 0);
}

/// A service with a command that signs in, one that uses the person's own
/// settings, and one connection to it.
/// The test service with places one signs in to.
fn signing_kind() -> ServiceKindDescriptor {
    use ide_core::contracts::{ServiceCommand, ServiceSignIns};
    let mut kind = ide_core::services::synthetic::descriptor();
    let program = kind.program.as_mut().unwrap();
    program.settings_args = vec!["script".into(), "out:{settings}".into()];
    program.endpoint_args = vec!["script".into(), "out:at {endpoint}".into()];
    let look = program.commands[0].clone();
    program.commands.push(ServiceCommand {
        id: "enter".into(),
        words: vec!["line:".into()],
        signs_in: true,
        ..look.clone()
    });
    program.commands.push(ServiceCommand {
        id: "own".into(),
        words: vec!["env:PATH".into()],
        own_settings: true,
        ends_options: false,
        ..look
    });
    kind.sign_ins = Some(ServiceSignIns {
        title: "Markets".into(),
        place: "Market".into(),
        hint: None,
        user: "Trader".into(),
        secret: "Password".into(),
    });
    kind
}

fn with_sign_ins(f: &mut Fixture) -> ServiceConnectionId {
    f.ide.register_service_kind(signing_kind()).unwrap();
    f.farm
}

#[test]
fn signing_in_and_file_patterns_are_checked_when_they_are_declared() {
    let good = signing_kind();
    assert_eq!(good.problems(), []);
    let wrong = |change: &dyn Fn(&mut ServiceKindDescriptor), at: &str| {
        let mut kind = signing_kind();
        change(&mut kind);
        let found = kind.problems();
        assert!(found.iter().any(|(p, _)| p.contains(at)), "{at}: {found:?}");
    };
    // Words without a command that uses them, and the other way round.
    wrong(
        &|k| k.program.as_mut().unwrap().commands.retain(|c| !c.signs_in),
        "sign_ins",
    );
    wrong(&|k| k.sign_ins = None, "sign_ins");
    // It would write into the person's own settings.
    wrong(
        &|k| k.program.as_mut().unwrap().settings_args.clear(),
        "commands",
    );
    let command = |k: &mut ServiceKindDescriptor, own: bool| {
        let all = &mut k.program.as_mut().unwrap().commands;
        let c = all.iter_mut().find(|c| c.signs_in).unwrap();
        c.own_settings = own;
        c.local = !own;
    };
    wrong(&|k| command(k, true), "commands");
    wrong(&|k| command(k, false), "commands");
    for pattern in ["*", "a*b*", "plain", "../*.farm", "x/*.farm"] {
        wrong(&|k| k.files[0].every = vec![pattern.into()], "every");
    }
    let mut kind = signing_kind();
    kind.files[0].every = vec!["*.farm".into(), "Farm.*".into()];
    assert_eq!(kind.problems(), []);
    let file = &kind.files[0];
    assert!(file.takes_every("a.farm") && file.takes_every("Farm.dev"));
    assert!(!file.takes_every(".farm") && !file.takes_every("farm"));
}

#[test]
fn signing_in_is_for_one_call_with_a_folder_of_its_own() {
    let mut f = fixture("", &[]);
    let farm = with_sign_ins(&mut f);
    for (place, user, secret) in [
        ("--at=x", "ana", "kiwi"),
        ("market.example", "ana maria", "kiwi"),
        ("market.example", "ana", ""),
        ("market.example", "ana", "two\nlines"),
    ] {
        let refused = f.ide.service_sign_in(farm, place, user, secret);
        assert!(refused.is_err(), "{place} {user}");
    }
    f.ide
        .service_sign_in(farm, " market.example ", "ana", "kiwi-9431")
        .unwrap();
    let view = f.ide.service_connections().remove(0);
    assert_eq!(view.sign_ins["market.example"], "ana");
    let config = f.root.parent().unwrap().join("config");
    let file = std::fs::read_to_string(config.join("service-connections.toml")).unwrap();
    assert!(file.contains("market.example") && !file.contains("kiwi"));

    read(&mut f.ide, farm);
    wait(&mut f.ide, "the credential store", |ide| {
        ide.credential_status().loaded
    });
    let enter = |place: &str| ExecRequest {
        sign_in: Some(place.into()),
        ..ExecRequest::new(ProgramCall::new("enter", ["out:in"]))
    };
    *f.control.exec_first.lock().unwrap() = vec![
        ExecRequest::new(ProgramCall::new("look", ["out:before"])),
        enter("elsewhere.example"),
        // It takes no other secret, and no other command signs in.
        ExecRequest::new(ProgramCall::new("enter", ["out:in"])),
        ExecRequest {
            sign_in: Some("market.example".into()),
            ..ExecRequest::new(ProgramCall::new("look", ["out:in"]))
        },
        enter("market.example"),
    ];
    let after = ExecRequest::new(ProgramCall::new("look", ["out:after"]));
    let after = output(&exec(&mut f, "workers/0", after).unwrap());
    let ends = std::mem::take(&mut *f.control.exec_ends.lock().unwrap());
    let before = output(ends[0].as_ref().unwrap());
    assert!(ends[1..4].iter().all(Result::is_err), "{ends:?}");
    let entered = output(ends[4].as_ref().unwrap());
    assert_eq!(entered[1..], [HERE, "line [kiwi-9431]", "in"]);
    assert_ne!(entered[0], before[0], "a folder of its own");
    assert_eq!(after[0], entered[0], "for the rest of the call");
    assert_eq!(after[1..], [HERE, "look", "after"]);
    assert!(PathBuf::from(&before[0]).is_dir());
    wait(&mut f.ide, "the folder to go", |_| {
        !PathBuf::from(&entered[0]).exists()
    });

    f.ide.service_sign_out(farm, "market.example").unwrap();
    assert!(f.ide.service_connections()[0].sign_ins.is_empty());
    *f.control.exec_first.lock().unwrap() = vec![enter("market.example")];
    let look = ExecRequest::new(ProgramCall::new("look", ["out:x"]));
    exec(&mut f, "workers/1", look).unwrap();
    assert!(f.control.exec_ends.lock().unwrap()[0].is_err());
}

#[test]
fn a_command_with_the_persons_own_settings_gets_no_folder_of_sorite() {
    let mut f = fixture("", &[]);
    let farm = with_sign_ins(&mut f);
    read(&mut f.ide, farm);
    let own = ExecRequest::new(ProgramCall::new("own", ["out:x"]));
    let lines = output(&exec(&mut f, "workers/0", own).unwrap());
    assert_eq!(lines[0], HERE, "it still goes where the person allowed");
    let beside = fake_proc();
    let beside = beside.parent().unwrap().to_str().unwrap();
    assert!(lines[1].starts_with(&format!("PATH={beside}")), "{lines:?}");
    assert_eq!(lines[2], "x");
}

// ---- terminals -----------------------------------------------------------

/// Open a terminal in the first worker, agreeing as the person would.
fn terminal(f: &mut Fixture) -> TerminalId {
    read(&mut f.ide, f.farm);
    let asked = f
        .ide
        .service_invoke(f.farm, "terminal", &[id("workers/0")])
        .unwrap();
    assert!(matches!(asked, Invoked::Confirm(_)), "{asked:?}");
    assert!(f.ide.terminals().is_empty(), "not before the person agrees");
    let q = f.ide.service_confirmation().unwrap().id;
    let op = f.ide.service_confirm(q).unwrap();
    wait(&mut f.ide, "the terminal", |ide| {
        !ide.service_operation(op).unwrap().state.is_live()
    });
    let state = f.ide.service_operation(op).unwrap().state;
    assert!(matches!(state, OperationState::Completed(_)), "{state:?}");
    f.ide.terminals()[0].0
}

#[test]
fn a_terminal_runs_the_declared_command_and_says_where_it_is() {
    let mut f = fixture("", WORKER);
    let t = terminal(&mut f);
    assert_eq!(f.ide.terminals()[0].1, "mailer · Farm");
    assert_eq!(f.ide.terminal_service(t), Some(f.farm));
    assert_eq!(f.ide.terminal_root(t), None);
    wait(&mut f.ide, "its output", |ide| {
        let text = ide.terminal(t).unwrap().contents();
        text.contains(HERE) && text.contains("workers/0 $")
    });
    // It is not the folder's: closing the folder leaves it.
    let other = f.root.parent().unwrap().join("other");
    std::fs::create_dir(&other).unwrap();
    f.ide.open_workspace(&other).unwrap();
    f.ide.poll(Instant::now());
    assert!(f.ide.terminal(t).is_some());
    f.ide.close_terminal(t);
    assert!(f.ide.terminals().is_empty());
}

#[test]
fn a_terminal_ends_when_its_permission_does() {
    let mut f = fixture("", WORKER);
    let t = terminal(&mut f);
    let pid = f.ide.terminal(t).unwrap().pid().unwrap();
    assert!(alive(pid));
    f.ide.service_withdraw_access(f.farm);
    f.ide.poll(Instant::now());
    assert!(f.ide.terminals().is_empty());
    if cfg!(target_os = "linux") {
        wait(&mut f.ide, "its process to end", |_| !alive(pid));
    }

    // Without the permission there is none to open.
    f.ide.service_allow_for_test(f.farm, ServiceClass::Inspect);
    f.ide.service_connect(f.farm);
    read(&mut f.ide, f.farm);
    assert!(matches!(
        f.ide.service_invoke(f.farm, "terminal", &[id("workers/0")]),
        Err(ContractError::Denied { .. })
    ));
}

#[test]
fn a_terminal_cannot_be_another_command_than_an_interactive_one() {
    let mut f = fixture("", WORKER);
    *f.control.command.lock().unwrap() = Some(ProgramCall::new("console", ["--at=elsewhere"]));
    read(&mut f.ide, f.farm);
    f.ide
        .service_invoke(f.farm, "terminal", &[id("workers/0")])
        .unwrap();
    let q = f.ide.service_confirmation().unwrap().id;
    let op = f.ide.service_confirm(q).unwrap();
    wait(&mut f.ide, "the refusal", |ide| {
        !ide.service_operation(op).unwrap().state.is_live()
    });
    assert!(matches!(
        f.ide.service_operation(op).unwrap().state,
        OperationState::Failed(_)
    ));
    assert!(f.ide.terminals().is_empty());
}

// ---- run configurations --------------------------------------------------

const RUNS: &str = r#"
version = 1

[[configuration]]
id = "worker"
name = "Worker"
type = "service"
env = [{ name = "FARM", value = "x" }, { name = "PASSWORD", secret = "db" }]

[configuration.service]
service = "SERVICE"
connection = "Farm"
run = "worker"
settings = { queue = "queue-1", size = "large" }

[[configuration]]
id = "store"
name = "Start the store"
type = "service"

[configuration.service]
service = "SERVICE"
action = "start"
resources = ["workers/1"]

[[configuration]]
id = "api"
name = "API"
type = "custom"
program = "PROC"
args = ["script", "out:listening", "sleep:600000"]
before = ["store"]

[[configuration]]
id = "both"
name = "Both"
type = "compound"
components = [
  { configuration = "worker", ready = "healthy" },
  { configuration = "api", after = ["worker"] },
]
"#;

fn runs(classes: &[ServiceClass]) -> Fixture {
    runs_of(RUNS, classes)
}

fn runs_of(text: &str, classes: &[ServiceClass]) -> Fixture {
    let mut f = fixture(&text.replace("SERVICE", KIND), classes);
    f.ide.open_credentials();
    wait(&mut f.ide, "credentials", |ide| {
        ide.credential_status().loaded
    });
    f.ide.set_run_secret("db", Some("hunter2".into())).unwrap();
    for e in f.ide.run_configurations() {
        assert!(e.runnable(), "{}: {:?}", e.config.id, e.issues);
    }
    f
}

/// The acceptance scenario: a compound with something in a service starts
/// in order, says when it is ready, and stopping it removes what the run
/// created and nothing else.
#[test]
fn a_compound_waits_until_its_service_is_well_and_stops_only_what_it_created() {
    let mut f = runs(WORKER);
    let session = start(&mut f, "both");
    let control = Arc::clone(&f.control);
    wait(&mut f.ide, "the worker to be asked for", |ide| {
        !ide.task_runs().is_empty()
    });
    let mark = control.planned.lock().unwrap()[0].mark.clone();
    let made = format!("made/{mark}");
    // It runs, but the service does not say that it is well yet.
    let until = Instant::now() + Duration::from_millis(1300);
    while Instant::now() < until {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(20));
    }
    assert_eq!(
        states(&f.ide, &session),
        [ComponentState::Started, ComponentState::Waiting]
    );
    control.well.store(true, Ordering::SeqCst);
    wait(&mut f.ide, "both to run", |ide| {
        states(ide, &session) == [ComponentState::Ready, ComponentState::Ready]
    });
    // The step before the API, carried out on something that was there.
    assert_eq!(
        control.invocations.lock().unwrap().clone(),
        [("start".to_owned(), vec!["workers/1".to_owned()])]
    );
    let request = control.planned.lock().unwrap()[0].clone();
    assert_eq!(request.settings["queue"], "queue-1");
    assert_eq!(
        request.variables,
        ["FARM", "PASSWORD"],
        "the names, never what they hold"
    );
    assert!(!format!("{request:?}").contains("hunter2"));

    f.ide.stop_run_session(&session).unwrap();
    assert_eq!(
        finished(&mut f, &session),
        [ComponentState::Cancelled, ComponentState::Cancelled]
    );
    assert_eq!(cleaned(&mut f), [(mark, vec![made.clone()])]);
    assert_eq!(
        control.removed.lock().unwrap().iter().collect::<Vec<_>>(),
        [&made],
        "what was there before stays"
    );
    let last = f.ide.service_operations(f.farm).pop().unwrap();
    assert_eq!(last.title, "Clean up after Worker");
}

#[test]
fn a_step_in_a_service_that_fails_stops_what_depends_on_it() {
    let mut f = runs(WORKER);
    *f.control.outcome.lock().unwrap() = Some(Err(ContractError::Unavailable {
        reason: "the store is broken".into(),
    }));
    let session = start(&mut f, "api");
    let ended = finished(&mut f, &session);
    assert!(
        matches!(&ended[0], ComponentState::Failed(w) if w.contains("store is broken")),
        "{ended:?}"
    );
    assert!(f.ide.task_runs().is_empty(), "the API never started");

    // In a compound: what waits for it does not start either.
    f.control.ill.store(true, Ordering::SeqCst);
    let session = start(&mut f, "both");
    let ended = finished(&mut f, &session);
    assert!(
        matches!(&ended[0], ComponentState::Failed(w) if w.contains("is broken")),
        "{ended:?}"
    );
    assert!(ended[1].is_finished() && ended[1] != ComponentState::Exited);
    assert_eq!(cleaned(&mut f).len(), 1);
    assert_eq!(f.ide.task_runs().len(), 1, "only the worker ever ran");
}

#[test]
fn a_run_ends_when_its_permission_does_and_says_what_may_be_left() {
    let mut f = runs(WORKER);
    let session = start(&mut f, "worker");
    wait(&mut f.ide, "the worker", |ide| {
        states(ide, &session) == [ComponentState::Ready]
    });
    f.ide.service_withdraw_access(f.farm);
    let ended = finished(&mut f, &session);
    assert!(
        matches!(&ended[0], ComponentState::Failed(w) if w.contains("no longer be used")),
        "{ended:?}"
    );
    nothing_left(&mut f);
    // Removing it would use the permission that was taken back.
    assert!(f.control.cleaned.lock().unwrap().is_empty());
    wait(&mut f.ide, "the notice", |ide| {
        ide.notifications_since(0)
            .changed
            .iter()
            .any(|n| n.title == "Worker may have left something behind")
    });
}

#[test]
fn what_could_not_be_removed_is_said() {
    let mut f = runs(WORKER);
    let session = start(&mut f, "worker");
    wait(&mut f.ide, "the worker", |ide| {
        states(ide, &session) == [ComponentState::Ready]
    });
    *f.control.outcome.lock().unwrap() = Some(Ok(OperationEnd::Uncertain {
        reason: "it did not answer".into(),
    }));
    f.ide.stop_run_session(&session).unwrap();
    finished(&mut f, &session);
    nothing_left(&mut f);
    wait(&mut f.ide, "the notice", |ide| {
        ide.notifications_since(0)
            .changed
            .iter()
            .any(|n| n.title == "Worker may have left something behind")
    });
}

/// The folder of the records of runs that are not cleaned up.
fn records(f: &Fixture) -> Vec<PathBuf> {
    let folder = f.ide.config_paths().service_runs();
    std::fs::read_dir(folder)
        .map(|all| all.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

/// Sorite ends in the middle of a run, and starts again.
fn again(f: &mut Fixture) {
    let mut options = IdeOptions::new(ConfigPaths::at(f.ide.config_paths().dir.clone()));
    options.credentials = CredentialChoice::Store(Arc::new(MemoryStore::default()));
    // The old session goes without cleaning up, as when it crashed: its
    // files are closed.
    let other = tempfile::tempdir().unwrap();
    let none = Ide::new(IdeOptions::new(ConfigPaths::at(
        other.path().join("config"),
    )));
    drop(std::mem::replace(&mut f.ide, none));
    f.ide = Ide::new(options);
    f.control = f.ide.register_synthetic_service();
    f.ide.service_program_for_test(KIND, fake_proc());
}

fn offer(ide: &Ide) -> Option<ide_core::notifications::Notification> {
    ide.notifications_since(0)
        .changed
        .into_iter()
        .rfind(|n| n.title == "Left in a service by earlier runs")
}

/// A run whose Sorite ends before it could clean up: the next one offers to
/// remove exactly what carries its mark, and removes nothing before.
#[test]
fn what_a_run_left_is_offered_for_removal_at_the_next_start() {
    let mut f = runs(WORKER);
    start(&mut f, "worker");
    wait(&mut f.ide, "the worker to run", |ide| {
        !ide.task_runs().is_empty()
    });
    let mark = f.control.planned.lock().unwrap()[0].mark.clone();
    assert_eq!(records(&f).len(), 1, "kept before anything is created");
    let text = std::fs::read_to_string(&records(&f)[0]).unwrap_or_default();
    assert!(!text.contains("hunter2") && !text.contains("queue-1"));

    again(&mut f);
    // Without the project open, and without looking at Services.
    wait(&mut f.ide, "the offer", |ide| offer(ide).is_some());
    let said = offer(&f.ide).unwrap();
    assert!(
        said.text.contains("temporary worker (Worker)"),
        "{}",
        said.text
    );
    let commands: Vec<_> = said.actions.iter().map(|a| a.command.as_str()).collect();
    assert_eq!(
        commands,
        ["services.removeLeftovers", "services.keepLeftovers"]
    );
    assert!(f.control.cleaned.lock().unwrap().is_empty());

    f.ide.services_remove_left();
    let made = format!("made/{mark}");
    assert_eq!(cleaned(&mut f), [(mark, vec![made])]);
    wait(&mut f.ide, "the offer to go", |ide| offer(ide).is_none());
    assert!(records(&f).is_empty());
    assert!(f.ide.services_left().is_empty());

    again(&mut f);
    f.ide.poll(Instant::now());
    nothing_left(&mut f);
    assert!(offer(&f.ide).is_none(), "it is not asked twice");
}

#[test]
fn what_another_window_runs_is_not_offered() {
    let mut f = runs(WORKER);
    let session = start(&mut f, "worker");
    wait(&mut f.ide, "the worker to run", |ide| {
        !ide.task_runs().is_empty()
    });
    let mut options = IdeOptions::new(ConfigPaths::at(f.ide.config_paths().dir.clone()));
    options.credentials = CredentialChoice::Store(Arc::new(MemoryStore::default()));
    let mut other = Ide::new(options);
    let control = other.register_synthetic_service();
    for _ in 0..20 {
        other.poll(Instant::now());
        other.wait_for_background(Duration::from_millis(10));
    }
    assert!(offer(&other).is_none() && other.services_left().is_empty());
    assert!(control.cleaned.lock().unwrap().is_empty());
    // A run that is cleaned up as always leaves no record.
    f.ide.stop_run_session(&session).unwrap();
    finished(&mut f, &session);
    nothing_left(&mut f);
    let folder = f.ide.config_paths().service_runs();
    wait(&mut f.ide, "the record to go", |_| {
        std::fs::read_dir(&folder).unwrap().count() == 0
    });
}

/// What could not be removed is offered again, with why; what the person
/// keeps is not asked about again; and a service that may not be reached is
/// not asked.
#[test]
fn what_is_left_is_kept_only_when_the_person_says_so() {
    let mut f = runs(WORKER);
    start(&mut f, "worker");
    wait(&mut f.ide, "the worker to run", |ide| {
        !ide.task_runs().is_empty()
    });
    again(&mut f);
    wait(&mut f.ide, "the offer", |ide| offer(ide).is_some());
    *f.control.outcome.lock().unwrap() = Some(Err(ContractError::Unavailable {
        reason: "the service is busy".into(),
    }));
    f.ide.services_remove_left();
    cleaned(&mut f);
    wait(&mut f.ide, "why", |ide| {
        offer(ide).is_some_and(|n| n.text.contains("the service is busy"))
    });
    assert_eq!(records(&f).len(), 1);

    // Without the permission nothing is asked of the service.
    f.ide.service_withdraw_access(f.farm);
    again(&mut f);
    for _ in 0..20 {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(10));
    }
    assert!(offer(&f.ide).is_none());
    assert_eq!(records(&f).len(), 1, "it waits until that is possible");

    for class in WORKER {
        f.ide.service_allow_for_test(f.farm, *class);
    }
    wait(&mut f.ide, "the offer", |ide| offer(ide).is_some());
    f.ide.services_keep_left();
    assert!(offer(&f.ide).is_none() && records(&f).is_empty());
    assert!(f.control.cleaned.lock().unwrap().is_empty());
}

/// Nothing of what lies in the folder of the records is trusted.
#[test]
fn records_that_are_no_records_do_nothing() {
    let mut f = runs(WORKER);
    let folder = f.ide.config_paths().service_runs();
    std::fs::create_dir_all(&folder).unwrap();
    let mark = format!("sorite-{}", "a".repeat(32));
    let other = format!("sorite-{}", "b".repeat(32));
    let newer =
        "version = 9\nname = \"x\"\nconnection = 1\nservice = \"x\"\nplace = \"\"\nrun = \"x\"";
    for (name, text) in [
        (format!("{mark}.toml"), "version = "),
        (format!("{other}.toml"), newer),
        ("notes.txt".into(), "mine"),
        ("sorite-short.toml".into(), "mine"),
    ] {
        std::fs::write(folder.join(name), text).unwrap();
    }
    again(&mut f);
    for _ in 0..20 {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(10));
    }
    assert!(offer(&f.ide).is_none());
    // Only what was cut off while it was written goes.
    assert!(!folder.join(format!("{mark}.toml")).exists());
    assert_eq!(records(&f).len(), 3);
}

#[test]
fn nothing_starts_without_permission_or_trust() {
    let mut f = runs(&[ServiceClass::Inspect, ServiceClass::Operate]);
    let refused =
        |f: &mut Fixture, id: &str| f.ide.start_run_configuration(id, RunMode::Run).unwrap_err();
    // Starting something runs a program in the service.
    let why = refused(&mut f, "worker");
    assert!(why.contains("may not be used to"), "{why}");
    assert!(refused(&mut f, "both").contains("may not be used to"));

    f.ide.service_allow_for_test(f.farm, ServiceClass::Execute);
    f.ide.set_workspace_trust(false).unwrap();
    refused(&mut f, "worker");
    refused(&mut f, "store");
    f.ide.set_workspace_trust(true).unwrap();
    f.ide.service_withdraw_access(f.farm);
    refused(&mut f, "store");
    f.ide.poll(Instant::now());
    assert!(f.control.planned.lock().unwrap().is_empty());
    assert!(f.control.invocations.lock().unwrap().is_empty());
    assert!(f.ide.task_runs().is_empty());
}

#[test]
fn a_configuration_is_checked_against_what_its_service_declares() {
    let service = |rest: &str| {
        format!(
            "version = 1\n[[configuration]]\nid = \"x\"\nname = \"X\"\ntype = \"service\"\n\
             env = [{{ name = \"FARM_AT\", value = \"elsewhere\" }}]\n\
             [configuration.service]\nservice = \"{KIND}\"\n{rest}\n"
        )
    };
    let problems = |rest: &str| {
        let f = fixture(&service(rest), WORKER);
        let entry = f.ide.run_configuration("x").unwrap().clone();
        let mut out = f.ide.service_run_problems(&entry.config);
        out.extend(entry.issues.iter().map(|i| i.message.clone()));
        out.join("\n")
    };
    let has = |rest: &str, what: &[&str]| {
        let all = problems(rest);
        for w in what {
            assert!(all.contains(w), "{rest}: {w} not in {all}");
        }
    };
    has("run = \"worker\"", &["Queue", "FARM_AT cannot be set"]);
    has(
        "run = \"worker\"\nsettings = { queue = \"q\", size = \"huge\", definition = \"../x\", other = \"1\" }",
        &["Size", "Definition", "other"],
    );
    has("run = \"nothing\"", &["cannot start `nothing`"]);
    has(
        "action = \"remove\"\nresources = [\"workers/1\"]",
        &["asks you each time"],
    );
    has("action = \"start\"", &["1 to"]);
    has(
        "run = \"worker\"\naction = \"start\"",
        &["starts something or carries out"],
    );
}

#[test]
fn the_preview_shows_the_command_and_what_the_person_must_agree_to() {
    let mut f = runs(WORKER);
    *f.control.elevated.lock().unwrap() = Some("It can change files of this computer".into());
    f.ide.prepare_run_preview("worker");
    let mut seen = None;
    wait(&mut f.ide, "the preview", |ide| {
        let p = ide
            .run_configuration_preview("worker", RunMode::Run)
            .unwrap();
        let c = p.components[0].clone();
        let there = !c.args.is_empty();
        seen = Some(c);
        there
    });
    let c = seen.unwrap();
    assert_eq!(c.args[..2], ["script", "out:at the memory of Sorite"]);
    assert!(c.args.iter().any(|a| a.contains("queue-1")));
    assert!(
        c.env.contains(&("PASSWORD".into(), "••••••".into())),
        "{:?}",
        c.env
    );
    assert_eq!(
        c.agree,
        Some(terms("It can change files of this computer", None))
    );
    assert!(f.ide.task_runs().is_empty());

    // Not agreed to: it does not start.
    let session = start(&mut f, "worker");
    let ended = finished(&mut f, &session);
    assert!(
        matches!(&ended[0], ComponentState::Failed(w) if w.contains("Agree to that")),
        "{ended:?}"
    );
    assert!(f.ide.task_runs().is_empty());
    assert!(
        f.ide
            .agree_to_service_run("worker", &terms("Something", None))
            .is_err()
    );
    f.ide
        .agree_to_service_run(
            "worker",
            &terms("It can change files of this computer", None),
        )
        .unwrap();
    let session = start(&mut f, "worker");
    wait(&mut f.ide, "the worker", |ide| {
        states(ide, &session) == [ComponentState::Ready]
    });
    f.ide.stop_run_session(&session).unwrap();
    finished(&mut f, &session);
    nothing_left(&mut f);

    // It can do something else by now: that is asked about again.
    *f.control.elevated.lock().unwrap() = Some("It can do anything".into());
    let session = start(&mut f, "worker");
    let ended = finished(&mut f, &session);
    assert!(matches!(&ended[0], ComponentState::Failed(w) if w.contains("It can do anything")));
}

/// `until = "healthy"`: carried out is not enough.
#[test]
fn an_action_can_wait_until_what_it_was_for_is_well() {
    let mut f = fixture(
        &RUNS.replace("SERVICE", KIND).replace(
            "resources = [\"workers/1\"]",
            "resources = [\"workers/1\"]\nuntil = \"healthy\"",
        ),
        WORKER,
    );
    f.control.set_stopped("workers/1", true);
    // Carried out, but the worker stays stopped.
    *f.control.outcome.lock().unwrap() = Some(Ok(OperationEnd::Completed {
        message: "Asked it to start".into(),
    }));
    let session = start(&mut f, "store");
    let control = Arc::clone(&f.control);
    let farm = f.farm;
    wait(&mut f.ide, "it to be carried out", |ide| {
        ide.service_operations(farm)
            .last()
            .is_some_and(|o| !o.state.is_live())
    });
    let until = Instant::now() + Duration::from_millis(1300);
    while Instant::now() < until {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(20));
    }
    assert_eq!(states(&f.ide, &session), [ComponentState::Started]);
    control.set_stopped("workers/1", false);
    assert_eq!(finished(&mut f, &session), [ComponentState::Exited]);
}

// ---- something before the command (DS-015) --------------------------------

/// A run that has to do something first, which the person agrees to.
fn beginning(args: &[&str]) -> RunPlan {
    RunPlan {
        elevated: Some("It builds a worker, which runs what its folder says".into()),
        terms: Some("folder one".into()),
        changes: vec!["Builds the worker from here".into()],
        begins: Some("plan one".into()),
        ..RunPlan::new(ProgramCall::new("run", args.iter().copied()))
    }
}

/// What the preview says now, once the service has said.
fn preview(f: &mut Fixture) -> (Vec<String>, Vec<String>, Option<ServiceRunTerms>) {
    let mut seen = None;
    wait(&mut f.ide, "the preview", |ide| {
        ide.prepare_run_preview("worker");
        let p = ide
            .run_configuration_preview("worker", RunMode::Run)
            .unwrap();
        let c = p.components[0].clone();
        let there = !c.args.is_empty();
        seen = Some((c.args, c.does, c.agree));
        there
    });
    seen.unwrap()
}

fn agree(f: &mut Fixture) {
    let terms = preview(f).2.expect("something to agree to");
    f.ide.agree_to_service_run("worker", &terms).unwrap();
}

/// Exactly what was agreed to is done, once, before the command, which
/// reads what the service gave it.
#[test]
fn what_comes_before_a_command_is_done_once_as_it_was_agreed_to() {
    let mut f = runs(WORKER);
    *f.control.plan.lock().unwrap() = Some(RunPlan {
        input: Some(ExecBody::new(*b"from the service\n")),
        ..beginning(&["line", "out:up as {mark}", "sleep:600000"])
    });
    let (args, does, agree_to) = preview(&mut f);
    assert!(args.iter().any(|a| a.contains("sorite-run")), "{args:?}");
    assert_eq!(does, ["Builds the worker from here"]);
    assert_eq!(
        agree_to,
        Some(terms(
            "It builds a worker, which runs what its folder says",
            Some("folder one")
        ))
    );

    // Nothing happens before the person agreed.
    let session = start(&mut f, "worker");
    let ended = finished(&mut f, &session);
    assert!(
        matches!(&ended[0], ComponentState::Failed(w) if w.contains("Agree to that")),
        "{ended:?}"
    );
    assert!(f.control.begun.lock().unwrap().is_empty());
    assert!(f.control.cleaned.lock().unwrap().is_empty());

    agree(&mut f);
    let session = start(&mut f, "worker");
    wait(&mut f.ide, "the worker", |ide| {
        states(ide, &session) == [ComponentState::Ready]
    });
    let mark = f
        .control
        .planned
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .mark
        .clone();
    assert_eq!(
        *f.control.begun.lock().unwrap(),
        [(mark.clone(), Some("plan one".to_owned()))]
    );
    wait(&mut f.ide, "its output", |ide| {
        let run = ide.task_runs().pop().unwrap();
        let text = ide.task_output(run.id, OutputStream::Stdout).unwrap();
        text.contains("from the service") && text.contains(&format!("up as {mark}"))
    });
    assert!(f.ide.service_operations(f.farm).iter().any(|o| {
        o.title == "Prepare Worker" && o.state == OperationState::Completed("Ready".into())
    }));
    f.ide.stop_run_session(&session).unwrap();
    finished(&mut f, &session);
    assert_eq!(cleaned(&mut f).len(), 1);
    assert_eq!(f.control.begun.lock().unwrap().len(), 1);
}

/// Whether it failed or nobody knows, the command does not start, it is
/// not tried again, and what it left is removed.
#[test]
fn a_command_does_not_start_when_what_comes_before_it_did_not_work() {
    for end in [
        Err(ContractError::Failed {
            reason: "it does not build".into(),
        }),
        Ok(RunBegun {
            end: OperationEnd::Uncertain {
                reason: "the connection ended".into(),
            },
            about: Vec::new(),
        }),
    ] {
        let mut f = runs(WORKER);
        *f.control.plan.lock().unwrap() = Some(beginning(&["out:up", "sleep:600000"]));
        *f.control.begin_end.lock().unwrap() = Some(end.clone());
        agree(&mut f);
        let session = start(&mut f, "worker");
        let ended = finished(&mut f, &session);
        let why = if end.is_err() {
            "does not build"
        } else {
            "connection ended"
        };
        assert!(
            matches!(&ended[0], ComponentState::Failed(w) if w.contains(why)),
            "{ended:?}"
        );
        assert!(f.ide.task_runs().is_empty());
        assert_eq!(cleaned(&mut f).len(), 1);
        assert_eq!(f.control.begun.lock().unwrap().len(), 1);
    }
}

#[test]
fn stopping_a_run_stops_what_comes_before_its_command_too() {
    let mut f = runs(WORKER);
    *f.control.plan.lock().unwrap() = Some(beginning(&["out:up", "sleep:600000"]));
    f.control.begin_stays.store(true, Ordering::SeqCst);
    agree(&mut f);
    let session = start(&mut f, "worker");
    let control = Arc::clone(&f.control);
    wait(&mut f.ide, "the beginning", |_| {
        !control.begun.lock().unwrap().is_empty()
    });
    f.ide.stop_run_session(&session).unwrap();
    finished(&mut f, &session);
    assert_eq!(cleaned(&mut f).len(), 1);
    assert!(f.ide.task_runs().is_empty());
}

/// The words can stay the same while they stand for something else.
#[test]
fn an_agreement_is_for_exactly_what_it_stood_for() {
    let mut f = runs(WORKER);
    *f.control.plan.lock().unwrap() = Some(beginning(&["out:up", "sleep:600000"]));
    let old = preview(&mut f).2.unwrap();
    f.ide.agree_to_service_run("worker", &old).unwrap();
    assert_eq!(preview(&mut f).2, None, "agreed to");

    let other = RunPlan {
        terms: Some("folder two".into()),
        changes: vec!["Builds the worker from there".into()],
        ..beginning(&["out:up", "sleep:600000"])
    };
    *f.control.plan.lock().unwrap() = Some(other);
    let session = start(&mut f, "worker");
    let ended = finished(&mut f, &session);
    assert!(
        matches!(&ended[0], ComponentState::Failed(w) if w.contains("Agree to that")),
        "{ended:?}"
    );
    assert!(f.control.begun.lock().unwrap().is_empty());

    // The preview says what it is now, and only that can be agreed to.
    let (_, does, now) = preview(&mut f);
    assert_eq!(does, ["Builds the worker from there"]);
    let now = now.unwrap();
    assert_eq!(now.exactly.as_deref(), Some("folder two"));
    assert!(f.ide.agree_to_service_run("worker", &old).is_err());
    f.ide.agree_to_service_run("worker", &now).unwrap();
    let session = start(&mut f, "worker");
    wait(&mut f.ide, "the worker", |ide| {
        states(ide, &session) == [ComponentState::Ready]
    });
    f.ide.stop_run_session(&session).unwrap();
    finished(&mut f, &session);
    nothing_left(&mut f);
}

/// A preview somebody comes back to is asked for again.
#[test]
fn a_preview_follows_what_would_happen_now() {
    let mut f = runs(WORKER);
    *f.control.plan.lock().unwrap() = Some(beginning(&["out:one"]));
    preview(&mut f);
    *f.control.plan.lock().unwrap() = Some(beginning(&["out:two"]));
    let asked = |f: &Fixture| f.control.planned.lock().unwrap().len();
    let before = asked(&f);
    preview(&mut f);
    assert_eq!(asked(&f), before, "not while it is looked at");
    std::thread::sleep(Duration::from_millis(2100));
    wait(&mut f.ide, "the new one", |ide| {
        ide.prepare_run_preview("worker");
        let p = ide
            .run_configuration_preview("worker", RunMode::Run)
            .unwrap();
        // What was known is shown until then.
        assert!(!p.components[0].args.is_empty());
        p.components[0].args.contains(&"out:two".to_owned())
    });
    assert_eq!(asked(&f), before + 1);
}

/// A command that only follows something ends well also when that broke.
#[test]
fn a_run_failed_when_what_it_was_about_is_broken_at_its_end() {
    for ill in [true, false] {
        let mut f = runs(WORKER);
        *f.control.plan.lock().unwrap() = Some(beginning(&["out:the end"]));
        f.control.ill.store(ill, Ordering::SeqCst);
        agree(&mut f);
        let session = start(&mut f, "worker");
        let ended = finished(&mut f, &session);
        if ill {
            assert!(
                matches!(&ended[0], ComponentState::Failed(w) if w.contains("broken")),
                "{ended:?}"
            );
        } else {
            assert!(!matches!(&ended[0], ComponentState::Failed(_)), "{ended:?}");
        }
        assert_eq!(cleaned(&mut f).len(), 1);
    }
}

/// What was there before the run counts for whether it is well, and is
/// not removed.
#[test]
fn a_run_can_be_about_what_it_did_not_create() {
    let mut f = runs(WORKER);
    *f.control.plan.lock().unwrap() = Some(beginning(&["out:up", "sleep:600000"]));
    *f.control.begin_end.lock().unwrap() = Some(Ok(RunBegun {
        end: OperationEnd::Completed {
            message: String::new(),
        },
        about: vec![id("workers/1")],
    }));
    f.control.set_stopped("workers/1", true);
    agree(&mut f);
    let session = start(&mut f, "both");
    wait(&mut f.ide, "the worker to run", |ide| {
        !ide.task_runs().is_empty()
    });
    // Its own things are well, but not the one it is about.
    f.control.well.store(true, Ordering::SeqCst);
    let until = Instant::now() + Duration::from_millis(1300);
    wait(&mut f.ide, "a look", |_| Instant::now() > until);
    assert_ne!(states(&f.ide, &session)[0], ComponentState::Ready);
    f.control.set_stopped("workers/1", false);
    wait(&mut f.ide, "both", |ide| {
        states(ide, &session) == [ComponentState::Ready, ComponentState::Ready]
    });
    f.ide.stop_run_session(&session).unwrap();
    finished(&mut f, &session);
    for (_, names) in cleaned(&mut f) {
        assert!(names.iter().all(|n| n.starts_with("made/")), "{names:?}");
    }
}

/// The person says how the command writes problems; a file is found where
/// it is here, not where the command saw it.
#[test]
fn problems_are_found_in_the_output_of_a_command() {
    let text = RUNS
        .replace(
            "name = \"Worker\"",
            "name = \"Worker\"\nproblems = \"colons\"",
        )
        .replace(
            "name = \"API\"",
            "name = \"API\"\nproblems = \"parentheses\"",
        )
        .replace(
            "\"out:listening\", \"sleep:600000\"",
            "\"out:src/b.ts(3,1): error TS1: wrong\"",
        )
        .replace("before = [\"store\"]", "");
    let mut f = runs_of(&text, WORKER);
    std::fs::create_dir(f.root.join("src")).unwrap();
    for name in ["a.c", "b.ts"] {
        std::fs::write(f.root.join("src").join(name), "x\n").unwrap();
    }
    *f.control.plan.lock().unwrap() = Some(RunPlan {
        folders: vec![("/work".into(), f.root.clone())],
        ..RunPlan::new(ProgramCall::new(
            "run",
            [
                "out:/work/src/a.c:2:4: error: wrong",
                "out:/etc/x.c:1:1: error: y",
            ],
        ))
    });
    for (run, file) in [("worker", "src/a.c"), ("api", "src/b.ts")] {
        let session = start(&mut f, run);
        finished(&mut f, &session);
        nothing_left(&mut f);
        let view = f.ide.task_runs().pop().unwrap();
        let problems = f.ide.task_result_snapshot(view.id).unwrap().problems;
        let places: Vec<_> = problems.iter().filter_map(|p| p.location.clone()).collect();
        assert_eq!(places, [f.root.join(file)], "{run}: {problems:?}");
    }
}
