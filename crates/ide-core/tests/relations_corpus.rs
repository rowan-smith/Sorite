//! Precision of cross-language relations on the dogfooding corpus (P4-015).
//!
//! Ignored: needs the corpus checkouts (`tools/perf/corpus.py fetch`). Run:
//!
//! ```text
//! SORITE_CORPUS=~/.cache/sorite-corpus \
//!   cargo test -p ide-core --features testing --test relations_corpus -- --ignored --nocapture
//! ```
//!
//! For every entry it reads the files git tracks, joins every relation, and
//! writes each edge with the source and target lines to
//! `$SORITE_RELATIONS_OUT/<entry>.tsv` for review. Cargo path dependencies
//! are also checked against `cargo metadata --no-deps --offline` (which
//! reads manifests only, running no build script): an edge is correct when
//! Cargo resolves the same dependency to the same folder.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use ide_core::indexing::relations::{RelationIndexer, scan_edges};
use ide_core::languages::relations::RelationKind;

fn line_of(path: &Path, line: u32) -> String {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| t.lines().nth(line as usize).map(|l| l.trim().to_owned()))
        .unwrap_or_default()
}

/// What Cargo resolves (`cargo metadata --no-deps --offline`, relative
/// to `root`): `(manifest folder, dependency folder)` of every path
/// dependency, the folders of every package, and the workspace roots.
struct CargoOracle {
    pairs: HashSet<(String, String)>,
    packages: HashSet<String>,
    roots: HashSet<String>,
}

impl CargoOracle {
    /// An edge from build file folder `from` to project folder `to` is
    /// what Cargo resolves: a package's path dependency, or a workspace
    /// root's member or workspace dependency.
    fn confirms(&self, from: &str, to: &str) -> bool {
        self.pairs.contains(&(from.to_owned(), to.to_owned()))
            || (self.roots.contains(from) && self.packages.contains(to))
    }
}

fn cargo_oracle(root: &Path, manifests: &[String]) -> Option<CargoOracle> {
    let rel = |p: &Path| -> Option<String> {
        Some(
            p.strip_prefix(root)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/"),
        )
    };
    let mut oracle = CargoOracle {
        pairs: HashSet::new(),
        packages: HashSet::new(),
        roots: HashSet::new(),
    };
    let mut ran = false;
    for manifest in manifests.iter().filter(|m| m.ends_with("Cargo.toml")) {
        let output = Command::new("cargo")
            .args([
                "metadata",
                "--no-deps",
                "--offline",
                "--format-version",
                "1",
                "--manifest-path",
            ])
            .arg(root.join(manifest))
            .output()
            .ok()?;
        if !output.status.success() {
            continue;
        }
        ran = true;
        let v: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
        if let Some(r) = v["workspace_root"].as_str().and_then(|r| rel(Path::new(r))) {
            oracle.roots.insert(r);
        }
        for package in v["packages"].as_array()? {
            let Some(manifest_path) = package["manifest_path"].as_str() else {
                continue;
            };
            let Some(from) = Path::new(manifest_path).parent().and_then(rel) else {
                continue;
            };
            oracle.packages.insert(from.clone());
            for dep in package["dependencies"].as_array()? {
                if let Some(to) = dep["path"].as_str().and_then(|p| rel(Path::new(p))) {
                    oracle.pairs.insert((from.clone(), to.clone()));
                    oracle.packages.insert(to);
                }
            }
        }
    }
    ran.then_some(oracle)
}

#[test]
#[ignore = "needs the dogfooding corpus (SORITE_CORPUS)"]
fn precision_on_the_corpus() {
    let Some(corpus) = std::env::var_os("SORITE_CORPUS").map(PathBuf::from) else {
        eprintln!("SORITE_CORPUS is not set: nothing measured");
        return;
    };
    let out_dir = PathBuf::from(
        std::env::var("SORITE_RELATIONS_OUT").unwrap_or_else(|_| "/tmp/relations".into()),
    );
    std::fs::create_dir_all(&out_dir).unwrap();
    // The languages a session has (bundled extensions' grammars included).
    let config = tempfile::tempdir().unwrap();
    let ide = ide_core::Ide::new(ide_core::IdeOptions::new(
        ide_core::config::ConfigPaths::at(config.path().to_path_buf()),
    ));
    let registry = ide.languages();
    let mut providers = ide_core::languages::contracts::providers();
    for p in ide_core::languages::provider::bundled_providers() {
        providers.extend(p.relations());
    }
    let indexer = RelationIndexer::new(registry, providers, false).unwrap();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&corpus)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join(".git").exists())
        .collect();
    entries.sort();
    let mut totals: BTreeMap<(RelationKind, String), (usize, usize)> = BTreeMap::new();
    for root in entries {
        let name = root.file_name().unwrap().to_string_lossy().into_owned();
        let listed = Command::new("git")
            .args(["ls-files", "-z"])
            .current_dir(&root)
            .output()
            .unwrap();
        let files: Vec<String> = String::from_utf8_lossy(&listed.stdout)
            .split('\0')
            .filter(|f| !f.is_empty())
            .map(str::to_owned)
            .collect();
        let started = std::time::Instant::now();
        let edges = scan_edges(&indexer, &root, &files, 500_000);
        let elapsed = started.elapsed();
        let mut tsv =
            String::from("kind\tprovider\tambiguous\tsource\tsource line\ttarget\ttarget line\n");
        let rel = |p: &Path| {
            p.strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        };
        for (e, _) in &edges {
            tsv.push_str(&format!(
                "{}\t{}\t{}\t{}:{}\t{}\t{}:{}\t{}\n",
                e.kind.key(),
                e.provider,
                e.ambiguous,
                rel(&e.here.path),
                e.here.line + 1,
                line_of(&e.here.path, e.here.line),
                rel(&e.there.path),
                e.there.line + 1,
                line_of(&e.there.path, e.there.line),
            ));
            let t = totals.entry((e.kind, e.provider.clone())).or_default();
            t.0 += 1;
            t.1 += usize::from(e.ambiguous);
        }
        std::fs::write(out_dir.join(format!("{name}.tsv")), tsv).unwrap();
        // Cargo: compare with what Cargo resolves.
        let cargo: Vec<(String, String, String)> = edges
            .iter()
            .filter(|(e, _)| e.provider == "sorite.relations.cargo")
            .map(|(e, _)| {
                (
                    rel(e.here.path.parent().unwrap()),
                    rel(e.there.path.parent().unwrap()),
                    format!("{}:{}", rel(&e.here.path), e.here.line + 1),
                )
            })
            .collect();
        let cargo_line = match cargo_oracle(&root, &files) {
            Some(o) => {
                let missed: Vec<&str> = cargo
                    .iter()
                    .filter(|(from, to, _)| !o.confirms(from, to))
                    .map(|(_, _, at)| at.as_str())
                    .collect();
                for at in &missed {
                    eprintln!("  not confirmed by Cargo: {at}");
                }
                format!(
                    ", Cargo references: {}/{} confirmed by cargo metadata",
                    cargo.len() - missed.len(),
                    cargo.len()
                )
            }
            None => String::new(),
        };
        eprintln!(
            "{name}: {} files, {} edges in {:.2} s{cargo_line}",
            files.len(),
            edges.len(),
            elapsed.as_secs_f64()
        );
    }
    for ((kind, provider), (n, ambiguous)) in totals {
        eprintln!(
            "TOTAL {} {provider}: {n} edges, {ambiguous} ambiguous",
            kind.key()
        );
    }
}
