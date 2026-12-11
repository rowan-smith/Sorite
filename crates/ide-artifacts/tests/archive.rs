//! The archive inspector against well-formed, hostile and damaged
//! archives: listing, documents, mappings, traversal names, expansion
//! bombs, entry-count bombs, nesting, cancellation and random damage.

use std::io::{Cursor, Write};
use std::sync::Arc;
use std::time::Instant;

use ide_artifacts::archive::{declared_entries, safe_path};
use ide_artifacts::{
    ArchiveProvider, ArtifactError, ArtifactInput, ArtifactProvider, Budget, Hit, Limits, Probe,
    Provenance, compare, search, search_document,
};
use ide_contracts::CancelToken;
use zip::write::SimpleFileOptions;

fn zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in members {
        w.start_file(*name, options).unwrap();
        w.write_all(bytes).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn input(name: &str, bytes: Vec<u8>) -> ArtifactInput {
    ArtifactInput {
        name: name.into(),
        bytes: Arc::from(bytes),
    }
}

fn budget(limits: Limits) -> Budget {
    Budget::new(limits, CancelToken::new(), Instant::now())
}

fn jar() -> Vec<u8> {
    zip(&[
        (
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nMain-Class: com.x.Foo\r\nImplementation-Version: 2.1\r\n",
        ),
        ("com/x/Foo.class", b"\xca\xfe\xba\xbe\0\0\0\x41"),
        ("com/x/Foo$Inner.class", b"\xca\xfe\xba\xbe\0\0\0\x41"),
        (
            "com/x/Foo.java",
            b"package com.x;\n\nclass Foo {\n  int value() { return 4; }\n}\n",
        ),
        ("com/y/Bar.class", b"\xca\xfe\xba\xbe\0\0\0\x41"),
        ("README", b"A test library.\nFind value here.\n"),
    ])
}

#[test]
fn a_jar_is_listed_with_documents_symbols_and_mappings() {
    let p = ArchiveProvider::new();
    let bytes = jar();
    assert!(p.sniff(&Probe {
        name: "lib.jar",
        head: &bytes[..16]
    }));
    assert!(!p.sniff(&Probe {
        name: "lib.jar",
        head: b"\x7fELF"
    }));
    let i = p
        .inspect(&input("lib.jar", bytes.clone()), &budget(Limits::default()))
        .unwrap();
    assert_eq!(i.kind, "Java archive");
    assert!(
        i.summary
            .contains(&("Main-Class".into(), "com.x.Foo".into())),
        "{:?}",
        i.summary
    );
    assert!(i.summary.contains(&("Entries".into(), "6".into())));
    // A tree: folders once, members below them.
    let tree: Vec<(u16, &str)> = i
        .nodes
        .iter()
        .map(|n| (n.depth, n.label.as_str()))
        .collect();
    assert_eq!(
        tree,
        [
            (0, "META-INF"),
            (1, "MANIFEST.MF"),
            (0, "README"),
            (0, "com"),
            (1, "x"),
            (2, "Foo$Inner.class"),
            (2, "Foo.class"),
            (2, "Foo.java"),
            (1, "y"),
            (2, "Bar.class"),
        ]
    );
    // Classes map to their source member when the archive has it.
    let symbols: Vec<_> = i
        .symbols
        .iter()
        .map(|s| (s.name.as_str(), s.document.as_deref(), s.unmapped.is_some()))
        .collect();
    assert_eq!(
        symbols,
        [
            ("com.x.Foo$Inner", Some("com/x/Foo.java"), false),
            ("com.x.Foo", Some("com/x/Foo.java"), false),
            ("com.y.Bar", None, true),
        ]
    );
    let doc = p
        .document(
            &input("lib.jar", bytes.clone()),
            "com/x/Foo.java",
            &budget(Limits::default()),
        )
        .unwrap();
    assert_eq!(doc.language.as_deref(), Some("java"));
    assert_eq!(doc.provenance, Provenance::Original);
    assert!(doc.text.contains("return 4"));
    assert!(!doc.truncated);
    // Binary members are not documents; unknown keys are not found.
    assert!(matches!(
        p.document(
            &input("lib.jar", bytes.clone()),
            "com/x/Foo.class",
            &budget(Limits::default())
        ),
        Err(ArtifactError::Unsupported(_))
    ));
    assert!(matches!(
        p.document(
            &input("lib.jar", bytes),
            "nope.txt",
            &budget(Limits::default())
        ),
        Err(ArtifactError::NotFound(_))
    ));
    // Search and instruction search.
    let hits = search(&i, "foo", 10);
    assert_eq!(hits.first(), Some(&Hit::Symbol { index: 0 }));
    assert!(hits.iter().any(|h| matches!(h, Hit::Node { .. })));
    assert_eq!(
        search_document(&doc, "RETURN", 5),
        [Hit::Line {
            line: 4,
            column: 16
        }]
    );
}

#[test]
fn names_that_climb_out_or_are_absolute_are_flagged_and_never_opened() {
    for (name, ok) in [
        ("a/b.txt", true),
        ("./a//b.txt", true),
        ("../evil.txt", false),
        ("a/../../evil.txt", false),
        ("/etc/passwd", false),
        ("C:/win.txt", false),
        ("a\\..\\b.txt", false),
        ("a\0b", false),
        ("x!/y", false),
    ] {
        assert_eq!(safe_path(name).is_ok(), ok, "{name}");
    }
    let bytes = zip(&[
        ("../evil.txt", b"x"),
        ("/abs.txt", b"x"),
        ("fine.txt", b"fine"),
    ]);
    let p = ArchiveProvider::new();
    let i = p
        .inspect(&input("a.zip", bytes.clone()), &budget(Limits::default()))
        .unwrap();
    let flagged: Vec<_> = i
        .nodes
        .iter()
        .filter(|n| n.warning.is_some())
        .map(|n| n.label.as_str())
        .collect();
    assert_eq!(flagged.len(), 2, "{:?}", i.nodes);
    assert!(
        i.nodes
            .iter()
            .filter(|n| n.warning.is_some())
            .all(|n| n.document.is_none())
    );
    assert_eq!(i.documents.len(), 1);
    for key in ["../evil.txt", "/abs.txt", "evil.txt"] {
        assert!(
            p.document(
                &input("a.zip", bytes.clone()),
                key,
                &budget(Limits::default())
            )
            .is_err(),
            "{key}"
        );
    }
}

#[test]
fn expansion_bombs_stop_at_the_limits() {
    let zeros = vec![0u8; 4 * 1024 * 1024];
    let text = vec![b'a'; 4 * 1024 * 1024];
    let bytes = zip(&[("zeros.txt", &zeros), ("aaaa.txt", &text)]);
    assert!(bytes.len() < 100 * 1024, "compressed to {}", bytes.len());
    let p = ArchiveProvider::new();
    let doc = p.document(
        &input("bomb.zip", bytes.clone()),
        "aaaa.txt",
        &budget(Limits::default()),
    );
    assert!(
        matches!(&doc, Err(ArtifactError::Limit(why)) if why.contains("times")),
        "{doc:?}"
    );
    // The entry limit.
    let small = Limits {
        max_entry_bytes: 1024 * 1024,
        max_ratio: 100_000,
        ..Limits::default()
    };
    let doc = p.document(
        &input("bomb.zip", bytes.clone()),
        "aaaa.txt",
        &budget(small),
    );
    assert!(
        matches!(&doc, Err(ArtifactError::Limit(why)) if why.contains("past")),
        "{doc:?}"
    );
    // Listing never expands members: a nested bomb is listed, and opening
    // one of its members stops at the ratio.
    let outer = zip(&[("inner.zip", &bytes), ("ok.txt", b"ok")]);
    let i = p
        .inspect(
            &input("outer.zip", outer.clone()),
            &budget(Limits::default()),
        )
        .unwrap();
    assert!(i.documents.iter().any(|d| d.key == "inner.zip!/aaaa.txt"));
    let doc = p.document(
        &input("outer.zip", outer.clone()),
        "inner.zip!/aaaa.txt",
        &budget(Limits::default()),
    );
    assert!(matches!(&doc, Err(ArtifactError::Limit(_))), "{doc:?}");
    // The whole-inspection limit ends the listing.
    let limits = Limits {
        max_expanded_bytes: 4 * 1024,
        ..Limits::default()
    };
    let i = p.inspect(&input("outer.zip", outer), &budget(limits));
    assert!(
        matches!(&i, Err(ArtifactError::Limit(why)) if why.contains("in total")),
        "{i:?}"
    );
}

#[test]
fn an_archive_declaring_too_many_entries_is_refused_before_reading() {
    let mut bytes = zip(&[("a.txt", b"a"), ("b.txt", b"b")]);
    assert_eq!(declared_entries(&bytes).unwrap(), 2);
    // Claim 60 000 entries in the end record.
    let at = bytes
        .windows(4)
        .rposition(|w| w == [0x50, 0x4b, 0x05, 0x06])
        .unwrap();
    bytes[at + 8..at + 10].copy_from_slice(&60_000u16.to_le_bytes());
    bytes[at + 10..at + 12].copy_from_slice(&60_000u16.to_le_bytes());
    let limits = Limits {
        max_entries: 100,
        ..Limits::default()
    };
    let r = ArchiveProvider::new().inspect(&input("many.zip", bytes), &budget(limits));
    assert!(
        matches!(&r, Err(ArtifactError::Limit(why)) if why.contains("60000")),
        "{r:?}"
    );
}

#[test]
fn damaged_input_is_reported_not_trusted() {
    let p = ArchiveProvider::new();
    for bytes in [
        b"PK\x03\x04 not really a zip".to_vec(),
        Vec::new(),
        jar()[..40].to_vec(),
    ] {
        let r = p.inspect(&input("bad.zip", bytes), &budget(Limits::default()));
        assert!(matches!(r, Err(ArtifactError::Malformed(_))), "{r:?}");
    }
}

#[test]
fn nested_archives_open_within_the_nesting_limit() {
    let inner = jar();
    let war = zip(&[
        ("WEB-INF/lib/inner.jar", &inner),
        ("index.html", b"<p>hi</p>"),
    ]);
    let p = ArchiveProvider::new();
    let i = p
        .inspect(&input("app.war", war.clone()), &budget(Limits::default()))
        .unwrap();
    assert!(
        i.documents
            .iter()
            .any(|d| d.key == "WEB-INF/lib/inner.jar!/com/x/Foo.java")
    );
    let doc = p
        .document(
            &input("app.war", war.clone()),
            "WEB-INF/lib/inner.jar!/README",
            &budget(Limits::default()),
        )
        .unwrap();
    assert!(doc.text.starts_with("A test library"));
    // Deeper than allowed: listed, not opened.
    let mut nested = war;
    for n in 0..3 {
        nested = zip(&[(&format!("level{n}.zip"), &nested)]);
    }
    let i = p
        .inspect(&input("deep.zip", nested), &budget(Limits::default()))
        .unwrap();
    assert!(
        i.warnings.iter().any(|w| w.contains("nested more than 3")),
        "{:?}",
        i.warnings
    );
}

#[test]
fn cancellation_and_oversized_documents() {
    let p = ArchiveProvider::new();
    let cancel = CancelToken::new();
    cancel.cancel();
    let r = p.inspect(
        &input("lib.jar", jar()),
        &Budget::new(Limits::default(), cancel, Instant::now()),
    );
    assert_eq!(r, Err(ArtifactError::Cancelled));
    let long = "line\n".repeat(1000);
    let bytes = zip(&[("long.txt", long.as_bytes())]);
    let limits = Limits {
        max_document_bytes: 1000,
        ..Limits::default()
    };
    let i = p
        .inspect(&input("l.zip", bytes.clone()), &budget(limits))
        .unwrap();
    assert!(i.documents.is_empty(), "too large to list as a document");
    let doc = p
        .document(&input("l.zip", bytes), "long.txt", &budget(limits))
        .unwrap();
    assert!(doc.truncated);
    assert_eq!(doc.text.len(), 1000);
    assert!(doc.check(&limits).is_ok());
}

#[test]
fn packages_and_wheels_are_described() {
    let p = ArchiveProvider::new();
    let nupkg = zip(&[
        (
            "Demo.nuspec",
            b"<package><metadata><id>Demo</id><version>1.2.3</version><authors>me</authors></metadata></package>",
        ),
        ("lib/net8.0/Demo.dll", b"MZ\x90\0"),
    ]);
    let i = p
        .inspect(
            &input("Demo.1.2.3.nupkg", nupkg),
            &budget(Limits::default()),
        )
        .unwrap();
    assert_eq!(i.kind, "NuGet package");
    assert!(i.summary.contains(&("version".into(), "1.2.3".into())));
    assert!(
        i.symbols
            .iter()
            .any(|s| s.kind == "assembly" && s.unmapped.is_some())
    );
    let wheel = zip(&[
        ("demo/__init__.py", b"VALUE = 1\n"),
        ("demo/util.py", b"def f():\n    return 2\n"),
        (
            "demo-1.0.dist-info/METADATA",
            b"Metadata-Version: 2.1\nName: demo\nVersion: 1.0\n",
        ),
    ]);
    let i = p
        .inspect(
            &input("demo-1.0-py3-none-any.whl", wheel),
            &budget(Limits::default()),
        )
        .unwrap();
    assert_eq!(i.kind, "Python wheel");
    assert!(i.summary.contains(&("Name".into(), "demo".into())));
    let modules: Vec<_> = i
        .symbols
        .iter()
        .map(|s| (s.name.as_str(), s.document.as_deref()))
        .collect();
    assert_eq!(
        modules,
        [
            ("demo", Some("demo/__init__.py")),
            ("demo.util", Some("demo/util.py"))
        ]
    );
}

#[test]
fn two_versions_are_compared() {
    let p = ArchiveProvider::new();
    let old = p
        .inspect(
            &input("a.zip", zip(&[("a.txt", b"one"), ("b.txt", b"two")])),
            &budget(Limits::default()),
        )
        .unwrap();
    let new = p
        .inspect(
            &input(
                "a.zip",
                zip(&[("a.txt", b"one, longer"), ("c.txt", b"three")]),
            ),
            &budget(Limits::default()),
        )
        .unwrap();
    let c = compare(&old, &new, 100);
    assert_eq!(c.added, ["c.txt"]);
    assert_eq!(c.removed, ["b.txt"]);
    assert_eq!(c.changed.len(), 1);
    assert_eq!(c.changed[0].0, "a.txt");
    assert!(!c.truncated);
    assert!(compare(&old, &new, 1).truncated);
}

/// Random damage never panics: every result is a value or an error.
#[test]
fn random_damage_never_panics() {
    let base = zip(&[
        ("META-INF/MANIFEST.MF", b"Main-Class: A\n"),
        ("inner.zip", &zip(&[("x.txt", b"x")])),
        ("a/b.txt", b"hello"),
    ]);
    let p = ArchiveProvider::new();
    let mut seed: u64 = 0x5eed;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..2000 {
        let mut bytes = base.clone();
        for _ in 0..1 + next() % 8 {
            let at = usize::try_from(next() % bytes.len() as u64).unwrap();
            bytes[at] = u8::try_from(next() % 256).unwrap();
        }
        if next() % 10 == 0 {
            let len = usize::try_from(next() % bytes.len() as u64).unwrap();
            bytes.truncate(len);
        }
        let input = input("x.zip", bytes);
        if let Ok(i) = p.inspect(&input, &budget(Limits::default())) {
            assert!(i.check(&Limits::default()).is_ok());
            for d in i.documents.iter().take(3) {
                let _ = p.document(&input, &d.key, &budget(Limits::default()));
            }
        }
    }
}
