//! Changing a colour that a file writes (P4E-027), through the core with
//! the bundled extension on.

use std::fs;

use ide_core::config::ConfigPaths;
use ide_core::contracts::colour::Notation;
use ide_core::documents::DocumentId;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::colours::{Change, at, from_hsv, on_lines, to_hsv};

const SHEET: &str = ".a {\n  color: #FFF;\n  background: rgb(0, 0, 255);\n}\n.b { color: tan; fill: lch(50 80 10) }\n.c { color: red; stroke: #0008; fill: gold }\n";

fn open(on: bool, text: &str) -> (tempfile::TempDir, Ide, DocumentId) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::create_dir_all(base.join("work")).unwrap();
    fs::write(base.join("work/a.css"), text).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&base.join("work")).unwrap();
    // On from the start; the tests look at this extension's work alone.
    ide.set_extension_enabled("sorite.todo-highlights", false)
        .unwrap();
    if on {
        ide.set_extension_enabled("sorite.colour-preview", true)
            .unwrap();
    }
    let doc = ide.open_file(&base.join("work/a.css")).unwrap();
    (dir, ide, doc)
}

fn text(ide: &Ide, doc: DocumentId) -> String {
    let text = &ide.document(doc).unwrap().text;
    text.slice_to_string(0..text.len_chars())
}

fn begin(ide: &Ide, doc: DocumentId, what: &str) -> Change {
    Change::begin(ide, doc, SHEET.find(what).unwrap()).unwrap()
}

#[test]
fn off_there_are_no_colours() {
    let (_dir, ide, doc) = open(false, SHEET);
    assert!(on_lines(&ide, doc, 0..9).is_empty());
    assert!(ide.decoration_caches().is_empty());
}

#[test]
fn a_change_keeps_the_notation_and_is_one_step() {
    let (_dir, mut ide, doc) = open(true, SHEET);
    assert_eq!(on_lines(&ide, doc, 0..9).len(), 7);
    assert!(at(&ide, doc, 3).is_none());

    let mut change = begin(&ide, doc, "#FFF");
    assert_eq!(change.text(), "#FFF", "nothing chosen yet");
    change.colour = [0xab, 0xcd, 0xef, 255];
    assert_eq!(change.text(), "#ABCDEF");
    change.apply(&mut ide).unwrap();
    assert_eq!(text(&ide, doc), SHEET.replace("#FFF", "#ABCDEF"));
    // The text the change knew is gone.
    assert!(change.apply(&mut ide).unwrap_err().contains("meanwhile"));
    ide.undo(doc);
    assert_eq!(text(&ide, doc), SHEET);

    let mut change = begin(&ide, doc, "rgb(0");
    change.notation = Notation::Hsl;
    assert_eq!(change.text(), "hsl(240 100% 50%)");
    change.colour[3] = 128;
    assert_eq!(change.text(), "hsl(240 100% 50% / 0.502)");
    assert!(!change.can(Notation::Named));
    let lch = begin(&ide, doc, "lch(");
    assert_eq!(lch.notation, Notation::Oklch);
    assert!(lch.text().starts_with("oklch("));
}

#[test]
fn a_stale_place_is_not_written_over() {
    let (_dir, mut ide, doc) = open(true, SHEET);
    let mut change = begin(&ide, doc, "tan");
    change.colour = [1, 2, 3, 255];
    ide.set_selection(doc, Selection::caret(0));
    ide.edit(doc, EditCommand::Insert("/* x */".into()));
    let before = text(&ide, doc);
    assert!(change.apply(&mut ide).is_err());
    assert_eq!(text(&ide, doc), before);
}

#[test]
fn contrast_is_with_the_one_other_colour_of_the_rule() {
    let (_dir, ide, doc) = open(true, SHEET);
    let white = begin(&ide, doc, "#FFF");
    assert_eq!(white.beside, Some(([0, 0, 255, 255], 3)));
    let found = white.contrasts();
    let shown: Vec<String> = found.iter().map(|(n, c)| format!("{n} {c:.2}")).collect();
    assert_eq!(
        shown,
        ["white 1.00", "black 21.00", "#0000ff on line 3 8.59"]
    );
    // Three in one rule: which one it stands on is not known.
    let red = begin(&ide, doc, "red");
    assert_eq!(red.beside, None);
    assert_eq!(red.palette.len(), 7);
    // Text and its background are, whatever the border is.
    let rule = "a { color: #111; border: 1px solid #222; background: #333 }\n\
                b { color: #111; background: linear-gradient(#222, #333); }\n";
    let (_dir2, other, sheet) = open(true, rule);
    let found = on_lines(&other, sheet, 0..2);
    let beside = |i: usize| {
        Change::begin(&other, sheet, found[i].range.start)
            .unwrap()
            .beside
            .map(|b| b.0[0])
    };
    assert_eq!(
        (beside(0), beside(1), beside(2)),
        (Some(0x33), None, Some(0x11))
    );
    assert_eq!(beside(3), None, "a gradient has no one colour");
    let half = begin(&ide, doc, "#0008");
    assert_eq!(half.contrasts().len(), 2);
}

#[test]
fn every_colour_survives_the_picker() {
    for r in (0..=255).step_by(5) {
        for g in (0..=255).step_by(5) {
            for b in (0..=255).step_by(5) {
                let [r, g, b] = [r, g, b].map(|c: i32| c as u8);
                assert_eq!(from_hsv(to_hsv([r, g, b, 255], 0.3)), [r, g, b]);
            }
        }
    }
    assert_eq!(to_hsv([9, 9, 9, 255], 0.3)[0], 0.3, "a grey keeps the hue");
}
