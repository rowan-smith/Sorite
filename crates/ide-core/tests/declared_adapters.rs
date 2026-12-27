//! Declared protocol adapters (PF-014) end to end in the core: a language
//! server and a debug adapter that a manifest declares and the user
//! installed, with no first-party code for them. Consent shows the
//! resolved program; programs in the workspace or the extension are
//! refused; trust is still needed; any change to the approved program or
//! launch configuration asks again.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::extensions::ExtensionState;
use ide_core::languages::lsp::ServiceState;
use ide_core::{Ide, IdeEvent, IdeOptions, Notice, ProjectsState};

fn built(package: &str, bin: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("{bin}{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", package, "--bin", bin])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

struct Fixture {
    _dir: tempfile::TempDir,
    work: PathBuf,
    config: PathBuf,
    tools: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let work = base.join("work");
    fs::create_dir_all(&work).unwrap();
    fs::write(work.join("main.fk"), "ERROR here\n").unwrap();
    let tools = base.join("tools");
    fs::create_dir_all(&tools).unwrap();
    Fixture {
        work,
        config: base.join("config"),
        tools,
        _dir: dir,
    }
}

/// Install a copy of a fake program as the user would (outside the
/// workspace and the extension).
fn install_tool(at: &Path, name: &str, package: &str, bin: &str) -> PathBuf {
    fs::create_dir_all(at).unwrap();
    let path = at.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let staged = path.with_extension("staged");
    fs::copy(built(package, bin), &staged).unwrap();
    fs::rename(&staged, &path).unwrap();
    path
}

