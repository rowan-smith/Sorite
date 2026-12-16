//! C7: the retained surface redraws what changed, and a caret blink costs
//! the caret.

use ide_editor_view::raster::{Order, Retained};
use ide_editor_view::testing::{Lines, rasterize};
use ide_editor_view::{Action, Colors, Intent, Motion, Scene, Shared, Style, View};

/// Same picture: colour channels within rounding of each other.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .all(|(p, q)| (0..3).all(|k| p[k].abs_diff(q[k]) <= 2))
}

#[test]
fn a_frame_costs_what_changed_and_a_blink_costs_the_caret() {
    let text: String = (0..200)
        .map(|i| format!("let line_{i} = compute({i}) + other;\n"))
        .collect();
    let mut src = Lines::new(&text);
    let mut sh = Shared::new(Style::new(15.0), Colors::default());
    let mut view = View::new();
    let (w, h) = (900u32, 600u32);
    view.set_size(w as f32, h as f32);
    let mut scene = Scene::default();
    let row = sh.style.row_h as u32;
    let mut surface = Retained::new(Order::Rgba, row);

    // First frame: everything.
    view.paint(&mut sh, &src, &mut scene);
    surface.update(&scene, &sh.atlas, w, h, true);
    assert_eq!(surface.last_pixels, u64::from(w * h));
    // It is the same picture an immediate renderer draws.
    assert!(same(
        surface.front(),
        &rasterize(&scene, &sh.atlas, w as usize, h as usize, true)
    ));

    // The same scene again: nothing.
    view.paint(&mut sh, &src, &mut scene);
    let damage = surface.update(&scene, &sh.atlas, w, h, true);
    assert!(damage.is_empty(), "{damage:?}");
    assert_eq!(surface.last_pixels, 0);

    // A blink: the caret rectangle and nothing else.
    let off = surface.set_caret(false);
    assert_eq!(off.len(), 1);
    assert!(off[0].w <= 3 && off[0].h <= row + 2, "{off:?}");
    assert!(same(
        surface.front(),
        &rasterize(&scene, &sh.atlas, w as usize, h as usize, false)
    ));
    let on = surface.set_caret(true);
    assert_eq!(on, off);
    assert!(same(
        surface.front(),
        &rasterize(&scene, &sh.atlas, w as usize, h as usize, true)
    ));

    // Moving down: the two lines that change their highlight.
    view.act(&mut sh, &src, Action::Move(Motion::Down, false));
    view.paint(&mut sh, &src, &mut scene);
    surface.update(&scene, &sh.atlas, w, h, true);
    assert!(
        surface.last_pixels <= u64::from(w * row * 3),
        "{} pixels",
        surface.last_pixels
    );

    // Typing a character: one line.
    let Some(Intent::Type(t)) = view.act(&mut sh, &src, Action::Text("x".into())) else {
        panic!()
    };
    let at = view.selections()[0].head;
    src.apply(&[ide_editor_view::Change {
        start: at,
        end: at,
        text: t,
    }]);
    view.set_selections(vec![ide_editor_view::Sel::caret(
        ide_editor_view::Pos::new(at.line, at.byte + 1),
    )]);
    view.paint(&mut sh, &src, &mut scene);
    surface.update(&scene, &sh.atlas, w, h, true);
    assert!(
        surface.last_pixels <= u64::from(w * row * 2),
        "{} pixels",
        surface.last_pixels
    );
    assert!(same(
        surface.front(),
        &rasterize(&scene, &sh.atlas, w as usize, h as usize, true)
    ));
}

#[test]
fn translucent_rectangles_blend_and_an_unchanged_scene_redraws_nothing() {
    let src = Lines::new("one\ntwo\nthree\nfour\n");
    let mut sh = Shared::new(Style::new(15.0), Colors::default());
    let mut view = View::new();
    let (w, h) = (300u32, 120u32);
    view.set_size(w as f32, h as f32);
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    scene.above.push(ide_editor_view::Rect {
        x: 0.0,
        y: 10.0,
        w: 300.0,
        h: 20.0,
        color: [255, 200, 0, 64],
    });
    let mut surface = Retained::new(Order::Rgba, sh.style.row_h as u32);
    surface.update(&scene, &sh.atlas, w, h, true);
    let reference = rasterize(&scene, &sh.atlas, w as usize, h as usize, true);
    assert!(same(surface.front(), &reference));
    // Blended, not copied: the tint is neither the background nor the
    // rectangle's colour.
    let p = &surface.front()[((20 * w + 290) * 4) as usize..][..4];
    assert!(p[0] > 0x1e && p[0] < 255 && p[2] < 0x40, "{p:?}");
    assert!(surface.update(&scene, &sh.atlas, w, h, true).is_empty());
    assert_eq!(surface.last_pixels, 0);
}
