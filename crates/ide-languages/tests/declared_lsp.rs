//! A language server declared by a manifest (PF-014) through the same
//! supervised service as compiled-in servers: start, crash and restart,
//! the restart limit, idle stop, a hostile server, initialisation options
//! passed as data, and the approved program identity re-checked on every
//! (re)start.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_languages::LanguageId;
use ide_languages::lsp::{
    LanguageServiceManager, ManagerEvent, ResourcePolicy, ServerConfig, ServiceKey, ServiceState,
    path_to_uri,
};
use ide_languages::provider::declared::{DeclaredAdapter, DeclaredKind, DeclaredLanguage};
use ide_languages::provider::{LanguageProvider, ProviderId};
use ide_process::ExecutableIdentity;
use ide_text::{Document, EditCommand, Selection};

/// A copy of the fake server under its own tool name, as a user install.
fn installed(dir: &Path) -> PathBuf {
    let bin = dir.join("tools");
    std::fs::create_dir_all(&bin).unwrap();
    let path = bin.join(format!("fake-ls{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(env!("CARGO_BIN_EXE_ide-fake-lsp"), &path).unwrap();
    path
}

/// The declaration's server, with the program and identity the host
/// fills in after the user approved it.
fn declared(program: &Path, args: &[&str]) -> ServerConfig {
    let adapter = DeclaredAdapter {
        provider: ProviderId::parse("example.fake/server").unwrap(),
        extension: ide_contracts::ExtensionId::parse("example.fake").unwrap(),
        kind: DeclaredKind::LanguageServer,
        languages: vec![DeclaredLanguage {
            id: LanguageId::new("fakelang"),
            extensions: vec!["fk".into()],
            file_names: Vec::new(),
        }],
        tool: "fake-ls".into(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        initialization_options: Some(serde_json::json!({ "mode": "strict", "depth": 2 })),
        adapter_type: String::new(),
        launch: None,
    };
    let mut config = adapter.semantic().unwrap().server;
    assert_eq!(
        config.command,
        PathBuf::from("fake-ls"),
        "the manifest names a tool"
    );
    config.command = program.to_path_buf();
    config.approved = Some(ExecutableIdentity::of(program).unwrap().to_string());
    config
}

fn policy(grace_ms: u64, max_restarts: u32) -> ResourcePolicy {
    ResourcePolicy {
        idle_grace: Duration::from_millis(grace_ms),
        restart_backoff: Duration::from_millis(10),
        shutdown_timeout: Duration::from_millis(500),
        max_restarts,
        ..ResourcePolicy::default()
    }
}

fn key(root: &Path) -> ServiceKey {
    ServiceKey {
        root: root.to_path_buf(),
        server_id: "example.fake/server".into(),
        target: ide_languages::lsp::ExecutionTarget::Local,
    }
}

fn wait_for<T>(
    manager: &mut LanguageServiceManager,
    doc: &Document,
    mut done: impl FnMut(&ManagerEvent) -> Option<T>,
) -> T {
    // Generous: CI machines under load start servers slowly.
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        for event in manager.poll(Instant::now()) {
            if let ManagerEvent::Ready { key } = &event {
                for uri in manager.documents_awaiting_open(key) {
                    manager
                        .send_open(key, &uri, doc.revision().0 as i32, doc.text())
                        .unwrap();
                }
            }
            if let Some(value) = done(&event) {
                return value;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for language service event");
}

fn crash(manager: &mut LanguageServiceManager, root: &Path, doc: &mut Document) {
    let u = path_to_uri(&root.join("a.fk")).unwrap();
    let mut selection = Selection::caret(0);
    let changes = doc
        .execute(&mut selection, EditCommand::Insert("CRASH_NOW".into()))
        .unwrap();
    manager
        .change_document(&key(root), &u, doc.revision().0 as i32, &changes, || {
            doc.text()
        })
        .unwrap();
}

#[test]
fn options_are_sent_as_data_and_arguments_as_written() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    std::fs::create_dir_all(&root).unwrap();
    let program = installed(dir.path());
    let record = dir.path().join("messages.jsonl");
    let args_file = dir.path().join("args.txt");
    let record_text = record.to_string_lossy().into_owned();
    let args_text = args_file.to_string_lossy().into_owned();
    let hostile = ["$(touch pwned)", "a;b|c && d", "`id`", "--x=*"];
    let mut args = vec!["--record", &record_text, "--record-args", &args_text];
    args.extend(hostile);
    let config = declared(&program, &args);
    let mut manager = LanguageServiceManager::new(policy(60_000, 3), || {});
    let doc = Document::from_text("ERROR\n");
    let u = path_to_uri(&root.join("a.fk")).unwrap();
    manager
        .open_document(&key(&root), &config, u, "fakelang", 0, || doc.text())
        .unwrap();
    wait_for(&mut manager, &doc, |e| {
        matches!(e, ManagerEvent::Diagnostics { .. }).then_some(())
    });
    let received = std::fs::read_to_string(&args_file).unwrap();
    for arg in hostile {
        assert!(
            received.lines().any(|l| l == arg),
            "{arg} passed as written: {received}"
        );
    }
    assert!(!root.join("pwned").exists() && !dir.path().join("pwned").exists());
    let messages = std::fs::read_to_string(&record).unwrap();
    let initialize = messages
        .lines()
        .find(|l| l.contains("\"initialize\""))
        .expect("initialize recorded");
    let value: serde_json::Value = serde_json::from_str(initialize).unwrap();
    assert_eq!(
        value["params"]["initializationOptions"],
        serde_json::json!({ "mode": "strict", "depth": 2 })
    );
}

#[test]
fn a_replaced_program_is_not_restarted_after_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    std::fs::create_dir_all(&root).unwrap();
    let program = installed(dir.path());
    let config = declared(&program, &[]);
    let mut manager = LanguageServiceManager::new(policy(60_000, 3), || {});
    let mut doc = Document::from_text("fn a() {}\n");
    let u = path_to_uri(&root.join("a.fk")).unwrap();
    manager
        .open_document(&key(&root), &config, u, "fakelang", 0, || doc.text())
        .unwrap();
    wait_for(&mut manager, &doc, |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });

    // Crash, and restart while the program is unchanged.
    crash(&mut manager, &root, &mut doc);
    doc.undo().unwrap();
    wait_for(&mut manager, &doc, |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });
    assert_eq!(manager.spawn_count(), 2);

    // It crashes again and, before the restart, the program is replaced
    // (as an install does: a new file renamed over it). The restart
    // refuses it.
    // The backoff leaves time to replace the program (a copy of a large
    // binary) before the restart, even on a loaded machine.
    let mut slow = policy(60_000, 3);
    slow.restart_backoff = Duration::from_secs(3);
    manager.set_policy(slow);
    crash(&mut manager, &root, &mut doc);
    wait_for(&mut manager, &doc, |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Crashed { .. },
            ..
        } => Some(()),
        _ => None,
    });
    let mut bytes = std::fs::read(&program).unwrap();
    bytes.extend_from_slice(b"\0replaced");
    let staged = program.with_extension("new");
    std::fs::write(&staged, bytes).unwrap();
    std::fs::rename(&staged, &program).unwrap();
    let message = wait_for(&mut manager, &doc, |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Failed { message },
            ..
        } => Some(message.clone()),
        _ => None,
    });
    assert!(
        message.contains("changed since it was approved"),
        "{message}"
    );
    assert_eq!(manager.spawn_count(), 2, "the replaced program never ran");
}

