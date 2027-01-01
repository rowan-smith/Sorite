//! Inspect Characters (P4E-050), through the core with the bundled
//! extension.

use std::fs;

use ide_core::config::ConfigPaths;
use ide_core::contracts::characters::Concern;
use ide_core::documents::DocumentId;
use ide_core::text::Selection;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::characters::{EXTENSION, Inspected, MAX_PLACES, MAX_SHOWN, inspect};

fn open(name: &str, text: &str) -> (tempfile::TempDir, Ide, DocumentId) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::create_dir_all(base.join("work")).unwrap();
    fs::write(base.join("work").join(name), text).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&base.join("work")).unwrap();
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    let doc = ide.open_file(&base.join("work").join(name)).unwrap();
    (dir, ide, doc)
}

fn text(ide: &Ide, doc: DocumentId) -> String {
    ide.document(doc).unwrap().text.rope().to_string()
}

fn codes(seen: &Inspected) -> Vec<&str> {
    seen.characters.iter().map(|c| c.code.as_str()).collect()
}

#[test]
fn a_character_says_what_it_is() {
    let (_dir, ide, doc) = open("a.rs", "let p\u{430}ss = 1;\n");
    let seen = inspect(&ide, doc, 5).unwrap();
    let [c] = seen.characters.as_slice() else {
        panic!("{seen:?}");
    };
    assert_eq!(c.name, "CYRILLIC SMALL LETTER A");
    assert_eq!(c.kind, "lowercase letter, Cyrillic");
    assert_eq!(c.escape.as_deref(), Some("\\u{430}"));
    assert_eq!(c.concern, Some(Concern::LookAlike('a')));
    // The caret right after it means it too, as nothing is wrong with `s`.
    assert_eq!(codes(&inspect(&ide, doc, 6).unwrap()), ["U+0430"]);
    assert_eq!(codes(&inspect(&ide, doc, 7).unwrap()), ["U+0073"]);
    // An ordinary one has nothing to change.
    let seen = inspect(&ide, doc, 0).unwrap();
    assert_eq!(codes(&seen), ["U+006C"]);
    assert!(seen.changes.is_empty() && seen.composed.is_none());
    assert_eq!(
        seen.places.len(),
        1,
        "the file's list is there all the same"
    );
}

/// What belongs together is shown together, at the end of a line too.
#[test]
fn marks_and_emoji_stay_whole() {
    let family = "\u{1f469}\u{200d}\u{1f4bb}";
    let (_dir, ide, doc) = open("a.txt", &format!("e\u{301}x{family}\n"));
    assert_eq!(codes(&inspect(&ide, doc, 1).unwrap()), ["U+0065", "U+0301"]);
    let seen = inspect(&ide, doc, 6).unwrap();
    assert_eq!(codes(&seen), ["U+1F469", "U+200D", "U+1F4BB"]);
    assert!(seen.characters.iter().all(|c| c.concern.is_none()));
    assert_eq!(seen.characters[1].shown, "ZWJ");
}

/// Each change is one step to undo, also for what joins its neighbour.
#[test]
fn changes_are_made_and_undone() {
    for (before, at, title, after) in [
        ("p\u{430}ss", 1, "Replace with a", "pass"),
        ("a\u{a0}b", 1, "Replace with a space", "a b"),
        ("a\u{200b}b", 1, "Remove", "ab"),
        ("a\u{200d}b", 0, "Remove", "ab"),
        ("a\u{fe0f}b", 0, "Remove", "ab"),
        ("a\u{202e}b", 1, "Write as \\u{202E}", "a\\u{202E}b"),
    ] {
        let (_dir, mut ide, doc) = open("a.rs", before);
        let seen = inspect(&ide, doc, at).unwrap();
        let change = seen.changes.iter().find(|(_, c)| c.title == title);
        let change = change
            .unwrap_or_else(|| panic!("{title}: {seen:?}"))
            .1
            .clone();
        change.apply(&mut ide).unwrap();
        assert_eq!(text(&ide, doc), after);
        assert!(change.apply(&mut ide).is_err(), "the text is another now");
        assert_eq!(text(&ide, doc), after);
        ide.undo(doc);
        assert_eq!(text(&ide, doc), before);
    }
}

#[test]
fn a_selection_can_be_composed() {
    let (_dir, mut ide, doc) = open("a.txt", "cafe\u{301} cafe\u{301}\n");
    ide.set_selection(doc, Selection::new(0, 5));
    let seen = inspect(&ide, doc, 2).unwrap();
    assert_eq!(seen.characters.len(), 5);
    seen.composed.unwrap().apply(&mut ide).unwrap();
    assert_eq!(text(&ide, doc), "caf\u{e9} cafe\u{301}\n");
}

/// The whole file is listed, with the places the editor marks.
#[test]
fn the_files_places_are_listed_and_bounded() {
    let code = "ok\r\n\u{43f}\u{430} a\u{200b}\r\n\r\nx\u{202e}\r\n";
    let (_dir, ide, doc) = open("a.rs", &format!("\u{feff}{code}"));
    let seen = inspect(&ide, doc, 0).unwrap();
    assert!(seen.mark && !seen.cut);
    let places: Vec<_> = seen
        .places
        .iter()
        .map(|p| (p.line, p.code.as_str()))
        .collect();
    assert_eq!(places, [(2, "U+200B"), (4, "U+202E")]);
    for place in &seen.places {
        let there = ide
            .document(doc)
            .unwrap()
            .text
            .slice_to_string(place.at..place.at + 1);
        assert_eq!(
            format!("U+{:04X}", there.chars().next().unwrap() as u32),
            place.code
        );
    }
    let (_dir, mut ide, doc) = open("b.rs", &"x\u{200b}\n".repeat(1000));
    ide.select_all(doc);
    let seen = inspect(&ide, doc, 0).unwrap();
    assert_eq!((seen.places.len(), seen.cut), (MAX_PLACES, true));
    assert_eq!(
        (seen.characters.len(), seen.more),
        (MAX_SHOWN, 3000 - MAX_SHOWN)
    );
    // A place after the last one listed says all the same what it is.
    ide.set_selection(doc, Selection::caret(0));
    let seen = inspect(&ide, doc, 2998).unwrap();
    assert_eq!(seen.characters[0].concern, Some(Concern::Invisible));
}

/// How each language writes a character by its number.
#[test]
fn escapes_follow_the_language() {
    for (name, expected) in [
        ("a.rs", Some("\\u{1F600}")),
        ("a.ts", Some("\\u{1F600}")),
        ("a.json", Some("\\uD83D\\uDE00")),
        ("a.py", Some("\\U0001F600")),
        ("a.html", Some("&#x1F600;")),
        ("a.css", Some("\\01F600")),
        ("a.txt", None),
    ] {
        let (_dir, ide, doc) = open(name, "\u{1f600}");
        let seen = inspect(&ide, doc, 0).unwrap();
        assert_eq!(seen.characters[0].escape.as_deref(), expected, "{name}");
    }
}
