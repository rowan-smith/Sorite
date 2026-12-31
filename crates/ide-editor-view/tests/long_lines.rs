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

/// A text that says where it changed, and counts the bytes scanned.
struct Tracked {
    lines: Lines,
    starts: Vec<Pos>,
    scanned: std::cell::Cell<usize>,
}

impl Tracked {
    fn new(text: &str) -> Self {
        Self {
            lines: Lines::new(text),
            starts: Vec::new(),
            scanned: std::cell::Cell::new(0),
        }
    }

    fn change(&mut self, start: Pos, end: Pos, text: &str) {
        self.lines.apply(&[ide_editor_view::Change {
            start,
            end,
            text: text.to_owned(),
        }]);
        self.starts.push(start);
    }
}

impl Source for Tracked {
    fn revision(&self) -> u64 {
        self.lines.rev
    }
    fn text_id(&self) -> u64 {
        7
    }
    fn first_change_since(&self, revision: u64) -> Option<Pos> {
        self.starts.get(revision as usize..)?.iter().min().copied()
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
    fn decorate(
        &self,
        line: usize,
        range: std::ops::Range<usize>,
        out: &mut ide_editor_view::LineDeco,
    ) {
        self.lines.decorate(line, range, out);
    }
    fn scan(
        &self,
        line: usize,
        range: std::ops::Range<usize>,
        f: &mut dyn FnMut(usize, &str) -> bool,
    ) {
        // In chunks, as a rope lends them, so that a scan can stop early.
        let mut at = range.start;
        while at < range.end {
            let next = self.lines.floor_boundary(line, (at + 512).min(range.end));
            self.scanned.set(self.scanned.get() + next - at);
            if !f(at, &self.lines.lines[line][at..next]) {
                return;
            }
            at = next;
        }
    }
}

/// Typing in a long line reads what is near the change, not the line from
/// its start again.
#[test]
fn an_edit_far_into_a_long_line_does_not_scan_it_from_its_start() {
    let mut src = Tracked::new(&"let value = compute(first, second); ".repeat(30_000));
    let mut sh = Shared::new(Style::new(15.0), Colors::default());
    let mut view = View::new();
    view.set_size(900.0, 200.0);
    let mut scene = Scene::default();
    let end = Pos::new(0, src.line_len(0));
    view.set_selections(vec![Sel::caret(end)]);
    view.reveal(&mut sh, &src);
    view.paint(&mut sh, &src, &mut scene);
    assert!(src.scanned.get() > end.byte / 2, "the first look reads it");
    for i in 0..20 {
        src.scanned.set(0);
        let at = Pos::new(0, end.byte + i);
        src.change(at, at, "x");
        view.set_selections(vec![Sel::caret(Pos::new(0, at.byte + 1))]);
        view.reveal(&mut sh, &src);
        view.paint(&mut sh, &src, &mut scene);
        let read = src.scanned.get();
        assert!(read < 100_000, "{read} bytes scanned for one letter");
    }
}

/// What is kept over an edit is what a new view finds: the same picture
/// after every one of many random edits, in text of both directions with
/// isolates, brackets and overrides, whose meaning depends on text far
/// away.
#[test]
fn what_is_kept_over_an_edit_equals_a_fresh_look() {
    let parts = [
        "word ",
        "(",
        ")",
        "12 ",
        "אבג ",
        "ابت ",
        "\u{2067}",
        "\u{2068}",
        "\u{2069}",
        "\u{202E}",
        "\u{202C}",
        "\t",
        ", ",
        "e\u{301}",
        "中文",
        "👨‍👩‍👧",
    ];
    let seeds = std::env::var("LONG_LINE_SEEDS").map_or(3, |n| n.parse().unwrap());
    for seed in 1..=seeds {
        let seed: u64 = seed;
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut random = move |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as usize % n
        };
        let long = |random: &mut dyn FnMut(usize) -> usize, count: usize| -> String {
            // Neutral text first in some lines: a late character decides.
            let quiet = random(2) * 1_500;
            let mut s = ", ".repeat(quiet);
            s.extend((0..count).map(|_| parts[random(parts.len())]));
            // Some are longer than an isolate's look ahead (64 KiB).
            if random(4) == 0 {
                s.push_str(&"far, ".repeat(16_000));
                s.extend((0..count).map(|_| parts[random(parts.len())]));
            }
            s
        };
        let text = format!(
            "{}\nshort\n{}",
            long(&mut random, 1_500),
            long(&mut random, 1_500)
        );
        let mut src = Tracked::new(&text);
        let mut sh = Shared::new(Style::new(15.0), Colors::default());
        let mut kept = View::new();
        kept.set_size(900.0, 200.0);
        for step in 0..12 {
            // Sometimes several changes between two looks.
            let mut at = Pos::new(0, 0);
            for _ in 0..1 + random(3) {
                let line = random(src.len_lines());
                let len = src.line_len(line);
                let from = src.floor_boundary(line, random(len + 1));
                let to = src
                    .floor_boundary(line, (from + random(12)).min(len))
                    .max(from);
                let new = match random(12) {
                    0 => "\n",
                    n => parts[(n * 5 + random(parts.len())) % parts.len()],
                };
                if random(10) == 0 && line + 1 < src.len_lines() {
                    src.change(Pos::new(line, len), Pos::new(line + 1, 0), "");
                } else {
                    src.change(Pos::new(line, from), Pos::new(line, to), new);
                }
                at = Pos::new(line, from);
            }
            // The caret near the change, or anywhere.
            if random(2) == 0 {
                at.line = random(src.len_lines());
                at.byte = random(src.line_len(at.line) + 1);
            }
            at.line = at.line.min(src.len_lines() - 1);
            at.byte = src.floor_boundary(at.line, at.byte.min(src.line_len(at.line)));
            let look = |view: &mut View, sh: &mut Shared| {
                view.set_selections(vec![Sel::caret(at)]);
                // From the same corner, since reveal scrolls no more than it must.
                view.scroll(sh, &src, -1e9, -1e9);
                view.reveal(sh, &src);
                let mut scene = Scene::default();
                view.paint(sh, &src, &mut scene);
                scene
            };
            let a = look(&mut kept, &mut sh);
            let mut fresh = View::new();
            fresh.set_size(900.0, 200.0);
            let b = look(&mut fresh, &mut sh);
            let glyphs = |s: &Scene| {
                s.glyphs
                    .iter()
                    .map(|q| (q.x.to_bits(), q.y.to_bits(), q.u, q.v))
                    .collect::<Vec<_>>()
            };
            assert!(!a.glyphs.is_empty() || at.byte == 0);
            assert_eq!(
                glyphs(&a),
                glyphs(&b),
                "seed {seed}, step {step}, at {at:?}"
            );
            assert_eq!(a.carets.len(), b.carets.len());
            for (c, d) in a.carets.iter().zip(&b.carets) {
                assert_eq!(
                    (c.x, c.y),
                    (d.x, d.y),
                    "seed {seed}, step {step}, at {at:?}"
                );
            }
        }
    }
}

