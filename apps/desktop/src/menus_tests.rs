//! The Phase 3 035 commands a frontend carries out, natively: the tab,
//! Explorer and recent-project menus come from the core's registry and
//! run on the entry they were opened on; the status bar's items open
//! pickers that write through the core's setters; New Window asks for a
//! process (recorded in tests). Every dialog control is named.

use eframe::egui;
use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::commands::ids;

use super::super::Dialog;
use super::kit::{Workspace, assert_every_control_named, frames, notices, wait_until};

fn run(h: &mut egui_kittest::Harness<'static, super::super::SoriteApp>, id: &str) {
    let ctx = h.ctx.clone();
    h.state_mut().run_command(id, &ctx);
    frames(h, 3);
}

fn open(
    h: &mut egui_kittest::Harness<'static, super::super::SoriteApp>,
    ws: &Workspace,
    rel: &str,
) {
    let path = ws.path(rel);
    h.state_mut().open_file(&path);
    wait_until(h, "the file to open", |app| {
        super::kit::active_file(app).as_deref() == Some(path.as_path())
    });
}

fn tab_count(h: &egui_kittest::Harness<'static, super::super::SoriteApp>) -> usize {
    h.state().shell.groups.groups[h.state().shell.groups.active]
        .tabs
        .len()
}

