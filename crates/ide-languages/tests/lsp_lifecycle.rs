//! Language-service lifecycle against the deterministic fake server.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_languages::lsp::ServerConfig;
use ide_languages::lsp::lsp_types::Uri;
use ide_languages::lsp::{
    LanguageServiceManager, ManagerEvent, ResourcePolicy, ServiceKey, ServiceState, path_to_uri,
};
use ide_text::{Document, EditCommand, Selection, Utf16Position};

fn fake_server(args: &[&str]) -> ServerConfig {
    ServerConfig {
        id: "fake".into(),
        command: PathBuf::from(env!("CARGO_BIN_EXE_ide-fake-lsp")),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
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

        manager
            .request_definition(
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
            ManagerEvent::Definition { tag: 7, result, .. } => Some(result.clone()),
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

#[test]
fn missing_server_is_reported_once_and_not_retried() {
    let dir = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        id: "fake".into(),
        command: PathBuf::from("definitely-not-an-installed-language-server"),
        args: Vec::new(),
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
    // The client answers workspace/applyEdit with MethodNotFound.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        manager.poll(Instant::now());
        let text = std::fs::read_to_string(&record).unwrap_or_default();
        if text.contains("\"server-1\"") {
            assert!(text.contains("-32601"), "{text}");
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
    let mut ready = 0;
    wait_for(&mut manager, &texts, |e| {
        if matches!(e, ManagerEvent::Ready { .. }) {
            ready += 1;
        }
        (ready == 2).then_some(())
    });

    let mut edited = Document::from_text(&doc.text());
    let change = edited.reload_from_bytes(b"fn a() { ERROR }\n").unwrap();
    manager
        .change_document(&quiet_key, &quiet_uri, 1, &[change], || edited.text())
        .unwrap();

    let mut flood_seen = Vec::new();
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
    manager.request_definition(&k, &u, position, 1).unwrap();
    manager.request_definition(&k, &u, position, 2).unwrap();
    let err = manager.request_definition(&k, &u, position, 3).unwrap_err();
    assert!(err.to_string().contains("pending requests"), "{err}");

    let mut timeouts = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        for event in manager.poll(Instant::now()) {
            if let ManagerEvent::Definition { tag, result, .. } = event {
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
    manager.request_definition(&k, &u, position, 4).unwrap();
    manager.shutdown_all(Duration::from_secs(2));
}

#[test]
fn a_full_outbound_queue_restarts_and_resynchronises_instead_of_dropping_edits() {
    let dir = tempfile::tempdir().unwrap();
    let mut policy = policy(60_000);
    policy.transport = TransportLimits {
        max_outbound_messages: 2,
        max_outbound_bytes: 1 << 20,
        ..TransportLimits::default()
    };
    let doc = Document::from_text("fn a() {}\n");
    let (mut manager, k, u) = ready_service(
        dir.path(),
        &["--full-sync", "--after-init", "stop-reading"],
        policy,
        &doc,
    );
    // Large full-text changes fill the pipe, then the bounded queue.
    let big = "x".repeat(200_000);
    let mut refused = false;
    for version in 1..200 {
        if manager
            .change_document(&k, &u, version, &[], || big.clone())
            .is_err()
        {
            refused = true;
            break;
        }
    }
    assert!(refused, "the queue limit was reached");
    let message = wait_for(&mut manager, &[(u.clone(), &doc)], |e| match e {
        ManagerEvent::StateChanged {
            state: ServiceState::Crashed { message },
            ..
        } => Some(message.clone()),
        _ => None,
    });
    assert!(message.contains("resynchronise"), "{message}");
    // Restarted with the document reopened from a fresh snapshot.
    wait_for(&mut manager, &[(u.clone(), &doc)], |e| {
        matches!(e, ManagerEvent::Ready { .. }).then_some(())
    });
    assert_eq!(manager.spawn_count(), 2);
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
