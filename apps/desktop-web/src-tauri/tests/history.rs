//! Local history and file operations through the host (Phase 3 task 004):
//! opt-in per folder, copies listed and read, a deleted file restored
//! through the review, secret files excluded, and file operations checked,
//! listed and undone.

use std::fs;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sorite_web::files::FileOpReply;
use sorite_web::history::{WireDeletedFiles, WireHistory, WireHistoryText, WireResourceOp};
use sorite_web::navigation::ReviewOutcome;
use sorite_web::owner::{Owner, OwnerHandle, OwnerOptions};
use sorite_web::protocol::{BridgeError, Event};
use sorite_web::vcs_diff::{WireComparison, WireDiffSide};

struct Session {
    _dir: tempfile::TempDir,
    ws: std::path::PathBuf,
    owner: OwnerHandle,
    g: String,
    events: mpsc::Receiver<Event>,
}

impl Session {
    fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Owner) -> Result<T, BridgeError> + Send + 'static,
    ) -> Result<T, BridgeError> {
        self.owner.call_blocking(&self.g, f)
    }

    /// Repeat `f` until it returns `Some`, waiting for events between.
    fn until<T>(&self, what: &str, mut f: impl FnMut(&Self) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(v) = f(self) {
                return v;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            let _ = self.events.recv_timeout(Duration::from_millis(50));
        }
    }

    fn text(&self, id: &str) -> String {
        self.until("a copy's text", |s| {
            let id = id.to_owned();
            match s.call(move |o| o.history_text(&id)).unwrap() {
                WireHistoryText::Ready { text } => Some(text),
                WireHistoryText::Failed { message } => panic!("{message}"),
                WireHistoryText::Loading => None,
            }
        })
    }
}

