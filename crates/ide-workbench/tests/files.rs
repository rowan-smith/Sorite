//! File operations from the Explorer against a real core: preview, run,
//! the list of recent operations and undo (NF-012). No window.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::explorer::Key;
use ide_workbench::model::files::{self, Preview};

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nf-files-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("config")).unwrap();
    dir
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn settle(ide: &mut Ide, done: impl Fn(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        ide.wait_for_background(Duration::from_millis(50));
        assert!(Instant::now() < deadline, "the core never finished");
    }
}

#[test]
fn duplicate_move_and_undo_with_a_preview_first() {
    let d = dir("ops");
    let ws = d.join("ws");
    write(&ws.join("src/main.rs"), "fn main() {}\n");
    write(&ws.join("notes.md"), "# x\n");
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(d.join("config"))));
    ide.open_workspace(&ws).unwrap();
    let root = ide.roots()[0].id();

    // Duplicate: the preview names the step; nothing is written yet.
    let plan = files::duplicate(&ide, &Key::new(root, "notes.md")).unwrap();
    assert_eq!(plan.title, "Duplicate notes.md");
    match files::preview(&ide, &plan) {
        Preview::Steps(steps) => {
            assert_eq!(steps.len(), 1);
            assert!(steps[0].starts_with("Copy notes.md to notes"), "{steps:?}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(std::fs::read_dir(&ws).unwrap().count(), 2);
    files::run(&mut ide, &plan).unwrap();
    settle(&mut ide, |ide| {
        files::operations(ide).first().is_some_and(|o| !o.running)
    });
    assert_eq!(std::fs::read_dir(&ws).unwrap().count(), 3);

    // Move: an existing target is refused before anything runs.
    let clash = files::transfer(&ide, &Key::new(root, "notes.md"), "src/main.rs", false).unwrap();
    assert!(matches!(files::preview(&ide, &clash), Preview::Refused(_)));
    let plan = files::transfer(&ide, &Key::new(root, "notes.md"), "src/notes.md", false).unwrap();
    assert_eq!(plan.title, "Move notes.md");
    files::run(&mut ide, &plan).unwrap();
    settle(&mut ide, |ide| {
        files::operations(ide).len() == 2 && !files::operations(ide)[0].running
    });
    assert!(ws.join("src/notes.md").is_file());
    let ops = files::operations(&ide);
    assert_eq!(ops[0].steps, ["Move notes.md to src/notes.md"]);
    assert!(ops[0].undoable && ops[0].failed.is_none());

    // Undo puts it back.
    files::undo(&mut ide, ops[0].id).unwrap();
    settle(&mut ide, |_| ws.join("notes.md").is_file());
    assert!(!ws.join("src/notes.md").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn places_are_typed_with_the_folder_label_when_there_are_several() {
    let d = dir("places");
    write(&d.join("app/a.rs"), "\n");
    write(&d.join("lib/b.rs"), "\n");
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(d.join("config"))));
    ide.open_workspace(&d.join("app")).unwrap();
    assert_eq!(
        files::parse_place(&ide, "src/x.rs"),
        Some(Key::new(ide.roots()[0].id(), "src/x.rs"))
    );
    ide.add_roots(vec![d.join("lib")]).unwrap();
    settle(&mut ide, |ide| ide.roots().len() == 2);
    let lib = ide.roots()[1].id();
    assert_eq!(
        files::parse_place(&ide, "lib/c.rs"),
        Some(Key::new(lib, "c.rs"))
    );
    assert_eq!(files::parse_place(&ide, "nowhere/c.rs"), None);
    assert_eq!(files::place_text(&ide, &Key::new(lib, "c.rs")), "lib/c.rs");
    // Core messages name places, not absolute paths. The core writes a
    // folder's path as it holds it (canonical: `/private/var` on macOS, the
    // long name on Windows), not as the test spelled it.
    let held = ide.roots()[1].root().to_path_buf();
    let message = format!("{} exists", held.join("b.rs").display());
    assert_eq!(files::relative_message(&ide, &message), "lib/b.rs exists");
    let _ = std::fs::remove_dir_all(&d);
}
