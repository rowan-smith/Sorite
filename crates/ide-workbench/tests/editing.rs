//! B3: editing goes through the core, and the view never diverges from it.

use std::cell::RefCell;
use std::ops::Range;
use std::path::{Path, PathBuf};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::{Ide, IdeOptions};
use ide_editor_view::{Action, Colors, Motion, Pos, Scene, Sel, Shared, Source, Style, View};
use ide_workbench::doc::{self, CoreSource, DecoCache};

struct Rig {
    ide: Ide,
    id: DocumentId,
    shared: Shared,
    cache: RefCell<DecoCache>,
    _dir: PathBuf,
}

fn rig(name: &str, text: &str, settings: &str) -> Rig {
    rig_file(name, "doc.txt", text, settings)
}

fn rig_file(name: &str, file_name: &str, text: &str, settings: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("sorite-exp-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("config")).unwrap();
    std::fs::write(dir.join("config/settings.toml"), settings).unwrap();
    let file = dir.join(file_name);
    std::fs::write(&file, text).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
    let id = ide.open_file(Path::new(&file)).unwrap();
    Rig {
        ide,
        id,
        shared: Shared::new(Style::new(14.0), Colors::default()),
        cache: RefCell::default(),
        _dir: dir,
    }
}

impl Rig {
    fn act(&mut self, view: &mut View, action: Action, others: &mut [&mut View]) {
        let src = CoreSource {
            ide: &self.ide,
            id: self.id,
            cache: &self.cache,
        };
        // As the host: an intent is one core transaction; a move makes the
        // view's selections the selections of record.
        match view.act(&mut self.shared, &src, action) {
            Some(intent) => {
                doc::apply_shared(&mut self.ide, self.id, view, intent, others);
            }
            None => doc::push_selections(&mut self.ide, self.id, view),
        }
    }

    fn text(&self) -> String {
        self.ide.document(self.id).unwrap().text.text()
    }

    fn select(&mut self, view: &mut View, anchor: usize, head: usize) {
        let t = &self.ide.document(self.id).unwrap().text;
        view.set_selections(vec![Sel::new(
            doc::char_to_pos(t, anchor),
            doc::char_to_pos(t, head),
        )]);
    }

    fn chars(&self, view: &View) -> Vec<(usize, usize)> {
        let t = &self.ide.document(self.id).unwrap().text;
        view.selections()
            .iter()
            .map(|s| (doc::pos_to_char(t, s.anchor), doc::pos_to_char(t, s.head)))
            .collect()
    }
}

/// The vectors that pin the WebView editor to the core's typing rules.
/// Here the core executes the command itself, so they hold by construction;
/// the test proves the path from a key press to the core and back.
#[test]
fn typing_vectors_pass_through_the_view() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/desktop-web/tests/typing-vectors.json");
    let vectors: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(vectors.len() > 900);
    let settings = [
        ("default", ""),
        (
            "plain",
            "[editor]\nauto_indent = false\nauto_close_brackets = false\n",
        ),
        (
            "closeOnly",
            "[editor]\nauto_indent = false\nauto_close_brackets = true\n",
        ),
        ("tabs", "[editor]\ninsert_spaces = false\n"),
    ];
    let mut checked = 0;
    for (name, toml) in settings {
        let mut rig = rig(&format!("vectors-{name}"), "", toml);
        let mut view = View::new();
        for v in vectors.iter().filter(|v| v["options"] == name) {
            let text = v["text"].as_str().unwrap();
            rig.act(&mut view, Action::SelectAll, &mut []);
            rig.act(&mut view, Action::Paste(text.into()), &mut []);
            assert_eq!(rig.text(), text);
            let sel = (
                v["selection"][0].as_u64().unwrap() as usize,
                v["selection"][1].as_u64().unwrap() as usize,
            );
            rig.select(&mut view, sel.0, sel.1);
            let action = match v["command"].as_str().unwrap() {
                "newline" => Action::Newline,
                "backspace" => Action::Backspace,
                t => Action::Text(t.into()),
            };
            rig.act(&mut view, action, &mut []);
            assert_eq!(rig.text(), v["result"].as_str().unwrap(), "{v}");
            let after = (
                v["after"][0].as_u64().unwrap() as usize,
                v["after"][1].as_u64().unwrap() as usize,
            );
            assert_eq!(rig.chars(&view), vec![after], "{v}");
            checked += 1;
        }
    }
    assert_eq!(checked, vectors.len());
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const SAMPLE: &str = "fn main() {\n\tlet s = \"שלום עולם\";\n    let e = \"e\u{301} 日本語 😀👍🏽\";\n\n    call(a, b);\n}\nlast line without newline";

fn random_action(rng: &mut Rng) -> Action {
    let motions = [
        Motion::Left,
        Motion::Right,
        Motion::Up,
        Motion::Down,
        Motion::WordLeft,
        Motion::WordRight,
        Motion::LineStart,
        Motion::LineEnd,
        Motion::DocStart,
        Motion::DocEnd,
        Motion::PageDown,
        Motion::PageUp,
    ];
    let texts = ["a", " ", "(", "}", "\"", "é", "日", "😀", "ש", "xy"];
    match rng.below(20) {
        0..=5 => Action::Move(motions[rng.below(12) as usize], rng.below(4) == 0),
        6..=10 => Action::Text(texts[rng.below(10) as usize].into()),
        11 => Action::Newline,
        12 | 13 => Action::Backspace,
        14 => Action::Delete,
        15 => Action::Tab,
        16 => Action::AddCaret(rng.below(2) == 0),
        17 => Action::Collapse,
        18 => Action::Paste("p1\np2".into()),
        _ => Action::Press {
            x: rng.below(600) as f32,
            y: rng.below(300) as f32,
            extend: rng.below(5) == 0,
            add: rng.below(4) == 0,
            clicks: 1 + rng.below(3) as u8,
        },
    }
}

/// Random input through two views of one document. After every step the
/// view's selections are the core's, what it would draw is the core's
/// text, and the other view still points inside the text.
#[test]
fn view_and_core_never_diverge() {
    for seed in 1..=6u64 {
        let mut rig = rig(&format!("prop-{seed}"), SAMPLE, "");
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut a = View::new();
        let mut b = View::new();
        a.set_size(700.0, 320.0);
        b.set_size(500.0, 200.0);
        b.set_wrap(true);
        let mut scene = Scene::default();
        let mut edits = 0;
        for step in 0..1500 {
            let action = random_action(&mut rng);
            let before = rig.text();
            if step % 5 == 4 {
                rig.act(&mut b, action.clone(), &mut [&mut a]);
            } else {
                rig.act(&mut a, action.clone(), &mut [&mut b]);
            }
            if rig.text() != before {
                edits += 1;
            }
            let src = CoreSource {
                ide: &rig.ide,
                id: rig.id,
                cache: &rig.cache,
            };
            let t = &rig.ide.document(rig.id).unwrap().text;
            for view in [&mut a, &mut b] {
                view.paint(&mut rig.shared, &src, &mut scene);
                // Every position is a char boundary inside its line.
                for s in view.selections() {
                    for p in [s.anchor, s.head] {
                        assert!(
                            p.line < src.len_lines(),
                            "seed {seed} step {step} {action:?}"
                        );
                        assert!(p.byte <= src.line_len(p.line));
                        assert_eq!(
                            src.floor_boundary(p.line, p.byte),
                            p.byte,
                            "seed {seed} step {step} {action:?}"
                        );
                        assert_eq!(doc::char_to_pos(t, doc::pos_to_char(t, p)), p);
                    }
                }
                // What the view lays out is what the core holds.
                let tree = view.a11y(&mut rig.shared, &src);
                // Assistive technology gets the document's text, tabs
                // included, run by run.
                for line in &tree.runs {
                    let mut want = String::new();
                    src.read(
                        line.line,
                        line.start..line.start + line.text.len(),
                        &mut want,
                    );
                    assert_eq!(
                        line.text, want,
                        "seed {seed} step {step} line {}",
                        line.line
                    );
                    assert_eq!(
                        line.char_lengths.iter().map(|l| *l as usize).sum::<usize>(),
                        line.text.len()
                    );
                }
            }
        }
        assert!(edits > 200, "seed {seed}: only {edits} edits");
        // The history belongs to the core: undo everything, then redo.
        let end = rig.text();
        for _ in 0..4000 {
            rig.act(&mut a, Action::Undo, &mut [&mut b]);
        }
        assert_eq!(rig.text(), SAMPLE, "seed {seed}");
        for _ in 0..4000 {
            rig.act(&mut a, Action::Redo, &mut [&mut b]);
        }
        assert_eq!(rig.text(), end, "seed {seed}");
    }
}

/// The multi-caret vectors (CodeMirror's results with several carets,
/// tools/native-frontend/multicaret_vectors.mjs): typed through the view,
/// every case gives what the core's typing at every caret gives (NF-R12),
/// text and selections. Where the core and CodeMirror differ, the core's
/// typing_vectors.rs lists the deliberate differences; here the native
/// path must add none of its own.
#[test]
fn multicaret_vectors_pass_through_the_view_as_the_core_types_them() {
    use ide_core::text::{Document, EditCommand, EditOptions, IndentUnit, Selection, SelectionSet};
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/desktop-web/tests/typing-vectors-multicaret.json");
    let vectors: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(vectors.len() > 1000);
    let settings = [
        ("default", "", EditOptions::default()),
        (
            "plain",
            "[editor]\nauto_indent = false\nauto_close_brackets = false\n",
            EditOptions::PLAIN,
        ),
        (
            "closeOnly",
            "[editor]\nauto_indent = false\nauto_close_brackets = true\n",
            EditOptions {
                auto_indent: false,
                auto_close: true,
                ..EditOptions::default()
            },
        ),
        (
            "tabs",
            "[editor]\ninsert_spaces = false\n",
            EditOptions {
                indent_unit: IndentUnit::Tab,
                ..EditOptions::default()
            },
        ),
    ];
    let (mut checked, mut as_codemirror) = (0, 0);
    for (name, toml, options) in settings {
        let mut rig = rig(&format!("multicaret-{name}"), "", toml);
        let mut view = View::new();
        for v in vectors.iter().filter(|v| v["options"] == name) {
            let text = v["text"].as_str().unwrap();
            rig.act(&mut view, Action::SelectAll, &mut []);
            rig.act(&mut view, Action::Paste(text.into()), &mut []);
            assert_eq!(rig.text(), text);
            let doc0 = Document::from_text(text);
            let at = |d: &Document, o: &serde_json::Value| {
                d.checked_utf16_offset_to_char(o.as_u64().unwrap() as usize)
                    .unwrap()
            };
            let ranges: Vec<(usize, usize)> = v["selections"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| (at(&doc0, &r[0]), at(&doc0, &r[1])))
                .collect();
            let main = v["main"].as_u64().unwrap() as usize;
            // The view: the main selection first.
            let order: Vec<usize> = std::iter::once(main)
                .chain((0..ranges.len()).filter(|i| *i != main))
                .collect();
            view.set_selections(
                order
                    .iter()
                    .map(|i| {
                        Sel::new(
                            doc::char_to_pos(&doc0, ranges[*i].0),
                            doc::char_to_pos(&doc0, ranges[*i].1),
                        )
                    })
                    .collect(),
            );
            let (action, command) = match v["command"].as_str().unwrap() {
                "newline" => (Action::Newline, EditCommand::Newline),
                "backspace" => (Action::Backspace, EditCommand::Backspace),
                t => (Action::Text(t.into()), EditCommand::Type(t.into())),
            };
            rig.act(&mut view, action, &mut []);
            // The core typing at every caret, directly.
            let sel = |r: (usize, usize)| Selection::new(r.0, r.1);
            let mut set = SelectionSet::new(
                sel(ranges[main]),
                order[1..].iter().map(|i| sel(ranges[*i])).collect(),
            );
            let mut expected = doc0;
            expected
                .execute_each_with(&mut set, command, options)
                .unwrap();
            assert_eq!(rig.text(), expected.text(), "{v}");
            let (ordered, _) = set.ordered();
            let mut want: Vec<(usize, usize)> =
                ordered.iter().map(|s| (s.anchor, s.head)).collect();
            let mut got = rig.chars(&view);
            want.sort_unstable();
            got.sort_unstable();
            assert_eq!(got, want, "{v}");
            if rig.text() == v["result"].as_str().unwrap() {
                as_codemirror += 1;
            }
            checked += 1;
        }
    }
    assert_eq!(checked, vectors.len());
    // Phase 3 found 1,548 of 1,650 equal to CodeMirror; the rest are the
    // differences listed on the limitations page.
    assert!(
        as_codemirror >= 1_548,
        "{as_codemirror} of {checked} as CodeMirror"
    );
}

#[test]
fn backspace_at_several_carets_deletes_a_whole_grapheme_at_each() {
    let mut rig = rig("graphemes", "e\u{301}\n👍🏽\n", "");
    let mut view = View::new();
    view.set_selections(vec![Sel::caret(Pos::new(0, 3)), Sel::caret(Pos::new(1, 8))]);
    rig.act(&mut view, Action::Backspace, &mut []);
    assert_eq!(rig.text(), "\n\n");
    assert_eq!(view.selections().len(), 2);
}

#[test]
fn several_carets_edit_as_one_transaction() {
    let mut rig = rig("multi", "aaa\nbbb\nccc\n", "");
    let mut view = View::new();
    let mut other = View::new();
    other.set_selections(vec![Sel::caret(Pos::new(2, 3))]);
    rig.act(&mut view, Action::AddCaret(true), &mut []);
    rig.act(&mut view, Action::AddCaret(true), &mut []);
    assert_eq!(view.selections().len(), 3);
    rig.act(&mut view, Action::Text("x".into()), &mut [&mut other]);
    rig.act(&mut view, Action::Text("y".into()), &mut [&mut other]);
    assert_eq!(rig.text(), "xyaaa\nxybbb\nxyccc\n");
    assert_eq!(view.selections().len(), 3);
    assert!(
        view.selections()
            .iter()
            .all(|s| s.head.byte == 2 && s.is_empty())
    );
    // The second view's caret stayed at the end of "ccc".
    assert_eq!(other.selections()[0].head, Pos::new(2, 5));
    rig.act(&mut view, Action::Backspace, &mut [&mut other]);
    assert_eq!(rig.text(), "xaaa\nxbbb\nxccc\n");
    rig.act(&mut view, Action::Undo, &mut [&mut other]);
    rig.act(&mut view, Action::Undo, &mut [&mut other]);
    assert_eq!(rig.text(), "aaa\nbbb\nccc\n");
    assert_eq!(other.selections()[0].head, Pos::new(2, 3));
}

#[test]
fn line_operations_go_through_the_core_as_one_undo_step() {
    use ide_editor_view::LineOp;
    let mut rig = rig("lines", "one\r\ntwo\r\nthree", "");
    let mut view = View::new();
    // Caret in "two", a second caret in "three": one block of two lines.
    view.set_selections(vec![Sel::caret(Pos::new(1, 1)), Sel::caret(Pos::new(2, 2))]);
    // The host tells the core about carets placed in the view.
    doc::push_selections(&mut rig.ide, rig.id, &view);
    rig.act(&mut view, Action::Lines(LineOp::Move(true)), &mut []);
    // The core keeps CRLF files as line feeds in memory (and writes them
    // back as CRLF); the operation sees the same text.
    assert_eq!(rig.text(), "two\nthree\none");
    let heads: Vec<_> = view.selections().iter().map(|s| s.head).collect();
    assert_eq!(heads, vec![Pos::new(0, 1), Pos::new(1, 2)]);
    rig.act(&mut view, Action::Lines(LineOp::Copy(false)), &mut []);
    assert_eq!(rig.text(), "two\nthree\ntwo\nthree\none");
    let heads: Vec<_> = view.selections().iter().map(|s| s.head).collect();
    assert_eq!(heads, vec![Pos::new(2, 1), Pos::new(3, 2)]);
    rig.act(&mut view, Action::Lines(LineOp::Delete), &mut []);
    assert_eq!(rig.text(), "two\nthree\none");
    // Each operation is one undo step, and undo brings the carets back.
    rig.act(&mut view, Action::Undo, &mut []);
    assert_eq!(rig.text(), "two\nthree\ntwo\nthree\none");
    rig.act(&mut view, Action::Undo, &mut []);
    rig.act(&mut view, Action::Undo, &mut []);
    assert_eq!(rig.text(), "one\ntwo\nthree");
    let heads: Vec<_> = view.selections().iter().map(|s| s.head).collect();
    assert_eq!(heads, vec![Pos::new(1, 1), Pos::new(2, 2)]);
}

#[test]
fn folds_follow_their_block_through_edits() {
    use ide_workbench::model::folding::{self, FoldCommand, Folding};
    let text = "fn a() {\n    one\n    two\n}\nfn b() {\n    three\n}\n";
    let mut rig = rig("folds", text, "");
    let mut view = View::new();
    let mut folding = Folding::default();
    folding.update(&mut rig.ide, rig.id, std::time::Instant::now());
    view.set_selections(vec![Sel::caret(Pos::new(1, 2))]);
    {
        let src = CoreSource {
            ide: &rig.ide,
            id: rig.id,
            cache: &rig.cache,
        };
        // The caret's block folds under its header; the caret moves out.
        folding.run(&mut view, &src, 4, FoldCommand::Fold);
    }
    assert_eq!(view.folds(), &[Range { start: 1, end: 3 }]);
    assert_eq!(view.selections()[0].head.line, 0);
    let rev = rig.ide.document(rig.id).unwrap().revision().0;
    let marks = folding::fold_offsets(&rig.ide, rig.id, view.folds());
    // A line added above and text typed at the end of the header: the
    // fold stays on its block.
    view.set_selections(vec![Sel::caret(Pos::new(0, 0))]);
    rig.act(&mut view, Action::Text("// x".into()), &mut []);
    rig.act(&mut view, Action::Newline, &mut []);
    let at_header_end = Sel::caret(Pos::new(1, 8));
    view.set_selections(vec![at_header_end]);
    doc::push_selections(&mut rig.ide, rig.id, &view);
    rig.act(&mut view, Action::Text(" ".into()), &mut []);
    assert!(rig.text().starts_with("// x\nfn a() { \n    one"));
    let mapped = folding::map_folds(&mut rig.ide, rig.id, rev, marks);
    assert_eq!(mapped, vec![2..4]);
    // Fold All folds every top-level block; Unfold All opens them.
    view.set_folds(mapped);
    folding.update(&mut rig.ide, rig.id, std::time::Instant::now());
    {
        let src = CoreSource {
            ide: &rig.ide,
            id: rig.id,
            cache: &rig.cache,
        };
        folding.run(&mut view, &src, 4, FoldCommand::FoldAll);
        assert_eq!(view.folds(), &[2..4, 6..7]);
        folding.run(&mut view, &src, 4, FoldCommand::UnfoldAll);
        assert!(view.folds().is_empty());
    }
    // A fold whose lines were deleted is dropped.
    let rev = rig.ide.document(rig.id).unwrap().revision().0;
    let marks = folding::fold_offsets(&rig.ide, rig.id, &[Range { start: 6, end: 7 }]);
    view.set_selections(vec![Sel::new(Pos::new(5, 0), Pos::new(7, 0))]);
    doc::push_selections(&mut rig.ide, rig.id, &view);
    rig.act(&mut view, Action::Backspace, &mut []);
    assert!(folding::map_folds(&mut rig.ide, rig.id, rev, marks).is_empty());
}

#[test]
fn templates_expand_and_tab_stops_follow_typing() {
    use ide_workbench::model::snippets::{self, Snippet};
    let settings = "[[template]]\nprefix = \"pair\"\nbody = \"(${1:a}, ${2:b}) $1$0\"\n";
    let mut rig = rig("templates", "x pair", settings);
    let mut view = View::new();
    rig.select(&mut view, 6, 6);
    let list = rig.ide.templates_for(rig.id);
    let t = snippets::live_template_at("x pair", &list).expect("the prefix before the caret");
    let index = t.index;
    let mut s = snippets::expand(&mut rig.ide, rig.id, &mut view, index, 2..6)
        .unwrap()
        .expect("a session with stops");
    assert_eq!(rig.text(), "x (a, b) a");
    // The first stop is selected in both places it appears.
    assert_eq!(rig.chars(&view), vec![(3, 4), (9, 10)]);
    // Typing replaces both; the stops grow with the text.
    rig.act(&mut view, Action::Text("one".into()), &mut []);
    assert_eq!(rig.text(), "x (one, b) one");
    assert!(s.follow(&mut rig.ide));
    let carets: Vec<usize> = rig.chars(&view).iter().map(|s| s.1).collect();
    assert!(s.holds(&rig.ide, &carets));
    assert_eq!(s.fields(&rig.ide), vec![3..6, 11..14, 8..9]);
    // Tab: the second stop.
    let (sels, exit) = s.step(&rig.ide, 1);
    assert!(!exit);
    doc::select_chars(&mut rig.ide, rig.id, &mut view, &sels);
    assert_eq!(rig.chars(&view), vec![(8, 9)]);
    // Shift+Tab goes back; Tab twice more reaches the exit.
    assert_eq!(s.step(&rig.ide, -1).0, vec![(3, 6), (11, 14)]);
    s.step(&rig.ide, 1);
    let (sels, exit) = s.step(&rig.ide, 1);
    assert!(exit);
    assert_eq!(sels, vec![(14, 14)]);
    // A caret moved away does not hold the session.
    assert!(!s.holds(&rig.ide, &[0]));
    // One undo step takes the whole expansion back.
    rig.act(&mut view, Action::Undo, &mut []);
    rig.act(&mut view, Action::Undo, &mut []);
    assert_eq!(rig.text(), "x pair");
    assert!(Snippet::from_core(&rig.ide, rig.id).is_none());
}

#[test]
fn surround_templates_wrap_the_selection() {
    use ide_workbench::model::snippets;
    let mut rig = rig("surround", "let v = value;", "");
    let mut view = View::new();
    rig.select(&mut view, 8, 13);
    let list = rig.ide.templates_for(rig.id);
    let paren = list.iter().find(|t| t.surround && t.prefix == "(").unwrap();
    let index = paren.index;
    let s = snippets::expand(&mut rig.ide, rig.id, &mut view, index, 8..13).unwrap();
    assert_eq!(rig.text(), "let v = (value);");
    // No stops but the exit: no session; the caret is after the wrap.
    assert!(s.is_none());
    assert_eq!(rig.chars(&view), vec![(15, 15)]);
}

#[test]
fn caret_affinity_survives_undo_redo_and_edits_made_elsewhere() {
    let mut rig = rig("affinity", "abcdef\nghij\n", "");
    let mut view = View::new();
    let mut affinity = doc::Affinity::default();
    // An upstream caret (the end of a wrapped row) after "abc".
    let up = |at: Pos| Sel {
        anchor: at,
        head: at,
        upstream: true,
    };
    view.set_selections(vec![up(Pos::new(0, 3))]);
    doc::push_selections(&mut rig.ide, rig.id, &view);
    affinity.note(&rig.ide, rig.id, &view);
    // Typing moves the caret on (no affinity), undo brings the caret
    // back to where it was, with its affinity.
    rig.act(&mut view, Action::Text("X".into()), &mut []);
    assert!(!view.selections()[0].upstream);
    affinity.note(&rig.ide, rig.id, &view);
    let before = doc::affinity_of(&view);
    rig.act(&mut view, Action::Undo, &mut []);
    affinity.restore(&rig.ide, rig.id, &mut view, &before, false);
    assert_eq!(view.selections()[0].head, Pos::new(0, 3));
    assert!(view.selections()[0].upstream, "affinity back after undo");
    let before = doc::affinity_of(&view);
    rig.act(&mut view, Action::Redo, &mut []);
    affinity.restore(&rig.ide, rig.id, &mut view, &before, false);
    assert!(!view.selections()[0].upstream);
    let before = doc::affinity_of(&view);
    rig.act(&mut view, Action::Undo, &mut []);
    affinity.restore(&rig.ide, rig.id, &mut view, &before, false);
    assert!(view.selections()[0].upstream, "and after undo again");

    // An edit through another view, above the caret: the caret is carried
    // along with its affinity.
    let mut other = View::new();
    other.set_selections(vec![Sel::caret(Pos::new(0, 0))]);
    let base = rig.ide.document(rig.id).unwrap().revision().0;
    let offsets = doc::sel_offsets(&rig.ide, rig.id, &view);
    rig.act(&mut other, Action::Text("new\n".into()), &mut []);
    doc::rebase_selections(&mut rig.ide, rig.id, base, offsets, &mut view);
    assert_eq!(view.selections()[0].head, Pos::new(1, 3));
    assert!(view.selections()[0].upstream, "carried with the edit");
}

/// Several carets against the core with undo and redo (NF-013): random
/// edits at several carets, then undo to the start and redo to the end.
/// Undo brings back the original text and the carets the first edit was
/// made with; redo brings back the final text and carets; every step in
/// between changes the text and leaves the view's carets inside it.
#[test]
fn several_carets_undo_and_redo_through_the_core() {
    use ide_editor_view::LineOp;
    let texts = ["a", "(", "\"", "}", "é", "😀", "xy", " "];
    for seed in 1..=8u64 {
        let mut rig = rig(&format!("undo-{seed}"), SAMPLE, "");
        let mut rng = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D));
        let mut view = View::new();
        view.set_size(700.0, 320.0);
        let original = rig.text();
        // Carets on three lines.
        view.set_selections(vec![
            Sel::caret(Pos::new(0, 3)),
            Sel::caret(Pos::new(4, 4)),
            Sel::caret(Pos::new(5, 1)),
        ]);
        doc::push_selections(&mut rig.ide, rig.id, &view);
        let mut first: Option<Vec<(usize, usize)>> = None;
        let mut last = Vec::new();
        for step in 0..120 {
            // Sometimes move the carets or add one first.
            match rng.below(6) {
                0 => rig.act(&mut view, Action::Move(Motion::Left, false), &mut []),
                1 => rig.act(&mut view, Action::Move(Motion::Down, false), &mut []),
                2 => rig.act(&mut view, Action::AddCaret(rng.below(2) == 0), &mut []),
                _ => {}
            }
            let action = match rng.below(9) {
                0..=3 => Action::Text(texts[rng.below(texts.len() as u64) as usize].into()),
                4 => Action::Newline,
                5 => Action::Backspace,
                6 => Action::Delete,
                7 => Action::Tab,
                _ => Action::Lines(
                    [LineOp::Move(true), LineOp::Copy(false), LineOp::Delete]
                        [rng.below(3) as usize],
                ),
            };
            let sels = rig.chars(&view);
            let before = rig.text();
            rig.act(&mut view, action.clone(), &mut []);
            if rig.text() != before {
                first.get_or_insert(sels);
                last = rig.chars(&view);
            }
            assert!(
                !view.selections().is_empty(),
                "seed {seed} step {step} {action:?}"
            );
        }
        let Some(first) = first else { continue };
        let fin = rig.text();
        // Undo to the start. (A step can leave the text as it was: moving
        // a line past an identical one is still an edit.)
        let can = |rig: &Rig, undo: bool| {
            let t = &rig.ide.document(rig.id).unwrap().text;
            if undo { t.can_undo() } else { t.can_redo() }
        };
        let mut undos = 0;
        while can(&rig, true) {
            rig.act(&mut view, Action::Undo, &mut []);
            undos += 1;
            assert!(undos <= 1000, "seed {seed}: undo never ends");
        }
        assert_eq!(rig.text(), original, "seed {seed}: undo to the start");
        assert_eq!(
            rig.chars(&view),
            first,
            "seed {seed}: the first edit's carets"
        );
        // Redo to the end, the same number of steps, the carets always
        // inside the text.
        let mut redos = 0;
        while can(&rig, false) {
            rig.act(&mut view, Action::Redo, &mut []);
            redos += 1;
            let t = &rig.ide.document(rig.id).unwrap().text;
            for s in view.selections() {
                assert!(doc::pos_to_char(t, s.head) <= t.len_chars());
            }
        }
        assert_eq!(redos, undos, "seed {seed}");
        assert_eq!(rig.text(), fin, "seed {seed}: redo to the end");
        assert_eq!(
            rig.chars(&view),
            last,
            "seed {seed}: the last edit's carets"
        );
    }
}

