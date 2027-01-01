//! Colour Preview (P4E-027) through the core: which files have samples,
//! its settings, edits, its bounds, and nothing left when it is off.

use std::fs;
use std::time::Instant;

use ide_core::config::ConfigPaths;
use ide_core::contracts::decorations::{ComputedKind, MAX_PER_LINE, SwatchPlace};
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::extensions::settings::{SettingData, SettingLayer};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

const ID: &str = "sorite.colour-preview";

fn ide(files: &[(&str, &str)]) -> (tempfile::TempDir, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::create_dir_all(base.join("work")).unwrap();
    for (name, text) in files {
        fs::write(base.join("work").join(name), text).unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&base.join("work")).unwrap();
    // On from the start; the tests look at this extension's work alone.
    ide.set_extension_enabled("sorite.todo-highlights", false)
        .unwrap();
    ide.set_extension_enabled(ID, true).unwrap();
    (dir, ide)
}

fn open(ide: &mut Ide, name: &str) -> DocumentId {
    let root = ide.workspace().unwrap().root().to_path_buf();
    ide.open_file(&root.join(name)).unwrap()
}

/// The texts that have a sample, and where it stands.
fn samples(ide: &Ide, doc: DocumentId) -> Vec<(String, SwatchPlace)> {
    let text = &ide.document(doc).unwrap().text;
    let mut found: Vec<_> = ide
        .decorations(doc, 0..text.len_lines())
        .into_iter()
        .filter_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Swatch { place, .. }) => {
                Some((d.range.start, text.slice_to_string(d.range), place))
            }
            _ => None,
        })
        .collect();
    found.sort_by_key(|f| f.0);
    found
        .into_iter()
        .map(|(_, text, place)| (text, place))
        .collect()
}

fn texts(ide: &Ide, doc: DocumentId) -> Vec<String> {
    samples(ide, doc).into_iter().map(|s| s.0).collect()
}

#[test]
fn each_kind_of_file_has_the_colours_it_writes() {
    let (_dir, mut ide) = ide(&[
        ("a.css", "/* #111 */ #red { color: #222; margin: red-ish }"),
        ("a.scss", "$x: #333; // #444"),
        ("a.html", "<p style=\"color: tan\">red</p>"),
        ("a.svg", "<path fill=\"#555\"/>"),
        ("a.json", "{\"c\": \"#666666\"}"),
        ("a.txt", "#777777"),
    ]);
    for (name, expected) in [
        ("a.css", vec!["#222"]),
        ("a.scss", vec!["#333"]),
        ("a.html", vec!["tan"]),
        ("a.svg", vec!["#555"]),
        ("a.json", vec!["#666666"]),
        ("a.txt", vec![]),
    ] {
        let doc = open(&mut ide, name);
        assert_eq!(texts(&ide, doc), expected, "{name}");
    }
}

#[test]
fn settings_and_edits_show_at_once() {
    let (_dir, mut ide) = ide(&[("a.css", "a { color: red; fill: #123 }\n")]);
    let doc = open(&mut ide, "a.css");
    assert_eq!(texts(&ide, doc), ["red", "#123"]);
    ide.set_extension_setting(
        ID,
        "place",
        SettingLayer::User,
        SettingData::Text("both".into()),
    )
    .unwrap();
    assert!(samples(&ide, doc).iter().all(|s| s.1 == SwatchPlace::Both));
    ide.set_extension_setting(ID, "names", SettingLayer::User, SettingData::Bool(false))
        .unwrap();
    assert_eq!(texts(&ide, doc), ["#123"]);
    // An open comment before them: no colours are left.
    ide.set_selection(doc, Selection::caret(0));
    ide.edit(doc, EditCommand::Insert("/* ".into()));
    assert_eq!(texts(&ide, doc), Vec::<String>::new());
    ide.undo(doc);
    assert_eq!(texts(&ide, doc), ["#123"]);
}

#[test]
fn off_nothing_of_it_is_left() {
    let (_dir, mut ide) = ide(&[("a.css", "a { color: red }\n")]);
    let doc = open(&mut ide, "a.css");
    assert_eq!(texts(&ide, doc), ["red"]);
    assert!(!ide.decoration_caches().is_empty());
    ide.set_extension_enabled(ID, false).unwrap();
    assert_eq!(texts(&ide, doc), Vec::<String>::new());
    assert!(ide.decoration_caches().is_empty());
}

#[test]
fn a_line_has_a_bounded_number_of_samples() {
    let long = "a{color:#123}".repeat(400);
    let longer = "a{color:#123}".repeat(20_000);
    let (_dir, mut ide) = ide(&[("a.css", &long), ("b.css", &longer)]);
    for name in ["a.css", "b.css"] {
        let doc = open(&mut ide, name);
        let count = texts(&ide, doc).len();
        assert!(count <= MAX_PER_LINE, "{name}: {count}");
    }
}

/// `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_finding_colours_costs() {
    let rule = ".a { color: #123456; background: rgb(1 2 3 / 50%); border: 1px solid tan }\n";
    let sheet = rule.repeat(50_000);
    let (_dir, mut ide) = ide(&[("a.css", &sheet)]);
    let doc = open(&mut ide, "a.css");
    for (name, first) in [("top", 0), ("middle", 25_000), ("end", 49_940)] {
        // Far from the top, the lines before are read first, a part at a time.
        let t = Instant::now();
        let mut rounds = 0;
        while ide.decorations(doc, first..first + 60).len() < 180 {
            ide.poll(Instant::now());
            rounds += 1;
            assert!(rounds < 10_000, "{name}");
        }
        println!(
            "{name}: there after {rounds} rounds, {:.1} ms",
            t.elapsed().as_secs_f64() * 1e3
        );
        let mut ms = Vec::new();
        for _ in 0..50 {
            // An edit on the screen, then what the screen asks for.
            let at = ide.document(doc).unwrap().text.line_to_char(first);
            ide.set_selection(doc, Selection::caret(at));
            ide.edit(doc, EditCommand::Insert(" ".into()));
            let t = Instant::now();
            let found = ide.decorations(doc, first..first + 60).len();
            ms.push(t.elapsed().as_secs_f64() * 1e3);
            assert!(found >= 180, "{name}: {found}");
        }
        let all = ms.clone();
        ms.sort_by(f64::total_cmp);
        println!(
            "{name}: first {:.2} ms, median {:.2} ms, most {:.2} ms",
            all[0], ms[25], ms[49]
        );
    }
}
