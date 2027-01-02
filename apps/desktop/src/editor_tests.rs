//! The editor of the application (the host-independent editor view over
//! the core, NF-003), driven through the real `SoriteApp`: typing rules,
//! selections of record, multi-caret, splits, gutter, input method and the
//! accessibility tree.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::NodeT;
use ide_core::text::{EditCommand, Selection};
use ide_editor_view::Pos;
use std::ops::Range;

use super::*;

/// The application with `doc.txt` holding `text`, open and focused.
fn editor_with(text: &str, settings: &str) -> (tempfile::TempDir, Harness<'static, SoriteApp>) {
    editor_in("doc.txt", text, settings, None)
}

/// [`editor_with`], with an `.editorconfig` in the folder.
fn editor_in(
    name: &str,
    text: &str,
    settings: &str,
    editorconfig: Option<&str>,
) -> (tempfile::TempDir, Harness<'static, SoriteApp>) {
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
        .build_eframe(move |cc| SoriteApp::new(cc, args, Instant::now()));
    wait_until(&mut h, "the file to open", |app| {
        active_path(app).as_deref() == Some(&file)
    });
    h.get_by_label(&format!("Editor: {name}")).click();
    frames(&mut h, 2);
    (dir, h)
}

fn doc_id(h: &Harness<'static, SoriteApp>) -> ide_core::documents::DocumentId {
    h.state().active().unwrap()
}

fn caret(h: &mut Harness<'static, SoriteApp>, at: usize) {
    let id = doc_id(h);
    h.state_mut().ide.set_selection(id, Selection::caret(at));
    frames(h, 1);
}

fn core_selection(h: &Harness<'static, SoriteApp>) -> (usize, usize) {
    let d = h.state().ide.document(doc_id(h)).unwrap();
    (d.selection.anchor, d.selection.head)
}

fn view_heads(h: &Harness<'static, SoriteApp>, pane: usize) -> Vec<Pos> {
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

/// The editor's lines as assistive technology reads them: its text runs
/// joined, cut after each line break. A line whose end is not in the tree
/// comes last without a break.
fn editor_lines(h: &Harness<'static, SoriteApp>) -> Vec<String> {
    let text: String = h
        .get_by_role(Role::MultilineTextInput)
        .accesskit_node()
        .children()
        .map(|r| r.value().unwrap())
        .collect();
    text.split_inclusive('\n').map(str::to_owned).collect()
}

/// The editor's text runs: (value, characters).
fn editor_runs(h: &Harness<'static, SoriteApp>) -> Vec<(String, usize)> {
    h.get_by_role(Role::MultilineTextInput)
        .accesskit_node()
        .children()
        .map(|r| (r.value().unwrap(), r.data().character_lengths().len()))
        .collect()
}

/// Ask, as an assistive client would, for the caret at character `ch` of
/// the editor's `line_index`-th line in the tree.
fn client_caret_at(h: &mut Harness<'static, SoriteApp>, line_index: usize, ch: usize) {
    use egui::accesskit::{Action, ActionData, ActionRequest, TextSelection, TreeId};
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    let mut at = editor.line_range_from_index(line_index).unwrap().start();
    for _ in 0..ch {
        at = at.forward_to_character_end();
    }
    let at = at.to_raw();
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
}

/// The core's caret as (line, character in line).
fn core_caret(h: &Harness<'static, SoriteApp>) -> (usize, usize) {
    let doc = h.state().ide.document(doc_id(h)).unwrap();
    let at = core_selection(h).1;
    let line = doc.text.char_to_line(at);
    (line, at - doc.text.line_to_char(line))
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
fn line_keys_move_copy_and_delete_lines_as_the_webview_editor() {
    let (_dir, mut h) = editor_with("one\ntwo\nthree\n", "");
    caret(&mut h, 5); // in "two"
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "two\none\nthree\n");
    assert_eq!(core_selection(&h), (1, 1));
    h.key_press_modifiers(Modifiers::SHIFT | Modifiers::ALT, Key::ArrowDown);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "two\ntwo\none\nthree\n");
    assert_eq!(core_selection(&h), (5, 5));
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::K);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "two\none\nthree\n");
    // From the menu or the palette: the same command.
    let ctx = h.ctx.clone();
    h.state_mut().run_command("editor.moveLineDown", &ctx);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "two\nthree\none\n");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "two\none\nthree\n");
}

/// Comment toggling (P4-023) uses the tokens the document's language
/// declares: `#` for TOML, none at all for plain text.
#[test]
fn comment_keys_toggle_the_languages_own_comments() {
    let (_dir, mut h) = editor_in("conf.toml", "a = 1\n  b = 2\n", "", None);
    caret(&mut h, 2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Slash);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "# a = 1\n  b = 2\n");
    assert_eq!(core_selection(&h), (4, 4), "the caret follows its text");
    let ctx = h.ctx.clone();
    h.state_mut().run_command("editor.toggleLineComment", &ctx);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "a = 1\n  b = 2\n");
    // TOML has no block comment: said, nothing changes.
    h.state_mut().run_command("editor.toggleBlockComment", &ctx);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "a = 1\n  b = 2\n");
    let said = super::kit::notices(h.state());
    assert!(said.contains("declares no block comments"), "{said}");
    // One undo step brings the comment back.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "# a = 1\n  b = 2\n");
}

#[test]
fn split_panes_show_one_document_and_keep_their_own_carets() {
    let (_dir, mut h) = editor_with("one\ntwo\nthree\n", "");
    // Split Editor opens the document in a second editor group.
    h.state_mut().run_shell_command("view.splitEditor");
    frames(&mut h, 2);
    assert_eq!(h.get_all_by_role(Role::MultilineTextInput).count(), 2);
    assert_eq!(h.state().shell.groups.groups.len(), 2);
    assert_eq!(h.state().shell.groups.active, 1, "the new group has focus");
    // A click in the first pane makes its group the active one.
    let b = h
        .get_all_by_role(Role::MultilineTextInput)
        .next()
        .unwrap()
        .accesskit_node()
        .bounding_box()
        .unwrap();
    let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    h.event(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    frames(&mut h, 2);
    assert_eq!(h.state().shell.groups.active, 0);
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
    // Closing the tab in the first group leaves one pane: one scene a
    // frame.
    assert_eq!(h.state().shell.groups.active, 0);
    h.key_press_modifiers(Modifiers::COMMAND, Key::W);
    frames(&mut h, 2);
    assert_eq!(h.state().shell.groups.groups.len(), 1);
    assert!(
        h.state().ide.document(id).is_some(),
        "still open in the first"
    );
    let paints = h.state().editor.paints;
    frames(&mut h, 1);
    assert_eq!(h.state().editor.paints - paints, 1);
}

#[test]
fn blocks_fold_by_key_and_gutter_and_stay_folded_through_edits() {
    let text = "fn a() {\n    one\n    two\n}\nfn b() {\n    three\n}\n";
    let (_dir, mut h) = editor_in("doc.rs", text, "", None);
    caret(&mut h, 12); // in "one"
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::OpenBracket);
    frames(&mut h, 2);
    let folds = |h: &Harness<'static, SoriteApp>| {
        let id = doc_id(h);
        h.state().views[&id].view(0).unwrap().folds().to_vec()
    };
    assert_eq!(folds(&h), vec![1..3]);
    // The caret moved out of the hidden lines, to the header's end.
    assert_eq!(core_selection(&h).1, 8);
    // Typing above keeps the fold on its block.
    caret(&mut h, 0);
    h.event(egui::Event::Text("//\n".into()));
    h.key_press(Key::Enter);
    frames(&mut h, 2);
    assert!(active_text(h.state()).starts_with("//\n"));
    assert_eq!(folds(&h), vec![3..5], "{:?}", active_text(h.state()));
    // A click on the header's chevron unfolds it; another folds it again.
    let char_w = h.state().editor.shared.as_ref().unwrap().char_w;
    let ppp = h.ctx.pixels_per_point();
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    let header = editor.children().nth(2).unwrap().bounding_box().unwrap();
    let x = editor.bounding_box().unwrap().x0 as f32 + char_w * (2.0 + 0.75) / ppp;
    let y = ((header.y0 + header.y1) / 2.0) as f32;
    for expected in [vec![], vec![Range { start: 3, end: 5 }]] {
        h.event(egui::Event::PointerMoved(egui::pos2(x, y)));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: egui::pos2(x, y),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        frames(&mut h, 2);
        assert_eq!(folds(&h), expected);
    }
    // No breakpoint was set by the fold column.
    let path = h.state().ide.document(doc_id(&h)).unwrap().path.clone();
    assert!(
        h.state()
            .ide
            .breakpoints()
            .get(&path)
            .is_none_or(|b| b.is_empty())
    );
    // Fold All and Unfold All, from the command.
    let ctx = h.ctx.clone();
    h.state_mut().run_command("editor.foldAll", &ctx);
    frames(&mut h, 2);
    assert_eq!(folds(&h), vec![3..5, 7..8]);
    h.state_mut().run_command("editor.unfoldAll", &ctx);
    frames(&mut h, 2);
    assert!(folds(&h).is_empty());
}