#[test]
fn the_tab_menu_comes_from_the_registry_and_runs_on_its_tab() {
    let ws = Workspace::new()
        .file("src/main.rs", "fn main() {}\n")
        .file("src/util.rs", "pub fn x() {}\n")
        .file("notes.md", "# Notes\n");
    let mut h = ws.open();
    wait_until(&mut h, "the folder", |app| app.ide.workspace().is_some());
    open(&mut h, &ws, "src/main.rs");
    open(&mut h, &ws, "src/util.rs");
    open(&mut h, &ws, "notes.md");
    assert_eq!(tab_count(&h), 3);
    // An unsaved change in util.rs: bulk closes leave it open.
    let util = h
        .state()
        .ide
        .documents()
        .find(|d| d.path.ends_with("util.rs"))
        .map(|d| d.id)
        .unwrap();
    h.state_mut()
        .ide
        .edit(util, ide_core::text::EditCommand::Type("// x\n".into()));
    frames(&mut h, 2);

    h.get_by_role_and_label(egui::accesskit::Role::Tab, "main.rs")
        .click_secondary();
    frames(&mut h, 2);
    // The core's titles and groups, and the native Compare with Saved.
    for label in [
        "Close Editor",
        "Close Others",
        "Close to the Right",
        "Close Saved",
        "Close All",
        "Pin Tab",
        "Split Right",
        "Copy Path",
        "Copy Relative Path",
        "Compare with Saved",
    ] {
        assert!(h.query_by_label(label).is_some(), "{label} is in the menu");
    }
    h.get_by_label("Reveal in File Manager");
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Close Others").click();
    frames(&mut h, 4);
    let left: Vec<String> = h.state().shell.groups.groups[h.state().shell.groups.active]
        .tabs
        .iter()
        .filter_map(|k| match k {
            ide_workbench::model::shell::TabKey::Document(d) => h
                .state()
                .ide
                .document(*d)
                .map(|d| d.path.display().to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.iter().any(|p| p.ends_with("main.rs")));
    assert!(left.iter().any(|p| p.ends_with("util.rs")), "unsaved stays");
    assert!(
        notices(h.state()).contains("unsaved changes stayed open")
            || h.query_by_label_contains("unsaved changes stayed open")
                .is_some()
    );

    // Pin from the palette works on the active tab.
    run(&mut h, ids::PIN_TAB);
    let g = &h.state().shell.groups.groups[h.state().shell.groups.active];
    assert_eq!(g.pinned.len(), 1);
}

#[test]
fn the_status_bar_items_open_pickers_that_write_through_the_core() {
    let ws = Workspace::new().file("src/main.rs", "fn main() {\n    x();\n}\n");
    let mut h = ws.open_file("src/main.rs");
    let doc = h.state().active().unwrap();
    // Escape closes a picker.
    h.get_by_label("LF").click();
    frames(&mut h, 3);
    assert!(matches!(h.state().dialog, Some(Dialog::Menu(_))));
    h.key_press(egui::Key::Escape);
    frames(&mut h, 3);
    assert!(h.state().dialog.is_none(), "Escape closes the picker");
    // Line endings: the item runs the core's command; the picker sets CRLF.
    h.get_by_label("LF").click();
    frames(&mut h, 3);
    assert!(matches!(h.state().dialog, Some(Dialog::Menu(_))));
    assert_every_control_named(h.root().accesskit_node());
    frames(&mut h, 8);
    h.get_by_label("CRLF (Windows)").click_accesskit();
    frames(&mut h, 3);
    let d = h.state().ide.document(doc).unwrap();
    assert_eq!(d.text.line_ending(), ide_core::text::LineEnding::Crlf);
    assert!(d.is_dirty(), "saved with the new endings");
    frames(&mut h, 2);
    h.get_by_label("CRLF");

    // Indentation for Rust files.
    h.get_by_label("Spaces: 4").click();
    frames(&mut h, 3);
    assert!(
        matches!(h.state().dialog, Some(Dialog::Menu(_))),
        "the indentation picker"
    );
    frames(&mut h, 8);
    h.get_by_label("Tabs: 2").click_accesskit();
    frames(&mut h, 4);
    assert!(h.state().dialog.is_none(), "the picker closed");

    let scope = ide_core::settings_catalogue::SettingScope::Language("rust".into());
    let insert = h.state().ide.setting("editor.insert_spaces", &scope);
    assert_eq!(
        insert.ok().and_then(|s| s.language),
        Some(serde_json::Value::Bool(false)),
        "{}",
        notices(h.state())
    );

    // Language mode: an association for files like this one.
    run(&mut h, ids::CHANGE_LANGUAGE);
    {
        let Some(Dialog::Menu(super::super::menus_ui::MenuDialog::Choose(_, _, picker))) =
            h.state_mut().dialog.as_mut()
        else {
            panic!("no language picker");
        };
        picker.query = "plain".into();
    }
    frames(&mut h, 2);
    h.key_press(egui::Key::Enter);
    frames(&mut h, 3);
    let assoc = h
        .state()
        .ide
        .settings()
        .files
        .associations
        .get("*.rs")
        .cloned();
    assert!(assoc.is_some(), "{}", notices(h.state()));

    // The language services dialog.
    run(&mut h, ids::LANGUAGE_STATUS);
    assert!(h.query_by_label_contains("Language Services:").is_some());
    assert_every_control_named(h.root().accesskit_node());
}

#[test]
fn explorer_and_recent_menus_run_on_their_entry() {
    let ws = Workspace::new()
        .file("src/main.rs", "fn main() {}\n")
        .file("docs/a.md", "# A\n");
    let mut h = ws.open();
    wait_until(&mut h, "the folder", |app| app.ide.workspace().is_some());
    run(&mut h, "view.showExplorer");
    wait_until(&mut h, "the tree", |_| true);
    frames(&mut h, 6);
    h.get_by_role_and_label(egui::accesskit::Role::TreeItem, "src")
        .click_secondary();
    frames(&mut h, 2);
    h.get_by_label("Copy Relative Path");
    h.get_by_label("Find in Folder…").click();
    frames(&mut h, 3);
    assert_eq!(h.state().search.fields.include, "src/**");

    // New Window: another process, on nothing or on a recent project.
    run(&mut h, ids::NEW_WINDOW);
    assert_eq!(h.state().windows_started, vec![None]);

    // A recent project's menu, on the welcome page.
    let other = Workspace::new().file("x.txt", "x\n");
    let mut h = other.open_empty();
    h.state_mut().ide.remember_recent_project(&ws.root).unwrap();
    frames(&mut h, 4);
    let title = ws.root.file_name().unwrap().to_string_lossy().into_owned();
    h.get_by_label(&format!("Open {title}")).click_secondary();
    frames(&mut h, 2);
    h.get_by_label("Open in New Window").click();
    frames(&mut h, 2);
    assert_eq!(h.state().windows_started, vec![Some(ws.root.clone())]);
    h.get_by_label(&format!("Open {title}")).click_secondary();
    frames(&mut h, 2);
    h.get_by_label("Set Label…").click();
    frames(&mut h, 3);
    if let Some(Dialog::Menu(super::super::menus_ui::MenuDialog::RecentLabel { input, .. })) =
        h.state_mut().dialog.as_mut()
    {
        *input = "Main work".into();
    } else {
        panic!("no label dialog");
    }
    frames(&mut h, 2);
    assert_every_control_named(h.root().accesskit_node());
    h.get_by_label("Set").click();
    frames(&mut h, 3);
    let recent = h.state().ide.recent_projects();
    assert_eq!(recent[0].entry.label.as_deref(), Some("Main work"));
}

/// Coverage (Phase 3 027): an imported report marks the editor's lines by
/// shape; Compare Coverage… picks the older result and the Tests tool
/// window lists what changed; Clear Coverage takes the marks away.
#[test]
fn coverage_marks_import_compare_and_clear() {
    let ws = Workspace::new().file("src/lib.rs", "fn a() {}\nfn b() {}\nfn c() {}\n");
    let file = ws.path("src/lib.rs");
    let report = |name: &str, hits: [u32; 3]| {
        let path = ws.path(name);
        let body = format!(
            "SF:{}\nDA:1,{}\nDA:2,{}\nDA:3,{}\nend_of_record\n",
            file.display(),
            hits[0],
            hits[1],
            hits[2]
        );
        std::fs::write(&path, body).unwrap();
        path
    };
    let first = report("first.info", [1, 0, 0]);
    let second = report("second.info", [1, 1, 0]);
    let mut h = ws.open_file("src/lib.rs");
    let ready = |h: &mut egui_kittest::Harness<'static, super::super::SoriteApp>, n: usize| {
        wait_until(h, "coverage to be read", |app| {
            app.ide
                .coverage_runs()
                .iter()
                .filter(|r| r.state == ide_core::coverage::CoverageRunState::Ready)
                .count()
                == n
        });
        frames(h, 3);
    };
    h.state_mut().ide.import_coverage(&first).unwrap();
    ready(&mut h, 1);
    let scene = super::kit::editor_scene(&h);
    // A glyph in the coverage column (3) of each reported line, in two
    // colours (run, not run).
    let marks: Vec<&str> = scene
        .lines()
        .filter(|l| l.starts_with("glyphs row"))
        .filter_map(|l| l.split(" #").find(|p| p.ends_with("cols 3..4")))
        .collect();
    assert_eq!(marks.len(), 3, "{scene}");
    assert!(marks[0] != marks[1] && marks[1] == marks[2], "{marks:?}");

    h.state_mut().ide.import_coverage(&second).unwrap();
    ready(&mut h, 2);
    run(&mut h, ids::TEST_COMPARE_COVERAGE);
    assert!(matches!(h.state().dialog, Some(Dialog::Menu(_))));
    assert_every_control_named(h.root().accesskit_node());
    h.key_press(egui::Key::Enter);
    frames(&mut h, 4);
    let lines = ide_workbench::model::tests_view::comparison_lines(
        h.state().tests.comparison.as_ref().expect("a comparison"),
    );
    assert!(
        lines[0].contains("1/3") && lines[0].contains("2/3"),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("newly run: 2")),
        "{lines:?}"
    );
    h.get_by_label("Coverage Comparison");

    run(&mut h, ids::TEST_CLEAR_COVERAGE);
    frames(&mut h, 3);
    assert!(h.state().tests.comparison.is_none());
    let scene = super::kit::editor_scene(&h);
    assert!(!scene.contains("cols 3..4"), "the column is gone: {scene}");
}

