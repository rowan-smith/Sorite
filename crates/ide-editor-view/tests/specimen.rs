//! Text in a font that is not installed: shaped, drawn, and harmless when
//! the font is damaged. The fonts are those of the Font Inspector's tests.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_editor_view::specimen::{Drawn, MAX_PIXELS, MAX_TEXT, Setting, Specimen};

fn file(name: &str) -> Vec<u8> {
    let at = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../extensions/productivity/font-inspector/tests/fixtures/"
    );
    std::fs::read(format!("{at}{name}")).unwrap()
}

fn open(bytes: Vec<u8>) -> Option<Specimen> {
    Specimen::new(Arc::new(bytes))
}

fn at(px: f32) -> Setting {
    Setting {
        px,
        ink: [10, 20, 30],
        ..Setting::default()
    }
}

/// How much is covered, in whole pixels.
fn covered(drawn: &Drawn) -> f64 {
    let all: u64 = drawn.rgba.chunks_exact(4).map(|p| u64::from(p[3])).sum();
    all as f64 / 255.0
}

#[test]
fn text_is_drawn_with_the_font_and_no_other() {
    for name in ["boxes.ttf", "curves.otf"] {
        let mut font = open(file(name)).unwrap();
        let a = font.draw("A", &at(100.0));
        assert_eq!((a.glyphs, a.missing, a.cut), (1, 0, false), "{name}");
        // A frame of 340 by 500 units, 60 thick.
        let frame = 34.0 * 50.0 - 22.0 * 38.0;
        let off = covered(&a) / frame;
        assert!((0.97..1.03).contains(&off), "{name}: {off}");
        let ink = a.rgba.chunks_exact(4).find(|p| p[3] == 255).unwrap();
        assert_eq!(ink[..3], [10, 20, 30]);
        // What it lacks is said, and no installed font steps in.
        let lacks = font.draw("AZ", &at(100.0));
        assert_eq!((lacks.glyphs, lacks.missing), (2, 1), "{name}");
        // Twice as large, four times as much.
        let twice = covered(&font.draw("A", &at(200.0))) / covered(&a);
        assert!((3.9..4.1).contains(&twice), "{name}: {twice}");
    }
}

#[test]
fn features_and_axes_change_what_is_drawn() {
    let mut font = open(file("boxes.ttf")).unwrap();
    let plain = font.draw("fi", &at(40.0));
    assert_eq!(plain.glyphs, 1, "one ligature");
    let mut off = at(40.0);
    off.features = vec![(*b"liga", false)];
    assert_eq!(font.draw("fi", &off).glyphs, 2);
    let mut set = at(40.0);
    set.features = vec![(*b"ss01", true)];
    assert_eq!(font.draw("A", &set).rgba, font.draw("B", &at(40.0)).rgba);

    let mut font = open(file("axes.ttf")).unwrap();
    let mut heavy = at(100.0);
    heavy.axes = vec![(*b"wght", 700.0)];
    let (thin, thick) = (font.draw("A", &at(100.0)), font.draw("A", &heavy));
    // 200 units wider above and below: 2 times 20 by 6 pixels.
    let more = covered(&thick) - covered(&thin);
    assert!(more > 100.0, "{more}");
    heavy.axes = vec![(*b"wght", 400.0)];
    assert_eq!(font.draw("A", &heavy), thin);
}

#[test]
fn lines_break_and_drawings_have_a_largest_size() {
    let mut font = open(file("boxes.ttf")).unwrap();
    let one = font.draw("A A A A A A", &at(20.0));
    let mut narrow = at(20.0);
    narrow.width = Some(25.0);
    let several = font.draw("A A A A A A", &narrow);
    assert!(several.height > one.height * 2 && several.width < one.width);
    let long = font.draw(&"AB ".repeat(MAX_TEXT), &at(500.0));
    assert!(long.cut && long.rgba.len() <= MAX_PIXELS * 4);
    let nothing = font.draw("", &at(20.0));
    assert_eq!((nothing.glyphs, covered(&nothing)), (0, 0.0));
}

