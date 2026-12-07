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
        secondary: None,
    }
}

#[test]
fn open_sync_undo_and_catch_up() {
    let (_dir, owner, g) = start();
    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    assert_eq!(opened.text, "hello\n", "replica sees LF");
    let doc = opened.doc.clone();
    let base = opened.state.revision.clone();
    let (d, b) = (doc.clone(), base.clone());
    let reply = owner
        .call_blocking(&g, move |o| {
            o.sync_document(&d, &b, None, vec![typed(5, "!")])
        })
        .unwrap();
    let SyncReply::Applied { state } = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(state.len_utf16, 7);
    // A stale base gets the changes, and nothing is applied.
    let (d, b) = (doc.clone(), base.clone());
    let reply = owner
        .call_blocking(&g, move |o| {
            o.sync_document(&d, &b, None, vec![typed(0, "x")])
        })
        .unwrap();
    let SyncReply::Behind { changes, .. } = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].insert, "!");
    // Undo from a stale base only catches up; from the current base it undoes.
    let (d, b) = (doc.clone(), base.clone());
    let reply = owner
        .call_blocking(&g, move |o| o.history(&d, &b, None, false))
        .unwrap();
    assert!(matches!(reply, SyncReply::Behind { .. }));
    let (d, b) = (doc.clone(), state.revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| o.history(&d, &b, None, false))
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
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    for base in ["", "-1", "1.0", "0x1", "99999999999999999999999", " 1"] {
        let d = opened.doc.clone();
        let b = base.to_owned();
        let err = owner
            .call_blocking(&g, move |o| o.sync_document(&d, &b, None, vec![]))
            .unwrap_err();
        assert!(matches!(err, BridgeError::Invalid(_)), "{base:?}: {err:?}");
    }
    let err = owner
        .call_blocking(&g, |o| o.sync_document("77", "0", None, vec![]))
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
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let (d, b) = (opened.doc.clone(), opened.state.revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| {
            o.sync_document(&d, &b, None, vec![typed(0, ">")])
        })
        .unwrap();
    let SyncReply::Applied { state } = reply else {
        panic!()
    };
    let (d, b) = (opened.doc.clone(), state.revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| o.save_document(&d, &b, None))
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

#[test]
fn lost_replies_are_answered_from_the_transaction_record() {
    let (_dir, owner, g) = start();
    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let (d, b) = (opened.doc.clone(), opened.state.revision.clone());
    let send = |d: String, b: String| {
        owner
            .call_blocking(&g, move |o| {
                o.sync_document(&d, &b, Some("w1:1"), vec![typed(0, "x")])
            })
            .unwrap()
    };
    let first = send(d.clone(), b.clone());
    let SyncReply::Applied { state } = first else {
        panic!("{first:?}")
    };
    // Same request again (the first reply was lost).
    let again = send(d.clone(), b.clone());
    assert_eq!(
        again,
        SyncReply::Duplicate {
            applied: state.revision.clone(),
            changes: Some(vec![]),
            state: state.clone(),
        }
    );
    let snapshot = {
        let d = d.clone();
        owner
            .call_blocking(&g, move |o| o.document_snapshot(&d))
            .unwrap()
    };
    assert_eq!(
        snapshot.text, "xhello\n",
        "applied once (the core keeps LF; CRLF is restored on save)"
    );

    // Undo with a transaction id, repeated: undone once.
    let undo = |d: String, b: String| {
        owner
            .call_blocking(&g, move |o| o.history(&d, &b, Some("w1:2"), false))
            .unwrap()
    };
    let r1 = undo(d.clone(), state.revision.clone());
    let r2 = undo(d.clone(), state.revision.clone());
    assert!(matches!(r1, SyncReply::Changes { .. }), "{r1:?}");
    assert_eq!(r1, r2, "the repeat returns the same changes");
    let text = {
        let d = d.clone();
        owner
            .call_blocking(&g, move |o| o.document_snapshot(&d))
            .unwrap()
            .text
    };
    assert_eq!(text, "hello\n");

    // After a reload, the journal's in-flight transaction is probed.
    let probe = {
        let d = d.clone();
        owner
            .call_blocking(&g, move |o| o.probe_transaction(&d, "w1:1"))
            .unwrap()
    };
    assert_eq!(
        probe,
        sorite_web::documents::TxnProbe::Applied {
            revision: state.revision.clone()
        }
    );
    let unknown = {
        let d = d.clone();
        owner
            .call_blocking(&g, move |o| o.probe_transaction(&d, "w1:9"))
            .unwrap()
    };
    assert_eq!(unknown, sorite_web::documents::TxnProbe::NotApplied);
    let current = {
        let d = d.clone();
        owner
            .call_blocking(&g, move |o| o.document_state(&d))
            .unwrap()
            .revision
    };
    let late = owner
        .call_blocking(&g, move |o| {
            o.sync_document(&d, &current, Some("w1:9"), vec![typed(0, "late")])
        })
        .unwrap_err();
    assert!(matches!(late, BridgeError::Invalid(_)), "{late:?}");
}