#[test]
fn coverage_lens_says_what_ran_at_the_line_of_the_caret() {
    use ide_workbench::model::coverage_line::EXTENSION;
    let ws = Workspace::new().file("src/lib.rs", "fn a() {}\nfn b() {}\nfn c() {}\n");
    let source = ws.path("src/lib.rs");
    let report = |name: &str, hits: [u32; 3]| {
        let path = ws.path(name);
        let body = format!(
            "SF:{}\nDA:1,{}\nDA:2,{}\nDA:3,{}\nend_of_record\n",
            source.display(),
            hits[0],
            hits[1],
            hits[2]
        );
        std::fs::write(&path, body).unwrap();
        path
    };
    let (first, second) = (
        report("first.info", [1, 1, 0]),
        report("second.info", [0, 5, 0]),
    );
    let mut h = ws.open_file("src/lib.rs");
    let notes = |h: &egui_kittest::Harness<'static, super::super::SoriteApp>| {
        let app = h.state();
        let doc = app.active().unwrap();
        let all = app.ide.line_decorations(doc, 0..10).into_iter();
        all.filter_map(|d| match d.form {
            ide_core::contracts::decorations::LineForm::Note { text, .. } => Some((d.line, text)),
            _ => None,
        })
        .collect::<Vec<_>>()
    };
    for (n, file) in [(1, &first), (2, &second)] {
        h.state_mut().ide.import_coverage(file).unwrap();
        wait_until(&mut h, "coverage to be read", |app| {
            let runs = app.ide.coverage_runs();
            let ready = ide_core::coverage::CoverageRunState::Ready;
            runs.iter().filter(|r| r.state == ready).count() == n
        });
    }
    // Off, it only says how to turn it on.
    run(&mut h, "coverage.atCaret");
    assert!(h.state().coverage_line.is_none());
    assert_eq!(notes(&h), []);

    (h.state_mut().ide.set_extension_enabled(EXTENSION, true)).unwrap();
    let doc = h.state().active().unwrap();
    h.state_mut().ide.go_to_line(doc, 2, None);
    frames(&mut h, 3);
    assert_eq!(notes(&h), [(1, "ran 5 times".to_owned())]);
    run(&mut h, "coverage.atCaret");
    frames(&mut h, 3);
    h.get_by_label("Coverage of line 2");
    h.get_by_label("The tests ran this line 5 times.");
    h.get_by_label("This run did not note which tests ran each line.");
    assert_every_control_named(h.root().accesskit_node());
    h.key_press(egui::Key::Escape);
    frames(&mut h, 2);
    assert!(h.state().coverage_line.is_none());

    // The next missed line, and round to the first again.
    let line = |h: &egui_kittest::Harness<'static, super::super::SoriteApp>| {
        h.state().line_of_caret().unwrap().1
    };
    for (command, to) in [
        ("coverage.next", 2),
        ("coverage.next", 0),
        ("coverage.next", 2),
        ("coverage.previous", 0),
        ("coverage.previous", 2),
    ] {
        run(&mut h, command);
        frames(&mut h, 2);
        assert_eq!(line(&h), to, "{command}");
    }

    // Compared with the first report, line 1 ran before.
    h.state_mut().show_view("tests");
    frames(&mut h, 3);
    h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "In the editor");
    let runs = h.state().ide.coverage_runs();
    let older = runs.iter().map(|r| r.id).min();
    h.state_mut().ide.set_coverage_baseline(older);
    frames(&mut h, 3);
    assert!(
        notes(&h)
            .iter()
            .any(|(l, t)| *l == 0 && t == "no longer runs"),
        "{:?}",
        notes(&h)
    );
}
