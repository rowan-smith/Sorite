//! The source layout of first-party extensions (ADR 0078), checked over
//! `cargo metadata` and the repository tree. Replaces the ADR 0042 test of
//! `ide-language-api`, whose rules it keeps.
//!
//! - An extension crate depends only on the shared contracts and services
//!   (plus `ide-vcs` under `version-control/`) and third-party crates.
//! - No extension crate depends on another, nor on the core, the language
//!   host, the extension host, AI, an app or a frontend (dev-dependencies
//!   included).
//! - Only `ide-languages` and `ide-core` (until the registry binds them,
//!   EM-009 and EM-011) may depend on extension crates.
//! - `ide-language-api` depends on no workspace crate but `ide-contracts`.
//! - Every `extension.toml` under `/extensions` is embedded as a bundled
//!   manifest, and every extension directory sits in a known category.
//!
//! Cargo itself refuses cycles between normal dependencies.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Extension crates by name. Each lives under `/extensions` (checked).
const EXTENSION_CRATES: &[&str] = &[
    "ide-lang-rust",
    "ide-lang-dotnet",
    "ide-lang-python",
    "ide-lang-java",
    "ide-lang-javascript",
    "ide-lang-cpp",
    "ide-lang-sql",
    "ide-lang-regex",
    "ide-lang-container-files",
    "ide-lang-gherkin",
    "ide-editor-decorations",
    "ide-vcs-git",
    "ide-svc-docker",
    "ide-cron",
    "ide-data-tools",
    "ide-ignore-files",
    "ide-images",
    "ide-localization",
    "ide-fonts",
    "ide-scaffolding",
    "ide-openapi",
    "ide-architecture",
];

/// What an extension crate may depend on in the workspace.
const SHARED: &[&str] = &[
    "ide-contracts",
    "ide-language-api",
    "ide-toolchains",
    "ide-process",
    "ide-text",
    "ide-artifacts",
    // The hosted Git service contract (Phase 3 037, ADR 0094).
    "ide-hosting",
];

/// Workspace crates that may depend on extension crates, and which.
const HOSTS: &[(&str, &[&str])] = &[
    (
        "ide-languages",
        &[
            "ide-lang-rust",
            "ide-lang-dotnet",
            "ide-lang-python",
            "ide-lang-java",
            "ide-lang-javascript",
            "ide-lang-cpp",
            "ide-lang-sql",
            "ide-lang-regex",
            "ide-lang-container-files",
            "ide-lang-gherkin",
        ],
    ),
    (
        "ide-core",
        &[
            "ide-vcs-git",
            "ide-editor-decorations",
            "ide-cron",
            "ide-data-tools",
            "ide-ignore-files",
            "ide-images",
            "ide-localization",
            "ide-fonts",
            "ide-scaffolding",
            "ide-openapi",
            "ide-architecture",
            "ide-hex",
            "ide-json-schema",
            "ide-injection",
            "ide-snapshots",
            "ide-build-reports",
            "ide-generated-code",
            "ide-test-lab",
            "ide-hosting-github",
            "ide-hosting-gitlab",
        ],
    ),
    // Service providers (ADR 0069): the core names no product.
    ("ide-services", &["ide-svc-docker"]),
];

