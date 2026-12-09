//! The dependency rules of ADR 0042, checked over `cargo metadata`:
//! `ide-language-api` depends on no workspace crate except
//! `ide-contracts`, and no ecosystem crate (`ide-lang-*`) depends on
//! `ide-languages`, `ide-core`, the extension host, AI, VCS, an
//! application or another ecosystem crate.

use std::process::Command;

fn workspace_deps() -> Vec<(String, Vec<(String, String)>)> {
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
    packages
        .iter()
        .map(|p| {
            let deps = p["dependencies"]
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
                .collect();
            (p["name"].as_str().unwrap().to_owned(), deps)
        })
        .collect()
}

#[test]
fn the_api_depends_only_on_contracts_and_ecosystems_only_on_the_api() {
    let all = workspace_deps();
    let deps = |name: &str| {
        all.iter()
            .find(|(n, _)| n == name)
            .map(|(_, d)| d.clone())
            .unwrap_or_else(|| panic!("{name} is a workspace member"))
    };
    let api: Vec<String> = deps("ide-language-api")
        .into_iter()
        .filter(|(_, kind)| kind != "dev")
        .map(|(d, _)| d)
        .collect();
    assert_eq!(api, ["ide-contracts"], "ide-language-api must stay small");

    let forbidden = |d: &str| {
        matches!(
            d,
            "ide-languages" | "ide-core" | "ide-extensions" | "ide-ai" | "ide-vcs"
        ) || d.starts_with("ide-lang-")
            || d.starts_with("axiom")
            || d.starts_with("sorite")
    };
    for (name, deps) in all.iter().filter(|(n, _)| n.starts_with("ide-lang-")) {
        for (dep, kind) in deps {
            assert!(
                kind == "dev" || !forbidden(dep),
                "ecosystem crate {name} depends on {dep}"
            );
        }
    }
}
