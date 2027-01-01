//! B2 and B7: long lines, and the architectural checks for folding, inlay
//! hints, inline completion, soft wrap. These are not full features.

use ide_editor_view::testing::Lines;
use ide_editor_view::{
    Action, Colors, Inlay, Intent, LineDeco, Motion, Pos, Scene, Sel, Shared, Source, Style, View,
};

fn setup(text: &str) -> (Lines, Shared, View) {
    (
        Lines::new(text),
        Shared::new(Style::new(15.0), Colors::default()),
        View::new(),
    )
}

/// A document that counts what is read from it.
struct Counting<'a>(&'a Lines, std::cell::Cell<usize>);
impl Source for Counting<'_> {
    fn revision(&self) -> u64 {
        self.0.revision()
    }
    fn len_lines(&self) -> usize {
        self.0.len_lines()
    }
    fn line_len(&self, line: usize) -> usize {
        self.0.line_len(line)
    }
    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        self.0.floor_boundary(line, byte)
    }
    fn read(&self, line: usize, range: std::ops::Range<usize>, out: &mut String) {
        self.1.set(self.1.get() + range.len());
        self.0.read(line, range, out);
    }
    fn decorate(&self, line: usize, range: std::ops::Range<usize>, out: &mut LineDeco) {
        self.0.decorate(line, range, out);
    }
    // Whole-line scans (direction, tab columns) borrow the text and copy
    // nothing; they are not reads. The core's source does the same.
    fn scan(
        &self,
        line: usize,
        range: std::ops::Range<usize>,
        f: &mut dyn FnMut(usize, &str) -> bool,
    ) {
        self.0.scan(line, range, f);
    }
}

#[test]
fn a_very_long_line_is_read_and_laid_out_in_bounded_pieces() {
    let long = "abcdefghi ".repeat(10_000);
    let (lines, mut sh, mut view) = setup(&format!("first\n{long}\nlast"));
    let src = Counting(&lines, std::cell::Cell::new(0));
    view.set_size(900.0, 300.0);
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    // 100,000 bytes in the line; a frame reads a screen of it.
    assert!(src.1.get() < 8_000, "read {} bytes", src.1.get());
    assert!(scene.glyphs.len() < 400);
    // Jump to the end of the line: still bounded, and the caret is there.
    view.set_selections(vec![Sel::caret(Pos::new(1, 0))]);
    src.1.set(0);
    view.act(&mut sh, &src, Action::Move(Motion::LineEnd, false));
    view.paint(&mut sh, &src, &mut scene);
    assert_eq!(view.selections()[0].head, Pos::new(1, 100_000));
    assert!(src.1.get() < 16_000, "read {} bytes", src.1.get());
    assert_eq!(scene.carets.len(), 1);
    assert!(scene.carets[0].x > 0.0 && scene.carets[0].x < 900.0);
    // Walking left crosses piece borders one character at a time.
    for want in (99_990..100_000).rev() {
        view.act(&mut sh, &src, Action::Move(Motion::Left, false));
        assert_eq!(view.selections()[0].head.byte, want);
    }
    for _ in 0..3000 {
        view.act(&mut sh, &src, Action::Move(Motion::Left, false));
    }
    assert_eq!(view.selections()[0].head.byte, 96_990);
    // Wrapped, the same line is many rows; a click lands where it should.
    view.set_wrap(true);
    view.set_selections(vec![Sel::caret(Pos::new(1, 50_000))]);
    view.reveal(&mut sh, &src);
    view.paint(&mut sh, &src, &mut scene);
    let caret = scene.carets[0];
    view.act(
        &mut sh,
        &src,
        Action::Press {
            x: caret.x + 1.0,
            y: caret.y + 3.0,
            extend: false,
            add: false,
            clicks: 1,
        },
    );
    assert_eq!(view.selections()[0].head, Pos::new(1, 50_000));
    // The cache stays within its bound however far we go.
    for _ in 0..200 {
        view.act(&mut sh, &src, Action::Move(Motion::PageDown, false));
        view.paint(&mut sh, &src, &mut scene);
    }
    assert!(
        sh.cached() <= sh.capacity + 64,
        "{} pieces cached",
        sh.cached()
    );
}

