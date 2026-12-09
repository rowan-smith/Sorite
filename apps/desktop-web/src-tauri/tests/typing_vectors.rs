//! Typing conveniences: the core (`ide_text::EditOptions`) owns the rules,
//! and the WebView editor applies them locally so typing never waits for a
//! round trip. This test runs every case through the core and writes the
//! outcomes to `tests/typing-vectors.json`; the frontend's Vitest suite
//! runs the same cases through `src/editor/conveniences.ts`. The test fails
//! when the committed file differs from the core's behaviour.
//! Regenerate with `UPDATE_VECTORS=1 cargo test --test typing_vectors`.

use ide_core::text::{Document, EditCommand, EditOptions, Selection};
use serde_json::{Value, json};

/// `|` marks the caret; `[`…`]` mark a selection (anchor at `[`).
fn parse(marked: &str) -> (String, Selection) {
    let mut text = String::new();
    let (mut anchor, mut head) = (None, None);
    for ch in marked.chars() {
        let at = text.chars().count();
        match ch {
            '|' => {
                anchor = Some(at);
                head = Some(at);
            }
            '«' => anchor = Some(at),
            '»' => head = Some(at),
            _ => text.push(ch),
        }
    }
    let anchor = anchor.expect("caret marker");
    (text, Selection::new(anchor, head.unwrap_or(anchor)))
}

fn commands() -> Vec<(&'static str, EditCommand)> {
    let mut out: Vec<(&'static str, EditCommand)> = ["(", ")", "[", "]", "{", "}", "\"", "a", " "]
        .into_iter()
        .map(|t| (t, EditCommand::Type(t.into())))
        .collect();
    out.push(("newline", EditCommand::Newline));
    out.push(("backspace", EditCommand::Backspace));
    out
}

const TEXTS: &[&str] = &[
    "|",
    "a|",
    "a|b",
    "|)",
    "(|)",
    "[|]",
    "{|}",
    "\"|\"",
    "x\"|",
    "\"|",
    "f(|)",
    "f(a|)",
    "if x {|}",
    "if x {|",
    "    if x {|}",
    "\tfn f() {|}",
    "  call(|",
    "  list[|]",
    "  a = 1|",
    "  |",
    "(|",
    "«abc»",
    "«a\nb»c",
    "a«bc»",
    "x |y",
    "(| )",
    "{ |}",
    "é(|)",
];

fn options() -> [(&'static str, EditOptions); 4] {
    [
        ("default", EditOptions::default()),
        ("plain", EditOptions::PLAIN),
        (
            "closeOnly",
            EditOptions {
                auto_indent: false,
                auto_close: true,
                ..EditOptions::default()
            },
        ),
        (
            "tabs",
            EditOptions {
                indent_unit: ide_core::text::IndentUnit::Tab,
                ..EditOptions::default()
            },
        ),
    ]
}

fn render() -> String {
    let mut cases = Vec::new();
    for marked in TEXTS {
        let (text, sel) = parse(marked);
        for (name, command) in commands() {
            for (opt_name, opts) in options() {
                let mut doc = Document::from_text(&text);
                let mut after = sel;
                doc.execute_with(&mut after, command.clone(), opts)
                    .expect("valid edit");
                cases.push(json!({
                    "text": text,
                    "selection": [sel.anchor, sel.head],
                    "command": name,
                    "options": opt_name,
                    "result": doc.text(),
                    "after": [after.anchor, after.head],
                }));
            }
        }
    }
    // One case per line keeps the file small and its diffs readable.
    let lines: Vec<String> = cases.iter().map(Value::to_string).collect();
    format!("[\n{}\n]\n", lines.join(",\n"))
}

#[test]
fn typing_vectors_match_the_core() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/typing-vectors.json");
    let fresh = render();
    if std::env::var_os("UPDATE_VECTORS").is_some() {
        std::fs::write(&path, &fresh).expect("write vectors");
        return;
    }
    // A Windows checkout may have turned the committed file's line endings
    // into CRLF; the vectors themselves escape their newlines.
    let committed = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        committed == fresh,
        "{} differs from the core's typing behaviour; run UPDATE_VECTORS=1 cargo test --test typing_vectors",
        path.display()
    );
}
