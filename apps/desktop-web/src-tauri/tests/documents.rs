//! Document commands of the host against the real core: the wire format
//! the WebView uses, revision strings, catch-up answers and saving.

use std::fs;
use std::sync::mpsc;
use std::time::Duration;

use sorite_web::documents::{SyncReply, WireChange, WireHint, WireUpdate};
use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::{BridgeError, Event};

fn start() -> (tempfile::TempDir, OwnerHandle, String) {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("a.txt"), "hello\r\n").unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        capacity: None,
    });
    let g = owner.generation().to_owned();
    (dir, owner, g)
}

fn typed(at: usize, text: &str) -> WireUpdate {
    WireUpdate {
        changes: vec![WireChange {
            from: at,
            to: at,
            insert: text.into(),
        }],
        hint: WireHint::Typing,
        seal: false,
        selection: None,
    }
}

#[test]
fn open_sync_undo_and_catch_up() {
    let (_dir, owner, g) = start();
    let opened = owner
        .call_blocking(&g, |o| o.open_document("a.txt"))
        .unwrap();
    assert_eq!(opened.text, "hello\n", "replica sees LF");
    let doc = opened.doc.clone();
    let base = opened.state.revision.clone();
    let (d, b) = (doc.clone(), base.clone());
    let reply = owner
        .call_blocking(&g, move |o| o.sync_document(&d, &b, vec![typed(5, "!")]))
        .unwrap();
    let SyncReply::Applied { state } = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(state.len_utf16, 7);
    // A stale base gets the changes, and nothing is applied.
    let (d, b) = (doc.clone(), base.clone());
    let reply = owner
        .call_blocking(&g, move |o| o.sync_document(&d, &b, vec![typed(0, "x")]))
        .unwrap();
    let SyncReply::Behind { changes, .. } = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].insert, "!");
    // Undo from a stale base only catches up; from the current base it undoes.
    let (d, b) = (doc.clone(), base.clone());
    let reply = owner
        .call_blocking(&g, move |o| o.history(&d, &b, false))
        .unwrap();
    assert!(matches!(reply, SyncReply::Behind { .. }));
    let (d, b) = (doc.clone(), state.revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| o.history(&d, &b, false))
        .unwrap();
    let SyncReply::Changes { changes, state } = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(
        (changes[0].from, changes[0].to, changes[0].insert.as_str()),
        (5, 6, "")
    );
    assert!(!state.dirty, "undo back to the saved text is clean");
}

#[test]
fn malformed_ids_and_revisions_are_refused() {
    let (_dir, owner, g) = start();
    let opened = owner
        .call_blocking(&g, |o| o.open_document("a.txt"))
        .unwrap();
    for base in ["", "-1", "1.0", "0x1", "99999999999999999999999", " 1"] {
        let d = opened.doc.clone();
        let b = base.to_owned();
        let err = owner
            .call_blocking(&g, move |o| o.sync_document(&d, &b, vec![]))
            .unwrap_err();
        assert!(matches!(err, BridgeError::Invalid(_)), "{base:?}: {err:?}");
    }
    let err = owner
        .call_blocking(&g, |o| o.sync_document("77", "0", vec![]))
        .unwrap_err();
    assert!(matches!(err, BridgeError::NotFound(_)));
    let d = opened.doc.clone();
    let err = owner
        .call_blocking(&g, move |o| o.syntax_spans(&d, 0, 100_000))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)));
}

#[test]
fn save_reports_through_the_event_channel() {
    let (dir, owner, g) = start();
    let (tx, rx) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            Ok(())
        })
        .unwrap();
    let opened = owner
        .call_blocking(&g, |o| o.open_document("a.txt"))
        .unwrap();
    let (d, b) = (opened.doc.clone(), opened.state.revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| o.sync_document(&d, &b, vec![typed(0, ">")]))
        .unwrap();
    let SyncReply::Applied { state } = reply else {
        panic!()
    };
    let (d, b) = (opened.doc.clone(), state.revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| o.save_document(&d, &b))
        .unwrap();
    assert!(matches!(reply, SyncReply::Saving { .. }));
    let saved = loop {
        match rx
            .recv_timeout(Duration::from_secs(10))
            .expect("saved event")
        {
            Event::Saved { doc, state } => break (doc, state),
            _ => continue,
        }
    };
    assert_eq!(saved.0, opened.doc);
    assert!(!saved.1.unwrap().dirty);
    assert_eq!(
        fs::read(dir.path().join("ws/a.txt")).unwrap(),
        b">hello\r\n"
    );
}