#[test]
fn a_click_in_the_gutter_sets_and_clears_a_breakpoint() {
    let (_dir, mut h) = editor_with("one\ntwo\nthree\n", "");
    let id = doc_id(&h);
    let path = h.state().ide.document(id).unwrap().path.clone();
    let line_y = |h: &Harness<'static, SoriteApp>, line: usize| {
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
    // Assistive technology reads the document; the composition belongs to
    // the input method until it is committed.
    assert_eq!(editor_lines(&h)[0], "ab\n");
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
    frames(&mut h, 1);
    let glyphs = h.state().editor.scene().glyphs.len();
    h.event(preedit("xyz"));
    frames(&mut h, 2);
    // Drawn inline, not in the document.
    assert!(h.state().editor.scene().glyphs.len() >= glyphs + 3);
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
    // A word ends where the next begins: its trailing space belongs to it
    // (AccessKit's definition).
    assert_eq!(
        focus.forward_to_word_end().to_global_usv_index(),
        "first line\nsecond ".chars().count()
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
fn a_document_under_the_limit_is_read_whole_and_positions_survive_edits() {
    let text: String = (0..3000).map(|i| format!("line {i} of text\n")).collect();
    let (_dir, mut h) = editor_with(&text, "");
    caret(&mut h, 0);
    frames(&mut h, 1);
    // The whole document, through the consumer's text interface.
    // (The empty line after the last line break is a line too.)
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    assert!(editor.document_range().text() == format!("{text}\n"));
    assert_eq!(editor_lines(&h).len(), 3001);
    // A client puts the caret far off screen; the core follows exactly.
    client_caret_at(&mut h, 2500, 5);
    frames(&mut h, 2);
    assert_eq!(core_caret(&h), (2500, 5));
    // An edit elsewhere on a line leaves other lines' positions valid.
    caret(&mut h, 3);
    frames(&mut h, 1);
    h.event(egui::Event::Text("XY".into()));
    frames(&mut h, 2);
    client_caret_at(&mut h, 2999, 4);
    frames(&mut h, 2);
    assert_eq!(core_caret(&h), (2999, 4));
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    assert!(
        editor
            .document_range()
            .text()
            .starts_with("linXYe 0 of text\n")
    );
}

#[test]
fn a_large_document_is_read_end_to_end_through_a_window_that_follows() {
    let lines = 100_000;
    let text = (0..lines)
        .map(|i| format!("row {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (_dir, mut h) = editor_with(&text, "");
    caret(&mut h, 0);
    frames(&mut h, 1);
    let first = editor_lines(&h);
    assert!(
        first.len() > 200 && first.len() < 500,
        "{} lines",
        first.len()
    );
    // A position taken from the tree stays valid when the window moves
    // (here because the core moved the caret) while its line stays in it.
    let kept = {
        let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
        let mut at = editor.line_range_from_index(150).unwrap().start();
        for _ in 0..2 {
            at = at.forward_to_character_end();
        }
        (at.to_raw(), editor.locate().0)
    };
    let to = h
        .state()
        .ide
        .document(doc_id(&h))
        .unwrap()
        .text
        .line_to_char(300);
    caret(&mut h, to);
    frames(&mut h, 2);
    assert!(
        !editor_lines(&h)[0].starts_with("row 0\n"),
        "the window moved"
    );
    {
        use egui::accesskit::{Action, ActionData, ActionRequest, TextSelection, TreeId};
        h.event(egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::SetTextSelection,
            target_tree: TreeId::ROOT,
            target_node: kept.1,
            data: Some(ActionData::SetTextSelection(TextSelection {
                anchor: kept.0,
                focus: kept.0,
            })),
        }));
    }
    frames(&mut h, 2);
    assert_eq!(core_caret(&h), (150, 2));
    // Read the whole document as a client would: the last line in the
    // tree, then the caret there, and the window moves on.
    let mut next = 0usize;
    let mut moves = 0;
    while next < lines {
        let tree = editor_lines(&h);
        let start: usize = tree[0]
            .trim_start_matches("row ")
            .trim_end()
            .parse()
            .unwrap();
        assert!(
            start <= next,
            "line {next} was skipped (tree starts at {start})"
        );
        for (i, l) in tree.iter().enumerate() {
            assert_eq!(*l, format!("row {}\n", start + i), "tree line {i}");
        }
        next = start + tree.len();
        if next >= lines {
            break;
        }
        // The last line of the tree, character 2: valid while the window
        // moves away from it.
        client_caret_at(&mut h, tree.len() - 1, 2);
        frames(&mut h, 2);
        assert_eq!(core_caret(&h), (next - 1, 2));
        moves += 1;
        assert!(moves < 1_000);
    }
    assert_eq!(next, lines);
    assert!(editor_lines(&h).len() < 500);
}

#[test]
fn a_long_line_is_exposed_completely_in_bounded_runs() {
    let long: String = (0..12_000).map(|i| format!("w{i:05} ")).collect();
    assert!(long.len() > 60_000);
    let (_dir, mut h) = editor_with(&format!("{long}\nnext\n"), "");
    caret(&mut h, 30_000);
    frames(&mut h, 1);
    let runs = editor_runs(&h);
    assert!(
        runs.iter().all(|(_, chars)| *chars <= 251),
        "a run is too long"
    );
    assert!(runs.len() > 200, "{} runs", runs.len());
    assert_eq!(editor_lines(&h)[0], format!("{long}\n"));
    // A position deep in the line maps back exactly.
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    let at = editor
        .text_position_from_global_usv_index(50_001)
        .unwrap()
        .to_raw();
    let target = editor.locate().0;
    let _ = editor;
    use egui::accesskit::{Action, ActionData, ActionRequest, TextSelection, TreeId};
    h.event(egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::SetTextSelection,
        target_tree: TreeId::ROOT,
        target_node: target,
        data: Some(ActionData::SetTextSelection(TextSelection {
            anchor: at,
            focus: at,
        })),
    }));
    frames(&mut h, 2);
    assert_eq!(core_caret(&h), (0, 50_001));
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
    // The colour the editor draws with: the built-in themes take theirs
    // from the design tokens (UI-002).
    let keyword = ide_workbench::model::tokens::editor_theme(h.state().ide.theme())
        .syntax_color(ide_core::languages::HighlightClass::Keyword)
        .0;
    wait_until(&mut h, "keyword colour", |app| {
        app.editor.scene().glyphs.iter().any(|g| g.color == keyword)
    });
}

/// A class the theme gives no colour of its own (plain variables) takes
/// the theme's text colour, not the view's fallback, which suits dark
/// backgrounds only and left variables almost invisible in Light.
#[test]
fn variables_take_the_light_themes_text_colour() {
    use ide_core::languages::HighlightClass;
    let (_dir, mut h) = editor_in(
        "main.py",
        "def total(net):\n    price = net\n    return price\n",
        "theme = \"builtin.light\"\n",
        None,
    );
    let theme = ide_workbench::model::tokens::editor_theme(h.state().ide.theme());
    let keyword = theme.syntax_color(HighlightClass::Keyword).0;
    wait_until(&mut h, "keyword colour", |app| {
        app.editor.scene().glyphs.iter().any(|g| g.color == keyword)
    });
    let fallback = ide_workbench::doc::color_of(HighlightClass::Variable);
    assert_ne!(theme.foreground.0, fallback);
    let scene = h.state().editor.scene();
    assert!(scene.glyphs.iter().any(|g| g.color == theme.foreground.0));
    assert!(scene.glyphs.iter().all(|g| g.color != fallback));
}

/// NF-006: keys go through the key map with the focused widget as the
/// when-context. Select All in the editor selects the document; in the
/// find bar's field it is the field's own key, while find keys and the
/// palette still work there.
#[test]
fn shortcuts_follow_the_focused_widget() {
    let (_dir, mut h) = editor_with("alpha beta\ngamma\n", "");
    let len = "alpha beta\ngamma\n".chars().count();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    frames(&mut h, 2);
    let (a, b) = core_selection(&h);
    assert_eq!((a.min(b), a.max(b)), (0, len), "Select All in the editor");
    caret(&mut h, 0);
    frames(&mut h, 2);
    // Find opens the bar with its field focused.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    frames(&mut h, 3);
    assert!(h.state().find.open);
    h.get_by_label("Find").type_text("beta");
    frames(&mut h, 2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    frames(&mut h, 2);
    let (a, b) = core_selection(&h);
    assert!(
        a.max(b) - a.min(b) < len,
        "the field kept Select All: {a}..{b}"
    );
    // Replace still works from the find bar's field.
    h.key_press_modifiers(Modifiers::COMMAND, Key::H);
    frames(&mut h, 3);
    assert!(h.state().find.replace, "Replace from the find field");
    // The palette opens from a text field.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::P);
    frames(&mut h, 2);
    assert!(h.state().shell.palette.is_some(), "the palette is open");
    // A dialog owns the keyboard: Save does nothing while it is open.
    let saves = h.state().ide.document(doc_id(&h)).unwrap().text.text();
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    frames(&mut h, 2);
    assert!(h.state().shell.palette.is_some(), "the palette is open");
    assert_eq!(
        h.state().ide.document(doc_id(&h)).unwrap().text.text(),
        saves
    );
}

/// NF-006: a composition over a selection replaces it on commit, in one
/// undo step; the selection stays visible while composing.
#[test]
fn a_composition_replaces_the_selection_when_committed() {
    let (_dir, mut h) = editor_with("one two three\n", "");
    let id = doc_id(&h);
    h.state_mut()
        .ide
        .set_selection(id, Selection { anchor: 4, head: 7 });
    frames(&mut h, 2);
    h.event(preedit("ふた"));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "one two three\n");
    assert_eq!(
        core_selection(&h),
        (4, 7),
        "the selection is kept while composing"
    );
    h.event(egui::Event::Ime(egui::ImeEvent::Commit("二".into())));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "one 二 three\n");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "one two three\n");
}