#[derive(Debug, Clone)]
struct Package {
    name: String,
    /// Folder of its `Cargo.toml`, relative to the repository root.
    dir: String,
    /// (workspace dependency, kind: normal, dev or build).
    deps: Vec<(String, String)>,
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn workspace() -> Vec<Package> {
    let root = repository();
    let out = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let packages = metadata["packages"].as_array().unwrap();
    let members: BTreeSet<&str> = packages
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    packages
        .iter()
        .map(|p| {
            let manifest = PathBuf::from(p["manifest_path"].as_str().unwrap());
            let dir = manifest
                .parent()
                .unwrap()
                .strip_prefix(&root)
                .unwrap_or_else(|_| manifest.parent().unwrap())
                .to_string_lossy()
                .replace('\\', "/");
            Package {
                name: p["name"].as_str().unwrap().to_owned(),
                dir,
                deps: p["dependencies"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|d| members.contains(d["name"].as_str().unwrap()))
                    .map(|d| {
                        (
                            d["name"].as_str().unwrap().to_owned(),
                            d["kind"].as_str().unwrap_or("normal").to_owned(),
                        )
                    })
                    .collect(),
            }
        })
        .collect()
}

fn is_extension(p: &Package) -> bool {
    EXTENSION_CRATES.contains(&p.name.as_str())
        || p.name.starts_with("ide-lang-")
        || p.dir.starts_with("extensions/")
}

/// Every broken rule, as a sentence.
fn dependency_violations(packages: &[Package]) -> Vec<String> {
    let mut out = Vec::new();
    let names: BTreeSet<&str> = packages.iter().map(|p| p.name.as_str()).collect();
    for p in packages {
        if is_extension(p) {
            if !p.dir.starts_with("extensions/") {
                out.push(format!(
                    "extension crate {} is at {}, not under extensions/",
                    p.name, p.dir
                ));
            }
            for (dep, kind) in &p.deps {
                let other = packages.iter().find(|q| &q.name == dep);
                let vcs = dep == "ide-vcs" && p.dir.starts_with("extensions/version-control/");
                if other.is_some_and(is_extension) {
                    out.push(format!(
                        "extension crate {} depends on extension crate {dep}",
                        p.name
                    ));
                } else if kind == "dev" && SHARED.contains(&dep.as_str()) || vcs {
                } else if kind == "dev" {
                    if forbidden_for_extensions(dep) {
                        out.push(format!("extension crate {} dev-depends on {dep}", p.name));
                    }
                } else if !SHARED.contains(&dep.as_str()) {
                    out.push(format!("extension crate {} depends on {dep}", p.name));
                }
            }
        } else {
            let allowed = HOSTS
                .iter()
                .find(|(h, _)| *h == p.name)
                .map_or(&[][..], |(_, a)| *a);
            for (dep, _) in &p.deps {
                let ext = packages
                    .iter()
                    .find(|q| &q.name == dep)
                    .is_some_and(is_extension);
                if ext && !allowed.contains(&dep.as_str()) {
                    out.push(format!("{} depends on extension crate {dep}", p.name));
                }
            }
        }
        if p.name == "ide-language-api" {
            let normal: Vec<&str> = p
                .deps
                .iter()
                .filter(|(_, k)| k != "dev")
                .map(|(d, _)| d.as_str())
                .collect();
            if normal != ["ide-contracts"] {
                out.push(format!(
                    "ide-language-api must depend only on ide-contracts, not {normal:?}"
                ));
            }
        }
    }
    for name in EXTENSION_CRATES {
        if !names.contains(name) {
            out.push(format!("extension crate {name} is not a workspace member"));
        }
    }
    out
}

fn forbidden_for_extensions(dep: &str) -> bool {
    matches!(
        dep,
        "ide-core" | "ide-languages" | "ide-extensions" | "ide-ai" | "ide-workbench"
    ) || dep.starts_with("sorite")
        || dep.starts_with("ide-desktop")
}

/// Manifests under `/extensions` (relative paths) that are not embedded,
/// and extension folders outside a known category.
fn layout_violations(manifests: &[String], embedded: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for m in manifests {
        if !embedded.contains(m) {
            out.push(format!("{m} is not embedded as a bundled manifest"));
        }
        let top = m
            .strip_prefix("extensions/")
            .and_then(|r| r.split('/').next())
            .unwrap_or("");
        if !ide_extensions::categories::is_known(top) {
            out.push(format!("{m} is not in a known category folder"));
        }
    }
    for e in embedded {
        if !manifests.contains(e) {
            out.push(format!("embedded manifest {e} does not exist"));
        }
    }
    out
}

/// `extension.toml` files under `/extensions`, relative to the root.
fn manifests(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if name != "target" && !name.starts_with('.') {
                    walk(&path, root, out);
                }
            } else if name == "extension.toml" {
                out.push(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("extensions"), root, &mut out);
    out.sort();
    out
}

/// Manifests that are embedded (`include_str!` in the core's list and in
/// the one of the services).
fn embedded(root: &Path) -> Vec<String> {
    let source = ["ide-core/src/session.rs", "ide-services/src/lib.rs"]
        .map(|f| std::fs::read_to_string(root.join("crates").join(f)).unwrap())
        .concat();
    let mut out: Vec<String> = source
        .lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("include_str!(\"../../../")?;
            let path = rest.split('"').next()?;
            path.ends_with("extension.toml").then(|| path.to_owned())
        })
        .collect();
    out.sort();
    out
}

