//! Labels: user text outside the document (tab titles, paths) laid out
//! with the editor's fonts and fallback.

use ide_editor_view::{Colors, LABEL_MAX_CHARS, Shared, Style};

const FG: [u8; 4] = [200, 200, 200, 255];

fn shared() -> Shared {
    Shared::new(Style::new(15.0), Colors::default())
}

#[test]
fn a_label_is_one_row_of_glyphs() {
    let mut sh = shared();
    let label = sh.label("main.rs", FG, f32::INFINITY);
    assert_eq!(label.glyphs.len(), 7);
    assert!(!label.truncated);
    assert_eq!(label.height, sh.style.row_h);
    assert!(
        label
            .glyphs
            .iter()
            .all(|g| g.y >= 0.0 && g.y < label.height)
    );
    assert!(label.width > 0.0);
}

#[test]
fn line_breaks_and_controls_stay_on_one_row() {
    let mut sh = shared();
    let plain = sh.label("a b c", FG, f32::INFINITY);
    let broken = sh.label("a\nb\rc", FG, f32::INFINITY);
    assert_eq!(plain, broken);
}

#[test]
fn a_label_wider_than_its_room_ends_in_an_ellipsis() {
    let mut sh = shared();
    let whole = sh.label("a_rather_long_file_name.rs", FG, f32::INFINITY);
    let cut = sh.label("a_rather_long_file_name.rs", FG, whole.width / 2.0);
    assert!(cut.truncated);
    assert!(cut.width <= whole.width / 2.0);
    assert!(cut.glyphs.len() < whole.glyphs.len());
    // No room at all leaves the ellipsis alone.
    let none = sh.label("a_rather_long_file_name.rs", FG, 0.0);
    assert!(none.truncated);
    assert!(none.glyphs.len() <= 1);
}

#[test]
fn right_to_left_and_cjk_labels_are_shaped() {
    let mut sh = shared();
    for text in ["שלום.txt", "ملف.md", "日本語.rs"] {
        let label = sh.label(text, FG, f32::INFINITY);
        assert!(!label.glyphs.is_empty(), "{text} has glyphs");
        // Glyphs do not pile up at one position.
        let mut xs: Vec<i32> = label.glyphs.iter().map(|g| g.x as i32).collect();
        xs.dedup();
        assert!(xs.len() > 1, "{text} is laid out along the row");
    }
}

#[test]
fn long_labels_are_bounded() {
    let mut sh = shared();
    let text = "x".repeat(LABEL_MAX_CHARS * 4);
    let label = sh.label(&text, FG, f32::INFINITY);
    assert_eq!(label.glyphs.len(), LABEL_MAX_CHARS);
    // Labels share the line cache: laying the same label out again is a hit.
    let hits = sh.hits;
    sh.label("main.rs", FG, f32::INFINITY);
    sh.label("main.rs", FG, f32::INFINITY);
    assert!(sh.hits > hits);
}

#[test]
fn one_cache_lays_labels_at_several_sizes_without_clearing() {
    // NF-018 owner decision: the shell's label sizes share one font
    // collection, cache and atlas.
    let mut sh = shared();
    let body = sh.label("main.rs › src", FG, f32::INFINITY);
    let cached = sh.cached();
    let small = Style::new(11.0);
    let in_shared = sh.label_in(&small, "main.rs › src", FG, f32::INFINITY);
    let mut alone = Shared::new(small.clone(), Colors::default());
    let own = alone.label("main.rs › src", FG, f32::INFINITY);
    // The same text as a cache of that size alone (atlas places differ).
    assert_eq!(in_shared.width, own.width);
    assert_eq!(in_shared.height, own.height);
    assert_eq!(in_shared.height, small.row_h);
    let geometry = |l: &ide_editor_view::Label| {
        l.glyphs
            .iter()
            .map(|g| (g.x, g.y, g.w, g.h))
            .collect::<Vec<_>>()
    };
    assert_eq!(geometry(&in_shared), geometry(&own));
    assert!(in_shared.width < body.width);
    // The own size is kept: still cached, laid out again from the cache.
    assert_eq!(sh.style, Style::new(15.0));
    assert!(sh.cached() > cached, "the small layout joined the cache");
    let hits = sh.hits;
    assert_eq!(sh.label("main.rs › src", FG, f32::INFINITY), body);
    assert!(sh.hits > hits);
    // And the small one too.
    let hits = sh.hits;
    assert_eq!(
        sh.label_in(&small, "main.rs › src", FG, f32::INFINITY),
        in_shared
    );
    assert!(sh.hits > hits);
}