/// NF-006: with several carets the composition is drawn at each, and the
/// commit inserts it at each as one undo step.
#[test]
fn a_composition_with_several_carets_is_drawn_and_committed_at_each() {
    let (_dir, mut h) = editor_with("aa\nbb\ncc\n", "");
    caret(&mut h, 1);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::ArrowDown);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::ArrowDown);
    frames(&mut h, 1);
    assert_eq!(view_heads(&h, 0).len(), 3);
    let glyphs = h.state().editor.scene().glyphs.len();
    h.event(preedit("ㅎ"));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "aa\nbb\ncc\n");
    assert!(
        h.state().editor.scene().glyphs.len() >= glyphs + 3,
        "the composition is drawn at all three carets"
    );
    h.event(egui::Event::Ime(egui::ImeEvent::Commit("한".into())));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "a한a\nb한b\nc한c\n");
    assert_eq!(view_heads(&h, 0).len(), 3);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "aa\nbb\ncc\n");
}

fn copied(h: &Harness<'static, SoriteApp>) -> Option<String> {
    h.output()
        .platform_output
        .commands
        .iter()
        .find_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.replace("\r\n", "\n")),
            _ => None,
        })
}

/// NF-006: copy, cut and paste follow the WebView editor's rules: an
/// empty selection copies its line and pasting that line goes above the
/// caret's line; several selections copy as lines and paste one line each.
#[test]
fn copy_cut_and_paste_follow_the_editor_rules() {
    let (_dir, mut h) = editor_with("aa\nbb\ncc\n", "");
    // Line-wise copy and paste.
    caret(&mut h, 4); // in "bb"
    frames(&mut h, 1);
    h.event(egui::Event::Copy);
    h.step();
    assert_eq!(copied(&h).as_deref(), Some("bb"));
    caret(&mut h, 7); // in "cc"
    frames(&mut h, 1);
    h.event(egui::Event::Paste("bb".into()));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "aa\nbb\nbb\ncc\n");
    // Line-wise cut removes the line and its break.
    caret(&mut h, 1);
    frames(&mut h, 1);
    h.event(egui::Event::Cut);
    h.step();
    assert_eq!(copied(&h).as_deref(), Some("aa"));
    frames(&mut h, 1);
    assert_eq!(active_text(h.state()), "bb\nbb\ncc\n");
    // Other text pastes at the caret, with Windows line breaks converted.
    caret(&mut h, 0);
    frames(&mut h, 1);
    h.event(egui::Event::Paste("x\r\ny".into()));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "x\nybb\nbb\ncc\n");
}

#[test]
fn several_selections_copy_as_lines_and_paste_one_line_each() {
    let (_dir, mut h) = editor_with("aa\nbb\ncc\n", "");
    caret(&mut h, 0);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::ArrowDown);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::ArrowDown);
    frames(&mut h, 1);
    // Select each line's first letter: three selections.
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    frames(&mut h, 1);
    h.event(egui::Event::Copy);
    h.step();
    assert_eq!(copied(&h).as_deref(), Some("a\nb\nc"));
    // Three lines for three selections: one each.
    h.event(egui::Event::Paste("1\n2\n3".into()));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "1a\n2b\n3c\n");
    // Any other count: all of it at each.
    h.event(egui::Event::Paste("-".into()));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "1-a\n2-b\n3-c\n");
}

/// Screen point of character `ch` of line `line` (its left edge plus a
/// pixel), from the accessibility tree.
fn char_point(h: &Harness<'static, SoriteApp>, line: usize, ch: usize) -> egui::Pos2 {
    let editor = h.get_by_role(Role::MultilineTextInput).accesskit_node();
    let run = editor.children().nth(line).unwrap();
    let b = run.bounding_box().unwrap();
    let x = run.data().character_positions().unwrap()[ch];
    egui::pos2(b.x0 as f32 + x + 1.0, ((b.y0 + b.y1) / 2.0) as f32)
}

fn pointer(
    h: &mut Harness<'static, SoriteApp>,
    at: egui::Pos2,
    pressed: Option<bool>,
    modifiers: Modifiers,
) {
    h.event(egui::Event::PointerMoved(at));
    if let Some(pressed) = pressed {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        });
    }
    h.step();
}

/// NF-006: selected text dragged with the mouse moves through the core as
/// one undo step and stays selected; with Ctrl (Option on macOS) it is
/// copied.
#[test]
fn dragging_selected_text_moves_it_in_one_step() {
    let (_dir, mut h) = editor_with("one two three\n", "");
    let id = doc_id(&h);
    h.state_mut()
        .ide
        .set_selection(id, Selection { anchor: 4, head: 7 });
    frames(&mut h, 2);
    let from = char_point(&h, 0, 5);
    let to = char_point(&h, 0, 13);
    pointer(&mut h, from, Some(true), Modifiers::NONE);
    for i in 1..=8 {
        let p = from + (to - from) * (i as f32 / 8.0);
        pointer(&mut h, p, None, Modifiers::NONE);
    }
    pointer(&mut h, to, Some(false), Modifiers::NONE);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "one  threetwo\n");
    let (a, b) = core_selection(&h);
    assert_eq!(
        (a.min(b), a.max(b)),
        (10, 13),
        "the dropped text is selected"
    );
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "one two three\n");
    // Copy: the text stays where it was.
    h.state_mut()
        .ide
        .set_selection(id, Selection { anchor: 4, head: 7 });
    frames(&mut h, 2);
    let start = char_point(&h, 0, 0);
    let copy = if cfg!(target_os = "macos") {
        Modifiers::ALT
    } else {
        Modifiers::CTRL
    };
    // Pressed elsewhere than the first drag (else a quick second press
    // is a double click).
    let from = char_point(&h, 0, 6);
    pointer(&mut h, from, Some(true), Modifiers::NONE);
    for i in 1..=8 {
        let p = from + (start - from) * (i as f32 / 8.0);
        pointer(&mut h, p, None, Modifiers::NONE);
    }
    h.event(egui::Event::PointerMoved(start));
    h.event_modifiers(
        egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: copy,
        },
        copy,
    );
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "twoone two three\n");
}

/// NF-006: files dropped on the window open in tabs.
#[test]
fn files_dropped_on_the_window_open() {
    let (dir, mut h) = editor_with("one\n", "");
    let other = dir.path().join("project").join("dropped.txt");
    fs::write(&other, "dropped\n").unwrap();
    #[derive(Debug)]
    struct Dropped(PathBuf);
    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            fs::read(&self.0).map_err(|e| e.to_string())
        }
    }
    h.input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(other.clone())));
    let want = ide_core::workspace::canonicalize(&other).unwrap();
    wait_until(&mut h, "the dropped file to open", |app| {
        active_path(app).is_some_and(|p| p == want || p == other)
    });
    assert_eq!(active_text(h.state()), "dropped\n");
}

/// A jump to a location (a problem row, a task's error, a definition)
/// gives the editor keyboard focus, as the WebView workbench's reveal
/// does, so undo after the jump edits the document (regression: the
/// real-tool acceptance tests undid nothing after clicking a problem).
#[test]
fn a_jump_to_a_location_focuses_the_editor() {
    let (_dir, mut h) = editor_with("one\n", "");
    caret(&mut h, 0);
    h.get_by_label("Editor: doc.txt").type_text("x");
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "xone\n");
    // Focus leaves the editor for the explorer row (marked unsaved).
    h.get_by_role_and_label(Role::TreeItem, "doc.txt, modified")
        .click();
    frames(&mut h, 2);
    let id = doc_id(&h);
    h.state_mut()
        .handle_ide_events(vec![ide_core::IdeEvent::Navigate(id)]);
    frames(&mut h, 3);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "one\n", "undo reached the editor");
}

/// The Problems panel path of the real-tool acceptance tests, with a
/// problem the core finds itself (a JSON syntax error): type, open
/// Problems, click the row, close Problems, undo. Regression: the editor's
/// widget id depended on its place in the window, so closing the panel
/// changed it and the editor lost the keyboard.
#[test]
fn undo_works_after_jumping_from_the_problems_panel() {
    let (_dir, mut h) = editor_in("data.json", "{\"a\": 1}\n", "", None);
    caret(&mut h, 8);
    h.get_by_label("Editor: data.json").type_text(",");
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "{\"a\": 1},\n");
    wait_until(&mut h, "a problem in data.json", |app| {
        app.ide.problems().iter().any(|f| !f.problems.is_empty())
    });
    h.key_press_modifiers(Modifiers::COMMAND, Key::Home);
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::M);
    frames(&mut h, 3);
    let problem = h.state().ide.problems()[0].problems[0].clone();
    let (message, detail) = ide_workbench::model::problems::row_text(&problem);
    let row = format!(
        "{} {message} {detail}",
        ide_workbench::model::problems::severity_label(problem.severity)
    );
    h.get_by_label(&row).click();
    frames(&mut h, 2);
    h.key_press_modifiers(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::M);
    frames(&mut h, 1);
    for _ in 0..3 {
        if active_text(h.state()) == "{\"a\": 1}\n" {
            break;
        }
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.step();
    }
    assert_eq!(active_text(h.state()), "{\"a\": 1}\n", "undone");
}

#[test]
fn indent_guides_follow_the_setting() {
    let text = "fn a() {\n    if x {\n        y();\n\n        z();\n    }\n}\n";
    let guides = |settings: &str| {
        let (_dir, h) = editor_in("doc.rs", text, settings, None);
        let theme = ide_workbench::model::tokens::editor_theme(h.state().ide.theme());
        let color = crate::editor_host::guide_color(&theme);
        h.state()
            .editor
            .scene()
            .below
            .iter()
            .filter(|r| r.w == 1.0 && r.color == color)
            .count()
    };
    // Lines 1 and 5 have one level, 2 and 4 two, and the blank line 3
    // takes the smaller of its neighbours (two): 1 + 2 + 2 + 2 + 1.
    assert_eq!(guides(""), 8);
    assert_eq!(guides("[editor]\nindent_guides = false\n"), 0);
}

