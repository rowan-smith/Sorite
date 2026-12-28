//! Language-service lifecycle against the deterministic fake server.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_languages::lsp::ServerConfig;
use ide_languages::lsp::lsp_types::{Location, Position, Uri};
use ide_languages::lsp::semantic::{SemanticRequest, SemanticResponse};
use ide_languages::lsp::{
    LanguageServiceManager, ManagerEvent, ResourcePolicy, ServiceKey, ServiceState, path_to_uri,
};
use ide_text::{Document, EditCommand, Selection, Utf16Position};

fn definition(
    manager: &mut LanguageServiceManager,
    key: &ServiceKey,
    uri: &Uri,
    at: Utf16Position,
    tag: u64,
) -> Result<u64, ide_languages::lsp::ServiceError> {
    let position = Position::new(at.line, at.character);
    manager.request(key, uri, &SemanticRequest::Definition { position }, tag)
}

fn locations(result: &Result<SemanticResponse, String>) -> Result<Vec<Location>, String> {
    match result {
        Ok(SemanticResponse::Locations(l)) => Ok(l.clone()),
        Ok(other) => panic!("not locations: {other:?}"),
        Err(e) => Err(e.clone()),
    }
}

fn fake_server(args: &[&str]) -> ServerConfig {
    ServerConfig {
        id: "fake".into(),
        command: PathBuf::from(env!("CARGO_BIN_EXE_ide-fake-lsp")),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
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
        readiness: ide_languages::lsp::ServerReadiness::Running,
    }
}

fn policy(grace_ms: u64) -> ResourcePolicy {
    ResourcePolicy {
        idle_grace: Duration::from_millis(grace_ms),
        restart_backoff: Duration::from_millis(10),
        shutdown_timeout: Duration::from_millis(500),
        ..ResourcePolicy::default()
    }
}

fn key(root: &Path) -> ServiceKey {
    ServiceKey {
        root: root.to_path_buf(),
        server_id: "fake".into(),
        target: ide_languages::lsp::ExecutionTarget::Local,
    }
}

/// Poll until `done` returns a value, re-sending didOpen on Ready like the core does.
fn wait_for<T>(
    manager: &mut LanguageServiceManager,
    texts: &[(Uri, &Document)],
    mut done: impl FnMut(&ManagerEvent) -> Option<T>,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        for event in manager.poll(Instant::now()) {
            if let ManagerEvent::Ready { key } = &event {
                for uri in manager.documents_awaiting_open(key) {
                    let doc = texts.iter().find(|(u, _)| *u == uri).expect("known doc").1;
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

fn uri(root: &Path, name: &str) -> Uri {
    path_to_uri(&root.join(name)).unwrap()
}

#[test]
fn starts_lazily_shares_one_server_and_reports_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = fake_server(&[]);
    let mut manager = LanguageServiceManager::new(policy(60_000), || {});
    assert_eq!(
        manager.spawn_count(),
        0,
        "nothing starts before a document needs it"
    );
    assert!(manager.statuses().is_empty());

    // 'é' and '😀' make UTF-16 columns differ from char and byte columns.
    let a = Document::from_text("let é😀 = ERROR;\n");
    let b = Document::from_text("fn helper() {}\n");
    let (ua, ub) = (uri(root, "a.rs"), uri(root, "b.rs"));
    let docs = [(ua.clone(), &a), (ub.clone(), &b)];
    manager
        .open_document(&key(root), &config, ua.clone(), "rust", 0, || a.text())
        .unwrap();
    manager
        .open_document(&key(root), &config, ub.clone(), "rust", 0, || b.text())
        .unwrap();
    assert_eq!(
        manager.spawn_count(),
        1,
        "documents share the workspace service"
    );

    let diagnostics = wait_for(&mut manager, &docs, |event| match event {
        ManagerEvent::Diagnostics {
            uri, diagnostics, ..
        } if *uri == ua => Some(diagnostics.clone()),
        _ => None,
    });
    assert_eq!(diagnostics.len(), 1);
    // "let é😀 = " is 9 chars but 10 UTF-16 units.
    assert_eq!(diagnostics[0].range.start.character, 10);
    assert_eq!(diagnostics[0].range.end.character, 15);
    let status = manager.status(&key(root)).unwrap();
    assert_eq!(status.state, ServiceState::Running);
    assert_eq!(status.documents, 2);
    assert!(status.pid.is_some());
}

#[test]
fn incremental_changes_and_definition() {
    for args in [&[][..], &["--full-sync"][..]] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let config = fake_server(args);
        let mut manager = LanguageServiceManager::new(policy(60_000), || {});
        let mut doc = Document::from_text("fn target() {}\nfn main() { }\n");
        let u = uri(root, "main.rs");
        manager
            .open_document(&key(root), &config, u.clone(), "rust", 0, || doc.text())
            .unwrap();
        wait_for(&mut manager, &[(u.clone(), &doc)], |event| {
            matches!(event, ManagerEvent::Diagnostics { .. }).then_some(())
        });

        // Insert a call containing an error marker inside main's body.
        let mut selection =
            Selection::caret(doc.position_to_char(ide_text::TextPosition::new(1, 12)));
        let changes = doc
            .execute(
                &mut selection,
                EditCommand::Insert("target(); ERROR".into()),
            )
            .unwrap();
        let version = doc.revision().0 as i32;
        manager
            .change_document(&key(root), &u, version, &changes, || doc.text())
            .unwrap();
        let (got_version, count) =
            wait_for(&mut manager, &[(u.clone(), &doc)], |event| match event {
                ManagerEvent::Diagnostics {
                    version,
                    diagnostics,
                    ..
                } if *version == Some(version_of(&doc)) => Some((*version, diagnostics.len())),
                _ => None,
            });
        assert_eq!(got_version, Some(version));
        assert_eq!(count, 1, "server saw the edit ({args:?})");

        definition(
            &mut manager,
            &key(root),
            &u,
            Utf16Position {
                line: 1,
                character: 14,
            },
            7,
        )
        .unwrap();
        let locations = wait_for(&mut manager, &[(u.clone(), &doc)], |event| match event {
            ManagerEvent::Semantic { tag: 7, result, .. } => Some(locations(result)),
            _ => None,
        })
        .unwrap();
        assert_eq!(locations.len(), 1);
        assert_eq!(locations[0].range.start.line, 0);
        assert_eq!(locations[0].range.start.character, 3);
    }
}

fn version_of(doc: &Document) -> i32 {
    doc.revision().0 as i32
}

#[test]
fn idle_services_are_released_after_grace_and_reused_within_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = fake_server(&[]);
    let mut manager = LanguageServiceManager::new(policy(300), || {});
    let doc = Document::from_text("fn a() {}\n");
    let u = uri(root, "a.rs");
    let docs = [(u.clone(), &doc)];

    manager
        .open_document(&key(root), &config, u.clone(), "rust", 0, || doc.text())
        .unwrap();
    wait_for(&mut manager, &docs, |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });

    // Rapid close/reopen inside the grace period reuses the process.
    manager.close_document(&key(root), &u);
    manager.poll(Instant::now());
    manager
        .open_document(&key(root), &config, u.clone(), "rust", 0, || doc.text())
        .unwrap();
    assert_eq!(manager.spawn_count(), 1);
    assert_eq!(
        manager.status(&key(root)).unwrap().state,
        ServiceState::Running
    );

    // After the grace period the service shuts down cleanly and is removed.
    manager.close_document(&key(root), &u);
    wait_for(&mut manager, &docs, |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Stopped,
            ..
        } => Some(()),
        _ => None,
    });
    manager.poll(Instant::now());
    assert!(
        manager.status(&key(root)).is_none(),
        "stopped service is forgotten"
    );
    assert!(manager.pids().is_empty());

    // Opening again starts a fresh server.
    manager
        .open_document(&key(root), &config, u.clone(), "rust", 0, || doc.text())
        .unwrap();
    assert_eq!(manager.spawn_count(), 2);
}

