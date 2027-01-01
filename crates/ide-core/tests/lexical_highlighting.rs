//! P4-035, decision D-2: languages without a grammar are coloured by
//! their extension's lexer. An SQL file through the decorations
//! subsystem's checkpoints equals a scan from its first line; SQL and
//! regular expressions inside other languages are coloured on the syntax
//! worker; and both follow the extension and its settings.
#![cfg(feature = "editor-decorations")]

use std::fs;
use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_contracts::decorations::{ComputedKind, SyntaxClass};
use ide_core::config::ConfigPaths;
use ide_core::decorations::DecorationKind;
use ide_core::documents::DocumentId;
use ide_core::languages::HighlightClass;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};
use ide_extensions::settings::{SettingData, SettingLayer};

struct Fixture {
    _dir: tempfile::TempDir,
    work: PathBuf,
    config: PathBuf,
}

fn open(files: &[(&str, &str)]) -> (Fixture, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    fs::create_dir_all(&work).unwrap();
    for (name, text) in files {
        fs::write(work.join(name), text).unwrap();
    }
    let config = dir.path().join("config");
    let f = Fixture {
        work: ide_core::workspace::canonicalize(&work).unwrap(),
        config,
        _dir: dir,
    };
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.work).unwrap();
    (f, ide)
}

fn text(ide: &Ide, doc: DocumentId, range: Range<usize>) -> String {
    ide.document(doc).unwrap().text.slice_to_string(range)
}

/// The lexical colours the decorations give `lines`, as text and class.
fn drawn(ide: &mut Ide, doc: DocumentId, lines: Range<usize>) -> Vec<(String, SyntaxClass)> {
    // The first request may be omitted while checkpoints fill.
    ide.decorations(doc, lines.clone());
    for _ in 0..200 {
        ide.poll(Instant::now());
    }
    ide.decorations(doc, lines)
        .into_iter()
        .filter_map(|d| match d.kind {
            DecorationKind::Computed(ComputedKind::Syntax(class)) => {
                Some((text(ide, doc, d.range), class))
            }
            _ => None,
        })
        .collect()
}

fn of(found: &[(String, SyntaxClass)], class: SyntaxClass) -> Vec<&str> {
    found
        .iter()
        .filter(|(_, c)| *c == class)
        .map(|(t, _)| t.as_str())
        .collect()
}

/// The syntax worker's classes of the first `word` after `after`.
fn classes(ide: &Ide, doc: DocumentId, after: &str, word: &str) -> Vec<HighlightClass> {
    let d = ide.document(doc).unwrap();
    let all = text(ide, doc, 0..d.text.len_chars());
    let from = all.find(after).unwrap() + after.len();
    let byte = from + all[from..].find(word).unwrap();
    let start = all[..byte].chars().count();
    let range = start..start + word.chars().count();
    ide.syntax_spans(doc, 0..d.text.len_lines())
        .into_iter()
        .filter(|(r, _)| r.start < range.end && range.start < r.end)
        .map(|(_, c)| c)
        .collect()
}

/// Poll until the worker has coloured `word` as `want`.
fn wait_for(ide: &mut Ide, doc: DocumentId, after: &str, word: &str, want: &[HighlightClass]) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        let got = classes(ide, doc, after, word);
        if got == want {
            return;
        }
        assert!(Instant::now() < deadline, "{word}: {got:?}, not {want:?}");
        std::thread::yield_now();
    }
}