/// EM-005B: Rainbow Brackets and Rainbow Indents reach the native editor
/// only as the core's computed decorations: brackets in their nesting
/// role's colour, guides placed by the provider in their level's colour
/// (instead of the ordinary guides), bands when the style is `band`.
#[test]
fn rainbow_extensions_draw_the_cores_computed_decorations() {
    use ide_core::extensions::settings::{SettingData, SettingLayer};
    let text = "fn a() {\n    if x {\n        y();\n\n        z();\n    }\n}\n";
    let both = "enabled_extensions = [\"sorite.rainbow-brackets\", \"sorite.rainbow-indents\"]\n";
    let (_dir, mut h) = editor_in("doc.rs", text, both, None);
    let id = doc_id(&h);
    let role = |h: &Harness<'static, SoriteApp>, name: &str| {
        h.state().ide.colour_role(name).expect("a known role").0
    };
    let bracket = |h: &Harness<'static, SoriteApp>, line: usize, byte: usize| {
        let app = h.state();
        let deco = app.views[&id].line_deco(&app.ide, id, line);
        deco.spans
            .iter()
            .rev()
            .find(|(r, _)| r.start == byte)
            .map(|(_, c)| *c)
    };
    wait_until(&mut h, "the bracket colours", |app| {
        let deco = app.views[&id].line_deco(&app.ide, id, 0);
        let outer = app.ide.colour_role("editor.bracketNesting.1").unwrap().0;
        deco.spans.iter().any(|(r, c)| r.start == 4 && *c == outer)
    });
    let (outer, inner) = (
        role(&h, "editor.bracketNesting.1"),
        role(&h, "editor.bracketNesting.3"),
    );
    assert_eq!(bracket(&h, 0, 4), Some(outer), "( of fn a()");
    assert_eq!(bracket(&h, 0, 7), Some(outer), "{{ of fn a()");
    assert_eq!(bracket(&h, 2, 9), Some(inner), "( of y() two blocks in");
    // Guides: the provider's, one per level in the level's colour, the
    // blank line taking the guides of the line above it (2 + 1: its own
    // column is not a guide); the ordinary single-colour guides give way.
    let theme = ide_workbench::model::tokens::editor_theme(h.state().ide.theme());
    let ordinary = crate::editor_host::guide_color(&theme);
    let rects = |h: &Harness<'static, SoriteApp>, color: [u8; 4]| {
        h.state()
            .editor
            .scene()
            .below
            .iter()
            .filter(|r| r.color == color)
            .map(|r| r.w)
            .collect::<Vec<f32>>()
    };
    let level = |h: &Harness<'static, SoriteApp>, n: usize, share: f32| {
        let c = role(h, &format!("editor.indentNesting.{n}"));
        [c[0], c[1], c[2], (f32::from(c[3]) * share).round() as u8]
    };
    wait_until(&mut h, "the rainbow guides", |app| {
        app.editor
            .scene()
            .below
            .iter()
            .any(|r| r.w == 1.0 && r.color != ordinary)
    });
    let first = level(&h, 1, 0.7);
    let second = level(&h, 2, 0.7);
    // Lines 1..=5 have the outer guide; lines 2..=4 the second.
    assert_eq!(rects(&h, first), vec![1.0; 5], "level 1 guides");
    assert_eq!(rects(&h, second), vec![1.0; 3], "level 2 guides");
    assert!(
        rects(&h, ordinary).iter().all(|w| *w != 1.0),
        "no ordinary guides beside the provider's"
    );
    // The active scope: the innermost guide run through the caret's line
    // is drawn wider and at full strength.
    h.state_mut()
        .ide
        .set_extension_setting(
            "sorite.rainbow-indents",
            "active_scope",
            SettingLayer::User,
            SettingData::Bool(true),
        )
        .unwrap();
    caret(&mut h, 28);
    let active = level(&h, 2, 1.0);
    wait_until(&mut h, "the active guides", |app| {
        app.editor.scene().below.iter().any(|r| r.color == active)
    });
    let widths = rects(&h, active);
    assert_eq!(widths.len(), 3, "lines 2..=4 of the if block");
    assert!(widths.iter().all(|w| *w >= 2.0), "wider: {widths:?}");
    assert_eq!(rects(&h, first).len(), 5, "the outer run stays inactive");
    // Bands fill their indentation columns at the band opacity (40 %).
    h.state_mut()
        .ide
        .set_extension_setting(
            "sorite.rainbow-indents",
            "style",
            SettingLayer::User,
            SettingData::Text("band".into()),
        )
        .unwrap();
    let band = level(&h, 1, 0.4);
    wait_until(&mut h, "the bands", |app| {
        app.editor.scene().below.iter().any(|r| r.color == band)
    });
    let widths = rects(&h, band);
    assert_eq!(widths.len(), 5);
    assert!(
        widths.iter().all(|w| *w > 4.0),
        "bands are columns wide: {widths:?}"
    );
}

/// The active guide is the block the parser knows: on the line that opens
/// it, and past text in quotes that stands at the margin. Mixed tabs and
/// spaces are marked and say so.
#[test]
fn the_active_guide_is_the_parsers_block_and_mixed_blanks_are_marked() {
    let text = "fn a() {\n    let t = \"\nmargin\n\";\n    if t {\n\t\tb();\n    }\n}\n";
    let settings = "enabled_extensions = [\"sorite.rainbow-indents\"]\n\
         [extensions.\"sorite.rainbow-indents\".settings]\nactive_scope = true\nmixed = true\n";
    let (_dir, mut h) = editor_in("doc.rs", text, settings, None);
    let id = doc_id(&h);
    let active = |app: &SoriteApp, n: usize| {
        let color = app
            .ide
            .colour_role(&format!("editor.indentNesting.{n}"))
            .unwrap()
            .0;
        let below = &app.editor.scene().below;
        below.iter().filter(|r| r.color == color).count()
    };
    // On `fn a() {`: lines 1, 4, 5 and 6, not the text between.
    caret(&mut h, 3);
    wait_until(&mut h, "the body's guide", |app| active(app, 1) == 4);
    // On `if t {`: the one line in it.
    let at = text.find("if t").unwrap();
    caret(&mut h, at);
    wait_until(&mut h, "the guide of `if`", |app| {
        active(app, 2) == 1 && active(app, 1) == 0
    });
    let app = h.state();
    let marked = |line: usize| app.views[&id].line_deco(&app.ide, id, line).backgrounds;
    assert_eq!(marked(5).len(), 1);
    assert_eq!(marked(5)[0].0, 0..2, "the two tabs");
    assert!(marked(4).is_empty());
}

/// With Rainbow Indents off (the default), the ordinary guides stay and no
/// bracket is recoloured.
#[test]
fn without_the_rainbow_extensions_the_ordinary_guides_stay() {
    let text = "fn a() {\n    if x {\n        y();\n    }\n}\n";
    let (_dir, h) = editor_in("doc.rs", text, "", None);
    let id = doc_id(&h);
    let app = h.state();
    // Only the one that marks TODO in comments is on from the start.
    let todo = ["sorite.todo-highlights/markers"];
    assert_eq!(app.ide.decoration_providers(), todo);
    let theme = ide_workbench::model::tokens::editor_theme(app.ide.theme());
    let ordinary = crate::editor_host::guide_color(&theme);
    let count = app
        .editor
        .scene()
        .below
        .iter()
        .filter(|r| r.w == 1.0 && r.color == ordinary)
        .count();
    assert_eq!(count, 4, "1 + 2 + 1 ordinary guides");
    let outer = app.ide.colour_role("editor.bracketNesting.1").unwrap().0;
    let deco = app.views[&id].line_deco(&app.ide, id, 0);
    assert!(!deco.spans.iter().any(|(r, c)| r.start == 4 && *c == outer));
}

#[test]
fn sticky_scroll_is_on_and_toggles_for_every_editor() {
    let mut text = String::from("fn f() {\n");
    for i in 0..200 {
        text.push_str(&format!("    let v{i} = {i};\n"));
    }
    text.push_str("}\n");
    let (_dir, mut h) = editor_in("doc.rs", &text, "", None);
    let id = doc_id(&h);
    h.state_mut()
        .views
        .get_mut(&id)
        .unwrap()
        .view_mut(0)
        .unwrap()
        .scroll_to_line(100);
    frames(&mut h, 2);
    let pinned = |h: &Harness<'static, SoriteApp>| {
        h.state().views[&id]
            .view(0)
            .unwrap()
            .sticky_lines()
            .to_vec()
    };
    assert_eq!(pinned(&h), vec![0]);
    let ctx = h.ctx.clone();
    h.state_mut().run_command("view.toggleStickyScroll", &ctx);
    frames(&mut h, 2);
    assert!(pinned(&h).is_empty());
    h.state_mut().run_command("view.toggleStickyScroll", &ctx);
    frames(&mut h, 2);
    assert_eq!(pinned(&h), vec![0]);
}

#[test]
fn tab_expands_live_templates_and_walks_their_stops() {
    let settings = "[[template]]\nprefix = \"pair\"\nbody = \"(${1:a}, ${2:b})$0\"\n";
    let (_dir, mut h) = editor_with("x pair\n", settings);
    caret(&mut h, 6);
    h.key_press(Key::Tab);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "x (a, b)\n");
    assert_eq!(core_selection(&h), (3, 4), "the first stop is selected");
    h.event(egui::Event::Text("one".into()));
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "x (one, b)\n");
    h.key_press(Key::Tab);
    frames(&mut h, 2);
    assert_eq!(core_selection(&h), (8, 9), "Tab selects the next stop");
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    frames(&mut h, 2);
    assert_eq!(core_selection(&h), (3, 6), "Shift+Tab the previous one");
    h.key_press(Key::Tab);
    h.key_press(Key::Tab);
    frames(&mut h, 2);
    assert_eq!(core_selection(&h), (10, 10), "the exit ends the session");
    // With no session and no prefix, Tab indents as before.
    h.key_press(Key::Tab);
    frames(&mut h, 2);
    assert_ne!(active_text(h.state()), "x (one, b)\n");
    // The expansion is one undo step.
    for _ in 0..3 {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        frames(&mut h, 2);
    }
    assert_eq!(active_text(h.state()), "x pair\n");
}

