//! Python facts for the logical project model (P4-009, ADR 0103/0104).
//!
//! **Static** facts come from `pyproject.toml` and the files discovery
//! listed: the import packages (flat or `src` layout) and the test folder
//! as source sets, namespace packages (folders of modules without an
//! `__init__.py`) noted, virtual environments, `build`, `dist` and
//! `*.egg-info` excluded, path and workspace dependencies (uv sources,
//! Poetry `path` dependencies) as edges, a uv workspace as the group, and
//! the environments found by their files as the project's contexts. A
//! dynamic `[project]` table or a `setup.py` makes the facts partial: build
//! backends are never run.
//!
//! **Evaluated** facts come from running the project's interpreter (the
//! selected one, else its environment's, else `python3` from the PATH), only when the person
//! evaluates the model in a trusted folder: its version and prefix, and
//! the import roots on `sys.path` that are inside the project (editable
//! installs' `.pth` roots). Running an environment's interpreter runs the
//! `.pth` files in its `site-packages`, which the project controls; no
//! build backend runs and nothing is installed or written.

use std::path::{Path, PathBuf};

use ide_language_api::prelude::{Invocation, ProjectDescriptor};
use ide_language_api::project_model::{
    EvaluatedModel, Evaluation, EvaluationOutput, EvaluationStep, FactOrigin, GroupKind,
    MAX_EVALUATION_INPUTS, MAX_VARIANTS, ProjectFacts, ProjectGroup, REPORTED_TOOLCHAIN,
    ReferenceKind, SourceSet, SourceSetKind, Variant, normalize,
};
use serde_json::Value;

use crate::dependencies::interpreter;
use crate::providers::{VENV_DIRS, inspect_venv};

/// Folders written by builds and installs.
const OUTPUT_FOLDERS: &[&str] = &["build", "dist", ".tox", ".nox"];
/// Folders searched upwards for a uv workspace root, at most.
const MAX_WORKSPACE_DEPTH: usize = 8;
/// Import roots taken from `sys.path`, at most.
const MAX_IMPORT_ROOTS: usize = 64;

/// Prints the interpreter's version, prefixes and `sys.path` as JSON.
const PROBE: &str = "import json, sys; print(json.dumps({'version': '%d.%d.%d' % sys.version_info[:3], \
'prefix': sys.prefix, 'base_prefix': getattr(sys, 'base_prefix', sys.prefix), \
'executable': sys.executable, 'path': [p for p in sys.path if p]}))";

fn join(dir: &Path, rel: &str) -> PathBuf {
    normalize(&dir.join(rel.trim_start_matches("./")))
}

fn push_set(sets: &mut Vec<SourceSet>, kind: SourceSetKind, path: PathBuf, target: Option<&str>) {
    if !sets.iter().any(|s| s.path == path) {
        sets.push(SourceSet {
            kind,
            path,
            target: target.map(str::to_owned),
        });
    }
}

/// The uv workspace a project belongs to: the nearest `pyproject.toml` at
/// or above it (within the workspace folder) with `[tool.uv.workspace]`.
fn uv_workspace(root: &Path, top: &Path) -> Option<(PathBuf, String)> {
    let mut dir = Some(root);
    for _ in 0..MAX_WORKSPACE_DEPTH {
        let d = dir?;
        if !d.starts_with(top) {
            return None;
        }
        let file = d.join("pyproject.toml");
        if let Some(table) = crate::read_small_toml(&file)
            && table
                .get("tool")
                .and_then(|t| t.get("uv"))
                .and_then(|u| u.get("workspace"))
                .is_some()
        {
            let name = table
                .get("project")
                .and_then(|p| p.get("name"))
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
                .or_else(|| d.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| "workspace".into());
            return Some((file, name));
        }
        dir = d.parent();
    }
    None
}

