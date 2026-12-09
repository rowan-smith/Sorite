//! Document commands of the host against the real core: the wire format
//! the WebView uses, revision strings, catch-up answers and saving.

use std::fs;
use std::sync::mpsc;
use std::time::Duration;

use sorite_web::documents::{SyncReply, WireChange, WireHint, WireUpdate};
use sorite_web::owner::{OwnerHandle, OwnerOptions, WorkspacePermission, WorkspaceSwitch};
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
        ..Default::default()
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
            // The open was answered by its reply: no `navigate` (the core
            // reports finished background opens as navigation).
            Event::Navigate { .. } => panic!("navigate for an open the frontend asked for"),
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
    // Let the workspace finish loading first (its listing and diagnostics
    // emit events of their own in later turns; slow runners are still
    // busy here), so only the turn below is counted.
    let quiet = Duration::from_millis(750);
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while rx.recv_timeout(quiet).is_ok() {
        assert!(
            std::time::Instant::now() < deadline,
            "the owner never went quiet"
        );
    }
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

fn events(owner: &OwnerHandle, g: &str) -> mpsc::Receiver<Event> {
    let (tx, rx) = mpsc::channel();
    owner
        .call_blocking(g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            Ok(())
        })
        .unwrap();
    rx
}

fn wait_for(rx: &mpsc::Receiver<Event>, what: impl Fn(&Event) -> bool) -> Event {
    loop {
        let e = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("expected event");
        if what(&e) {
            return e;
        }
    }
}

#[test]
fn save_as_writes_a_new_file_inside_the_workspace_only() {
    let (dir, owner, g) = start();
    let ws = dir.path().join("ws");
    fs::create_dir_all(ws.join("sub")).unwrap();
    let rx = events(&owner, &g);
    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let (d, b) = (opened.doc.clone(), opened.state.revision.clone());
    let SyncReply::Applied { state } = owner
        .call_blocking(&g, move |o| {
            o.sync_document(&d, &b, None, vec![typed(0, ">")])
        })
        .unwrap()
    else {
        panic!()
    };
    let save_as = |base: &str, txn: &str, path: &str| {
        let (d, b, t, p) = (
            opened.doc.clone(),
            base.to_owned(),
            txn.to_owned(),
            path.to_owned(),
        );
        owner.call_blocking(&g, move |o| o.save_document_as(&d, &b, Some(&t), &p))
    };
    // Outside the workspace, through `..` or an absolute path: refused.
    for bad in ["../escape.txt", "/tmp/escape.txt", "sub/../../escape.txt"] {
        let err = save_as(&state.revision, "t:0", bad).unwrap_err();
        assert!(matches!(err, BridgeError::Invalid(_)), "{bad}: {err:?}");
    }
    // An existing file is never overwritten.
    let err = save_as(&state.revision, "t:0", "a.txt").unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    // A stale base catches up first and saves nothing.
    let reply = save_as(&opened.state.revision, "t:1", "sub/b.rs").unwrap();
    assert!(matches!(reply, SyncReply::Behind { .. }), "{reply:?}");
    assert!(!ws.join("sub/b.rs").exists());
    let reply = save_as(&state.revision, "t:2", "sub/b.rs").unwrap();
    let SyncReply::SavedAs {
        path,
        language,
        state: saved,
    } = reply
    else {
        panic!("{reply:?}")
    };
    assert_eq!(path, "sub/b.rs");
    assert_eq!(language, "rust", "language follows the new name");
    assert!(!saved.dirty);
    assert_eq!(fs::read(ws.join("sub/b.rs")).unwrap(), b">hello\r\n");
    assert_eq!(
        fs::read(ws.join("a.txt")).unwrap(),
        b"hello\r\n",
        "original untouched"
    );
    let renamed = wait_for(&rx, |e| matches!(e, Event::DocumentRenamed { .. }));
    assert_eq!(
        renamed,
        Event::DocumentRenamed {
            doc: opened.doc.clone(),
            path: "sub/b.rs".into(),
            language: "rust".into()
        }
    );
    // A lost reply repeated: answered from the record, not written again.
    let reply = save_as(&state.revision, "t:2", "sub/b.rs").unwrap();
    assert!(matches!(reply, SyncReply::SavedAs { .. }), "{reply:?}");
}

#[test]
fn reload_refuses_unsaved_changes_unless_forced() {
    let (dir, owner, g) = start();
    let rx = events(&owner, &g);
    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let (d, b) = (opened.doc.clone(), opened.state.revision.clone());
    owner
        .call_blocking(&g, move |o| {
            o.sync_document(&d, &b, None, vec![typed(0, ">")])
        })
        .unwrap();
    fs::write(dir.path().join("ws/a.txt"), "from disk\n").unwrap();
    let d = opened.doc.clone();
    let err = owner
        .call_blocking(&g, move |o| o.reload_document(&d, false))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    let d = opened.doc.clone();
    owner
        .call_blocking(&g, move |o| o.reload_document(&d, true))
        .unwrap();
    wait_for(&rx, |e| matches!(e, Event::DocumentChanged { .. }));
    let d = opened.doc.clone();
    let snap = owner
        .call_blocking(&g, move |o| o.document_snapshot(&d))
        .unwrap();
    assert_eq!(snap.text, "from disk\n");
    assert!(!snap.state.dirty);
}

