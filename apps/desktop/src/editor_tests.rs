//! The editor of the application (the host-independent editor view over
//! the core, NF-003), driven through the real `AxiomApp`: typing rules,
//! selections of record, multi-caret, splits, gutter, input method and the
//! accessibility tree.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::NodeT;
use ide_core::text::{EditCommand, Selection};
use ide_editor_view::Pos;

use super::*;

/// The application with `doc.txt` holding `text`, open and focused.
fn editor_with(text: &str, settings: &str) -> (tempfile::TempDir, Harness<'static, AxiomApp>) {
    editor_in("doc.txt", text, settings, None)
}

/// [`editor_with`], with an `.editorconfig` in the folder.
fn editor_in(
    name: &str,
    text: &str,
    settings: &str,
    editorconfig: Option<&str>,
) -> (tempfile::TempDir, Harness<'static, AxiomApp>) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::write(base.join("config/settings.toml"), settings).unwrap();
    if let Some(config) = editorconfig {
        fs::write(root.join(".editorconfig"), config).unwrap();
    }
    let file = root.join(name);
    fs::write(&file, text).unwrap();
    let args = Args {
        path: Some(file.clone()),
        config: Some(base.join("config")),
        ..Args::default()
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(move |cc| AxiomApp::new(cc, args, Instant::now()));
    wait_until(&mut h, "the file to open", |app| {
        active_path(app).as_deref() == Some(&file)
    });
    h.get_by_label(&format!("Editor: {name}")).click();
    frames(&mut h, 2);
    (dir, h)
}

fn doc_id(h: &Harness<'static, AxiomApp>) -> ide_core::documents::DocumentId {
    h.state().active.unwrap()
}

fn caret(h: &mut Harness<'static, AxiomApp>, at: usize) {
    let id = doc_id(h);
    h.state_mut().ide.set_selection(id, Selection::caret(at));
    frames(h, 1);
}

fn core_selection(h: &Harness<'static, AxiomApp>) -> (usize, usize) {
    let d = h.state().ide.document(doc_id(h)).unwrap();
    (d.selection.anchor, d.selection.head)
}

fn view_heads(h: &Harness<'static, AxiomApp>, pane: usize) -> Vec<Pos> {
    let id = doc_id(h);
    h.state().views[&id]
        .view(pane)
        .unwrap()
        .selections()
        .iter()
        .map(|s| s.head)
        .collect()
}

fn preedit(text: &str) -> egui::Event {
    egui::Event::Ime(egui::ImeEvent::Preedit {
        text: text.into(),
        active_range_chars: None,
    })
}

fn editor_lines(h: &Harness<'static, AxiomApp>) -> Vec<String> {
    h.get_by_role(Role::MultilineTextInput)
        .accesskit_node()
        .children()
        .map(|r| r.value().unwrap())
        .collect()
}

/// The vectors that pin both editors to the core's typing rules, typed
/// through the application: the selection is set in the core (as find or
/// a command would), the editor takes it, a key goes in, and the text and
/// selections of record come out.
#[test]
fn typing_vectors_pass_through_the_application_editor() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop-web/tests/typing-vectors.json");
    let vectors: Vec<serde_json::Value> =
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    assert!(vectors.len() > 900);
    let settings = [
        ("default", "", None),
        (
            "plain",
            "[editor]\nauto_indent = false\nauto_close_brackets = false\n",
            None,
        ),
        (
            "closeOnly",
            "[editor]\nauto_indent = false\nauto_close_brackets = true\n",
            None,
        ),
        ("tabs", "", Some("root = true\n[*]\nindent_style = tab\n")),
    ];
    let mut checked = 0;
    for (name, toml, editorconfig) in settings {
        let (_dir, mut h) = editor_in("doc.txt", "", toml, editorconfig);
        let id = doc_id(&h);
        for v in vectors.iter().filter(|v| v["options"] == name) {
            let text = v["text"].as_str().unwrap();
            {
                let ide = &mut h.state_mut().ide;
                ide.select_all(id);
                ide.edit(id, EditCommand::Insert(text.into()));
                let at = |i: usize| v["selection"][i].as_u64().unwrap() as usize;
                ide.set_selection(id, Selection::new(at(0), at(1)));
            }
            h.step();
            match v["command"].as_str().unwrap() {
                "newline" => h.key_press(Key::Enter),
                "backspace" => h.key_press(Key::Backspace),
                t => h.event(egui::Event::Text(t.into())),
            }
            h.step();
            assert_eq!(active_text(h.state()), v["result"].as_str().unwrap(), "{v}");
            let after = |i: usize| v["after"][i].as_u64().unwrap() as usize;
            assert_eq!(core_selection(&h), (after(0), after(1)), "{v}");
            checked += 1;
        }
    }
    assert_eq!(checked, vectors.len());
}

