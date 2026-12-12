//! Phase 3 025: generated JavaScript with its source map.
//!
//! `tests/fixtures/generated/src/cart.ts` compiled by TypeScript 7.0.2:
//! `out/` with `--target es2020 --sourceMap` (a `cart.js.map` beside it,
//! sources not embedded) and `out-inline/` with `--target es2015
//! --inlineSourceMap --inlineSources` (a `data:` URL with the source).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, CancelToken, Inspection, Limits,
    MappingTarget, Probe, Provenance, VirtualDocument,
};
use ide_lang_javascript::generated::{GENERATED_KEY, GeneratedProvider};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated")
}

fn input(relative: &str, with_map: bool) -> ArtifactInput {
    let path = dir().join(relative);
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let mut input = ArtifactInput::new(
        name.clone(),
        Arc::<[u8]>::from(std::fs::read(&path).unwrap()),
    );
    let map = path.with_file_name(format!("{name}.map"));
    if with_map && map.exists() {
        input.companions.push((
            format!("{name}.map"),
            Arc::<[u8]>::from(std::fs::read(map).unwrap()),
        ));
    }
    input
}

fn budget(limits: Limits) -> Budget {
    Budget::new(limits, CancelToken::new(), Instant::now())
}

fn inspect(input: &ArtifactInput) -> Inspection {
    let i = GeneratedProvider::new()
        .inspect(input, &budget(Limits::default()))
        .unwrap();
    i.check(&Limits::default()).unwrap();
    i
}

fn document(input: &ArtifactInput, key: &str) -> VirtualDocument {
    let d = GeneratedProvider::new()
        .document(input, key, &budget(Limits::default()))
        .unwrap();
    d.check(&Limits::default()).unwrap();
    d
}

fn line_of(text: &str, needle: &str) -> u32 {
    text.lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no {needle:?}")) as u32
        + 1
}

const TS: &str = include_str!("fixtures/generated/src/cart.ts");

#[test]
fn a_map_beside_the_file_maps_generated_lines_to_the_typescript() {
    let input = input("out/cart.js", true);
    let inspection = inspect(&input);
    assert_eq!(inspection.kind, "Generated JavaScript");
    assert!(
        inspection
            .summary
            .contains(&("Source map".into(), "cart.js.map".into())),
        "{:?}",
        inspection.summary
    );
    assert!(
        inspection
            .summary
            .contains(&("Embedded sources".into(), "0 of 1".into()))
    );
    let js = document(&input, GENERATED_KEY);
    assert_eq!(js.provenance, Provenance::Generated);
    // `sum += line.quantity * line.price;` in both files.
    let generated = line_of(&js.text, "sum += line.quantity");
    let original = line_of(TS, "sum += line.quantity");
    assert_eq!(
        js.mapping(generated).unwrap().target,
        MappingTarget::Source {
            path: "../src/cart.ts".into(),
            line: original
        }
    );
    // And back: the anchor of that TypeScript line.
    assert!(
        inspection.anchors.iter().any(|a| a.path == "../src/cart.ts"
            && a.line == original
            && a.document_line == generated)
    );
    // The `"use strict"` prologue has no segment: unmapped, not inferred.
    assert!(js.mapping(1).is_none());
    assert!(
        js.unmapped
            .as_deref()
            .unwrap()
            .contains("nothing is inferred")
    );
    // The source is not embedded: listed, with the reason.
    assert_eq!(inspection.symbols[0].name, "../src/cart.ts");
    assert!(inspection.symbols[0].document.is_none());
}

#[test]
fn an_inline_map_with_sources_navigates_inside_the_artifact() {
    let input = input("out-inline/cart.js", false);
    let inspection = inspect(&input);
    assert!(
        inspection
            .summary
            .contains(&("Source map".into(), "inline (data: URL)".into()))
    );
    let source = document(&input, "source/0");
    assert_eq!(source.provenance, Provenance::Original);
    assert_eq!(source.language.as_deref(), Some("typescript"));
    assert_eq!(source.text.trim_end(), TS.trim_end());
    // Original line -> generated line, and the generated line maps back.
    let original = line_of(TS, "throw new Error");
    let MappingTarget::Document { key, line } = source.mapping(original).unwrap().target.clone()
    else {
        panic!("an embedded source maps to the generated document");
    };
    assert_eq!(key, GENERATED_KEY);
    let js = document(&input, GENERATED_KEY);
    assert!(
        js.text
            .lines()
            .nth(line as usize - 1)
            .unwrap()
            .contains("throw new Error")
    );
    assert!(matches!(
        js.mapping(line).unwrap().target,
        MappingTarget::Source { line: l, .. } if l == original
    ));
}

#[test]
fn malformed_oversized_and_missing_maps_are_reported_not_fatal() {
    // No map at all.
    let mut plain = ArtifactInput::new("plain.js", Arc::<[u8]>::from(&b"let a = 1;\n"[..]));
    let i = inspect(&plain);
    assert!(i.summary.contains(&("Source map".into(), "none".into())));
    // A broken map: a warning, and the text is still shown unmapped.
    plain.companions.push((
        "plain.js.map".into(),
        Arc::<[u8]>::from(&b"{\"version\":3,"[..]),
    ));
    let i = inspect(&plain);
    assert!(
        i.warnings.iter().any(|w| w.starts_with("source map:")),
        "{:?}",
        i.warnings
    );
    let d = document(&plain, GENERATED_KEY);
    assert!(d.mappings.is_empty() && d.text.contains("let a"));
    // Bad VLQ, an unsupported version and indexed maps.
    for map in [
        r#"{"version":3,"sources":["a.ts"],"mappings":"!!!"}"#,
        r#"{"version":2,"sources":["a.ts"],"mappings":"AAAA"}"#,
        r#"{"version":3,"sections":[]}"#,
    ] {
        let mut input = ArtifactInput::new("x.js", Arc::<[u8]>::from(&b"x;\n"[..]));
        input
            .companions
            .push(("x.js.map".into(), Arc::<[u8]>::from(map.as_bytes())));
        assert!(!inspect(&input).warnings.is_empty(), "{map}");
    }
    // A map that names a file not beside it is not fetched.
    let named = ArtifactInput::new(
        "y.js",
        Arc::<[u8]>::from(&b"y;\n//# sourceMappingURL=https://example.com/y.js.map\n"[..]),
    );
    assert!(inspect(&named).warnings[0].contains("is not read"));
    // More segments than the limit allows.
    let limits = Limits {
        max_mappings: 3,
        ..Limits::default()
    };
    let input = input("out/cart.js", true);
    let i = GeneratedProvider::new()
        .inspect(&input, &budget(limits))
        .unwrap();
    assert!(
        i.warnings.iter().any(|w| w.contains("more than 3")),
        "{:?}",
        i.warnings
    );
}

#[test]
fn only_text_javascript_is_taken_and_cancellation_stops_it() {
    let p = GeneratedProvider::new();
    assert!(p.sniff(&Probe {
        name: "app.mjs",
        head: b"export {}"
    }));
    assert!(!p.sniff(&Probe {
        name: "app.ts",
        head: b"export {}"
    }));
    assert!(!p.sniff(&Probe {
        name: "app.js",
        head: b"\0asm"
    }));
    let cancel = CancelToken::new();
    cancel.cancel();
    let budget = Budget::new(Limits::default(), cancel, Instant::now());
    assert!(matches!(
        p.inspect(&input("out/cart.js", true), &budget),
        Err(ArtifactError::Cancelled)
    ));
}
