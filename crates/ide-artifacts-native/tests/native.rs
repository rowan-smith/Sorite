//! Phase 3 024: the native inspector on real binaries.
//!
//! `tests/fixtures/src/shapes.cpp` built with clang 18 as freestanding
//! static executables (`-nostdlib -static -fuse-ld=lld -Wl,-e,main`,
//! `-fdebug-prefix-map` of the fixture folder to `/src/shapes`): `shapes-x64-debug` (`-g -O0`),
//! `shapes-x64-release` (`-g -O2`), `shapes-x64-stripped` (release,
//! stripped), `shapes-arm64-debug` (AArch64, `-g -O0`), and
//! `shapes-riscv64.o` (an object of an architecture not disassembled).
//! `src/lib.rs` built by rustc as `--emit=obj` for
//! `x86_64-pc-windows-gnu` (COFF) and `x86_64-apple-darwin` (Mach-O).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, CancelToken, Inspection, Limits,
    MappingTarget, Probe, Provenance, VirtualDocument,
};
use ide_artifacts_native::NativeProvider;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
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
    let i = NativeProvider::new().inspect(input, &budget()).unwrap();
    i.check(&Limits::default()).unwrap();
    i
}

fn document(input: &ArtifactInput, key: &str) -> VirtualDocument {
    let d = NativeProvider::new()
        .document(input, key, &budget())
        .unwrap();
    d.check(&Limits::default()).unwrap();
    d
}

fn function_key(i: &Inspection, name: &str) -> String {
    i.symbols
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| {
            panic!(
                "{name} not in {:?}",
                i.symbols.iter().map(|s| &s.name).collect::<Vec<_>>()
            )
        })
        .document
        .clone()
        .unwrap()
}

const SOURCE: &str = "/src/shapes/src/shapes.cpp";

