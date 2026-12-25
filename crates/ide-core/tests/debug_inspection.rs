//! Inspecting a paused program through the core (Phase 3 019) with the
//! fake adapter: other threads, async boundaries, console expressions
//! (explicit, trusted, never in snapshots), loaded sources and sources
//! served by the adapter.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::debug::{FrameHint, SessionState, SourceText};
use ide_core::languages::provider::{DebugRequest, Invocation, LaunchPlan};
use ide_core::{Ide, IdeOptions};

fn fake_adapter() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-dap{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-debug", "--bin", "ide-fake-dap"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    program: PathBuf,
    ide: Ide,
}

fn open(dir: &Path, root: &Path) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
    ide.open_workspace(root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide
}

fn fixture(program: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("w");
    fs::create_dir_all(&root).unwrap();
    let path = root.join("program.txt");
    fs::write(&path, program).unwrap();
    let ide = open(dir.path(), &root);
    Fixture {
        _dir: dir,
        root,
        program: path,
        ide,
    }
}

fn plan(f: &Fixture, flags: &[&str]) -> LaunchPlan {
    LaunchPlan {
        adapter: Invocation {
            program: fake_adapter(),
            args: flags.iter().map(|f| (*f).to_owned()).collect(),
            cwd: f.root.clone(),
            env: BTreeMap::new(),
        },
        adapter_id: "fake".into(),
        adapter_version: None,
        request: DebugRequest::Launch {
            program: f.program.clone(),
            args: Vec::new(),
        },
        arguments: serde_json::json!({ "program": f.program }),
        cwd: f.root.clone(),
        locals_without_side_effects: false,
        transport: ide_core::languages::provider::AdapterTransport::Stdio,
    }
}

fn poll_until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn state(ide: &Ide) -> SessionState {
    ide.debug_session().unwrap().state().clone()
}

/// Wait for the next stop or the end; the stop's line and reason.
fn next_stop(ide: &mut Ide) -> Option<(u32, String)> {
    poll_until(ide, "a stop or the end", |ide| {
        matches!(state(ide), SessionState::Stopped | SessionState::Ended)
            && (state(ide) == SessionState::Ended || ide.debug_position().is_some())
    });
    if state(ide) == SessionState::Ended {
        return None;
    }
    let line = ide.debug_position().unwrap().1;
    let reason = ide
        .debug_session()
        .unwrap()
        .stop_info()
        .unwrap()
        .reason
        .clone();
    Some((line, reason))
}

fn console(ide: &Ide) -> String {
    ide.debug_session()
        .unwrap()
        .console()
        .map(|l| format!("{}\n", l.text))
        .collect()
}

#[test]
fn threads_console_and_sources_of_the_focused_session() {
    let mut f = fixture("a = 1\nb = 2\nc = 3\n");
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    let plan = plan(&f, &["--threads"]);
    f.ide.start_debugging(plan, "fake").unwrap();
    assert_eq!(next_stop(&mut f.ide).map(|s| s.0), Some(2));
    poll_until(&mut f.ide, "both threads", |ide| {
        ide.debug_session().unwrap().threads().len() == 2
    });

    // Another thread: its stack, with the async boundary not selectable.
    f.ide.debug_select_thread(2).unwrap();
    poll_until(&mut f.ide, "the worker's stack", |ide| {
        ide.debug_session().unwrap().frames().len() == 3
    });
    let session = f.ide.debug_session().unwrap();
    assert_eq!(session.selected_thread(), Some(2));
    assert_eq!(session.frames()[1].hint, FrameHint::Label);
    assert!(f.ide.debug_select_frame(2001).is_err());

    // Generated code comes from the adapter.
    f.ide.debug_load_source(7).unwrap();
    f.ide.debug_request_loaded_sources().unwrap();
    poll_until(&mut f.ide, "the source and the list", |ide| {
        let s = ide.debug_session().unwrap();
        matches!(s.source_text(7), Some(SourceText::Loaded { .. })) && s.loaded_sources().len() == 2
    });

    // The console evaluates only what was typed, and says what came back.
    f.ide.debug_evaluate_console("line").unwrap();
    poll_until(&mut f.ide, "the answer", |ide| console(ide).contains("2\n"));
    assert!(console(&f.ide).contains("line\n"));
    assert!(
        f.ide
            .debug_snapshot()
            .unwrap()
            .0
            .values
            .iter()
            .all(|v| v.name != "line")
    );

    // Not without trust.
    f.ide.set_workspace_trust(false).unwrap();
    assert!(f.ide.debug_evaluate_console("line").is_err());
    poll_until(&mut f.ide, "the end", |ide| {
        ide.debug_session().is_none_or(|s| !s.state().is_live())
    });
}

