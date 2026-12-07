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
}