#[test]
fn brackets_match_around_the_caret_and_skip_strings() {
    use ide_workbench::model::brackets::{BracketMatch, at_caret};
    let text = "f(a[1], \")\") {\n  g(]\n}\n";
    let mut rig = rig_file("brackets", "lib.rs", text, "");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while rig.ide.syntax_spans(rig.id, 0..1).is_empty() && std::time::Instant::now() < until {
        rig.ide.poll(std::time::Instant::now());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let m = |caret: usize| at_caret(&rig.ide, rig.id, caret);
    let at = |at: usize, other: Option<usize>| Some(BracketMatch { at, other });
    // Before "(": the one after the caret, matched past the ")" in a string.
    assert_eq!(m(1), at(1, Some(11)));
    // After "(" (nothing after the caret that is a bracket): the one before.
    assert_eq!(m(2), at(1, Some(11)));
    // After the closing ")": backwards.
    assert_eq!(m(12), at(11, Some(1)));
    // "[" and "]".
    assert_eq!(m(3), at(3, Some(5)));
    // "{" spans lines; "(" before a "]" has a wrong partner.
    assert_eq!(m(13), at(13, Some(21)));
    assert_eq!(m(18), at(18, None));
    // Inside the string: no bracket.
    assert_eq!(m(9), None);
    assert_eq!(m(0), None);
}

/// NF-018 regression: bracket matching reads only the syntax it needs: a
/// caret next to no bracket asks the core for none. (Rainbow brackets
/// read no syntax since EM-005B: the core's provider scans the text.)
#[test]
fn bracket_syntax_requests_stay_near_the_caret() {
    use ide_workbench::model::brackets::at_caret;
    let line = "let s = \"(\"; // (\n";
    let text = line.repeat(40_000);
    let wait = |rig: &mut Rig| {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(600);
        while std::time::Instant::now() < until {
            rig.ide.poll(std::time::Instant::now());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    // A caret on `l` of line 30,000: no bracket beside it.
    let mut rig = rig_file("bracket-syntax", "lib.rs", &text, "");
    let caret = 30_000 * line.chars().count();
    for _ in 0..5 {
        assert_eq!(at_caret(&rig.ide, rig.id, caret), None);
        wait(&mut rig);
    }
    assert!(
        rig.ide.syntax_spans(rig.id, 30_000..30_001).is_empty(),
        "a caret beside no bracket asked for the syntax around it"
    );
}

/// P4-023 large-document mode: indented blocks do not fold (Fold All
/// would scan the whole text); the same text in a small file folds.
#[test]
fn large_documents_fold_no_indented_blocks() {
    use ide_workbench::model::folding::{FoldCommand, Folding};
    let block = "fn a() {\n    one\n}\n";
    let lines = ide_core::text::LARGE_DOCUMENT_LINES / 3 + 1;
    let mut rig = rig("large", &block.repeat(lines), "");
    assert!(rig.ide.document(rig.id).unwrap().is_large());
    let mut view = View::new();
    let mut folding = Folding::default();
    folding.update(&mut rig.ide, rig.id, std::time::Instant::now());
    let src = CoreSource {
        ide: &rig.ide,
        id: rig.id,
        cache: &rig.cache,
    };
    assert!(!folding.can_fold(&src, 0, 4));
    folding.run(&mut view, &src, 4, FoldCommand::FoldAll);
    assert!(view.folds().is_empty());
    let small = rig_small_fold();
    assert!(small, "the same block folds in a small file");
}

fn rig_small_fold() -> bool {
    use ide_workbench::model::folding::Folding;
    let mut rig = rig("small", "fn a() {\n    one\n}\n", "");
    let mut folding = Folding::default();
    folding.update(&mut rig.ide, rig.id, std::time::Instant::now());
    let src = CoreSource {
        ide: &rig.ide,
        id: rig.id,
        cache: &rig.cache,
    };
    folding.can_fold(&src, 0, 4)
}

/// P4-023 split-view property: two views of one document, driven at
/// random, share one history and keep their own selections and scroll.
/// After every step the revision has not gone back and moved on whenever
/// the text changed; a move in one view leaves the other view's selections
/// and scroll exactly as they were; an undo in either view (of an edit made
/// in either) gives a text the document held before, and redo there brings
/// the edit back.
#[test]
fn split_views_share_one_history_and_keep_their_own_selections_and_scroll() {
    use std::collections::HashSet;
    for seed in 1..=6u64 {
        let mut rig = rig(&format!("split-{seed}"), SAMPLE, "");
        let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03));
        let (mut a, mut b) = (View::new(), View::new());
        a.set_size(700.0, 120.0);
        b.set_size(500.0, 80.0);
        b.set_wrap(true);
        let mut seen: HashSet<String> = HashSet::from([SAMPLE.to_owned()]);
        let rev = |rig: &Rig| rig.ide.document(rig.id).unwrap().revision().0;
        let (mut undos, mut cross) = (0, 0);
        for step in 0..1200 {
            let action = random_action(&mut rng);
            let in_b = rng.below(3) == 0;
            let (before_text, before_rev) = (rig.text(), rev(&rig));
            let other_before = if in_b {
                (a.selections().to_vec(), a.top_line())
            } else {
                (b.selections().to_vec(), b.top_line())
            };
            if in_b {
                rig.act(&mut b, action.clone(), &mut [&mut a]);
            } else {
                rig.act(&mut a, action.clone(), &mut [&mut b]);
            }
            let (after_text, after_rev) = (rig.text(), rev(&rig));
            assert!(after_rev >= before_rev, "seed {seed} step {step}");
            if after_text != before_text {
                assert!(after_rev > before_rev, "seed {seed} step {step} {action:?}");
                seen.insert(after_text.clone());
                // Undo it from either view: shared history.
                if rng.below(4) == 0 {
                    let undo_in_b = rng.below(2) == 0;
                    cross += usize::from(undo_in_b != in_b);
                    let (u, o) = if undo_in_b {
                        (&mut b, &mut a)
                    } else {
                        (&mut a, &mut b)
                    };
                    rig.act(u, Action::Undo, &mut [&mut *o]);
                    let undone = rig.text();
                    assert_ne!(
                        undone, after_text,
                        "seed {seed} step {step}: undo did nothing"
                    );
                    assert!(
                        seen.contains(&undone),
                        "seed {seed} step {step}: undo gave a text never held"
                    );
                    rig.act(u, Action::Redo, &mut [&mut *o]);
                    assert_eq!(rig.text(), after_text, "seed {seed} step {step}: redo");
                    undos += 1;
                }
            } else if matches!(action, Action::Move(..)) {
                let other_now = if in_b {
                    (a.selections().to_vec(), a.top_line())
                } else {
                    (b.selections().to_vec(), b.top_line())
                };
                assert_eq!(
                    other_now, other_before,
                    "seed {seed} step {step}: a move changed the other view"
                );
            }
        }
        assert!(
            undos > 20 && cross > 5,
            "seed {seed}: {undos} undos, {cross} across views"
        );
    }
}
