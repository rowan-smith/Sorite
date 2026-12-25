//! Regions from explicit annotations in Rust and Python (ADR 0096): the
//! host's literal codec decodes them, interpolation becomes placeholders,
//! `language=none` and undecodable literals are skipped, and bounds hold.
#![cfg(all(feature = "rust", feature = "python"))]

use ide_languages::embedded::{Affinity, EmbeddedLimits, Mapped, Provenance, RegionSource};
use ide_languages::{GrammarId, SyntaxTree};
use ide_text::Document;

fn provenance() -> Provenance {
    Provenance {
        source: RegionSource::Syntactic,
        contributor: "sorite.rust/literals".into(),
        activation: 4,
        host_revision: 9,
    }
}

fn regions(
    grammar: GrammarId,
    source: &str,
    codec: &dyn ide_languages::embedded::LiteralCodec,
    limits: &EmbeddedLimits,
) -> (
    Vec<ide_languages::embedded::EmbeddedRegion>,
    ide_languages::embedded::Dropped,
) {
    let doc = Document::from_text(source);
    let mut tree = SyntaxTree::new(grammar).unwrap();
    tree.parse(doc.rope());
    tree.annotated_regions(doc.rope(), codec, &provenance(), limits)
}

const RUST: &str = r#"fn f() {
    // language=sql dialect=postgresql
    let q = "SELECT \"id\" FROM t WHERE n = $1";
    let r = /* language=regex */ r"\d+";
    // language=none
    let s = "SELECT 1";
    let t = "SELECT 2"; // not annotated
    // language=sql
    let b = b"bytes";
}
"#;

#[test]
fn rust_annotations_name_regions() {
    let (found, dropped) = regions(
        GrammarId::Rust,
        RUST,
        &ide_lang_rust::literals::RustLiterals,
        &EmbeddedLimits::DEFAULT,
    );
    let summary: Vec<(&str, Option<&str>, &str)> = found
        .iter()
        .map(|r| {
            (
                r.target.language.as_str(),
                r.target.dialect.as_deref(),
                r.text.as_str(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "sql",
                Some("postgresql"),
                r#"SELECT "id" FROM t WHERE n = $1"#
            ),
            ("regex", None, r"\d+"),
        ]
    );
    assert_eq!(dropped.over_limit + dropped.overlapping, 0);
    let sql = &found[0];
    assert_eq!(sql.provenance.source, RegionSource::Annotation);
    assert_eq!(sql.provenance.host_revision, 9);
    assert_eq!(sql.provenance.activation, 4);
    // `FROM` maps back to the host exactly.
    let from = RUST.find("FROM").unwrap();
    let virt = sql.text.find("FROM").unwrap();
    assert_eq!(sql.map.to_host(virt, Affinity::Start), Mapped::Exact(from));

    // Bounds: one region kept. Past the count, annotations are counted
    // without decoding: the regex and the byte string (which would have
    // been skipped as undecodable), not `language=none`.
    let (found, dropped) = regions(
        GrammarId::Rust,
        RUST,
        &ide_lang_rust::literals::RustLiterals,
        &EmbeddedLimits {
            max_regions: 1,
            ..EmbeddedLimits::DEFAULT
        },
    );
    assert_eq!((found.len(), dropped.over_limit), (1, 2));
}

#[test]
fn python_f_strings_become_placeholders() {
    let source = "# language=sql\nquery = f\"SELECT * FROM t WHERE id = {uid} AND n = %s\"\n";
    let (found, _) = regions(
        GrammarId::Python,
        source,
        &ide_lang_python::literals::PythonLiterals,
        &EmbeddedLimits::DEFAULT,
    );
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].text,
        "SELECT * FROM t WHERE id = __hole0__ AND n = %s"
    );
    let hole = source.find("{uid}").unwrap();
    assert_eq!(
        found[0].map.to_virtual(hole + 1, Affinity::Start),
        Mapped::Unmappable
    );
}

#[test]
fn documents_without_annotations_cost_no_decoding() {
    let (found, _) = regions(
        GrammarId::Rust,
        "fn f() { let a = \"SELECT 1\"; }\n",
        &ide_lang_rust::literals::RustLiterals,
        &EmbeddedLimits::DEFAULT,
    );
    assert!(found.is_empty(), "content alone never makes a region");
}

/// Classes of the host spans that cover exactly `needle` (its first
/// occurrence after `after`).
fn classes_at(
    spans: &[ide_languages::HighlightSpan],
    source: &str,
    after: &str,
    needle: &str,
) -> Vec<ide_languages::HighlightClass> {
    let base = source.find(after).unwrap();
    let start = base + source[base..].find(needle).unwrap();
    let range = start..start + needle.len();
    spans
        .iter()
        .filter(|s| s.bytes.start < range.end && range.start < s.bytes.end)
        .map(|s| s.class)
        .collect()
}

