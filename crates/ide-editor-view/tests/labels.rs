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
