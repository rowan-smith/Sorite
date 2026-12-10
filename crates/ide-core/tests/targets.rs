//! PF-006A: execution targets. A root served through the synthetic test
//! target keeps editing local and responsive whatever the target does:
//! latency, lost or failed replies, disconnection and reconnection.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_contracts::wire::{ContractError, ExecutionTarget, Invalidation};
use ide_core::config::ConfigPaths;
use ide_core::documents::{DocumentId, OpenError, SaveError};
use ide_core::fileops::FileOpError;
use ide_core::targets::TargetState;
use ide_core::testing::TestTarget;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeEvent, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
    doc: DocumentId,
    remote: TestTarget,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/a.txt"), "one\n").unwrap();
    fs::write(root.join("src/b.txt"), "two\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    let doc = ide.open_file(&root.join("src/a.txt")).unwrap();
    // Listings of the open folder finish first.
    ide.wait_for_background(Duration::from_secs(5));
    ide.poll(Instant::now());
    let id = ide.workspace().unwrap().id();
    let remote = TestTarget::attach(&mut ide, id, "box");
    ide.take_invalidations();
    Fixture {
        _dir: dir,
        root,
        ide,
        doc,
        remote,
    }
}

impl Fixture {
    fn text(&self) -> String {
        self.ide.document(self.doc).unwrap().text.text()
    }

    fn dirty(&self) -> bool {
        self.ide.document(self.doc).unwrap().is_dirty()
    }

    fn type_text(&mut self, text: &str) {
        self.ide.edit(self.doc, EditCommand::Type(text.into()));
    }

    fn state(&self) -> TargetState {
        self.ide.target_status(self.remote.target()).unwrap().state
    }

    /// Poll until `done` sees the events, at most 5 s.
    fn until(&mut self, mut done: impl FnMut(&[IdeEvent]) -> bool) -> Vec<IdeEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut all = Vec::new();
        loop {
            all.extend(self.ide.poll(Instant::now()));
            if done(&all) {
                return all;
            }
            assert!(Instant::now() < deadline, "timed out: {all:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

fn saved(events: &[IdeEvent], doc: DocumentId) -> bool {
    events
        .iter()
        .any(|e| matches!(e, IdeEvent::Saved(id) if *id == doc))
}

fn save_failed(events: &[IdeEvent], doc: DocumentId) -> Option<&SaveError> {
    events.iter().find_map(|e| match e {
        IdeEvent::SaveFailed { id, error } if *id == doc => Some(error),
        _ => None,
    })
}

#[test]
fn local_is_always_connected_and_roots_are_local_until_attached() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&base).unwrap();
    let all = ide.targets();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].target, ExecutionTarget::Local);
    assert_eq!(all[0].state, TargetState::Connected);
    assert_eq!(ide.target_of(&base.join("x")), ExecutionTarget::Local);
}

#[test]
fn disconnected_entry_points_refuse_with_a_typed_error_and_editing_goes_on() {
    let mut f = fixture();
    assert_eq!(
        f.ide.target_of(&f.root.join("src/a.txt")),
        *f.remote.target()
    );
    f.remote.disconnect(&mut f.ide);
    assert_eq!(f.state(), TargetState::Disconnected);
    assert!(f.ide.take_invalidations().contains(&Invalidation::Target {
        target: f.remote.target().clone()
    }));

    // Editing, undo and redo never consult the target.
    f.type_text("x");
    f.type_text("y");
    f.ide.undo(f.doc);
    f.ide.redo(f.doc);
    assert_eq!(f.text(), "xyone\n");
    assert!(f.dirty());

    let doc = f.doc;
    assert!(matches!(
        f.ide.save(doc),
        Err(SaveError::Target {
            error: ContractError::Disconnected,
            ..
        })
    ));
    f.ide.save_async(doc).unwrap();
    let events = f.ide.poll(Instant::now());
    assert!(matches!(
        save_failed(&events, doc),
        Some(SaveError::Target {
            error: ContractError::Disconnected,
            ..
        })
    ));
    assert!(matches!(
        f.ide.open_file(&f.root.join("src/b.txt")),
        Err(OpenError::Target {
            error: ContractError::Disconnected,
            ..
        })
    ));
    assert!(matches!(f.ide.reload(doc), Err(OpenError::Target { .. })));
    let src = f.root.join("src");
    assert!(matches!(
        f.ide.create_file(&src, "c.txt"),
        Err(FileOpError::Target(ContractError::Disconnected))
    ));
    let root_id = f.ide.workspace().unwrap().id();
    assert_eq!(
        f.ide.open_terminal_in(root_id, 24, 80).unwrap_err(),
        ContractError::Disconnected.to_string()
    );
    assert_eq!(f.text(), "xyone\n", "unsaved text is untouched");
    assert_eq!(
        fs::read_to_string(f.root.join("src/a.txt")).unwrap(),
        "one\n"
    );

    // Back: one coalesced Resync, a new epoch, then the save goes through
    // with every edit made meanwhile.
    f.type_text("z");
    f.remote.reconnect(&mut f.ide);
    let status = f.ide.target_status(f.remote.target()).unwrap();
    assert_eq!(status.epoch, 1);
    assert_eq!(status.state, TargetState::Resynchronising);
    let marks = f.ide.take_invalidations();
    let resyncs = marks
        .iter()
        .filter(|m| matches!(m, Invalidation::Resync { target } if target == f.remote.target()))
        .count();
    assert_eq!(resyncs, 1, "{marks:?}");
    assert_eq!(f.state(), TargetState::Connected);
    assert_eq!(f.text(), "xyzone\n");
    f.ide.save(doc).unwrap();
    assert!(!f.dirty());
    assert_eq!(
        fs::read_to_string(f.root.join("src/a.txt")).unwrap(),
        "xyzone\n"
    );
}

