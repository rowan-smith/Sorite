//! The workbench's side of the workspace boundary against the synthetic
//! execution target (PF-006A): nothing blocks, slow and failed replies
//! show as pending and errors, a lost connection keeps unsaved text, and
//! reconnection resynchronises views.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::{ConfigPaths, WorkbenchLayout};
use ide_core::contracts::Place;
use ide_core::documents::DocumentId;
use ide_core::testing::{ReplyKind, TestTarget};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::events;
use ide_workbench::model::resources::Resources;
use ide_workbench::model::service::{Connection, Request, SaveState, Saves, connection};
use ide_workbench::model::views::ViewSet;

struct Rig {
    ide: Ide,
    doc: DocumentId,
    remote: TestTarget,
    root: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.rs"), "fn main() {}\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    let doc = ide.open_file(&root.join("src/a.rs")).unwrap();
    ide.wait_for_background(Duration::from_secs(5));
    let id = ide.workspace().unwrap().id();
    let remote = TestTarget::attach(&mut ide, id, "box");
    Rig {
        ide,
        doc,
        remote,
        root,
        _dir: dir,
    }
}

fn revision(ide: &Ide, doc: DocumentId) -> u64 {
    ide.document(doc).unwrap().text.revision().0
}

/// Poll the core until `done` or `limit`, feeding save events.
fn pump(ide: &mut Ide, saves: &mut Saves, limit: Duration, done: impl Fn(&Saves) -> bool) {
    let end = Instant::now() + limit;
    while Instant::now() < end && !done(saves) {
        let events = ide.poll(Instant::now());
        saves.observe(&events);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn typing_never_waits_on_a_slow_or_lost_workspace() {
    let mut r = rig();
    r.remote.set_latency(Duration::from_secs(2));
    let mut saves = Saves::default();
    saves.save(&mut r.ide, r.doc, Instant::now());
    let mut slowest = Duration::ZERO;
    for _ in 0..200 {
        let t = Instant::now();
        r.ide.edit(r.doc, EditCommand::Type("x".into()));
        r.ide.poll(Instant::now());
        slowest = slowest.max(t.elapsed());
    }
    // Waiting on the 2 s reply would take 2 s; nothing comes close.
    assert!(slowest < Duration::from_millis(500), "{slowest:?}");
    assert!(matches!(saves.state(r.doc), Some(SaveState::Saving { .. })));
    assert!(saves.slow(r.doc, Instant::now() + Duration::from_secs(1)));

    r.remote.disconnect(&mut r.ide);
    let mut slowest = Duration::ZERO;
    for _ in 0..200 {
        let t = Instant::now();
        r.ide.edit(r.doc, EditCommand::Type("y".into()));
        r.ide.poll(Instant::now());
        slowest = slowest.max(t.elapsed());
    }
    assert!(slowest < Duration::from_millis(500), "{slowest:?}");
    assert!(r.ide.document(r.doc).unwrap().is_dirty());
}

#[test]
fn a_lost_connection_keeps_unsaved_text_and_reconnection_resynchronises() {
    let mut r = rig();
    let mut saves = Saves::default();
    let mut views = ViewSet::default();
    let layout = WorkbenchLayout::default();
    views.frame(&layout, &|_| true);
    r.ide.take_invalidations();
    let target = r.remote.target().clone();
    assert_eq!(connection(&r.ide, &target, None), Connection::Connected);
    assert_eq!(
        connection(&r.ide, &target, Some(Duration::from_secs(2))),
        Connection::Degraded
    );

    r.ide.edit(r.doc, EditCommand::Type("// unsaved\n".into()));
    r.remote.disconnect(&mut r.ide);
    assert_eq!(connection(&r.ide, &target, None), Connection::Disconnected);
    saves.save(&mut r.ide, r.doc, Instant::now());
    pump(&mut r.ide, &mut saves, Duration::from_secs(5), |s| {
        matches!(s.state(r.doc), Some(SaveState::Failed(_)))
    });
    assert!(matches!(saves.state(r.doc), Some(SaveState::Failed(_))));
    let text = r.ide.document(r.doc).unwrap().text.rope().to_string();
    assert!(text.starts_with("// unsaved\n"), "{text}");
    assert!(r.ide.document(r.doc).unwrap().is_dirty());
    assert_eq!(
        std::fs::read_to_string(r.root.join("src/a.rs")).unwrap(),
        "fn main() {}\n"
    );

    r.remote.reconnect(&mut r.ide);
    assert_eq!(
        connection(&r.ide, &target, None),
        Connection::Resynchronising
    );
    let fx = events::route(r.ide.take_invalidations(), &mut views);
    assert!(fx.resync, "{fx:?}");
    assert!(views.frame(&layout, &|_| true)[0].refresh);
    assert_eq!(connection(&r.ide, &target, None), Connection::Connected);

    saves.save(&mut r.ide, r.doc, Instant::now());
    pump(&mut r.ide, &mut saves, Duration::from_secs(5), |s| {
        s.state(r.doc).is_none()
    });
    assert_eq!(saves.state(r.doc), None, "saved after reconnecting");
    assert!(!r.ide.document(r.doc).unwrap().is_dirty());
}

#[test]
fn a_failed_reply_is_an_error_and_an_edit_makes_a_result_stale() {
    let mut r = rig();
    // The save's reply: a listing or a file check still on its way must
    // not take the fault.
    r.remote.drop_replies_of(ReplyKind::Save, 1);
    let mut saves = Saves::default();
    saves.save(&mut r.ide, r.doc, Instant::now());
    pump(&mut r.ide, &mut saves, Duration::from_secs(5), |s| {
        matches!(s.state(r.doc), Some(SaveState::Failed(_)))
    });
    assert!(
        matches!(saves.state(r.doc), Some(SaveState::Failed(_))),
        "{:?}",
        saves.state(r.doc)
    );

    // A view's request about revision n, answered after an edit.
    let mut hover: Request<String> = Request::default();
    let ticket = hover.start(
        Instant::now(),
        Duration::from_secs(30),
        Some(revision(&r.ide, r.doc)),
    );
    r.ide.edit(r.doc, EditCommand::Type("z".into()));
    assert!(!hover.finish(ticket, Some(revision(&r.ide, r.doc)), Ok("old".into())));
    assert_eq!(hover.counters.stale, 1);
}

#[test]
fn views_name_files_by_resource_not_by_local_path() {
    let r = rig();
    let mut resources = Resources::default();
    resources.set_roots(Resources::local_roots(&r.ide));
    let path = r.root.join("src/a.rs");
    let id = resources.from_local(&r.ide, &path).unwrap();
    assert_eq!(&id.target, r.remote.target(), "the folder is on the target");
    assert!(matches!(&id.place, Place::Workspace { path, .. } if path.as_str() == "src/a.rs"));
    assert_eq!(resources.label(&id), "[box] src/a.rs");
    assert_eq!(resources.to_local(&r.ide, &id), Some(path));
    let outside = Path::new("/tmp/elsewhere.txt");
    let loose = resources.from_local(&r.ide, outside).unwrap();
    assert!(matches!(loose.place, Place::Loose { .. }));
    assert_eq!(resources.from_local(&r.ide, outside), Some(loose.clone()));
    assert_eq!(resources.file_name(&loose), Some("elsewhere.txt"));
}
