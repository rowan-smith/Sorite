//! Phase 3 023: the bytecode view checked against the JDK's `javap`.
//!
//! Every instruction `javap -c -p` lists for the fixture classes (offset
//! and mnemonic) must appear in Sorite's view at the same offset. Needs a
//! JDK (`javap` on PATH). Opt-in:
//! `cargo test -p ide-lang-java --test bytecode_real -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

use ide_artifacts::{ArtifactInput, ArtifactProvider, Budget, CancelToken, Limits};
use ide_lang_java::bytecode::ClassProvider;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bytecode")
}

#[test]
#[ignore = "requires a JDK (javap) on PATH"]
fn instructions_match_javap() {
    let jar = std::fs::read(dir().join("shop.jar")).unwrap();
    let input = ArtifactInput::new("shop.jar", Arc::<[u8]>::from(jar));
    let budget = Budget::new(Limits::default(), CancelToken::new(), Instant::now());
    let provider = ClassProvider::new();
    for class in ["Cart", "Cart$Line", "Cart$Visitor", "Main"] {
        let key = format!("bytecode/com/acme/shop/{class}.class");
        let ours = provider.document(&input, &key, &budget).unwrap().text;
        let output = Command::new("javap")
            .env_remove("JAVA_TOOL_OPTIONS")
            .env_remove("_JAVA_OPTIONS")
            .args(["-c", "-p", "-cp"])
            .arg(dir().join("shop.jar"))
            .arg(format!("com.acme.shop.{class}"))
            .output()
            .expect("javap runs");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let javap = String::from_utf8_lossy(&output.stdout);
        let mut compared = 0;
        for line in javap.lines() {
            let line = line.trim();
            let Some((offset, rest)) = line.split_once(": ") else {
                continue;
            };
            if offset.is_empty() || !offset.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let name = rest.split_whitespace().next().unwrap();
            // Case lines of a switch (`8: 35`) are not instructions.
            if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
                continue;
            }
            let expected = format!("L{offset}: {name}");
            assert!(
                ours.lines().any(|l| {
                    let l = l.trim();
                    l == expected || l.starts_with(&format!("{expected} "))
                }),
                "{class}: {expected:?} (javap: {line:?}) not in\n{ours}"
            );
            compared += 1;
        }
        if class != "Cart$Visitor" {
            assert!(compared > 0, "javap listed no instructions for {class}");
        }
    }
}