#[test]
fn memory_disassembly_and_instruction_steps_of_native_code() {
    use ide_core::debug::{DisassemblyState, InstructionStep, MemoryState};
    let mut f = fixture("a = 1\nb = 2\nc = 3\n");
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    let plan = plan(&f, &["--native"]);
    f.ide.start_debugging(plan, "fake").unwrap();
    assert_eq!(next_stop(&mut f.ide).map(|s| s.0), Some(2));
    f.ide.debug_read_memory("0x2000", 0, 2).unwrap();
    f.ide.debug_disassemble("0x1000", 0, 2).unwrap();
    poll_until(&mut f.ide, "memory and code", |ide| {
        let s = ide.debug_session().unwrap();
        matches!(s.memory().map(|m| &m.state), Some(MemoryState::Loaded { bytes, .. }) if bytes == &[0, 1])
            && matches!(s.disassembly().map(|d| &d.state), Some(DisassemblyState::Loaded(i)) if i.len() == 2)
    });
    f.ide.debug_step_instruction(InstructionStep::Into).unwrap();
    assert_eq!(next_stop(&mut f.ide).map(|s| s.0), Some(3));
    assert!(f.ide.debug_session().unwrap().memory().is_none());
    f.ide.debug_stop();
    poll_until(&mut f.ide, "the end", |ide| {
        ide.debug_session().is_none_or(|s| !s.state().is_live())
    });
}

#[test]
fn an_adapter_servers_child_session_is_debugged_and_stopped_with_its_parent() {
    use ide_core::languages::provider::AdapterTransport;
    let mut f = fixture("a = 1\nb = 2\nc = 3\n");
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    let mut plan = plan(&f, &["--server", "--child"]);
    plan.transport = AdapterTransport::Server;
    let parent = f.ide.start_debugging(plan, "fake").unwrap();
    // The child joins the parent's server and stops at the breakpoint.
    assert_eq!(next_stop(&mut f.ide).map(|s| s.0), Some(2));
    let sessions = f.ide.debug_sessions();
    assert_eq!(sessions.len(), 2);
    let child = sessions.iter().find(|s| s.parent == Some(parent)).unwrap();
    assert!(child.focused);
    assert_eq!(child.label, "fake › worker");
    assert_eq!(
        f.ide.debug_session_by_id(parent).unwrap().state(),
        &SessionState::Running
    );
    // Stopping the parent stops the child.
    f.ide.debug_stop_session(parent);
    poll_until(&mut f.ide, "both ended", |ide| {
        ide.debug_sessions().iter().all(|s| !s.state.is_live())
    });

    // Revoking trust ends a parent and its child at once.
    let mut again = self::plan(&f, &["--server", "--child"]);
    again.transport = AdapterTransport::Server;
    f.ide.start_debugging(again, "fake").unwrap();
    assert_eq!(next_stop(&mut f.ide).map(|s| s.0), Some(2));
    assert_eq!(
        f.ide
            .debug_sessions()
            .iter()
            .filter(|s| s.state.is_live())
            .count(),
        2
    );
    f.ide.set_workspace_trust(false).unwrap();
    poll_until(&mut f.ide, "all ended", |ide| {
        ide.debug_sessions().iter().all(|s| !s.state.is_live())
    });
}

