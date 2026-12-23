//! Cargo's facts for the logical project model (P4-008, ADR 0103/0104).
//!
//! **Static** facts come from the manifests discovery already read: the
//! workspace group, each package's conventional source folders, `target/`
//! as excluded build output, `path` dependencies as project references and
//! the build profiles. They are marked partial: features, `cfg` and
//! build scripts are as written, not as Cargo resolves them.
//!
//! **Evaluated** facts come from `cargo metadata --format-version 1
//! --no-deps --offline` (and `rustc --print cfg` for the host's `cfg`
//! values), run only when the person evaluates the model in a trusted
//! folder. `--no-deps --offline` reads the workspace's manifests without
//! resolving or downloading dependencies; nothing is built and no build
//! script runs.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ide_language_api::prelude::{Invocation, ProjectDescriptor};
use ide_language_api::project_model::{
    EvaluatedModel, Evaluation, EvaluationOutput, EvaluationStep, FactOrigin, GroupKind,
    MAX_VARIANTS, ProjectFacts, ProjectGroup, ReferenceKind, SourceSet, SourceSetKind, Variant,
};
use serde_json::Value;

use crate::providers::{CargoWorkspace, cargo_env};

const DEPENDENCY_TABLES: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

/// The command shown to the person and recorded on the model.
pub(crate) const METADATA_COMMAND: &str = "cargo metadata --format-version 1 --no-deps --offline";

fn join(dir: &str, rest: &str) -> String {
    if dir.is_empty() {
        rest.to_owned()
    } else {
        format!("{dir}/{rest}")
    }
}

/// Folders of a manifest's `path` dependencies (every dependency table,
/// target-specific ones and `[workspace.dependencies]`), relative to the
/// snapshot root.
pub(crate) fn path_dependencies(table: &toml::Table, dir: &str) -> Vec<String> {
    let mut tables: Vec<&toml::Table> = DEPENDENCY_TABLES
        .iter()
        .filter_map(|t| table.get(*t).and_then(toml::Value::as_table))
        .collect();
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for spec in targets.values() {
            tables.extend(
                DEPENDENCY_TABLES
                    .iter()
                    .filter_map(|t| spec.get(*t).and_then(toml::Value::as_table)),
            );
        }
    }
    if let Some(deps) = table
        .get("workspace")
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table)
    {
        tables.push(deps);
    }
    let mut out: BTreeSet<String> = BTreeSet::new();
    for deps in tables {
        for spec in deps.values() {
            if let Some(path) = spec.get("path").and_then(toml::Value::as_str) {
                out.insert(join(dir, path.trim_end_matches('/')));
            }
        }
    }
    out.into_iter().collect()
}

/// Names of a manifest's dependencies inherited from the workspace
/// (`name = { workspace = true }`, `name.workspace = true`).
pub(crate) fn workspace_dependencies(table: &toml::Table) -> Vec<String> {
    let mut tables: Vec<&toml::Table> = DEPENDENCY_TABLES
        .iter()
        .filter_map(|t| table.get(*t).and_then(toml::Value::as_table))
        .collect();
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for spec in targets.values() {
            tables.extend(
                DEPENDENCY_TABLES
                    .iter()
                    .filter_map(|t| spec.get(*t).and_then(toml::Value::as_table)),
            );
        }
    }
    let mut out: BTreeSet<String> = BTreeSet::new();
    for deps in tables {
        for (name, spec) in deps {
            if spec.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
                out.insert(name.clone());
            }
        }
    }
    out.into_iter().collect()
}

/// `a/b/../c` as `a/c` (lexically; `..` past the start is kept).
pub(crate) fn normalise(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|p| *p != "..") => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn source_set(sets: &mut Vec<SourceSet>, kind: SourceSetKind, path: PathBuf, target: &str) {
    if path.is_dir() && !sets.iter().any(|s| s.path == path) {
        sets.push(SourceSet {
            kind,
            path,
            target: Some(target.to_owned()),
        });
    }
}