#[test]
fn switching_workspace_reports_unsaved_documents_then_discards_on_force() {
    let (dir, owner, g) = start();
    let other = dir.path().join("other");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("c.txt"), "c\n").unwrap();
    let rx = events(&owner, &g);
    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let (d, b) = (opened.doc.clone(), opened.state.revision.clone());
    owner
        .call_blocking(&g, move |o| {
            o.sync_document(&d, &b, None, vec![typed(0, ">")])
        })
        .unwrap();
    let target = other.clone();
    let reply = owner
        .call_blocking(&g, move |o| o.switch_workspace(&target, false))
        .unwrap();
    assert_eq!(
        reply,
        WorkspaceSwitch::Unsaved {
            paths: vec!["a.txt".into()]
        }
    );
    // A folder that cannot be read refuses before anything is discarded.
    let missing = dir.path().join("missing");
    let err = owner
        .call_blocking(&g, move |o| o.switch_workspace(&missing, true))
        .unwrap_err();
    assert!(matches!(err, BridgeError::NotFound(_)), "{err:?}");
    let d = opened.doc.clone();
    assert!(
        owner
            .call_blocking(&g, move |o| o.document_state(&d))
            .unwrap()
            .dirty
    );
    let target = other.clone();
    let reply = owner
        .call_blocking(&g, move |o| o.switch_workspace(&target, true))
        .unwrap();
    let WorkspaceSwitch::Opened { workspace } = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(workspace.name, "other");
    wait_for(&rx, |e| matches!(e, Event::WorkspaceChanged { .. }));
    let d = opened.doc.clone();
    let err = owner
        .call_blocking(&g, move |o| o.document_state(&d))
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::NotFound(_)),
        "old documents closed"
    );
    let files = owner.call_blocking(&g, |o| o.list_files()).unwrap();
    assert_eq!(files, vec!["c.txt".to_owned()]);
    assert_eq!(
        fs::read(dir.path().join("ws/a.txt")).unwrap(),
        b"hello\r\n",
        "discarded, not saved"
    );
}

#[test]
fn unsaved_changes_are_offered_to_the_next_session_and_recovered_as_unsaved() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("a.txt"), "hello\n").unwrap();
    let start = || {
        let owner = OwnerHandle::start(OwnerOptions {
            config: Some(dir.path().join("config")),
            workspace: Some(ws.clone()),
            capacity: None,
            ..Default::default()
        });
        let g = owner.generation().to_owned();
        (owner, g)
    };
    // Session 1 edits and ends without saving.
    let (owner, g) = start();
    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let (d, b) = (opened.doc.clone(), opened.state.revision.clone());
    owner
        .call_blocking(&g, move |o| {
            o.sync_document(&d, &b, None, vec![typed(0, "kept ")])
        })
        .unwrap();
    let recovery = dir.path().join("config/recovery");
    let written = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        fs::read_dir(&recovery).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|e| e.path().extension().is_some_and(|x| x == "rec"))
        })
    });
    assert!(written, "a recovery record is written while unsaved");
    owner
        .call_blocking(&g, |o| {
            o.request_quit();
            Ok(())
        })
        .unwrap();
    drop(owner);
    // Session 2 lists it once session 1's lock is gone.
    let mut found = None;
    for _ in 0..50 {
        let (owner, g) = start();
        let list = owner
            .call_blocking(&g, |o| Ok(o.list_recoverable()))
            .unwrap();
        if !list.is_empty() {
            found = Some((owner, g, list));
            break;
        }
        drop(owner);
        std::thread::sleep(Duration::from_millis(100));
    }
    let (owner, g, list) = found.expect("the next session offers the unsaved changes");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].path, "a.txt");
    assert!(!list[0].untitled);
    let key = list[0].key.clone();
    let err = owner
        .call_blocking(&g, |o| o.recover_document(""))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let k = key.clone();
    let recovered = owner
        .call_blocking(&g, move |o| o.recover_document(&k))
        .unwrap();
    assert_eq!(recovered.path, "a.txt");
    assert_eq!(recovered.text, "kept hello\n");
    assert!(recovered.state.dirty, "recovered as unsaved changes");
    assert_eq!(
        fs::read(ws.join("a.txt")).unwrap(),
        b"hello\n",
        "the file is not written"
    );
    let list = owner
        .call_blocking(&g, |o| Ok(o.list_recoverable()))
        .unwrap();
    assert!(list.is_empty(), "a recovered snapshot is no longer offered");
}