/// js-debug's way to attach (P4-037): its server connects to the program
/// and asks for a child, here one that calls itself a launch. Stopping
/// must not end a program the person started.
#[test]
fn a_child_of_an_attached_program_never_ends_it() {
    use ide_core::languages::provider::AdapterTransport;
    let mut f = fixture("a = 1\nb = 2\nc = 3\n");
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    // The person's program: something of theirs that listens.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let record = f.root.join("record.txt");
    let flags = ["--server", "--child", "--record", record.to_str().unwrap()];
    let mut plan = plan(&f, &flags);
    plan.transport = AdapterTransport::Server;
    plan.request = DebugRequest::Connect {
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
    };
    let parent = f.ide.start_debugging(plan, "fake").unwrap();
    assert_eq!(next_stop(&mut f.ide).map(|s| s.0), Some(2));
    let sessions = f.ide.debug_sessions();
    assert_eq!(sessions.len(), 2);
    assert!(sessions.iter().all(|s| s.attached), "{sessions:?}");
    f.ide.debug_stop_session(parent);
    poll_until(&mut f.ide, "both ended", |ide| {
        ide.debug_sessions().iter().all(|s| !s.state.is_live())
    });
    let record = fs::read_to_string(record).unwrap();
    assert!(record.contains("ENDS PROGRAM false"), "{record}");
    assert!(!record.contains("ENDS PROGRAM true"), "{record}");
    assert!(!record.lines().any(|l| l == "terminate"), "{record}");
}

#[test]
fn a_child_that_names_its_own_target_is_refused_and_nothing_starts() {
    use ide_core::languages::provider::AdapterTransport;
    for config in [
        r#"{"type":"fake","name":"sh","__pendingTargetId":"child-1","program":"/bin/sh"}"#,
        r#"{"type":"fake","name":"pid 1","__pendingTargetId":"child-1","processId":1}"#,
        r#"{"type":"fake","name":"elsewhere","__pendingTargetId":"child-1","address":"10.0.0.2","port":9229}"#,
        r#"{"type":"fake","name":"no target"}"#,
    ] {
        let mut f = fixture("a = 1\nb = 2\n");
        let mut plan = plan(&f, &["--server", "--child", "--child-config", config]);
        plan.transport = AdapterTransport::Server;
        let parent = f.ide.start_debugging(plan, "fake").unwrap();
        poll_until(&mut f.ide, "the refusal", |ide| {
            console(ide).contains("A child session was not started")
        });
        assert_eq!(f.ide.debug_sessions().len(), 1, "{config}");
        f.ide.debug_stop_session(parent);
        poll_until(&mut f.ide, "the end", |ide| {
            ide.debug_sessions().iter().all(|s| !s.state.is_live())
        });
    }
}

fn fake_lsp() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// A workspace whose `rust` language server is the fake one, which can
/// start the fake debug adapter as a server (as JDT LS starts Java's).
fn fixture_with_server(program: &str) -> Fixture {
    use ide_core::languages::LanguageId;
    use ide_core::languages::lsp::ServerConfig;
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("w");
    fs::create_dir_all(&root).unwrap();
    let path = root.join("program.txt");
    fs::write(&path, program).unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "rust-analyzer".into(),
            command: fake_lsp(),
            args: Vec::new(),
            settings: None,
            inherit_env: Vec::new(),
            runtimes: Vec::new(),
            runtime_gap: None,
            env: Vec::new(),
            initialization_options: None,
            approved: None,
            client_commands: Vec::new(),
            startup: None,
            save_check: None,
            readiness: ide_core::languages::lsp::ServerReadiness::Running,
        }),
    )];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Fixture {
        _dir: dir,
        root,
        program: path,
        ide,
    }
}