fn session() -> Session {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(ws.join("src")).unwrap();
    fs::write(ws.join("a.txt"), "a\n").unwrap();
    fs::write(ws.join(".env"), "TOKEN=secret\n").unwrap();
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

#[test]
fn history_is_opt_in_excludes_secrets_and_restores_a_deleted_file_through_review() {
    let s = session();
    // Off until the user turns it on for the folder.
    assert!(matches!(
        s.call(|o| o.history_state("a.txt")).unwrap(),
        WireHistory::Off { .. }
    ));
    s.call(|o| o.set_history_enabled("", true)).unwrap();
    assert!(matches!(
        s.call(|o| o.history_state(".env")).unwrap(),
        WireHistory::Excluded { .. }
    ));

    // Opening takes a copy.
    s.owner
        .call_deferred_blocking(&s.g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let entries = s.until("the opened copy", |s| {
        match s.call(|o| o.history_state("a.txt")).unwrap() {
            WireHistory::Ready {
                entries, enabled, ..
            } if !entries.is_empty() => {
                assert!(enabled);
                Some(entries)
            }
            _ => None,
        }
    });
    assert_eq!(entries[0].label, "Opened");
    assert_eq!(s.text(&entries[0].id), "a\n");

    // The core compares a copy with the editor itself (NF-028): no
    // repository, no actions; the page draws its hunks.
    let copy = WireDiffSide::LocalCopy {
        id: entries[0].id.clone(),
    };
    let id = s
        .call(move |o| o.vcs_compare("a.txt", &copy, &WireDiffSide::Buffer))
        .unwrap();
    let ready = s.until("the copy's comparison", |s| {
        let id = id.clone();
        match s.call(move |o| o.vcs_comparison(&id)).unwrap() {
            WireComparison::Loading => None,
            WireComparison::Ready(r) => Some(r),
            other => panic!("{other:?}"),
        }
    });
    assert!(matches!(ready.left.side, WireDiffSide::LocalCopy { .. }));
    assert_eq!(ready.right.side, WireDiffSide::Buffer);
    assert!(ready.actions.is_empty());
    assert_eq!(
        ready.hunks.map(|h| h.len()),
        Some(0),
        "the copy is the text"
    );

    // Deleted as a file operation: the open document closes, a copy stays.
    let reply = s
        .call(|o| {
            o.file_operation(
                "Delete a.txt",
                &[WireResourceOp::Delete {
                    path: "a.txt".into(),
                    discard: false,
                }],
            )
        })
        .unwrap();
    assert!(matches!(reply, FileOpReply::Started { .. }));
    let deleted = s.until("the deleted file listed", |s| {
        match s.call(|o| o.history_deleted()).unwrap() {
            WireDeletedFiles::Listed { files } if !files.is_empty() => Some(files),
            _ => None,
        }
    });
    assert!(!s.ws.join("a.txt").exists());
    assert_eq!(deleted[0].path, "a.txt");
    let id = deleted[0].entry.id.clone();
    assert_eq!(s.text(&id), "a\n");

    // Restoring goes through the review and creates an unsaved file.
    s.call(move |o| o.history_restore("a.txt", &id)).unwrap();
    let review = s.call(|o| Ok(o.review_state())).unwrap().expect("review");
    assert!(review.files[0].is_new);
    assert_eq!(
        s.call(|o| o.review_answer(true, &[])).unwrap(),
        ReviewOutcome::Applied
    );
    assert!(!s.ws.join("a.txt").exists(), "nothing written until saved");

    // Clearing removes the copies of the folder's files.
    s.call(|o| o.clear_history("")).unwrap();
    s.until("history cleared", |s| {
        match s.call(|o| o.history_deleted()).unwrap() {
            WireDeletedFiles::Listed { files } if files.is_empty() => Some(()),
            _ => None,
        }
    });
}

#[test]
fn file_operations_are_checked_listed_and_undone() {
    let s = session();
    let duplicate = s
        .call(|o| {
            o.file_operation(
                "Duplicate",
                &[WireResourceOp::Duplicate {
                    path: "src/main.rs".into(),
                }],
            )
        })
        .unwrap();
    assert_eq!(
        duplicate,
        FileOpReply::Started {
            path: "src/main copy.rs".into()
        }
    );
    let ops = s.until("the duplicate done", |s| {
        let ops = s.call(|o| Ok(o.file_operations())).unwrap();
        (!ops[0].running).then_some(ops)
    });
    assert!(s.ws.join("src/main copy.rs").is_file());
    assert_eq!(ops[0].steps, ["Copy src/main.rs to src/main copy.rs"]);
    assert!(ops[0].undoable);

    // Nothing is overwritten; nothing leaves the workspace.
    for op in [
        WireResourceOp::Move {
            from: "a.txt".into(),
            to: "src/main.rs".into(),
        },
        WireResourceOp::Copy {
            from: "a.txt".into(),
            to: "../outside.txt".into(),
        },
    ] {
        let err = s.call(move |o| o.file_operation("Bad", &[op])).unwrap_err();
        assert!(
            matches!(err, BridgeError::Refused(_) | BridgeError::Invalid(_)),
            "{err:?}"
        );
    }
    assert_eq!(
        fs::read_to_string(s.ws.join("src/main.rs")).unwrap(),
        "fn main() {}\n"
    );

    // A folder created and filled in one transaction, then undone.
    s.call(|o| {
        o.file_operation(
            "Organise",
            &[
                WireResourceOp::CreateFolder { path: "lib".into() },
                WireResourceOp::Move {
                    from: "a.txt".into(),
                    to: "lib/a.txt".into(),
                },
            ],
        )
    })
    .unwrap();
    let id = s.until("organise done", |s| {
        let ops = s.call(|o| Ok(o.file_operations())).unwrap();
        (!ops[0].running).then(|| ops[0].id.clone())
    });
    assert!(s.ws.join("lib/a.txt").is_file());
    s.call(move |o| o.undo_file_operation(&id)).unwrap();
    s.until("undo done", |s| {
        let ops = s.call(|o| Ok(o.file_operations())).unwrap();
        ops[0].undone.then_some(())
    });
    assert!(s.ws.join("a.txt").is_file());
    assert!(!s.ws.join("lib").exists());
}
