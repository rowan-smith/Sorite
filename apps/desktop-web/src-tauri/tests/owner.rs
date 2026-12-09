//! Session-owner contract: ordered jobs, generation checks, bounded queue,
//! workspace-relative path resolution. Runs against the real `Ide`.

use std::fs;
use std::sync::mpsc;
use std::time::Duration;

use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::BridgeError;

fn start(capacity: Option<usize>) -> (tempfile::TempDir, OwnerHandle) {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(ws.join("sub")).unwrap();
    fs::write(ws.join("main.rs"), "fn main() {}\n").unwrap();
    fs::write(ws.join("sub/lib.rs"), "\n").unwrap();
    fs::write(dir.path().join("outside.txt"), "secret\n").unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        capacity,
        ..Default::default()
    });
    (dir, owner)
}

#[test]
fn hello_reports_restricted_workspace_and_files() {
    let (_dir, owner) = start(None);
    let g = owner.generation().to_owned();
    let hello = owner.call_blocking(&g, |o| Ok(o.hello())).unwrap();
    assert_eq!(hello.generation, g);
    let ws = hello.workspace.expect("workspace open");
    assert!(!ws.trusted, "new folders start restricted");
    let files = owner.call_blocking(&g, |o| o.list_files()).unwrap();
    assert_eq!(files, vec!["main.rs".to_owned()]);
}

#[test]
fn stale_generation_is_refused_before_reaching_the_session() {
    let (_dir, owner) = start(None);
    let err = owner
        .call_blocking("0000000000000000", |_| Ok(()))
        .unwrap_err();
    assert_eq!(err, BridgeError::StaleSession);
}

#[test]
fn jobs_run_in_order() {
    let (_dir, owner) = start(None);
    let g = owner.generation().to_owned();
    let (tx, rx) = mpsc::channel();
    for i in 0..50 {
        let tx = tx.clone();
        let o = owner.clone();
        let g = g.clone();
        // Submit from one thread so the order of submission is defined.
        o.call_blocking(&g, move |_| {
            tx.send(i).unwrap();
            Ok(())
        })
        .unwrap();
    }
    let got: Vec<i32> = rx.try_iter().collect();
    assert_eq!(got, (0..50).collect::<Vec<_>>());
}

#[test]
fn full_queue_answers_busy_instead_of_growing() {
    let (_dir, owner) = start(Some(2));
    let g = owner.generation().to_owned();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (started_tx, started_rx) = mpsc::channel::<()>();
    // Occupy the owner thread.
    let blocker = {
        let owner = owner.clone();
        let g = g.clone();
        std::thread::spawn(move || {
            owner.call_blocking(&g, move |_| {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(10)).unwrap();
                Ok(())
            })
        })
    };
    started_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    // Fill the two queue slots with jobs waiting behind the blocker.
    let mut waiting = Vec::new();
    for _ in 0..2 {
        let owner = owner.clone();
        let g = g.clone();
        waiting.push(std::thread::spawn(move || {
            owner.call_blocking(&g, |_| Ok(()))
        }));
    }
    // Give the submitters time to enqueue, then expect Busy.
    let mut busy = false;
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(10));
        if owner.call_blocking(&g, |_| Ok(())) == Err(BridgeError::Busy) {
            busy = true;
            break;
        }
    }
    release_tx.send(()).unwrap();
    assert!(busy, "a full queue must refuse new work");
    blocker.join().unwrap().unwrap();
    for w in waiting {
        // Either queued and run, or refused while the queue was full.
        let _ = w.join().unwrap();
    }
}

#[test]
fn paths_must_stay_inside_the_workspace() {
    let (dir, owner) = start(None);
    let g = owner.generation().to_owned();
    let resolve = |p: &'static str| owner.call_blocking(&g, move |o| o.resolve_relative(p));
    assert!(resolve("main.rs").is_ok());
    assert!(resolve("sub/lib.rs").is_ok());
    for bad in [
        "../outside.txt",
        "/etc/passwd",
        "sub/../../outside.txt",
        "",
        "./main.rs",
    ] {
        assert!(
            matches!(resolve(bad), Err(BridgeError::Invalid(_))),
            "{bad} must be refused"
        );
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            dir.path().join("outside.txt"),
            dir.path().join("ws/link.txt"),
        )
        .unwrap();
        assert!(matches!(resolve("link.txt"), Err(BridgeError::Invalid(_))));
    }
    // (Links need Unix here; the folder lives until the checks are done.)
    #[cfg(not(unix))]
    drop(dir);
}