/// Annotated regions are highlighted in their own grammar through the
/// source map: an escaped quote maps to its host escape, a placeholder
/// keeps the literal's colour, and a language with neither a grammar nor a
/// lexer at hand adds nothing.
#[test]
fn annotated_regions_are_highlighted_in_their_own_language() {
    use ide_languages::HighlightClass;
    let rust = "fn f() {\n    // language=json\n    let j = \"{\\\"key\\\": true}\";\n    // language=sql\n    let q = \"SELECT true\";\n}\n";
    let doc = Document::from_text(rust);
    let mut tree = SyntaxTree::new(GrammarId::Rust).unwrap();
    tree.parse(doc.rope());
    let (found, _) = tree.annotated_regions(
        doc.rope(),
        &ide_lang_rust::literals::RustLiterals,
        &provenance(),
        &EmbeddedLimits::DEFAULT,
    );
    assert_eq!(found.len(), 2);
    let plain = tree.highlights(doc.rope(), 0..rust.len());
    let spans = tree.highlights_with_regions(doc.rope(), 0..rust.len(), &found, &[]);
    // Without regions the whole literal is a string.
    assert_eq!(
        classes_at(&plain, rust, "let j", "true"),
        [HighlightClass::String]
    );
    // With them, JSON's `true` is a constant; the key keeps a string
    // colour from JSON's own grammar, across the escaped quotes.
    let json_true = classes_at(&spans, rust, "let j", "true");
    assert!(
        !json_true.contains(&HighlightClass::String),
        "{json_true:?} {spans:?}"
    );
    // No lexer was given for SQL: its literal is unchanged.
    assert_eq!(
        classes_at(&spans, rust, "let q", "true"),
        classes_at(&plain, rust, "let q", "true")
    );
    // Spans stay sorted, disjoint and inside the window.
    for pair in spans.windows(2) {
        assert!(pair[0].bytes.end <= pair[1].bytes.start);
    }
    let window = rust.find("let j").unwrap()..rust.find("// language=sql").unwrap();
    let clipped = tree.highlights_with_regions(doc.rope(), window.clone(), &found, &[]);
    assert!(
        clipped
            .iter()
            .all(|s| window.start <= s.bytes.start && s.bytes.end <= window.end)
    );
}

#[test]
fn placeholders_keep_the_literal_colour() {
    let python = "# language=javascript\nX = f'let a = {value} + 1'\n";
    let doc = Document::from_text(python);
    let mut tree = SyntaxTree::new(GrammarId::Python).unwrap();
    tree.parse(doc.rope());
    let (found, _) = tree.annotated_regions(
        doc.rope(),
        &ide_lang_python::literals::PythonLiterals,
        &provenance(),
        &EmbeddedLimits::DEFAULT,
    );
    assert_eq!(found.len(), 1);
    let plain = tree.highlights(doc.rope(), 0..python.len());
    let spans = tree.highlights_with_regions(doc.rope(), 0..python.len(), &found, &[]);
    // `let` is a JavaScript keyword now.
    assert_ne!(
        classes_at(&spans, python, "X =", "let"),
        classes_at(&plain, python, "X =", "let")
    );
    // The replacement field is host code: no JavaScript class lands on it.
    assert_eq!(
        classes_at(&spans, python, "X =", "value"),
        classes_at(&plain, python, "X =", "value")
    );
}

/// Implicit concatenation in Python is one region; the joins are hidden.
#[test]
fn python_concatenations_are_one_region() {
    let python = "# language=sql\nQ = (\"SELECT id \"  # columns\n     f'FROM {t}')\n";
    let (found, _) = regions(
        GrammarId::Python,
        python,
        &ide_lang_python::literals::PythonLiterals,
        &EmbeddedLimits::DEFAULT,
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].text, "SELECT id FROM __hole0__");
    let from = python.find("FROM").unwrap();
    assert_eq!(
        found[0].map.to_virtual(from, Affinity::Start),
        Mapped::Exact(10)
    );
    assert_eq!(&python[found[0].literal.clone()].chars().next(), &Some('"'));
}

/// Annotation text in a string or after the literal is not an annotation.
#[test]
fn only_comments_before_a_literal_annotate_it() {
    let rust = "fn f() {\n    let a = \"language=sql\"; // language=sql\n    let b = \"SELECT 1\";\n    let c = \"SELECT 2\"; /* language=sql */\n}\n";
    let (found, _) = regions(
        GrammarId::Rust,
        rust,
        &ide_lang_rust::literals::RustLiterals,
        &EmbeddedLimits::DEFAULT,
    );
    let texts: Vec<&str> = found.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(texts, ["SELECT 1"]);
}