/// The static facts of one Cargo workspace (or standalone package).
pub(crate) fn static_facts(root: &Path, workspace: &CargoWorkspace) -> ProjectFacts {
    let base = root.join(&workspace.dir);
    let mut facts = ProjectFacts {
        origin: FactOrigin::Partial,
        ..ProjectFacts::default()
    };
    if workspace.declared {
        facts.group = Some(ProjectGroup {
            kind: GroupKind::CargoWorkspace,
            name: base
                .file_name()
                .map_or_else(|| "workspace".into(), |n| n.to_string_lossy().into_owned()),
            file: base.join("Cargo.toml"),
        });
    }
    let mut build_scripts = Vec::new();
    let mut proc_macros = Vec::new();
    for package in &workspace.packages {
        let dir = root.join(&package.dir);
        for (folder, kind) in [
            ("src", SourceSetKind::Main),
            ("tests", SourceSetKind::Test),
            ("benches", SourceSetKind::Test),
            ("examples", SourceSetKind::Main),
        ] {
            source_set(
                &mut facts.source_sets,
                kind,
                dir.join(folder),
                &package.name,
            );
        }
        for dep in &package.path_deps {
            facts.add_reference(ReferenceKind::Project, root.join(dep));
        }
        if package
            .targets
            .iter()
            .any(|t| t.frameworks.iter().any(|f| f == "build script"))
        {
            build_scripts.push(package.name.clone());
        }
        if package.proc_macro {
            proc_macros.push(package.name.clone());
        }
    }
    facts.exclusions.push(base.join("target"));
    facts.configurations = ["dev", "release"].map(str::to_owned).to_vec();
    facts
        .configurations
        .extend(workspace.profiles.iter().cloned());
    facts
        .metadata
        .push(("rust.packages".into(), workspace.packages.len().to_string()));
    if !build_scripts.is_empty() {
        facts
            .metadata
            .push(("rust.build-scripts".into(), build_scripts.join(", ")));
    }
    if !proc_macros.is_empty() {
        facts
            .metadata
            .push(("rust.proc-macros".into(), proc_macros.join(", ")));
    }
    facts
}

/// What the person is told before the model is evaluated.
pub(crate) fn consent(project: &ProjectDescriptor) -> String {
    format!(
        "Sorite will run `{METADATA_COMMAND}` and `rustc --print cfg` in {}. Cargo reads the \
         workspace's manifests and its `.cargo/config.toml`, which the project controls. \
         Nothing is built, no build script runs and nothing is downloaded.",
        project.root.display()
    )
}

fn step(project: &ProjectDescriptor, program: &str, args: &[&str], label: &str) -> EvaluationStep {
    EvaluationStep {
        invocation: Invocation {
            program: program.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            cwd: project.root.clone(),
            env: cargo_env(),
        },
        label: label.to_owned(),
    }
}

/// `cargo --version`, then `cargo metadata`, then `rustc --print cfg`.
pub(crate) fn next_step(
    project: &ProjectDescriptor,
    done: &[EvaluationOutput],
) -> Option<EvaluationStep> {
    match done.len() {
        0 => Some(step(project, "cargo", &["--version"], "cargo --version")),
        1 => Some(step(
            project,
            "cargo",
            &[
                "metadata",
                "--format-version",
                "1",
                "--no-deps",
                "--offline",
            ],
            "cargo metadata",
        )),
        2 => Some(step(
            project,
            "rustc",
            &["--print", "cfg"],
            "rustc --print cfg",
        )),
        _ => None,
    }
}

fn first_line(lines: &[String]) -> &str {
    lines
        .iter()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("no message")
}

