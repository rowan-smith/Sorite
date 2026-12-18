//! NF-002: a long line laid out in pieces looks and behaves exactly like
//! the unbroken line, whatever the text: no border changes a glyph, moves
//! one, or starts a short row.
//!
//! Every check compares the same line in two views: one that lays it out
//! whole and one that cuts it into pieces (small pieces, so that short
//! texts have many borders). Glyphs are compared by atlas slot and
//! position; caret places at every character boundary.

use ide_editor_view::testing::Lines;
use ide_editor_view::{Action, Colors, Motion, Pos, Scene, Sel, Shared, Style, View};

const WHOLE: usize = 1 << 30;

struct Rig {
    src: Lines,
    sh: Shared,
}

impl Rig {
    fn new(text: &str) -> Self {
        Self {
            src: Lines::new(text),
            sh: Shared::new(Style::new(15.0), Colors::default()),
        }
    }

    fn view(&self, piece: Option<usize>, wrap: Option<f32>) -> View {
        let mut view = View::new();
        match piece {
            Some(p) => view.set_piece_bytes(2 * p, p),
            None => view.set_piece_bytes(WHOLE, WHOLE),
        }
        match wrap {
            Some(w) => {
                view.set_wrap(true);
                view.set_size(w, 100_000.0);
            }
            None => view.set_size(1_000_000.0, 200.0),
        }
        view
    }