#[test]
fn folded_lines_are_skipped_by_painting_and_motion() {
    let (src, mut sh, mut view) = setup("a {\n  b\n  c\n}\ne");
    view.set_folds(std::iter::once(1..3).collect());
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    let tree = view.a11y(&mut sh, &src);
    assert_eq!(
        tree.runs.iter().map(|l| l.line).collect::<Vec<_>>(),
        [0, 3, 4]
    );
    // Assistive technology gets document text, not the fold marker.
    assert_eq!(tree.runs[0].text, "a {");
    view.act(&mut sh, &src, Action::Move(Motion::Down, false));
    assert_eq!(view.selections()[0].head.line, 3);
    view.act(&mut sh, &src, Action::Move(Motion::Up, false));
    view.act(&mut sh, &src, Action::Move(Motion::LineEnd, false));
    view.act(&mut sh, &src, Action::Move(Motion::Right, false));
    assert_eq!(view.selections()[0].head, Pos::new(3, 0));
    // A caret inside a new fold moves out of it; unfolding shows all lines.
    view.set_selections(vec![Sel::caret(Pos::new(2, 1))]);
    view.set_folds(std::iter::once(1..3).collect());
    assert_eq!(view.selections()[0].head.line, 0);
    view.set_folds(Vec::new());
    view.paint(&mut sh, &src, &mut scene);
    assert_eq!(view.a11y(&mut sh, &src).runs.len(), 5);
}

#[test]
fn inlay_hints_are_drawn_but_are_not_positions() {
    let (mut src, mut sh, mut view) = setup("let x = 1;");
    let hint = Inlay {
        at: 5,
        text: ": i32".into(),
        color: [9, 9, 9, 255],
        caret_before: false,
        underline: false,
        background: None,
        swatch: None,
    };
    src.deco.push((
        0,
        LineDeco {
            inlays: vec![hint],
            ..Default::default()
        },
    ));
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    // Drawn, but assistive technology reads the document (NF-005).
    assert_eq!(view.a11y(&mut sh, &src).runs[0].text, "let x = 1;");
    assert!(scene.glyphs.iter().any(|g| g.color == [9, 9, 9, 255]));
    // The hint is crossed in one step and is never entered.
    let mut xs = Vec::new();
    for _ in 0..7 {
        view.act(&mut sh, &src, Action::Move(Motion::Right, false));
        view.paint(&mut sh, &src, &mut scene);
        xs.push((view.selections()[0].head.byte, scene.carets[0].x));
    }
    assert_eq!(
        xs.iter().map(|x| x.0).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5, 6, 7]
    );
    let step = xs[1].1 - xs[0].1;
    assert!(
        (xs[5].1 - xs[4].1 - step * 6.0).abs() < 1.5,
        "one character and the five of the hint: {xs:?}"
    );
    // A click in the middle of the hint lands on a document position.
    view.act(
        &mut sh,
        &src,
        Action::Press {
            x: xs[4].1 + step * 2.0,
            y: 5.0,
            extend: false,
            add: false,
            clicks: 1,
        },
    );
    assert_eq!(view.selections()[0].head.byte, 5);
}

#[test]
fn inline_completion_is_shown_after_the_caret_and_accepted_as_one_edit() {
    let (src, mut sh, mut view) = setup("fn a() {}");
    view.set_selections(vec![Sel::caret(Pos::new(0, 9))]);
    view.set_ghost(Some(" // done\nsecond line".into()));
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    // Shown after the caret; not document text, so not read (NF-005).
    assert_eq!(view.a11y(&mut sh, &src).runs[0].text, "fn a() {}");
    assert!(scene.glyphs.len() > "fn a() {}".len());
    // The caret stays before the suggestion.
    let before = scene.carets[0].x;
    view.set_ghost(None);
    view.paint(&mut sh, &src, &mut scene);
    assert_eq!(scene.carets[0].x, before);
    view.set_ghost(Some(" // done".into()));
    assert_eq!(
        view.act(&mut sh, &src, Action::AcceptGhost),
        Some(Intent::Paste(" // done".into()))
    );
    assert_eq!(view.ghost(), None);
    // Typing something else drops it.
    view.set_ghost(Some("x".into()));
    assert_eq!(
        view.act(&mut sh, &src, Action::Text("y".into())),
        Some(Intent::Type("y".into()))
    );
    assert_eq!(view.ghost(), None);
}