#[test]
fn moves_reach_the_core_and_core_moves_reach_the_view() {
    let (_dir, mut h) = editor_with("abcdef\nabcdef\n", "");
    caret(&mut h, 0);
    assert_eq!(view_heads(&h, 0), [Pos::new(0, 0)]);
    // The view moves; the core's selection of record follows at once, so
    // commands that read it (hover, completion, go to definition) agree.
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    frames(&mut h, 1);
    assert_eq!(core_selection(&h), (0, 2));
    // Lines of the same characters: the column is kept whatever the font.
    h.key_press(Key::ArrowDown);
    frames(&mut h, 1);
    assert_eq!(core_selection(&h).1, 9);
    // Undo through the app's command goes to the core; the view follows.
    h.event(egui::Event::Text("X".into()));
    frames(&mut h, 1);
    assert_eq!(active_text(h.state()), "abcdef\nabXcdef\n");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "abcdef\nabcdef\n");
    assert_eq!(view_heads(&h, 0), [Pos::new(1, 2)]);
}

#[test]
fn several_carets_type_as_one_undo_step() {
    let (_dir, mut h) = editor_with("aa\nbb\ncc\n", "");
    caret(&mut h, 0);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::ArrowDown);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::ArrowDown);
    frames(&mut h, 1);
    assert_eq!(view_heads(&h, 0).len(), 3);
    // The core holds the same carets.
    let d = h.state().ide.document(doc_id(&h)).unwrap();
    assert_eq!(d.secondary_selections.len(), 2);
    h.event(egui::Event::Text("-".into()));
    frames(&mut h, 1);
    assert_eq!(active_text(h.state()), "-aa\n-bb\n-cc\n");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "aa\nbb\ncc\n");
    h.key_press(Key::Escape);
    frames(&mut h, 1);
    assert_eq!(view_heads(&h, 0).len(), 1);
}

#[test]
fn split_panes_show_one_document_and_keep_their_own_carets() {
    let (_dir, mut h) = editor_with("one\ntwo\nthree\n", "");
    h.get_by_label("Split").click();
    frames(&mut h, 2);
    assert_eq!(h.get_all_by_role(Role::MultilineTextInput).count(), 2);
    let paints = h.state().editor.paints;
    frames(&mut h, 1);
    assert_eq!(
        h.state().editor.paints - paints,
        2,
        "one scene per shown pane"
    );
    caret(&mut h, 0);
    // The second pane's caret on the end of line 3 (set on its view).
    let id = doc_id(&h);
    h.state_mut()
        .views
        .get_mut(&id)
        .unwrap()
        .view_mut(1)
        .unwrap()
        .set_selections(vec![ide_editor_view::Sel::caret(Pos::new(2, 5))]);
    h.event(egui::Event::Text("zz".into()));
    h.key_press(Key::Enter);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "zz\none\ntwo\nthree\n");
    assert_eq!(view_heads(&h, 0), [Pos::new(1, 0)]);
    // The other pane's caret is still at the end of "three", a line down.
    assert_eq!(view_heads(&h, 1), [Pos::new(3, 5)]);
    for e in h.get_all_by_role(Role::MultilineTextInput) {
        assert_eq!(
            e.accesskit_node()
                .children()
                .next()
                .unwrap()
                .value()
                .unwrap(),
            "zz\n"
        );
    }
    // Back to one pane: one scene a frame.
    h.get_by_label("Split").click();
    frames(&mut h, 2);
    let paints = h.state().editor.paints;
    frames(&mut h, 1);
    assert_eq!(h.state().editor.paints - paints, 1);
}

