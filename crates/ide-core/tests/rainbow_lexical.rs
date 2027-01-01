//! EM-006 owner amendment (ADR 0073): the lexical bracket scan never shows
//! an uncertain nesting depth. Through the core's checkpoints, windows and
//! edits, the brackets drawn equal a full scan of the document from its
//! first line; constructs the lexer cannot decide are omitted, not
//! guessed; and several providers share one fill budget per turn.
//!
//! The reference is the bundled provider run line by line over the whole
//! text, with no checkpoints, windows or caches.
#![cfg(feature = "editor-decorations")]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use ide_contracts::decorations::{
    ComputedDecoration, ComputedKind, Line, ScanContext, ScanProvider,
};
use ide_core::config::ConfigPaths;
use ide_core::decorations::{CHECKPOINT_LINES, DecorationKind, FILL_LINES_PER_TURN};
use ide_core::documents::DocumentId;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};
use ide_editor_decorations::brackets::Brackets;

const BRACKETS: &str = "sorite.rainbow-brackets";
const INDENTS: &str = "sorite.rainbow-indents";

/// JavaScript with every construct the amendment names: multiline
/// template literals with substitutions, block comments, escaped quote
/// delimiters, regular expressions holding brackets, and a `/` after `)`
/// that the lexer reads both ways until the readings meet again.
fn javascript_block(i: usize) -> String {
    format!(
        "function f{i}(a, b) {{\n\
         \x20 const s = \"esc \\\" ( [ {{\";\n\
         \x20 const t = 'it\\'s ) ]';\n\
         \x20 const r = /[(\\]{{]/g.test(s);\n\
         \x20 const tpl = `line (\n\
         \x20   ${{ g([a, {{ b }}]) }} ]\n\
         \x20 still ) template`;\n\
         \x20 /* block ( [\n\
         \x20    comment }} */\n\
         \x20 // line ) comment\n\
         \x20 const d = (a) / 2 / (b);\n\
         \x20 return [a, (b)];\n\
         }}\n"
    )
}

/// C++ with multiline raw strings (custom delimiters, a `)"` that does not
/// end them), digit separators and escaped characters.
fn cpp_block(i: usize) -> String {
    format!(
        "int f{i}(int a) {{\n\
         \x20 auto s = R\"x(one ( [\n\
         \x20 )\" still ] raw\n\
         )x\";\n\
         \x20 char q = '\\'';\n\
         \x20 long n = 1'000'000;\n\
         \x20 return g(a, {{n, q}});\n\
         }}\n"
    )
}

struct Fixture {
    _dir: tempfile::TempDir,
    work: PathBuf,
    config: PathBuf,
}

fn fixture(files: &[(&str, &str)], enabled: &[&str]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    fs::create_dir_all(&work).unwrap();
    for (name, text) in files {
        fs::write(work.join(name), text).unwrap();
    }
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();
    let list: Vec<String> = enabled.iter().map(|e| format!("{e:?}")).collect();
    fs::write(
        config.join("settings.toml"),
        format!(
            "disabled_extensions = [\"sorite.todo-highlights\"]\nenabled_extensions = [{}]\n",
            list.join(", ")
        ),
    )
    .unwrap();
    Fixture {
        work: ide_core::workspace::canonicalize(&work).unwrap(),
        config,
        _dir: dir,
    }
}

fn session(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.work).unwrap();
    ide
}

fn text(ide: &Ide, doc: DocumentId) -> String {
    let t = &ide.document(doc).unwrap().text;
    t.slice_to_string(0..t.len_chars())
}

fn describe(kind: &ComputedKind) -> Option<String> {
    match kind {
        ComputedKind::Foreground(role) => Some(role.index.to_string()),
        ComputedKind::Error => Some("E".into()),
        _ => None,
    }
}

