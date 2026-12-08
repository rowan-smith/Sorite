//! Files changed by other programs: clean documents reload by themselves,
//! dirty ones are flagged (`diskChanged`) until the user chooses.

use std::fs;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sorite_web::disk::WireDiskState;
use sorite_web::documents::{SyncReply, WireChange, WireHint, WireUpdate};
use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::Event;

fn start() -> (
    tempfile::TempDir,
    std::path::PathBuf,
    OwnerHandle,
    String,
    mpsc::Receiver<Event>,
) {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("clean.txt"), "one\n").unwrap();
    fs::write(ws.join("dirty.txt"), "two\n").unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws.clone()),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let (tx, events) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            Ok(())
        })
        .unwrap();
    (dir, ws, owner, g, events)
}

fn wait_for(events: &mpsc::Receiver<Event>, what: &str, mut f: impl FnMut(&Event) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if let Ok(e) = events.recv_timeout(left)
            && f(&e)
        {
            return;
        }
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn clean_files_reload_and_dirty_ones_wait_for_the_user() {
    let (_dir, ws, owner, g, events) = start();
    let open = |path: &'static str| {
        owner
            .call_deferred_blocking(&g, move |o, r| o.open_document(path, None, r))
            .unwrap()
    };
    let clean = open("clean.txt");
    let dirty = open("dirty.txt");
    let (d, base) = (dirty.doc.clone(), dirty.state.revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| {
            o.sync_document(
                &d,
                &base,
                None,
                vec![WireUpdate {
                    changes: vec![WireChange {
                        from: 0,
                        to: 0,
                        insert: "mine ".into(),
                    }],
                    hint: WireHint::Typing,
                    seal: false,
                    selection: None,
                    secondary: None,
                }],
            )
        })
        .unwrap();
    assert!(matches!(reply, SyncReply::Applied { .. }), "{reply:?}");

    fs::write(ws.join("clean.txt"), "one changed elsewhere\n").unwrap();
    fs::write(ws.join("dirty.txt"), "two changed elsewhere\n").unwrap();
    owner
        .call_blocking(&g, |o| {
            o.check_external_changes();
            Ok(())
        })
        .unwrap();
    let dirty_doc = dirty.doc.clone();
    wait_for(&events, "diskChanged for the dirty document", |e| {
        *e == Event::DiskChanged {
            doc: dirty_doc.clone(),
            state: WireDiskState::ModifiedOnDisk,
        }
    });
    let c = clean.doc.clone();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let c = c.clone();
        let text = owner
            .call_blocking(&g, move |o| o.document_snapshot(&c))
            .unwrap()
            .text;
        if text == "one changed elsewhere\n" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "clean document never reloaded: {text:?}"
        );
        let _ = events.recv_timeout(Duration::from_millis(200));
    }
    let d = dirty.doc.clone();
    let text = owner
        .call_blocking(&g, move |o| o.document_snapshot(&d))
        .unwrap()
        .text;
    assert_eq!(text, "mine two\n", "unsaved edits are never replaced");

    // Keep mine: in sync again, and the next save overwrites that version.
    let d = dirty.doc.clone();
    owner.call_blocking(&g, move |o| o.keep_buffer(&d)).unwrap();
    let dirty_doc = dirty.doc.clone();
    wait_for(&events, "back in sync", |e| {
        *e == Event::DiskChanged {
            doc: dirty_doc.clone(),
            state: WireDiskState::InSync,
        }
    });
    let d = dirty.doc.clone();
    let state = owner.call_blocking(&g, move |o| o.disk_state(&d)).unwrap();
    assert_eq!(state, WireDiskState::InSync);

    // Deleted elsewhere while dirty: flagged, buffer kept.
    fs::remove_file(ws.join("dirty.txt")).unwrap();
    owner
        .call_blocking(&g, |o| {
            o.check_external_changes();
            Ok(())
        })
        .unwrap();
    let dirty_doc = dirty.doc.clone();
    wait_for(&events, "deleted on disk", |e| {
        *e == Event::DiskChanged {
            doc: dirty_doc.clone(),
            state: WireDiskState::DeletedOnDisk,
        }
    });
}