#[test]
fn escape_ends_a_snippet_session() {
    let settings = "[[template]]\nprefix = \"pair\"\nbody = \"(${1:a}, ${2:b})$0\"\n";
    let (_dir, mut h) = editor_with("pair\n", settings);
    caret(&mut h, 4);
    h.key_press(Key::Tab);
    frames(&mut h, 2);
    assert_eq!(core_selection(&h), (1, 2));
    h.key_press(Key::Escape);
    frames(&mut h, 2);
    // Tab no longer moves between stops: it replaces the selection with
    // the editor's own Tab.
    h.key_press(Key::Tab);
    frames(&mut h, 2);
    assert_ne!(core_selection(&h), (4, 5));
}

#[test]
fn surround_with_wraps_the_selection_with_the_picked_template() {
    let (_dir, mut h) = editor_with("let v = value;\n", "");
    let id = doc_id(&h);
    h.state_mut().ide.set_selection(
        id,
        Selection {
            anchor: 8,
            head: 13,
        },
    );
    frames(&mut h, 1);
    let ctx = h.ctx.clone();
    h.state_mut().run_command("editor.surroundWith", &ctx);
    frames(&mut h, 2);
    h.get_by_label("Filter templates").type_text("brackets");
    frames(&mut h, 2);
    h.key_press(Key::Enter);
    frames(&mut h, 3);
    assert_eq!(active_text(h.state()), "let v = [value];\n");
    assert_eq!(core_selection(&h), (15, 15));
}

#[test]
fn change_marks_show_beside_lines_changed_since_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&root)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", &root)
            .output()
            .expect("this test needs git on PATH");
        assert!(out.status.success(), "{out:?}");
    };
    git(&["init", "-q"]);
    let file = root.join("doc.txt");
    fs::write(&file, "one\ntwo\nthree\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "init"]);
    fs::write(&file, "one\nTWO\nthree\n").unwrap();
    let args = Args {
        path: Some(root.clone()),
        config: Some(base.join("config")),
        ..Args::default()
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(move |cc| SoriteApp::new(cc, args, Instant::now()));
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    h.state_mut().open_file(&file);
    wait_until(&mut h, "the file to open", |app| {
        active_path(app).as_deref() == Some(file.as_path())
    });
    wait_until(&mut h, "the change mark", |app| {
        let id = app.active().unwrap();
        app.views
            .get(&id)
            .is_some_and(|v| !v.change_marks().is_empty())
    });
    let id = doc_id(&h);
    let marks = h.state().views[&id].change_marks().to_vec();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].lines, 1..2);
    assert_eq!(
        marks[0].kind,
        ide_workbench::model::changes::ChangeKind::Modified
    );
    // Drawn as a bar in the theme's information colour, one line high.
    frames(&mut h, 1);
    let info = ide_workbench::model::tokens::editor_theme(h.state().ide.theme())
        .info
        .0;
    assert!(
        h.state()
            .editor
            .scene()
            .above
            .iter()
            .any(|r| r.color == info && r.h > r.w),
        "a bar beside the changed line"
    );
    // Typing a new line above moves the mark down before the core
    // diffs again.
    h.get_by_label("Editor: doc.txt").click();
    frames(&mut h, 2);
    caret(&mut h, 0);
    h.event(egui::Event::Text("zero".into()));
    h.key_press(Key::Enter);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "zero\none\nTWO\nthree\n");
    let lines: Vec<_> = h.state().views[&id]
        .change_marks()
        .iter()
        .map(|m| m.lines.clone())
        .collect();
    assert!(lines.contains(&(2..3)), "{lines:?}");
}

/// What showing, hiding and resizing tool windows must not change.
fn editor_state(h: &Harness<'static, SoriteApp>) -> (String, (usize, usize), usize, u64, bool) {
    let id = doc_id(h);
    let view = &h.state().views[&id];
    let focused = h
        .state()
        .editor
        .focused_widget
        .is_some_and(|w| h.ctx.memory(|m| m.has_focus(w)));
    (
        active_text(h.state()),
        core_selection(h),
        view.view(0).unwrap().top_line(),
        view.serial.0,
        focused,
    )
}

#[test]
fn tool_windows_shown_hidden_and_resized_keep_the_editor_state() {
    let text: String = (0..300).map(|i| format!("line {i}\n")).collect();
    let (_dir, mut h) = editor_with(&text, "");
    // An edit to undo, a selection, and a scrolled view.
    caret(&mut h, 0);
    h.event(egui::Event::Text("x".into()));
    frames(&mut h, 2);
    let id = doc_id(&h);
    h.state_mut().ide.set_selection(
        id,
        Selection {
            anchor: 2000,
            head: 2010,
        },
    );
    frames(&mut h, 2);
    h.state_mut()
        .views
        .get_mut(&id)
        .unwrap()
        .view_mut(0)
        .unwrap()
        .scroll_to_line(120);
    frames(&mut h, 2);
    let before = editor_state(&h);
    assert!(before.4, "the editor has the keyboard");
    assert!(before.2 > 0, "scrolled");
    let mut views: Vec<&str> = h.state().available_views().into_iter().collect();
    views.sort_unstable();
    assert!(views.len() > 5, "{views:?}");
    for v in &views {
        let shown = h.state().shell_view_shown(v);
        h.state_mut().show_view(v);
        frames(&mut h, 2);
        assert_eq!(editor_state(&h), before, "showing {v}");
        h.state_mut().hide_view(v);
        frames(&mut h, 2);
        assert_eq!(editor_state(&h), before, "hiding {v}");
        if shown {
            h.state_mut().show_view(v);
            frames(&mut h, 2);
        }
    }
    // Every dock resized, wider then narrower.
    for (left, right, bottom) in [(420, 480, 400), (180, 200, 120)] {
        h.state_mut().show_view("explorer");
        h.state_mut().shell.change_layout(|l| {
            l.sidebar_width = left;
            l.right_width = right;
            l.panel_height = bottom;
        });
        frames(&mut h, 2);
        assert_eq!(editor_state(&h), before, "docks at {left}/{right}/{bottom}");
    }
    // Undo still undoes the edit made before.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), text);
}

#[test]
fn find_marks_every_match_and_counts_the_selected_one() {
    let (_dir, mut h) = editor_with("one two one\nthree one\n", "");
    let theme = ide_workbench::model::tokens::editor_theme(h.state().ide.theme());
    let mut mark = theme.highlight.0;
    if mark[3] == 255 {
        mark[3] = 64;
    }
    let marked = |h: &Harness<'static, SoriteApp>| {
        let s = h.state().editor.scene();
        s.below
            .iter()
            .chain(&s.above)
            .filter(|r| r.color == mark)
            .count()
    };
    assert_eq!(marked(&h), 0);
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    frames(&mut h, 2);
    h.get_by_label("Find").type_text("one");
    frames(&mut h, 2);
    assert_eq!(marked(&h), 3, "every match is marked");
    h.get_by_label("3 found");
    h.key_press(Key::Enter);
    frames(&mut h, 2);
    h.get_by_label("1 of 3");
    h.key_press(Key::Enter);
    frames(&mut h, 2);
    h.get_by_label("2 of 3");
    // Closing the bar takes the marks away.
    h.key_press(Key::Escape);
    frames(&mut h, 2);
    assert_eq!(marked(&h), 0);
}

/// NF-019: the find bar on the shared components: the options and the
/// replace row are toggle buttons to a screen reader, the count is a
/// status, and the icon buttons step through the matches.
#[test]
fn the_find_bar_speaks_its_options_and_count_and_steps_with_its_buttons() {
    use egui::accesskit::{Role, Toggled};
    let (_dir, mut h) = editor_with("One one ONE one\n", "");
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::SearchInput, "Find")
        .type_text("one");
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::Status, "4 found");
    h.get_by_label("Match case").click();
    frames(&mut h, 2);
    assert_eq!(
        h.get_by_label("Match case").accesskit_node().toggled(),
        Some(Toggled::True)
    );
    h.get_by_role_and_label(Role::Status, "2 found");
    h.get_by_label("Next Match (Enter)").click();
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::Status, "1 of 2");
    h.get_by_label("Next Match (Enter)").click();
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::Status, "2 of 2");
    h.get_by_label("Previous Match (Shift+Enter)").click();
    frames(&mut h, 2);
    h.get_by_role_and_label(Role::Status, "1 of 2");
    // The replace row folds out from its toggle.
    assert!(h.query_by_label("Replace with").is_none());
    h.get_by_label("Toggle Replace").click();
    frames(&mut h, 2);
    h.get_by_label("Replace with").click();
    h.step();
    h.get_by_label("Replace with").type_text("two");
    h.step();
    h.get_by_label("Replace All").click();
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), "One two ONE two\n");
    h.get_by_role_and_label(Role::Status, "No results");
    h.get_by_label("Close (Escape)").click();
    frames(&mut h, 2);
    assert!(!h.state().find.open);
}

