//! Smart Paste (P4E-051) through the core: a text is written the way the
//! carets need it, in one step, and an ordinary paste stays as it was.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::extensions::settings::{SettingData, SettingLayer};
use ide_core::smart_paste::{EXTENSION, PASTE, Ways};
use ide_core::text::{EditCommand, Selection, SelectionSet};
use ide_core::{Ide, IdeOptions};

struct Work {
    _dir: tempfile::TempDir,
    ide: Ide,
    root: PathBuf,
}

impl Work {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let root = base.join("work");
        fs::create_dir_all(base.join("config")).unwrap();
        fs::create_dir_all(&root).unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
        ide.open_workspace(&root).unwrap();
        ide.set_extension_enabled(EXTENSION, true).unwrap();
        Self {
            _dir: dir,
            ide,
            root,
        }
    }

    /// A file with a caret at each `|`; the last one is the primary.
    fn open(&mut self, name: &str, text: &str) -> DocumentId {
        fs::write(self.root.join(name), text.replace('|', "")).unwrap();
        let doc = self.ide.open_file(&self.root.join(name)).unwrap();
        let places = text.chars().enumerate().filter(|(_, c)| *c == '|');
        let mut all: Vec<_> = places
            .enumerate()
            .map(|(before, (at, _))| Selection::caret(at - before))
            .collect();
        if let Some(primary) = all.pop() {
            self.ide
                .set_selections(doc, SelectionSet::new(primary, all));
        }
        doc
    }

    fn ways(&mut self, doc: DocumentId, text: &str) -> Arc<Ways> {
        self.ide.ask_paste(doc, text.into()).unwrap();
        let begin = Instant::now();
        loop {
            self.ide.poll(Instant::now());
            if let Some(ways) = self.ide.paste_ways() {
                return Arc::clone(ways);
            }
            assert!(begin.elapsed() < Duration::from_secs(30), "no answer");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The text after the way `name`, with the carets.
    fn paste(&mut self, doc: DocumentId, text: &str, name: &str) -> String {
        let ways = self.ways(doc, text);
        let at = ways.ways.iter().position(|way| way.name == name);
        let at = at.unwrap_or_else(|| panic!("no {name}: {:?} {:?}", names(&ways), ways.missing));
        self.ide.paste_way(at).unwrap();
        self.text(doc)
    }

    /// Wait until the text has its colours.
    fn coloured(&mut self, doc: DocumentId) {
        let begin = Instant::now();
        while self.ide.syntax_spans(doc, 0..3).is_empty() {
            assert!(begin.elapsed() < Duration::from_secs(30), "no colours");
            self.ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn text(&self, doc: DocumentId) -> String {
        self.ide.document(doc).unwrap().text.text()
    }
}

fn names(ways: &Ways) -> Vec<&str> {
    ways.ways.iter().map(|way| way.name.as_str()).collect()
}

const STRING: &str = "Escaped for This String";
const NEW: &str = "As a New String";
const HERE: &str = "With the Indentation Here";

#[test]
fn a_text_is_escaped_as_the_string_at_the_caret_needs_it() {
    let text = "say \"hi\" \\ 'x'\n${a} {b}";
    let mut w = Work::new();
    for (name, before, after) in [
        (
            "a.rs",
            "const A: &str = \"a|b\";\n",
            r#"const A: &str = "asay \"hi\" \\ 'x'\n${a} {b}b";"#,
        ),
        (
            "a.py",
            "a = 'a|b'\n",
            r#"a = 'asay "hi" \\ \'x\'\n${a} {b}b'"#,
        ),
        (
            "a.js",
            "let a = `a|b`;\n",
            "let a = `asay \"hi\" \\\\ 'x'\n\\${a} {b}b`;",
        ),
        (
            "A.java",
            "class A { String a = \"a|b\"; }\n",
            r#"class A { String a = "asay \"hi\" \\ 'x'\n${a} {b}b"; }"#,
        ),
        (
            "a.cs",
            "var a = \"a|b\";\n",
            r#"var a = "asay \"hi\" \\ 'x'\n${a} {b}b";"#,
        ),
        (
            "a.json",
            "{\"a\": \"a|b\"}\n",
            r#"{"a": "asay \"hi\" \\ 'x'\n${a} {b}b"}"#,
        ),
    ] {
        let doc = w.open(name, before);
        assert_eq!(w.paste(doc, text, STRING), format!("{after}\n"), "{name}");
        // One step back.
        w.ide.undo(doc);
        assert_eq!(w.text(doc), before.replace('|', ""), "{name}");
    }
}

#[test]
fn what_a_string_cannot_hold_is_said() {
    let mut w = Work::new();
    let doc = w.open("a.rs", "const A: &str = r\"a|b\";\n");
    let ways = w.ways(doc, "say \"hi\"");
    assert_eq!(names(&ways), ["As It Is"]);
    assert_eq!(ways.missing.len(), 1, "{:?}", ways.missing);
    // Between a backslash and its letter.
    let doc = w.open("b.rs", "const A: &str = \"a\\|nb\";\n");
    let ways = w.ways(doc, "x\"");
    assert_eq!(names(&ways), ["As It Is"]);
    assert!(ways.missing[0].contains("this place of the string"));
    // Beside the quotes is not in the string.
    let doc = w.open("c.rs", "const A: &str = |\"ab\";\n");
    assert_eq!(names(&w.ways(doc, "x\"")), [NEW, "As It Is"]);
}

#[test]
fn a_new_string_is_written_by_the_language() {
    let mut w = Work::new();
    let text = "C:\\a\n\"b\"";
    for (name, before, after) in [
        (
            "a.rs",
            "const A: &str = |;\n",
            "const A: &str = \"C:\\\\a\\n\\\"b\\\"\";\n",
        ),
        ("a.py", "a = |\n", "a = \"C:\\\\a\\n\\\"b\\\"\"\n"),
        ("a.ts", "let a = |;\n", "let a = \"C:\\\\a\\n\\\"b\\\"\";\n"),
        (
            "a.cpp",
            "auto a = |;\n",
            "auto a = \"C:\\\\a\\n\\\"b\\\"\";\n",
        ),
        (
            "a.json",
            "{\"a\": |}\n",
            "{\"a\": \"C:\\\\a\\n\\\"b\\\"\"}\n",
        ),
    ] {
        let doc = w.open(name, before);
        assert_eq!(w.paste(doc, text, NEW), after, "{name}");
    }
}

#[test]
fn each_caret_gets_its_own_indentation_in_one_step() {
    let mut w = Work::new();
    let before = "fn a() {\n    |\n    if b {\n        |\n    }\n}\n";
    let doc = w.open("a.rs", before);
    let after = w.paste(doc, "if x {\n\ty();\n}", HERE);
    assert_eq!(
        after,
        "fn a() {\n    if x {\n        y();\n    }\n    if b {\n        if x {\n            y();\n        }\n    }\n}\n"
    );
    let d = w.ide.document(doc).unwrap();
    assert_eq!(d.secondary_selections.len(), 1);
    let (one, two) = (d.secondary_selections[0].head, d.selection.head);
    assert!(after[..one].ends_with("    }") && after[..two].ends_with("        }"));
    w.ide.undo(doc);
    assert_eq!(w.text(doc), before.replace('|', ""));
    assert_eq!(w.ide.document(doc).unwrap().secondary_selections.len(), 1);
}

#[test]
fn data_becomes_that_of_the_file_and_losses_are_said() {
    let mut w = Work::new();
    let doc = w.open("a.yaml", "a:\n  b:\n    |\n");
    let after = w.paste(doc, "{\"x\": [1, {\"y\": \"no\"}]}", "As YAML");
    assert!(after.starts_with("a:\n  b:\n    x:\n"), "{after}");
    assert!(
        after.lines().skip(2).all(|line| line.starts_with("    ")),
        "{after}"
    );
    let doc = w.open("a.json", "{\"a\": |}\n");
    let ways = w.ways(doc, "# why\nx = 1\ny = [2]\n");
    assert_eq!(ways.ways[0].name, "As JSON");
    assert_eq!(ways.ways[0].notes, ["Comments are not taken over."]);
    // JSON for a JSON file is nothing to change.
    let ways = w.ways(doc, "{\"x\": 1}");
    assert_eq!(names(&ways), [NEW, "As It Is"]);
    // TOML is always an object.
    let doc = w.open("a.toml", "|\n");
    let ways = w.ways(doc, "[1, {\"a\": 2}]");
    assert!(
        ways.missing[0].starts_with("Not as TOML: "),
        "{:?}",
        ways.missing
    );
}

#[test]
fn markup_is_escaped() {
    let mut w = Work::new();
    let doc = w.open("a.html", "<p>|</p>\n");
    let after = w.paste(doc, "a < b & c", "Escaped for Markup");
    assert_eq!(after, "<p>a &lt; b &amp; c</p>\n");
}

#[test]
fn an_ordinary_paste_stays_as_it_was_until_the_setting_is_on() {
    let mut w = Work::new();
    let text = "if x {\n  y\n}\n";
    let before = "fn a() {\n    |\n}\n";
    let plain = before.replace('|', text);
    let doc = w.open("a.rs", before);
    w.coloured(doc);
    w.ide.paste(doc, text.into());
    assert_eq!(w.text(doc), plain);
    w.ide.undo(doc);

    let on = SettingData::Bool(true);
    w.ide
        .set_extension_setting(EXTENSION, "adapt", SettingLayer::User, on)
        .unwrap();
    w.ide.paste(doc, text.into());
    let fits = "fn a() {\n    if x {\n        y\n    }\n\n}\n";
    assert_eq!(w.text(doc), fits);
    w.ide.undo(doc);
    assert_eq!(w.text(doc), before.replace('|', ""));
    // After other text, and in a string of several lines, it changes
    // nothing.
    for (name, before) in [
        ("b.rs", "  let a = |;\n"),
        ("b.py", "a = '''\n    |\n'''\n"),
    ] {
        let doc = w.open(name, before);
        w.coloured(doc);
        w.ide.paste(doc, text.into());
        assert_eq!(w.text(doc), before.replace('|', text), "{name}");
    }
    // Off is off, whatever the setting says.
    w.ide.set_extension_enabled(EXTENSION, false).unwrap();
    let doc = w.open("c.rs", before);
    w.coloured(doc);
    w.ide.paste(doc, text.into());
    assert_eq!(w.text(doc), plain);
}

#[test]
fn a_changed_file_gets_nothing() {
    let mut w = Work::new();
    let doc = w.open("a.rs", "|\n");
    w.ways(doc, "a\"");
    w.ide.edit(doc, EditCommand::Insert("x".into()));
    assert!(w.ide.paste_way(0).unwrap_err().contains("changed"));
    assert_eq!(w.text(doc), "x\n");
    assert!(w.ide.paste_ways().is_none());
}

#[test]
fn off_leaves_nothing_and_the_clipboard_is_never_shown() {
    let mut w = Work::new();
    let has = |ide: &Ide| ide.commands().iter().any(|c| c.id == PASTE);
    assert!(has(&w.ide));
    let doc = w.open("a.rs", "|\n");
    let ways = w.ways(doc, "marker-secret\"");
    assert!(!format!("{ways:?}").contains("marker"));
    assert!(w.ide.ask_paste(doc, String::new()).is_err());
    assert!(w.ide.ask_paste(doc, "x".repeat(1024 * 1024 + 1)).is_err());
    w.ways(doc, "a\"");
    w.ide.set_extension_enabled(EXTENSION, false).unwrap();
    assert!(!has(&w.ide) && w.ide.paste_ways().is_none());
    assert!(w.ide.ask_paste(doc, "a".into()).is_err());
}

#[test]
#[ignore = "a measurement"]
fn what_it_costs() {
    let mut w = Work::new();
    let code = "fn a() {\n    let b = \"c\";\n}\n".repeat(20_000);
    let doc = w.open("a.rs", &format!("{code}const A: &str = |;\n"));
    for (what, text) in [
        ("one line", "say \"hi\"".to_owned()),
        ("1 MiB", "\tsay \"hi\"\n".repeat(95_000)),
    ] {
        let begin = Instant::now();
        let ways = w.ways(doc, &text);
        println!("{what}: {} ways {:?}", ways.ways.len(), begin.elapsed());
    }
}
