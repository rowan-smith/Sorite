//! Phase 3 024: the native inspector and compiler listings checked
//! against real tools. Needs LLVM (`llvm-objdump`, `clang`) and GCC on
//! PATH. Opt-in:
//! `cargo test -p ide-artifacts-native --test native_real -- --ignored`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

use ide_artifacts::{
    ArtifactInput, ArtifactProvider, Budget, CancelToken, Limits, MappingTarget, VirtualDocument,
};
use ide_artifacts_native::{ListingKind, NativeProvider, listing};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn budget() -> Budget {
    Budget::new(Limits::default(), CancelToken::new(), Instant::now())
}

/// Address and mnemonic of every instruction `llvm-objdump` lists.
fn objdump(name: &str) -> BTreeMap<u64, String> {
    // `LLVM_OBJDUMP` names a versioned one (`llvm-objdump-18`).
    let tool = std::env::var("LLVM_OBJDUMP").unwrap_or_else(|_| "llvm-objdump".into());
    let output = Command::new(tool)
        .args(["-d", "-M", "intel", "--no-show-raw-insn"])
        .arg(dir().join(name))
        .output()
        .expect("llvm-objdump runs");
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let Some((address, rest)) = line.trim_start().split_once(':') else {
            continue;
        };
        let (Ok(address), Some(mnemonic)) = (
            u64::from_str_radix(address, 16),
            rest.split_whitespace().next(),
        ) else {
            continue;
        };
        out.insert(address, mnemonic.to_ascii_lowercase());
    }
    out
}

/// Every instruction objdump lists inside a function Sorite shows is in
/// Sorite's document at the same address with the same mnemonic.
fn matches_objdump(name: &str) {
    let input = ArtifactInput::new(
        name,
        Arc::<[u8]>::from(std::fs::read(dir().join(name)).unwrap()),
    );
    let provider = NativeProvider::new();
    let inspection = provider.inspect(&input, &budget()).unwrap();
    let theirs = objdump(name);
    let mut checked = 0;
    for range in &inspection.ranges {
        let doc: VirtualDocument = provider
            .document(&input, &range.document, &budget())
            .unwrap();
        let lines: Vec<&str> = doc.text.lines().collect();
        let ours: BTreeMap<u64, String> = doc
            .addresses
            .iter()
            .map(|(line, address)| {
                let text = lines[*line as usize - 1];
                // `0x…  bytes  mnemonic operands ; source`
                let mnemonic = text
                    .split("  ")
                    .filter(|p| !p.is_empty())
                    .nth(2)
                    .and_then(|t| t.split_whitespace().next())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                (*address, mnemonic)
            })
            .collect();
        for (address, mnemonic) in theirs.range(range.start..range.end) {
            assert_eq!(
                ours.get(address),
                Some(mnemonic),
                "{name} {}: instruction at {address:#x}",
                range.document
            );
            checked += 1;
        }
    }
    assert!(checked > 20, "{name}: only {checked} instructions compared");
}

#[test]
#[ignore = "requires llvm-objdump on PATH"]
fn x86_64_instructions_match_llvm_objdump() {
    matches_objdump("shapes-x64-debug");
    matches_objdump("shapes-x64-release");
}

#[test]
#[ignore = "requires llvm-objdump on PATH"]
fn aarch64_instructions_match_llvm_objdump() {
    matches_objdump("shapes-arm64-debug");
}