    /// Glyphs of a frame: position (rounded) and atlas place.
    fn glyphs(&mut self, view: &mut View) -> Vec<(i32, i32, u32, u32)> {
        let mut scene = Scene::default();
        view.paint(&mut self.sh, &self.src, &mut scene);
        let mut out: Vec<_> = scene
            .glyphs
            .iter()
            .map(|q| {
                (
                    q.x.round() as i32,
                    q.y.round() as i32,
                    q.u as u32,
                    q.v as u32,
                )
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// Caret x and y at every character boundary of line 0.
    fn carets(&mut self, view: &mut View) -> Vec<(usize, f32, f32)> {
        let text = self.src.lines[0].clone();
        let mut scene = Scene::default();
        (0..=text.len())
            .filter(|b| text.is_char_boundary(*b))
            .map(|b| {
                view.set_selections(vec![Sel::caret(Pos::new(0, b))]);
                view.paint(&mut self.sh, &self.src, &mut scene);
                let c = scene.carets.first().copied().expect("caret shown");
                (b, c.x, c.y)
            })
            .collect()
    }
}

fn same_glyphs(a: &[(i32, i32, u32, u32)], b: &[(i32, i32, u32, u32)]) -> Result<(), String> {
    if a.len() != b.len() {
        return Err(format!("{} glyphs whole, {} in pieces", a.len(), b.len()));
    }
    // Positions may differ by a pixel of rounding where a piece starts at a
    // fractional offset; the glyph and its row may not.
    let key = |g: &(i32, i32, u32, u32)| (g.1, g.2, g.3, g.0);
    let mut a: Vec<_> = a.iter().map(key).collect();
    let mut b: Vec<_> = b.iter().map(key).collect();
    a.sort_unstable();
    b.sort_unstable();
    for (x, y) in a.iter().zip(&b) {
        if x.0 != y.0 || x.1 != y.1 || x.2 != y.2 || (x.3 - y.3).abs() > 1 {
            return Err(format!("glyph whole {x:?}, in pieces {y:?}"));
        }
    }
    Ok(())
}

/// The line in pieces of `piece` bytes against the unbroken line.
fn check(text: &str, piece: usize, wrap: Option<f32>) -> Result<(), String> {
    let mut rig = Rig::new(text);
    let mut whole = rig.view(None, wrap);
    let mut cut = rig.view(Some(piece), wrap);
    let (a, b) = (rig.glyphs(&mut whole), rig.glyphs(&mut cut));
    same_glyphs(&a, &b)
}

fn check_carets(text: &str, piece: usize, wrap: Option<f32>) {
    let mut rig = Rig::new(text);
    let mut whole = rig.view(None, wrap);
    let mut cut = rig.view(Some(piece), wrap);
    let a = rig.carets(&mut whole);
    let b = rig.carets(&mut cut);
    assert_eq!(a.len(), b.len());
    for (w, p) in a.iter().zip(&b) {
        assert!(
            (w.1 - p.1).abs() <= 1.0 && (w.2 - p.2).abs() < 0.5,
            "caret at byte {}: whole ({}, {}), pieces ({}, {})",
            w.0,
            w.1,
            w.2,
            p.1,
            p.2
        );
    }
}

#[test]
fn a_joined_run_longer_than_any_window_keeps_its_letter_forms() {
    // One Arabic "word" of 1,200 bytes: every letter joins its neighbours.
    // The experiment cut such a run at a cluster boundary and changed two
    // letters' forms.
    let run = "بسملة".repeat(120);
    let text = format!("abc {run} def");
    check(&text, 256, None).unwrap();
    check_carets(&text[..text.len().min(4000)], 256, None);
    // At the product's own piece size too.
    let long = format!("x {} y", "سلام".repeat(800));
    assert!(long.len() > 4096);
    let mut rig = Rig::new(&long);
    let (mut whole, mut cut) = (rig.view(None, None), View::new());
    cut.set_size(1_000_000.0, 200.0);
    let (a, b) = (rig.glyphs(&mut whole), rig.glyphs(&mut cut));
    same_glyphs(&a, &b).unwrap();
}

#[test]
fn explicit_direction_controls_are_carried_across_borders() {
    // An embedding, an override and an isolate opened in one piece and
    // closed several pieces later.
    let filler = "word עברית 12 ".repeat(12);
    let text = format!(
        "start \u{202B}{filler}\u{202C} mid \u{202E}{filler}\u{202C} \u{2067}{filler}\u{2069} \u{2068}{filler}\u{2069} end"
    );
    check(&text, 128, None).unwrap();
    check_carets(&text, 128, None);
}

#[test]
fn line_direction_follows_the_first_strong_character_anywhere_in_the_line() {
    // 3,000 bytes of digits and punctuation, then Hebrew: the paragraph is
    // right to left (the experiment looked at the first 1,024 bytes only).
    let text = format!("{}שלום עולם {}", "12, ".repeat(750), "34. ".repeat(300));
    check(&text, 512, None).unwrap();
    // An isolate's content does not decide the paragraph.
    let text = format!("\u{2066}abc\u{2069}{}שלום", "1 ".repeat(400));
    check(&text, 128, None).unwrap();
}

#[test]
fn soft_wrap_runs_on_across_borders() {
    // Rows of the line in pieces are the rows of the unbroken line: no
    // short row where a piece ends.
    let text = "lorem ipsum dolor sit amet, consectetur adipiscing ".repeat(60);
    check(&text, 300, Some(410.0)).unwrap();
    check_carets(&text[..1200], 200, Some(410.0));
    // A word longer than a row is broken anywhere, mid-piece or not.
    let text = format!("{} tail", "x".repeat(2600));
    check(&text, 256, Some(300.0)).unwrap();
    // Joined letters broken across rows and pieces.
    let text = format!("{} end", "سلام".repeat(300));
    check(&text, 256, Some(333.0)).unwrap();
}

#[test]
fn the_row_count_of_a_wrapped_line_is_stable_once_laid_out() {
    let text = "one two three four five six seven eight nine ten ".repeat(120);
    let mut rig = Rig::new(&text);
    let mut view = rig.view(Some(256), Some(400.0));
    let mut scene = Scene::default();
    view.paint(&mut rig.sh, &rig.src, &mut scene);
    let rows = |scene: &Scene| scene.glyphs.iter().map(|g| g.y as i32).max();
    let first = rows(&scene);
    for _ in 0..3 {
        view.paint(&mut rig.sh, &rig.src, &mut scene);
        assert_eq!(rows(&scene), first);
    }
}

#[test]
fn scrolling_through_a_wrapped_long_line_does_not_jump_when_rows_are_measured() {
    // The view starts in the middle of a long wrapped line whose earlier
    // pieces were never laid out (their rows are estimates). Laying them
    // out must not move the text that is shown.
    let words = "alpha beta gamma delta epsilon zeta eta theta iota kappa ";
    let text = format!("{}\n{}", "first line", words.repeat(400));
    let mut rig = Rig::new(&text);
    let mut view = View::new();
    view.set_wrap(true);
    view.set_size(500.0, 300.0);
    view.set_selections(vec![Sel::caret(Pos::new(1, 15_000))]);
    view.reveal(&mut rig.sh, &rig.src);
    let mut scene = Scene::default();
    view.paint(&mut rig.sh, &rig.src, &mut scene);
    let caret = scene.carets[0];
    for _ in 0..3 {
        view.paint(&mut rig.sh, &rig.src, &mut scene);
        assert_eq!(scene.carets[0].y, caret.y, "the caret row moved");
    }
    // Scrolling up and back down returns to the same place.
    view.scroll(&mut rig.sh, &rig.src, 0.0, -2000.0);
    view.paint(&mut rig.sh, &rig.src, &mut scene);
    view.scroll(&mut rig.sh, &rig.src, 0.0, 2000.0);
    view.paint(&mut rig.sh, &rig.src, &mut scene);
    assert!(
        (scene.carets[0].y - caret.y).abs() <= 1.0,
        "{} then {}",
        caret.y,
        scene.carets[0].y
    );
}

#[test]
fn long_grapheme_clusters_move_and_delete_as_one() {
    // A base letter with 60 combining marks (180 bytes): longer than the
    // 64 bytes the experiment looked at.
    let cluster = format!("a{}", "\u{0301}\u{0308}\u{0323}".repeat(20));
    let text = format!("x{cluster}y");
    let mut rig = Rig::new(&text);
    let mut view = View::new();
    view.set_selections(vec![Sel::caret(Pos::new(0, 1))]);
    view.act(&mut rig.sh, &rig.src, Action::Move(Motion::Right, false));
    assert_eq!(view.selections()[0].head.byte, 1 + cluster.len());
    view.act(&mut rig.sh, &rig.src, Action::Move(Motion::Left, false));
    assert_eq!(view.selections()[0].head.byte, 1);
    // Emoji with skin tone and variation selectors, keycaps, flags.
    for g in ["👍🏽", "❤️", "1️⃣", "🇦🇺", "👩‍❤️‍💋‍👨", "🏳️‍🌈"]
    {
        let text = format!("<{g}>");
        let mut rig = Rig::new(&text);
        let mut view = View::new();
        view.set_selections(vec![Sel::caret(Pos::new(0, 1))]);
        view.act(&mut rig.sh, &rig.src, Action::Move(Motion::Right, false));
        assert_eq!(view.selections()[0].head.byte, 1 + g.len(), "{g}");
        // Selecting with Shift takes the whole cluster too.
        view.set_selections(vec![Sel::caret(Pos::new(0, 1 + g.len()))]);
        view.act(&mut rig.sh, &rig.src, Action::Move(Motion::Left, true));
        let s = view.selections()[0];
        assert_eq!((s.anchor.byte, s.head.byte), (1 + g.len(), 1), "{g}");
    }
}

/// NF-026 (open defect of NF-002): the stand-ins written after a piece
/// made its last row end at an earlier break than the unbroken line, and
/// that row was kept. Minimised from generated seed 48.
#[test]
fn stand_ins_after_a_piece_do_not_move_a_row_break() {
    let text = "-> Ελληνικά ->fnไทย 日本語👨\u{200d}👩\u{200d}👧हिन\u{94d}world...بالعالم עולם fn👍🏽]हिन\u{94d}दी سلامعليك3.14\u{2069}\u{202b}\u{202d} \u{202b} \u{2069}بالعالم!= سلامعليكم=>12 ไ";
    check(text, 107, Some(717.0)).unwrap();
    check_carets(text, 107, Some(717.0));
}

/// NF-026 (open defect of NF-002): an isolate opened by U+2068 inside an
/// override and decided right to left later started its sequence as left
/// to right in the next piece's prefix, so a number after a nested
/// isolate moved. Minimised from generated seed 182.
#[test]
fn an_isolate_decided_after_it_opened_starts_in_its_direction() {
    let text = "שלום12 بالعالم ffi \u{202d} हिन\u{94d}दीworld \u{2068}\u{2068} worlde\u{301} 3.14 日本語 \u{202b} שלום ไทย👨\u{200d}👩\u{200d}👧 👍🏽ffiffiעולםworld سلامعليكم 👨\u{200d}👩\u{200d}👧 \u{202c}...👍🏽 \u{2069}3.14 -> ... سلامعليكم שלום\u{202d} \u{202d}\u{202d} \u{202c}\u{2069} \u{2068} hello ไทย [ )( world ไท.14 \u{202b} 3.14 ...(world[हिन\u{94d}दी -> हिन\u{94d}दी\u{2069} [שלום\u{202c} ffi \u{202d}سل";
    check(text, 199, Some(570.0)).unwrap();
    check_carets(text, 199, Some(570.0));
}

/// Checkpoint C: a line whose text all runs above the paragraph's level
/// (an unterminated embedding) has no place at that level to cut it; the
/// cut now goes to the start of the run, the line's start, rather than
/// into the run. Minimised from generated seed 1046 (without wrap).
#[test]
fn a_line_inside_one_embedding_is_not_cut_into_its_run() {
    let text = "314\u{202b}3.14עולם 3.14=> עולם]\u{202b}... \u{202d} مرحبا\u{2067})שלוםhel=12 ffi \u{2067}helloไทย\u{202b}👍🏽 日本語 ไทยhelloسلامعليكم\u{202c}👍🏽 )";
    check(text, 81, None).unwrap();
    check_carets(text, 81, None);
}

/// Checkpoint C: punctuation, digits and spaces are shaped in the script
/// of the text before them (here Hebrew, so "..." takes no Latin
/// ligature); the prefix of a piece carries that script past its own
/// stand-ins. Minimised from generated seed 660 (without wrap).
#[test]
fn text_without_a_script_keeps_the_script_before_the_border() {
    let text = "\u{202d}日לם \u{202c} -\u{200d}👩\t\u{202d} \u{202c}\t] 👍🏽 ... ";
    check(text, 23, None).unwrap();
    check_carets(text, 23, None);
}

/// Checkpoint C: an embedding that keeps no character (U+202B then
/// U+202C at once) leaves the level run around it whole (X10): text after
/// it still sees the strong character before it. Minimised from generated
/// seed 1999 (wrapped).
#[test]
fn an_empty_embedding_does_not_restart_its_level_run() {
    let text = ".14بالعالمe ΕλληνικάΕλληνικά ) 12 (ไทย world 👨👩 \u{2069}\u{2069} ]بالعالم\u{2068}hello)👍🏽שלום...हिन\u{94d}दी\u{202b}\u{202c}\u{2068} \u{200d}\u{2067} 12سلامعليكم 日本語 日本語) עוllo3.14 ไทย 한국어!= हिन\u{94d}दी\u{2069} 12 \u{2069} \u{202b}fn\u{2068}👨\u{200d}👩\u{200d}👧 ह";
    // The carets too: the unbroken line used to show the caret between the
    // Hebrew and the Latin text (byte 214) at the end of the row above,
    // because Parley took the visual neighbour on the previous row.
    check(text, 146, Some(590.0)).unwrap();
    check_carets(text, 146, Some(590.0));
}

/// Checkpoint C: a resolved bracket pair is the context of the neutral
/// characters after it (N1), but a number after it still looks back to
/// the last strong character (W7); the prefix keeps both. Minimised from
/// generated seed 1305 (wrapped).
#[test]
fn a_number_after_a_bracket_pair_sees_the_strong_character_before_it() {
    let text = "(שלו\u{202c} ไทย 日本語\u{2067}한국어 سلامعليكم \u{202b} ไทย \u{2067}سعلn \u{202b} => ...\u{2069} 12)(日本語\u{200d} 한국어 \u{202d} 👍🏽3.1]worldעולם\u{2067}e\u{301} بالعالم \u{2069} \u{2069}\u{202c}한국어 )\u{2067}עולם orld\u{202b} world\u{2068} 3.14 \u{2068} مرحبا שלום \u{2069}...\u{200d}بالعالمΕλληνικά\u{2069} 한국어3.14Ελληνικά )👨\u{200d}👩\u{200d}👧 !=(Ελληνικάe\u{301}12 ) fn \u{2069} 12 \u{202d}👍🏽 بالعالمहिन\u{94d}שלום \u{200d} \u{202b}!= עולם \u{202c} بالعالم ) 👍🏽hello ΕλληνικάΕλληνικά !=שלום!= 3.14 (हिन\u{94d}दी 👍🏽 ";
    check(text, 284, Some(775.0)).unwrap();
    check_carets(text, 284, Some(775.0));
}

/// Checkpoint C: a piece that ends in white space before a closing
/// bracket keeps a break before the text after it (the zero-width space
/// goes before the white space, which still hangs). Minimised from
/// generated seed 1305 (wrapped).
#[test]
fn a_piece_ending_in_spaces_lets_the_text_after_it_move_on() {
    let text = "n  => ... 12)(日本語 한국어 \u{202d} 🏽.14wor 🏽(سلامعليكم ไทย  ->سلامعليكم שלוםΕλληνικά ->hello👧->مرحبا שלוםworld\u{202b} world3.14  مرحبا שלום \u{2069}...\u{200d}بالعالمΕλληνικά\u{2069} 어3.14λληνικά )👨\u{200d}👩\u{200d}👧 !=(Ελληνικάe\u{301}12 ) fn \u{2069} مहिन\u{94d}κά\u{2067}ם (\u{200d} w ]h\u{2067}어(םd\u{2067}م[ם)w";
    check(text, 100, Some(775.0)).unwrap();
    check_carets(text, 100, Some(775.0));
}

/// NF-027: an embedding opened near the end of a piece and not closed
/// (U+202B, then only a space) still makes a level run of its own, and
/// that run ends the one before it (X10): the neutral characters before
/// the U+202B resolve right-to-left, as in the unbroken line. Minimised
/// from generated seed 3846 (wrapped).
#[test]
fn an_embedding_with_only_neutral_text_after_it_still_ends_the_run_before_it() {
    let text = "국어12 עולם -> \u{2067}(νικά fn12עו \u{2069}\u{202b} ";
    check(text, 16, Some(305.0)).unwrap();
    check_carets(text, 16, Some(305.0));
}

/// The generated lines that still differed at checkpoint C (NF-026), and
/// those that broke on the way to fixing them, kept
/// for good whatever `SORITE_TEXT_SEEDS` says.
#[test]
fn the_seeds_open_at_checkpoint_c_stay_fixed() {
    let mut failed = Vec::new();
    for seed in [660u64, 1046, 1523] {
        let mut g = Gen(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let n = 900 + g.below(1500);
        let text = g.text(n, seed % 3 == 0);
        let piece = 64 + g.below(400);
        if let Err(e) = check(&text, piece, None) {
            failed.push(format!("{seed} (no wrap): {e}"));
        }
    }
    for seed in [
        52u64, 414, 445, 449, 810, 856, 1031, 1069, 1263, 1305, 1800, 1850, 1880, 1969, 1999, 2883,
        3811, 3846, 4467,
    ] {
        let mut g = Gen(seed.wrapping_mul(0xD1B5_4A32_D192_ED03));
        let n = 900 + g.below(1500);
        let text = g.text(n, false);
        let piece = 96 + g.below(400);
        let width = 200.0 + g.below(600) as f32;
        if let Err(e) = check(&text, piece, Some(width)) {
            failed.push(format!("{seed} (wrap): {e}"));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Seeds to try: `SORITE_TEXT_SEEDS` (the extended CI tier sets a larger
/// number), else the default.
fn seeds(default: u64) -> u64 {
    std::env::var("SORITE_TEXT_SEEDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// A small generator of mixed text: words of several scripts, joined runs,
/// ligature operators, combining marks, emoji sequences, direction
/// controls, digits and tabs.
struct Gen(u64);

impl Gen {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn text(&mut self, bytes: usize, tabs: bool) -> String {
        const PARTS: &[&str] = &[
            "hello",
            "world",
            "->",
            "!=",
            "=>",
            "fn",
            "שלום",
            "עולם",
            "مرحبا",
            "بالعالم",
            "سلامعليكم",
            "12",
            "3.14",
            "日本語",
            "한국어",
            "e\u{301}",
            "👨‍👩‍👧",
            "👍🏽",
            "ffi",
            "...",
            "(",
            ")",
            "[",
            "]",
            "\u{200D}",
            "\u{202B}",
            "\u{202C}",
            "\u{2067}",
            "\u{2069}",
            "\u{2068}",
            "\u{202D}",
            "Ελληνικά",
            "हिन्दी",
            "ไทย",
        ];
        let mut out = String::new();
        while out.len() < bytes {
            out.push_str(PARTS[self.below(PARTS.len())]);
            match self.below(6) {
                0..=2 => out.push(' '),
                3 if tabs => out.push('\t'),
                _ => {}
            }
        }
        out
    }
}

#[test]
fn any_split_of_generated_text_matches_the_unbroken_line() {
    let mut failed = Vec::new();
    for seed in 1..=seeds(24) {
        let mut g = Gen(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let n = 900 + g.below(1500);
        let text = g.text(n, seed % 3 == 0);
        let piece = 64 + g.below(400);
        if let Err(e) = check(&text, piece, None) {
            eprintln!("seed {seed}, pieces of {piece} bytes: {e}\ntext: {text:?}");
            failed.push(seed);
        }
    }
    assert!(failed.is_empty(), "seeds {failed:?} differ");
}

#[test]
fn any_split_of_generated_text_wraps_like_the_unbroken_line() {
    let mut failed = Vec::new();
    for seed in 1..=seeds(12) {
        let mut g = Gen(seed.wrapping_mul(0xD1B5_4A32_D192_ED03));
        let n = 900 + g.below(1500);
        let text = g.text(n, false);
        let piece = 96 + g.below(400);
        let width = 200.0 + g.below(600) as f32;
        if let Err(e) = check(&text, piece, Some(width)) {
            eprintln!("seed {seed}, pieces of {piece} bytes, width {width}: {e}\ntext: {text:?}");
            failed.push(seed);
        }
    }
    assert!(failed.is_empty(), "seeds {failed:?} differ");
}

/// Arbitrary bytes as text (lossy UTF-8, with direction controls, joiners
/// and line breaks mixed in) through layout, painting, hit-testing, caret
/// movement, editing intents and the accessibility window, in short and
/// long lines, with and without soft wrap: nothing panics. Runs for
/// `SORITE_FUZZ_SECONDS` (the extended tier sets it), else a few rounds.
#[test]
fn arbitrary_text_never_panics() {
    use std::time::{Duration, Instant};
    let budget = std::env::var("SORITE_FUZZ_SECONDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(Duration::from_secs);
    let start = Instant::now();
    let mut g = Gen(0x5EED_F00D_1234_5678);
    let mut round = 0u64;
    let specials = [
        "\u{202A}",
        "\u{202B}",
        "\u{202C}",
        "\u{202D}",
        "\u{202E}",
        "\u{2066}",
        "\u{2067}",
        "\u{2068}",
        "\u{2069}",
        "\u{200D}",
        "\u{FE0F}",
        "\u{301}",
        "\t",
        "\n",
        "\r",
        "\u{0}",
        "\u{FFFD}",
        "👨‍👩‍👧",
        "سلام",
        "שלום",
        "(",
        "]",
    ];
    loop {
        round += 1;
        match budget {
            Some(b) if start.elapsed() >= b => break,
            None if round > 6 => break,
            _ => {}
        }
        let len = if round.is_multiple_of(2) {
            200 + g.below(800)
        } else {
            5_000 + g.below(20_000)
        };
        let mut bytes = Vec::with_capacity(len);
        while bytes.len() < len {
            if g.below(4) == 0 {
                bytes.extend_from_slice(specials[g.below(specials.len())].as_bytes());
            } else {
                bytes.push(g.next() as u8);
            }
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let mut rig = Rig::new(&text);
        for wrap in [None, Some(150.0 + g.below(600) as f32)] {
            let piece = 64 + g.below(512);
            let mut view = rig.view(Some(piece), wrap);
            view.set_size(wrap.unwrap_or(800.0), 600.0);
            let mut scene = Scene::default();
            for step in 0..40 {
                let action = match g.below(8) {
                    0 => Action::Move(Motion::Right, g.below(2) == 0),
                    1 => Action::Move(Motion::Left, false),
                    2 => Action::Move(Motion::Down, false),
                    3 => Action::Move(Motion::LineEnd, false),
                    4 => Action::Press {
                        x: g.below(900) as f32,
                        y: g.below(600) as f32,
                        extend: false,
                        add: false,
                        clicks: 1,
                    },
                    5 => Action::Scroll {
                        dx: g.below(3000) as f32,
                        dy: g.below(900) as f32,
                    },
                    6 => Action::Move(Motion::WordRight, false),
                    _ => Action::Backspace,
                };
                let _ = view.act(&mut rig.sh, &rig.src, action);
                view.paint(&mut rig.sh, &rig.src, &mut scene);
                if step % 10 == 0 {
                    let _ = view.a11y_window(&mut rig.sh, &rig.src, 2);
                }
            }
        }
    }
}
