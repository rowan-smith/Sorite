//! JavaScript and TypeScript facts for the logical project model (P4-009,
//! ADR 0103/0104).
//!
//! **Static** facts come from the `package.json`, `pnpm-workspace.yaml` and
//! `tsconfig.json` files discovery already read: the npm, pnpm or Yarn
//! workspace as the group, each member's source and test folders, build
//! output (`outDir`, `dist`, `build`, `out`) and `node_modules` excluded,
//! workspace dependencies and `tsconfig` project references as edges, and
//! package exports. A `tsconfig` that `extends` another is partial: the
//! base's options are not read.
//!
//! **Evaluated** facts come from the project's own TypeScript
//! (`tsc --showConfig`, run with Node), only when the person evaluates
//! the model in a trusted folder: the effective options after `extends`
//! (root and output folders, path mappings, references) and the number of
//! files the configuration includes. Nothing is compiled or written.

use std::path::{Path, PathBuf};

use ide_language_api::prelude::{Invocation, ProjectDescriptor};
use ide_language_api::project_model::{
    EvaluatedModel, Evaluation, EvaluationOutput, EvaluationStep, FactOrigin, GroupKind,
    MAX_EVALUATION_INPUTS, MAX_EVALUATION_STEPS, MAX_VARIANTS, ProjectFacts, ProjectGroup,
    ReferenceKind, SourceSet, SourceSetKind, Variant,
};
use serde_json::Value;

use crate::model::{Package, TsConfig};

/// One workspace member as discovery read it.
#[derive(Debug, Clone)]
pub(crate) struct MemberInfo<'a> {
    /// Absolute folder.
    pub dir: PathBuf,
    pub name: String,
    pub package: Option<&'a Package>,
    pub tsconfig: Option<&'a TsConfig>,
}

const OUTPUT_FOLDERS: &[&str] = &["dist", "build", "out", "coverage", ".next", ".nuxt"];
const TEST_FOLDERS: &[&str] = &["test", "tests", "__tests__", "spec"];

fn push_set(sets: &mut Vec<SourceSet>, kind: SourceSetKind, path: PathBuf, target: &str) {
    if !sets.iter().any(|s| s.path == path) {
        sets.push(SourceSet {
            kind,
            path,
            target: Some(target.to_owned()),
        });
    }
}

fn join(dir: &Path, rel: &str) -> PathBuf {
    ide_language_api::project_model::normalize(&dir.join(rel.trim_start_matches("./")))
}

/// A `tsconfig` reference's folder (`../lib` or `../lib/tsconfig.json`).
fn reference_dir(dir: &Path, path: &str) -> PathBuf {
    let p = join(dir, path);
    if p.extension().is_some_and(|e| e == "json") {
        p.parent().map(Path::to_path_buf).unwrap_or(p)
    } else {
        p
    }
}