#[test]
fn latency_delays_replies_but_never_editing() {
    let mut f = fixture();
    let latency = Duration::from_millis(200);
    f.remote.set_latency(latency);
    f.type_text("x");
    let doc = f.doc;
    let asked = Instant::now();
    f.ide.save_async(doc).unwrap();
    // While the reply is held, typing goes on at local speed.
    let mut slowest = Duration::ZERO;
    for _ in 0..200 {
        let t = Instant::now();
        f.type_text("k");
        slowest = slowest.max(t.elapsed());
        f.ide.poll(Instant::now());
    }
    assert!(
        slowest < latency / 2,
        "an edit waited for the target: {slowest:?}"
    );
    let events = f.until(|e| saved(e, doc));
    assert!(asked.elapsed() >= latency, "the reply was held");
    assert!(save_failed(&events, doc).is_none());
    // The written revision is confirmed; the later edits stay dirty.
    assert!(f.dirty());
    assert_eq!(
        fs::read_to_string(f.root.join("src/a.txt")).unwrap(),
        "xone\n"
    );
}

#[test]
fn lost_and_failed_replies_are_reported_and_not_replayed() {
    let mut f = fixture();
    let doc = f.doc;
    f.type_text("x");
    f.remote.drop_replies(1);
    f.ide.save_async(doc).unwrap();
    let events = f.until(|e| save_failed(e, doc).is_some());
    assert!(matches!(
        save_failed(&events, doc),
        Some(SaveError::Target {
            error: ContractError::Interrupted,
            ..
        })
    ));
    assert!(f.dirty(), "an unconfirmed save leaves the buffer dirty");
    assert_eq!(f.text(), "xone\n");
    for _ in 0..20 {
        assert!(!saved(&f.ide.poll(Instant::now()), doc), "never replayed");
        std::thread::sleep(Duration::from_millis(2));
    }

    f.remote.fail_replies(
        1,
        ContractError::Unavailable {
            reason: "the host is busy".into(),
        },
    );
    f.ide.open_file_async(&f.root.join("src/b.txt")).unwrap();
    let events = f.until(|e| {
        e.iter()
            .any(|e| matches!(e, IdeEvent::Notice(n) if format!("{n:?}").contains("b.txt")))
    });
    assert!(!events.iter().any(|e| matches!(e, IdeEvent::Navigate(_))));
}

#[test]
fn a_disconnection_interrupts_work_in_flight_and_its_late_reply_is_dropped() {
    let mut f = fixture();
    let doc = f.doc;
    f.remote.set_latency(Duration::from_millis(100));
    f.type_text("x");
    f.ide.save_async(doc).unwrap();
    // Let the write finish and its reply be held.
    std::thread::sleep(Duration::from_millis(30));
    f.ide.poll(Instant::now());
    f.remote.disconnect(&mut f.ide);
    let events = f.until(|e| save_failed(e, doc).is_some());
    assert!(matches!(
        save_failed(&events, doc),
        Some(SaveError::Target {
            error: ContractError::Interrupted,
            ..
        })
    ));
    f.remote.reconnect(&mut f.ide);
    std::thread::sleep(Duration::from_millis(150));
    for _ in 0..10 {
        let events = f.ide.poll(Instant::now());
        assert!(!saved(&events, doc), "the old epoch's reply is dropped");
    }
    assert!(f.dirty());
    assert_eq!(f.text(), "xone\n");
}
