//! Headless tests of the real application: the full `AxiomApp` runs in an
//! egui test harness and is driven like a user would, through clicks,
//! keystrokes and accessibility (AccessKit) nodes. No window or GPU is
//! needed.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::{AxiomApp, Dialog};
use crate::Args;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {\n    old();\n}\n").unwrap();
    fs::write(root.join("src/util.rs"), "pub fn old() {}\n").unwrap();
    fs::write(root.join("notes.md"), "# Notes\n").unwrap();
    Fixture {
        config: base.join("config"),
        root,
        _dir: dir,
    }
}

fn launch(f: &Fixture) -> Harness<'static, AxiomApp> {
    let args = Args {
        path: Some(f.root.clone()),
        config: Some(f.config.clone()),
        ..Args::default()
    };
    Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(move |cc| AxiomApp::new(cc, args, Instant::now()))
}

/// Run frames until `done` holds; background work runs on real threads.
fn wait_until(h: &mut Harness<'static, AxiomApp>, what: &str, done: impl Fn(&AxiomApp) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        h.step();
        if done(h.state()) {
            h.step();
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn frames(h: &mut Harness<'static, AxiomApp>, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

fn active_text(app: &AxiomApp) -> String {
    app.active
        .and_then(|d| app.ide.document(d))
        .map(|d| d.text.text())
        .unwrap_or_default()
}

fn active_path(app: &AxiomApp) -> Option<PathBuf> {
    app.active
        .and_then(|d| app.ide.document(d))
        .map(|d| d.path.clone())
}

fn open_from_explorer(h: &mut Harness<'static, AxiomApp>, f: &Fixture, rel: &str) {
    let name = Path::new(rel)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let target = f.root.join(rel);
    // Expand `src` first if needed.
    if rel.contains('/') && h.query_by_label_contains(&name).is_none() {
        h.get_by_label_contains("+ src").click();
        wait_until(h, "src to list", |_| true);
        frames(h, 5);
    }
    wait_until(h, "the explorer row", |_| true);
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.query_by_label_contains(&name).is_none() {
        assert!(Instant::now() < deadline, "no explorer row for {name}");
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    h.get_by_label_contains(&name).click();
    wait_until(h, "the file to open", |app| {
        active_path(app).as_deref() == Some(&target)
    });
}

#[test]
fn editing_workflows_through_the_real_ui() {
    let f = fixture();
    let mut h = launch(&f);
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    open_from_explorer(&mut h, &f, "src/main.rs");

    // Type into the editor: auto-closing brackets, one-step undo.
    h.get_by_label("Editor: main.rs").click();
    h.step();
    // Brackets close only before whitespace, a closer or the end of the file.
    h.key_press_modifiers(Modifiers::COMMAND, Key::End);
    h.step();
    h.get_by_label("Editor: main.rs").type_text("x");
    h.step();
    h.get_by_label("Editor: main.rs").type_text("(");
    h.step();
    assert!(
        active_text(h.state()).ends_with("}\nx()"),
        "{}",
        active_text(h.state())
    );
    h.key_press(Key::Backspace);
    h.step();
    assert!(
        active_text(h.state()).ends_with("}\nx"),
        "pair removed together"
    );
    h.key_press(Key::Backspace);
    h.step();
    assert_eq!(active_text(h.state()), "fn main() {\n    old();\n}\n");

    // Find (Ctrl+F) selects the match; replace all (Ctrl+H) edits it.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    frames(&mut h, 2);
    h.get_by_label("Find").type_text("old");
    h.step();
    h.key_press(Key::Enter);
    frames(&mut h, 2);
    {
        let app = h.state();
        let doc = app.ide.document(app.active.unwrap()).unwrap();
        assert_eq!(doc.text.slice_to_string(doc.selection.range()), "old");
    }
    h.key_press_modifiers(Modifiers::COMMAND, Key::H);
    frames(&mut h, 2);
    h.get_by_label("Replace with").click();
    h.step();
    h.get_by_label("Replace with").type_text("new");
    h.step();
    h.get_by_label("Replace All").click();
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "fn main() {\n    new();\n}\n");
    assert!(
        fs::read_to_string(f.root.join("src/main.rs"))
            .unwrap()
            .contains("old"),
        "not saved automatically"
    );
    h.get_by_label("Find").click();
    h.step();
    h.key_press(Key::Escape);
    frames(&mut h, 2);
    assert!(!h.state().find.open);

    // Go to line (Ctrl+G).
    h.key_press_modifiers(Modifiers::COMMAND, Key::G);
    frames(&mut h, 2);
    h.event(egui::Event::Text("3".into()));
    h.step();
    h.key_press(Key::Enter);
    frames(&mut h, 2);
    {
        let app = h.state();
        let doc = app.ide.document(app.active.unwrap()).unwrap();
        assert_eq!(doc.text.char_to_position(doc.selection.head).line, 2);
    }

    // Quick open (Ctrl+P) with the keyboard only.
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    frames(&mut h, 2);
    wait_until(&mut h, "the file list", |app| {
        !app.ide.quick_open("", 1).is_empty()
    });
    h.event(egui::Event::Text("notes".into()));
    frames(&mut h, 2);
    h.key_press(Key::Enter);
    let notes = f.root.join("notes.md");
    wait_until(&mut h, "notes.md to open", |app| {
        active_path(app).as_deref() == Some(&notes)
    });

    // Command palette: arrow keys and Enter run a command.
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::P);
    frames(&mut h, 2);
    h.event(egui::Event::Text("go to line".into()));
    frames(&mut h, 2);
    h.key_press(Key::Enter);
    frames(&mut h, 2);
    assert!(matches!(h.state().dialog, Some(Dialog::GoToLine { .. })));
    h.key_press(Key::Escape);
    frames(&mut h, 2);
    assert!(h.state().dialog.is_none());

    // Explorer context menu on a folder: create a file in it; it opens.
    h.get_by_label("− src").click_secondary();
    frames(&mut h, 2);
    h.get_by_label("New File…").click();
    frames(&mut h, 2);
    h.event(egui::Event::Text("lib.rs".into()));
    h.step();
    h.key_press(Key::Enter);
    let lib = f.root.join("src/lib.rs");
    wait_until(&mut h, "lib.rs to be created and opened", |app| {
        active_path(app).as_deref() == Some(&lib)
    });
    assert!(lib.is_file());
}

#[test]
fn replace_in_files_is_reviewed_before_buffers_change() {
    let f = fixture();
    let mut h = launch(&f);
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::F);
    frames(&mut h, 2);
    h.get_by_label("Search in files").type_text("old");
    h.step();
    h.get_by_label("Replace with").click();
    h.step();
    h.get_by_label("Replace with").type_text("fresh");
    h.step();
    h.get_by_label("Search in files").click();
    frames(&mut h, 2);
    h.key_press(Key::Enter);
    wait_until(
        &mut h,
        "search results",
        |app| matches!(app.ide.search_state(), ide_core::search::SearchState::Done(r) if r.hits.len() == 2),
    );
    h.get_by_label("Replace All…").click();
    frames(&mut h, 2);
    assert!(matches!(h.state().dialog, Some(Dialog::Review(_))));
    // Reject the change to util.rs, accept main.rs.
    h.get(
        egui_kittest::kittest::by()
            .label("src/util.rs")
            .role(egui::accesskit::Role::CheckBox),
    )
    .click();
    frames(&mut h, 2);
    h.get_by_label("Apply selected").click();
    frames(&mut h, 3);
    let app = h.state();
    let main = f.root.join("src/main.rs");
    let doc = app
        .ide
        .documents()
        .find(|d| d.path == main)
        .expect("opened by the change");
    assert_eq!(doc.text.text(), "fn main() {\n    fresh();\n}\n");
    assert!(doc.is_dirty(), "applied to the buffer, not saved");
    assert!(
        !app.ide.documents().any(|d| d.path.ends_with("util.rs")),
        "the rejected file was not touched"
    );
    assert_eq!(
        fs::read_to_string(&main).unwrap(),
        "fn main() {\n    old();\n}\n"
    );
}

#[test]
fn unsaved_changes_are_offered_after_a_crash() {
    let f = fixture();
    {
        use ide_core::config::ConfigPaths;
        use ide_core::{Ide, IdeOptions};
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
        ide.open_workspace(&f.root).unwrap();
        let doc = ide.open_file(&f.root.join("notes.md")).unwrap();
        ide.edit(doc, ide_core::text::EditCommand::Type("lost? ".into()));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !f.config.join("recovery").exists()
            || fs::read_dir(f.config.join("recovery")).unwrap().count() < 2
        {
            ide.poll(Instant::now());
            ide.wait_for_background(Duration::from_millis(50));
            assert!(Instant::now() < deadline, "no snapshot written");
        }
        std::mem::forget(ide); // crash: no clean-up
    }
    let mut h = launch(&f);
    wait_until(&mut h, "the recovery prompt", |app| {
        matches!(app.dialog, Some(Dialog::Recovery))
    });
    h.get_by_label("Recover").click();
    let notes = f.root.join("notes.md");
    wait_until(&mut h, "the recovered buffer", |app| {
        active_path(app).as_deref() == Some(&notes)
    });
    assert_eq!(active_text(h.state()), "lost? # Notes\n");
    assert_eq!(fs::read_to_string(&notes).unwrap(), "# Notes\n");
}
