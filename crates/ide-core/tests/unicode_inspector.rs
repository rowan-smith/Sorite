//! Unicode Inspector (P4E-050) through the core: its settings, edits,
//! bounds and cost, and nothing left when it is off.

use std::fs;
use std::time::Instant;

use ide_core::config::ConfigPaths;
use ide_core::contracts::characters::label;
use ide_core::contracts::decorations::{ComputedKind, MAX_PER_LINE};
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::extensions::settings::{SettingData, SettingLayer};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

const ID: &str = "sorite.unicode-inspector";
const CODE: &str = "let a\u{200b} = 1;\nlet b\u{a0}= 2;\nlet p\u{430}ss = 3; // \u{43f}\u{430}\n";

fn open(name: &str, text: &str) -> (tempfile::TempDir, Ide, DocumentId) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::create_dir_all(base.join("work")).unwrap();
    fs::write(base.join("work").join(name), text).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&base.join("work")).unwrap();
    // On from the start; the tests look at this extension's work alone.
    ide.set_extension_enabled("sorite.todo-highlights", false)
        .unwrap();
    ide.set_extension_enabled(ID, true).unwrap();
    let doc = ide.open_file(&base.join("work").join(name)).unwrap();
    (dir, ide, doc)
}

/// Where the marked characters are, and their labels.
fn marked(ide: &Ide, doc: DocumentId) -> Vec<(usize, String)> {
    let lines = ide.document(doc).unwrap().text.len_lines();
    let mut found: Vec<_> = ide
        .decorations(doc, 0..lines)
        .into_iter()
        .filter_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Suspect { character, .. }) => {
                assert_eq!(d.range.len(), 1);
                let there = ide
                    .document(doc)
                    .unwrap()
                    .text
                    .slice_to_string(d.range.clone());
                assert_eq!(there, character.to_string());
                Some((d.range.start, label(character)))
            }
            _ => None,
        })
        .collect();
    found.sort();
    found
}

fn labels(ide: &Ide, doc: DocumentId) -> Vec<String> {
    marked(ide, doc).into_iter().map(|m| m.1).collect()
}

#[test]
fn each_kind_can_be_turned_off_and_edits_show_at_once() {
    let (_dir, mut ide, doc) = open("a.rs", CODE);
    let all = ["ZWSP", "NBSP", "U+0430"];
    assert_eq!(labels(&ide, doc), all);
    for (gone, setting) in ["hidden", "spaces", "letters"].into_iter().enumerate() {
        let mut set = |on| {
            ide.set_extension_setting(ID, setting, SettingLayer::User, SettingData::Bool(on))
                .unwrap();
            labels(&ide, doc)
        };
        let mut left = all.to_vec();
        left.remove(gone);
        assert_eq!(set(false), left, "{setting}");
        assert_eq!(set(true), all);
    }
    ide.set_selection(doc, Selection::new(5, 6));
    ide.edit(doc, EditCommand::Backspace);
    assert_eq!(labels(&ide, doc), all[1..]);
}

/// A file of no known language is read too, and prose keeps its spaces.
#[test]
fn every_kind_of_file_is_read() {
    for (name, expected) in [
        ("a.py", ["ZWSP", "NBSP"].as_slice()),
        ("a.md", &["ZWSP"]),
        ("notes.txt", &["ZWSP"]),
        ("unknown.zzz", &["ZWSP"]),
    ] {
        let (_dir, ide, doc) = open(name, "a\u{200b} 10\u{a0}km\n");
        assert_eq!(labels(&ide, doc), expected, "{name}");
    }
}

#[test]
fn off_nothing_of_it_is_left() {
    let (_dir, mut ide, doc) = open("a.rs", CODE);
    assert_eq!(marked(&ide, doc).len(), 3);
    assert!(!ide.decoration_caches().is_empty());
    ide.set_extension_enabled(ID, false).unwrap();
    assert!(marked(&ide, doc).is_empty());
    assert!(ide.decoration_caches().is_empty());
}

#[test]
fn a_line_has_a_bounded_number_of_marks() {
    for times in [400, 100_000] {
        let (_dir, ide, doc) = open("a.txt", &"x\u{200b}".repeat(times));
        assert!(marked(&ide, doc).len() <= MAX_PER_LINE);
    }
}

/// `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_looking_at_characters_costs() {
    let plain = "    let timeout = compute(alpha, beta) + 10; // ordinary text\n";
    let marked =
        "    let a\u{200b} = \"10\u{a0}km\"; // \u{43f}\u{440}\u{43e}\u{441}\u{442}\u{43e}\n";
    for (kind, text, each) in [("plain", plain, 0), ("marked", marked, 2)] {
        let (_dir, mut ide, doc) = open("a.rs", &text.repeat(50_000));
        for (name, first) in [("top", 0), ("middle", 25_000)] {
            let suspects = |ide: &Ide| {
                let found = ide.decorations(doc, first..first + 60).into_iter();
                let kinds = found.map(|d| d.kind);
                kinds
                    .filter(|k| matches!(k, DecorationKind::Computed(ComputedKind::Suspect { .. })))
                    .count()
            };
            let t = Instant::now();
            while suspects(&ide) < 60 * each {
                ide.poll(Instant::now());
                assert!(t.elapsed().as_secs() < 30, "{kind} {name}");
            }
            let there = t.elapsed().as_secs_f64() * 1e3;
            let mut ms: Vec<f64> = (0..50)
                .map(|_| {
                    let at = ide.document(doc).unwrap().text.line_to_char(first);
                    ide.set_selection(doc, Selection::caret(at));
                    ide.edit(doc, EditCommand::Insert(" ".into()));
                    let t = Instant::now();
                    assert_eq!(suspects(&ide), 60 * each);
                    t.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            println!(
                "{kind} {name}: there after {there:.1} ms; median {:.2} ms, most {:.2} ms",
                ms[25], ms[49]
            );
        }
    }
}