#[test]
fn digest_and_background_open_over_the_bridge() {
    let (_dir, owner, g) = start();
    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let d = opened.doc.clone();
    let digest = owner
        .call_blocking(&g, move |o| o.document_digest(&d))
        .unwrap();
    assert_eq!(digest.revision, opened.state.revision);
    // FNV-1a over the UTF-16 units of the core text "hello\n" (the client computes
    // the same value; see tests/sync.test.ts).
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for unit in "hello\n".encode_utf16() {
        hash ^= u64::from(unit);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    assert_eq!(digest.digest, format!("{hash:016x}"));
    // Opening the same file again answers at once with the same document.
    let again = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    assert_eq!(again.doc, opened.doc);
    // A missing file is refused through the background path.
    let missing = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("missing.txt", None, r))
        .unwrap_err();
    assert!(
        matches!(missing, BridgeError::NotFound(_) | BridgeError::Refused(_)),
        "{missing:?}"
    );
}

#[test]
fn cancelled_open_answers_cancelled_and_does_not_leave_the_document_open() {
    let (_dir, owner, g) = start();
    let (tx, rx) = mpsc::channel();
    // Start the open and cancel it in the same owner turn, so the cancel
    // certainly arrives while the background read is still pending.
    let found = owner
        .call_blocking(&g, move |o| {
            o.open_document(
                "a.txt",
                Some("req-1".into()),
                Box::new(move |r| tx.send(r).unwrap()),
            );
            Ok(o.cancel_request("req-1"))
        })
        .unwrap();
    assert!(found, "the open was still pending");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap_err(),
        BridgeError::Cancelled
    );
    // Once the read finishes, the document is closed again.
    let mut open = 1;
    for _ in 0..100 {
        open = owner
            .call_blocking(&g, |o| Ok(o.ide.documents().count()))
            .unwrap();
        if open == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(open, 0, "cancelled open left the document open");
    // An unknown id cancels nothing; a bad id is refused.
    assert!(
        !owner
            .call_blocking(&g, |o| Ok(o.cancel_request("nope")))
            .unwrap()
    );
    let long = "x".repeat(65);
    let err = owner
        .call_deferred_blocking(&g, move |o, r| o.open_document("a.txt", Some(long), r))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
}

#[test]
fn events_of_one_turn_are_coalesced_and_bounded() {
    use sorite_web::owner::MAX_EVENTS_PER_TURN;
    use sorite_web::protocol::NoticeLevel;
    let (_dir, owner, g) = start();
    let (tx, rx) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| tx.send(e).unwrap()));
            Ok(())
        })
        .unwrap();
    owner
        .call_blocking(&g, |o| {
            for _ in 0..3 {
                o.emit(Event::Changed);
            }
            for revision in ["5", "6", "7"] {
                o.emit(Event::DocumentChanged {
                    doc: "1".into(),
                    revision: revision.into(),
                });
            }
            o.emit(Event::Saved {
                doc: "1".into(),
                state: None,
            });
            for i in 0..200 {
                o.emit(Event::Notice {
                    level: NoticeLevel::Info,
                    text: format!("n{i}"),
                });
            }
            Ok(())
        })
        .unwrap();
    let mut events = Vec::new();
    while let Ok(e) = rx.recv_timeout(Duration::from_millis(500)) {
        events.push(e);
    }
    let count = |f: &dyn Fn(&Event) -> bool| events.iter().filter(|e| f(e)).count();
    assert_eq!(count(&|e| *e == Event::Changed), 1, "{events:?}");
    let changed: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::DocumentChanged { revision, .. } => Some(revision.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(changed, ["7"], "only the latest revision");
    assert_eq!(count(&|e| matches!(e, Event::Saved { .. })), 1);
    assert!(events.len() <= MAX_EVENTS_PER_TURN, "{}", events.len());
    let Some(Event::Notice { text, .. }) = events.last() else {
        panic!("summary notice last: {events:?}")
    };
    assert!(text.contains("further messages"), "{text}");
}

#[test]
fn two_views_share_one_document_until_the_last_closes() {
    let (_dir, owner, g) = start();
    let open = |owner: &OwnerHandle| {
        owner
            .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
            .unwrap()
    };
    let first = open(&owner);
    let second = open(&owner);
    assert_eq!(first.doc, second.doc, "one core document");
    // View 1 types; view 2 is now behind and gets view 1's change.
    let (d, b) = (first.doc.clone(), first.state.revision.clone());
    owner
        .call_blocking(&g, move |o| {
            o.sync_document(&d, &b, None, vec![typed(5, "!")])
        })
        .unwrap();
    let (d, b) = (second.doc.clone(), second.state.revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| {
            o.sync_document(&d, &b, None, vec![typed(0, ">")])
        })
        .unwrap();
    assert!(matches!(reply, SyncReply::Behind { .. }), "{reply:?}");
    // Closing one view keeps the document for the other, even unsaved.
    let d = first.doc.clone();
    owner
        .call_blocking(&g, move |o| o.close_document(&d, false))
        .unwrap();
    let d = second.doc.clone();
    let state = owner
        .call_blocking(&g, move |o| o.document_state(&d))
        .unwrap();
    assert!(state.dirty);
    // The last view: unsaved changes refuse a plain close; force closes.
    let d = second.doc.clone();
    let err = owner
        .call_blocking(&g, move |o| o.close_document(&d, false))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    let d = second.doc.clone();
    owner
        .call_blocking(&g, move |o| o.close_document(&d, true))
        .unwrap();
    let d = second.doc.clone();
    let err = owner
        .call_blocking(&g, move |o| o.document_state(&d))
        .unwrap_err();
    assert!(matches!(err, BridgeError::NotFound(_)), "{err:?}");
}