fn kinds(target: &Value) -> Vec<&str> {
    target["kind"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// The evaluated model from the three outputs.
pub(crate) fn read_evaluation(
    project: &ProjectDescriptor,
    outputs: &[EvaluationOutput],
) -> Result<EvaluatedModel, String> {
    let [version, metadata, cfg] = outputs else {
        return Err("the evaluation ran an unexpected number of commands".into());
    };
    if !metadata.success {
        return Err(format!(
            "cargo metadata failed ({}): {}",
            metadata.status,
            first_line(&metadata.stderr_tail)
        ));
    }
    let json: Value = serde_json::from_str(&metadata.stdout)
        .map_err(|e| format!("cargo metadata printed something that is not its JSON: {e}"))?;
    if json["version"].as_u64() != Some(1) {
        return Err("cargo metadata printed an unknown format version".into());
    }
    let workspace_root = PathBuf::from(json["workspace_root"].as_str().unwrap_or_default());
    let members: BTreeSet<&str> = json["workspace_members"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let packages: Vec<&Value> = json["packages"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|p| members.contains(p["id"].as_str().unwrap_or_default()))
                .collect()
        })
        .unwrap_or_default();
    let host_cfg: Vec<String> = if cfg.success {
        cfg.stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        Vec::new()
    };
    let mut facts = ProjectFacts {
        origin: FactOrigin::Evaluated(Evaluation {
            tool: "cargo".into(),
            version: version
                .success
                .then(|| version.stdout.trim().to_owned())
                .filter(|v| !v.is_empty()),
            command: METADATA_COMMAND.into(),
        }),
        ..ProjectFacts::default()
    };
    let root_manifest = workspace_root.join("Cargo.toml");
    let single_root_package =
        packages.len() == 1 && packages[0]["manifest_path"].as_str() == root_manifest.to_str();
    if !single_root_package {
        facts.group = Some(ProjectGroup {
            kind: GroupKind::CargoWorkspace,
            name: workspace_root
                .file_name()
                .map_or_else(|| "workspace".into(), |n| n.to_string_lossy().into_owned()),
            file: root_manifest.clone(),
        });
    }
    let mut inputs: Vec<PathBuf> = vec![
        root_manifest,
        workspace_root.join("Cargo.lock"),
        workspace_root.join(".cargo/config.toml"),
        workspace_root.join("rust-toolchain.toml"),
        workspace_root.join("rust-toolchain"),
    ];
    let mut build_scripts = Vec::new();
    let mut proc_macros = Vec::new();
    for package in &packages {
        let name = package["name"].as_str().unwrap_or_default().to_owned();
        if let Some(manifest) = package["manifest_path"].as_str() {
            inputs.push(PathBuf::from(manifest));
        }
        for target in package["targets"].as_array().into_iter().flatten() {
            let target_kinds = kinds(target);
            let Some(src) = target["src_path"].as_str().map(Path::new) else {
                continue;
            };
            if target_kinds.contains(&"custom-build") {
                build_scripts.push(name.clone());
                continue;
            }
            if target_kinds.contains(&"proc-macro") {
                proc_macros.push(name.clone());
            }
            let kind = if target_kinds.iter().any(|k| *k == "test" || *k == "bench") {
                SourceSetKind::Test
            } else {
                SourceSetKind::Main
            };
            // A target's folder: `src/` for `src/lib.rs`, `src/bin/x/` for
            // `src/bin/x/main.rs`, `tests/` for `tests/a.rs`.
            if let Some(dir) = src.parent() {
                let dir = if dir.file_name().is_some_and(|n| n == "bin") {
                    dir.parent().unwrap_or(dir)
                } else {
                    dir
                };
                let dir = dir.to_path_buf();
                if !facts
                    .source_sets
                    .iter()
                    .any(|s| s.path == dir || dir.starts_with(&s.path) && s.kind == kind)
                {
                    facts.source_sets.push(SourceSet {
                        kind,
                        path: dir,
                        target: Some(name.clone()),
                    });
                }
            }
        }
        let mut deps = Vec::new();
        for dep in package["dependencies"].as_array().into_iter().flatten() {
            let dep_name = dep["name"].as_str().unwrap_or_default();
            match dep["path"].as_str() {
                Some(path) => facts.add_reference(ReferenceKind::Project, PathBuf::from(path)),
                None => deps.push(match dep["req"].as_str() {
                    Some(req) if req != "*" => format!("{dep_name}@{req}"),
                    _ => dep_name.to_owned(),
                }),
            }
        }
        deps.sort();
        deps.dedup();
        // Features: the default set, then each feature on its own.
        let features = package["features"].as_object();
        let default_on = expand_default(features);
        let defines = |on: &BTreeSet<String>| -> Vec<String> {
            on.iter()
                .map(|f| format!("feature=\"{f}\""))
                .chain(host_cfg.iter().cloned())
                .collect()
        };
        if facts.variants.len() < MAX_VARIANTS {
            facts.variants.push(Variant {
                name: format!("{name}: default features"),
                target: Some(name.clone()),
                references: Vec::new(),
                packages: deps.clone(),
                defines: defines(&default_on),
            });
        }
        for feature in features.into_iter().flat_map(|f| f.keys()) {
            if feature == "default" || facts.variants.len() >= MAX_VARIANTS {
                continue;
            }
            let mut on = default_on.clone();
            on.extend(expand(features, feature));
            facts.variants.push(Variant {
                name: format!("{name}: feature {feature}"),
                target: Some(name.clone()),
                references: Vec::new(),
                packages: deps.clone(),
                defines: defines(&on),
            });
        }
    }
    if let Some(target_dir) = json["target_directory"].as_str() {
        let target_dir = PathBuf::from(target_dir);
        if target_dir.starts_with(&project.root) {
            facts.exclusions.push(target_dir);
        }
    }
    facts.configurations = ["dev", "release"].map(str::to_owned).to_vec();
    if let Some(static_profiles) = Some(&project.model.configurations) {
        for p in static_profiles {
            if !facts.configurations.contains(p) {
                facts.configurations.push(p.clone());
            }
        }
    }
    facts
        .metadata
        .push(("rust.packages".into(), packages.len().to_string()));
    if !build_scripts.is_empty() {
        facts
            .metadata
            .push(("rust.build-scripts".into(), build_scripts.join(", ")));
    }
    if !proc_macros.is_empty() {
        facts
            .metadata
            .push(("rust.proc-macros".into(), proc_macros.join(", ")));
    }
    if let Some(target) = host_cfg.iter().find_map(|c| {
        c.strip_prefix("target_arch=")
            .map(|v| v.trim_matches('"').to_owned())
    }) {
        facts.metadata.push(("rust.host-arch".into(), target));
    }
    if !cfg.success {
        facts
            .unresolved
            .push("rustc --print cfg failed: cfg values are not known".into());
    }
    Ok(EvaluatedModel { facts, inputs })
}

/// Features `feature` turns on, itself included (other features it names;
/// `dep:` and `pkg/feature` entries are not features of this package).
fn expand(features: Option<&serde_json::Map<String, Value>>, feature: &str) -> BTreeSet<String> {
    let mut on = BTreeSet::new();
    let mut stack = vec![feature.to_owned()];
    while let Some(f) = stack.pop() {
        if on.len() >= 1024 || !on.insert(f.clone()) {
            continue;
        }
        for v in features
            .and_then(|m| m.get(&f))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !v.contains(':') && !v.contains('/') {
                stack.push(v.to_owned());
            }
        }
    }
    on
}