#[test]
fn the_bracket_at_the_caret_and_its_partner_are_marked() {
    let (_dir, mut h) = editor_with("f(a[1])\n(\n", "");
    let theme = ide_workbench::model::tokens::editor_theme(h.state().ide.theme());
    let tinted = |c: [u8; 4]| [c[0], c[1], c[2], (f32::from(c[3]) * 0.4).round() as u8];
    let (matched, unmatched) = (tinted(theme.highlight.0), tinted(theme.error.0));
    let count = |h: &Harness<'static, SoriteApp>, color: [u8; 4]| {
        let s = h.state().editor.scene();
        s.below
            .iter()
            .chain(&s.above)
            .filter(|r| r.color == color)
            .count()
    };
    caret(&mut h, 1);
    frames(&mut h, 2);
    assert_eq!(count(&h, matched), 2, "( and )");
    caret(&mut h, 6);
    frames(&mut h, 2);
    assert_eq!(count(&h, matched), 2, ") after the caret and its (");
    caret(&mut h, 2);
    frames(&mut h, 2);
    assert_eq!(count(&h, matched), 2, "( before the caret");
    caret(&mut h, 8);
    frames(&mut h, 2);
    assert_eq!(count(&h, unmatched), 1, "a ( without a partner");
    assert_eq!(count(&h, matched), 0);
}

/// NF-025: drops are untrusted input. A named pipe or a device dropped on
/// the window does not block the frame or open a tab, and a drop of many
/// files opens at most `MAX_DROPPED_FILES` of them.
#[cfg(unix)]
#[test]
fn hostile_drops_are_bounded_and_never_block() {
    #[derive(Debug)]
    struct Dropped(PathBuf);
    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            Err("not read".into())
        }
    }
    let (dir, mut h) = editor_with("one\n", "");
    let before = h.state().ide.documents().count();
    let fifo = dir.path().join("project").join("pipe");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status();
    assert!(made.is_ok_and(|s| s.success()), "mkfifo");
    for path in [fifo, PathBuf::from("/dev/zero")] {
        h.input_mut()
            .dropped_files
            .push(std::sync::Arc::new(Dropped(path)));
    }
    let started = std::time::Instant::now();
    // The core refuses both before reading (a pipe would block a reader).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while h.query_all_by_label_contains("not a regular file").count() < 2 {
        assert!(std::time::Instant::now() < deadline, "both refused");
        h.step();
    }
    frames(&mut h, 30);
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    assert_eq!(h.state().ide.documents().count(), before, "nothing opened");

    let many = crate::app::MAX_DROPPED_FILES + 8;
    for i in 0..many {
        let file = dir.path().join("project").join(format!("f{i}.txt"));
        fs::write(&file, "x\n").unwrap();
        h.input_mut()
            .dropped_files
            .push(std::sync::Arc::new(Dropped(file)));
    }
    // The core's bounded background queue may refuse some of them as
    // busy (with a notice); never more than the cap are opened.
    wait_until(&mut h, "dropped files to open", |app| {
        app.ide.documents().count() > before
    });
    frames(&mut h, 200);
    let opened = h.state().ide.documents().count() - before;
    assert!(opened <= crate::app::MAX_DROPPED_FILES, "{opened} opened");
}

#[test]
fn expand_selection_keys_grow_and_shrink_by_syntax() {
    let (_dir, mut h) = editor_in("conf.toml", "[table]\nkey = \"value\"\n", "", None);
    caret(&mut h, 10);
    let grow = Modifiers::COMMAND | Modifiers::SHIFT | Modifiers::ALT;
    h.key_press_modifiers(grow, Key::ArrowRight);
    let mut grown = core_selection(&h);
    for _ in 0..200 {
        if grown != (10, 10) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        frames(&mut h, 1);
        grown = core_selection(&h);
    }
    assert_eq!(grown, (8, 11), "the key's bare name");
    h.key_press_modifiers(grow, Key::ArrowLeft);
    frames(&mut h, 2);
    assert_eq!(core_selection(&h), (10, 10), "back to the caret");
    assert_eq!(active_text(h.state()), "[table]\nkey = \"value\"\n");
}

#[test]
fn comments_imports_and_regions_fold_by_kind() {
    let text = "\
use std::fmt;
use std::io;
// region: helpers
/// One.
/// Two.
fn a() {
    one();
}
// endregion
fn b() {}
";
    let (_dir, mut h) = editor_in("kinds.rs", text, "", None);
    let folds = |h: &Harness<'static, SoriteApp>| {
        let id = doc_id(h);
        h.state().views[&id].view(0).unwrap().folds().to_vec()
    };
    // The syntax tree's folds arrive after the typing pause.
    let id = doc_id(&h);
    for _ in 0..300 {
        frames(&mut h, 1);
        if h.state().ide.syntax_folds(id).is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        h.state().ide.syntax_folds(id).is_some(),
        "syntax folds arrived"
    );
    frames(&mut h, 2);
    let ctx = h.ctx.clone();
    h.state_mut().run_command("editor.foldComments", &ctx);
    frames(&mut h, 2);
    assert_eq!(folds(&h), vec![4..5], "the doc comment");
    h.state_mut().run_command("editor.foldImports", &ctx);
    frames(&mut h, 2);
    let mut both = folds(&h);
    both.sort_by_key(|r| r.start);
    assert_eq!(both, vec![1..2, 4..5], "and the imports");
    h.state_mut().run_command("editor.unfoldAll", &ctx);
    h.state_mut().run_command("editor.foldRegions", &ctx);
    frames(&mut h, 2);
    assert_eq!(folds(&h), vec![3..9], "the region, through its end marker");
}

/// P4-023 minimap: off by default (no strip, nothing drawn); with the
/// setting on, a strip labelled "Minimap" beside the text, and a click
/// near its bottom scrolls the editor down there.
#[test]
fn the_minimap_is_off_by_default_and_scrolls_when_on() {
    let text: String = (0..400)
        .map(|i| format!("line {i} with some text\n"))
        .collect();
    let (_dir, h) = editor_in("doc.txt", &text, "", None);
    assert!(h.query_by_label("Minimap").is_none(), "off by default");
    drop(h);
    let (_dir, mut h) = editor_in("doc.txt", &text, "[editor]\nminimap = true\n", None);
    let top = |h: &Harness<'static, SoriteApp>| {
        let id = doc_id(h);
        h.state().views[&id].view(0).unwrap().top_line()
    };
    assert_eq!(top(&h), 0);
    let strip = h.get_by_label("Minimap").rect();
    let at = egui::pos2(strip.center().x, strip.min.y + strip.height() * 0.9);
    h.hover_at(at);
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    frames(&mut h, 3);
    assert!(top(&h) > 100, "scrolled to the clicked part: {}", top(&h));
}

/// What the window toolkit remembers: the controls that could take the
/// keyboard, the areas, the entries of its table, and the layers.
fn remembered(h: &Harness<'static, SoriteApp>) -> (usize, usize, usize, usize) {
    let (text, entries) = h.ctx.memory(|m| (format!("{m:?}"), m.data.len()));
    let within = |name: &str| {
        let rest = &text[text.find(name).expect("egui names it so")..];
        let mut depth = 0i32;
        let mut keys = 0;
        for c in rest[name.len() - 1..].chars() {
            match c {
                '{' | '[' | '(' => depth += 1,
                '}' | ']' | ')' => depth -= 1,
                ':' if depth == 1 => keys += 1,
                _ => {}
            }
            if depth == 0 {
                break;
            }
        }
        keys
    };
    (
        within("focus_widgets_cache: {"),
        within("areas: {"),
        entries,
        h.ctx.viewport(|v| v.prev_pass.widgets.layer_ids().len()),
    )
}

/// What is in the window, in words: says what came when something is left.
fn named(h: &Harness<'static, SoriteApp>) -> Vec<String> {
    fn add(node: &egui_kittest::kittest::AccessKitNode<'_>, out: &mut Vec<String>) {
        out.extend(node.label().map(|l| format!("{:?} {l}", node.role())));
        node.children().for_each(|c| add(&c, out));
    }
    let mut out = Vec::new();
    add(&h.root().accesskit_node(), &mut out);
    out
}

/// The popups at the caret once had an identity for each file.
#[test]
fn suggestions_leave_nothing_behind_in_the_window() {
    let (dir, mut h) = editor_with("one\ntwo\n", "");
    let root = dir.path().join("project");
    let (mut seen, mut words) = (Vec::new(), Vec::new());
    for i in 0..8 {
        let name = format!("f{i}.sql");
        fs::write(root.join(&name), "ord").unwrap();
        h.state_mut().open_file(&root.join(&name));
        wait_until(&mut h, "the file to open", |app| {
            active_path(app).is_some_and(|p| p.ends_with(&name))
        });
        h.get_by_label(&format!("Editor: {name}")).click();
        h.step();
        h.key_press_modifiers(Modifiers::COMMAND, Key::End);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Space);
        wait_until(&mut h, "suggestions", |app| {
            app.ide
                .completion()
                .is_some_and(|c| !c.loading && !c.entries.is_empty())
        });
        frames(&mut h, 2);
        h.key_press(Key::Escape);
        h.step();
        let id = doc_id(&h);
        h.state_mut().close_document(id, true);
        frames(&mut h, 3);
        seen.push(remembered(&h));
        words.push(named(&h));
    }
    for (at, now) in seen.iter().enumerate().skip(2) {
        let new = words[at].iter().filter(|w| !words[1].contains(w));
        let new: Vec<_> = new.collect();
        assert_eq!(*now, seen[1], "at file {at}, new in the window: {new:?}");
    }
}

