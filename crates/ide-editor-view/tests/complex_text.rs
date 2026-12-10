//! B5: bidirectional text, combining marks, ligatures, CJK and emoji.

use ide_editor_view::testing::Lines;
use ide_editor_view::{Action, Colors, Intent, Motion, Pos, Scene, Shared, Style, View};

fn setup(text: &str) -> (Lines, Shared, View) {
    (
        Lines::new(text),
        Shared::new(Style::new(15.0), Colors::default()),
        View::new(),
    )
}

fn walk(view: &mut View, sh: &mut Shared, src: &Lines, motion: Motion, n: usize) -> Vec<usize> {
    (0..n)
        .map(|_| {
            view.act(sh, src, Action::Move(motion, false));
            view.selections()[0].head.byte
        })
        .collect()
}

#[test]
fn the_caret_moves_in_visual_order_through_right_to_left_text() {
    // Bytes: `ab "` 0..4, four Hebrew letters 4..12, `" cd` 12..16.
    let (src, mut sh, mut view) = setup("ab \"שלום\" cd");
    // Right enters the Hebrew word at its left edge (its logical end) and
    // walks towards its logical start, then leaves on the right.
    let right = walk(&mut view, &mut sh, &src, Motion::Right, 12);
    assert_eq!(right, [1, 2, 3, 4, 10, 8, 6, 4, 13, 14, 15, 16]);
    let left = walk(&mut view, &mut sh, &src, Motion::Left, 12);
    assert_eq!(left, [15, 14, 13, 12, 6, 8, 10, 12, 3, 2, 1, 0]);
    // The caret never rests inside a letter.
    assert!(
        right
            .iter()
            .chain(&left)
            .all(|b| src.lines[0].is_char_boundary(*b))
    );
}

#[test]
fn one_position_between_directions_has_two_places() {
    let (src, mut sh, mut view) = setup("ab \"שלום\" cd");
    let mut scene = Scene::default();
    let mut xs = Vec::new();
    for _ in 0..8 {
        view.act(&mut sh, &src, Action::Move(Motion::Right, false));
        view.paint(&mut sh, &src, &mut scene);
        xs.push((
            view.selections()[0].head.byte,
            view.selections()[0].upstream,
            scene.carets[0].x,
        ));
    }
    // Byte 4 is reached twice: after the quote (left of the word) and
    // before the first Hebrew letter (right of the word).
    let at4: Vec<_> = xs.iter().filter(|x| x.0 == 4).collect();
    assert_eq!(at4.len(), 2);
    assert!(at4[0].1 && !at4[1].1);
    // (How far depends on the fallback font for Hebrew.)
    assert!(at4[1].2 > at4[0].2 + sh.char_w, "{xs:?}");
    // On screen the caret only ever moved right.
    assert!(xs.windows(2).all(|w| w[1].2 >= w[0].2), "{xs:?}");
}

#[test]
fn a_logical_selection_across_directions_is_drawn_in_pieces() {
    let (src, mut sh, mut view) = setup("ab \"שלום\" cd");
    // Select bytes 2..8: `"` and a space on the left, two Hebrew letters
    // which sit at the right end of the word.
    view.set_selections(vec![ide_editor_view::Sel::new(
        Pos::new(0, 2),
        Pos::new(0, 8),
    )]);
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    let sel: Vec<_> = scene
        .below
        .iter()
        .filter(|r| r.color == sh.colors.selection)
        .collect();
    assert!(sel.len() >= 2, "{sel:?}");
    let gap = sel.iter().map(|r| r.x).fold(f32::MIN, f32::max)
        - sel.iter().map(|r| r.x + r.w).fold(f32::MAX, f32::min);
    assert!(gap > 0.5 * sh.char_w, "the two parts are apart: {sel:?}");
}

#[test]
fn combining_marks_and_emoji_sequences_are_one_step() {
    let text = "e\u{301}x 👍🏽y 👨\u{200d}👩\u{200d}👧z";
    let (src, mut sh, mut view) = setup(text);
    let stops = walk(&mut view, &mut sh, &src, Motion::Right, 8);
    let e = "e\u{301}".len();
    let thumb = "👍🏽".len();
    let family = "👨\u{200d}👩\u{200d}👧".len();
    assert_eq!(
        stops,
        [
            e,
            e + 1,
            e + 2,
            e + 2 + thumb,
            e + 3 + thumb,
            e + 4 + thumb,
            e + 4 + thumb + family,
            e + 5 + thumb + family
        ]
    );
    // With several carets the view computes the deletion itself: a whole
    // grapheme goes.
    let (mut src, mut sh, mut view) = setup("e\u{301}\n👍🏽\n");
    view.set_selections(vec![
        ide_editor_view::Sel::caret(Pos::new(0, 3)),
        ide_editor_view::Sel::caret(Pos::new(1, 8)),
    ]);
    let Some(Intent::Changes(changes)) = view.act(&mut sh, &src, Action::Backspace) else {
        panic!("a change set");
    };
    src.apply(&changes);
    assert_eq!(src.text(), "\n\n");
}

#[test]
fn ligatures_keep_a_caret_stop_inside() {
    let (src, mut sh, mut view) = setup("a -> b != c");
    let stops = walk(&mut view, &mut sh, &src, Motion::Right, 11);
    assert_eq!(stops, (1..=11).collect::<Vec<_>>());
    // The stop inside `->` is drawn between its two halves.
    let mut scene = Scene::default();
    let mut x = Vec::new();
    for b in 2..=4 {
        view.set_selections(vec![ide_editor_view::Sel::caret(Pos::new(0, b))]);
        view.paint(&mut sh, &src, &mut scene);
        x.push(scene.carets[0].x);
    }
    assert!(x[0] < x[1] && x[1] < x[2], "{x:?}");
}

#[test]
fn cjk_and_emoji_fall_back_to_other_fonts() {
    let (src, mut sh, mut view) = setup("ab\n日本語\n한국어\n😀\nمرحبا");
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    let row = sh.style.row_h;
    let glyphs_on = |line: usize| {
        scene
            .glyphs
            .iter()
            .filter(|g| {
                g.x > 48.0 && g.y >= (line as f32 - 0.4) * row && g.y < (line as f32 + 0.6) * row
            })
            .collect::<Vec<_>>()
    };
    // Glyphs exist for every script (nothing fell through to "missing").
    for line in 0..5 {
        assert!(!glyphs_on(line).is_empty(), "line {line}");
    }
    // CJK is wider than Latin, the emoji is a colour glyph (drawn untinted).
    let wide = glyphs_on(1).iter().map(|g| g.w).fold(0.0, f32::max);
    let narrow = glyphs_on(0).iter().map(|g| g.w).fold(0.0, f32::max);
    assert!(wide > narrow);
    assert!(glyphs_on(3).iter().all(|g| g.color == [255; 4]));
    // Arabic joins: fewer glyph boxes with gaps than letters is hard to
    // assert portably; the line is right-to-left for assistive technology.
    let tree = view.a11y(&mut sh, &src);
    assert!(tree.runs[4].rtl && !tree.runs[0].rtl);
}
