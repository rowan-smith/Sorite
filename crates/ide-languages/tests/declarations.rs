//! Golden tests of the syntactic declaration queries (P4-006): one sample
//! per grammar, its declarations listed one per line. Regenerate with
//! `SORITE_BLESS=1 cargo test -p ide-languages --test declarations` and
//! review the diff.

use std::path::Path;

use ide_languages::declarations::{DeclarationLimits, declarations, grammars};
use ide_languages::syntax::GrammarId;

fn listing(grammar: GrammarId, source: &str) -> String {
    let found = declarations(grammar, source, &DeclarationLimits::default()).expect("parses");
    assert!(!found.truncated);
    let mut out = String::new();
    for d in found.items {
        out.push_str(&format!(
            "{}:{} {} {}{}{}\n",
            d.line + 1,
            d.character + 1,
            d.kind.label(),
            d.name,
            d.container.map(|c| format!(" in {c}")).unwrap_or_default(),
            d.visibility
                .map(|v| format!(" [{}]", v.label()))
                .unwrap_or_default(),
        ));
    }
    out
}

fn check(grammar: GrammarId, file: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/declarations");
    let source = std::fs::read_to_string(dir.join(file)).unwrap();
    let actual = listing(grammar, &source);
    let golden = dir.join(format!("{file}.golden"));
    if std::env::var_os("SORITE_BLESS").is_some() {
        std::fs::write(&golden, &actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&golden)
        .unwrap_or_else(|_| panic!("{} missing: bless it", golden.display()));
    assert_eq!(actual, expected.replace("\r\n", "\n"), "{file}");
}

#[test]
fn rust() {
    check(GrammarId::Rust, "sample.rs");
}

#[test]
fn csharp() {
    check(GrammarId::CSharp, "sample.cs");
}

#[test]
fn python() {
    check(GrammarId::Python, "sample.py");
}

#[test]
fn java() {
    check(GrammarId::Java, "sample.java");
}

#[test]
fn c() {
    check(GrammarId::C, "sample.c");
}

#[test]
fn cpp() {
    check(GrammarId::Cpp, "sample.cpp");
}

#[test]
fn typescript() {
    check(GrammarId::TypeScript, "sample.ts");
}

#[test]
fn tsx_shares_the_typescript_query() {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/declarations/sample.ts"),
    )
    .unwrap();
    assert_eq!(
        listing(GrammarId::Tsx, &source),
        listing(GrammarId::TypeScript, &source)
    );
}

#[test]
fn javascript() {
    check(GrammarId::JavaScript, "sample.js");
}

#[test]
fn every_query_compiles_and_every_code_grammar_has_one() {
    let with: Vec<GrammarId> = grammars().collect();
    assert_eq!(with.len(), 9);
    for g in with {
        declarations(g, "", &DeclarationLimits::default()).expect("empty source parses");
    }
}
