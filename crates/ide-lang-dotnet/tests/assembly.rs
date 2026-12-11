//! Phase 3 022: the .NET assembly inspector on a real compiled fixture.
//!
//! `tests/fixtures/assembly` holds `Lib.cs` and `Fix.csproj`, built with
//! the .NET 10 SDK (`dotnet build -c Debug`, deterministic, `PathMap` to
//! `/src/fixture`): `portable/` with a `.pdb` beside the assembly,
//! `embedded/` with the PDB inside it (`DebugType=embedded`). The opt-in
//! `assembly_real` test compiles the same source again.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, CancelToken, Inspection, Limits,
    MappingTarget, Probe, Provenance, ToolArg, VirtualDocument,
};
use ide_lang_dotnet::assembly::AssemblyProvider;

fn fixture(path: &str) -> Vec<u8> {
    std::fs::read(dir().join(path)).unwrap()
}

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/assembly")
}

fn input(dll: Vec<u8>, pdb: Option<Vec<u8>>) -> ArtifactInput {
    let mut input = ArtifactInput::new("Fix.dll", Arc::<[u8]>::from(dll));
    if let Some(pdb) = pdb {
        input.companions.push(("Fix.pdb".into(), Arc::from(pdb)));
    }
    input
}

fn budget() -> Budget {
    Budget::new(Limits::default(), CancelToken::new(), Instant::now())
}

fn portable() -> ArtifactInput {
    input(
        fixture("portable/Fix.dll"),
        Some(fixture("portable/Fix.pdb")),
    )
}

fn inspect(input: &ArtifactInput) -> Inspection {
    let inspection = AssemblyProvider::new().inspect(input, &budget()).unwrap();
    inspection.check(&Limits::default()).unwrap();
    inspection
}

fn document(input: &ArtifactInput, key: &str) -> VirtualDocument {
    let doc = AssemblyProvider::new()
        .document(input, key, &budget())
        .unwrap();
    doc.check(&Limits::default()).unwrap();
    doc
}

fn line_of(doc: &VirtualDocument, needle: &str) -> u32 {
    doc.text
        .lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("{needle} not in\n{}", doc.text)) as u32
        + 1
}

#[test]
fn metadata_tree_symbols_and_references() {
    let i = inspect(&portable());
    assert_eq!(i.kind, ".NET assembly");
    let summary = |k: &str| {
        i.summary
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(summary("Name"), Some("Fix"));
    assert_eq!(summary("Version"), Some("1.0.0.0"));
    assert_eq!(summary("Symbols"), Some("portable PDB"));
    assert!(i.warnings.is_empty(), "{:?}", i.warnings);
    let labels: Vec<&str> = i.nodes.iter().map(|n| n.label.as_str()).collect();
    for expected in [
        "System.Runtime 10.0.0.0",
        "System.Console 10.0.0.0",
        "Acme.Tools",
        "Calculator",
        "Calculator.Nested",
        "IShape",
        "Point",
        "SafeDivide",
        "Total",
        "Ratio",
    ] {
        assert!(labels.contains(&expected), "{expected}: {labels:?}");
    }
    let kind = |name: &str| {
        i.symbols
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.kind.as_str())
    };
    assert_eq!(kind("Acme.Tools.Calculator"), Some("class"));
    assert_eq!(kind("Acme.Tools.IShape"), Some("interface"));
    assert_eq!(kind("Acme.Tools.Point"), Some("struct"));
    assert_eq!(kind("Acme.Tools.Calculator.Add"), Some("method"));
    // Every type offers its IL (disassembled) and its C# (decompiled by
    // ilspycmd, run by the host).
    let cs = i
        .documents
        .iter()
        .find(|d| d.key == "cs/Acme.Tools.Calculator+Nested")
        .unwrap();
    assert_eq!(cs.provenance, Provenance::Decompiled);
    let tool = cs.tool.as_ref().unwrap();
    assert_eq!(tool.tool, "ilspycmd");
    assert_eq!(
        tool.args,
        [
            ToolArg::Text("-t".into()),
            ToolArg::Text("Acme.Tools.Calculator+Nested".into()),
            ToolArg::Input
        ]
    );
    assert!(
        tool.missing
            .contains("dotnet tool install --global ilspycmd")
    );
}

