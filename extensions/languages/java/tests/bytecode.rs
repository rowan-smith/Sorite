//! Phase 3 023: the Java class inspector on real compiled classes.
//!
//! `tests/fixtures/bytecode/src` holds `Cart.java` and `Main.java`, built
//! with JDK 25 `javac -g --release 17`: `shop.jar` (classes),
//! `shop-with-sources.jar` (classes and sources), `Cart.class`, and
//! `Cart-nodebug.class` (`-g:none`). The opt-in `bytecode_real` test
//! compares the instructions with `javap`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, CancelToken, Inspection, Limits,
    MappingTarget, Probe, Provenance, ToolArg, VirtualDocument,
};
use ide_lang_java::bytecode::ClassProvider;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bytecode")
}

fn input(name: &str) -> ArtifactInput {
    ArtifactInput::new(
        name,
        Arc::<[u8]>::from(std::fs::read(dir().join(name)).unwrap()),
    )
}

fn budget() -> Budget {
    Budget::new(Limits::default(), CancelToken::new(), Instant::now())
}

fn inspect(input: &ArtifactInput) -> Inspection {
    let i = ClassProvider::new().inspect(input, &budget()).unwrap();
    i.check(&Limits::default()).unwrap();
    i
}

fn document(input: &ArtifactInput, key: &str) -> VirtualDocument {
    let d = ClassProvider::new()
        .document(input, key, &budget())
        .unwrap();
    d.check(&Limits::default()).unwrap();
    d
}

fn line_of(doc: &VirtualDocument, needle: &str) -> u32 {
    doc.text
        .lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle} not in\n{}", doc.text)) as u32
        + 1
}

const CART: &str = "bytecode/com/acme/shop/Cart.class";