/// The members of a uv workspace, as folders (`members` globs of the form
/// `dir` or `dir/*`; others are not expanded).
fn uv_members(workspace: &Path) -> Vec<PathBuf> {
    let Some(dir) = workspace.parent() else {
        return Vec::new();
    };
    let Some(table) = crate::read_small_toml(workspace) else {
        return Vec::new();
    };
    let members = table
        .get("tool")
        .and_then(|t| t.get("uv"))
        .and_then(|u| u.get("workspace"))
        .and_then(|w| w.get("members"))
        .and_then(toml::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut found = Vec::new();
    for pattern in members.iter().filter_map(toml::Value::as_str) {
        match pattern.strip_suffix("/*") {
            Some(parent) => {
                let parent = join(dir, parent);
                if let Ok(entries) = std::fs::read_dir(&parent) {
                    let mut names: Vec<PathBuf> = entries
                        .filter_map(Result::ok)
                        .map(|e| e.path())
                        .filter(|p| p.join("pyproject.toml").is_file())
                        .take(MAX_VARIANTS)
                        .collect();
                    names.sort();
                    found.extend(names);
                }
            }
            None if !pattern.contains('*') => found.push(join(dir, pattern)),
            None => {}
        }
    }
    found
}

/// A member's project name (its `[project] name`).
fn project_name(dir: &Path) -> Option<String> {
    crate::read_small_toml(&dir.join("pyproject.toml"))?
        .get("project")?
        .get("name")?
        .as_str()
        .map(crate::environments::canonical_name)
}

/// Static facts for the project at `root` (absolute), in the workspace
/// folder `top`. `files` are the project's files relative to `root`, with
/// `/` separators.
pub(crate) fn static_facts(root: &Path, top: &Path, files: &[&str]) -> ProjectFacts {
    let mut facts = ProjectFacts::default();
    let manifest = crate::read_small_toml(&root.join("pyproject.toml"));
    // Import packages and namespace packages, flat or src layout.
    let src = files
        .iter()
        .any(|f| f.starts_with("src/") && f.ends_with(".py"));
    let base = if src {
        root.join("src")
    } else {
        root.to_path_buf()
    };
    let prefix = if src { "src/" } else { "" };
    let mut regular = std::collections::BTreeSet::new();
    let mut namespaces = std::collections::BTreeSet::new();
    for f in files.iter().filter_map(|f| f.strip_prefix(prefix)) {
        let Some((top_dir, rest)) = f.split_once('/') else {
            continue;
        };
        if top_dir.starts_with('.')
            || matches!(top_dir, "tests" | "test" | "src" | "docs")
            || VENV_DIRS.contains(&top_dir)
            || OUTPUT_FOLDERS.contains(&top_dir)
            || top_dir.ends_with(".egg-info")
            || top_dir == "__pycache__"
        {
            continue;
        }
        if rest == "__init__.py" {
            regular.insert(top_dir.to_owned());
        } else if rest.ends_with(".py") {
            namespaces.insert(top_dir.to_owned());
        }
    }
    let namespaces: Vec<String> = namespaces.difference(&regular).cloned().collect();
    if src || !regular.is_empty() || !namespaces.is_empty() {
        push_set(
            &mut facts.source_sets,
            SourceSetKind::Main,
            base.clone(),
            None,
        );
    }
    for ns in &namespaces {
        facts.metadata.push(("python.namespace".into(), ns.clone()));
    }
    for tests in ["tests", "test"] {
        if files
            .iter()
            .any(|f| f.starts_with(&format!("{tests}/")) && f.ends_with(".py"))
        {
            push_set(
                &mut facts.source_sets,
                SourceSetKind::Test,
                root.join(tests),
                None,
            );
        }
    }
    // Build output and environments.
    for dir in VENV_DIRS.iter().chain(OUTPUT_FOLDERS) {
        facts.exclusions.push(root.join(dir));
    }
    let mut egg: Vec<PathBuf> = files
        .iter()
        .filter_map(|f| f.strip_prefix(prefix).unwrap_or(f).split_once('/'))
        .map(|(d, _)| d)
        .filter(|d| d.ends_with(".egg-info"))
        .map(|d| base.join(d))
        .collect();
    egg.sort();
    egg.dedup();
    facts.exclusions.extend(egg);
    // The uv workspace, and path or workspace dependencies.
    let workspace = uv_workspace(root, top);
    if let Some((file, name)) = &workspace {
        facts.group = Some(ProjectGroup {
            kind: GroupKind::PackageWorkspace,
            name: name.clone(),
            file: file.clone(),
        });
    }
    if let Some(table) = &manifest {
        let tool = table.get("tool");
        let uv_sources = tool
            .and_then(|t| t.get("uv"))
            .and_then(|u| u.get("sources"))
            .and_then(toml::Value::as_table);
        let members = workspace
            .as_ref()
            .map(|(file, _)| uv_members(file))
            .unwrap_or_default();
        for (dep, source) in uv_sources.into_iter().flatten() {
            if let Some(path) = source.get("path").and_then(toml::Value::as_str) {
                facts.add_reference(ReferenceKind::Project, join(root, path));
            } else if source.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
                let wanted = crate::environments::canonical_name(dep);
                match members
                    .iter()
                    .find(|m| project_name(m).as_deref() == Some(wanted.as_str()))
                {
                    Some(member) => facts.add_reference(ReferenceKind::Project, member.clone()),
                    None => facts.unresolved.push(format!(
                        "workspace dependency {dep} is not a workspace member"
                    )),
                }
            }
        }
        let poetry_deps = tool
            .and_then(|t| t.get("poetry"))
            .and_then(|p| p.get("dependencies"))
            .and_then(toml::Value::as_table);
        for source in poetry_deps.into_iter().flatten().map(|(_, s)| s) {
            if let Some(path) = source.get("path").and_then(toml::Value::as_str) {
                facts.add_reference(ReferenceKind::Project, join(root, path));
            }
        }
        if let Some(requires) = table
            .get("project")
            .and_then(|p| p.get("requires-python"))
            .and_then(toml::Value::as_str)
        {
            facts
                .metadata
                .push(("python.requires".into(), requires.to_owned()));
        }
        if table
            .get("project")
            .and_then(|p| p.get("dynamic"))
            .and_then(toml::Value::as_array)
            .is_some_and(|d| !d.is_empty())
        {
            facts.origin = FactOrigin::Partial;
            facts.unresolved.push(
                "some project metadata is computed by the build backend, which is never run".into(),
            );
        }
    } else if files.contains(&"setup.py") {
        facts.origin = FactOrigin::Partial;
        facts
            .unresolved
            .push("setup.py is never run, so its packages and dependencies are unknown".into());
    }
    // Environments as the project's contexts.
    for venv in environments(root) {
        if facts.variants.len() >= MAX_VARIANTS {
            break;
        }
        let name = venv
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        facts.variants.push(Variant {
            name: name.clone(),
            target: None,
            references: Vec::new(),
            packages: Vec::new(),
            defines: venv.version.iter().map(|v| format!("python={v}")).collect(),
        });
    }
    facts
}