/// P4-010: after an idle unload, the next request needs no action from the
/// person: reopening the document starts the server again, and a request
/// made while it starts is answered once it is ready.
#[test]
fn a_request_after_an_idle_unload_restarts_the_server_and_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = fake_server(&[]);
    let mut manager = LanguageServiceManager::new(policy(100), || {});
    let doc = Document::from_text("fn target() {}\nfn main() { target(); }\n");
    let u = uri(root, "main.rs");
    let docs = [(u.clone(), &doc)];
    manager
        .open_document(&key(root), &config, u.clone(), "rust", 0, || doc.text())
        .unwrap();
    wait_for(&mut manager, &docs, |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });
    let first = manager.pids();
    manager.close_document(&key(root), &u);
    wait_for(&mut manager, &docs, |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Stopped,
            ..
        } => Some(()),
        _ => None,
    });
    manager.poll(Instant::now());
    assert!(manager.pids().is_empty(), "unloaded after the idle grace");

    // Next use: open and ask at once, while the server is starting.
    manager
        .open_document(&key(root), &config, u.clone(), "rust", 0, || doc.text())
        .unwrap();
    let at = Utf16Position {
        line: 1,
        character: 13,
    };
    definition(&mut manager, &key(root), &u, at, 99).unwrap();
    let found = wait_for(&mut manager, &docs, |e| match e {
        ManagerEvent::Semantic {
            tag: 99, result, ..
        } => Some(locations(result)),
        _ => None,
    })
    .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].range.start.line, 0);
    assert_eq!(manager.spawn_count(), 2);
    assert_ne!(manager.pids(), first);
}

#[test]
fn missing_server_is_reported_once_and_not_retried() {
    let dir = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        id: "fake".into(),
        command: PathBuf::from("definitely-not-an-installed-language-server"),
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
        readiness: ide_languages::lsp::ServerReadiness::Running,
    };
    let mut manager = LanguageServiceManager::new(policy(100), || {});
    let u = uri(dir.path(), "a.rs");
    // The process is started off the calling thread, so opening returns
    // at once and the failure arrives as an event.
    manager
        .open_document(&key(dir.path()), &config, u.clone(), "rust", 0, String::new)
        .unwrap();
    let message = wait_for(&mut manager, &[], |event| match event {
        ManagerEvent::StateChanged {
            state: ServiceState::Failed { message },
            ..
        } => Some(message.clone()),
        _ => None,
    });
    assert!(message.contains("not found"), "{message}");
    let err = manager
        .open_document(&key(dir.path()), &config, u, "rust", 0, String::new)
        .unwrap_err();
    assert!(err.to_string().contains("unavailable"));
    assert_eq!(manager.spawn_count(), 0);
    assert!(matches!(
        manager.status(&key(dir.path())).unwrap().state,
        ServiceState::Failed { .. }
    ));
    // Not retried: no further state changes.
    std::thread::sleep(Duration::from_millis(100));
    assert!(manager.poll(Instant::now()).is_empty());
}

#[test]
fn crashed_server_restarts_while_documents_need_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = fake_server(&[]);
    let mut manager = LanguageServiceManager::new(policy(60_000), || {});
    let mut doc = Document::from_text("fn a() {}\n");
    let u = uri(root, "a.rs");
    manager
        .open_document(&key(root), &config, u.clone(), "rust", 0, || doc.text())
        .unwrap();
    wait_for(&mut manager, &[(u.clone(), &doc)], |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });

    let mut selection = Selection::caret(0);
    let changes = doc
        .execute(&mut selection, EditCommand::Insert("CRASH_NOW".into()))
        .unwrap();
    manager
        .change_document(&key(root), &u, doc.revision().0 as i32, &changes, || {
            doc.text()
        })
        .unwrap();
    let message = wait_for(&mut manager, &[(u.clone(), &doc)], |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Crashed { message },
            ..
        } => Some(message.clone()),
        _ => None,
    });
    assert!(message.contains("exited unexpectedly"), "{message}");

    // The buffer is untouched by the crash; remove the trigger so the restart survives.
    assert!(doc.text().starts_with("CRASH_NOW"));
    doc.undo().unwrap();
    wait_for(&mut manager, &[(u.clone(), &doc)], |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });
    assert_eq!(manager.spawn_count(), 2);
    assert_eq!(
        manager.status(&key(root)).unwrap().state,
        ServiceState::Running
    );
}

#[test]
fn repeated_crashes_give_up() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = fake_server(&[]);
    let mut policy = policy(60_000);
    policy.max_restarts = 1;
    let mut manager = LanguageServiceManager::new(policy, || {});
    let doc = Document::from_text("CRASH_NOW\n");
    let u = uri(root, "a.rs");
    manager
        .open_document(&key(root), &config, u.clone(), "rust", 0, || doc.text())
        .unwrap();
    wait_for(&mut manager, &[(u.clone(), &doc)], |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Failed { .. },
            ..
        } => Some(()),
        _ => None,
    });
    assert_eq!(
        manager.spawn_count(),
        2,
        "one initial start plus one restart"
    );
}

#[test]
fn shutdown_all_terminates_every_server() {
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let config = fake_server(&[]);
    let mut manager = LanguageServiceManager::new(policy(60_000), || {});
    let doc = Document::from_text("fn a() {}\n");
    let ua = uri(dir_a.path(), "a.rs");
    let ub = uri(dir_b.path(), "b.rs");
    manager
        .open_document(&key(dir_a.path()), &config, ua.clone(), "rust", 0, || {
            doc.text()
        })
        .unwrap();
    manager
        .open_document(&key(dir_b.path()), &config, ub.clone(), "rust", 0, || {
            doc.text()
        })
        .unwrap();
    assert_eq!(manager.spawn_count(), 2, "one service per workspace root");
    let docs = [(ua, &doc), (ub, &doc)];
    let mut ready = 0;
    wait_for(&mut manager, &docs, |e| {
        if matches!(e, ManagerEvent::Ready { .. }) {
            ready += 1;
        }
        (ready == 2).then_some(())
    });
    let started = Instant::now();
    manager.shutdown_all(Duration::from_secs(2));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "orderly shutdown completes promptly"
    );
    assert!(manager.statuses().is_empty());
}

/// Linux: whether `pid` is a live (non-zombie) process.
#[cfg(target_os = "linux")]
fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        let state = stat.rsplit(')').next().unwrap_or("").trim_start();
        !state.starts_with('Z') && !state.starts_with('X')
    })
}

