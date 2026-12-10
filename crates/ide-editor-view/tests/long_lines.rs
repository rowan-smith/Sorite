//! C8: a long line is laid out in pieces, and the pieces must look and
//! behave like the unbroken line: no grapheme cluster, ligature or run of
//! the opposite direction is cut by a piece border.
//!
//! The check is the same for every case. A stretch of the long line around
//! a nominal piece border (a multiple of 2,048 bytes) is compared with the
//! same text as a short line of its own, which is never cut: every caret
//! position must be at the same distance from the start of the stretch.

use ide_editor_view::testing::Lines;
use ide_editor_view::{Action, Colors, Motion, Pos, Scene, Sel, Shared, Source, Style, View};

/// Caret x of every character boundary in `range` of line 0, relative to
/// the caret at `range.start`.
fn places(text: &str, range: std::ops::Range<usize>) -> Vec<(usize, f32)> {
    let src = Lines::new(text);
    let mut sh = Shared::new(Style::new(15.0), Colors::default());
    let mut view = View::new();
    // Wide enough that nothing scrolls sideways.
    view.set_size(400_000.0, 200.0);
    let mut scene = Scene::default();
    let mut x_of = |byte: usize| {
        view.set_selections(vec![Sel::caret(Pos::new(0, byte))]);
        view.paint(&mut sh, &src, &mut scene);
        assert_eq!(scene.carets.len(), 1, "caret at {byte}");
        scene.carets[0].x
    };
    let origin = x_of(range.start);
    range
        .clone()
        .filter(|b| text.is_char_boundary(*b))
        .map(|b| (b - range.start, x_of(b) - origin))
        .collect()
}

fn assert_same_as_unbroken(long: &str, range: std::ops::Range<usize>) {
    assert!(long.len() > 4096 && !long.contains('\n'));
    let pieces = places(long, range.clone());
    let whole = places(&long[range.clone()], 0..range.len());
    assert_eq!(pieces.len(), whole.len());
    for (p, w) in pieces.iter().zip(&whole) {
        assert_eq!(p.0, w.0);
        assert!(
            (p.1 - w.1).abs() <= 1.0,
            "byte {} of the stretch: {} in pieces, {} unbroken\npieces {pieces:?}\nwhole {whole:?}",
            p.0,
            p.1,
            w.1
        );
    }
}

#[test]
fn a_grapheme_cluster_is_never_cut() {
    // A family emoji is one cluster of 25 bytes; 2,048 is not a multiple.
    let family = "👨‍👩‍👧‍👦";
    assert_eq!(family.len(), 25);
    let long = family.repeat(400);
    let src = Lines::new(&long);
    let mut sh = Shared::new(Style::new(15.0), Colors::default());
    let mut view = View::new();
    view.set_size(900.0, 200.0);
    for i in 1..=200 {
        view.act(&mut sh, &src, Action::Move(Motion::Right, false));
        assert_eq!(view.selections()[0].head.byte, i * 25);
    }
    assert_same_as_unbroken(&long, 1950..2150);
}

#[test]
fn a_ligature_is_never_cut_even_without_white_space() {
    // `->` everywhere and an odd start, so that the nominal border falls
    // between `-` and `>`. No white space to break at: shaping decides.
    let long = format!("x{}", "->".repeat(3000));
    assert_same_as_unbroken(&long, 1989..2109);
    // The usual case: operators between words.
    let long = "a != b && c <= d -> e ".repeat(300);
    assert_same_as_unbroken(&long, 22 * 90..22 * 96);
}

#[test]
fn a_right_to_left_phrase_in_a_left_to_right_line_stays_whole() {
    // ASCII words up to byte 2,040, then a Hebrew phrase across the nominal
    // border at 2,048, then ASCII again.
    let mut long = "abcd ".repeat(408);
    assert_eq!(long.len(), 2040);
    long.push_str("שלום עולם טוב 123 ");
    long.push_str(&"abcd ".repeat(600));
    assert_same_as_unbroken(&long, 2000..2100);
}

#[test]
fn a_right_to_left_line_is_placed_from_its_right_end() {
    // Hebrew words of 9 bytes; the line runs right to left as a whole.
    let long = "שלום ".repeat(700);
    assert_same_as_unbroken(&long, 9 * 222..9 * 233);
    // The start of the line is at the right: moving on in the text moves
    // the caret left, across piece borders too.
    let far = places(&long, 0..5400);
    assert!(
        far.windows(2).all(|w| w[1].1 <= w[0].1 + 0.5),
        "not monotonic"
    );
    assert!(far.last().unwrap().1 < -3000.0);
}

#[test]
fn joining_letters_keep_their_forms_across_a_border() {
    // Arabic words: every letter's shape depends on its neighbours.
    let long = "السلام عليكم ".repeat(400);
    let word = "السلام عليكم ".len();
    assert_same_as_unbroken(&long, word * 85..word * 91);
    // Known limit, not asserted: one run of joined letters longer than the
    // 256 bytes in which a border is looked for (no natural word is) has no
    // clean place to cut, and is cut at a cluster boundary.
}

#[test]
fn reads_stay_bounded_with_chosen_borders() {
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
        fn decorate(
            &self,
            line: usize,
            range: std::ops::Range<usize>,
            out: &mut ide_editor_view::LineDeco,
        ) {
            self.0.decorate(line, range, out);
        }
        // Whole-line scans borrow the text and copy nothing (see features.rs).
        fn scan(
            &self,
            line: usize,
            range: std::ops::Range<usize>,
            f: &mut dyn FnMut(usize, &str) -> bool,
        ) {
            self.0.scan(line, range, f);
        }
    }
    let long = "let value = compute(a -> b, \"שלום\") != other; ".repeat(40_000);
    assert!(long.len() > 1_000_000);
    let lines = Lines::new(&long);
    let src = Counting(&lines, std::cell::Cell::new(0));
    let mut sh = Shared::new(Style::new(15.0), Colors::default());
    let mut view = View::new();
    view.set_size(900.0, 300.0);
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    assert!(
        src.1.get() < 10_000,
        "first frame read {} bytes",
        src.1.get()
    );
    // The middle of a megabyte line: what is read does not depend on
    // where in the line we are.
    view.set_selections(vec![Sel::caret(Pos::new(0, 700_000))]);
    view.reveal(&mut sh, &src);
    src.1.set(0);
    view.paint(&mut sh, &src, &mut scene);
    assert!(
        src.1.get() < 20_000,
        "a frame in the middle read {} bytes",
        src.1.get()
    );
    assert!(sh.cached() <= sh.capacity + 64);
}