#[test]
fn soft_wrap_breaks_rows_and_keeps_both_ends_of_a_row_reachable() {
    let (src, mut sh, mut view) = setup(&format!("{}\nnext", "word ".repeat(60)));
    view.set_size(400.0, 600.0);
    view.set_wrap(true);
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    let row = sh.style.row_h;
    // Line 2 starts several rows down.
    let ys: Vec<f32> = scene.glyphs.iter().map(|g| g.y).collect();
    let rows = (ys.iter().fold(0.0f32, |a, b| a.max(*b)) / row) as usize;
    assert!(rows >= 5, "{rows} rows");
    // Down stays in the first line; End is the end of the row, drawn on it.
    view.act(&mut sh, &src, Action::Move(Motion::Down, false));
    assert_eq!(view.selections()[0].head.line, 0);
    assert!(view.selections()[0].head.byte > 10);
    view.act(&mut sh, &src, Action::Move(Motion::LineEnd, false));
    view.paint(&mut sh, &src, &mut scene);
    let end = (view.selections()[0], scene.carets[0]);
    assert!(
        end.1.y >= row && end.1.y < 2.0 * row && end.1.x > 200.0,
        "{end:?}"
    );
    view.act(&mut sh, &src, Action::Move(Motion::LineStart, false));
    view.paint(&mut sh, &src, &mut scene);
    let start = (view.selections()[0], scene.carets[0]);
    assert!(
        start.1.y >= row && start.1.y < 2.0 * row && start.1.x < 100.0,
        "{start:?}"
    );
    assert!(start.0.head.byte < end.0.head.byte);
    // Without wrap the same text is one row and scrolls sideways.
    view.set_wrap(false);
    view.act(&mut sh, &src, Action::Move(Motion::LineEnd, false));
    view.paint(&mut sh, &src, &mut scene);
    assert_eq!(view.selections()[0].head, Pos::new(0, 300));
    assert!(scene.carets[0].x < 400.0 && scene.carets[0].y < row);
}

