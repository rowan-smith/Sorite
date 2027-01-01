//! Explain Number (P4E-040), through the core with the bundled extension.

use std::fs;

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::text::Selection;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::numbers::{EXTENSION, explain};

const CODE: &str = "const TIMEOUT_MS: u64 = 90_000;\nlet x = 1700000000;\nlet m = 0xff;\nlet t = \"2027-03-28T02:30:00+01:00\";\nlet u = \"2027-03-28 02:30\";\nlet f = 1.5e3; // word\n";

fn open() -> (tempfile::TempDir, Ide, DocumentId) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::create_dir_all(base.join("work")).unwrap();
    fs::write(base.join("work/a.rs"), CODE).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&base.join("work")).unwrap();
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    let doc = ide.open_file(&base.join("work/a.rs")).unwrap();
    (dir, ide, doc)
}

fn at(ide: &Ide, doc: DocumentId, what: &str) -> Vec<String> {
    let offset = CODE.find(what).unwrap() + 1;
    explain(ide, doc, offset)
        .map(|e| {
            let lines = e.readings.iter().map(|(n, t)| format!("{n}: {t}"));
            [e.source.clone()].into_iter().chain(lines).collect()
        })
        .unwrap_or_default()
}

#[test]
fn what_the_code_says_comes_first() {
    let (_dir, ide, doc) = open();
    let found = at(&ide, doc, "90_000");
    assert_eq!(found[..2], ["90_000", "Milliseconds: 1 min 30 s"]);
    assert!(found.contains(&"Bytes, by 1,000: 90 kB".to_owned()));
    assert_eq!(found.iter().filter(|l| l.starts_with("Milli")).count(), 1);
}

#[test]
fn a_number_without_a_unit_shows_its_readings() {
    let (_dir, ide, doc) = open();
    let found = at(&ide, doc, "1700000000");
    assert_eq!(found[1], "Seconds since 1970: 2023-11-14 22:13:20 UTC");
    assert!(!found.iter().any(|l| l.starts_with("Milliseconds since")));
    let found = at(&ide, doc, "0xff");
    assert_eq!(found[..2], ["0xff", "Decimal: 255"]);
    assert!(found.contains(&"Binary: 0b11111111".to_owned()));
}

#[test]
fn dates_with_and_without_a_zone() {
    let (_dir, ide, doc) = open();
    assert_eq!(
        at(&ide, doc, "27-03-28T"),
        [
            "2027-03-28T02:30:00+01:00",
            "In UTC: 2027-03-28 01:30:00 UTC",
            "Seconds since 1970: 1806197400",
            "Milliseconds since 1970: 1806197400000"
        ]
    );
    let found = at(&ide, doc, "27-03-28 0");
    assert_eq!(found[1], "No zone given: as UTC: 2027-03-28 02:30:00 UTC");
}

#[test]
fn what_is_no_whole_number_has_no_explanation() {
    let (_dir, mut ide, doc) = open();
    assert!(at(&ide, doc, "word").is_empty());
    assert!(at(&ide, doc, "5e3").is_empty());
    // A part that is selected is what is asked about.
    let start = CODE.find("1700000000").unwrap();
    ide.set_selection(doc, Selection::new(start, start + 3));
    assert_eq!(explain(&ide, doc, start + 1).unwrap().source, "170");
}