/// NF-025: labels carry untrusted names (file names, tool output, extension
/// titles). Arbitrary bytes as text, with direction controls, joiners and
/// line breaks mixed in, at any width: nothing panics, a label is one row,
/// never more than `LABEL_MAX_CHARS` glyphs (plus the ellipsis) and never
/// wider than its room once truncated. Runs for `SORITE_FUZZ_SECONDS` (the
/// extended tier sets it), else a fixed number of rounds.
#[test]
fn arbitrary_labels_are_bounded_and_never_panic() {
    use std::time::{Duration, Instant};
    let budget = std::env::var("SORITE_FUZZ_SECONDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(Duration::from_secs);
    let start = Instant::now();
    let mut state: u64 = 0x1AB3_15F0_22D0_0D5E;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    const SPECIALS: &[&str] = &[
        "\u{202E}",
        "\u{2066}",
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
        "日本",
        "\u{1F1E6}",
        "\u{E0001}",
    ];
    let mut sh = shared();
    let mut round = 0u64;
    loop {
        round += 1;
        match budget {
            Some(b) if start.elapsed() >= b => break,
            None if round > 400 => break,
            _ => {}
        }
        let len = if round.is_multiple_of(8) {
            (next() % 4_000) as usize
        } else {
            (next() % 120) as usize
        };
        let mut bytes = Vec::with_capacity(len);
        while bytes.len() < len {
            if next() % 4 == 0 {
                let s = SPECIALS[(next() % SPECIALS.len() as u64) as usize];
                bytes.extend_from_slice(s.as_bytes());
            } else {
                bytes.push(next() as u8);
            }
        }
        let text = String::from_utf8_lossy(&bytes);
        let room = match next() % 4 {
            0 => f32::INFINITY,
            1 => 0.0,
            _ => (next() % 600) as f32,
        };
        // Each round is a frame, as in the application: the layout cache
        // is aged and trimmed at the start of every frame. Without it the
        // cache kept every round's layouts and the 2-minute campaign grew
        // to about 6 GB, which ended the CI runner (NF-027).
        sh.begin_frame();
        let label = sh.label(&text, FG, room);
        assert!(
            sh.cached() <= sh.capacity + 64,
            "round {round}: {} layouts cached",
            sh.cached()
        );
        assert!(
            label.glyphs.len() <= LABEL_MAX_CHARS + 1,
            "round {round}: {} glyphs",
            label.glyphs.len()
        );
        assert_eq!(label.height, sh.style.row_h, "round {round}: one row");
        // A cut label fits its room, unless the room is narrower than the
        // ellipsis, which then stands alone.
        if label.truncated && room.is_finite() && label.glyphs.len() > 1 {
            assert!(
                label.width <= room + 0.5,
                "round {round}: {} glyphs, {} > {room}",
                label.glyphs.len(),
                label.width
            );
        }
        assert!(label.width.is_finite(), "round {round}");
    }
}

/// The layout cache stays bounded even when nobody begins frames: a loop
/// of distinct labels on one frame used to keep every layout (about 6 GB
/// over the 2-minute fuzz campaign before NF-027).
#[test]
fn the_label_cache_is_bounded_without_frames() {
    let mut sh = shared();
    for i in 0..(sh.hard_bound() * 3) {
        let text = format!("label number {i} with some width");
        let label = sh.label(&text, FG, 120.0);
        assert!(label.width.is_finite());
        assert!(
            sh.cached() <= sh.hard_bound(),
            "{} layouts cached after {i} labels",
            sh.cached()
        );
    }
    // And with frames the soft bound still applies.
    sh.begin_frame();
    sh.begin_frame();
    sh.begin_frame();
    assert!(sh.cached() <= sh.capacity, "{} after frames", sh.cached());
}

/// Which fonts there are depends on the machine; what is said about them
/// does not.
#[test]
fn installed_fonts_are_found_and_measured() {
    let all = ide_editor_view::fonts::installed();
    assert!(!all.is_empty());
    let mut s = shared();
    for family in &all {
        let font = s.font(&family.name).unwrap();
        assert_eq!(font.fixed_width, family.fixed_width, "{}", family.name);
        // The layout agrees with the measurement.
        if family.fixed_width {
            let mut style = Style::new(20.0);
            style.prefer(&family.name);
            style.ligatures = false;
            let mut wide = |t: &str| s.label_in(&style, t, [255; 4], 1e6).width;
            let (narrow, broad) = (wide("iiiiiiii"), wide("MMMMMMMM"));
            assert!((narrow - broad).abs() < 1.0, "{}", family.name);
        }
    }
    assert!(s.font("No Such Font 7f3a").is_none());
}

#[test]
fn an_unknown_font_changes_nothing_and_ligatures_can_be_off() {
    let mut s = shared();
    let plain = Style::new(20.0);
    let mut unknown = plain.clone();
    unknown.prefer("No Such Font 7f3a");
    let white = [255; 4];
    let text = "a => b != c";
    let as_is = s.label_in(&plain, text, white, 1e6);
    assert_eq!(s.label_in(&unknown, text, white, 1e6), as_is);
    if s.font("JetBrains Mono").is_some() {
        let mut off = plain.clone();
        off.ligatures = false;
        let apart = s.label_in(&off, text, white, 1e6);
        assert_ne!(apart.glyphs, as_is.glyphs);
        assert!((apart.width - as_is.width).abs() < 0.01);
    }
}

/// Text layout lets go of a font file that 128 layouts did not use, and
/// reads it again when it is needed. Its glyphs are in the atlas already;
/// drawn again each time, they had it grow to its bound of 16 MiB, once
/// here and once as a texture (P4H-006).
#[test]
fn a_font_that_was_not_used_for_a_while_adds_no_glyphs_again() {
    let mut sh = shared();
    // Glyphs that the font of the plain text does not have.
    let fallback = "日本語 שלום ملف";
    let round = |sh: &mut Shared, round: usize| {
        let first = sh.label(&format!("{fallback} {round:04}"), FG, f32::INFINITY);
        for n in 0..300 {
            sh.label(&format!("{round:04} {n:04}"), FG, f32::INFINITY);
        }
        (first.glyphs.len(), sh.atlas.glyphs())
    };
    round(&mut sh, 0);
    // Every digit is in now.
    sh.label("0123456789", FG, f32::INFINITY);
    let (_, before) = round(&mut sh, 1);
    for n in 2..8 {
        let (drawn, now) = round(&mut sh, n);
        assert!(drawn > 0);
        assert_eq!(now, before, "round {n}");
    }
}
