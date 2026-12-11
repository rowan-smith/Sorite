//! Phase 3 025: a real TypeScript compile, inspected through its source
//! map. Needs `tsc` on PATH (or `TSC`). Opt-in:
//! `cargo test -p ide-lang-javascript --test generated_real -- --ignored`.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

use ide_artifacts::{ArtifactInput, ArtifactProvider, Budget, CancelToken, Limits, MappingTarget};
use ide_lang_javascript::generated::{GENERATED_KEY, GeneratedProvider};

fn tsc(args: &[&str], cwd: &Path) {
    let program = std::env::var("TSC").unwrap_or_else(|_| "tsc".into());
    // On Windows, npm's `tsc` is a `.cmd` script.
    let mut command = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(&program);
        c
    } else {
        Command::new(&program)
    };
    let output = command
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("tsc runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
#[ignore = "requires TypeScript (tsc) on PATH"]
fn every_mapped_typescript_line_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/generated/src/cart.ts"),
        dir.path().join("src/cart.ts"),
    )
    .unwrap();
    for (out, extra) in [
        ("out", &["--sourceMap"][..]),
        ("out-inline", &["--inlineSourceMap", "--inlineSources"][..]),
    ] {
        let mut args = vec![
            "--target", "es2020", "--module", "commonjs", "--outDir", out,
        ];
        args.extend(extra);
        args.push("src/cart.ts");
        tsc(&args, dir.path());
        let js = dir.path().join(out).join("cart.js");
        let mut input =
            ArtifactInput::new("cart.js", Arc::<[u8]>::from(std::fs::read(&js).unwrap()));
        if let Ok(map) = std::fs::read(js.with_file_name("cart.js.map")) {
            input
                .companions
                .push(("cart.js.map".into(), Arc::<[u8]>::from(map)));
        }
        let budget = Budget::new(Limits::default(), CancelToken::new(), Instant::now());
        let provider = GeneratedProvider::new();
        let inspection = provider.inspect(&input, &budget).unwrap();
        let document = provider.document(&input, GENERATED_KEY, &budget).unwrap();
        assert!(
            inspection.anchors.len() > 10,
            "{out}: {}",
            inspection.anchors.len()
        );
        // Each anchor's generated line maps back to a line of the same
        // source (the first segment of that generated line).
        for anchor in &inspection.anchors {
            let mapping = document.mapping(anchor.document_line).unwrap();
            assert!(
                matches!(&mapping.target, MappingTarget::Source { path, .. } if *path == anchor.path),
                "{out}: {anchor:?} -> {mapping:?}"
            );
        }
        let ts = std::fs::read_to_string(dir.path().join("src/cart.ts")).unwrap();
        let wanted = ts
            .lines()
            .position(|l| l.contains("sum += line.quantity"))
            .unwrap() as u32
            + 1;
        assert!(
            inspection.anchors.iter().any(|a| a.line == wanted),
            "{out}: line {wanted} has no generated code"
        );
    }
}