/// The project's healthy virtual environments, by their files.
fn environments(root: &Path) -> Vec<crate::providers::Venv> {
    let mut found: Vec<crate::providers::Venv> = VENV_DIRS
        .iter()
        .filter_map(|d| inspect_venv(&root.join(d)))
        .filter(|v| v.problem.is_none())
        .collect();
    if let Some(uv) = crate::environments::uv_project_env(root)
        && uv.problem.is_none()
        && !found.iter().any(|v| v.dir == uv.dir)
    {
        found.push(uv);
    }
    found
}

/// The interpreter of the project's first healthy environment, if it has
/// one.
pub(crate) fn own_environment(root: &Path) -> Option<PathBuf> {
    environments(root).into_iter().next().map(|v| v.python)
}

pub(crate) fn consent(project: &ProjectDescriptor) -> Option<String> {
    let python = interpreter(project);
    Some(format!(
        "Sorite will run {} in {} to read its version and import path. Python runs the `.pth` \
         files of the environment's site-packages, which the project controls. No build \
         backend runs and nothing is installed or written.",
        python.display(),
        project.root.display()
    ))
}

pub(crate) fn next_step(
    project: &ProjectDescriptor,
    done: &[EvaluationOutput],
) -> Option<EvaluationStep> {
    if !done.is_empty() {
        return None;
    }
    let python = interpreter(project);
    Some(EvaluationStep {
        label: format!("{} -c <sys.path>", python.display()),
        invocation: Invocation {
            program: python,
            // -E: PYTHON* variables of the IDE's own environment do not
            // change the answer; -B: no bytecode is written.
            args: vec!["-E".into(), "-B".into(), "-c".into(), PROBE.into()],
            cwd: project.root.clone(),
            env: Default::default(),
        },
    })
}