#[test]
fn a_click_in_the_gutter_sets_and_clears_a_breakpoint() {
    let (_dir, mut h) = editor_with("one\ntwo\nthree\n", "");
    let id = doc_id(&h);
    let path = h.state().ide.document(id).unwrap().path.clone();
    let line_y = |h: &Harness<'static, AxiomApp>, line: usize| {
        let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
        let run = editor.children().nth(line).unwrap();
        let b = run.bounding_box().unwrap();
        (
            editor.bounding_box().unwrap().x0 as f32 + 4.0,
            ((b.y0 + b.y1) / 2.0) as f32,
        )
    };
    let (x, y) = line_y(&h, 1);
    h.event(egui::Event::PointerMoved(egui::pos2(x, y)));
    h.event(egui::Event::PointerButton {
        pos: egui::pos2(x, y),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: egui::pos2(x, y),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    frames(&mut h, 2);
    assert!(
        h.state()
            .ide
            .breakpoints()
            .get(&path)
            .is_some_and(|b| b.contains(&2))
    );
    // The text did not change and the caret did not move to the gutter.
    assert_eq!(active_text(h.state()), "one\ntwo\nthree\n");
    h.event(egui::Event::PointerButton {
        pos: egui::pos2(x, y),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: egui::pos2(x, y),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    frames(&mut h, 2);
    assert!(
        !h.state()
            .ide
            .breakpoints()
            .get(&path)
            .is_some_and(|b| b.contains(&2))
    );
}

#[test]
fn ime_preedit_is_inline_and_only_a_commit_reaches_the_document() {
    let (_dir, mut h) = editor_with("ab\n", "");
    caret(&mut h, 1);
    frames(&mut h, 1);
    let before = h
        .output()
        .platform_output
        .ime
        .expect("the editor asks for an IME");
    h.event(preedit("にほ"));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "ab\n");
    assert_eq!(editor_lines(&h)[0], "aにほb\n");
    let during = h.output().platform_output.ime.unwrap();
    assert!(
        during.cursor_rect.min.x > before.cursor_rect.min.x + 10.0,
        "{before:?} {during:?}"
    );
    h.event(preedit("にほん"));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "ab\n");
    h.event(egui::Event::Ime(egui::ImeEvent::Commit("日本".into())));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "a日本b\n");
    // A commit is one undo step of the core.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "ab\n");
}

#[test]
fn a_cancelled_composition_leaves_no_trace() {
    let (_dir, mut h) = editor_with("ab\n", "");
    h.event(preedit("xyz"));
    frames(&mut h, 2);
    assert!(editor_lines(&h).iter().any(|l| l.contains("xyz")));
    h.event(preedit(""));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "ab\n");
    assert!(!h.state().ide.document(doc_id(&h)).unwrap().is_dirty());
    assert_eq!(editor_lines(&h)[0], "ab\n");
}

#[test]
fn the_accessibility_tree_has_lines_caret_and_selection() {
    let (_dir, mut h) = editor_with("first line\nsecond שלום\nthird\n", "");
    caret(&mut h, 0);
    frames(&mut h, 1);
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    assert!(editor.is_focused());
    assert_eq!(editor.label().unwrap(), "Editor: doc.txt");
    assert_eq!(
        editor_lines(&h),
        ["first line\n", "second שלום\n", "third\n", "\n"]
    );
    assert!(editor.supports_text_ranges());
    assert_eq!(
        editor.document_range().text(),
        "first line\nsecond שלום\nthird\n\n"
    );
    let caret_sel = editor.text_selection().expect("a caret");
    assert!(caret_sel.is_degenerate());
    assert_eq!(caret_sel.start().to_global_usv_index(), 0);

    h.key_press(Key::ArrowDown);
    for _ in 0..4 {
        h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    }
    frames(&mut h, 2);
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    let sel = editor.text_selection().unwrap();
    assert_eq!(sel.text(), "seco");
    let focus = editor.text_selection_focus().unwrap();
    assert_eq!(focus.to_line_index(), 1);
    assert_eq!(
        focus.forward_to_word_end().to_global_usv_index(),
        "first line\nsecond".chars().count()
    );
    let boxes = sel.bounding_boxes();
    assert_eq!(boxes.len(), 1);
    assert!(
        boxes[0].width() > 10.0 && boxes[0].height() > 8.0,
        "{boxes:?}"
    );

    h.event(egui::Event::Text("X".into()));
    frames(&mut h, 2);
    assert_eq!(editor_lines(&h)[1], "Xnd שלום\n");
    assert_eq!(active_text(h.state()), "first line\nXnd שלום\nthird\n");
}

