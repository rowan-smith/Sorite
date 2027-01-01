//! Scene and picture snapshots of the editor view (NF-009), in a dark and
//! a light theme. The scene snapshot does not depend on the font and runs
//! everywhere; the picture snapshot runs on Linux, where CI pins the fonts
//! (see `.github/workflows/ci.yml`). Snapshots live in `tests/snapshots/`
//! and are reviewed like code. After an intended change, write them again:
//! `UPDATE_SNAPSHOTS=1 cargo test -p ide-editor-view --test snapshots`,
//! then look at the pictures before committing.

use std::path::{Path, PathBuf};

use ide_editor_view::testing::{Lines, differing, rasterize, scene_summary};
use ide_editor_view::{Action, Colors, Inlay, LineDeco, Motion, Scene, Shared, Style, View};

const W: usize = 480;
const H: usize = 160;
/// A picture passes when at most this fraction of pixels differ by more
/// than [`CHANNEL`] in a colour channel (anti-aliasing and hinting drift).
const TOLERANCE: f64 = 0.01;
const CHANNEL: u8 = 48;

fn light() -> Colors {
    Colors {
        bg: [0xff, 0xff, 0xff, 0xff],
        fg: [0x1f, 0x23, 0x28, 0xff],
        gutter_bg: [0xf6, 0xf8, 0xfa, 0xff],
        gutter_fg: [0x8c, 0x95, 0x9f, 0xff],
        selection: [0xb6, 0xd6, 0xfd, 0xff],
        caret: [0x1f, 0x23, 0x28, 0xff],
        current_line: [0xf1, 0xf3, 0xf5, 0xff],
        hint: [0x6e, 0x77, 0x81, 0xff],
    }
}

/// The sample: syntax colours, a selection, the caret line, an inlay hint
/// and a diagnostic underline.
fn render(colors: Colors) -> (Scene, Vec<u8>, f32, f32) {
    render_with(colors, Style::new(15.0))
}

fn render_with(colors: Colors, style: Style) -> (Scene, Vec<u8>, f32, f32) {
    let text = "fn main() {\n    let total = 1 + 2; // sum\n    println!(\"{total}\");\n}\n";
    let mut src = Lines::new(text);
    let mut d = LineDeco::default();
    d.spans.push((4..7, [0xcf, 0x8e, 0x6d, 0xff]));
    d.spans.push((23..29, [0x7a, 0x7e, 0x85, 0xff]));
    d.underlines.push((8..13, [0xf7, 0x54, 0x64, 0xff]));
    d.inlays.push(Inlay {
        at: 13,
        text: ": i32".into(),
        color: [0x86, 0x8a, 0x91, 0xff],
        caret_before: false,
        underline: false,
        background: None,
        swatch: None,
    });
    src.deco.push((1, d));
    let mut sh = Shared::new(style, colors);
    let mut view = View::new();
    view.set_size(W as f32, H as f32);
    view.act(&mut sh, &src, Action::Move(Motion::Down, false));
    for _ in 0..8 {
        view.act(&mut sh, &src, Action::Move(Motion::Right, true));
    }
    let mut scene = Scene::default();
    view.paint(&mut sh, &src, &mut scene);
    let px = rasterize(&scene, &sh.atlas, W, H, true);
    (scene, px, sh.char_w, sh.style.row_h)
}

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots")
}

fn update() -> bool {
    std::env::var_os("UPDATE_SNAPSHOTS").is_some()
}

fn read_png(path: &Path) -> Vec<u8> {
    let decoder = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
    ));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!((info.width as usize, info.height as usize), (W, H));
    assert_eq!(info.color_type, png::ColorType::Rgba);
    buf.truncate(info.buffer_size());
    buf
}

fn write_png(path: &Path, px: &[u8]) {
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), W as u32, H as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(px).unwrap();
}

/// Compare with the stored scene; `Err` says how it differs.
fn scene_matches(name: &str, summary: &str) -> Result<(), String> {
    let path = dir().join(format!("{name}.scene"));
    if update() {
        std::fs::write(&path, summary).unwrap();
        return Ok(());
    }
    // LF by .gitattributes; a checkout that converted anyway still compares.
    let want = std::fs::read_to_string(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .replace("\r\n", "\n");
    if want == summary {
        return Ok(());
    }
    let diff: Vec<String> = want
        .lines()
        .zip(summary.lines())
        .filter(|(a, b)| a != b)
        .take(5)
        .map(|(a, b)| format!("  stored: {a}\n  now:    {b}"))
        .collect();
    Err(format!(
        "{name} scene differs ({} lines stored, {} now):\n{}",
        want.lines().count(),
        summary.lines().count(),
        diff.join("\n")
    ))
}

fn picture_matches(name: &str, px: &[u8]) -> Result<(), String> {
    let path = dir().join(format!("{name}.png"));
    if update() {
        write_png(&path, px);
        return Ok(());
    }
    let fraction = differing(&read_png(&path), px, CHANNEL);
    if fraction <= TOLERANCE {
        Ok(())
    } else {
        Err(format!(
            "{name} picture: {:.2}% of pixels differ (tolerance {:.2}%)",
            fraction * 100.0,
            TOLERANCE * 100.0
        ))
    }
}

#[test]
fn the_editor_matches_its_snapshots_in_both_themes() {
    for (name, colors) in [
        ("editor-dark", Colors::default()),
        ("editor-light", light()),
    ] {
        let (scene, px, char_w, row_h) = render(colors);
        scene_matches(name, &scene_summary(&scene, char_w, row_h)).unwrap();
        if cfg!(target_os = "linux") {
            picture_matches(name, &px).unwrap();
        }
    }
}

/// The snapshots catch a broken view: here the selection is drawn in the
/// background colour, so it cannot be seen.
#[test]
fn a_broken_view_fails_both_snapshots() {
    if update() {
        return;
    }
    let broken = Colors {
        selection: Colors::default().bg,
        ..Colors::default()
    };
    let (scene, px, char_w, row_h) = render(broken);
    let err = scene_matches("editor-dark", &scene_summary(&scene, char_w, row_h)).unwrap_err();
    assert!(err.contains("scene differs"), "{err}");
    if cfg!(target_os = "linux") {
        let err = picture_matches("editor-dark", &px).unwrap_err();
        assert!(err.contains("of pixels differ"), "{err}");
    }
}

/// The scene snapshot holds with another monospace font: a font without
/// the default's ligatures (`//` is one glyph in JetBrains Mono) and with
/// other bearings gives the same summary. On a system without DejaVu Sans
/// Mono the generic monospace font stands in, which is also a different
/// font from the default list's first choice there.
#[test]
fn the_scene_snapshot_does_not_depend_on_the_font() {
    if update() {
        return;
    }
    let mut style = Style::new(15.0);
    style.family = "DejaVu Sans Mono, Liberation Mono, monospace".into();
    let (scene, _, char_w, row_h) = render_with(Colors::default(), style);
    scene_matches("editor-dark", &scene_summary(&scene, char_w, row_h)).unwrap();
}