#[test]
fn closed_files_leave_nothing_behind_in_the_window() {
    let (dir, mut h) = editor_with("one\ntwo\n", "");
    let root = dir.path().join("project");
    let files: Vec<PathBuf> = (0..12).map(|i| root.join(format!("f{i:02}.rs"))).collect();
    for file in &files {
        fs::write(file, "fn main() {}\n").unwrap();
    }
    let mut seen = Vec::new();
    for _ in 0..6 {
        for file in &files {
            h.state_mut().open_file(file);
            let ending = file.file_name().unwrap().to_owned();
            wait_until(&mut h, "the file to open", |app| {
                active_path(app).is_some_and(|p| p.file_name() == Some(&ending))
            });
        }
        for _ in &files {
            let id = doc_id(&h);
            h.state_mut().close_document(id, true);
            frames(&mut h, 2);
        }
        seen.push(remembered(&h));
    }
    // The first round may still add what is made once.
    assert!(seen[1..].iter().all(|r| *r == seen[1]), "{seen:?}");
}

/// P4E-048: a problem is drawn after its line, says all of itself under
/// the pointer, and a click opens its fixes; off, nothing is drawn.
#[test]
fn a_problem_beside_its_line_opens_its_fixes() {
    let recipe = "FROM alpine:3.20\nMAINTAINER ana\nRUN echo ok\n";
    let (_dir, mut h) = editor_in(
        "Dockerfile",
        recipe,
        "enabled_extensions = [\"sorite.error-lens\"]\n",
        None,
    );
    let id = doc_id(&h);
    wait_until(&mut h, "the problem", |app| {
        !app.ide.line_decorations(id, 1..2).is_empty()
    });
    frames(&mut h, 2);
    caret(&mut h, 0);
    let start = char_point(&h, 1, "MAINTAINER an".len());
    let at = egui::pos2(start.x + 90.0, start.y);
    pointer(&mut h, at, None, Modifiers::NONE);
    frames(&mut h, 3);
    assert!(
        h.query_by_label_contains("MAINTAINER is deprecated")
            .is_some()
    );
    pointer(&mut h, at, Some(true), Modifiers::NONE);
    pointer(&mut h, at, Some(false), Modifiers::NONE);
    wait_until(&mut h, "the fixes", |app| {
        app.ide.code_actions().is_some_and(|a| !a.is_empty())
    });
    assert_eq!(core_selection(&h), (17, 17));
    assert_eq!(active_text(h.state()), recipe);

    h.state_mut()
        .ide
        .set_extension_enabled("sorite.error-lens", false)
        .unwrap();
    frames(&mut h, 2);
    assert!(h.state().ide.line_decorations(id, 0..9).is_empty());
}

/// A colour's sample opens the picker, and the picker changes the file in
/// one step; the command does the same at the caret (P4E-027).
#[test]
fn a_colours_sample_opens_its_picker() {
    let sheet = ".a {\n  color: #ff0000;\n  background: white;\n}\n";
    let on = "enabled_extensions = [\"sorite.colour-preview\"]\n";
    let (_dir, mut h) = editor_in("a.css", sheet, on, None);
    frames(&mut h, 3);
    caret(&mut h, 0);
    // The sample is just before the text.
    let start = char_point(&h, 1, "  color: ".len());
    let at = egui::pos2(start.x - 8.0, start.y);
    pointer(&mut h, at, Some(true), Modifiers::NONE);
    pointer(&mut h, at, Some(false), Modifiers::NONE);
    frames(&mut h, 3);
    assert_eq!(core_selection(&h), (0, 0), "the caret stays");
    let popup = h.state().colour_change.as_ref().expect("the picker");
    assert_eq!(popup.change.was, "#ff0000");
    assert!(
        h.query_by_label_contains("Contrast with #ffffff on line 3: 4.0")
            .is_some()
    );

    h.get_by_label("Use #ffffff").click();
    frames(&mut h, 2);
    assert_eq!(h.state().colour_change.as_ref().unwrap().field, "#ffffff");
    assert_eq!(active_text(h.state()), sheet, "not before Change");
    // The picker with the keys: right is more colour, down is darker.
    h.get_by_label_contains("Saturation").focus();
    frames(&mut h, 2);
    h.key_press(Key::ArrowRight);
    h.key_press(Key::ArrowDown);
    frames(&mut h, 2);
    assert_eq!(h.state().colour_change.as_ref().unwrap().field, "#faf5f5");
    h.get_by_label("Use #ffffff").click();
    frames(&mut h, 2);
    h.get_by_label("Change").click();
    frames(&mut h, 2);
    assert!(h.state().colour_change.is_none());
    assert_eq!(active_text(h.state()), sheet.replace("#ff0000", "#ffffff"));
    let id = doc_id(&h);
    h.state_mut().ide.undo(id);
    assert_eq!(active_text(h.state()), sheet);

    // With the keyboard alone.
    let ctx = h.ctx.clone();
    caret(&mut h, sheet.find("white").unwrap());
    h.state_mut().run_command("editor.changeColour", &ctx);
    frames(&mut h, 4);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    frames(&mut h, 1);
    h.event(egui::Event::Text("nonsense".into()));
    frames(&mut h, 2);
    assert!(h.query_by_label_contains("not a colour").is_some());
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    frames(&mut h, 1);
    h.event(egui::Event::Text("oklch(70% 0.1 200)".into()));
    frames(&mut h, 2);
    h.key_press(Key::Enter);
    frames(&mut h, 3);
    assert_eq!(
        active_text(h.state()),
        sheet.replace("white", "oklch(70% 0.1 200)")
    );

    h.state_mut().run_command("editor.changeColour", &ctx);
    frames(&mut h, 4);
    assert!(h.state().colour_change.is_some());
    h.key_press(Key::Escape);
    frames(&mut h, 2);
    assert!(h.state().colour_change.is_none());

    h.state_mut()
        .ide
        .set_extension_enabled("sorite.colour-preview", false)
        .unwrap();
    h.state_mut().run_command("editor.changeColour", &ctx);
    frames(&mut h, 2);
    assert!(h.state().colour_change.is_none());
}

/// A click on an icon opens its popup, before its text and beside the line
/// number, where it sets no breakpoint; the caret stays (P4E-032).
#[test]
fn a_click_on_an_icon_shows_it_larger() {
    use ide_core::extensions::settings::{SettingData, SettingLayer};
    let page = "<nav>\n  <svg viewBox=\"0 0 8 8\"><path d=\"M0 0h8v8z\"/></svg>\n</nav>\n";
    let on = "enabled_extensions = [\"sorite.icon-preview\"]\n";
    let (_dir, mut h) = editor_in("a.html", page, on, None);
    wait_until(&mut h, "the icon", |app| app.editor.pictures.len() == 1);
    caret(&mut h, 0);
    let click = |h: &mut Harness<'static, SoriteApp>, at: egui::Pos2| {
        pointer(h, at, Some(true), Modifiers::NONE);
        pointer(h, at, Some(false), Modifiers::NONE);
        frames(h, 3);
    };
    let (start, next) = (char_point(&h, 1, 2), char_point(&h, 1, 3));
    let column = next.x - start.x;
    click(&mut h, egui::pos2(start.x - column * 2.0, start.y));
    assert_eq!(core_selection(&h), (0, 0), "the caret stays");
    h.get_by_label("SVG in this file");
    h.key_press(Key::Escape);
    frames(&mut h, 2);
    assert!(h.state().picture.is_none());
    let drawn = h.state().editor.pictures.len();

    h.state_mut()
        .ide
        .set_extension_setting(
            "sorite.icon-preview",
            "place",
            SettingLayer::User,
            SettingData::Text("gutter".into()),
        )
        .unwrap();
    // The popup drew some of its own, which must not count.
    wait_until(&mut h, "the smaller icon", |app| {
        app.editor.pictures.len() > drawn
    });
    frames(&mut h, 3);
    assert!(
        char_point(&h, 1, 2).x < start.x - column * 2.0,
        "no room in the text"
    );
    let left = h
        .get_by_role(Role::MultilineTextInput)
        .accesskit_node()
        .bounding_box()
        .unwrap()
        .x0 as f32;
    click(&mut h, egui::pos2(left + column * 1.75, start.y));
    assert!(h.state().picture.is_some());
    let path = h.state().ide.document(doc_id(&h)).unwrap().path.clone();
    let set = h
        .state()
        .ide
        .breakpoints()
        .get(&path)
        .map_or(0, |b| b.len());
    assert_eq!(set, 0);
}

/// Beside the line number, a click on the sample opens the picker and sets
/// no breakpoint; the same place on a line without a colour still does.
#[test]
fn a_sample_in_the_gutter_is_no_breakpoint() {
    use ide_core::extensions::settings::{SettingData, SettingLayer};
    let sheet = ".a {\n  color: #ff0000;\n  width: 1px;\n}\n";
    let on = "enabled_extensions = [\"sorite.colour-preview\"]\n";
    let (_dir, mut h) = editor_in("a.css", sheet, on, None);
    h.state_mut()
        .ide
        .set_extension_setting(
            "sorite.colour-preview",
            "place",
            SettingLayer::User,
            SettingData::Text("gutter".into()),
        )
        .unwrap();
    frames(&mut h, 3);
    let left = h
        .get_by_role(Role::MultilineTextInput)
        .accesskit_node()
        .bounding_box()
        .unwrap()
        .x0 as f32;
    let breakpoints = |h: &Harness<'static, SoriteApp>| {
        let path = h.state().ide.document(doc_id(h)).unwrap().path.clone();
        h.state()
            .ide
            .breakpoints()
            .get(&path)
            .map_or(0, |b| b.len())
    };
    let click = |h: &mut Harness<'static, SoriteApp>, line: usize, x: f32| {
        let at = egui::pos2(x, char_point(h, line, 0).y);
        pointer(h, at, Some(true), Modifiers::NONE);
        pointer(h, at, Some(false), Modifiers::NONE);
        frames(h, 2);
    };
    // The second mark column, one and a half columns from the left.
    let column = {
        let (a, b) = (char_point(&h, 1, 0).x, char_point(&h, 1, 1).x);
        b - a
    };
    let x = left + column * 1.75;
    click(&mut h, 1, x);
    let popup = h.state().colour_change.as_ref().expect("the picker");
    assert_eq!(popup.change.was, "#ff0000");
    assert_eq!(breakpoints(&h), 0);
    h.key_press(Key::Escape);
    frames(&mut h, 2);
    click(&mut h, 2, x);
    assert!(h.state().colour_change.is_none());
    assert_eq!(breakpoints(&h), 1);
}