#[test]
fn a_damaged_font_ends_nothing() {
    let mut seed = 0x5EED_u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let (mut drawn, mut refused, mut ended) = (0, 0, 0);
    for name in ["boxes.ttf", "axes.ttf", "curves.otf"] {
        let whole = file(name);
        for _ in 0..400 {
            let mut bytes = whole.clone();
            for _ in 0..1 + below(4) {
                let at = below(bytes.len());
                bytes[at] = [0, 0xFF, 0x7F, 0x80, below(256) as u8][below(5)];
            }
            let started = Instant::now();
            let result = std::panic::catch_unwind(|| {
                let mut font = open(bytes)?;
                let mut setting = at(30.0);
                setting.axes = vec![(*b"wght", 550.0)];
                Some(font.draw("ABfi é\u{5d0}🙂", &setting))
            });
            match result {
                Ok(Some(d)) => {
                    assert!(d.rgba.len() <= MAX_PIXELS * 4);
                    drawn += 1;
                }
                Ok(None) => refused += 1,
                // The caller catches it too.
                Err(_) => ended += 1,
            }
            assert!(started.elapsed() < Duration::from_secs(5));
        }
    }
    eprintln!("{drawn} drawn, {refused} refused, {ended} ended in a panic");
    assert!(drawn > 300);
}

#[test]
fn a_thread_draws_what_is_wanted_last() {
    use ide_editor_view::specimen_thread::{Job, Painter};
    let (tell, told) = std::sync::mpsc::channel();
    let painter = |name: &str| {
        let tell = tell.clone();
        Painter::new(Arc::new(file(name)), move || {
            let _ = tell.send(());
        })
    };
    let wait = || told.recv_timeout(Duration::from_secs(30)).unwrap();
    let text = |text: &str| Job::Text {
        text: text.into(),
        setting: at(20.0),
    };
    let p = painter("boxes.ttf");
    for i in 0..500 {
        p.want([text(&format!("A{i}"))]);
    }
    let mut done = Vec::new();
    while done.last().is_none_or(|(job, _)| *job != text("A499")) {
        wait();
        done.extend(p.take());
    }
    assert!(!p.busy() && p.broken().is_none());
    let alone = open(file("boxes.ttf")).unwrap().draw("A499", &at(20.0));
    assert_eq!(done.last().unwrap().1, alone);

    // Cells show the same shapes, and say what the font lacks.
    while told.try_recv().is_ok() {}
    p.want([Job::Cells {
        characters: ['A', 'Z'].into(),
        cell: [40, 50],
        setting: at(20.0),
    }]);
    wait();
    let (_, row) = p.take().remove(0);
    assert_eq!((row.width, row.height, row.missing), (80, 50, 1));
    let a = open(file("boxes.ttf")).unwrap().draw("A", &at(20.0));
    let first: f64 = (row.rgba.chunks_exact(4).enumerate())
        .filter(|(i, _)| i % 80 < 40)
        .map(|(_, p)| f64::from(p[3]) / 255.0)
        .sum();
    assert!((first - covered(&a)).abs() < 0.01);

    // What is no font ends with a reason, and the thread ends with its owner.
    drop(p);
    wait();
    let p = Painter::new(Arc::new(b"no font".to_vec()), || {});
    let start = Instant::now();
    while p.broken().is_none() && start.elapsed() < Duration::from_secs(30) {
        std::thread::yield_now();
    }
    assert!(p.broken().unwrap().contains("no font"));
}

/// `SORITE_FONTS` names font files, one on each line of a file.
#[test]
#[ignore = "a measurement: run it alone, with --nocapture"]
fn what_it_costs() {
    let list = std::fs::read_to_string(std::env::var("SORITE_FONTS").unwrap()).unwrap();
    for path in list.lines() {
        let bytes = std::fs::read(path).unwrap();
        let size = bytes.len() / 1024;
        let start = Instant::now();
        let mut font = open(bytes).unwrap();
        let text = "The quick brown fox jumps over the lazy dog\n0123456789 Il1| O0o {}[]()";
        let sizes = [12.0, 16.0, 20.0, 28.0, 40.0, 64.0];
        let all = |font: &mut Specimen| {
            for px in sizes {
                let mut setting = at(px * 2.0);
                setting.width = Some(1300.0);
                font.draw(text, &setting);
            }
        };
        all(&mut font);
        let first = start.elapsed();
        let start = Instant::now();
        all(&mut font);
        let again = start.elapsed();
        let start = Instant::now();
        for c in ('!'..='~').chain('À'..='ÿ').chain('А'..='я') {
            font.draw(c.encode_utf8(&mut [0; 4]), &at(48.0));
        }
        println!(
            "{path} {size} KiB: first {first:.1?}, next {again:.1?}, 222 characters {:.1?}",
            start.elapsed()
        );
    }
}