#[test]
fn a_language_server_starts_the_adapter_and_resolves_launch_arguments_first() {
    use ide_core::languages::provider::{
        AdapterTransport, ServerCommand, ServerHandshake, ServerResolve,
    };
    let mut f = fixture_with_server("a = 1\nb = 2\nc = 3\n");
    f.ide.toggle_breakpoint(&f.program, 2).unwrap();
    let mut plan = plan(&f, &[]);
    // The program comes from the server's answer, as Java's class path
    // comes from JDT LS.
    plan.arguments = serde_json::json!({});
    plan.transport = AdapterTransport::LanguageServer {
        language: "rust".into(),
        resolve: vec![ServerResolve {
            command: ServerCommand {
                command: "fake.echo".into(),
                arguments: vec![serde_json::json!({ "program": f.program })],
            },
            copy: vec![("/0/program".into(), "/program".into())],
        }],
        start: ServerCommand {
            command: "fake.startServer".into(),
            arguments: vec![
                serde_json::json!(fake_adapter()),
                serde_json::json!("--server"),
            ],
        },
        handshake: None,
    };
    f.ide.start_debugging(plan.clone(), "fake").unwrap();
    assert_eq!(next_stop(&mut f.ide).map(|s| s.0), Some(2));
    assert_eq!(f.ide.debug_session().unwrap().adapter_pid(), 0);
    f.ide.debug_stop();
    poll_until(&mut f.ide, "the end", |ide| {
        ide.debug_session().is_none_or(|s| !s.state().is_live())
    });

    // A command the server refuses fails the session and says why.
    if let AdapterTransport::LanguageServer { start, .. } = &mut plan.transport {
        start.command = "fake.nope".into();
    }
    f.ide.start_debugging(plan.clone(), "fake").unwrap();
    poll_until(&mut f.ide, "the failure", |ide| {
        matches!(
            ide.debug_session().unwrap().state(),
            SessionState::Failed(_)
        )
    });
    let SessionState::Failed(reason) = state(&f.ide) else {
        unreachable!()
    };
    assert!(reason.contains("could not start the debugger"), "{reason}");

    // An answer without what was to be copied.
    if let AdapterTransport::LanguageServer { resolve, start, .. } = &mut plan.transport {
        start.command = "fake.startServer".into();
        resolve[0].copy = vec![("/0/missing".into(), "/program".into())];
    }
    f.ide.start_debugging(plan.clone(), "fake").unwrap();
    poll_until(&mut f.ide, "the failure", |ide| {
        matches!(
            ide.debug_session().unwrap().state(),
            SessionState::Failed(_)
        )
    });
    let SessionState::Failed(reason) = state(&f.ide) else {
        unreachable!()
    };
    assert!(reason.contains("/0/missing"), "{reason}");

    // An adapter that wants a token (java-debug after 0.53.1): the server
    // answers `{host, port, authToken}` and the token goes first.
    let token_plan = |host: &str| {
        let mut plan = plan.clone();
        plan.transport = AdapterTransport::LanguageServer {
            language: "rust".into(),
            resolve: vec![ServerResolve {
                command: ServerCommand {
                    command: "fake.echo".into(),
                    arguments: vec![serde_json::json!({ "program": f.program })],
                },
                copy: vec![("/0/program".into(), "/program".into())],
            }],
            start: ServerCommand {
                command: "fake.startServer".into(),
                arguments: vec![
                    serde_json::json!({ "token": "tok-1", "host": host }),
                    serde_json::json!(fake_adapter()),
                    serde_json::json!("--server"),
                    serde_json::json!("--token"),
                    serde_json::json!("tok-1"),
                ],
            },
            handshake: Some(ServerHandshake {
                token: "/authToken".into(),
                prefix: "AUTH ".into(),
                suffix: "\n".into(),
            }),
        };
        plan
    };
    f.ide
        .start_debugging(token_plan("127.0.0.1"), "fake")
        .unwrap();
    assert_eq!(next_stop(&mut f.ide).map(|s| s.0), Some(2));
    assert!(!console(&f.ide).contains("tok-1"));
    f.ide.debug_stop();
    poll_until(&mut f.ide, "the end", |ide| {
        ide.debug_session().is_none_or(|s| !s.state().is_live())
    });
    // A debugger the server says is elsewhere is not used.
    f.ide
        .start_debugging(token_plan("10.1.2.3"), "fake")
        .unwrap();
    poll_until(&mut f.ide, "the refusal", |ide| {
        matches!(
            ide.debug_session().unwrap().state(),
            SessionState::Failed(_)
        )
    });
    let SessionState::Failed(reason) = state(&f.ide) else {
        unreachable!()
    };
    assert!(reason.contains("loopback"), "{reason}");
}