#[test]
fn il_shows_instructions_exception_regions_and_locals() {
    let input = portable();
    let doc = document(&input, "il/Acme.Tools.Calculator");
    assert_eq!(doc.provenance, Provenance::Disassembled);
    for expected in [
        ".class public Acme.Tools.Calculator extends System.Object",
        ".field private int32 total",
        ".property int32 Total",
        ".method public hidebysig instance int32 Add(int32 a, int32 b)",
        ".locals init (int32 V_0, int32 V_1)",
        "IL_0003: add",
        "IL_0007: ldfld int32 Acme.Tools.Calculator::total",
        "// .try IL_0001 to IL_0008 catch System.DivideByZeroException handler IL_0008 to IL_0019",
        "// .try IL_0001 to IL_0019 finally handler IL_0019 to IL_002a",
        "IL_000a: ldstr \"divide by zero\"",
        "IL_000f: call void System.Console::WriteLine(string)",
        "IL_0029: endfinally",
        "class System.Collections.Generic.List`1<string> Names(int32 count)",
        "callvirt instance void class System.Collections.Generic.List`1<string>::Add(!0)",
    ] {
        assert!(doc.text.contains(expected), "{expected}\n{}", doc.text);
    }
    // Symbols point at the method headers.
    let i = inspect(&input);
    let add = i
        .symbols
        .iter()
        .find(|s| s.name == "Acme.Tools.Calculator.SafeDivide")
        .unwrap();
    assert_eq!(add.line, Some(line_of(&doc, "instance int32 SafeDivide(")));
}

#[test]
fn il_lines_map_to_source_and_source_lines_to_il() {
    let input = portable();
    let doc = document(&input, "il/Acme.Tools.Calculator");
    let source = |needle: &str| doc.mapping(line_of(&doc, needle)).map(|m| m.target.clone());
    // `int sum = a + b;` is line 14 of Lib.cs; `total++` (in finally) 32.
    assert_eq!(
        source("IL_0003: add"),
        Some(MappingTarget::Source {
            path: "/src/fixture/Lib.cs".into(),
            line: 14
        })
    );
    let text = doc.text.clone();
    let finally = text
        .lines()
        .enumerate()
        .filter(|(_, l)| l.contains("IL_0022: add"))
        .map(|(i, _)| i as u32 + 1)
        .next()
        .unwrap();
    assert_eq!(
        doc.mapping(finally).map(|m| m.target.clone()),
        Some(MappingTarget::Source {
            path: "/src/fixture/Lib.cs".into(),
            line: 32
        })
    );
    let lib = std::fs::read_to_string(dir().join("Lib.cs")).unwrap();
    assert!(lib.lines().nth(13).unwrap().contains("int sum = a + b;"));
    assert!(lib.lines().nth(31).unwrap().contains("total++;"));
    // And back: the anchor for Lib.cs line 14 is the first instruction of
    // that statement.
    let i = inspect(&input);
    let anchor = i
        .anchors
        .iter()
        .find(|a| a.path == "/src/fixture/Lib.cs" && a.line == 14)
        .unwrap();
    assert_eq!(anchor.document, "il/Acme.Tools.Calculator");
    assert_eq!(anchor.document_line, line_of(&doc, "IL_0001: ldarg.1"));
}

#[test]
fn embedded_symbols_are_read_and_a_missing_pdb_is_explained() {
    let embedded = input(fixture("embedded/Fix.dll"), None);
    let i = inspect(&embedded);
    assert!(i.warnings.is_empty(), "{:?}", i.warnings);
    assert!(
        i.anchors
            .iter()
            .any(|a| a.path == "/src/fixture/Lib.cs" && a.line == 14)
    );
    // No PDB: IL still shows, unmapped, with the reason.
    let bare = input(fixture("portable/Fix.dll"), None);
    let i = inspect(&bare);
    assert!(i.anchors.is_empty());
    assert!(
        i.warnings
            .iter()
            .any(|w| w.contains("no symbols (Fix.pdb not found)"))
    );
    let doc = document(&bare, "il/Acme.Tools.Calculator");
    assert!(doc.mappings.is_empty());
    assert!(doc.unmapped.unwrap().contains("not mapped to source lines"));
    // A PDB from another build is not used.
    let mismatched = input(
        fixture("embedded/Fix.dll"),
        Some(fixture("portable/Fix.pdb")),
    );
    let i = inspect(&mismatched);
    // The embedded PDB matches and wins.
    assert!(!i.anchors.is_empty());
    let mut other = fixture("portable/Fix.pdb");
    // Change the PDB id (its first bytes of the #Pdb stream) by flipping
    // the GUID that the assembly's CodeView entry names in the file.
    let dll = fixture("portable/Fix.dll");
    let guid = codeview_guid(&dll);
    let at = other
        .windows(16)
        .position(|w| w == guid)
        .expect("the PDB holds its id");
    other[at] ^= 0xFF;
    let i = inspect(&input(dll, Some(other)));
    assert!(
        i.warnings.iter().any(|w| w.contains("another build")),
        "{:?}",
        i.warnings
    );
    assert!(i.anchors.is_empty());
}

