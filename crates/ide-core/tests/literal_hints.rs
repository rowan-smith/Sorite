//! Literal Hints (P4E-040) through the core: its settings, edits, bounds
//! and cost, and nothing left when it is off.

use std::fs;
use std::time::Instant;

use ide_core::config::ConfigPaths;
use ide_core::contracts::decorations::{ComputedKind, MAX_PER_LINE};
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::extensions::settings::{SettingData, SettingLayer};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};

const ID: &str = "sorite.literal-hints";
const CODE: &str = "if status_code == 404 {}\nlet timeout_ms = 90_000;\nlet max_bytes = 2048;\nlet created_at_ms = 1_700_000_000_000;\n";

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

fn hints(ide: &Ide, doc: DocumentId) -> Vec<String> {
    let lines = ide.document(doc).unwrap().text.len_lines();
    let mut found: Vec<_> = ide
        .decorations(doc, 0..lines)
        .into_iter()
        .filter_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Explained { meaning, value }) => {
                Some((d.range.start, meaning.explain(value.into()).unwrap()))
            }
            _ => None,
        })
        .collect();
    found.sort();
    found.into_iter().map(|f| f.1).collect()
}

#[test]
fn each_kind_can_be_turned_off_and_edits_show_at_once() {
    let (_dir, mut ide, doc) = open("a.rs", CODE);
    let all = [
        "Not Found",
        "1 min 30 s",
        "2 KiB",
        "2023-11-14 22:13:20 UTC",
    ];
    assert_eq!(hints(&ide, doc), all);
    for (setting, gone) in [
        ("statuses", 0),
        ("durations", 1),
        ("sizes", 2),
        ("times", 3),
    ] {
        let mut set = |on| {
            ide.set_extension_setting(ID, setting, SettingLayer::User, SettingData::Bool(on))
                .unwrap();
            hints(&ide, doc)
        };
        let mut left = all.to_vec();
        left.remove(gone);
        assert_eq!(set(false), left, "{setting}");
        assert_eq!(set(true), all);
    }
    let at = CODE.find("90_000").unwrap();
    ide.set_selection(doc, Selection::new(at, at + 1));
    ide.edit(doc, EditCommand::Insert("12".into()));
    assert_eq!(hints(&ide, doc)[1], "2 min");
}

#[test]
fn off_nothing_of_it_is_left() {
    let (_dir, mut ide, doc) = open("a.rs", CODE);
    assert_eq!(hints(&ide, doc).len(), 4);
    assert!(!ide.decoration_caches().is_empty());
    ide.set_extension_enabled(ID, false).unwrap();
    assert!(hints(&ide, doc).is_empty());
    assert!(ide.decoration_caches().is_empty());
}

#[test]
fn a_line_has_a_bounded_number_of_hints() {
    for times in [400, 20_000] {
        let text = format!("[{}]", "{\"waitMs\": 90000},".repeat(times));
        let (_dir, ide, doc) = open("a.json", &text);
        assert!(hints(&ide, doc).len() <= MAX_PER_LINE);
    }
}

/// `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_finding_numbers_costs() {
    let text =
        "    let timeout_ms = 90_000; let max_bytes = 10 * 1024 * 1024; f(1, 2);\n".repeat(50_000);
    let (_dir, mut ide, doc) = open("a.rs", &text);
    for (name, first) in [("top", 0), ("middle", 25_000)] {
        let t = Instant::now();
        while ide.decorations(doc, first..first + 60).len() < 120 {
            ide.poll(Instant::now());
            assert!(t.elapsed().as_secs() < 30, "{name}");
        }
        println!(
            "{name}: there after {:.1} ms",
            t.elapsed().as_secs_f64() * 1e3
        );
        let mut ms: Vec<f64> = (0..50)
            .map(|_| {
                let at = ide.document(doc).unwrap().text.line_to_char(first);
                ide.set_selection(doc, Selection::caret(at));
                ide.edit(doc, EditCommand::Insert(" ".into()));
                let t = Instant::now();
                assert!(ide.decorations(doc, first..first + 60).len() >= 120);
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        ms.sort_by(f64::total_cmp);
        println!("{name}: median {:.2} ms, most {:.2} ms", ms[25], ms[49]);
    }
}