/// The static facts of one project (a workspace or a lone package).
pub(crate) fn static_facts(
    root: &Path,
    workspace: bool,
    members: &[MemberInfo<'_>],
) -> ProjectFacts {
    let mut facts = ProjectFacts::default();
    if workspace {
        let file = ["pnpm-workspace.yaml", "package.json"]
            .iter()
            .map(|f| root.join(f))
            .find(|f| f.is_file())
            .unwrap_or_else(|| root.join("package.json"));
        let name = members
            .iter()
            .find(|m| m.dir == root)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| "workspace".into());
        facts.group = Some(ProjectGroup {
            kind: GroupKind::PackageWorkspace,
            name,
            file,
        });
    }
    let names: Vec<(&str, &Path)> = members
        .iter()
        .filter_map(|m| Some((m.package?.name.as_deref()?, m.dir.as_path())))
        .collect();
    for m in members {
        let src = m.dir.join("src");
        let main = match m.tsconfig.and_then(|c| c.root_dir.as_deref()) {
            Some(root_dir) => join(&m.dir, root_dir),
            None if src.is_dir() => src,
            None => m.dir.clone(),
        };
        push_set(&mut facts.source_sets, SourceSetKind::Main, main, &m.name);
        for t in TEST_FOLDERS {
            let dir = m.dir.join(t);
            if dir.is_dir() {
                push_set(&mut facts.source_sets, SourceSetKind::Test, dir, &m.name);
            }
        }
        facts.exclusions.push(m.dir.join("node_modules"));
        if let Some(out) = m.tsconfig.and_then(|c| c.out_dir.as_deref()) {
            facts.exclusions.push(join(&m.dir, out));
        }
        for o in OUTPUT_FOLDERS {
            let dir = m.dir.join(o);
            if dir.is_dir() && !facts.exclusions.contains(&dir) {
                facts.exclusions.push(dir);
            }
        }
        let mut references: Vec<PathBuf> = Vec::new();
        let mut packages = Vec::new();
        if let Some(p) = m.package {
            for (dep, range) in &p.dependencies {
                match names.iter().find(|(n, _)| n == dep) {
                    Some((_, dir)) if *dir != m.dir => references.push(dir.to_path_buf()),
                    Some(_) => {}
                    None => packages.push(format!("{dep}@{range}")),
                }
            }
        }
        if let Some(c) = m.tsconfig {
            for r in &c.references {
                let dir = reference_dir(&m.dir, r);
                if !references.contains(&dir) {
                    references.push(dir);
                }
            }
            for base in &c.extends {
                facts.unresolved.push(format!(
                    "{}: tsconfig extends {base}; its options are not read until evaluated",
                    m.name
                ));
            }
        }
        for r in &references {
            facts.add_reference(ReferenceKind::Project, r.clone());
        }
        if facts.variants.len() < MAX_VARIANTS {
            facts.variants.push(Variant {
                name: m.name.clone(),
                target: Some(m.name.clone()),
                references,
                packages,
                defines: m
                    .package
                    .map(|p| p.exports.iter().map(|e| format!("export:{e}")).collect())
                    .unwrap_or_default(),
            });
        }
    }
    if let Some(manager) = members
        .iter()
        .find_map(|m| m.package?.package_manager.clone())
    {
        facts.metadata.push(("js.package-manager".into(), manager));
    } else if root.join("pnpm-workspace.yaml").is_file() {
        facts
            .metadata
            .push(("js.package-manager".into(), "pnpm".into()));
    }
    facts.origin = if facts.unresolved.is_empty() {
        FactOrigin::Static
    } else {
        FactOrigin::Partial
    };
    facts
}

/// The `tsconfig.json` files of a project's members (absolute), from its
/// root down, at most one per member folder.
fn configs(project: &ProjectDescriptor) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = project
        .model
        .source_sets
        .iter()
        .filter_map(|s| s.target.as_ref().map(|_| s))
        .flat_map(|s| {
            let mut c = vec![s.path.join("tsconfig.json")];
            if let Some(parent) = s.path.parent() {
                c.push(parent.join("tsconfig.json"));
            }
            c
        })
        .filter(|c| c.starts_with(&project.root) && c.is_file())
        .collect();
    let root = project.root.join("tsconfig.json");
    if root.is_file() {
        found.push(root);
    }
    found.sort();
    found.dedup();
    found.truncate(MAX_EVALUATION_STEPS);
    found
}

pub(crate) fn consent(project: &ProjectDescriptor) -> Option<String> {
    let n = configs(project).len();
    (n > 0).then(|| {
        format!(
            "Sorite will run the project's TypeScript (`tsc --showConfig`, with Node) for {n} \
             tsconfig file(s) in {}. TypeScript reads the configuration files and the packages \
             they extend from node_modules, which the project controls. Nothing is compiled or \
             written.",
            project.root.display()
        )
    })
}

/// `node <typescript>/bin/tsc` when the project has TypeScript installed,
/// else `tsc` from the PATH.
fn tsc(dir: &Path, root: &Path) -> (PathBuf, Vec<String>) {
    match crate::providers::workspace_typescript(dir, root) {
        Some((folder, _)) => (
            PathBuf::from("node"),
            vec![
                folder
                    .join("bin")
                    .join("tsc")
                    .to_string_lossy()
                    .into_owned(),
            ],
        ),
        None => (PathBuf::from("tsc"), Vec::new()),
    }
}

pub(crate) fn next_step(
    project: &ProjectDescriptor,
    done: &[EvaluationOutput],
) -> Option<EvaluationStep> {
    let config = configs(project).into_iter().nth(done.len())?;
    let dir = config.parent()?.to_path_buf();
    let (program, mut args) = tsc(&dir, &project.root);
    args.extend([
        "--showConfig".to_owned(),
        "-p".to_owned(),
        config.to_string_lossy().into_owned(),
    ]);
    let rel = config
        .strip_prefix(&project.root)
        .unwrap_or(&config)
        .display()
        .to_string();
    Some(EvaluationStep {
        invocation: Invocation {
            program,
            args,
            cwd: dir,
            env: Default::default(),
        },
        label: format!("tsc --showConfig {rel}"),
    })
}

