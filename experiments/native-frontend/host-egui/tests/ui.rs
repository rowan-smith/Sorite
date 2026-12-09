//! B4 and B6 in the egui host: IME events and the accessibility tree.
//! The harness feeds egui the events winit would deliver and reads the
//! AccessKit tree a screen reader would be given.

use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{self, Key, Modifiers, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use host_egui::app::{App, Args};

fn launch(name: &str, text: &str, split: bool) -> Harness<'static, App> {
    let dir = std::env::temp_dir().join(format!("sorite-exp-ui-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("config")).unwrap();
    let file: PathBuf = dir.join("doc.txt");
    std::fs::write(&file, text).unwrap();
    let args = Args { files: vec![file], config: Some(dir.join("config")), blink: false, split, ..Args::default() };
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 500.0))
        .build_eframe(move |cc| App::new(cc, args, Instant::now()));
    h.run_steps(4);
    h
}

fn text(h: &Harness<'static, App>) -> String {
    let app = h.state();
    app.ide().document(app.document(0).unwrap()).unwrap().text.text()
}

fn preedit(text: &str) -> egui::Event {
    egui::Event::Ime(egui::ImeEvent::Preedit { text: text.into(), active_range_chars: None })
}

#[test]
fn ime_preedit_is_inline_and_only_a_commit_reaches_the_document() {
    let mut h = launch("ime", "ab\n", false);
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    let before = h.output().platform_output.ime.expect("the editor asks for an IME");
    h.event(preedit("にほ"));
    h.run_steps(2);
    // Shown inline at the caret, underlined, and not in the document.
    assert_eq!(text(&h), "ab\n");
    assert_eq!(h.state().view(0).unwrap().preedit(), Some("にほ"));
    let line = h.get_by_role(Role::MultilineTextInput).accesskit_node().children().next().unwrap().value().unwrap();
    assert_eq!(line, "aにほb\n");
    // The candidate window follows the composition.
    let during = h.output().platform_output.ime.unwrap();
    assert!(during.cursor_rect.min.x > before.cursor_rect.min.x + 10.0, "{before:?} {during:?}");
    assert!(during.rect.contains(during.cursor_rect.min));
    h.event(preedit("にほん"));
    h.run_steps(2);
    assert_eq!(text(&h), "ab\n");
    h.event(egui::Event::Ime(egui::ImeEvent::Commit("日本".into())));
    h.run_steps(2);
    assert_eq!(text(&h), "a日本b\n");
    assert_eq!(h.state().view(0).unwrap().preedit(), None);
    // A commit is one undo step of the core.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(text(&h), "ab\n");
}

#[test]
fn a_cancelled_composition_leaves_no_trace() {
    let mut h = launch("ime-cancel", "ab\n", false);
    h.event(preedit("xyz"));
    h.run_steps(2);
    assert_eq!(h.state().view(0).unwrap().preedit(), Some("xyz"));
    h.event(preedit(""));
    h.run_steps(2);
    assert_eq!(h.state().view(0).unwrap().preedit(), None);
    assert_eq!(text(&h), "ab\n");
    let doc = h.state().document(0).unwrap();
    assert!(!h.state().ide().document(doc).unwrap().text.is_dirty());
    let line = h.get_by_role(Role::MultilineTextInput).accesskit_node().children().next().unwrap().value().unwrap();
    assert_eq!(line, "ab\n");
}

#[test]
fn the_accessibility_tree_has_lines_caret_and_selection() {
    let mut h = launch("a11y", "first line\nsecond שלום\nthird\n", false);
    h.run_steps(2);
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    assert!(editor.is_focused());
    assert!(editor.label().unwrap().ends_with("doc.txt"));
    let runs: Vec<_> = editor.children().collect();
    assert!(runs.iter().all(|r| r.role() == Role::TextRun));
    let lines: Vec<String> = runs.iter().map(|r| r.value().unwrap()).collect();
    assert_eq!(lines, ["first line\n", "second שלום\n", "third\n", "\n"]);
    // The consumer side (what a platform adapter uses) can read the text
    // and the caret: this checks lengths, positions and word starts.
    assert!(editor.supports_text_ranges());
    assert_eq!(editor.document_range().text(), "first line\nsecond שלום\nthird\n\n");
    let caret = editor.text_selection().expect("a caret");
    assert!(caret.is_degenerate());
    assert_eq!(caret.start().to_global_usv_index(), 0);

    // Move and select: Down, then Shift+Right four times.
    h.key_press(Key::ArrowDown);
    for _ in 0..4 {
        h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    }
    h.run_steps(2);
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    let sel = editor.text_selection().unwrap();
    assert_eq!(sel.text(), "seco");
    assert_eq!(editor.text_selection_focus().unwrap().to_global_usv_index(), "first line\n".chars().count() + 4);
    // Word and line navigation of a screen reader works on our runs.
    let mut word = editor.text_selection_focus().unwrap();
    word = word.forward_to_word_end();
    assert_eq!(word.to_global_usv_index(), "first line\nsecond".chars().count());
    let focus = editor.text_selection_focus().unwrap();
    assert_eq!(focus.to_line_index(), 1);
    assert_eq!(editor.line_range_from_index(1).unwrap().text(), "second שלום\n");
    // Bounds of a character are inside the window and ordered.
    let boxes = sel.bounding_boxes();
    assert_eq!(boxes.len(), 1);
    assert!(boxes[0].width() > 20.0 && boxes[0].height() > 10.0, "{boxes:?}");

    // Typing updates the tree in the same frame as the document.
    h.event(egui::Event::Text("X".into()));
    h.run_steps(2);
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    assert_eq!(editor.children().nth(1).unwrap().value().unwrap(), "Xnd שלום\n");
    assert_eq!(text(&h), "first line\nXnd שלום\nthird\n");
}