#[test]
fn crash_loops_stop_at_the_restart_limit_and_idle_servers_stop() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("w");
    std::fs::create_dir_all(&root).unwrap();
    let program = installed(dir.path());
    let config = declared(&program, &[]);

    let mut manager = LanguageServiceManager::new(policy(60_000, 1), || {});
    let doc = Document::from_text("CRASH_NOW\n");
    let u = path_to_uri(&root.join("a.fk")).unwrap();
    manager
        .open_document(&key(&root), &config, u, "fakelang", 0, || doc.text())
        .unwrap();
    let message = wait_for(&mut manager, &doc, |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Failed { message },
            ..
        } => Some(message.clone()),
        _ => None,
    });
    assert_eq!(
        manager.spawn_count(),
        2,
        "one start and one restart; failed with: {message}"
    );

    let mut manager = LanguageServiceManager::new(policy(200, 3), || {});
    let doc = Document::from_text("fn a() {}\n");
    let u = path_to_uri(&root.join("b.fk")).unwrap();
    manager
        .open_document(&key(&root), &config, u.clone(), "fakelang", 0, || {
            doc.text()
        })
        .unwrap();
    wait_for(&mut manager, &doc, |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });
    manager.close_document(&key(&root), &u);
    wait_for(&mut manager, &doc, |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Stopped,
            ..
        } => Some(()),
        _ => None,
    });
    manager.poll(Instant::now());
    assert!(manager.pids().is_empty(), "the idle server stopped");
}

#[test]
fn a_hostile_declared_server_is_cut_off_like_any_other() {
    for (action, expected) in [
        ("oversized", "exceeds"),
        ("bad-json", "invalid JSON-RPC"),
        ("truncated", "ended inside"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("w");
        std::fs::create_dir_all(&root).unwrap();
        let program = installed(dir.path());
        let config = declared(&program, &["--after-init", action]);
        let mut manager = LanguageServiceManager::new(policy(60_000, 0), || {});
        let doc = Document::from_text("fn a() {}\n");
        let u = path_to_uri(&root.join("a.fk")).unwrap();
        manager
            .open_document(&key(&root), &config, u, "fakelang", 0, || doc.text())
            .unwrap();
        let message = wait_for(&mut manager, &doc, |e| match e {
            ManagerEvent::StateChanged {
                state: ServiceState::Failed { message },
                ..
            } => Some(message.clone()),
            _ => None,
        });
        assert!(message.contains(expected), "{action}: {message}");
    }
}