#[test]
fn a_discarded_snapshot_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("a.txt"), "x\n").unwrap();
    let start = || {
        let owner = OwnerHandle::start(OwnerOptions {
            config: Some(dir.path().join("config")),
            workspace: Some(ws.clone()),
            capacity: None,
            ..Default::default()
        });
        let g = owner.generation().to_owned();
        (owner, g)
    };
    let (owner, g) = start();
    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let (d, b) = (opened.doc.clone(), opened.state.revision.clone());
    owner
        .call_blocking(&g, move |o| {
            o.sync_document(&d, &b, None, vec![typed(0, "y")])
        })
        .unwrap();
    let recovery = dir.path().join("config/recovery");
    assert!((0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        fs::read_dir(&recovery).is_ok_and(|mut e| {
            e.any(|e| e.is_ok_and(|e| e.path().extension().is_some_and(|x| x == "rec")))
        })
    }));
    owner
        .call_blocking(&g, |o| {
            o.request_quit();
            Ok(())
        })
        .unwrap();
    drop(owner);
    let mut key = None;
    for _ in 0..50 {
        let (owner, g) = start();
        if let Some(first) = owner
            .call_blocking(&g, |o| Ok(o.list_recoverable()))
            .unwrap()
            .first()
        {
            let k = first.key.clone();
            owner
                .call_blocking(&g, move |o| o.discard_recovery(&k))
                .unwrap();
            key = Some(first.key.clone());
            assert!(
                owner
                    .call_blocking(&g, |o| Ok(o.list_recoverable()))
                    .unwrap()
                    .is_empty()
            );
            break;
        }
        drop(owner);
        std::thread::sleep(Duration::from_millis(100));
    }
    let key = key.expect("offered");
    assert!(
        !recovery.join(format!("{key}.rec")).exists(),
        "record deleted"
    );
}

#[test]
fn permissions_change_only_for_the_folder_that_was_confirmed() {
    let (dir, owner, g) = start();
    let rx = events(&owner, &g);
    let root = owner
        .call_blocking(&g, |o| Ok(o.workspace_root()))
        .unwrap()
        .unwrap();
    let hello = owner.call_blocking(&g, |o| Ok(o.hello())).unwrap();
    let info = hello.workspace.unwrap();
    assert!(!info.trusted, "restricted by default");
    assert!(info.sharing, "sharing allowed by default");
    // A confirmation for another folder changes nothing.
    let other = dir.path().to_path_buf();
    let err = owner
        .call_blocking(&g, move |o| {
            o.set_workspace_permission(WorkspacePermission::Trust, true, &other)
        })
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    let r = root.clone();
    let info = owner
        .call_blocking(&g, move |o| {
            o.set_workspace_permission(WorkspacePermission::Trust, true, &r)
        })
        .unwrap();
    assert!(info.trusted);
    let changed = wait_for(&rx, |e| matches!(e, Event::PermissionsChanged { .. }));
    assert!(matches!(changed, Event::PermissionsChanged { workspace } if workspace.trusted));
    let r = root.clone();
    let info = owner
        .call_blocking(&g, move |o| {
            o.set_workspace_permission(WorkspacePermission::Sharing, false, &r)
        })
        .unwrap();
    assert!(info.trusted && !info.sharing);
    // Saved: a new session for the same config sees the decisions.
    drop(owner);
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(dir.path().join("ws")),
        capacity: None,
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let info = owner
        .call_blocking(&g, |o| Ok(o.hello()))
        .unwrap()
        .workspace
        .unwrap();
    assert!(info.trusted && !info.sharing);
}

/// H07: the file given on the command line is read while the WebView
/// starts; the page's open takes that read over (one core document, one
/// view), whether it asks before or after the read finished.
#[test]
fn command_line_file_is_opened_early_and_taken_over() {
    for wait in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("ws");
        fs::create_dir_all(&ws).unwrap();
        fs::write(ws.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        fs::write(ws.join("a.txt"), "early\n").unwrap();
        let owner = OwnerHandle::start(OwnerOptions {
            config: Some(dir.path().join("config")),
            workspace: Some(ws.join("a.txt")),
            capacity: None,
            ..Default::default()
        });
        let g = owner.generation().to_owned();
        let initial = owner
            .call_blocking(&g, |o| Ok(o.hello().initial_file))
            .unwrap();
        assert_eq!(initial.as_deref(), Some("a.txt"));
        if wait {
            std::thread::sleep(Duration::from_millis(300));
        }
        let first = owner
            .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
            .unwrap();
        assert_eq!(first.text, "early\n");
        let second = owner
            .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
            .unwrap();
        assert_eq!(first.doc, second.doc, "one core document (wait={wait})");
        // Two views: the first close keeps it, the second closes it.
        let d = first.doc.clone();
        owner
            .call_blocking(&g, move |o| o.close_document(&d, false))
            .unwrap();
        let d = first.doc.clone();
        owner
            .call_blocking(&g, move |o| o.close_document(&d, false))
            .unwrap();
        let d = first.doc.clone();
        let again = owner.call_blocking(&g, move |o| o.close_document(&d, false));
        assert!(again.is_err(), "closed after its two views (wait={wait})");
    }
}