/// Compile the fixture source with `compiler` and read the listing.
fn listing_of(compiler: &str, extra: &[&str], kind: ListingKind) -> (Vec<String>, VirtualDocument) {
    let source = dir().join("src/shapes.cpp");
    let output = Command::new(compiler)
        .args(["-S", "-g", "-o", "-"])
        .args(extra)
        .arg(&source)
        .output()
        .unwrap_or_else(|e| panic!("{compiler} runs: {e}"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    let (inspection, document) = listing::inspection(
        kind,
        text,
        false,
        "shapes.cpp".into(),
        Vec::new(),
        &Limits::default(),
    );
    inspection.check(&Limits::default()).unwrap();
    document.check(&Limits::default()).unwrap();
    (
        inspection.symbols.into_iter().map(|s| s.name).collect(),
        document,
    )
}

/// The statement `int a = r.w * r.h;` is line 11 of the fixture source.
fn maps_line_11(document: &VirtualDocument) {
    let source = dir().join("src/shapes.cpp");
    let lines: Vec<u32> = document
        .mappings
        .iter()
        .filter_map(|m| match &m.target {
            MappingTarget::Source { path, line } if Path::new(path) == source => Some(*line),
            _ => None,
        })
        .collect();
    assert!(lines.contains(&11), "{lines:?}");
}

#[test]
#[ignore = "requires clang and gcc on PATH"]
fn compiler_listings_name_functions_and_map_lines() {
    let area = "shapes::area(shapes::Rect const&)";
    for (compiler, extra, kind) in [
        ("clang", &["-O0"][..], ListingKind::Assembly),
        ("gcc", &["-O0"][..], ListingKind::Assembly),
        ("clang", &["-O0", "-emit-llvm"][..], ListingKind::LlvmIr),
    ] {
        let (functions, document) = listing_of(compiler, extra, kind);
        assert!(
            functions.iter().any(|f| f == area),
            "{compiler} {kind:?}: {functions:?}"
        );
        maps_line_11(&document);
    }
    // CodeView line directives (MSVC targets: `.cv_file`, `.cv_loc`).
    let (_, document) = listing_of(
        "clang",
        &["-O0", "--target=x86_64-pc-windows-msvc"],
        ListingKind::Assembly,
    );
    maps_line_11(&document);
    // Apple targets (Mach-O labels and names), on every system.
    let (functions, document) = listing_of(
        "clang",
        &["-O0", "--target=arm64-apple-macos11"],
        ListingKind::Assembly,
    );
    assert!(functions.iter().any(|f| f == area), "Mach-O: {functions:?}");
    assert!(
        !functions.iter().any(|f| f.starts_with(['L', 'l'])),
        "Mach-O: {functions:?}"
    );
    maps_line_11(&document);
    // Debug against release: the optimiser changes `sum`'s loop.
    let (_, debug) = listing_of("clang", &["-O0"], ListingKind::Assembly);
    let (_, release) = listing_of("clang", &["-O2"], ListingKind::Assembly);
    let changes = listing::compare(ListingKind::Assembly, &debug.text, &release.text, 100);
    assert!(
        changes.iter().any(|c| c.name.starts_with("shapes::sum")),
        "{changes:?}"
    );
}

/// P4E-012: a Rust program before and after a dependency was added. The
/// comparison names that crate first, every function has the size that
/// `nm` says, and every section the one that `size` says.
#[test]
#[ignore = "needs cargo and GNU binutils"]
fn an_added_dependency_is_what_grew() {
    use ide_artifacts_native::size::{Names, Sizes, compare, sizes};
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let write = |rel: &str, text: &str| {
        let path = dir.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let build = || {
        let built = Command::new("cargo")
            .args(["build", "--release", "--offline", "--quiet"])
            .current_dir(dir.path())
            .env("CARGO_TARGET_DIR", dir.path().join("target"))
            .status()
            .expect("cargo runs");
        assert!(built.success());
        dir.path().join("target/release/shop")
    };
    let read = |path: &Path| -> Sizes { sizes(fs::File::open(path).unwrap(), &|| false).unwrap() };
    let package =
        "[package]\nname = \"shop\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n";
    write("Cargo.toml", package);
    write("src/main.rs", "fn main() { println!(\"hello\"); }\n");
    let before = read(&build());

    write(
        "ballast/Cargo.toml",
        "[package]\nname = \"ballast\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    let mut source = String::from("pub static TABLE: [u32; 8192] = [7; 8192];\n");
    for n in 0..40 {
        source.push_str(&format!(
            "#[inline(never)] pub fn part{n}(x: u64) -> u64 {{ let mut y = x ^ {n}; for i in 0..(x % 9) {{ y = y.rotate_left({n}).wrapping_mul(i + {n}); }} y + TABLE[(y % 8192) as usize] as u64 }}\n"
        ));
    }
    write("ballast/src/lib.rs", &source);
    write(
        "Cargo.toml",
        &format!("{package}[dependencies]\nballast = {{ path = \"ballast\" }}\n"),
    );
    let calls: String = (0..40)
        .map(|n| format!("x = ballast::part{n}(x);"))
        .collect();
    write(
        "src/main.rs",
        &format!(
            "fn main() {{ let mut x = std::env::args().count() as u64; {calls} println!(\"hello {{x}}\"); }}\n"
        ),
    );
    let app = build();
    let after = read(&app);
    let grew = compare(&before, &after);
    assert!(grew.file > 0);
    assert_eq!(grew.groups[0].name, "ballast", "{:?}", &grew.groups[..3]);
    assert_eq!(grew.groups[0].old, None);
    assert!(grew.groups[0].by() >= 4 * 8192);

    let said = |tool: &str, args: &[&str]| -> String {
        let out = Command::new(tool).args(args).arg(&app).output();
        String::from_utf8(out.expect("binutils run").stdout).unwrap()
    };
    assert_eq!(after.names, Names::Symbols);
    let (mut code, mut functions) = (BTreeMap::new(), 0);
    for line in said("nm", &["-S", "--defined-only"]).lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if let [address, size, "t" | "T" | "r" | "R" | "d" | "D", _] = parts[..] {
            let hex = |s| u64::from_str_radix(s, 16).unwrap();
            let size = hex(size);
            let all: &mut Vec<u64> = code.entry(hex(address)).or_default();
            all.push(size);
        }
    }
    for item in after
        .items
        .iter()
        .filter(|i| i.name.starts_with("ballast::"))
    {
        let theirs = &code[&item.address];
        assert!(theirs.contains(&item.size), "{item:?}: {theirs:?}");
        functions += 1;
    }
    assert!(functions > 40, "{functions}");
    for line in said("size", &["-A"]).lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let [name, size, _] = parts[..] else { continue };
        let Some(ours) = after.sections.iter().find(|s| s.name == name) else {
            continue;
        };
        let ours = ours.file.max(ours.memory);
        assert_eq!(size.parse(), Ok(ours), "{name}");
    }
}