#[test]
fn extension_crates_keep_their_boundary() {
    let violations = dependency_violations(&workspace());
    assert!(violations.is_empty(), "{violations:#?}");
}

#[test]
fn every_extension_manifest_is_bundled_and_categorised() {
    let root = repository();
    let manifests = manifests(&root);
    assert!(!manifests.is_empty());
    let violations = layout_violations(&manifests, &embedded(&root));
    assert!(violations.is_empty(), "{violations:#?}");
}

/// The rules find seeded breaks, so a passing check means something.
#[test]
fn seeded_breaks_are_found() {
    let pkg = |name: &str, dir: &str, deps: &[(&str, &str)]| Package {
        name: name.into(),
        dir: dir.into(),
        deps: deps
            .iter()
            .map(|(d, k)| ((*d).to_owned(), (*k).to_owned()))
            .collect(),
    };
    let shared: Vec<Package> = SHARED
        .iter()
        .chain(
            [
                "ide-core",
                "ide-vcs",
                "ide-ai",
                "ide-languages",
                "sorite-desktop",
            ]
            .iter(),
        )
        .map(|n| {
            let deps: &[(&str, &str)] = if *n == "ide-language-api" {
                &[("ide-contracts", "normal")]
            } else {
                &[]
            };
            pkg(n, &format!("crates/{n}"), deps)
        })
        .collect();
    let mut packages = shared.clone();
    for name in EXTENSION_CRATES.iter().filter(|n| **n != "ide-vcs-git") {
        packages.push(pkg(name, &format!("extensions/editor/{name}"), &[]));
    }
    packages.push(pkg(
        "ide-lang-ok",
        "extensions/languages/ok",
        &[("ide-language-api", "normal"), ("ide-toolchains", "normal")],
    ));
    packages.push(pkg(
        "ide-vcs-git",
        "extensions/version-control/git",
        &[("ide-vcs", "normal")],
    ));
    let clean = dependency_violations(&packages);
    assert!(clean.is_empty(), "{clean:#?}");

    let broken = [
        pkg(
            "ide-lang-bad",
            "extensions/languages/bad",
            &[("ide-core", "normal")],
        ),
        pkg(
            "ide-lang-dev",
            "extensions/languages/dev",
            &[("ide-ai", "dev")],
        ),
        pkg(
            "ide-lang-pair",
            "extensions/languages/pair",
            &[("ide-lang-ok", "normal")],
        ),
        pkg(
            "ide-lang-vcs",
            "extensions/languages/vcs",
            &[("ide-vcs", "normal")],
        ),
        pkg("ide-lang-stray", "crates/ide-lang-stray", &[]),
        pkg(
            "sorite-tool",
            "tools/sorite-tool",
            &[("ide-lang-ok", "normal")],
        ),
        pkg("ide-core", "crates/ide-core", &[("ide-lang-ok", "normal")]),
    ];
    for bad in broken {
        let mut with = packages.clone();
        with.retain(|p| p.name != bad.name);
        with.push(bad.clone());
        assert_eq!(
            dependency_violations(&with).len(),
            1,
            "{} is one break",
            bad.name
        );
    }

    let manifests = vec![
        "extensions/editor/todo-highlights/extension.toml".to_owned(),
        "extensions/gadgets/x/extension.toml".to_owned(),
        "extensions/themes/loose/extension.toml".to_owned(),
    ];
    let embedded = vec![
        "extensions/editor/todo-highlights/extension.toml".to_owned(),
        "extensions/gadgets/x/extension.toml".to_owned(),
        "extensions/themes/gone/extension.toml".to_owned(),
    ];
    let found = layout_violations(&manifests, &embedded);
    assert_eq!(found.len(), 3, "{found:#?}");
    assert!(
        found
            .iter()
            .any(|v| v.contains("gadgets") && v.contains("category"))
    );
    assert!(
        found
            .iter()
            .any(|v| v.contains("loose") && v.contains("not embedded"))
    );
    assert!(
        found
            .iter()
            .any(|v| v.contains("gone") && v.contains("does not exist"))
    );
}