pub(crate) fn read_evaluation(
    project: &ProjectDescriptor,
    outputs: &[EvaluationOutput],
) -> Result<EvaluatedModel, String> {
    let mut facts = project.model.clone();
    facts.unresolved.retain(|u| !u.contains("tsconfig extends"));
    let mut inputs = Vec::new();
    let mut evaluated = 0usize;
    let mut version = None;
    for (config, output) in configs(project).iter().zip(outputs) {
        let dir = config.parent().unwrap_or(&project.root).to_path_buf();
        inputs.push(config.clone());
        let json: Value = match output
            .success
            .then(|| serde_json::from_str(&output.stdout).ok())
            .flatten()
        {
            Some(json) => json,
            None => {
                facts.unresolved.push(format!(
                    "{}: tsc --showConfig failed ({}): {}",
                    config.display(),
                    output.status,
                    output
                        .stdout
                        .lines()
                        .chain(output.stderr_tail.iter().map(String::as_str))
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                        .unwrap_or("no message")
                ));
                continue;
            }
        };
        evaluated += 1;
        version = version.or_else(|| {
            crate::providers::workspace_typescript(&dir, &project.root).map(|(_, v)| v)
        });
        let target = facts
            .source_sets
            .iter()
            .find(|s| s.path.starts_with(&dir) && s.target.is_some())
            .and_then(|s| s.target.clone())
            .unwrap_or_else(|| {
                dir.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
        let options = &json["compilerOptions"];
        if let Some(root_dir) = options["rootDir"].as_str() {
            push_set(
                &mut facts.source_sets,
                SourceSetKind::Main,
                join(&dir, root_dir),
                &target,
            );
        }
        if let Some(out) = options["outDir"].as_str() {
            let out = join(&dir, out);
            if !facts.exclusions.contains(&out) {
                facts.exclusions.push(out);
            }
        }
        let mut references = Vec::new();
        for r in json["references"].as_array().into_iter().flatten() {
            if let Some(path) = r["path"].as_str() {
                let dir = reference_dir(&dir, path);
                facts.add_reference(ReferenceKind::Project, dir.clone());
                references.push(dir);
            }
        }
        let mut defines: Vec<String> = options["paths"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(alias, targets)| {
                let to: Vec<&str> = targets
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                format!("path:{alias}={}", to.join(","))
            })
            .collect();
        if let Some(base) = options["baseUrl"].as_str() {
            defines.push(format!("baseUrl={base}"));
        }
        let files = json["files"].as_array().map_or(0, Vec::len);
        let full = facts.variants.len() >= MAX_VARIANTS;
        match facts
            .variants
            .iter_mut()
            .find(|v| v.target.as_deref() == Some(&target))
        {
            Some(v) => {
                for r in references {
                    if !v.references.contains(&r) {
                        v.references.push(r);
                    }
                }
                v.defines.extend(defines);
            }
            None if !full => facts.variants.push(Variant {
                name: target.clone(),
                target: Some(target.clone()),
                references,
                packages: Vec::new(),
                defines,
            }),
            None => {}
        }
        facts
            .metadata
            .push((format!("ts.files.{target}"), files.to_string()));
        // `--showConfig` drops `extends`, so the chain's files (those
        // named by a relative path; packages are under node_modules)
        // are read from the file as written, to watch them.
        let written = std::fs::read_to_string(config)
            .ok()
            .and_then(|t| crate::model::parse_tsconfig(&t).ok())
            .unwrap_or_default();
        for base in written.extends.iter().filter(|b| b.starts_with('.')) {
            // TypeScript adds `.json` when the name lacks it.
            let base = if base.ends_with(".json") {
                join(&dir, base)
            } else {
                join(&dir, &format!("{base}.json"))
            };
            if inputs.len() < MAX_EVALUATION_INPUTS && !inputs.contains(&base) {
                inputs.push(base);
            }
        }
    }
    if evaluated == 0 {
        return Err(facts
            .unresolved
            .last()
            .cloned()
            .unwrap_or_else(|| "no tsconfig to evaluate".into()));
    }
    facts.origin = FactOrigin::Evaluated(Evaluation {
        tool: "TypeScript".into(),
        version,
        command: "tsc --showConfig -p <tsconfig>".into(),
    });
    inputs.push(project.root.join("package.json"));
    Ok(EvaluatedModel { facts, inputs })
}

#[cfg(test)]
#[path = "project_facts_tests.rs"]
mod tests;
