//! Cost of the accessibility description (NF-005): the whole text of a
//! document under the limit, the window of a larger one, and one long line.
//! Prints medians in milliseconds of `View::a11y_tree` after a paint and
//! after an edit. Release build:
//! `cargo run --release -p ide-editor-view --example a11y_cost`.

use std::time::Instant;

use ide_editor_view::testing::Lines;
use ide_editor_view::{A11yLimits, Change, Colors, Pos, Scene, Sel, Shared, Style, View};

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn run(name: &str, text: &str) {
    // An argument picks the cases whose name contains it.
    if let Some(only) = std::env::args().nth(1)
        && !name.contains(&only)
    {
        return;
    }
    let mut src = Lines::new(text);
    let mut sh = Shared::new(Style::new(15.0), Colors::default());
    let mut view = View::new();
    view.set_size(1200.0, 800.0);
    let mut scene = Scene::default();
    let limits = A11yLimits::default();
    let mut idle = Vec::new();
    let mut edit = Vec::new();
    let mut runs = 0;
    let mut chars = 0;
    for i in 0..30 {
        view.paint(&mut sh, &src, &mut scene);
        let t = Instant::now();
        let tree = view.a11y_tree(&mut sh, &src, &limits);
        idle.push(t.elapsed().as_secs_f64() * 1e3);
        runs = tree.runs.len();
        chars = tree.runs.iter().map(|r| r.char_lengths.len()).sum();
        src.apply(&[Change {
            start: Pos::new(0, i),
            end: Pos::new(0, i),
            text: "x".into(),
        }]);
        view.set_selections(vec![Sel::caret(Pos::new(0, i + 1))]);
        view.paint(&mut sh, &src, &mut scene);
        let t = Instant::now();
        view.a11y_tree(&mut sh, &src, &limits);
        edit.push(t.elapsed().as_secs_f64() * 1e3);
    }
    println!(
        "{name:<30} runs {runs:>6} chars {chars:>8}  unchanged {:>7.2}  after edit {:>7.2}",
        median(idle),
        median(edit)
    );
}

fn main() {
    let line = |i: usize| format!("    let value_{i} = compute(value_{i}, \"text\");");
    let doc = |n: usize| (0..n).map(line).collect::<Vec<_>>().join("\n");
    run("100 lines (whole)", &doc(100));
    run("4,999 lines (whole)", &doc(4_999));
    run("100,000 lines (window)", &doc(100_000));
    run("200 KB line (whole)", &"word ".repeat(40_000));
    run("1 MB line (window)", &"word ".repeat(200_000));
    let wide = (0..2_000)
        .map(|i| format!("{} שלום 日本語 {i}", line(i)))
        .collect::<Vec<_>>()
        .join("\n");
    run("2,000 mixed-script lines", &wide);
}