#[test]
fn a_jar_lists_classes_members_and_documents() {
    let i = inspect(&input("shop.jar"));
    assert!(i.warnings.is_empty(), "{:?}", i.warnings);
    let summary = |k: &str| {
        i.summary
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(summary("Classes"), Some("4"));
    assert_eq!(summary("Java"), Some("17"));
    // The manifest from the archive view is still there.
    assert!(i.documents.iter().any(|d| d.key == "META-INF/MANIFEST.MF"));
    let symbols: Vec<(&str, &str)> = i
        .symbols
        .iter()
        .map(|s| (s.name.as_str(), s.kind.as_str()))
        .collect();
    for expected in [
        ("com.acme.shop.Cart", "class"),
        ("com.acme.shop.Cart.Visitor", "interface"),
        ("com.acme.shop.Cart.Line", "class"),
        ("com.acme.shop.Main", "class"),
        ("com.acme.shop.Cart.add", "method"),
        ("com.acme.shop.Cart.safeDivide", "method"),
        ("com.acme.shop.Main.main", "method"),
    ] {
        assert!(
            symbols.contains(&expected),
            "{expected:?} not in {symbols:?}"
        );
    }
    // Each class once: the archive's own class entries were replaced.
    assert_eq!(
        symbols
            .iter()
            .filter(|(n, _)| *n == "com.acme.shop.Cart")
            .count(),
        1
    );
    let labels: Vec<&str> = i.nodes.iter().map(|n| n.label.as_str()).collect();
    assert!(
        labels.contains(&"public int add(java.lang.String, int)"),
        "{labels:?}"
    );
    assert!(labels.contains(&"items"), "{labels:?}");
    // Bytecode for every class; Java (decompiled, by a tool) for outer
    // classes only.
    let cart = i.documents.iter().find(|d| d.key == CART).unwrap();
    assert_eq!(cart.provenance, Provenance::Disassembled);
    assert!(cart.tool.is_none());
    let java = i
        .documents
        .iter()
        .find(|d| d.key == "java/com/acme/shop/Cart.class")
        .unwrap();
    assert_eq!(java.provenance, Provenance::Decompiled);
    let tool = java.tool.as_ref().unwrap();
    assert_eq!(tool.tool, "vineflower");
    assert_eq!(
        tool.args,
        [
            ToolArg::Text("--log-level=error".into()),
            ToolArg::Text("--only=com/acme/shop/Cart".into()),
            ToolArg::Input
        ]
    );
    assert!(tool.missing.contains("vineflower"));
    assert!(
        !i.documents
            .iter()
            .any(|d| d.key.starts_with("java/") && d.key.contains('$'))
    );
}

#[test]
fn bytecode_shows_pool_constants_offsets_locals_and_exception_tables() {
    let doc = document(&input("shop.jar"), CART);
    assert_eq!(doc.provenance, Provenance::Disassembled);
    let text = &doc.text;
    for expected in [
        "public class com.acme.shop.Cart",
        "// Source: com/acme/shop/Cart.java",
        "private final java.util.List items;",
        "public static final java.lang.String NAME = \"cart\";",
        "public int add(java.lang.String, int);",
        "// max_stack",
        "// local 0 this: com.acme.shop.Cart",
        "// local 1 item: java.lang.String",
        "L0: aload_0",
        "getfield com/acme/shop/Cart.total:I",
        "invokeinterface java/util/List.add:(Ljava/lang/Object;)Z, 2",
        "ldc \"divide by zero\"",
        "idiv",
        "catch java.lang.ArithmeticException -> L",
        "catch any (finally) -> L",
        "tableswitch {",
        "default: L",
    ] {
        assert!(text.contains(expected), "{expected:?} not in\n{text}");
    }
    // Long constants of the nested class are read (two pool slots).
    let line = document(&input("shop.jar"), "bytecode/com/acme/shop/Cart$Line.class");
    assert!(line.text.contains("1099511627776L"), "{}", line.text);
}

#[test]
fn lines_map_to_the_recorded_source_or_the_bundled_one() {
    // Classes only: the recorded path, resolved by the host.
    let doc = document(&input("shop.jar"), CART);
    let at = line_of(&doc, "invokeinterface java/util/List.add");
    let mapped = doc.mappings.iter().find(|m| m.line == at).unwrap();
    assert_eq!(
        mapped.target,
        MappingTarget::Source {
            path: "com/acme/shop/Cart.java".into(),
            line: 13
        }
    );
    let i = inspect(&input("shop.jar"));
    assert!(
        i.anchors
            .iter()
            .any(|a| a.path == "com/acme/shop/Cart.java" && a.line == 20 && a.document == CART)
    );
    // With sources in the JAR: the member document.
    let doc = document(&input("shop-with-sources.jar"), CART);
    let at = line_of(&doc, "idiv");
    let mapped = doc.mappings.iter().find(|m| m.line == at).unwrap();
    assert_eq!(
        mapped.target,
        MappingTarget::Document {
            key: "com/acme/shop/Cart.java".into(),
            line: 20
        }
    );
    // The bundled source opens as a document of the JAR.
    let source = document(&input("shop-with-sources.jar"), "com/acme/shop/Cart.java");
    assert!(
        source
            .text
            .lines()
            .nth(19)
            .unwrap()
            .contains("return a / b;")
    );
}

#[test]
fn a_single_class_file_and_one_without_debug_data() {
    let i = inspect(&input("Cart.class"));
    assert_eq!(i.kind, "Java class");
    let java = i
        .documents
        .iter()
        .find(|d| d.key.starts_with("java/"))
        .unwrap();
    assert_eq!(
        java.tool.as_ref().unwrap().args,
        [ToolArg::Text("--log-level=error".into()), ToolArg::Input]
    );
    let doc = document(&input("Cart.class"), "bytecode/Cart.class");
    assert!(!doc.mappings.is_empty());

    let bare = input("Cart-nodebug.class");
    let doc = document(&bare, "bytecode/Cart-nodebug.class");
    assert!(doc.mappings.is_empty());
    assert!(
        doc.unmapped.as_deref().unwrap().contains("no source file"),
        "{:?}",
        doc.unmapped
    );
    assert!(doc.text.contains("// Source: not recorded"));
    assert!(!doc.text.contains("// local"));
    assert!(inspect(&bare).anchors.is_empty());
}

#[test]
fn sniffing_takes_classes_and_jars_only() {
    let p = ClassProvider::new();
    let probe = |name, head| Probe { name, head };
    assert!(p.sniff(&probe("A.class", b"\xCA\xFE\xBA\xBE\0\0\0\x3d")));
    assert!(p.sniff(&probe("a.jar", b"PK\x03\x04")));
    assert!(p.sniff(&probe("a.war", b"PK\x03\x04")));
    assert!(!p.sniff(&probe("a.zip", b"PK\x03\x04")));
    assert!(!p.sniff(&probe("a.nupkg", b"PK\x03\x04")));
    assert!(!p.sniff(&probe("A.class", b"PK\x03\x04")));
}

#[test]
fn damaged_classes_never_panic_and_cancellation_stops_work() {
    let original = std::fs::read(dir().join("Cart.class")).unwrap();
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let p = ClassProvider::new();
    for round in 0..1500 {
        let mut bytes = original.clone();
        if round % 5 == 0 {
            bytes.truncate((next() as usize) % bytes.len());
        } else {
            for _ in 0..1 + next() % 8 {
                let at = (next() as usize) % bytes.len();
                bytes[at] = next() as u8;
            }
        }
        let input = ArtifactInput::new("Cart.class", Arc::<[u8]>::from(bytes));
        if let Ok(i) = p.inspect(&input, &budget()) {
            i.check(&Limits::default()).unwrap();
        }
        if let Ok(d) = p.document(&input, "bytecode/Cart.class", &budget()) {
            d.check(&Limits::default()).unwrap();
        }
    }
    let jar = std::fs::read(dir().join("shop.jar")).unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let cancelled = Budget::new(Limits::default(), cancel, Instant::now());
    let input = ArtifactInput::new("shop.jar", Arc::<[u8]>::from(jar));
    assert_eq!(
        p.inspect(&input, &cancelled).unwrap_err(),
        ArtifactError::Cancelled
    );
    let limits = Limits {
        time: Duration::ZERO,
        ..Limits::default()
    };
    let expired = Budget::new(limits, CancelToken::new(), Instant::now());
    assert_eq!(
        p.inspect(&input, &expired).unwrap_err(),
        ArtifactError::TimedOut
    );
}

#[test]
fn an_oversized_jar_is_refused_before_reading() {
    let jar = std::fs::read(dir().join("shop.jar")).unwrap();
    let limits = Limits {
        max_entries: 3,
        ..Limits::default()
    };
    let b = Budget::new(limits, CancelToken::new(), Instant::now());
    let input = ArtifactInput::new("shop.jar", Arc::<[u8]>::from(jar));
    assert!(matches!(
        ClassProvider::new().inspect(&input, &b),
        Err(ArtifactError::Limit(_))
    ));
}