#[cfg(target_os = "linux")]
fn wait_dead(pid: u32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[cfg(target_os = "linux")]
fn read_pid(path: &Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse()
        {
            return pid;
        }
        assert!(Instant::now() < deadline, "server did not start its child");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn shutdown_and_stop_leave_no_descendants() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("child.pid");
    let pid_arg = pid_file.to_str().unwrap();
    for ignore_shutdown in [false, true] {
        let _ = std::fs::remove_file(&pid_file);
        let mut args = vec!["--spawn-child", pid_arg];
        if ignore_shutdown {
            args.push("--ignore-shutdown");
        }
        let config = fake_server(&args);
        let mut manager = LanguageServiceManager::new(policy(60_000), || {});
        let doc = Document::from_text("fn a() {}\n");
        let u = uri(dir.path(), "a.rs");
        manager
            .open_document(&key(dir.path()), &config, u.clone(), "rust", 0, || {
                doc.text()
            })
            .unwrap();
        wait_for(&mut manager, &[(u.clone(), &doc)], |e| {
            matches!(e, ManagerEvent::Ready { .. }).then_some(())
        });
        let server = manager.pids()[0];
        let child = read_pid(&pid_file);
        assert!(alive(child));
        let started = Instant::now();
        manager.shutdown_all(Duration::from_secs(1));
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "bounded shutdown (ignore_shutdown={ignore_shutdown})"
        );
        assert!(wait_dead(server), "server survived");
        assert!(wait_dead(child), "grandchild survived");
    }

    // `stop` (as on trust revocation) of a server that ignores shutdown:
    // killed after the deadline, together with its child, never restarted.
    let _ = std::fs::remove_file(&pid_file);
    let config = fake_server(&["--spawn-child", pid_arg, "--ignore-shutdown"]);
    let mut manager = LanguageServiceManager::new(policy(60_000), || {});
    let doc = Document::from_text("fn a() {}\n");
    let u = uri(dir.path(), "a.rs");
    let k = key(dir.path());
    manager
        .open_document(&k, &config, u.clone(), "rust", 0, || doc.text())
        .unwrap();
    wait_for(&mut manager, &[(u.clone(), &doc)], |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });
    let child = read_pid(&pid_file);
    manager.stop(&k);
    wait_for(&mut manager, &[(u.clone(), &doc)], |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Stopped,
            ..
        } => Some(()),
        _ => None,
    });
    assert!(wait_dead(child));
    let deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < deadline {
        manager.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        manager.spawn_count(),
        1,
        "a stopped service is not restarted"
    );
    assert!(manager.pids().is_empty());
}

#[test]
fn service_limit_evicts_only_idle_services_and_reports_when_full() {
    let dirs: Vec<_> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
    let config = fake_server(&[]);
    let mut policy = policy(60_000);
    policy.max_running = 2;
    let mut manager = LanguageServiceManager::new(policy, || {});
    let doc = Document::from_text("fn a() {}\n");
    let uris: Vec<_> = dirs.iter().map(|d| uri(d.path(), "a.rs")).collect();
    let texts: Vec<_> = uris.iter().map(|u| (u.clone(), &doc)).collect();
    for (dir, u) in dirs.iter().zip(&uris).take(2) {
        manager
            .open_document(&key(dir.path()), &config, u.clone(), "rust", 0, || {
                doc.text()
            })
            .unwrap();
    }
    let mut ready = 0;
    wait_for(&mut manager, &texts, |e| {
        if matches!(e, ManagerEvent::Ready { .. }) {
            ready += 1;
        }
        (ready == 2).then_some(())
    });
    // Both services have open documents: the third is refused.
    let err = manager
        .open_document(
            &key(dirs[2].path()),
            &config,
            uris[2].clone(),
            "rust",
            0,
            || doc.text(),
        )
        .unwrap_err();
    assert!(err.to_string().contains("limit of 2"), "{err}");
    assert_eq!(manager.spawn_count(), 2);

    // Closing the first makes it idle and therefore evictable.
    manager.close_document(&key(dirs[0].path()), &uris[0]);
    manager
        .open_document(
            &key(dirs[2].path()),
            &config,
            uris[2].clone(),
            "rust",
            0,
            || doc.text(),
        )
        .unwrap();
    assert_eq!(manager.spawn_count(), 3);
    let first = manager.status(&key(dirs[0].path())).map(|s| s.state);
    assert!(
        matches!(
            first,
            Some(ServiceState::Stopping | ServiceState::Stopped) | None
        ),
        "{first:?}"
    );
    manager.shutdown_all(Duration::from_secs(2));
}

// ---- bounded transport ----------------------------------------------------

use ide_languages::lsp::TransportLimits;

/// Start one service with `args` under `policy` and wait until it is ready.
fn ready_service(
    root: &Path,
    args: &[&str],
    policy: ResourcePolicy,
    doc: &Document,
) -> (LanguageServiceManager, ServiceKey, Uri) {
    let config = fake_server(args);
    let mut manager = LanguageServiceManager::new(policy, || {});
    let k = key(root);
    let u = uri(root, "a.rs");
    manager
        .open_document(&k, &config, u.clone(), "rust", 0, || doc.text())
        .unwrap();
    wait_for(&mut manager, &[(u.clone(), doc)], |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });
    (manager, k, u)
}

#[test]
fn malformed_frames_close_the_connection_with_a_reason() {
    for (action, expected) in [
        ("oversized", "exceeds"),
        ("bad-json", "invalid JSON-RPC"),
        ("bad-header", "duplicate Content-Length"),
        ("truncated", "ended inside"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut policy = policy(60_000);
        policy.max_restarts = 0;
        let doc = Document::from_text("fn a() {}\n");
        let (mut manager, _, u) =
            ready_service(dir.path(), &["--after-init", action], policy, &doc);
        let message = wait_for(&mut manager, &[(u, &doc)], |e| match e {
            ManagerEvent::StateChanged {
                state: ServiceState::Failed { message },
                ..
            } => Some(message.clone()),
            _ => None,
        });
        assert!(message.contains(expected), "{action}: {message}");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !manager.pids().is_empty() && Instant::now() < deadline {
            manager.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(manager.pids().is_empty(), "{action}: process still tracked");
    }
}

#[test]
fn unknown_responses_are_ignored_and_server_requests_refused() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("received.jsonl");
    let doc = Document::from_text("fn a() {}\n");
    let (mut manager, k, u) = ready_service(
        dir.path(),
        &[
            "--after-init",
            "unknown",
            "--record",
            record.to_str().unwrap(),
        ],
        policy(60_000),
        &doc,
    );
    // The client says it handles server refresh requests; servers send
    // none without it.
    let initialize = std::fs::read_to_string(&record)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .find(|m| m["method"] == "initialize")
        .expect("initialize recorded");
    let workspace = &initialize["params"]["capabilities"]["workspace"];
    for kind in ["inlayHint", "codeLens", "semanticTokens"] {
        assert_eq!(
            workspace[kind]["refreshSupport"], true,
            "{kind}: {workspace}"
        );
    }
    // The client answers workspace/applyEdit without applying it.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        manager.poll(Instant::now());
        let text = std::fs::read_to_string(&record).unwrap_or_default();
        if text.contains("\"server-1\"") {
            assert!(text.contains("\"applied\":false"), "{text}");
            break;
        }
        assert!(Instant::now() < deadline, "no reply to the server request");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(
        manager.status(&k).unwrap().state,
        ServiceState::Running
    ));
    manager.close_document(&k, &u);
    manager.shutdown_all(Duration::from_secs(2));
}