#[test]
fn assistive_technology_reaches_text_outside_the_viewport() {
    use egui::accesskit::{Action, ActionData, ActionRequest, TextSelection, TreeId};
    let text: String = (0..3000).map(|i| format!("line {i}\n")).collect();
    let (_dir, mut h) = editor_with(&text, "");
    caret(&mut h, 0);
    frames(&mut h, 1);
    let first = editor_lines(&h);
    assert!(
        first.len() > 200 && first.len() < 300,
        "{} lines",
        first.len()
    );
    assert_eq!(first[0], "line 0\n");
    let mut target = 190;
    loop {
        let index = editor_lines(&h)
            .iter()
            .position(|l| *l == format!("line {target}\n"))
            .expect("the target line is in the tree");
        let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
        let at = editor
            .line_range_from_index(index)
            .unwrap()
            .start()
            .to_raw();
        let request = ActionRequest {
            action: Action::SetTextSelection,
            target_tree: TreeId::ROOT,
            target_node: editor.locate().0,
            data: Some(ActionData::SetTextSelection(TextSelection {
                anchor: at,
                focus: at,
            })),
        };
        h.event(egui::Event::AccessKitActionRequest(request));
        frames(&mut h, 3);
        // The core's selection of record follows the client.
        let line = h
            .state()
            .ide
            .document(doc_id(&h))
            .unwrap()
            .text
            .char_to_line(core_selection(&h).1);
        assert_eq!(line, target);
        assert!(editor_lines(&h).len() < 500);
        if target == 2999 {
            break;
        }
        target = (target + 190).min(2999);
    }
}

/// The acceptance sizes of NF-003: a 900 K file and a line of 100,000
/// characters are opened, edited and saved through the editor view.
#[test]
fn large_files_and_long_lines_are_edited() {
    let big: String = (0..30_000)
        .map(|i| format!("let value_{i} = compute({i}); // line\n"))
        .collect();
    assert!(big.len() > 900_000);
    let (_dir, mut h) = editor_with(&big, "");
    h.key_press_modifiers(Modifiers::COMMAND, Key::End);
    frames(&mut h, 1);
    h.event(egui::Event::Text("end".into()));
    frames(&mut h, 1);
    assert!(active_text(h.state()).ends_with("// line\nend"));
    assert!(editor_lines(&h).iter().any(|l| l.starts_with("end")));

    let long: String = "abcdefghij".repeat(10_000);
    let (_dir2, mut h) = editor_with(&format!("{long}\n"), "");
    caret(&mut h, 0);
    h.key_press(Key::End);
    frames(&mut h, 1);
    assert_eq!(core_selection(&h).1, 100_000);
    h.event(egui::Event::Text("!".into()));
    frames(&mut h, 1);
    let text = active_text(h.state());
    assert_eq!(text.len(), 100_002);
    assert!(text.ends_with("ij!\n"));
}

/// Highlights arrive after the document opens; the editor colours the
/// lines it shows once they do (a regression found in a real window).
#[test]
fn syntax_colours_arrive_after_opening() {
    let (_dir, mut h) = editor_in("main.rs", "fn main() {\n    let x = 1;\n}\n", "", None);
    let keyword = h
        .state()
        .ide
        .theme()
        .editor
        .syntax_color(ide_core::languages::HighlightClass::Keyword)
        .0;
    wait_until(&mut h, "keyword colour", |app| {
        app.editor.scene().glyphs.iter().any(|g| g.color == keyword)
    });
}
