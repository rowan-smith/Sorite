//! Markdown's embedded highlighting (ADR 0096: Markdown is the first host
//! on the embedded-language contract, with unchanged behaviour). The
//! golden file was recorded from the highlighter before the migration.

use ide_languages::{GrammarId, SyntaxTree};
use ide_text::Document;

fn render(source: &str) -> String {
    let doc = Document::from_text(source);
    let mut tree = SyntaxTree::new(GrammarId::Markdown).unwrap();
    tree.parse(doc.rope());
    let mut out = String::new();
    for span in tree.highlights(doc.rope(), 0..doc.len_bytes()) {
        out.push_str(&format!(
            "{}..{} {:?} {:?}\n",
            span.bytes.start,
            span.bytes.end,
            span.class,
            &source[span.bytes.clone()]
        ));
    }
    out
}

#[test]
fn markdown_highlighting_matches_the_recorded_output() {
    let source = include_str!("fixtures/markdown-injections.md");
    let golden = "tests/fixtures/markdown-injections.golden";
    let got = render(source);
    if std::env::var_os("SORITE_RECORD_GOLDEN").is_some() {
        std::fs::write(golden, &got).unwrap();
    }
    let want = std::fs::read_to_string(golden).unwrap();
    assert!(got == want, "highlighting changed:\n{got}");
}

#[test]
fn markdown_regions_carry_provenance_and_identity_maps() {
    use ide_languages::embedded::{Mapped, RegionSource};
    let source = include_str!("fixtures/markdown-injections.md");
    let doc = Document::from_text(source);
    let mut tree = SyntaxTree::new(GrammarId::Markdown).unwrap();
    tree.parse(doc.rope());
    let regions = tree.embedded_regions(doc.rope(), 0..doc.len_bytes(), 7);
    let found: Vec<(&str, RegionSource)> = regions
        .iter()
        .map(|r| (r.target.language.as_str(), r.provenance.source))
        .collect();
    // Untagged, unknown (`cobol`) and Markdown-in-Markdown fences are not
    // regions; `+++` is front matter only at the top.
    assert_eq!(
        found,
        [
            ("yaml", RegionSource::Syntactic),
            ("rust", RegionSource::Annotation),
            ("python", RegionSource::Annotation),
            ("json", RegionSource::Annotation),
            ("typescript", RegionSource::Annotation),
        ]
    );
    for r in &regions {
        assert_eq!(r.text, source[r.host.clone()]);
        assert_eq!(r.provenance.host_revision, 7);
        assert_eq!(r.provenance.contributor, "builtin:markdown");
        assert_eq!(
            r.map
                .to_virtual(r.host.start + 1, ide_languages::embedded::Affinity::Start),
            Mapped::Exact(1)
        );
    }
    // Only what intersects the range asked for.
    let rust = &regions[1];
    let some = tree.embedded_regions(doc.rope(), rust.host.clone(), 7);
    assert_eq!(some.len(), 1);
    assert_eq!(some[0].host, rust.host);
    // Other grammars have none.
    let mut plain = SyntaxTree::new(GrammarId::Rust).unwrap();
    plain.parse(doc.rope());
    assert!(
        plain
            .embedded_regions(doc.rope(), 0..doc.len_bytes(), 7)
            .is_empty()
    );
}

#[test]
fn an_oversized_fence_is_not_a_region() {
    let body = "x = 1\n".repeat(ide_languages::syntax::MAX_INJECTION_BYTES / 6 + 10);
    let source = format!("```py\n{body}```\n\n```py\ny = 2\n```\n");
    let doc = Document::from_text(&source);
    let mut tree = SyntaxTree::new(GrammarId::Markdown).unwrap();
    tree.parse(doc.rope());
    let regions = tree.embedded_regions(doc.rope(), 0..doc.len_bytes(), 1);
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].text, "y = 2\n");
}
