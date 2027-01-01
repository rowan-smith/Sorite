//! Render a text file (or a built-in sample) to a PPM without any window.
use ide_editor_view::testing::{Lines, ppm, rasterize};
use ide_editor_view::{Action, Colors, Inlay, LineDeco, Motion, Scene, Shared, Style, View};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "/tmp/shot.ppm".into());
    let text = match args.get(2) {
        Some(p) => std::fs::read_to_string(p).unwrap(),
        None => "fn main() {\n\tlet x = 1; // comment -> != <=\n\tlet s = \"שלום עולם\" + \"مرحبا بالعالم\";\n\tlet e = \"e\u{301} 日本語 한국어 😀👍🏽 👨‍👩‍👧\";\n}\n".into(),
    };
    let wrap = args.get(3).is_some_and(|a| a == "wrap");
    let mut src = Lines::new(&text);
    let mut d = LineDeco::default();
    d.spans.push((1..4, [0xcf, 0x8e, 0x6d, 0xff]));
    d.underlines.push((5..6, [0xf7, 0x54, 0x64, 0xff]));
    d.inlays.push(Inlay {
        at: 6,
        text: ": i32".into(),
        color: [0x86, 0x8a, 0x91, 0xff],
        caret_before: false,
        underline: false,
        background: None,
        swatch: None,
    });
    src.deco.push((1, d));
    let mut sh = Shared::new(Style::new(15.0), Colors::default());
    let mut view = View::new();
    view.set_size(900.0, 400.0);
    view.set_wrap(wrap);
    view.act(&mut sh, &src, Action::Move(Motion::Down, false));
    view.act(&mut sh, &src, Action::Move(Motion::Down, false));
    for _ in 0..12 {
        view.act(&mut sh, &src, Action::Move(Motion::Right, true));
    }
    let mut scene = Scene::default();
    let t = std::time::Instant::now();
    view.paint(&mut sh, &src, &mut scene);
    let first = t.elapsed();
    let t = std::time::Instant::now();
    view.paint(&mut sh, &src, &mut scene);
    eprintln!(
        "first paint {first:?}, repaint {:?}, {:?}, atlas {} glyphs",
        t.elapsed(),
        view.stats,
        sh.atlas.glyphs()
    );
    let px = rasterize(&scene, &sh.atlas, 900, 400, true);
    std::fs::write(&out, ppm(&px, 900, 400)).unwrap();
}