pub(crate) fn read_evaluation(
    project: &ProjectDescriptor,
    outputs: &[EvaluationOutput],
) -> Result<EvaluatedModel, String> {
    let output = outputs.first().ok_or("Python did not run")?;
    let json: Value = output
        .success
        .then(|| {
            output
                .stdout
                .lines()
                .rev()
                .find_map(|l| serde_json::from_str(l.trim()).ok())
        })
        .flatten()
        .ok_or_else(|| {
            format!(
                "Python failed ({}): {}",
                output.status,
                output
                    .stderr_tail
                    .iter()
                    .rev()
                    .map(|l| l.trim())
                    .find(|l| !l.is_empty())
                    .unwrap_or("no message")
            )
        })?;
    let mut facts = project.model.clone();
    let version = json["version"].as_str().map(str::to_owned);
    let prefix = json["prefix"].as_str().map(PathBuf::from);
    let mut roots = 0;
    for entry in json["path"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let path = normalize(Path::new(entry));
        // Import roots inside the project, but not its environments or the
        // interpreter's own folders.
        if !path.starts_with(&project.root)
            || path == project.root && facts.source_sets.iter().all(|s| s.path != project.root)
            || prefix.as_ref().is_some_and(|p| path.starts_with(p))
            || facts.exclusions.iter().any(|e| path.starts_with(e))
            || roots >= MAX_IMPORT_ROOTS
        {
            continue;
        }
        roots += 1;
        push_set(&mut facts.source_sets, SourceSetKind::Main, path, None);
    }
    if let Some(v) = &version {
        facts.metadata.push(("python.version".into(), v.clone()));
    }
    if let Some(p) = &prefix {
        facts
            .metadata
            .push(("python.prefix".into(), p.display().to_string()));
    }
    if let Some(e) = json["executable"].as_str() {
        facts
            .metadata
            .push((REPORTED_TOOLCHAIN.into(), e.to_owned()));
    }
    // The evaluated environment's context carries the exact version.
    if let (Some(v), Some(p)) = (&version, &prefix) {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(variant) = facts.variants.iter_mut().find(|x| x.name == name) {
            variant.defines.retain(|d| !d.starts_with("python="));
            variant.defines.push(format!("python={v}"));
        }
    }
    facts.origin = FactOrigin::Evaluated(Evaluation {
        tool: "Python".into(),
        version,
        command: "python -c <sys.path>".into(),
    });
    let mut inputs = vec![project.root.join("pyproject.toml")];
    if let Some(p) = &prefix {
        inputs.push(p.join("pyvenv.cfg"));
    }
    inputs.truncate(MAX_EVALUATION_INPUTS);
    Ok(EvaluatedModel { facts, inputs })
}

#[cfg(test)]
#[path = "project_facts_tests.rs"]
mod tests;
