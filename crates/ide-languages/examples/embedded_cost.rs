//! Advisory measurements of embedded regions (ADR 0096) on the syntax
//! worker's path: per-keystroke work (incremental parse, then the region
//! scan the worker runs after each parse) and highlighting of a visible
//! window with and without regions, for Rust files with 0 to 2,000
//! annotated literals (alternately SQL, coloured by its lexer, and JSON).
//! "First" is a window nothing is cached for. Run with
//! `cargo run --release -p ide-languages --example embedded_cost`.
//! Figures vary by machine; they are recorded in the plan's ledger with
//! the machine they came from.

use std::time::{Duration, Instant};

use ide_languages::embedded::{EmbeddedLimits, Provenance, RegionSource};
use ide_languages::provider::LanguageProvider;
use ide_languages::{GrammarId, LanguageId, LexicalLanguage, SyntaxTree};
use ide_text::{Document, EditCommand, Selection};

fn source(annotated: usize, lines: usize) -> String {
    let mut out = String::new();
    let mut written = 0;
    let mut i = 0;
    while written < lines {
        if i < annotated && i % 2 == 0 {
            out.push_str(&format!(
                "fn q{i}() -> &'static str {{\n    // language=sql dialect=postgresql\n    \"SELECT a, b FROM t{i} WHERE x = $1 AND y = 'z\\n'\"\n}}\n"
            ));
            written += 4;
        } else if i < annotated {
            out.push_str(&format!(
                "fn j{i}() -> &'static str {{\n    // language=json\n    \"{{\\\"a\\\": [1, {i}, true], \\\"b\\\": null}}\"\n}}\n"
            ));
            written += 4;
        } else {
            out.push_str(&format!(
                "fn f{i}(x: u32) -> u32 {{\n    let y = x + {i};\n    y * 2\n}}\n"
            ));
            written += 4;
        }
        i += 1;
    }
    out
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn main() {
    let codec = ide_lang_rust::literals::RustLiterals;
    let provenance = Provenance {
        source: RegionSource::Annotation,
        contributor: "sorite.rust/literals".into(),
        activation: 1,
        host_revision: 1,
    };
    println!(
        "| annotated | lines | keystroke parse | region scan | regions | retained bytes | window highlight | first, with regions | with regions |"
    );
    println!("|---|---|---|---|---|---|---|---|---|");
    let lexical = [LexicalLanguage {
        language: LanguageId::new("sql"),
        highlighter: ide_lang_sql::analysis::SqlAnalysisProvider::new()
            .highlighter()
            .expect("SQL has a highlighter"),
        settings: Vec::new(),
    }];
    for annotated in [0usize, 64, 512, 2000] {
        let text = source(annotated, 10_000);
        let mut doc = Document::from_text(&text);
        let mut tree = SyntaxTree::new(GrammarId::Rust).unwrap();
        tree.parse(doc.rope());
        let middle = text.len() / 2;
        // Typing inside a name (`let y` becomes `let xy`): the tree stays
        // valid, as during ordinary typing.
        let at = middle + text[middle..].find("let y").unwrap() + "let ".len();
        let caret = doc.rope().byte_to_char(at);
        let mut parse = Vec::new();
        let mut scan = Vec::new();
        let mut found = (Vec::new(), Default::default());
        for k in 0..41 {
            let mut sel = Selection::caret(if k % 2 == 0 { caret } else { caret + 1 });
            let command = if k % 2 == 0 {
                EditCommand::Insert("x".into())
            } else {
                EditCommand::Backspace
            };
            let changes = doc.execute(&mut sel, command).unwrap();
            let started = Instant::now();
            for c in &changes {
                tree.edit(c);
            }
            tree.parse(doc.rope());
            parse.push(started.elapsed());
            let started = Instant::now();
            found =
                tree.annotated_regions(doc.rope(), &codec, &provenance, &EmbeddedLimits::DEFAULT);
            scan.push(started.elapsed());
        }
        let (regions, _) = &found;
        // What the region set keeps: texts, maps and the structs.
        let decoded: usize = regions
            .iter()
            .map(|r| {
                r.text.capacity()
                    + std::mem::size_of_val(r.map.segments())
                    + std::mem::size_of::<ide_languages::embedded::EmbeddedRegion>()
            })
            .sum();
        // The first 100 lines: 25 annotated literals when there are any,
        // half of them JSON (highlighted in its own grammar).
        let start = 0;
        let end = doc.rope().line_to_byte(100);
        let mut plain = Vec::new();
        let mut with = Vec::new();
        let started = Instant::now();
        std::hint::black_box(tree.highlights_with_regions(
            doc.rope(),
            start..end,
            regions,
            &lexical,
        ));
        let first = started.elapsed();
        for _ in 0..41 {
            let started = Instant::now();
            std::hint::black_box(tree.highlights(doc.rope(), start..end));
            plain.push(started.elapsed());
            let started = Instant::now();
            std::hint::black_box(tree.highlights_with_regions(
                doc.rope(),
                start..end,
                regions,
                &lexical,
            ));
            with.push(started.elapsed());
        }
        println!(
            "| {annotated} | 10,000 | {:.2?} | {:.2?} | {} | {} | {:.2?} | {:.2?} | {:.2?} |",
            median(parse),
            median(scan),
            regions.len(),
            decoded,
            median(plain),
            first,
            median(with)
        );
    }
}
