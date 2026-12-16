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

    // Bounds: one region kept, one reported dropped.
    let (found, dropped) = regions(
        GrammarId::Rust,
        RUST,
        &ide_lang_rust::literals::RustLiterals,
        &EmbeddedLimits {
            max_regions: 1,
            ..EmbeddedLimits::DEFAULT
        },
    );
    assert_eq!((found.len(), dropped.over_limit), (1, 1));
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