/// Bracket decorations of `lines` as char offset -> role index (`E` for
/// an error), polling until the core has filled what the window needs.
fn drawn(ide: &mut Ide, doc: DocumentId, lines: std::ops::Range<usize>) -> BTreeMap<usize, String> {
    // The first request may be omitted while checkpoints fill.
    ide.decorations(doc, lines.clone());
    for _ in 0..200 {
        ide.poll(Instant::now());
    }
    ide.decorations(doc, lines)
        .into_iter()
        .filter_map(|d| match &d.kind {
            DecorationKind::Computed(kind) => describe(kind).map(|k| (d.range.start, k)),
            _ => None,
        })
        .collect()
}

/// The provider over the whole text from line 0: the reference.
fn full_scan(language: &str, text: &str) -> (BTreeMap<usize, String>, Vec<usize>) {
    let cx = ScanContext {
        language,
        tab_size: 4,
        comments: Default::default(),
        settings: &|_| None,
    };
    let mut state = Brackets.initial(&cx);
    let mut out: Vec<ComputedDecoration> = Vec::new();
    let mut line_starts = Vec::new();
    let mut start = 0;
    for (number, line) in text.split('\n').enumerate() {
        line_starts.push(start);
        Brackets
            .scan(
                &cx,
                Line {
                    number,
                    text: line.trim_end_matches('\r'),
                    start,
                },
                &mut state,
                Some(&mut out),
            )
            .expect("the fixtures stay within the state bounds");
        start += line.chars().count() + 1;
    }
    let map = out
        .iter()
        .filter_map(|d| describe(&d.kind).map(|k| (d.range.start, k)))
        .collect();
    (map, line_starts)
}

/// The reference restricted to the decorations starting in `lines`.
fn window(
    reference: &(BTreeMap<usize, String>, Vec<usize>),
    lines: std::ops::Range<usize>,
) -> BTreeMap<usize, String> {
    let (map, starts) = reference;
    let from = starts[lines.start];
    let to = starts.get(lines.end).copied().unwrap_or(usize::MAX);
    map.range(from..to).map(|(k, v)| (*k, v.clone())).collect()
}

fn insert_at_line(ide: &mut Ide, doc: DocumentId, line: usize, inserted: &str) {
    let offset = ide.document(doc).unwrap().text.line_to_char(line);
    ide.set_selection(doc, Selection::caret(offset));
    ide.edit(doc, EditCommand::Insert(inserted.into()));
}

#[test]
fn windows_far_down_equal_a_full_scan_through_every_construct() {
    let js: String = (0..120).map(javascript_block).collect();
    let cpp: String = (0..200).map(cpp_block).collect();
    let f = fixture(&[("main.js", &js), ("main.cpp", &cpp)], &[BRACKETS]);
    let mut ide = session(&f);
    for (name, language) in [("main.js", "javascript"), ("main.cpp", "cpp")] {
        let doc = ide.open_file(&f.work.join(name)).unwrap();
        let reference = full_scan(language, &text(&ide, doc));
        let lines = reference.1.len();
        // Scrolling: windows across checkpoint boundaries and far beyond
        // the multiline constructs, each against the full scan.
        for start in [0, 40, CHECKPOINT_LINES - 5, 700, 1_300, lines - 30] {
            let w = start..(start + 30).min(lines);
            let got = drawn(&mut ide, doc, w.clone());
            assert!(!got.is_empty(), "{name} {w:?} draws something");
            assert_eq!(got, window(&reference, w.clone()), "{name} {w:?}");
        }
        // The regex, the strings, the comment and the raw string hide
        // their brackets: no unmatched-bracket errors anywhere.
        assert!(
            reference.0.values().all(|k| k != "E"),
            "{name}: a hidden bracket leaked"
        );
    }
}

