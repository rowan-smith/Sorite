//! Frame costs on one very long line: the first frame, a frame after an
//! edit (a new revision), and frames while scrolling, with and without
//! soft wrap. Prints medians in milliseconds. Release build:
//! `cargo run --release -p ide-editor-view --example long_line_cost`.

use std::time::Instant;

use ide_editor_view::testing::Lines;
use ide_editor_view::{Change, Colors, Pos, Scene, Sel, Shared, Style, View};

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn run(name: &str, text: &str, wrap: bool) {
    // An argument picks the cases whose name contains it.
    if let Some(only) = std::env::args().nth(1)
        && !name.contains(&only)
    {
        return;
    }
    let mut first = Vec::new();
    let mut edit = Vec::new();
    let mut scroll = Vec::new();
    for _ in 0..5 {
        let mut src = Lines::new(text);
        let mut sh = Shared::new(Style::new(15.0), Colors::default());
        let mut view = View::new();
        view.set_wrap(wrap);
        view.set_size(1200.0, 800.0);
        let mut scene = Scene::default();
        let t = Instant::now();
        view.paint(&mut sh, &src, &mut scene);
        first.push(t.elapsed().as_secs_f64() * 1e3);
        // Type one character at the start: a new revision.
        src.apply(&[Change {
            start: Pos::new(0, 0),
            end: Pos::new(0, 0),
            text: "x".into(),
        }]);
        view.set_selections(vec![Sel::caret(Pos::new(0, 1))]);
        let t = Instant::now();
        view.paint(&mut sh, &src, &mut scene);
        edit.push(t.elapsed().as_secs_f64() * 1e3);
        for _ in 0..20 {
            if wrap {
                view.scroll(&mut sh, &src, 0.0, 400.0);
            } else {
                view.scroll(&mut sh, &src, 2000.0, 0.0);
            }
            let t = Instant::now();
            view.paint(&mut sh, &src, &mut scene);
            scroll.push(t.elapsed().as_secs_f64() * 1e3);
        }
    }
    println!(
        "{name:<34} first {:>8.2}  after edit {:>8.2}  scroll {:>8.2}",
        median(first),
        median(edit),
        median(scroll)
    );
}

fn main() {
    let words = "let value = compute(alpha, beta); ";
    let ascii = words.repeat(100_000 / words.len() + 1)[..100_000].to_owned();
    let mixed_unit = "fn שלום(x) -> مرحبا 12 ";
    let mixed: String = mixed_unit.repeat(100_000 / mixed_unit.chars().count() + 1);
    let mixed: String = mixed.chars().take(100_000).collect();
    let big = words.repeat(1_800_000 / words.len() + 1)[..1_800_000].to_owned();
    for wrap in [false, true] {
        let w = if wrap { "wrap" } else { "no wrap" };
        run(&format!("100,000 chars ASCII, {w}"), &ascii, wrap);
        run(&format!("100,000 chars mixed RTL, {w}"), &mixed, wrap);
        run(&format!("1.8 MB ASCII, {w}"), &big, wrap);
    }
}
