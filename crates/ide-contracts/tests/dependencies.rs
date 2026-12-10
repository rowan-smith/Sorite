//! The dependency rules of ADR 0050, checked over `cargo metadata`:
//! `ide-contracts` depends on no workspace crate, and no library crate
//! depends on `ide-core` (only applications and tools sit above it),
//! except the libraries in [`ABOVE_THE_CORE`].

use std::process::Command;

/// Libraries that sit above the core like an application. `ide-workbench`
/// is the native frontend's toolkit-free workbench model (ADR 0044),
/// allowed by the owner on 2026-12-10. Any new entry needs the owner's
/// approval.
const ABOVE_THE_CORE: &[&str] = &["ide-workbench"];

#[test]
fn contracts_is_a_leaf_and_nothing_below_the_core_depends_on_it() {
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml");
    let out = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
            "--manifest-path",
            manifest,
        ])
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let packages = metadata["packages"].as_array().unwrap();
    let members: Vec<&str> = packages
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    let deps = |name: &str| -> Vec<(String, String)> {
        let p = packages.iter().find(|p| p["name"] == name).unwrap();
        p["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| members.contains(&d["name"].as_str().unwrap()))
            .map(|d| {
                (
                    d["name"].as_str().unwrap().to_owned(),
                    d["kind"].as_str().unwrap_or("normal").to_owned(),
                )
            })
            .collect()
    };
    assert!(members.contains(&"ide-contracts"));
    assert_eq!(
        deps("ide-contracts"),
        Vec::<(String, String)>::new(),
        "ide-contracts must stay a leaf"
    );
    // Applications and tools may depend on the core; libraries may not.
    for name in members
        .iter()
        .filter(|n| n.starts_with("ide-") && **n != "ide-core" && !ABOVE_THE_CORE.contains(*n))
    {
        assert!(
            !deps(name)
                .iter()
                .any(|(d, kind)| d == "ide-core" && kind != "dev"),
            "{name} depends on ide-core"
        );
    }
}