#[test]
fn edits_before_the_viewport_redraw_exactly_what_a_full_scan_draws() {
    let js: String = (0..150).map(javascript_block).collect();
    let f = fixture(&[("main.js", &js)], &[BRACKETS]);
    let mut ide = session(&f);
    let doc = ide.open_file(&f.work.join("main.js")).unwrap();
    let far = 1_500..1_530;
    let before = drawn(&mut ide, doc, far.clone());
    assert_eq!(
        before,
        window(&full_scan("javascript", &text(&ide, doc)), far.clone())
    );

    // Each edit is far above the window: opening a block comment, a
    // template literal and a raw-looking string, then closing them again
    // and adding brackets. After every edit the window equals a fresh full
    // scan, never a stale cached state.
    let edits = [
        (3, "/* opened ( [\n"),
        (9, " closed ] ) */\n"),
        (20, "const u = `( ${ [1] } \n"),
        (22, " [ still template ) `;\n"),
        (40, "if ((a)) { [b]\n"),
        (300, "}\n"),
        (5, "const e = \"\\\\\"; (\n"),
    ];
    for (line, inserted) in edits {
        insert_at_line(&mut ide, doc, line, inserted);
        let reference = full_scan("javascript", &text(&ide, doc));
        assert_eq!(
            drawn(&mut ide, doc, far.clone()),
            window(&reference, far.clone()),
            "after inserting {inserted:?} at line {line}"
        );
    }

    // Rapid edits with no turn in between, then one window.
    for i in 0..20 {
        insert_at_line(&mut ide, doc, 10 + i, "x = (a) / (b) / [c];\n");
    }
    let reference = full_scan("javascript", &text(&ide, doc));
    assert_eq!(
        drawn(&mut ide, doc, far.clone()),
        window(&reference, far.clone())
    );
}

#[test]
fn an_undecidable_construct_is_omitted_until_the_text_decides_it() {
    // `/` after `)` may divide or start a regular expression, and here the
    // two readings never meet again: nothing whose colour depends on the
    // reading is drawn, however far the window scrolls.
    let mut js = String::from("if (a) /(/.test(s) {\n");
    js.extend((0..600).map(|i| format!("  g{i}([x], (y));\n")));
    js.push_str("}\n");
    let f = fixture(&[("main.js", &js)], &[BRACKETS]);
    let mut ide = session(&f);
    let doc = ide.open_file(&f.work.join("main.js")).unwrap();

    let first = drawn(&mut ide, doc, 0..1);
    assert_eq!(
        first.values().cloned().collect::<Vec<_>>(),
        ["1", "1"],
        "only `(a)` is certain on the first line"
    );
    assert!(
        drawn(&mut ide, doc, 1..40).is_empty(),
        "omitted, not guessed"
    );
    assert!(drawn(&mut ide, doc, 550..580).is_empty());

    // An edit before the viewport that removes the doubt (commenting the
    // line out) brings the colours back far below.
    insert_at_line(&mut ide, doc, 0, "// ");
    let reference = full_scan("javascript", &text(&ide, doc));
    let got = drawn(&mut ide, doc, 550..580);
    assert!(!got.is_empty());
    assert_eq!(got, window(&reference, 550..580));
}

#[test]
fn several_providers_share_one_fill_budget_per_turn() {
    let rust: String = (0..40_000)
        .map(|i| format!("fn f{i}() {{ g([{i}]); }}\n"))
        .collect();
    let f = fixture(&[("main.rs", &rust)], &[BRACKETS, INDENTS]);
    let mut ide = session(&f);
    let doc = ide.open_file(&f.work.join("main.rs")).unwrap();
    assert_eq!(ide.decoration_providers().len(), 2);
    // A window near the end: both providers wait for checkpoints.
    assert!(ide.decorations(doc, 39_900..39_930).is_empty());
    let filled = |ide: &Ide| -> usize {
        ide.decoration_caches()
            .iter()
            .filter(|(d, _, _)| *d == doc)
            .map(|(_, _, n)| n - 1)
            .sum()
    };
    assert_eq!(filled(&ide), 0);
    ide.poll(Instant::now());
    let one_turn = filled(&ide);
    assert!(one_turn > 0, "the turn did some work");
    // One budget for both providers, not one each.
    assert!(
        one_turn * CHECKPOINT_LINES <= FILL_LINES_PER_TURN,
        "{one_turn} checkpoints in one turn"
    );
    for _ in 0..500 {
        ide.poll(Instant::now());
    }
    let got = ide.decorations(doc, 39_900..39_930);
    assert!(got.iter().any(|d| matches!(
        d.kind,
        DecorationKind::Computed(ComputedKind::Foreground(_))
    )));
}