/// Text far after a place can settle what the place looks like: the first
/// strong character of an isolate opened by U+2068. Changing it changes the
/// picture before it, which must not be kept. (The isolate is longer than a
/// run that is laid out whole, so that states inside it are used.)
#[test]
fn a_late_character_that_decides_an_isolate_is_not_forgotten() {
    let quiet = "(1, 2; ".replace(['1', '2'], ".").repeat(4_000);
    let text = format!("a \u{2068}{quiet}b{quiet}\u{2069} c");
    let late = 5 + quiet.len();
    let mut src = Tracked::new(&text);
    let mut sh = Shared::new(Style::new(15.0), Colors::default());
    let look = |view: &mut View, sh: &mut Shared, src: &Tracked| {
        view.set_size(900.0, 200.0);
        view.set_selections(vec![Sel::caret(Pos::new(0, 24_000))]);
        view.scroll(sh, src, -1e9, -1e9);
        view.reveal(sh, src);
        let mut scene = Scene::default();
        view.paint(sh, src, &mut scene);
        let glyphs = scene.glyphs.iter().map(|q| (q.x as i32, q.u, q.v));
        glyphs.collect::<Vec<_>>()
    };
    let mut kept = View::new();
    let before = look(&mut kept, &mut sh, &src);
    src.change(Pos::new(0, late), Pos::new(0, late + 1), "א");
    let after = look(&mut kept, &mut sh, &src);
    assert_ne!(before, after, "the isolate runs the other way now");
    assert_eq!(after, look(&mut View::new(), &mut sh, &src));
}