/// Phase 3 001: queued edits are bounded by bytes across requests, not only
/// by the number of queue slots, and every reservation is released exactly
/// once whether its job ran or was dropped unrun.
#[test]
fn queued_payload_bytes_are_bounded_and_released_once() {
    use sorite_web::documents::{WireChange, WireHint, WireUpdate, sync_payload_bytes};

    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        capacity: Some(4),
        payload_limit: Some(1000),
        ..Default::default()
    });
    let g = owner.generation().to_owned();

    // The estimate counts inserted text.
    let update = |text: &str| WireUpdate {
        changes: vec![WireChange {
            from: 0,
            to: 0,
            insert: text.to_owned(),
        }],
        hint: WireHint::Typing,
        seal: false,
        selection: None,
        secondary: None,
    };
    let small = sync_payload_bytes(&[update("x")]);
    let large = sync_payload_bytes(&[update(&"y".repeat(500))]);
    assert_eq!(large - small, 499);

    // One request larger than the whole budget can never fit: refused as
    // invalid so the page does not retry it forever.
    assert!(matches!(
        owner.reserve_payload(1001),
        Err(BridgeError::Invalid(_))
    ));

    // Occupy the owner, then queue jobs holding reservations.
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let blocker = {
        let owner = owner.clone();
        let g = g.clone();
        std::thread::spawn(move || {
            owner.call_blocking(&g, move |_| {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(10)).unwrap();
                Ok(())
            })
        })
    };
    started_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut queued = Vec::new();
    for _ in 0..2 {
        let permit = owner.reserve_payload(400).unwrap();
        let owner = owner.clone();
        let g = g.clone();
        queued.push(std::thread::spawn(move || {
            owner.call_blocking(&g, move |_| {
                let _permit = permit;
                Ok(())
            })
        }));
    }
    // 800 of 1000 bytes wait in the queue: another 400 must wait (Busy),
    // although queue slots are free.
    assert_eq!(owner.queued_payload_bytes(), 800);
    assert_eq!(owner.reserve_payload(400).unwrap_err(), BridgeError::Busy);
    let fits = owner.reserve_payload(200).unwrap();
    drop(fits);
    assert_eq!(owner.queued_payload_bytes(), 800);

    release_tx.send(()).unwrap();
    blocker.join().unwrap().unwrap();
    for q in queued {
        q.join().unwrap().unwrap();
    }
    // Released when the jobs ran.
    assert_eq!(owner.queued_payload_bytes(), 0);

    // A job that never runs (session ended) releases its reservation too.
    owner
        .call_blocking(&g, |o| {
            o.request_quit();
            Ok(())
        })
        .unwrap();
    let permit = owner.reserve_payload(300).unwrap();
    let after = owner.call_blocking(&g, move |_| {
        let _permit = permit;
        Ok(())
    });
    assert_eq!(after, Err(BridgeError::SessionEnded));
    // The job is dropped with the queue; its reply may arrive just before.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while owner.queued_payload_bytes() != 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(owner.queued_payload_bytes(), 0);
}

/// Phase 3 001: a panic on the owner thread ends the session visibly: the
/// page is told, and later requests answer `SessionEnded` instead of
/// hanging. (Recovery records are never removed by a stopping session; see
/// `ide_core::recovery`.)
#[test]
fn owner_panic_ends_the_session_with_a_notice() {
    use sorite_web::protocol::{Event, NoticeLevel};

    let (dir, owner) = start(None);
    let g = owner.generation().to_owned();
    let (events_tx, events_rx) = mpsc::channel::<Event>();
    owner
        .call_blocking(&g, move |o| {
            let tx = std::sync::Mutex::new(events_tx);
            o.set_sink(Box::new(move |e| {
                let _ = tx.lock().unwrap().send(e);
            }));
            Ok(())
        })
        .unwrap();
    let failed: Result<(), BridgeError> =
        owner.call_blocking(&g, |_| panic!("injected owner panic"));
    assert_eq!(failed, Err(BridgeError::SessionEnded));
    let notice = events_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the page is told the session stopped");
    assert_eq!(
        notice,
        Event::Notice {
            level: NoticeLevel::Error,
            text: sorite_web::owner::SESSION_FAILED_NOTICE.into(),
        }
    );
    assert_eq!(
        owner.call_blocking(&g, |_| Ok(())),
        Err(BridgeError::SessionEnded)
    );
    drop(dir);
}
