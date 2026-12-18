//! Find and replace through the core, as the WebView's find bar uses them:
//! UTF-16 offsets, revision tags, stale answers and size limits; and the
//! comparison of a buffer with its file.

use std::fs;
use std::time::{Duration, Instant};

use sorite_web::editing::{ReplaceReply, WireQuery};
use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::BridgeError;
use sorite_web::vcs_diff::{WireComparison, WireDiffSide};

fn query(pattern: &str, regex: bool) -> WireQuery {
    WireQuery {
        pattern: pattern.into(),
        regex,
        case_sensitive: false,
        whole_word: false,
        scope: None,
    }
}

#[test]
fn find_and_replace_in_utf16_against_a_revision() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    // An astral character first: UTF-16 offsets differ from char offsets.
    fs::write(ws.join("a.txt"), "😀 cat Cat\ncat\n").unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws.clone()),
        capacity: None,
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let doc = opened.doc.clone();

    let d = doc.clone();
    let found = owner
        .call_blocking(&g, move |o| o.find_in_document(&d, &query("cat", false)))
        .unwrap();
    assert_eq!(found.matches, vec![(3, 6), (7, 10), (11, 14)]);
    assert!(!found.truncated);
    let revision = found.revision.clone();

    // One match, with a regex capture; the others stay.
    let (d, r) = (doc.clone(), revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| {
            o.replace_in_document(&d, &query("(c)at", true), "${1}ow", &r, Some((7, 10)))
        })
        .unwrap();
    assert_eq!(reply, ReplaceReply::Replaced { count: 1 });
    // The old revision is stale now, and so is a range that is no match.
    let (d, r) = (doc.clone(), revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| {
            o.replace_in_document(&d, &query("cat", false), "x", &r, None)
        })
        .unwrap();
    assert_eq!(reply, ReplaceReply::Stale);
    let d = doc.clone();
    let now = owner
        .call_blocking(&g, move |o| o.find_in_document(&d, &query("cat", false)))
        .unwrap();
    let (d, r) = (doc.clone(), now.revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| {
            o.replace_in_document(&d, &query("cat", false), "x", &r, Some((4, 6)))
        })
        .unwrap();
    assert_eq!(reply, ReplaceReply::Stale, "not a match");

    // Everything else in one step.
    let (d, r) = (doc.clone(), now.revision.clone());
    let reply = owner
        .call_blocking(&g, move |o| {
            o.replace_in_document(&d, &query("cat", false), "dog", &r, None)
        })
        .unwrap();
    assert_eq!(reply, ReplaceReply::Replaced { count: 2 });
    let d = doc.clone();
    let snapshot = owner
        .call_blocking(&g, move |o| o.document_snapshot(&d))
        .unwrap();
    assert_eq!(snapshot.text, "😀 dog Cow\ndog\n");

    // Bad input is refused before the core sees it.
    let d = doc.clone();
    let err = owner
        .call_blocking(&g, move |o| o.find_in_document(&d, &query("", false)))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let d = doc.clone();
    let err = owner
        .call_blocking(&g, move |o| o.find_in_document(&d, &query("(", true)))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let (d, r) = (doc.clone(), snapshot.state.revision.clone());
    let err = owner
        .call_blocking(&g, move |o| {
            o.replace_in_document(&d, &query("dog", false), "x", &r, Some((1, 2)))
        })
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::Invalid(_)),
        "inside a surrogate pair: {err:?}"
    );
}

#[test]
fn compare_with_disk_returns_the_file_and_the_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("a.txt"), "one\r\ntwo\r\n").unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws.clone()),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let doc = opened.doc.clone();
    let (d, b) = (doc.clone(), opened.state.revision.clone());
    owner
        .call_blocking(&g, move |o| {
            o.sync_document(
                &d,
                &b,
                None,
                vec![sorite_web::documents::WireUpdate {
                    changes: vec![sorite_web::documents::WireChange {
                        from: 0,
                        to: 3,
                        insert: "ONE".into(),
                    }],
                    hint: sorite_web::documents::WireHint::Standalone,
                    seal: false,
                    selection: None,
                    secondary: None,
                }],
            )
        })
        .unwrap();
    // Someone else changes the file too.
    fs::write(ws.join("a.txt"), "one\r\ntwo\r\nthree\r\n").unwrap();
    let d = doc.clone();
    let reply = owner
        .call_blocking(&g, move |o| o.compare_with_disk(&d))
        .unwrap();
    // Both as the replica sees text (LF).
    assert_eq!(reply.disk, "one\ntwo\nthree\n");
    assert_eq!(reply.buffer, "ONE\ntwo\n");
    assert_ne!(reply.revision, opened.state.revision);
    // Outside any repository the core compares the two itself (NF-028:
    // the page shows the core's hunks rather than diffing on its own).
    let id = owner
        .call_blocking(&g, |o| {
            o.vcs_compare("a.txt", &WireDiffSide::Disk, &WireDiffSide::Buffer)
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let ready = loop {
        let i = id.clone();
        match owner
            .call_blocking(&g, move |o| o.vcs_comparison(&i))
            .unwrap()
        {
            WireComparison::Loading if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20))
            }
            WireComparison::Ready(ready) => break *ready,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(ready.left.side, WireDiffSide::Disk);
    assert_eq!(ready.right.side, WireDiffSide::Buffer);
    assert!(ready.actions.is_empty(), "no repository, nothing to apply");
    let hunks = ready.hunks.expect("hunks");
    assert_eq!(hunks.len(), 2, "{hunks:?}");

    // A file that is gone is refused with the reader's reason.
    fs::remove_file(ws.join("a.txt")).unwrap();
    let d = doc.clone();
    let err = owner
        .call_blocking(&g, move |o| o.compare_with_disk(&d))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
}