#[test]
fn an_x86_64_debug_executable_lists_disassembles_and_maps_lines() {
    let input = input("shapes-x64-debug");
    let i = inspect(&input);
    assert_eq!(i.kind, "Native executable");
    let summary = |k: &str| {
        i.summary
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(summary("Format"), Some("Elf"));
    assert_eq!(summary("Architecture"), Some("X86_64"));
    assert_eq!(summary("Debug info"), Some("DWARF lines"));
    assert!(i.warnings.is_empty(), "{:?}", i.warnings);
    // Demangled C++ names; sections listed.
    let key = function_key(&i, "shapes::area(shapes::Rect const&)");
    function_key(&i, "shapes::classify(int)");
    function_key(&i, "main");
    assert!(i.nodes.iter().any(|n| n.label == ".text"));
    // Address ranges for the debugger, one per function.
    let range = i.ranges.iter().find(|r| r.document == key).unwrap();
    assert!(range.end > range.start);

    let doc = document(&input, &key);
    assert_eq!(doc.provenance, Provenance::Disassembled);
    assert!(
        doc.text.contains("_ZN6shapes4areaERKNS_4RectE: .text"),
        "{}",
        doc.text
    );
    assert!(doc.text.contains("push rbp"), "{}", doc.text);
    assert!(doc.text.contains("imul eax,"), "{}", doc.text);
    // `int a = r.w * r.h;` is line 11 of the source.
    let imul = doc.text.lines().position(|l| l.contains("imul")).unwrap() as u32 + 1;
    let mapped = doc.mappings.iter().find(|m| m.line == imul).unwrap();
    assert_eq!(
        mapped.target,
        MappingTarget::Source {
            path: SOURCE.into(),
            line: 11
        }
    );
    // Each instruction line has its address; the first is the range start.
    assert_eq!(doc.addresses.first().map(|a| a.1), Some(range.start));
    assert_eq!(doc.addresses.len(), doc.text.lines().count() - 2);
    // The way back: line 11 leads to the `imul` block.
    assert!(
        i.anchors.iter().any(|a| a.path == SOURCE
            && a.line == 11
            && a.document == key
            && a.document_line <= imul)
    );
}

#[test]
fn debug_and_release_builds_differ_and_are_both_read() {
    let debug = inspect(&input("shapes-x64-debug"));
    let release = inspect(&input("shapes-x64-release"));
    let size = |i: &Inspection, name: &str| {
        let key = function_key(i, name);
        let r = i.ranges.iter().find(|r| r.document == key).unwrap();
        r.end - r.start
    };
    // -O2 makes `area` and `classify` smaller than -O0 does.
    assert!(size(&release, "shapes::classify(int)") < size(&debug, "shapes::classify(int)"));
    assert!(
        size(&release, "shapes::area(shapes::Rect const&)")
            < size(&debug, "shapes::area(shapes::Rect const&)")
    );
    let comparison = ide_artifacts::compare(&debug, &release, 100);
    assert!(
        !comparison.changed.is_empty() || !comparison.added.is_empty(),
        "{comparison:?}"
    );
}

#[test]
fn aarch64_is_disassembled_with_lines() {
    let input = input("shapes-arm64-debug");
    let i = inspect(&input);
    assert!(
        i.summary
            .contains(&("Architecture".into(), "Aarch64".into()))
    );
    let key = function_key(&i, "shapes::area(shapes::Rect const&)");
    let doc = document(&input, &key);
    assert!(doc.text.contains("AArch64"), "{}", doc.text);
    assert!(doc.text.contains("mul w8, w8, w9"), "{}", doc.text);
    let mul = doc.text.lines().position(|l| l.contains("mul w8")).unwrap() as u32 + 1;
    assert_eq!(
        doc.mappings.iter().find(|m| m.line == mul).unwrap().target,
        MappingTarget::Source {
            path: SOURCE.into(),
            line: 11
        }
    );
}

#[test]
fn rust_symbols_in_coff_and_mach_o_objects() {
    for name in ["lib-x86_64-pc-windows-gnu.o", "lib-x86_64-apple-darwin.o"] {
        let input = input(name);
        let i = inspect(&input);
        assert_eq!(i.kind, "Native object file", "{name}");
        let key = function_key(&i, "lib::checked_scale");
        function_key(&i, "plain_add");
        // An object file has no load addresses for a debugger.
        assert!(i.ranges.is_empty());
        let doc = document(&input, &key);
        assert!(doc.text.contains("mul"), "{name}: {}", doc.text);
        assert!(
            doc.text.trim_end().ends_with("ret") || doc.text.contains("ret\n"),
            "{}",
            doc.text
        );
    }
    let coff = inspect(&input("lib-x86_64-pc-windows-gnu.o"));
    assert!(coff.summary.contains(&("Format".into(), "Coff".into())));
    let macho = inspect(&input("lib-x86_64-apple-darwin.o"));
    assert!(macho.summary.contains(&("Format".into(), "MachO".into())));
}

#[test]
fn stripped_and_unsupported_architectures_degrade_gracefully() {
    // Stripped: no symbols at all, so the executable section is shown
    // whole, without source lines.
    let input = input("shapes-x64-stripped");
    let i = inspect(&input);
    assert!(
        i.warnings.iter().any(|w| w.contains("stripped")),
        "{:?}",
        i.warnings
    );
    assert!(
        i.warnings
            .iter()
            .any(|w| w.contains("no debug information")),
        "{:?}",
        i.warnings
    );
    let section = i
        .symbols
        .iter()
        .find(|s| s.name.starts_with("section .text"))
        .unwrap();
    let doc = document(&input, section.document.as_deref().unwrap());
    assert!(doc.text.contains("ret"));
    assert!(doc.mappings.is_empty());

    // RISC-V is listed, its code shown as bytes.
    let input = self::input("shapes-riscv64.o");
    let i = inspect(&input);
    assert!(
        i.warnings.iter().any(|w| w.contains("not disassembled")),
        "{:?}",
        i.warnings
    );
    let key = function_key(&i, "shapes::area(shapes::Rect const&)");
    let doc = document(&input, &key);
    assert!(doc.text.contains(".byte"), "{}", doc.text);
    assert!(doc.addresses.is_empty());
}

#[test]
fn sniffing_takes_native_files_only() {
    let p = NativeProvider::new();
    let probe = |name, head| Probe { name, head };
    assert!(p.sniff(&probe("app", b"\x7fELF\x02\x01")));
    assert!(p.sniff(&probe("a.o", b"\xcf\xfa\xed\xfe")));
    assert!(p.sniff(&probe("app.exe", b"MZ\x90\0")));
    assert!(p.sniff(&probe("libx.a", b"!<arch>\n")));
    assert!(p.sniff(&probe("x.obj", b"\x64\x86\x03\0")));
    assert!(!p.sniff(&probe("x.txt", b"MZ\x90\0")));
    assert!(!p.sniff(&probe("A.class", b"\xca\xfe\xba\xbe")));
    assert!(!p.sniff(&probe("x.zip", b"PK\x03\x04")));
}

#[test]
fn a_static_library_lists_its_members() {
    // An `ar` archive with the two Rust objects.
    let mut ar = b"!<arch>\n".to_vec();
    for name in ["lib-x86_64-pc-windows-gnu.o", "lib-x86_64-apple-darwin.o"] {
        let bytes = std::fs::read(dir().join(name)).unwrap();
        let short = if name.contains("windows") {
            "win.o/"
        } else {
            "mac.o/"
        };
        ar.extend(
            format!(
                "{short:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                0,
                0,
                0,
                644,
                bytes.len()
            )
            .as_bytes(),
        );
        ar.extend(&bytes);
        if bytes.len() % 2 == 1 {
            ar.push(b'\n');
        }
    }
    let input = ArtifactInput::new("libshapes.a", Arc::<[u8]>::from(ar));
    let i = inspect(&input);
    assert_eq!(i.kind, "Static library");
    assert!(i.summary.contains(&("Members".into(), "2".into())));
    let key = i
        .symbols
        .iter()
        .find(|s| s.name == "plain_add" && s.document.as_deref().unwrap().starts_with("mac.o!/"))
        .and_then(|s| s.document.clone())
        .unwrap_or_else(|| panic!("{:?}", i.symbols));
    let doc = document(&input, &key);
    assert!(
        doc.text.contains("lea") || doc.text.contains("add"),
        "{}",
        doc.text
    );
}

#[test]
fn damaged_binaries_never_panic_and_cancellation_stops_work() {
    let p = NativeProvider::new();
    for name in [
        "shapes-x64-debug",
        "shapes-arm64-debug",
        "lib-x86_64-apple-darwin.o",
    ] {
        let original = std::fs::read(dir().join(name)).unwrap();
        let mut state = 0x9E37_79B9_7F4A_7C15u64 ^ original.len() as u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for round in 0..600 {
            let mut bytes = original.clone();
            if round % 5 == 0 {
                bytes.truncate((next() as usize) % bytes.len());
            } else {
                for _ in 0..1 + next() % 8 {
                    let at = (next() as usize) % bytes.len();
                    bytes[at] = next() as u8;
                }
            }
            let input = ArtifactInput::new(name, Arc::<[u8]>::from(bytes));
            if let Ok(i) = p.inspect(&input, &budget()) {
                i.check(&Limits::default()).unwrap();
                for d in i.documents.iter().take(4) {
                    if let Ok(doc) = p.document(&input, &d.key, &budget()) {
                        doc.check(&Limits::default()).unwrap();
                    }
                }
            }
        }
    }
    let input = input("shapes-x64-debug");
    let cancel = CancelToken::new();
    cancel.cancel();
    let cancelled = Budget::new(Limits::default(), cancel, Instant::now());
    assert_eq!(
        p.inspect(&input, &cancelled).unwrap_err(),
        ArtifactError::Cancelled
    );
    let expired = Budget::new(
        Limits {
            time: Duration::ZERO,
            ..Limits::default()
        },
        CancelToken::new(),
        Instant::now(),
    );
    assert_eq!(
        p.inspect(&input, &expired).unwrap_err(),
        ArtifactError::TimedOut
    );
    assert!(matches!(
        p.inspect(
            &ArtifactInput::new("x.o", Arc::<[u8]>::from(&b"\x7fELF"[..])),
            &budget()
        ),
        Err(ArtifactError::Malformed(_))
    ));
}
