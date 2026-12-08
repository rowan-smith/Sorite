//! Explorer and file operations through the host: the core's lazily read
//! tree, checked create/rename/delete, and open documents following them.

use std::fs;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sorite_web::documents::{SyncReply, WireChange, WireHint, WireUpdate};
use sorite_web::files::{FileOpReply, FolderReply, WireEntry};
use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::{BridgeError, Event};

struct Session {
    _dir: tempfile::TempDir,
    ws: std::path::PathBuf,
    owner: OwnerHandle,
    g: String,
    events: mpsc::Receiver<Event>,
}

fn session() -> Session {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(ws.join("src/deep")).unwrap();
    fs::write(ws.join("a.txt"), "a\n").unwrap();
    fs::write(ws.join("src/main.rs"), "fn main() {}\n").unwrap();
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
    Session {
        _dir: dir,
        ws,
        owner,
        g,
        events,
    }
}

fn wait_for(
    events: &mpsc::Receiver<Event>,
    what: &str,
    mut f: impl FnMut(&Event) -> bool,
) -> Event {
    let deadline = Instant::now() + Duration::from_secs(20);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if let Ok(e) = events.recv_timeout(left)
            && f(&e)
        {
            return e;
        }
    }
    panic!("timed out waiting for {what}");
}

/// A folder's entries, waiting for the core to read it.
fn listed(s: &Session, path: &str) -> Vec<WireEntry> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let p = path.to_owned();
        match s
            .owner
            .call_blocking(&s.g, move |o| o.list_folder(&p))
            .unwrap()
        {
            FolderReply::Listed { entries, error, .. } => {
                assert_eq!(error, None);
                return entries;
            }
            FolderReply::Loading => {
                assert!(Instant::now() < deadline, "{path} never listed");
                let _ = s.events.recv_timeout(Duration::from_millis(200));
            }
        }
    }
}

fn names(entries: &[WireEntry]) -> Vec<(&str, &str, bool)> {
    entries
        .iter()
        .map(|e| (e.name.as_str(), e.path.as_str(), e.folder))
        .collect()
}

#[test]
fn folders_are_read_lazily_and_paths_stay_inside() {
    let s = session();
    let root = listed(&s, "");
    assert_eq!(
        names(&root),
        [("src", "src", true), ("a.txt", "a.txt", false)]
    );
    let first = s
        .owner
        .call_blocking(&s.g, |o| o.list_folder("src"))
        .unwrap();
    assert_eq!(first, FolderReply::Loading, "read on demand");
    wait_for(&s.events, "explorerChanged", |e| {
        matches!(e, Event::ExplorerChanged)
    });
    assert_eq!(
        names(&listed(&s, "src")),
        [
            ("deep", "src/deep", true),
            ("main.rs", "src/main.rs", false)
        ]
    );
    for bad in ["../ws", "/etc", "src/../a.txt", "src/./main.rs"] {
        let err = s
            .owner
            .call_blocking(&s.g, move |o| o.list_folder(bad))
            .unwrap_err();
        assert!(matches!(err, BridgeError::Invalid(_)), "{bad}: {err:?}");
    }
    // Only folders the core listed: an unexpanded one is not found.
    let err = s
        .owner
        .call_blocking(&s.g, |o| o.list_folder("src/deep/none"))
        .unwrap_err();
    assert!(matches!(err, BridgeError::NotFound(_)), "{err:?}");
    let err = s
        .owner
        .call_blocking(&s.g, |o| o.list_folder("a.txt"))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
}

#[test]
fn create_rename_and_delete_follow_open_documents() {
    let s = session();
    listed(&s, "");
    listed(&s, "src");

    // A created file opens (navigate) and appears in its folder.
    let reply = s
        .owner
        .call_blocking(&s.g, |o| o.create_entry("src", "new.rs", false))
        .unwrap();
    assert_eq!(
        reply,
        FileOpReply::Started {
            path: "src/new.rs".into()
        }
    );
    wait_for(&s.events, "navigate to the new file", |e| {
        matches!(e, Event::Navigate { .. })
    });
    assert!(s.ws.join("src/new.rs").is_file());
    for bad in ["", "a/b", "..", " lead"] {
        let err = s
            .owner
            .call_blocking(&s.g, move |o| o.create_entry("src", bad, false))
            .unwrap_err();
        assert!(matches!(err, BridgeError::Refused(_)), "{bad:?}: {err:?}");
    }
    let err = s
        .owner
        .call_blocking(&s.g, |o| o.create_entry("", "a.txt", false))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");

    // Rename an open document with an unsaved edit: it follows, edit kept.
    let opened = s
        .owner
        .call_deferred_blocking(&s.g, |o, r| o.open_document("src/main.rs", None, r))
        .unwrap();
    let doc = opened.doc.clone();
    let (d, base) = (doc.clone(), opened.state.revision.clone());
    let reply = s
        .owner
        .call_blocking(&s.g, move |o| {
            o.sync_document(
                &d,
                &base,
                None,
                vec![WireUpdate {
                    changes: vec![WireChange {
                        from: 0,
                        to: 0,
                        insert: "// x\n".into(),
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
    s.owner
        .call_blocking(&s.g, |o| o.rename_entry("src", "lib"))
        .unwrap();
    let renamed = wait_for(
        &s.events,
        "documentRenamed",
        |e| matches!(e, Event::DocumentRenamed { doc: d, .. } if *d == doc),
    );
    assert_eq!(
        renamed,
        Event::DocumentRenamed {
            doc: doc.clone(),
            path: "lib/main.rs".into(),
            language: "rust".into(),
        }
    );
    assert!(s.ws.join("lib/main.rs").is_file() && !s.ws.join("src").exists());
    let d = doc.clone();
    let text = s
        .owner
        .call_blocking(&s.g, move |o| o.document_snapshot(&d))
        .unwrap()
        .text;
    assert_eq!(text, "// x\nfn main() {}\n");

    // Delete: refused while unsaved, then discarded on request.
    let reply = s
        .owner
        .call_blocking(&s.g, |o| o.delete_entry("lib", false))
        .unwrap();
    assert_eq!(
        reply,
        FileOpReply::Unsaved {
            name: "main.rs".into()
        }
    );
    assert!(s.ws.join("lib/main.rs").exists());
    s.owner
        .call_blocking(&s.g, |o| o.delete_entry("lib", true))
        .unwrap();
    wait_for(
        &s.events,
        "documentClosed",
        |e| matches!(e, Event::DocumentClosed { doc: d } if *d == doc),
    );
    assert!(!s.ws.join("lib").exists());
    let d = doc.clone();
    let err = s
        .owner
        .call_blocking(&s.g, move |o| o.document_snapshot(&d))
        .unwrap_err();
    assert!(matches!(err, BridgeError::NotFound(_)), "{err:?}");
    // The folder itself is never renamed or deleted here.
    let err = s
        .owner
        .call_blocking(&s.g, |o| o.delete_entry("", true))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
}