fn expand_default(features: Option<&serde_json::Map<String, Value>>) -> BTreeSet<String> {
    if features.is_some_and(|m| m.contains_key("default")) {
        let mut on = expand(features, "default");
        on.remove("default");
        on
    } else {
        BTreeSet::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(label: &str, stdout: &str) -> EvaluationOutput {
        EvaluationOutput {
            label: label.into(),
            success: true,
            status: "exit status 0".into(),
            stdout: stdout.into(),
            stderr_tail: Vec::new(),
        }
    }

    fn project(root: &Path) -> ProjectDescriptor {
        ProjectDescriptor {
            id: "sorite.rust/project#.".into(),
            provider: ide_language_api::prelude::ProviderId::parse("sorite.rust/project").unwrap(),
            root: root.to_path_buf(),
            language: ide_language_api::LanguageId::new("rust"),
            model: Default::default(),
            toolchain: None,
            targets: Vec::new(),
        }
    }

    #[test]
    fn steps_then_done() {
        let p = project(Path::new("/w"));
        let one = next_step(&p, &[]).unwrap();
        assert_eq!(one.invocation.args, ["--version"]);
        let done = [output("cargo --version", "cargo 1.97.0")];
        let two = next_step(&p, &done).unwrap();
        assert!(two.invocation.args.contains(&"--no-deps".to_owned()));
        assert!(two.invocation.args.contains(&"--offline".to_owned()));
        assert!(
            !two.invocation
                .args
                .iter()
                .any(|a| a == "build" || a == "fetch")
        );
        let done = [
            done[0].clone(),
            output("cargo metadata", "{}"),
            output("rustc", ""),
        ];
        assert!(next_step(&p, &done).is_none());
    }

    #[test]
    fn reads_metadata() {
        let root = Path::new("/w");
        let json = serde_json::json!({
            "version": 1,
            "workspace_root": "/w",
            "target_directory": "/w/target",
            "workspace_members": ["app 0.1.0 (path+file:///w/app)", "mac 0.1.0 (path+file:///w/mac)"],
            "packages": [
                {
                    "id": "app 0.1.0 (path+file:///w/app)", "name": "app",
                    "manifest_path": "/w/app/Cargo.toml",
                    "targets": [
                        {"kind": ["bin"], "name": "app", "src_path": "/w/app/src/main.rs"},
                        {"kind": ["custom-build"], "name": "build-script-build", "src_path": "/w/app/build.rs"},
                        {"kind": ["test"], "name": "it", "src_path": "/w/app/tests/it.rs"}
                    ],
                    "features": {"default": ["fast"], "fast": ["simd"], "simd": [], "slow": ["dep:x"]},
                    "dependencies": [
                        {"name": "mac", "path": "/w/mac", "req": "*"},
                        {"name": "serde", "req": "^1"}
                    ]
                },
                {
                    "id": "mac 0.1.0 (path+file:///w/mac)", "name": "mac",
                    "manifest_path": "/w/mac/Cargo.toml",
                    "targets": [{"kind": ["proc-macro"], "name": "mac", "src_path": "/w/mac/src/lib.rs"}],
                    "features": {},
                    "dependencies": []
                }
            ]
        });
        let outputs = [
            output("cargo --version", "cargo 1.97.0 (abc)\n"),
            output("cargo metadata", &json.to_string()),
            output("rustc --print cfg", "target_arch=\"x86_64\"\nunix\n"),
        ];
        let model = read_evaluation(&project(root), &outputs).unwrap();
        let f = &model.facts;
        assert!(f.origin.is_evaluated());
        assert_eq!(f.group.as_ref().unwrap().kind, GroupKind::CargoWorkspace);
        assert!(
            f.source_sets
                .iter()
                .any(|s| s.path == root.join("app/src") && s.kind == SourceSetKind::Main)
        );
        assert!(
            f.source_sets
                .iter()
                .any(|s| s.path == root.join("app/tests") && s.kind == SourceSetKind::Test)
        );
        assert!(f.references.iter().any(|r| r.path == root.join("mac")));
        assert_eq!(f.exclusions, [root.join("target")]);
        assert_eq!(f.meta("rust.build-scripts"), Some("app"));
        assert_eq!(f.meta("rust.proc-macros"), Some("mac"));
        let default = f
            .variants
            .iter()
            .find(|v| v.name == "app: default features")
            .unwrap();
        assert!(default.defines.contains(&"feature=\"fast\"".to_owned()));
        assert!(default.defines.contains(&"feature=\"simd\"".to_owned()));
        assert!(!default.defines.contains(&"feature=\"slow\"".to_owned()));
        assert!(default.defines.contains(&"unix".to_owned()));
        assert_eq!(default.packages, ["serde@^1"]);
        assert!(f.variants.iter().any(|v| v.name == "app: feature slow"));
        assert!(model.inputs.contains(&root.join("app/Cargo.toml")));
        assert!(model.inputs.contains(&root.join("Cargo.lock")));
    }

    #[test]
    fn failed_metadata_is_an_error() {
        let mut bad = output("cargo metadata", "");
        bad.success = false;
        bad.stderr_tail = vec!["error: failed to parse manifest".into()];
        let outputs = [output("v", "cargo 1"), bad, output("cfg", "")];
        let err = read_evaluation(&project(Path::new("/w")), &outputs).unwrap_err();
        assert!(err.contains("failed to parse manifest"), "{err}");
    }

    #[test]
    fn path_dependencies_from_every_table() {
        let table: toml::Table = r#"
            [dependencies]
            a = { path = "../a" }
            b = "1"
            [target.'cfg(unix)'.dev-dependencies]
            c = { path = "c/" }
            [workspace.dependencies]
            d = { path = "crates/d" }
        "#
        .parse()
        .unwrap();
        assert_eq!(
            path_dependencies(&table, "x"),
            ["x/../a", "x/c", "x/crates/d"]
        );
    }
}