#[test]
fn an_edit_lays_out_only_the_lines_it_changed() {
    let text = (0..200)
        .map(|i| format!("line number {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (mut src, mut sh, mut view) = setup(&text);
    view.set_size(900.0, 600.0);
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    let shown = view.stats.lines;
    assert!(shown > 20);
    view.paint(&mut sh, &src, &mut scene);
    assert_eq!(view.stats.built, 0);
    src.apply(&[ide_editor_view::Change {
        start: Pos::new(3, 0),
        end: Pos::new(3, 0),
        text: "x".into(),
    }]);
    view.paint(&mut sh, &src, &mut scene);
    assert_eq!(view.stats.built, 1);
    // A second view of the same document reuses the same layouts.
    let mut other = View::new();
    other.set_size(900.0, 600.0);
    other.paint(&mut sh, &src, &mut scene);
    assert_eq!(other.stats.built, 0);
}

/// A document with application decorations (NF-003): tinted ranges, wavy
/// and struck-through text, a line tint and gutter marks.
struct Marked(Lines);
const TINT: [u8; 4] = [1, 2, 3, 255];
const WAVE: [u8; 4] = [4, 5, 6, 255];
const STRIKE: [u8; 4] = [7, 8, 9, 255];
const LINE: [u8; 4] = [10, 11, 12, 255];
const DOT: [u8; 4] = [13, 14, 15, 255];
impl Source for Marked {
    fn revision(&self) -> u64 {
        self.0.revision()
    }
    fn len_lines(&self) -> usize {
        self.0.len_lines()
    }
    fn line_len(&self, line: usize) -> usize {
        self.0.line_len(line)
    }
    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        self.0.floor_boundary(line, byte)
    }
    fn read(&self, line: usize, range: std::ops::Range<usize>, out: &mut String) {
        self.0.read(line, range, out);
    }
    fn decorate(&self, line: usize, _: std::ops::Range<usize>, out: &mut LineDeco) {
        if line == 0 {
            out.backgrounds.push((0..5, TINT));
            out.squiggles.push((6..11, WAVE));
        }
        if line == 1 {
            out.strikes.push((0..6, STRIKE));
        }
    }
    fn marks(&self, line: usize, out: &mut ide_editor_view::LineMarks) {
        if line == 1 {
            out.background = Some(LINE);
            out.gutter.push(ide_editor_view::Mark {
                shape: ide_editor_view::MarkShape::Dot,
                color: DOT,
                column: 0,
            });
        }
    }
}

#[test]
fn application_decorations_and_gutter_marks_are_drawn() {
    let src = Marked(Lines::new("hello world\nsecond\nthird"));
    let (_, mut sh, mut view) = setup("");
    view.set_size(600.0, 200.0);
    view.set_mark_columns(2);
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    let row_h = sh.style.row_h;
    let gutter = view.gutter_width();
    let of = |list: &[ide_editor_view::Rect], c: [u8; 4]| -> Vec<ide_editor_view::Rect> {
        list.iter().filter(|r| r.color == c).copied().collect()
    };
    // The tint is behind the text of "hello", on the first row.
    let tint = of(&scene.below, TINT);
    assert_eq!(tint.len(), 1);
    assert!(tint[0].x >= gutter && tint[0].y < row_h && tint[0].w > sh.char_w * 4.0);
    // The wave is a run of dashes at two heights under "world".
    let wave = of(&scene.above, WAVE);
    assert!(wave.len() > 3);
    let heights: std::collections::BTreeSet<i32> = wave.iter().map(|r| r.y as i32).collect();
    assert_eq!(heights.len(), 2);
    assert!(wave.iter().all(|r| r.x > tint[0].x + tint[0].w));
    // The strike is through the middle of the second row.
    let strike = of(&scene.above, STRIKE);
    assert_eq!(strike.len(), 1);
    assert!(strike[0].y > row_h + row_h * 0.3 && strike[0].y < row_h * 2.0 - row_h * 0.3);
    // The line tint spans the view; the dot sits in the gutter's first
    // column, left of the line number.
    let line = of(&scene.below, LINE);
    assert_eq!(line.len(), 1);
    assert_eq!(line[0].w, 600.0);
    let dot = of(&scene.above, DOT);
    assert!(dot.len() > 3);
    assert!(
        dot.iter()
            .all(|r| r.x + r.w <= sh.char_w * 2.0 && r.y > row_h && r.y < row_h * 2.0)
    );
    // Pointer queries: the gutter is not text; a point finds its position.
    assert_eq!(view.line_at(row_h * 1.5), Some(1));
    let char_w = sh.char_w;
    let at = view
        .pos_at(&mut sh, &src, gutter + char_w * 3.0, row_h * 0.5)
        .unwrap();
    assert_eq!(at.line, 0);
    assert!(at.byte >= 1 && at.byte <= 4, "{at:?}");
    let (x, y, _) = view.point_of(&mut sh, &src, Pos::new(2, 0)).unwrap();
    assert!(x >= gutter && (y - row_h * 2.0).abs() < 1.0);
}

/// Colours split a shaped run into several glyph runs; each glyph is still
/// drawn once, where the uncoloured line draws it (a regression found in
/// the application's window: coloured lines were drawn several times).
#[test]
fn coloured_spans_draw_each_glyph_once() {
    let text = "fn main() { let s = \"שלום\"; }";
    let plain = Lines::new(text);
    let mut coloured = Lines::new(text);
    let mut deco = LineDeco::default();
    for (i, r) in [(0..2), (3..7), (12..15), (20..30)].into_iter().enumerate() {
        deco.spans
            .push((r, [0x40 + i as u8 * 0x30, 0x80, 0x80, 0xff]));
    }
    coloured.deco.push((0, deco));
    let place = |src: &Lines| {
        let (_, mut sh, mut view) = setup("");
        view.set_size(900.0, 100.0);
        let mut scene = Scene::default();
        view.paint(&mut sh, src, &mut scene);
        let mut xs: Vec<(i32, i32)> = scene
            .glyphs
            .iter()
            .filter(|g| g.x > view.gutter_width())
            .map(|g| (g.x as i32, g.w as i32))
            .collect();
        xs.sort_unstable();
        xs
    };
    assert_eq!(place(&coloured), place(&plain));
}

/// What is drawn behind a range that ends with a tab, such as a selection,
/// reaches as far as the text after it (found in a screenshot of Rainbow
/// Indents).
#[test]
fn a_range_that_ends_with_a_tab_is_as_wide_as_the_tab() {
    let (src, mut sh, mut view) = setup("\t\tx\n        x");
    view.set_size(600.0, 200.0);
    let mut wide = |line: usize, end: usize| {
        view.set_selections(vec![Sel {
            anchor: Pos::new(line, 0),
            head: Pos::new(line, end),
            ..Sel::caret(Pos::new(line, 0))
        }]);
        let mut scene = Scene::default();
        view.paint(&mut sh, &src, &mut scene);
        let color = Colors::default().selection;
        let drawn = scene.below.iter().filter(|r| r.color == color);
        drawn.map(|r| r.w.round() as i32).collect::<Vec<_>>()
    };
    let spaces = wide(1, 8);
    assert_eq!(spaces.len(), 1);
    assert_eq!(wide(0, 2), spaces);
}

#[test]
fn assistive_technology_gets_document_text_around_inlays_and_tabs() {
    let (mut src, mut sh, mut view) = setup("\tlet x = 1;\nnext");
    let mut deco = LineDeco::default();
    deco.inlays.push(Inlay {
        at: 5,
        text: ": i32".into(),
        color: [128, 128, 128, 255],
        caret_before: false,
        underline: false,
        background: None,
        swatch: None,
    });
    src.deco.push((0, deco));
    view.set_size(600.0, 200.0);
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    let tree = view.a11y(&mut sh, &src);
    let run = &tree.runs[0];
    // Document text only: the tab, no hint.
    assert_eq!(run.text, "\tlet x = 1;");
    assert_eq!(run.char_lengths.len(), run.text.chars().count());
    // Every character is placed, left to right, the tab wider than a
    // letter and the hint's width before `x`.
    assert_eq!(run.char_positions.len(), run.char_lengths.len());
    assert!(run.char_positions.windows(2).all(|w| w[0] < w[1]));
    assert!(
        run.char_widths[0] > run.char_widths[1] * 2.0,
        "{:?}",
        run.char_widths
    );
    let gap = run.char_positions[5] - (run.char_positions[4] + run.char_widths[4]);
    assert!(
        gap > run.char_widths[1] * 3.0,
        "the hint (before `x`) is not between: {gap}"
    );
    // Positions are document bytes.
    assert_eq!(View::a11y_position(run, 6), Pos::new(0, 6));
    // Word starts: the tab is its own word, then `let`, `x`, `=`, `1`, `;`.
    assert_eq!(run.word_starts, [1, 5, 7, 9, 10]);
}

/// NF-006: dragging selected text moves it (or copies it), as one edit
/// that leaves the dropped text selected; a press inside the selection that
/// does not move places the caret; dropping onto itself changes nothing.
#[test]
fn selected_text_is_dragged_and_dropped() {
    let (src, mut sh, mut view) = setup("one two three\n");
    view.set_size(600.0, 200.0);
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    let at = |view: &mut View, sh: &mut Shared, byte: usize| {
        let (x, y, h) = view.point_of(sh, &src, Pos::new(0, byte)).unwrap();
        (x + 1.0, y + h / 2.0)
    };
    let press = |view: &mut View, sh: &mut Shared, (x, y): (f32, f32)| {
        view.act(
            sh,
            &src,
            Action::Press {
                x,
                y,
                extend: false,
                add: false,
                clicks: 1,
            },
        )
    };
    // Select "two" (bytes 4..7).
    view.set_selections(vec![Sel::new(Pos::new(0, 4), Pos::new(0, 7))]);
    view.paint(&mut sh, &src, &mut scene);
    // Press inside, release without moving: a caret where pressed.
    let inside = at(&mut view, &mut sh, 5);
    assert!(press(&mut view, &mut sh, inside).is_none());
    assert!(
        view.act(&mut sh, &src, Action::Release { copy: false })
            .is_none()
    );
    assert_eq!(view.selections(), &[Sel::caret(Pos::new(0, 5))]);
    // Drag "two" after "three": moved.
    view.set_selections(vec![Sel::new(Pos::new(0, 4), Pos::new(0, 7))]);
    view.paint(&mut sh, &src, &mut scene);
    press(&mut view, &mut sh, inside);
    let end = at(&mut view, &mut sh, 13);
    view.act(&mut sh, &src, Action::Drag { x: end.0, y: end.1 });
    assert_eq!(view.drop_target(), Some(Pos::new(0, 13)));
    view.paint(&mut sh, &src, &mut scene);
    assert!(!scene.above.is_empty(), "the drop point is drawn");
    let Some(Intent::Drop { changes, select }) =
        view.act(&mut sh, &src, Action::Release { copy: false })
    else {
        panic!("a drop");
    };
    assert_eq!(changes.len(), 2);
    assert_eq!(
        (changes[0].start, changes[0].end, changes[0].text.as_str()),
        (Pos::new(0, 4), Pos::new(0, 7), "")
    );
    assert_eq!(
        (changes[1].start, changes[1].text.as_str()),
        (Pos::new(0, 13), "two")
    );
    assert_eq!(select, 1);
    assert_eq!(view.drop_target(), None);
    // With copy held, the text is inserted only.
    view.set_selections(vec![Sel::new(Pos::new(0, 4), Pos::new(0, 7))]);
    press(&mut view, &mut sh, inside);
    let start = at(&mut view, &mut sh, 0);
    view.act(
        &mut sh,
        &src,
        Action::Drag {
            x: start.0 - 1.0,
            y: start.1,
        },
    );
    let Some(Intent::Drop { changes, select }) =
        view.act(&mut sh, &src, Action::Release { copy: true })
    else {
        panic!("a copy");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(
        (changes[0].start, changes[0].text.as_str()),
        (Pos::new(0, 0), "two")
    );
    assert_eq!(select, 0);
    // Dropped onto itself: nothing.
    view.set_selections(vec![Sel::new(Pos::new(0, 4), Pos::new(0, 7))]);
    press(&mut view, &mut sh, inside);
    let six = at(&mut view, &mut sh, 6);
    view.act(&mut sh, &src, Action::Drag { x: six.0, y: six.1 });
    assert!(
        view.act(&mut sh, &src, Action::Release { copy: false })
            .is_none()
    );
}

#[test]
fn sticky_scroll_pins_the_enclosing_headers_and_goes_to_them() {
    let mut text = String::from("mod m {\n    fn f() {\n");
    for i in 0..60 {
        text.push_str(&format!("        let v{i} = {i};\n"));
    }
    text.push_str("    }\n}\n");
    let (src, mut sh, mut view) = setup(&text);
    view.set_size(800.0, 400.0);
    view.set_sticky(true);
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    assert!(
        view.sticky_lines().is_empty(),
        "nothing above the first line"
    );
    view.scroll_to_line(30);
    view.paint(&mut sh, &src, &mut scene);
    assert_eq!(view.sticky_lines(), &[0, 1]);
    // Nothing of the text drawn under the headers but the headers.
    let row_h = sh.style.row_h;
    let under: Vec<_> = scene
        .glyphs
        .iter()
        .filter(|g| g.y < 2.0 * row_h && g.x >= view.gutter_width())
        .collect();
    let header_glyphs = "modm{fnf(){".len();
    assert_eq!(under.len(), header_glyphs);
    // A press on the second header moves the caret to it.
    let x = view.gutter_width() + 20.0;
    view.act(
        &mut sh,
        &src,
        Action::Press {
            x,
            y: row_h * 1.5,
            extend: false,
            add: false,
            clicks: 1,
        },
    );
    assert_eq!(view.selections()[0].head, Pos::new(1, 0));
    // Off: no headers.
    view.scroll_to_line(30);
    view.set_sticky(false);
    view.paint(&mut sh, &src, &mut scene);
    assert!(view.sticky_lines().is_empty());
}

#[test]
fn alt_drag_selects_a_column_on_every_line() {
    let (src, mut sh, mut view) = setup("abcdef\nab\nabcdefgh\nabcd");
    view.set_size(800.0, 400.0);
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    let at = |view: &mut View, sh: &mut Shared, line: usize, byte: usize| {
        let (x, y, h) = view.point_of(sh, &src, Pos::new(line, byte)).unwrap();
        (x + 1.0, y + h * 0.5)
    };
    let (x0, y0) = at(&mut view, &mut sh, 0, 1);
    let (x1, y1) = at(&mut view, &mut sh, 3, 4);
    view.act(
        &mut sh,
        &src,
        Action::Press {
            x: x0,
            y: y0,
            extend: false,
            add: true,
            clicks: 1,
        },
    );
    view.act(&mut sh, &src, Action::Drag { x: x1, y: y1 });
    view.act(&mut sh, &src, Action::Release { copy: false });
    let mut sels: Vec<_> = view
        .selections()
        .iter()
        .map(|s| (s.start(), s.end()))
        .collect();
    sels.sort();
    assert_eq!(
        sels,
        vec![
            (Pos::new(0, 1), Pos::new(0, 4)),
            // A short line: from the column to its end.
            (Pos::new(1, 1), Pos::new(1, 2)),
            (Pos::new(2, 1), Pos::new(2, 4)),
            (Pos::new(3, 1), Pos::new(3, 4)),
        ]
    );
    // The primary selection is where the pointer is.
    assert_eq!(view.selections()[0].head, Pos::new(3, 4));
    // A plain drag afterwards is an ordinary selection again.
    view.act(
        &mut sh,
        &src,
        Action::Press {
            x: x0,
            y: y0,
            extend: false,
            add: false,
            clicks: 1,
        },
    );
    view.act(&mut sh, &src, Action::Drag { x: x1, y: y1 });
    assert_eq!(view.selections().len(), 1);
}

/// Lines with a note each, after the end of their text.
struct Noted {
    lines: Lines,
    notes: Vec<(usize, String)>,
}

impl Source for Noted {
    fn revision(&self) -> u64 {
        self.lines.revision()
    }
    fn len_lines(&self) -> usize {
        self.lines.len_lines()
    }
    fn line_len(&self, line: usize) -> usize {
        self.lines.line_len(line)
    }
    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        self.lines.floor_boundary(line, byte)
    }
    fn read(&self, line: usize, range: std::ops::Range<usize>, out: &mut String) {
        self.lines.read(line, range, out);
    }
    fn decorate(&self, _: usize, _: std::ops::Range<usize>, _: &mut LineDeco) {}
    fn marks(&self, line: usize, out: &mut ide_editor_view::LineMarks) {
        let found = self.notes.iter().find(|(l, _)| *l == line);
        out.note = found.map(|(_, text)| ide_editor_view::LineNote {
            text: text.clone(),
            color: NOTE,
        });
    }
}

const NOTE: [u8; 4] = [200, 30, 40, 255];

/// The extent of the note's own glyphs in a frame: left, right, top, bottom.
fn noted(scene: &Scene) -> Option<(f32, f32, f32, f32)> {
    scene.glyphs.iter().filter(|g| g.color == NOTE).fold(
        None,
        |all: Option<(f32, f32, f32, f32)>, g| {
            let (l, r, t, b) = all.unwrap_or((f32::MAX, 0.0, f32::MAX, 0.0));
            Some((l.min(g.x), r.max(g.x + g.w), t.min(g.y), b.max(g.y + g.h)))
        },
    )
}

#[test]
fn a_note_follows_its_line_without_moving_anything() {
    for (text, wrap) in [
        ("let a = 1;\nnext", false),
        (
            "a line that is long enough to take several rows here\nnext",
            true,
        ),
        ("שלום עולם abc\nnext", false),
        ("日本語 👍🏽 é\tx\nnext", false),
        ("\nnext", false),
    ] {
        let (lines, mut sh, mut view) = setup(text);
        let (w, h) = (sh.char_w, sh.style.row_h);
        view.set_size((w * 46.0).round(), h * 8.0);
        view.set_wrap(wrap);
        let mut scene = Scene::default();
        view.paint(&mut sh, &lines, &mut scene);
        let (plain, carets) = (scene.glyphs.clone(), scene.carets.clone());
        let end = Pos::new(0, lines.line_len(0));
        let at_end = view.point_of(&mut sh, &lines, end);
        let bottom = at_end.unwrap().1 + h;

        let src = Noted {
            lines,
            notes: vec![(0, "something is wrong here".into())],
        };
        view.paint(&mut sh, &src, &mut scene);
        let (l, r, t, b) = noted(&scene).expect("drawn");
        let own: Vec<_> = scene.glyphs.iter().filter(|g| g.color != NOTE).collect();
        assert_eq!(own, plain.iter().collect::<Vec<_>>(), "{text}");
        assert_eq!(scene.carets, carets, "{text}");
        assert_eq!(view.point_of(&mut sh, &src, end), at_end, "{text}");
        // Nothing of the last row is under it, and it stays on that row.
        let covered = own.iter().filter(|g| g.y + g.h > t && g.y < b);
        assert!(covered.clone().all(|g| g.x + g.w < l), "{text}");
        assert!(r <= w * 46.0, "{text}");
        assert!(t >= bottom - h && b <= bottom + h * 0.3, "{text}");
        let (mx, my) = ((l + r) / 2.0, (t + b) / 2.0);
        assert_eq!(view.note_at(&sh, mx, my), Some(0), "{text}");
        assert_eq!(view.note_at(&sh, mx, my + h), None, "{text}");
        assert_eq!(view.note_at(&sh, view.gutter_width() + 1.0, my), None);
    }
}

#[test]
fn a_note_is_cut_at_the_edge_and_left_out_without_room() {
    let (lines, mut sh, mut view) = setup(&format!("short\n{}\nfolded\nlast", "x".repeat(60)));
    let (w, h) = (sh.char_w, sh.style.row_h);
    let long = "words ".repeat(60);
    let src = Noted {
        lines,
        notes: vec![(0, long.clone()), (1, long.clone()), (2, long)],
    };
    view.set_size((w * 50.0).round(), h * 6.0);
    view.set_folds(std::iter::once(2..3).collect());
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    let (_, right, _, bottom) = noted(&scene).unwrap();
    assert!(right <= w * 50.0 && right > w * 40.0, "{right}");
    assert!(bottom <= h * 1.3, "only the first line has a note");
    // Scrolled to the side, the long line's note is there again.
    view.act(
        &mut sh,
        &src,
        Action::Scroll {
            dx: w * 40.0,
            dy: 0.0,
        },
    );
    view.paint(&mut sh, &src, &mut scene);
    assert!(view.note_at(&sh, w * 45.0, h * 1.5).is_some());
    assert!(
        view.note_at(&sh, w * 45.0, h * 2.5).is_none(),
        "folded away"
    );
}