/// Replace a program the way an installer does. Windows refuses to replace
/// a program that still runs, and stopping one does not wait for its exit:
/// `meanwhile` runs until it is gone. A program that is never stopped fails
/// the test.
fn replace_tool(path: &Path, mut meanwhile: impl FnMut()) {
    let mut bytes = fs::read(path).unwrap();
    bytes.extend_from_slice(b"\0update");
    let staged = path.with_extension("staged");
    fs::write(&staged, bytes).unwrap();
    fs::set_permissions(&staged, fs::metadata(path).unwrap().permissions()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while let Err(e) = fs::rename(&staged, path) {
        assert!(
            cfg!(windows) && e.kind() == std::io::ErrorKind::PermissionDenied,
            "{e}"
        );
        assert!(Instant::now() < deadline, "{} still runs", path.display());
        meanwhile();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn install_extension(f: &Fixture, text: &str) {
    let dir = f.config.join("extensions").join("fake");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("extension.toml"), text).unwrap();
}

const ID: &str = "example.fakelang";

fn manifest(args: &str, extra_permission: &str) -> String {
    format!(
        r#"manifest_version = 4
id = "{ID}"
name = "Fake Language"
version = "1.0.0"
publisher = "example"
permissions = [
  {{ name = "process.languageServer", reason = "Runs the Fake language server you installed" }},
  {{ name = "process.debugAdapter", reason = "Runs the Fake debugger you installed" }},
  {extra_permission}
]

[host]
api = "^0.1"

[[contributes.languages]]
id = "fakelang"
name = "Fake"
extensions = ["fk"]

[[contributes.adapters]]
id = "server"
kind = "language-server"
languages = ["fakelang"]
tool = "fake-ls"
args = [{args}]
initialization_options = {{ mode = "strict" }}

[[contributes.adapters]]
id = "debugger"
kind = "debug-adapter"
languages = ["fakelang"]
tool = "fake-da"
adapter_type = "fake"
launch = {{ program = "{{program}}" }}
"#
    )
}

fn new_ide(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.work).unwrap();
    ide
}

fn poll_until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) -> Vec<IdeEvent> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut all = Vec::new();
    loop {
        all.extend(ide.poll(Instant::now()));
        if done(ide) {
            return all;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {all:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn running(ide: &Ide) -> bool {
    ide.service_statuses()
        .iter()
        .any(|s| s.key.server_id == "example.fakelang/server" && s.state == ServiceState::Running)
}

fn warnings(events: &[IdeEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            IdeEvent::Notice(Notice::Warning(text)) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// Approve the extension in this workspace, as the native prompt does.
fn approve(ide: &mut Ide) {
    assert!(matches!(
        ide.extensions().get(ID).unwrap().state,
        ExtensionState::NeedsConsent(_)
    ));
    ide.grant_extension(ID, true).unwrap();
    assert!(ide.extensions().get(ID).unwrap().is_enabled());
}

#[test]
fn a_declared_language_server_runs_after_consent_with_its_program_shown() {
    let f = fixture();
    let program = install_tool(&f.tools, "fake-ls", "ide-languages", "ide-fake-lsp");
    let args_file = f.tools.join("args.txt");
    // A TOML literal string: a Windows path's backslashes are not escapes.
    let args = format!(
        r#""--record-args", '{}', "$(touch pwned)", "a;b|c""#,
        args_file.display()
    );
    install_extension(&f, &manifest(&args, ""));
    let mut ide = new_ide(&f);
    ide.set_tool_override("fake-ls", Some(&program)).unwrap();
    ide.set_workspace_trust(true).unwrap();

    // Before consent nothing of it is registered or started.
    let doc = ide.open_file(&f.work.join("main.fk")).unwrap();
    assert_eq!(ide.services_spawned(), 0);
    let disclosures = ide.extension_adapters(ID);
    let server = disclosures.iter().find(|d| d.adapter == "server").unwrap();
    assert_eq!(server.program.as_ref().unwrap(), &program);
    let text = server.text();
    assert!(text.contains(&program.display().to_string()), "{text}");
    assert!(
        text.contains("not sandboxed") && text.contains("full privileges"),
        "{text}"
    );
    assert!(
        text.contains("$(touch pwned)"),
        "arguments are shown: {text}"
    );

    approve(&mut ide);
    // Activation by the open document's language starts it.
    let _ = ide.open_file(&f.work.join("main.fk")).unwrap();
    poll_until(&mut ide, "the declared server", running);
    let doc = ide
        .documents()
        .find(|d| d.path == f.work.join("main.fk"))
        .map(|d| d.id)
        .unwrap_or(doc);
    poll_until(&mut ide, "its diagnostics", |ide| {
        !ide.document(doc).unwrap().diagnostics.is_empty()
    });
    let diagnostic = &ide.document(doc).unwrap().diagnostics[0];
    assert!(
        diagnostic
            .source
            .as_deref()
            .is_some_and(|s| s.contains("third-party, from Fake Language")),
        "{diagnostic:?}"
    );
    assert_eq!(
        ide.language_status(doc).third_party.as_deref(),
        Some("third-party, from Fake Language")
    );
    let received = fs::read_to_string(&args_file).unwrap();
    assert!(
        received.lines().any(|l| l == "$(touch pwned)"),
        "{received}"
    );
    assert!(received.lines().any(|l| l == "a;b|c"), "{received}");
    assert!(!f.work.join("pwned").exists());

    // Disabling it stops the server and removes its providers.
    ide.set_extension_enabled(ID, false).unwrap();
    poll_until(&mut ide, "the server to stop", |ide| !running(ide));
    assert!(
        ide.provider_headers()
            .iter()
            .all(|h| !h.id.to_string().starts_with(ID)),
        "no declared provider stays registered"
    );
}

#[test]
fn programs_in_the_workspace_or_the_extension_and_missing_ones_are_refused() {
    let f = fixture();
    install_extension(&f, &manifest("", ""));
    let in_work = install_tool(
        &f.work.join("bin"),
        "fake-ls",
        "ide-languages",
        "ide-fake-lsp",
    );
    let in_package = install_tool(
        &f.config.join("extensions/fake/bin"),
        "fake-ls",
        "ide-languages",
        "ide-fake-lsp",
    );
    let mut ide = new_ide(&f);
    ide.set_workspace_trust(true).unwrap();

    for (program, expected) in [
        (Some(&in_work), "inside an open workspace folder"),
        (Some(&in_package), "inside the extension's own folder"),
        (None, "was not found"),
    ] {
        ide.set_tool_override("fake-ls", program.map(PathBuf::as_path))
            .unwrap();
        let shown = ide.extension_adapters(ID);
        let server = shown.iter().find(|d| d.adapter == "server").unwrap();
        let why = server.program.as_ref().unwrap_err();
        assert!(why.contains(expected), "{why}");
    }

    // Approved while the tool resolved to a program in the workspace: the
    // start is refused with the reason, and nothing runs.
    ide.set_tool_override("fake-ls", Some(&in_work)).unwrap();
    approve(&mut ide);
    let _ = ide.open_file(&f.work.join("main.fk")).unwrap();
    // The server's root is decided by project discovery first.
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut all = Vec::new();
    while !warnings(&all)
        .iter()
        .any(|w| w.contains("inside an open workspace folder"))
    {
        assert!(Instant::now() < deadline, "no refusal: {all:?}");
        all.extend(ide.poll(Instant::now()));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(ide.services_spawned(), 0, "{all:?}");
}

#[test]
fn a_restricted_workspace_starts_nothing() {
    let f = fixture();
    let program = install_tool(&f.tools, "fake-ls", "ide-languages", "ide-fake-lsp");
    install_extension(&f, &manifest("", ""));
    let mut ide = new_ide(&f);
    ide.set_tool_override("fake-ls", Some(&program)).unwrap();
    approve(&mut ide);
    let _ = ide.open_file(&f.work.join("main.fk")).unwrap();
    for _ in 0..20 {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(ide.services_spawned(), 0, "the folder may not run programs");
}

#[test]
fn any_change_to_the_approved_program_or_launch_asks_again() {
    let f = fixture();
    let program = install_tool(&f.tools, "fake-ls", "ide-languages", "ide-fake-lsp");
    let other = install_tool(
        &f.tools.join("other"),
        "fake-ls",
        "ide-languages",
        "ide-fake-lsp",
    );
    install_extension(&f, &manifest("", ""));

    // Two different checks. They used to share one 400 ms poll, which on
    // Windows was too short for a real spawn of a just-written program:
    // an authorised start now waits for the server with the usual
    // deadline; a prohibited start waits until the refusal is reported,
    // then keeps polling to show that nothing is spawned afterwards.
    let start_approved = |f: &Fixture| -> Ide {
        let mut ide = new_ide(f);
        ide.set_workspace_trust(true).unwrap();
        approve(&mut ide);
        let _ = ide.open_file(&f.work.join("main.fk")).unwrap();
        poll_until(&mut ide, "the approved server", running);
        ide
    };
    let start_refused = |f: &Fixture, reason: &str| -> Ide {
        let mut ide = new_ide(f);
        ide.set_workspace_trust(true).unwrap();
        let _ = ide.open_file(&f.work.join("main.fk")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut events = Vec::new();
        while !warnings(&events).iter().any(|w| w.contains(reason)) {
            assert!(
                Instant::now() < deadline,
                "no refusal mentioning {reason:?}: {:?}",
                warnings(&events)
            );
            events.extend(ide.poll(Instant::now()));
            std::thread::sleep(Duration::from_millis(5));
        }
        // After the refusal: no spawn, now or during the next polls.
        for _ in 0..40 {
            assert_eq!(ide.services_spawned(), 0, "a refused server was spawned");
            assert!(!running(&ide));
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(ide.services_spawned(), 0, "a refused server was spawned");
        assert!(matches!(
            ide.extensions().get(ID).unwrap().state,
            ExtensionState::NeedsConsent(_)
        ));
        ide
    };

    // Approved and running.
    {
        let mut ide = new_ide(&f);
        ide.set_tool_override("fake-ls", Some(&program)).unwrap();
    }
    drop(start_approved(&f));

    // 1. The program is replaced: refused, consent withdrawn, then
    //    approved again it runs.
    replace_tool(&program, || ());
    let mut ide = start_refused(&f, "changed since it was approved");
    approve(&mut ide);
    let _ = ide.open_file(&f.work.join("main.fk")).unwrap();
    poll_until(&mut ide, "the re-approved server", running);
    drop(ide);

    // 2. The tool resolves elsewhere.
    {
        let mut ide = new_ide(&f);
        ide.set_tool_override("fake-ls", Some(&other)).unwrap();
    }
    drop(start_refused(&f, "now resolves to"));
    drop(start_approved(&f));

    // 3. The arguments change (an update of the extension).
    install_extension(&f, &manifest(r#""--full-sync""#, ""));
    drop(start_refused(&f, "arguments or options changed"));
    drop(start_approved(&f));

    // 4. A permission is added: consent is asked before anything starts.
    install_extension(
        &f,
        &manifest(
            r#""--full-sync""#,
            r#"{ name = "workspace.read", reason = "Reads files" },"#,
        ),
    );
    let ide = new_ide(&f);
    assert_eq!(
        ide.extensions().get(ID).unwrap().state,
        ExtensionState::NeedsConsent(vec!["workspace.read".into()])
    );
}

#[test]
fn a_declared_debug_adapter_debugs_a_file_after_consent() {
    let f = fixture();
    let ls = install_tool(&f.tools, "fake-ls", "ide-languages", "ide-fake-lsp");
    let da = install_tool(&f.tools, "fake-da", "ide-debug", "ide-fake-dap");
    install_extension(&f, &manifest("", ""));
    let mut ide = new_ide(&f);
    ide.set_tool_override("fake-ls", Some(&ls)).unwrap();
    ide.set_tool_override("fake-da", Some(&da)).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let file = f.work.join("main.fk");
    assert!(
        ide.extension_adapters(ID)
            .iter()
            .any(|d| d.adapter == "debugger" && d.program.as_ref().ok() == Some(&da))
    );
    approve(&mut ide);
    let _ = ide.open_file(&file).unwrap();
    let _ = ide.request_projects();
    poll_until(&mut ide, "projects", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let project = ide
        .single_file_debug_project(&file)
        .expect("the file can be debugged with the declared adapter")
        .id
        .clone();
    ide.debug_program(&project, &file).unwrap();
    poll_until(&mut ide, "the debug session", |ide| {
        ide.debug_session().is_some_and(|s| {
            matches!(
                s.state(),
                ide_core::debug::SessionState::Running
                    | ide_core::debug::SessionState::Stopped
                    | ide_core::debug::SessionState::Ended
            )
        })
    });
    ide.debug_stop();

    // A replaced adapter is refused before it starts.
    replace_tool(&da, || {
        ide.poll(Instant::now());
    });
    let err = ide.debug_program(&project, &file).unwrap_err();
    assert!(err.contains("changed since it was approved"), "{err}");
}

/// A built-in extension with a program it can do without (DS-014).
#[test]
fn a_built_in_extension_uses_a_program_only_after_the_person_asked_for_it() {
    const BUILT_IN: &str = "sorite.container-files";
    let f = fixture();
    let file = f.work.join("Dockerfile");
    fs::write(&file, "FROM a AS build\n").unwrap();
    let mut ide = new_ide(&f);
    ide.set_workspace_trust(true).unwrap();
    let registered = |ide: &Ide| {
        ide.provider_headers()
            .iter()
            .any(|h| h.id.to_string() == format!("{BUILT_IN}/docker-language-server"))
    };

    // Not installed: nothing to ask, and nobody is told of it.
    // The computer of the test can have it.
    let program = install_tool(
        &f.tools,
        "docker-language-server",
        "ide-languages",
        "ide-fake-lsp",
    );
    ide.set_tool_override("docker-language-server", Some(&program))
        .unwrap();
    let away = program.with_extension("away");
    fs::rename(&program, &away).unwrap();
    let doc = ide.open_file(&file).unwrap();
    let events = ide.poll(Instant::now());
    assert!(warnings(&events).is_empty(), "{events:?}");
    assert!(ide.extension_program_consent(BUILT_IN).is_none());
    assert!(ide.grant_extension(BUILT_IN, true).is_err());

    // Installed: still nothing until the person wants it. It never waits.
    fs::rename(&away, &program).unwrap();
    ide.set_extension_enabled(BUILT_IN, false).unwrap();
    ide.set_extension_enabled(BUILT_IN, true).unwrap();
    assert!(ide.extension_consent(BUILT_IN).is_none());
    ide.poll(Instant::now());
    assert!(!registered(&ide) && ide.services_spawned() == 0);
    assert!(
        ide.grant_extension(BUILT_IN, false).is_err(),
        "not without a yes"
    );

    let asked = ide.extension_program_consent(BUILT_IN).unwrap();
    assert_eq!(asked.missing, ["process.languageServer"]);
    ide.grant_extension(BUILT_IN, true).unwrap();
    assert!(ide.extension_program_consent(BUILT_IN).is_none());
    // The file that is open gets it at once.
    let runs = |ide: &Ide| {
        let all = ide.service_statuses();
        all.iter().any(|s| s.state == ServiceState::Running)
    };
    poll_until(&mut ide, "the server", runs);
    assert!(registered(&ide));

    // Taken back: the server goes, the extension stays and does its own work.
    ide.revoke_extension(BUILT_IN).unwrap();
    poll_until(&mut ide, "the server to stop", |ide| !runs(ide));
    assert!(!registered(&ide));
    assert!(ide.extensions().get(BUILT_IN).unwrap().is_enabled());
    ide.request_outline(doc).unwrap();
    poll_until(&mut ide, "the outline", |ide| {
        ide.outline(doc).is_some_and(|o| !o.entries.is_empty())
    });
}