#[test]
fn two_panes_show_one_document_and_keep_their_own_carets() {
    let mut h = launch("split", "one\ntwo\nthree\n", true);
    let editors: Vec<_> = h.get_all_by_role(Role::MultilineTextInput).collect();
    assert_eq!(editors.len(), 2);
    drop(editors);
    // Put the second pane's caret on line 3, then type in the first pane.
    {
        let app = h.state_mut();
        assert_eq!(app.document(0), app.document(1));
        let other = app.view_mut(1).unwrap();
        other.set_selections(vec![editor_view::Sel::caret(editor_view::Pos::new(2, 5))]);
    }
    h.event(egui::Event::Text("zz".into()));
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(text(&h), "zz\none\ntwo\nthree\n");
    let app = h.state();
    assert_eq!(app.view(0).unwrap().selections()[0].head, editor_view::Pos::new(1, 0));
    // The other view's caret is still at the end of "three", one line down.
    assert_eq!(app.view(1).unwrap().selections()[0].head, editor_view::Pos::new(3, 5));
    let editors: Vec<_> = h.get_all_by_role(Role::MultilineTextInput).map(|e| e.accesskit_node()).collect();
    for e in &editors {
        assert_eq!(e.children().next().unwrap().value().unwrap(), "zz\n");
    }
}

/// C9: the accessibility tree is a window that follows the caret, so an
/// assistive client can read lines that are not on screen and move
/// through the whole document, while the tree stays bounded.
#[test]
fn assistive_technology_reaches_text_outside_the_viewport() {
    use egui::accesskit::{Action, ActionData, ActionRequest, TextSelection, TreeId};
    let text: String = (0..3000).map(|i| format!("line {i}\n")).collect();
    let mut h = launch("a11y-window", &text, false);
    h.run_steps(2);
    let lines = |h: &Harness<'static, App>| -> Vec<String> {
        h.get_by_role(Role::MultilineTextInput).accesskit_node().children().map(|r| r.value().unwrap()).collect()
    };
    // About 25 lines fit the window. The tree holds 200 more below the
    // caret, and no more than that.
    let first = lines(&h);
    assert!(first.len() > 200 && first.len() < 260, "{} lines", first.len());
    assert_eq!(first[0], "line 0\n");
    assert_eq!(first[180], "line 180\n");
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    assert_eq!(editor.line_range_from_index(180).unwrap().text(), "line 180\n");

    // The client puts the caret on a line far below the viewport, again
    // and again, until the end of the document.
    let mut target = 190;
    loop {
        let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
        let index = lines(&h).iter().position(|l| *l == format!("line {target}\n")).expect("the target line is in the tree");
        let at = editor.line_range_from_index(index).unwrap().start().to_raw();
        let request = ActionRequest {
            action: Action::SetTextSelection,
            target_tree: TreeId::ROOT,
            target_node: h.get_by_role(Role::MultilineTextInput).accesskit_node().locate().0,
            data: Some(ActionData::SetTextSelection(TextSelection { anchor: at, focus: at })),
        };
        h.event(egui::Event::AccessKitActionRequest(request));
        h.run_steps(3);
        assert_eq!(h.state().view(0).unwrap().selections()[0].head.line, target);
        let now = lines(&h);
        assert!(now.len() < 460, "{} lines", now.len());
        // The caret is where the client put it, in the tree's own terms.
        let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
        let focus = editor.text_selection_focus().unwrap();
        assert_eq!(editor.line_range_from_index(focus.to_line_index()).unwrap().text(), format!("line {target}\n"));
        if target == 2999 {
            break;
        }
        target = (target + 190).min(2999);
    }
}