fn codeview_guid(dll: &[u8]) -> [u8; 16] {
    let at = dll.windows(4).position(|w| w == b"RSDS").unwrap();
    dll[at + 4..at + 20].try_into().unwrap()
}

#[test]
fn damaged_assemblies_fail_without_panicking() {
    let provider = AssemblyProvider::new();
    let dll = fixture("portable/Fix.dll");
    let pdb = fixture("portable/Fix.pdb");
    // Truncated at every 32 bytes.
    for end in (0..dll.len()).step_by(32) {
        let damaged = input(dll[..end].to_vec(), Some(pdb.clone()));
        if let Ok(i) = provider.inspect(&damaged, &budget()) {
            i.check(&Limits::default()).unwrap();
        }
    }
    // Random byte changes in the assembly and the PDB (deterministic).
    let mut seed: u64 = 0x5EED;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for round in 0..1500 {
        let mut d = dll.clone();
        let mut p = pdb.clone();
        for _ in 0..1 + next() % 8 {
            let target = if round % 3 == 0 { &mut p } else { &mut d };
            let at = (next() as usize) % target.len();
            target[at] = next() as u8;
        }
        let damaged = input(d, Some(p));
        if let Ok(i) = provider.inspect(&damaged, &budget()) {
            i.check(&Limits::default()).unwrap();
            for entry in i.documents.iter().filter(|e| e.tool.is_none()).take(3) {
                if let Ok(doc) = provider.document(&damaged, &entry.key, &budget()) {
                    doc.check(&Limits::default()).unwrap();
                }
            }
        }
    }
    // Not an assembly at all.
    for bytes in [b"MZ".to_vec(), b"not a dll".to_vec(), Vec::new()] {
        assert!(matches!(
            provider.inspect(&input(bytes, None), &budget()),
            Err(ArtifactError::Malformed(_))
        ));
    }
}

#[test]
fn inspection_stops_when_cancelled() {
    let cancel = CancelToken::new();
    cancel.cancel();
    let budget = Budget::new(Limits::default(), cancel, Instant::now());
    assert!(matches!(
        AssemblyProvider::new().inspect(&portable(), &budget),
        Err(ArtifactError::Cancelled)
    ));
}

#[test]
fn sniffing_and_companions() {
    let p = AssemblyProvider::new();
    let head = fixture("portable/Fix.dll");
    assert!(p.sniff(&Probe {
        name: "Fix.dll",
        head: &head[..512]
    }));
    assert!(p.sniff(&Probe {
        name: "Tool.EXE",
        head: &head[..512]
    }));
    assert!(!p.sniff(&Probe {
        name: "Fix.zip",
        head: &head[..512]
    }));
    assert!(!p.sniff(&Probe {
        name: "x.dll",
        head: b"PK\x03\x04"
    }));
    assert_eq!(p.companions("Fix.dll"), ["Fix.pdb"]);
    // A PE image without a CLI header (a native DLL) is left to the
    // native inspector.
    let mut native = head[..512].to_vec();
    let pe = u32::from_le_bytes(native[0x3c..0x40].try_into().unwrap()) as usize;
    let magic = u16::from_le_bytes(native[pe + 24..pe + 26].try_into().unwrap());
    let cli = pe + 24 + if magic == 0x20b { 112 } else { 96 } + 14 * 8;
    native[cli..cli + 8].fill(0);
    assert!(!p.sniff(&Probe {
        name: "native.dll",
        head: &native
    }));
}