#[test]
fn an_sql_file_is_coloured_from_its_lexer_wherever_it_is_scrolled() {
    // Each block holds a comment and a string over several lines.
    let block = |i: usize| {
        format!(
            "/* block {i}\n   select 'not code */\nSELECT a.date, 'one\ntwo -- text {i}' FROM t{i} -- end\nWHERE id = :id;\n"
        )
    };
    let sql: String = (0..1_500).map(block).collect();
    let (f, mut ide) = open(&[("big.sql", &sql)]);
    let doc = ide.open_file(&f.work.join("big.sql")).unwrap();
    // It is a file's syntax, not an optional decoration.
    let todo = ["sorite.todo-highlights/markers"];
    assert_eq!(ide.decoration_providers(), todo);
    for i in [0, 3, 700, 1_499] {
        let found = drawn(&mut ide, doc, i * 5..i * 5 + 5);
        assert_eq!(
            of(&found, SyntaxClass::Comment),
            [
                format!("/* block {i}").as_str(),
                "   select 'not code */",
                "-- end"
            ]
        );
        assert_eq!(
            of(&found, SyntaxClass::String),
            ["'one", format!("two -- text {i}'").as_str()]
        );
        assert_eq!(
            of(&found, SyntaxClass::Keyword),
            ["SELECT", "FROM", "WHERE"]
        );
        assert_eq!(of(&found, SyntaxClass::Parameter), [":id"]);
    }
    // Starting in the middle of a construct reads the same.
    let found = drawn(&mut ide, doc, 3_503..3_504);
    assert_eq!(of(&found, SyntaxClass::String), ["two -- text 700'"]);
    // A quote typed at the top closes at the next one: what was inside
    // the comment is code now.
    ide.set_selection(doc, Selection::caret(0));
    ide.edit(doc, EditCommand::Insert("'".into()));
    let found = drawn(&mut ide, doc, 1..2);
    assert_eq!(of(&found, SyntaxClass::Name), ["code"]);
    assert_eq!(of(&found, SyntaxClass::Keyword), ["not"]);
}

#[test]
fn the_dialect_and_the_extension_decide() {
    let (f, mut ide) = open(&[("a.sql", "/* a /* b */ c */\nselect 1\n")]);
    let doc = ide.open_file(&f.work.join("a.sql")).unwrap();
    let comments = |found: &[(String, SyntaxClass)]| -> Vec<String> {
        of(found, SyntaxClass::Comment)
            .into_iter()
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(comments(&drawn(&mut ide, doc, 0..2)), ["/* a /* b */"]);
    // PostgreSQL nests comments.
    ide.set_extension_setting(
        "sorite.sql",
        "dialect",
        SettingLayer::Workspace,
        SettingData::Text("postgresql".into()),
    )
    .unwrap();
    assert_eq!(comments(&drawn(&mut ide, doc, 0..2)), ["/* a /* b */ c */"]);
    ide.set_extension_enabled("sorite.sql", false).unwrap();
    assert!(drawn(&mut ide, doc, 0..2).is_empty());
    ide.set_extension_enabled("sorite.sql", true).unwrap();
    assert!(!drawn(&mut ide, doc, 0..2).is_empty());
}

#[test]
fn sql_and_patterns_inside_other_languages_are_coloured() {
    use HighlightClass::{Comment, Escape, Keyword, Number, String as Text};
    let rust = "fn f() {\n    // language=sql\n    let q = \"SELECT \\\"n\\\", 42 FROM t /* a /* b */ c */\";\n    // language=sql dialect=postgresql\n    let p = \"SELECT 1 /* x /* y */ z */\";\n    // language=regex\n    let r = r\"^\\d+[a-z]$\";\n    let plain = \"SELECT 42\";\n}\n";
    let markdown = "# Notes\n\n```sql\nselect 'text', 42\n```\n\n```unknown\nselect 1\n```\n";
    let (f, mut ide) = open(&[("a.rs", rust), ("a.md", markdown)]);
    let rs = ide.open_file(&f.work.join("a.rs")).unwrap();
    let md = ide.open_file(&f.work.join("a.md")).unwrap();
    wait_for(&mut ide, rs, "let q", "SELECT", &[Keyword]);
    assert_eq!(classes(&ide, rs, "let q", "42"), [Number]);
    // The annotation's dialect decides over the setting.
    assert_ne!(classes(&ide, rs, "let q", "c */"), [Comment]);
    assert_eq!(classes(&ide, rs, "let p", "z */"), [Comment]);
    assert_eq!(classes(&ide, rs, "let r", "\\d"), [Escape]);
    // Literal text of the pattern, and a string nobody annotated.
    assert_eq!(classes(&ide, rs, "let r = r\"^\\d+[", "a"), [Text]);
    assert_eq!(classes(&ide, rs, "let plain", "SELECT"), [Text]);
    wait_for(&mut ide, md, "```sql", "select", &[Keyword]);
    assert_eq!(classes(&ide, md, "```sql", "42"), [Number]);
    assert_ne!(classes(&ide, md, "```unknown", "select"), [Keyword]);
    // Without the extension they are plain strings again.
    ide.set_extension_enabled("sorite.sql", false).unwrap();
    wait_for(&mut ide, rs, "let q", "SELECT", &[Text]);
    assert_eq!(classes(&ide, rs, "let r", "\\d"), [Escape]);
}