/// A number's hint opens its readings, and so does the command; off, the
/// command says what to turn on (P4E-040).
#[test]
fn a_numbers_hint_opens_its_readings() {
    let code = "const TIMEOUT_MS: u64 = 90_000;\nlet x = 1700000000;\n";
    let on = "enabled_extensions = [\"sorite.literal-hints\"]\n";
    let (_dir, mut h) = editor_in("a.rs", code, on, None);
    frames(&mut h, 3);
    caret(&mut h, 0);
    // The hint follows the number, before the semicolon.
    let after = char_point(&h, 0, code.find(';').unwrap() - 1);
    let at = egui::pos2(after.x + 40.0, after.y);
    pointer(&mut h, at, Some(true), Modifiers::NONE);
    pointer(&mut h, at, Some(false), Modifiers::NONE);
    frames(&mut h, 3);
    let popup = h.state().number_popup.as_ref().expect("the readings");
    assert_eq!(popup.number.source, "90_000");
    assert_eq!(core_selection(&h), (0, 0), "the caret stays");
    assert!(h.query_by_label("Copy 1 min 30 s").is_some());
    h.key_press(Key::Escape);
    frames(&mut h, 2);
    assert!(h.state().number_popup.is_none());

    // A number whose name says no unit, with the keyboard alone.
    let ctx = h.ctx.clone();
    caret(&mut h, code.find("1700000000").unwrap() + 2);
    h.state_mut().run_command("editor.explainNumber", &ctx);
    frames(&mut h, 4);
    let time = "2023-11-14 22:13:20 UTC";
    assert!(h.get_by_label(&format!("Copy {time}")).is_focused());
    // Only the press: each event is a frame, and the last one's output stays.
    h.event(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    h.step();
    assert_eq!(copied(&h).as_deref(), Some(time));
    h.key_press(Key::Escape);
    frames(&mut h, 2);
    assert_eq!(active_text(h.state()), code);

    h.state_mut()
        .ide
        .set_extension_enabled("sorite.literal-hints", false)
        .unwrap();
    h.state_mut().run_command("editor.explainNumber", &ctx);
    frames(&mut h, 2);
    assert!(h.state().number_popup.is_none());
}

/// What a frame full of problems costs in the editor (P4E-048):
/// `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_a_frame_of_problems_costs() {
    let recipe = format!("FROM alpine:3.20\n{}", "MAINTAINER ana\n".repeat(2000));
    for on in [false, true, false, true] {
        let settings = if on {
            "enabled_extensions = [\"sorite.error-lens\"]\n"
        } else {
            ""
        };
        let (_dir, mut h) = editor_in("Dockerfile", &recipe, settings, None);
        let id = doc_id(&h);
        wait_until(&mut h, "the problems", |app| {
            app.ide
                .document(id)
                .is_some_and(|d| d.diagnostics.len() > 1)
        });
        frames(&mut h, 20);
        let count = h.state().ide.document(id).unwrap().diagnostics.len();
        for scrolled in [false, true] {
            let mut times: Vec<f64> = (0..400)
                .map(|i| {
                    if scrolled {
                        let at = 17 + (i % 400) * 5 * 15;
                        h.state_mut().ide.set_selection(id, Selection::caret(at));
                        h.state_mut().views.entry(id).or_default().scroll_to_caret = true;
                    }
                    let t = Instant::now();
                    h.step();
                    t.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "on={on} problems={count} scrolled={scrolled}: median {:.2} ms, p95 {:.2} ms",
                times[200], times[380]
            );
        }
    }
}

/// What a frame full of colour samples costs in the editor (P4E-027):
/// `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_a_frame_of_colours_costs() {
    let rule = ".a { color: #123456; background: rgb(1 2 3 / 50%); border: 1px solid tan }\n";
    let sheet = rule.repeat(2000);
    for on in [false, true, false, true] {
        let settings = if on {
            "enabled_extensions = [\"sorite.colour-preview\"]\n"
        } else {
            ""
        };
        let (_dir, mut h) = editor_in("a.css", &sheet, settings, None);
        let id = doc_id(&h);
        frames(&mut h, 20);
        for scrolled in [false, true] {
            let mut times: Vec<f64> = (0..400)
                .map(|i| {
                    if scrolled {
                        let at = (i % 400) * 5 * rule.len();
                        h.state_mut().ide.set_selection(id, Selection::caret(at));
                        h.state_mut().views.entry(id).or_default().scroll_to_caret = true;
                    }
                    let t = Instant::now();
                    h.step();
                    t.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "on={on} scrolled={scrolled}: median {:.2} ms, p95 {:.2} ms",
                times[200], times[380]
            );
        }
    }
}

/// What a frame full of numbers with hints costs in the editor (P4E-040):
/// A character that cannot be seen has a mark that opens the inspector; the
/// inspector changes it in one step, lists the rest of the file, and works
/// with the keyboard alone (P4E-050).
#[test]
fn a_marked_character_opens_the_inspector() {
    let code = "let a\u{200b} = 1;\nlet b = 2;\nlet p\u{430}ss = 3;\n";
    let on = "enabled_extensions = [\"sorite.unicode-inspector\"]\n";
    let (_dir, mut h) = editor_in("a.rs", code, on, None);
    frames(&mut h, 3);
    caret(&mut h, 0);
    // The mark " ZWSP " stands before the character, after `a`.
    let before = char_point(&h, 0, 5);
    let at = egui::pos2(before.x - 15.0, before.y);
    pointer(&mut h, at, Some(true), Modifiers::NONE);
    pointer(&mut h, at, Some(false), Modifiers::NONE);
    frames(&mut h, 3);
    let popup = h.state().character_popup.as_ref().expect("the inspector");
    assert_eq!(popup.seen.characters[0].name, "ZERO WIDTH SPACE");
    assert_eq!(popup.seen.places.len(), 2);
    assert_eq!(core_selection(&h), (0, 0), "the caret stays");
    h.get_by_label("Remove").click();
    frames(&mut h, 3);
    assert!(h.state().character_popup.is_none());
    assert_eq!(active_text(h.state()), code.replace('\u{200b}', ""));

    // The command at the caret, and from there to the file's other place.
    let ctx = h.ctx.clone();
    h.state_mut().run_command("editor.inspectCharacters", &ctx);
    frames(&mut h, 4);
    let other = "Line 3: U+0430 CYRILLIC SMALL LETTER A";
    h.get_by_label(other).click();
    frames(&mut h, 4);
    let popup = h.state().character_popup.as_ref().expect("the inspector");
    assert_eq!(popup.seen.characters[0].code, "U+0430");
    let copy = "Copy U+0430 CYRILLIC SMALL LETTER A";
    assert!(h.get_by_label(copy).is_focused());
    h.get_by_label("Replace with a").click();
    frames(&mut h, 3);
    assert_eq!(
        active_text(h.state()),
        "let a = 1;\nlet b = 2;\nlet pass = 3;\n"
    );

    let doc = doc_id(&h);
    h.state_mut().ide.undo(doc);
    h.state_mut()
        .ide
        .set_extension_enabled("sorite.unicode-inspector", false)
        .unwrap();
    h.state_mut().run_command("editor.inspectCharacters", &ctx);
    frames(&mut h, 2);
    assert!(h.state().character_popup.is_none());
}

/// `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_a_frame_of_marked_characters_costs() {
    let plain = "let timeout = compute(alpha, beta) + 10; // ordinary text\n";
    let marked = "let a\u{200b} = f(\"10\u{a0}km\"); // \u{43f}\u{440}\u{43e}\n";
    for (kind, line) in [("plain", plain), ("marked", marked)] {
        for on in [false, true, false, true] {
            let settings = if on {
                "enabled_extensions = [\"sorite.unicode-inspector\"]\n"
            } else {
                ""
            };
            println!("{kind}");
            frame_cost(line, settings, on);
        }
    }
}

/// `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_a_frame_of_hints_costs() {
    let line =
        "let (timeout_ms, max_bytes) = f(timeout_ms: 90_000, max_bytes: 10 * 1024 * 1024);\n";
    for on in [false, true, false, true] {
        let settings = if on {
            "enabled_extensions = [\"sorite.literal-hints\"]\n"
        } else {
            ""
        };
        frame_cost(line, settings, on);
    }
}

/// What a frame takes with `settings`, standing still and scrolling.
fn frame_cost(line: &str, settings: &str, on: bool) {
    let (_dir, mut h) = editor_in("a.rs", &line.repeat(2000), settings, None);
    let id = doc_id(&h);
    frames(&mut h, 20);
    for scrolled in [false, true] {
        let mut times: Vec<f64> = (0..400)
            .map(|i| {
                if scrolled {
                    let at = i * 5 * line.chars().count();
                    h.state_mut().ide.set_selection(id, Selection::caret(at));
                    h.state_mut().views.entry(id).or_default().scroll_to_caret = true;
                }
                let t = Instant::now();
                h.step();
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!(
            "on={on} scrolled={scrolled}: median {:.2} ms, p95 {:.2} ms",
            times[200], times[380]
        );
    }
}