#[test]
fn a_flooding_server_does_not_starve_another_and_order_is_kept() {
    let flood_dir = tempfile::tempdir().unwrap();
    let quiet_dir = tempfile::tempdir().unwrap();
    let mut policy = policy(60_000);
    policy.max_events_per_poll = 20;
    policy.transport.max_queued_events = 8;
    let mut manager = LanguageServiceManager::new(policy, || {});
    let doc = Document::from_text("fn a() {}\n");
    let flood_uri = uri(flood_dir.path(), "a.rs");
    let quiet_uri = uri(quiet_dir.path(), "a.rs");
    let quiet_key = key(quiet_dir.path());
    manager
        .open_document(
            &quiet_key,
            &fake_server(&[]),
            quiet_uri.clone(),
            "rust",
            0,
            || doc.text(),
        )
        .unwrap();
    manager
        .open_document(
            &key(flood_dir.path()),
            &fake_server(&["--after-init", "flood:3000"]),
            flood_uri.clone(),
            "rust",
            0,
            || doc.text(),
        )
        .unwrap();
    let texts = [(flood_uri, &doc), (quiet_uri.clone(), &doc)];
    // The flood can begin in the same poll as readiness, so keep every
    // event of every batch rather than stopping at the second `Ready`.
    let mut ready = 0;
    let mut flood_seen = Vec::new();
    let until = Instant::now() + Duration::from_secs(10);
    while ready < 2 {
        assert!(Instant::now() < until, "services never became ready");
        for event in manager.poll(Instant::now()) {
            match &event {
                ManagerEvent::Ready { key } => {
                    ready += 1;
                    for uri in manager.documents_awaiting_open(key) {
                        let d = texts.iter().find(|(u, _)| *u == uri).unwrap().1;
                        manager.send_open(key, &uri, 0, d.text()).unwrap();
                    }
                }
                ManagerEvent::Diagnostics { uri, .. } => {
                    if let Some(i) = uri.as_str().strip_prefix("file:///flood/") {
                        flood_seen.push(i.parse::<usize>().unwrap());
                    }
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    let mut edited = Document::from_text(&doc.text());
    let change = edited.reload_from_bytes(b"fn a() { ERROR }\n").unwrap();
    manager
        .change_document(&quiet_key, &quiet_uri, 1, &[change], || edited.text())
        .unwrap();

    let mut quiet_answered_at = None;
    let mut saw_backlog = false;
    let deadline = Instant::now() + Duration::from_secs(20);
    while flood_seen.len() < 3000 && Instant::now() < deadline {
        let events = manager.poll(Instant::now());
        assert!(events.len() <= 20 + 4, "per-poll budget respected");
        saw_backlog |= manager.has_backlog();
        for event in events {
            if let ManagerEvent::Diagnostics {
                uri, diagnostics, ..
            } = event
            {
                if let Some(i) = uri.as_str().strip_prefix("file:///flood/") {
                    flood_seen.push(i.parse::<usize>().unwrap());
                } else if uri == quiet_uri && !diagnostics.is_empty() {
                    quiet_answered_at.get_or_insert(flood_seen.len());
                }
            }
        }
    }
    assert!(saw_backlog, "the flood exceeded one poll's budget");
    assert_eq!(flood_seen.len(), 3000, "every flood event delivered");
    assert!(flood_seen.windows(2).all(|w| w[0] < w[1]), "order kept");
    let at = quiet_answered_at.expect("quiet server answered");
    assert!(
        at < 3000,
        "quiet server answered during the flood (after {at})"
    );
    manager.shutdown_all(Duration::from_secs(2));
}

#[test]
fn requests_time_out_once_are_cancelled_and_pending_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("received.jsonl");
    let mut policy = policy(60_000);
    policy.request_timeout = Duration::from_millis(100);
    policy.transport.max_pending_requests = 2;
    let doc = Document::from_text("fn a() {}\n");
    let (mut manager, k, u) = ready_service(
        dir.path(),
        &[
            "--never-answer-definition",
            "--record",
            record.to_str().unwrap(),
        ],
        policy,
        &doc,
    );
    let position = Utf16Position {
        line: 0,
        character: 3,
    };
    definition(&mut manager, &k, &u, position, 1).unwrap();
    definition(&mut manager, &k, &u, position, 2).unwrap();
    let err = definition(&mut manager, &k, &u, position, 3).unwrap_err();
    assert!(err.to_string().contains("pending requests"), "{err}");

    let mut timeouts = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        for event in manager.poll(Instant::now()) {
            if let ManagerEvent::Semantic { tag, result, .. } = event {
                assert!(result.is_err());
                timeouts.push(tag);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    timeouts.sort_unstable();
    assert_eq!(timeouts, [1, 2], "each request timed out exactly once");
    let received = std::fs::read_to_string(&record).unwrap();
    assert_eq!(received.matches("$/cancelRequest").count(), 2, "{received}");
    // Room again after the timeouts.
    definition(&mut manager, &k, &u, position, 4).unwrap();
    manager.shutdown_all(Duration::from_secs(2));
}

#[test]
fn a_full_outbound_queue_restarts_and_resynchronises_instead_of_dropping_edits() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("stopped-once");
    let record = dir.path().join("record.jsonl");
    let mut policy = policy(60_000);
    policy.transport = TransportLimits {
        max_outbound_messages: 2,
        max_outbound_bytes: 1 << 20,
        ..TransportLimits::default()
    };
    // The canonical document: edited for real, so its text and revision
    // are what the replacement server must receive.
    let mut doc = Document::from_text("fn a() {}\n");
    let stop_once = format!("stop-reading-once:{}", marker.display());
    let record_arg = record.display().to_string();
    let (mut manager, k, u) = ready_service(
        dir.path(),
        &[
            "--full-sync",
            "--after-init",
            &stop_once,
            "--record",
            &record_arg,
        ],
        policy,
        &doc,
    );
    // The first server must have stopped reading before the flood. On a
    // busy machine it could be replaced before it got there, and then its
    // replacement was the one that stopped (seen under load, P4-037).
    let deadline = Instant::now() + Duration::from_secs(10);
    while !marker.exists() {
        assert!(Instant::now() < deadline, "the server never stopped");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Large edits fill the pipe of the server that stopped reading, then
    // the bounded queue.
    let chunk = "x".repeat(200_000);
    let mut refused = false;
    for _ in 0..200 {
        let mut selection = Selection::caret(doc.len_chars());
        let changes = doc
            .execute(&mut selection, EditCommand::Insert(chunk.clone()))
            .unwrap();
        let version = doc.revision().0 as i32;
        if manager
            .change_document(&k, &u, version, &changes, || doc.text())
            .is_err()
        {
            refused = true;
            break;
        }
    }
    assert!(refused, "the queue limit was reached");
    // One more edit after the refusal must not be lost either.
    let mut selection = Selection::caret(0);
    doc.execute(&mut selection, EditCommand::Insert("// latest\n".into()))
        .unwrap();
    let message = wait_for(&mut manager, &[(u.clone(), &doc)], |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Crashed { message },
            ..
        } => Some(message.clone()),
        _ => None,
    });
    assert!(message.contains("resynchronise"), "{message}");
    // The replacement opens the document from the current canonical text.
    wait_for(&mut manager, &[(u.clone(), &doc)], |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });
    assert_eq!(manager.spawn_count(), 2);
    let expected_version = doc.revision().0 as i64;
    let expected_text = doc.text();
    let deadline = Instant::now() + Duration::from_secs(10);
    let reopened = loop {
        let log = std::fs::read_to_string(&record).unwrap_or_default();
        let found = log
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .rfind(|m| m["method"] == "textDocument/didOpen");
        if let Some(open) = found
            && open["params"]["textDocument"]["version"] == expected_version
        {
            break open;
        }
        assert!(
            Instant::now() < deadline,
            "no didOpen with the latest version"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        reopened["params"]["textDocument"]["text"].as_str(),
        Some(expected_text.as_str())
    );
    assert!(expected_text.starts_with("// latest\n"));
    manager.shutdown_all(Duration::from_secs(2));
}

#[test]
fn a_server_choosing_an_unoffered_position_encoding_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let config = fake_server(&["--position-encoding", "utf-8"]);
    let mut manager = LanguageServiceManager::new(policy(100), || {});
    let doc = Document::from_text("fn a() {}\n");
    let u = uri(dir.path(), "a.rs");
    manager
        .open_document(&key(dir.path()), &config, u.clone(), "rust", 0, || {
            doc.text()
        })
        .unwrap();
    let message = wait_for(&mut manager, &[(u, &doc)], |event| match event {
        ManagerEvent::StateChanged {
            state: ServiceState::Failed { message },
            ..
        } => Some(message.clone()),
        ManagerEvent::Ready { .. } => panic!("accepted a utf-8 server"),
        _ => None,
    });
    assert!(message.contains("utf-8"), "{message}");
    manager.shutdown_all(Duration::from_secs(2));
}

fn two_floods(
    policy: ResourcePolicy,
    count: usize,
) -> (LanguageServiceManager, Vec<(tempfile::TempDir, ServiceKey)>) {
    let mut manager = LanguageServiceManager::new(policy, || {});
    let doc = Document::from_text("fn a() {}\n");
    let flood = format!("flood:{count}");
    let mut services = Vec::new();
    for _ in 0..2 {
        let dir = tempfile::tempdir().unwrap();
        let k = key(dir.path());
        manager
            .open_document(
                &k,
                &fake_server(&["--after-init", &flood]),
                uri(dir.path(), "a.rs"),
                "rust",
                0,
                || doc.text(),
            )
            .unwrap();
        services.push((dir, k));
    }
    (manager, services)
}

fn wait_until(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn flood_diagnostics(events: &[ManagerEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, ManagerEvent::Diagnostics { uri, .. } if uri.as_str().starts_with("file:///flood/")))
        .count()
}

/// Bytes small enough that only a few flood messages fit.
fn byte_limited_policy() -> ResourcePolicy {
    let mut policy = policy(60_000);
    policy.max_inbound_bytes = 8 * 1024;
    policy.transport.max_inbound_bytes = 6 * 1024;
    policy.transport.max_queued_events = 10_000; // bytes are the limit here
    policy
}

#[test]
fn inbound_memory_is_bounded_across_services_and_fully_released() {
    let (mut manager, services) = two_floods(byte_limited_policy(), 1500);
    // Start both, then stop polling while they flood.
    let early = poll_until_ready(&mut manager, &services);
    let budget = std::sync::Arc::clone(manager.inbound_budget());
    std::thread::sleep(Duration::from_millis(300));
    let used = budget.used();
    assert!(used <= 8 * 1024, "shared budget exceeded: {used}");
    assert!(
        used > 6 * 1024,
        "both connections hold memory, so the shared limit is what binds: {used}"
    );
    // Draining delivers everything (no deadlock) and releases everything.
    // Messages polled while waiting for the second server count too.
    let mut delivered = early;
    wait_until(|| {
        delivered += flood_diagnostics(&manager.poll(Instant::now()));
        assert!(budget.used() <= 8 * 1024);
        delivered == 3000
    });
    wait_until(|| budget.used() == 0);
    manager.shutdown_all(Duration::from_secs(2));
}

fn poll_until_ready(
    manager: &mut LanguageServiceManager,
    services: &[(tempfile::TempDir, ServiceKey)],
) -> usize {
    let mut ready = 0;
    // The first server may start flooding before the second is ready;
    // return how many flood messages were delivered meanwhile.
    let mut flooded = 0;
    wait_until(|| {
        let events = manager.poll(Instant::now());
        flooded += flood_diagnostics(&events);
        ready += events
            .iter()
            .filter(|e| matches!(e, ManagerEvent::Ready { .. }))
            .count();
        ready == services.len()
    });
    flooded
}

#[cfg(unix)]
fn kill_server(manager: &LanguageServiceManager, k: &ServiceKey) {
    let pid = manager.status(k).and_then(|s| s.pid).expect("running");
    let status = std::process::Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

#[cfg(unix)]
#[test]
fn a_dead_server_is_seen_while_its_queue_is_full_and_its_memory_is_released() {
    let mut policy = policy(60_000);
    policy.transport.max_queued_events = 4;
    policy.max_restarts = 0;
    let (mut manager, services) = two_floods(policy, 100_000);
    poll_until_ready(&mut manager, &services);
    let budget = std::sync::Arc::clone(manager.inbound_budget());
    // Saturate: nobody polls, both queues fill and the readers block.
    std::thread::sleep(Duration::from_millis(200));
    assert!(budget.used() > 0);
    let (_, dead) = &services[0];
    kill_server(&manager, dead);
    // The exit is reported out of band; one poll observes it although the
    // queue in front of it is full.
    wait_until(|| {
        manager
            .poll(Instant::now())
            .iter()
            .any(|e| matches!(e, ManagerEvent::StateChanged { key, state: ServiceState::Failed { .. } } if key == dead))
    });
    // Cancellation: stopping the other (still flooding) service releases
    // its queued and in-flight reservations too.
    let (_, alive) = &services[1];
    manager.stop(alive);
    wait_until(|| {
        let _ = manager.poll(Instant::now());
        budget.used() == 0
    });
    manager.shutdown_all(Duration::from_secs(2));
}

#[test]
fn requests_expire_at_the_scheduled_wakeup_without_continuous_polling() {
    let dir = tempfile::tempdir().unwrap();
    let mut policy = policy(60_000);
    policy.request_timeout = Duration::from_millis(300);
    let doc = Document::from_text("fn a() {}\n");
    let (mut manager, k, u) =
        ready_service(dir.path(), &["--never-answer-definition"], policy, &doc);
    let sent = Instant::now();
    definition(&mut manager, &k, &u, Utf16Position::default(), 42).unwrap();
    // The only wakeup the UI would schedule is the request deadline.
    let deadline = manager.next_deadline().expect("a deadline");
    assert!(deadline <= sent + Duration::from_millis(300) + Duration::from_millis(50));
    assert!(deadline >= sent + Duration::from_millis(250));
    std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
    // A single poll at that time completes the request.
    let events = manager.poll(Instant::now());
    assert!(
        events.iter().any(|e| matches!(
            e,
            ManagerEvent::Semantic { tag: 42, result: Err(m), .. } if m.contains("in time")
        )),
        "{events:?}"
    );
    assert_eq!(manager.next_deadline(), None, "nothing else is pending");
    manager.shutdown_all(Duration::from_secs(2));
}

fn completions(events: &[ManagerEvent], tag: u64) -> Vec<Result<usize, String>> {
    events
        .iter()
        .filter_map(|e| match e {
            ManagerEvent::Semantic { tag: t, result, .. } if *t == tag => {
                Some(locations(result).map(|l| l.len()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn every_accepted_request_completes_exactly_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut policy = policy(60_000);
    policy.request_timeout = Duration::from_millis(200);
    policy.transport.max_pending_requests = 1;
    let doc = Document::from_text("fn a() {}\n");
    let (mut manager, k, u) =
        ready_service(dir.path(), &["--never-answer-definition"], policy, &doc);
    let texts = [(u.clone(), &doc)];
    let mut all = Vec::new();
    let settle = |manager: &mut LanguageServiceManager, all: &mut Vec<ManagerEvent>| {
        let end = Instant::now() + Duration::from_millis(400);
        while Instant::now() < end {
            all.extend(manager.poll(Instant::now()));
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    // Keeps every event (completions included) while waiting for readiness.
    let ready = |manager: &mut LanguageServiceManager, all: &mut Vec<ManagerEvent>| {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            assert!(Instant::now() < end, "service never became ready");
            let mut done = false;
            for event in manager.poll(Instant::now()) {
                if let ManagerEvent::Ready { key } = &event {
                    for uri in manager.documents_awaiting_open(key) {
                        let (_, d) = texts.iter().find(|(x, _)| *x == uri).unwrap();
                        manager.send_open(key, &uri, 0, d.text()).unwrap();
                    }
                    done = true;
                }
                all.push(event);
            }
            if done {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let at = Utf16Position::default();

    // Cancelled.
    definition(&mut manager, &k, &u, at, 1).unwrap();
    // Overload: not accepted, so never completed.
    assert!(definition(&mut manager, &k, &u, at, 2).is_err());
    manager.cancel(&k, 1);
    manager.cancel(&k, 1); // twice: still one completion
    settle(&mut manager, &mut all);
    // Timed out.
    definition(&mut manager, &k, &u, at, 3).unwrap();
    settle(&mut manager, &mut all);
    // Restarted.
    definition(&mut manager, &k, &u, at, 4).unwrap();
    manager.restart(&k).unwrap();
    ready(&mut manager, &mut all);
    settle(&mut manager, &mut all);
    // Disconnected (the server dies).
    definition(&mut manager, &k, &u, at, 5).unwrap();
    #[cfg(unix)]
    kill_server(&manager, &k);
    #[cfg(not(unix))]
    manager.restart(&k).unwrap();
    ready(&mut manager, &mut all);
    settle(&mut manager, &mut all);
    // Stopped.
    definition(&mut manager, &k, &u, at, 6).unwrap();
    manager.stop(&k);
    settle(&mut manager, &mut all);
    // Shut down.
    manager
        .open_document(
            &k,
            &fake_server(&["--never-answer-definition"]),
            u.clone(),
            "rust",
            0,
            || doc.text(),
        )
        .unwrap();
    ready(&mut manager, &mut all);
    definition(&mut manager, &k, &u, at, 7).unwrap();
    manager.shutdown_all(Duration::from_secs(2));
    all.extend(manager.poll(Instant::now()));

    assert!(
        completions(&all, 2).is_empty(),
        "refused requests are not completed"
    );
    for tag in [1, 3, 4, 5, 6, 7] {
        let done = completions(&all, tag);
        assert_eq!(done.len(), 1, "tag {tag}: {done:?}");
        assert!(done[0].is_err(), "tag {tag}: {done:?}");
    }
}

#[test]
fn a_late_answer_from_a_replaced_server_is_never_delivered() {
    let dir = tempfile::tempdir().unwrap();
    let doc = Document::from_text("fn a() {}\nfn b() { a(); }\n");
    let (mut manager, k, u) = ready_service(
        dir.path(),
        &["--definition-delay-ms", "300"],
        policy(60_000),
        &doc,
    );
    let at = Utf16Position {
        line: 1,
        character: 9,
    };
    definition(&mut manager, &k, &u, at, 9).unwrap();
    manager.restart(&k).unwrap();
    let mut all = Vec::new();
    let end = Instant::now() + Duration::from_millis(1000);
    let texts = [(u.clone(), &doc)];
    while Instant::now() < end {
        for event in manager.poll(Instant::now()) {
            if let ManagerEvent::Ready { key } = &event {
                for uri in manager.documents_awaiting_open(key) {
                    let (_, d) = texts.iter().find(|(x, _)| *x == uri).unwrap();
                    manager.send_open(key, &uri, 0, d.text()).unwrap();
                }
            }
            all.push(event);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let done = completions(&all, 9);
    assert_eq!(done.len(), 1, "{done:?}");
    assert!(
        done[0].as_ref().is_err_and(|m| m.contains("restarted")),
        "{done:?}"
    );
    manager.shutdown_all(Duration::from_secs(2));
}

/// Regression (csharp-ls 0.29 on a .NET 10 machine): a server that exits
/// before the handshake finishes fails at once with the cause from its
/// stderr, instead of being restarted into the same failure.
#[cfg(unix)]
#[test]
fn a_server_exiting_before_it_starts_fails_once_with_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut config = fake_server(&[]);
    config.command = PathBuf::from("/bin/sh");
    config.args = vec![
        "-c".into(),
        "echo 'You must install or update .NET to run this application.' >&2; \
         echo \"Framework: 'Microsoft.NETCore.App', version '11.0.0' (x64)\" >&2; \
         echo 'Learn more:' >&2; exit 150"
            .into(),
    ];
    let mut manager = LanguageServiceManager::new(policy(60_000), || {});
    let doc = Document::from_text("x\n");
    let u = uri(root, "a.cs");
    manager
        .open_document(&key(root), &config, u.clone(), "csharp", 0, || doc.text())
        .unwrap();
    let message = wait_for(&mut manager, &[(u.clone(), &doc)], |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Failed { message },
            ..
        } => Some(message.clone()),
        ManagerEvent::StateChanged {
            state: ServiceState::Crashed { message },
            ..
        } => panic!("restarted as a crash: {message}"),
        _ => None,
    });
    assert!(message.contains("exit code 150"), "{message}");
    assert!(message.contains("version '11.0.0'"), "{message}");
    assert!(!message.contains("Learn more"), "{message}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(manager.poll(Instant::now()).is_empty(), "not restarted");
    assert_eq!(manager.spawn_count(), 1);
}

#[cfg(unix)]
#[test]
fn a_server_killed_while_starting_is_restarted_as_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut config = fake_server(&[]);
    config.command = PathBuf::from("/bin/sh");
    config.args = vec!["-c".into(), "kill -9 $$".into()];
    let mut manager = LanguageServiceManager::new(policy(60_000), || {});
    let doc = Document::from_text("x\n");
    let u = uri(root, "a.rs");
    manager
        .open_document(&key(root), &config, u.clone(), "rust", 0, || doc.text())
        .unwrap();
    let message = wait_for(&mut manager, &[(u.clone(), &doc)], |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Crashed { message },
            ..
        } => Some(message.clone()),
        ManagerEvent::StateChanged {
            state: ServiceState::Failed { message },
            ..
        } => panic!("a killed server was not restarted: {message}"),
        _ => None,
    });
    assert!(message.contains("signal 9"), "{message}");
}

#[test]
fn server_commands_wait_longer_than_other_requests() {
    // A command (JDT LS starting a debugger on a cold workspace) may wait
    // for an import; other requests keep the short timeout.
    for (command_timeout, answered) in [(2_000, true), (200, false)] {
        let dir = tempfile::tempdir().unwrap();
        let mut policy = policy(60_000);
        policy.request_timeout = Duration::from_millis(100);
        policy.command_timeout = Duration::from_millis(command_timeout);
        let doc = Document::from_text("fn a() {}\n");
        let (mut manager, k, u) = ready_service(
            dir.path(),
            &["--delay", "workspace/executeCommand=500"],
            policy,
            &doc,
        );
        manager
            .execute_command(&k, "fake.echo", vec![serde_json::json!(7)], 9)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let result = loop {
            let events = manager.poll(Instant::now());
            if let Some(result) = events.iter().find_map(|e| match e {
                ManagerEvent::Command { tag: 9, result, .. } => Some(result.clone()),
                _ => None,
            }) {
                break result;
            }
            assert!(Instant::now() < deadline, "no answer or timeout");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(result.is_ok(), answered, "{command_timeout} ms: {result:?}");
        manager.close_document(&k, &u);
        manager.shutdown_all(Duration::from_secs(2));
    }
}

/// A stop asked while the server is still starting stands: the late answer
/// to `initialize` does not make it running again, and the connection that
/// the shutdown ends reads as stopped, never as a crash.
#[test]
fn a_stop_while_starting_is_not_undone_by_the_initialize_answer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = fake_server(&[]);
    let mut manager = LanguageServiceManager::new(policy(60_000), || {});
    let doc = Document::from_text("fn main() {}\n");
    let u = uri(root, "main.rs");
    manager
        .open_document(&key(root), &config, u, "rust", 0, || doc.text())
        .unwrap();
    assert_eq!(
        manager.status(&key(root)).unwrap().state,
        ServiceState::Starting
    );
    manager.stop(&key(root));
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while manager.status(&key(root)).is_some() {
        assert!(Instant::now() < deadline, "still known: {seen:?}");
        for event in manager.poll(Instant::now()) {
            match event {
                ManagerEvent::StateChanged { state, .. } => seen.push(state),
                ManagerEvent::Ready { .. } => panic!("a stopped server became ready"),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(seen, [ServiceState::Stopped]);
}

#[test]
fn a_server_that_does_not_finish_starting_says_what_it_last_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = fake_server(&[
        "--delay",
        "initialize=10000",
        "--stderr",
        "Waiting for the workspace lock",
    ]);
    let mut manager = LanguageServiceManager::new(
        ResourcePolicy {
            init_timeout: Duration::from_millis(500),
            ..policy(60_000)
        },
        || {},
    );
    let a = Document::from_text("fn main() {}\n");
    let ua = uri(root, "a.rs");
    manager
        .open_document(&key(root), &config, ua.clone(), "rust", 0, || a.text())
        .unwrap();
    let message = wait_for(&mut manager, &[(ua, &a)], |event| match event {
        ManagerEvent::StateChanged {
            state: ServiceState::Failed { message },
            ..
        } => Some(message.clone()),
        _ => None,
    });
    assert!(
        message.starts_with("language server did not finish initialising in time")
            && message.ends_with("its last output: Waiting for the workspace lock"),
        "{message}"
    );
}

/// Past the ordinary limit a server that is at work goes on, says so once
/// and starts; the limit after that ends one that never answers.
#[test]
fn a_slow_server_at_work_may_go_on_starting_until_the_last_limit() {
    let start = |delay_ms: u64, limit_ms: u64| {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let config = fake_server(&["--delay", &format!("initialize={delay_ms}")]);
        let mut manager = LanguageServiceManager::new(
            ResourcePolicy {
                init_timeout: Duration::from_millis(400),
                init_limit: Duration::from_millis(limit_ms),
                ..policy(60_000)
            },
            || {},
        );
        // A tenth of a second of processor time more at each reading.
        let used = std::sync::atomic::AtomicU64::new(0);
        manager.set_cpu_probe(std::sync::Arc::new(move |_| {
            Some(used.fetch_add(100_000_000, std::sync::atomic::Ordering::SeqCst))
        }));
        let a = Document::from_text("fn main() {}\n");
        let ua = uri(&root, "a.rs");
        manager
            .open_document(&key(&root), &config, ua.clone(), "rust", 0, || a.text())
            .unwrap();
        let mut slow = 0;
        let state = wait_for(&mut manager, &[(ua, &a)], |event| match event {
            ManagerEvent::StartingSlowly { .. } => {
                slow += 1;
                None
            }
            ManagerEvent::StateChanged { state, .. } => Some(state.clone()),
            _ => None,
        });
        assert!(!manager.is_starting_slowly(&key(&root)));
        (state, slow)
    };
    assert_eq!(start(1_500, 60_000), (ServiceState::Running, 1));
    let (state, slow) = start(60_000, 1_200);
    assert!(
        matches!(&state, ServiceState::Failed { message } if message.starts_with("language server did not finish initialising in time")),
        "{state:?}"
    );
    assert_eq!(slow, 1);
}

/// A server told which solution to open, slow to load it.
fn loading_server(delay_ms: u64, record: &Path) -> ServerConfig {
    let delay = format!("solution/open={delay_ms}");
    let mut config = fake_server(&["--delay", &delay, "--record", record.to_str().unwrap()]);
    config.startup = Some(ide_languages::lsp::ServerStartup {
        notify: vec![(
            "solution/open".into(),
            serde_json::json!({ "solution": "file:///w/App.sln" }),
        )],
        ready: Some("workspace/projectInitializationComplete".into()),
        extension: None,
        context: None,
    });
    config
}

#[test]
fn a_server_loading_its_project_is_starting_and_gets_no_document_until_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let record = root.join("received.jsonl");
    let config = loading_server(400, &record);
    let mut manager = LanguageServiceManager::new(policy(60_000), || {});
    let a = Document::from_text("fn main() {}\nmain\n");
    let ua = uri(root, "a.rs");
    let docs = [(ua.clone(), &a)];
    let key = key(root);
    manager
        .open_document(&key, &config, ua.clone(), "rust", 0, || a.text())
        .unwrap();
    // Asked while it loads: held, then answered from the loaded project.
    let at = Utf16Position {
        line: 1,
        character: 1,
    };
    definition(&mut manager, &key, &ua, at, 7).unwrap();
    let mut order = Vec::new();
    let answer = wait_for(&mut manager, &docs, |event| match event {
        ManagerEvent::StateChanged { state, .. } => {
            order.push(state.label());
            None
        }
        ManagerEvent::Semantic { tag: 7, result, .. } => Some(result.clone()),
        _ => None,
    });
    assert!(answer.is_ok(), "{answer:?}");
    assert_eq!(order, ["running"]);
    let received = std::fs::read_to_string(&record).unwrap();
    let methods: Vec<String> = received
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|m| m["method"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(
        methods[..4],
        [
            "initialize",
            "initialized",
            "solution/open",
            "textDocument/didOpen"
        ]
    );
}

#[test]
fn a_project_that_never_loads_fails_with_its_own_reason() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = loading_server(5_000, &root.join("received.jsonl"));
    let mut manager = LanguageServiceManager::new(
        ResourcePolicy {
            project_load_timeout: Duration::from_millis(200),
            ..policy(60_000)
        },
        || {},
    );
    let a = Document::from_text("fn main() {}\n");
    let ua = uri(root, "a.rs");
    manager
        .open_document(&key(root), &config, ua.clone(), "rust", 0, || a.text())
        .unwrap();
    let message = wait_for(&mut manager, &[(ua, &a)], |event| match event {
        ManagerEvent::StateChanged {
            state: ServiceState::Failed { message },
            ..
        } => Some(message.clone()),
        _ => None,
    });
    assert!(
        message.starts_with("language server did not finish loading the project in time"),
        "{message}"
    );
}

/// `initialize` may take as long as the start limit: the shorter limit of
/// ordinary requests must not discard its answer.
#[test]
fn an_initialize_answer_slower_than_ordinary_requests_still_starts_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = fake_server(&["--delay", "initialize=600"]);
    let mut manager = LanguageServiceManager::new(
        ResourcePolicy {
            request_timeout: Duration::from_millis(100),
            init_timeout: Duration::from_secs(5),
            ..policy(60_000)
        },
        || {},
    );
    let a = Document::from_text("fn main() {}\n");
    let ua = uri(root, "a.rs");
    manager
        .open_document(&key(root), &config, ua.clone(), "rust", 0, || a.text())
        .unwrap();
    let state = wait_for(&mut manager, &[(ua, &a)], |event| match event {
        ManagerEvent::StateChanged { state, .. } => Some(state.clone()),
        _ => None,
    });
    assert_eq!(state, ServiceState::Running);
}

fn status_readiness() -> ide_languages::lsp::ServerReadiness {
    ide_languages::lsp::ServerReadiness::Status {
        method: "experimental/serverStatus".into(),
        pointer: "/quiescent".into(),
        ready: vec![serde_json::Value::Bool(true)],
        busy: vec![serde_json::Value::Bool(false)],
        capability: Some("serverStatusNotification".into()),
    }
}

/// Wait for the next readiness event of the service.
fn next_readiness(
    manager: &mut LanguageServiceManager,
    docs: &[(Uri, &Document)],
) -> ide_languages::lsp::SemanticReadiness {
    wait_for(manager, docs, |event| match event {
        ManagerEvent::Readiness { readiness, .. } => Some(readiness.clone()),
        _ => None,
    })
}

#[test]
fn process_readiness_and_semantic_readiness_are_separate_and_reset_by_restarts_and_context_changes()
{
    use ide_languages::lsp::Readiness;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let record = root.join("received.jsonl");
    let record_arg = record.to_string_lossy().into_owned();
    let mut config = fake_server(&["--loading", "status", "--record", &record_arg]);
    config.readiness = status_readiness();
    let mut manager = LanguageServiceManager::new(policy(60_000), || {});
    let mut a = Document::from_text("fn main() {}\n");
    let ua = uri(root, "a.rs");
    let key = key(root);
    manager
        .open_document(&key, &config, ua.clone(), "rust", 0, || a.text())
        .unwrap();
    // Running (process ready) yet still loading (not semantically ready).
    let docs = [(ua.clone(), &a)];
    wait_for(&mut manager, &docs, |event| {
        matches!(event, ManagerEvent::Ready { .. }).then_some(())
    });
    assert_eq!(manager.state(&key), Some(&ServiceState::Running));
    let first = manager.semantic_readiness(&key).unwrap();
    assert!(matches!(first.state, Readiness::Loading(_)), "{first:?}");
    // The client asked for the status notification and announced that it
    // reads work-done progress.
    let received = std::fs::read_to_string(&record).unwrap();
    let init: serde_json::Value = serde_json::from_str(received.lines().next().unwrap()).unwrap();
    let caps = &init["params"]["capabilities"];
    assert_eq!(caps["experimental"]["serverStatusNotification"], true);
    assert_eq!(caps["window"]["workDoneProgress"], true);

    // The server finishes indexing.
    let mut selection = Selection::caret(a.len_chars());
    let changes = a
        .execute(
            &mut selection,
            EditCommand::Insert("// FINISH_LOADING\n".into()),
        )
        .unwrap();
    let version = a.revision().0 as i32;
    manager
        .change_document(&key, &ua, version, &changes, || a.text())
        .unwrap();
    let docs = [(ua.clone(), &a)];
    // Read the manager's state, not only the events: `wait_for` returns at
    // the first match and drops the rest of that poll's events, so a late
    // Loading and the Ready that follows it can arrive in one batch (seen
    // on the macOS runner, run 51522927069).
    let ready = loop {
        let r = manager.semantic_readiness(&key).unwrap();
        if r.state.is_ready() {
            break r;
        }
        next_readiness(&mut manager, &docs);
    };

    // A context change relaunches the server: its readiness starts again,
    // with nothing carried over from the previous process.
    let mut changed = config.clone();
    changed.args.push("--server-name".into());
    changed.args.push("context-b".into());
    manager.reconfigure(&key, &changed).unwrap();
    wait_for(&mut manager, &docs, |event| {
        matches!(event, ManagerEvent::Ready { .. }).then_some(())
    });
    let after = manager.semantic_readiness(&key).unwrap();
    assert!(!after.state.is_ready(), "{after:?}");

    // So does an explicit restart.
    manager.restart(&key).unwrap();
    wait_for(&mut manager, &docs, |event| {
        matches!(event, ManagerEvent::Ready { .. }).then_some(())
    });
    assert!(!manager.semantic_readiness(&key).unwrap().state.is_ready());
    let _ = ready;
    manager.stop_all();
}

/// A file two builds compile: requests wait for the server's list and then
/// name the chosen build; choosing another one restarts nothing; a build the
/// file is not in is reported and answered with the default (P4-037).
#[test]
fn requests_name_the_chosen_build_and_another_one_needs_no_restart() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("record.jsonl");
    let config = |wanted: Option<&str>| {
        let mut config = fake_server(&["--record", record.to_str().unwrap()]);
        config.startup = Some(ide_languages::lsp::ServerStartup {
            context: wanted.map(|wanted| ide_languages::lsp::DocumentContexts {
                list: "fake/builds".into(),
                parameter: "file".into(),
                items: "builds".into(),
                label: "name".into(),
                member: "build".into(),
                wanted: wanted.into(),
            }),
            ..Default::default()
        });
        config
    };
    let mut manager = LanguageServiceManager::new(policy(60_000), || {});
    let (k, u) = (key(dir.path()), uri(dir.path(), "a.rs"));
    let doc = Document::from_text("fn a() {}\n");
    manager
        .open_document(&k, &config(Some("two")), u.clone(), "rust", 0, || {
            doc.text()
        })
        .unwrap();
    wait_for(&mut manager, &[(u.clone(), &doc)], |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });
    // What the server got as the build of each definition request.
    let asked = || -> Vec<serde_json::Value> {
        std::fs::read_to_string(&record)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
            .filter(|m| m["method"] == "textDocument/definition")
            .map(|m| m["params"]["textDocument"]["build"]["id"].clone())
            .collect()
    };
    let at = Utf16Position {
        line: 0,
        character: 3,
    };
    let mut tag = 0;
    let mut ask = |manager: &mut LanguageServiceManager| {
        tag += 1;
        definition(manager, &k, &u, at, tag).unwrap();
        wait_for(manager, &[], |e| match e {
            ManagerEvent::Semantic { tag: t, .. } if *t == tag => Some(()),
            _ => None,
        });
    };
    // Sent before the list arrived: held, not answered for the default.
    ask(&mut manager);
    assert_eq!(asked(), [2]);
    assert_eq!(manager.context_counts(&k), (1, 0));

    manager.reconfigure(&k, &config(Some("one"))).unwrap();
    ask(&mut manager);
    manager.reconfigure(&k, &config(Some("three"))).unwrap();
    ask(&mut manager);
    assert_eq!(manager.context_counts(&k), (0, 1), "not in that build");
    manager.reconfigure(&k, &config(None)).unwrap();
    ask(&mut manager);
    let null = serde_json::Value::Null;
    assert_eq!(asked(), [2.into(), 1.into(), null.clone(), null]);
    assert_eq!(manager.spawn_count(), 1, "nothing restarted");
    manager.shutdown_all(Duration::from_secs(2));
}

/// A restart while the server owes diagnostics: the new process is asked
/// again at once, instead of waiting for the old one's answer (P4-037).
#[test]
fn diagnostics_are_asked_again_when_the_server_restarts_before_answering() {
    let dir = tempfile::tempdir().unwrap();
    // The first process never gets to answer; the second is given time.
    let config = |delay: &str| {
        let mut config = fake_server(&["--pull-diagnostics", "--delay", delay]);
        config.id = "rust-analyzer".into();
        config
    };
    let mut manager = LanguageServiceManager::new(policy(60_000), || {});
    let (k, u) = (key(dir.path()), uri(dir.path(), "a.rs"));
    let doc = Document::from_text("fn a() { UNUSED }\n");
    let slow = config("textDocument/diagnostic=600000");
    manager
        .open_document(&k, &slow, u.clone(), "rust", 0, || doc.text())
        .unwrap();
    wait_for(&mut manager, &[(u.clone(), &doc)], |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });
    assert!(manager.awaits_diagnostics(&k, &u), "asked, not answered");
    let quick = config("textDocument/diagnostic=0");
    manager.reconfigure(&k, &quick).unwrap();
    wait_for(&mut manager, &[(u.clone(), &doc)], |e| match e {
        ManagerEvent::Diagnostics { diagnostics, .. }
            if diagnostics.iter().any(|d| d.tags.is_some()) =>
        {
            Some(())
        }
        _ => None,
    });
    manager.shutdown_all(Duration::from_secs(2));
}

/// Reading a whole solution takes longer than any other question may. More
/// than two at a time wait, so that the server has room for the rest.
#[test]
fn searches_have_no_deadline_and_two_run_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("received.jsonl");
    let mut policy = policy(60_000);
    policy.request_timeout = Duration::from_millis(100);
    let doc = Document::from_text("fn a() {}\n");
    let (mut manager, k, u) = ready_service(
        dir.path(),
        &[
            "--semantic",
            "--delay",
            "textDocument/references=400",
            "--record",
            record.to_str().unwrap(),
        ],
        policy,
        &doc,
    );
    let request = SemanticRequest::References {
        position: lsp_types::Position::new(0, 3),
        include_declaration: true,
    };
    let (start, mut most) = (Instant::now(), 0);
    for tag in 1..=4 {
        manager.request(&k, &u, &request, tag).unwrap();
    }
    // One that waits is given up without the server hearing of it.
    manager.cancel(&k, 4);
    let mut answers = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while answers.len() < 4 && Instant::now() < deadline {
        for event in manager.poll(Instant::now()) {
            if let ManagerEvent::Semantic { tag, result, .. } = event {
                answers.push((tag, result.is_ok()));
            }
        }
        // Until the first answer the server has heard of two.
        let sent = std::fs::read_to_string(&record).unwrap();
        most = most.max(sent.matches("textDocument/references").count());
        if start.elapsed() < Duration::from_millis(350) {
            assert!(most <= 2, "{sent}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(answers, [(4, false), (1, true), (2, true), (3, true)]);
    assert_eq!(most, 3);
    manager.shutdown_all(Duration::from_secs(2));
}
