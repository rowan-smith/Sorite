//! .NET facts for the logical project model (P4-008, ADR 0103/0104).
//!
//! A descriptor is a folder of solutions (`.sln`, `.slnx`, `.slnf`) and the
//! project files they list. **Static** facts come from those files as
//! written: the solution group, a source set per project folder, `obj/`
//! as generated and intermediate output, `bin/` excluded, project
//! references and one variant per target framework. Anything that
//! depends on a condition, a property or `Directory.Build.*` is listed as
//! unresolved and the facts are marked partial.
//!
//! **Evaluated** facts come from MSBuild itself, through the project's
//! own SDK (`dotnet msbuild`, which follows `global.json`), asked for
//! properties and items only (`-getProperty`, `-getItem`): evaluation
//! applies conditions, imports, `Directory.Build.*`, central package
//! management and SDK-computed properties, but runs no target, so nothing
//! is built or restored and the project is not changed. A multi-targeted
//! project is evaluated once per target framework, giving each framework
//! its own references, packages and defines. Runs only when the person
//! evaluates the model in a trusted folder.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ide_language_api::LanguageVersion;
use ide_language_api::prelude::{Invocation, ProjectDescriptor, TargetKind};
use ide_language_api::project_model::{
    EvaluatedModel, Evaluation, EvaluationOutput, EvaluationStep, FactOrigin, GroupKind,
    MAX_EVALUATION_STEPS, MAX_VARIANTS, ProjectFacts, ProjectGroup, ReferenceKind, SourceSet,
    SourceSetKind, Variant,
};
use serde_json::Value;

use crate::providers::{CsProject, Solution, dotnet_env};

/// Properties every project evaluation asks MSBuild for.
pub(crate) const PROPERTIES: &[&str] = &[
    "TargetFramework",
    "TargetFrameworks",
    "OutputType",
    "AssemblyName",
    "IsTestProject",
    "DefineConstants",
    "BaseIntermediateOutputPath",
    "BaseOutputPath",
    "CompilerGeneratedFilesOutputPath",
    "ManagePackageVersionsCentrally",
    "DirectoryBuildPropsPath",
    "DirectoryBuildTargetsPath",
    "DirectoryPackagesPropsPath",
    "NETCoreSdkVersion",
    "LangVersion",
];
/// Items every project evaluation asks for.
pub(crate) const ITEMS: &[&str] = &["ProjectReference", "PackageReference", "PackageVersion"];

const COMMAND: &str = "dotnet msbuild -getProperty -getItem (evaluation only)";

fn abs(root: &Path, rel: &str) -> PathBuf {
    root.join(rel)
}

fn folder(path: &Path) -> PathBuf {
    path.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// The static facts of one folder of solutions and project files.
pub(crate) fn static_facts(
    snapshot_root: &Path,
    dir: &str,
    solutions: &[&Solution],
    projects: &[&CsProject],
) -> ProjectFacts {
    let base = if dir.is_empty() {
        snapshot_root.to_path_buf()
    } else {
        snapshot_root.join(dir)
    };
    let mut facts = ProjectFacts {
        origin: FactOrigin::Static,
        configurations: vec!["Debug".into(), "Release".into()],
        ..ProjectFacts::default()
    };
    facts.group = match solutions {
        [] => None,
        [one] => Some(ProjectGroup {
            kind: GroupKind::Solution,
            name: stem(&one.path),
            file: abs(snapshot_root, &one.path),
        }),
        several => Some(ProjectGroup {
            kind: GroupKind::Solution,
            name: several
                .iter()
                .map(|s| stem(&s.path))
                .collect::<Vec<_>>()
                .join(" + "),
            file: base.clone(),
        }),
    };
    if solutions.len() > 1 {
        facts.metadata.push((
            "dotnet.solutions".into(),
            solutions
                .iter()
                .map(|s| file_name(&s.path))
                .collect::<Vec<_>>()
                .join(", "),
        ));
    }
    for project in projects {
        let file = abs(snapshot_root, &project.path);
        let dir = folder(&file);
        let kind = if project.kind == TargetKind::Test {
            SourceSetKind::Test
        } else {
            SourceSetKind::Main
        };
        push_set(&mut facts.source_sets, kind, dir.clone(), &project.name);
        push_set(
            &mut facts.source_sets,
            SourceSetKind::Generated,
            dir.join("obj"),
            &project.name,
        );
        facts.exclusions.push(dir.join("bin"));
        let references: Vec<PathBuf> = project
            .references
            .iter()
            .map(|r| abs(snapshot_root, r))
            .collect();
        for r in &references {
            facts.add_reference(ReferenceKind::Project, r.clone());
        }
        for framework in &project.frameworks {
            if facts.variants.len() < MAX_VARIANTS {
                facts.variants.push(Variant {
                    name: format!("{} {framework}", project.name),
                    target: Some(project.name.clone()),
                    references: references.clone(),
                    packages: Vec::new(),
                    defines: Vec::new(),
                });
            }
        }
        if let Some(v) = &project.lang_version {
            facts.metadata.push((lang_key(&project.name), v.clone()));
        }
        for u in &project.unresolved {
            facts.unresolved.push(format!("{}: {u}", project.name));
        }
    }
    for s in solutions {
        for u in &s.unresolved {
            facts
                .unresolved
                .push(format!("{}: {u}", file_name(&s.path)));
        }
    }
    if !facts.unresolved.is_empty() {
        facts.origin = FactOrigin::Partial;
    }
    facts
}

/// The metadata key of a project's `LangVersion`.
fn lang_key(project: &str) -> String {
    format!("csharp.version.{project}")
}

/// The number of a C# version as MSBuild writes it (`12.0`, `7.3`, `13`);
/// `None` for `preview`, `latest` and `default`, which depend on the SDK.
fn csharp(version: &str) -> Option<u32> {
    version.split('.').next()?.trim().parse().ok()
}

/// The C# version a target framework gets by default, as the .NET SDK
/// sets it.
fn default_csharp(framework: &str) -> Option<u32> {
    let f = framework.split('-').next()?.to_ascii_lowercase();
    if let Some(v) = f.strip_prefix("netstandard") {
        return Some(if v == "2.1" { 8 } else { 7 });
    }
    if let Some(v) = f.strip_prefix("netcoreapp") {
        return Some(if v.starts_with('3') { 8 } else { 7 });
    }
    let v = f.strip_prefix("net")?;
    match v.split_once('.') {
        // .NET 5 came with C# 9, and each release since with the next. A
        // framework of a later SDK than any known here is not guessed.
        Some((major, _)) => match major.parse::<u32>().ok()? {
            major @ 5..=11 => Some(major + 4),
            _ => None,
        },
        // .NET Framework: `net48`.
        None => Some(7),
    }
}

/// The C# version `file` is compiled as: what MSBuild evaluated, else the
/// project file's own, else its framework's default.
pub(crate) fn language_version(
    project: &ProjectDescriptor,
    file: &Path,
) -> Option<LanguageVersion> {
    if file.extension()? != "cs" {
        return None;
    }
    let facts = &project.model;
    let name = facts.target_of(file)?;
    if let Some(v) = facts.meta(&lang_key(name)) {
        let evaluated = matches!(facts.origin, FactOrigin::Evaluated(_));
        let number = csharp(v);
        return Some(LanguageVersion {
            number,
            text: number.map_or_else(|| format!("C# {v}"), |n| format!("C# {n}")),
            from: if evaluated {
                "MSBuild".into()
            } else {
                "LangVersion in the project file".into()
            },
        });
    }
    let of = |what: &str| {
        facts.unresolved.iter().any(|u| {
            u.strip_prefix(name)
                .is_some_and(|u| u.starts_with(": ") && u.contains(what))
        })
    };
    if of("LangVersion depends") {
        return None;
    }
    let (number, framework) = project
        .targets
        .iter()
        .filter(|t| t.name == name)
        .flat_map(|t| &t.frameworks)
        .filter_map(|f| Some((default_csharp(f)?, f)))
        .max_by_key(|(n, _)| *n)?;
    Some(LanguageVersion {
        number: Some(number),
        text: format!("C# {number}"),
        from: if of("Directory.Build.props can change") {
            format!("the default of {framework}, which Directory.Build.props can change")
        } else {
            format!("the default of {framework}")
        },
    })
}

fn push_set(sets: &mut Vec<SourceSet>, kind: SourceSetKind, path: PathBuf, target: &str) {
    if !sets.iter().any(|s| s.path == path) {
        sets.push(SourceSet {
            kind,
            path,
            target: Some(target.to_owned()),
        });
    }
}

fn file_name(rel: &str) -> String {
    rel.rsplit('/').next().unwrap_or(rel).to_owned()
}

fn stem(rel: &str) -> String {
    let file = file_name(rel);
    file.rsplit_once('.')
        .map_or(file.clone(), |(s, _)| s.to_owned())
}

/// The project files of a descriptor (absolute), from its targets.
fn project_files(project: &ProjectDescriptor) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = project
        .targets
        .iter()
        .filter(|t| t.kind != TargetKind::Solution)
        .filter_map(|t| t.package.as_deref())
        .filter(|p| !p.starts_with('/') && p.to_ascii_lowercase().ends_with(".csproj"))
        .map(|p| project.root.join(p))
        .collect();
    files.sort();
    files.dedup();
    files
}

/// What the person is told before the model is evaluated; `None` when
/// the folder has no project file.
pub(crate) fn consent(project: &ProjectDescriptor) -> Option<String> {
    let files = project_files(project);
    if files.is_empty() {
        return None;
    }
    Some(format!(
        "Sorite will ask MSBuild, through the SDK this folder selects (global.json), to evaluate \
         {} project file(s) in {}. Evaluation runs logic the project controls: its project \
         files, Directory.Build.* files and imported SDK and package props. No target runs, so \
         nothing is built, restored or downloaded, and no file is written.",
        files.len(),
        project.root.display()
    ))
}

fn msbuild(file: &Path, framework: Option<&str>) -> Invocation {
    let mut args = vec![
        "msbuild".to_owned(),
        file.to_string_lossy().into_owned(),
        "-nologo".to_owned(),
        "-nodeReuse:false".to_owned(),
        format!("-getProperty:{}", PROPERTIES.join(",")),
    ];
    args.extend(ITEMS.iter().map(|i| format!("-getItem:{i}")));
    if let Some(f) = framework {
        args.push(format!("-p:TargetFramework={f}"));
    }
    Invocation {
        program: "dotnet".into(),
        args,
        cwd: folder(file),
        env: dotnet_env(),
    }
}

fn base_label(rel: &Path) -> String {
    format!("msbuild {}", rel.display())
}

fn framework_label(rel: &Path, framework: &str) -> String {
    format!("msbuild {} {framework}", rel.display())
}

/// The plan, given the outputs so far: `dotnet --version`, one evaluation
/// per project file, then one per target framework of each multi-targeted
/// project (known once its first evaluation answered).
fn plan(project: &ProjectDescriptor, done: &[EvaluationOutput]) -> Vec<EvaluationStep> {
    let files = project_files(project);
    let mut steps = vec![EvaluationStep {
        invocation: Invocation {
            program: "dotnet".into(),
            args: vec!["--version".into()],
            cwd: project.root.clone(),
            env: dotnet_env(),
        },
        label: "dotnet --version".into(),
    }];
    for file in &files {
        let rel = file.strip_prefix(&project.root).unwrap_or(file);
        steps.push(EvaluationStep {
            invocation: msbuild(file, None),
            label: base_label(rel),
        });
    }
    for file in &files {
        let rel = file.strip_prefix(&project.root).unwrap_or(file);
        let label = base_label(rel);
        let Some(json) = done
            .iter()
            .find(|o| o.label == label && o.success)
            .and_then(|o| serde_json::from_str::<Value>(&o.stdout).ok())
        else {
            continue;
        };
        if let Some(frameworks) = multi_targets(&json) {
            for f in frameworks {
                steps.push(EvaluationStep {
                    invocation: msbuild(file, Some(&f)),
                    label: framework_label(rel, &f),
                });
            }
        }
    }
    steps.truncate(MAX_EVALUATION_STEPS);
    steps
}

pub(crate) fn next_step(
    project: &ProjectDescriptor,
    done: &[EvaluationOutput],
) -> Option<EvaluationStep> {
    plan(project, done).into_iter().nth(done.len())
}

fn property<'a>(json: &'a Value, name: &str) -> Option<&'a str> {
    json["Properties"][name]
        .as_str()
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

fn split(value: &str) -> Vec<String> {
    value
        .split(';')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The frameworks of a multi-targeted project (`TargetFrameworks` set,
/// no single `TargetFramework`).
fn multi_targets(json: &Value) -> Option<Vec<String>> {
    if property(json, "TargetFramework").is_some() {
        return None;
    }
    property(json, "TargetFrameworks")
        .map(split)
        .filter(|f| !f.is_empty())
}

fn items<'a>(json: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    json["Items"][name].as_array().into_iter().flatten()
}

fn yes(json: &Value, name: &str) -> bool {
    property(json, name).is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

fn first_line(lines: &[String]) -> &str {
    lines
        .iter()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("no message")
}

/// A path MSBuild printed, against the project folder; Windows
/// separators are accepted on every platform.
fn msbuild_path(dir: &Path, value: &str) -> PathBuf {
    let value = value.trim();
    let path = Path::new(value);
    if path.is_absolute() {
        return ide_language_api::project_model::normalize(path);
    }
    let mut out = dir.to_path_buf();
    for part in value.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(p),
        }
    }
    out
}

/// One framework's resolved facts from an evaluation's JSON.
fn variant(dir: &Path, name: &str, framework: &str, json: &Value) -> Variant {
    let mut references: Vec<PathBuf> = items(json, "ProjectReference")
        .filter_map(|i| {
            i["FullPath"]
                .as_str()
                .or_else(|| i["Identity"].as_str())
                .map(|p| msbuild_path(dir, p))
        })
        .collect();
    references.sort();
    references.dedup();
    let central: BTreeMap<String, String> = items(json, "PackageVersion")
        .filter_map(|i| {
            Some((
                i["Identity"].as_str()?.to_ascii_lowercase(),
                i["Version"].as_str()?.to_owned(),
            ))
        })
        .collect();
    let mut packages: Vec<String> = items(json, "PackageReference")
        .filter_map(|i| {
            let id = i["Identity"].as_str()?;
            let version = i["Version"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    i["VersionOverride"]
                        .as_str()
                        .filter(|v| !v.is_empty())
                        .map(str::to_owned)
                })
                .or_else(|| central.get(&id.to_ascii_lowercase()).cloned());
            Some(match version {
                Some(v) => format!("{id}@{v}"),
                None => id.to_owned(),
            })
        })
        .collect();
    packages.sort();
    packages.dedup();
    Variant {
        name: format!("{name} {framework}"),
        target: Some(name.to_owned()),
        references,
        packages,
        defines: property(json, "DefineConstants")
            .map(split)
            .unwrap_or_default(),
    }
}

/// The evaluated model from every output.
pub(crate) fn read_evaluation(
    project: &ProjectDescriptor,
    outputs: &[EvaluationOutput],
) -> Result<EvaluatedModel, String> {
    let version = outputs
        .first()
        .filter(|o| o.label == "dotnet --version")
        .ok_or("the evaluation did not start with `dotnet --version`")?;
    if !version.success {
        return Err(format!(
            "dotnet could not start ({}): {}",
            version.status,
            first_line(&version.stderr_tail)
        ));
    }
    let files = project_files(project);
    let mut facts = ProjectFacts {
        group: project.model.group.clone(),
        configurations: vec!["Debug".into(), "Release".into()],
        origin: FactOrigin::Evaluated(Evaluation {
            tool: "MSBuild (dotnet)".into(),
            version: Some(version.stdout.trim().to_owned()).filter(|v| !v.is_empty()),
            command: COMMAND.into(),
        }),
        ..ProjectFacts::default()
    };
    facts.metadata.extend(
        project
            .model
            .metadata
            .iter()
            .filter(|(k, _)| k == "dotnet.solutions")
            .cloned(),
    );
    let mut inputs: Vec<PathBuf> = vec![project.root.join("global.json")];
    if let Some(group) = &project.model.group
        && group.file.is_file()
    {
        inputs.push(group.file.clone());
    }
    let parsed = |label: &str| -> Result<Value, String> {
        let output = outputs
            .iter()
            .find(|o| o.label == label)
            .ok_or_else(|| "not evaluated: too many projects for one evaluation".to_owned())?;
        if !output.success {
            return Err(format!(
                "MSBuild could not evaluate it ({}): {}",
                output.status,
                first_line(&output.stderr_tail)
                    .trim_start_matches(|c: char| c != ':')
                    .trim_start_matches(':')
                    .trim()
            ));
        }
        serde_json::from_str(&output.stdout)
            .map_err(|e| format!("MSBuild printed something that is not its JSON: {e}"))
    };
    let mut evaluated = 0usize;
    let mut sdk = None;
    let mut central = false;
    for file in &files {
        let rel = file.strip_prefix(&project.root).unwrap_or(file);
        let dir = folder(file);
        inputs.push(file.clone());
        let name_of_file = file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let json = match parsed(&base_label(rel)) {
            Ok(json) => json,
            Err(why) => {
                facts.unresolved.push(format!("{}: {why}", rel.display()));
                continue;
            }
        };
        evaluated += 1;
        let name = property(&json, "AssemblyName")
            .map(str::to_owned)
            .unwrap_or(name_of_file);
        for p in [
            "DirectoryBuildPropsPath",
            "DirectoryBuildTargetsPath",
            "DirectoryPackagesPropsPath",
        ] {
            if let Some(path) = property(&json, p) {
                inputs.push(msbuild_path(&dir, path));
            }
        }
        sdk = sdk.or_else(|| property(&json, "NETCoreSdkVersion").map(str::to_owned));
        central |= yes(&json, "ManagePackageVersionsCentrally");
        let kind = if yes(&json, "IsTestProject") {
            SourceSetKind::Test
        } else {
            SourceSetKind::Main
        };
        push_set(&mut facts.source_sets, kind, dir.clone(), &name);
        let obj = property(&json, "BaseIntermediateOutputPath").unwrap_or("obj");
        push_set(
            &mut facts.source_sets,
            SourceSetKind::Generated,
            msbuild_path(&dir, obj),
            &name,
        );
        if let Some(generated) = property(&json, "CompilerGeneratedFilesOutputPath") {
            push_set(
                &mut facts.source_sets,
                SourceSetKind::Generated,
                msbuild_path(&dir, generated),
                &name,
            );
        }
        facts.exclusions.push(msbuild_path(
            &dir,
            property(&json, "BaseOutputPath").unwrap_or("bin"),
        ));
        let mut variants = Vec::new();
        // The newest of the frameworks': their code may share files.
        let mut lang = property(&json, "LangVersion").map(str::to_owned);
        match multi_targets(&json) {
            Some(frameworks) => {
                for f in frameworks {
                    match parsed(&framework_label(rel, &f)) {
                        Ok(per) => {
                            variants.push(variant(&dir, &name, &f, &per));
                            let of = property(&per, "LangVersion");
                            if of.and_then(csharp) > lang.as_deref().and_then(csharp) {
                                lang = of.map(str::to_owned);
                            }
                        }
                        Err(why) => facts
                            .unresolved
                            .push(format!("{} ({f}): {why}", rel.display())),
                    }
                }
            }
            None => {
                let f = property(&json, "TargetFramework").unwrap_or("default");
                variants.push(variant(&dir, &name, f, &json));
            }
        }
        if let Some(v) = lang {
            facts.metadata.push((lang_key(&name), v));
        }
        for v in variants {
            for r in &v.references {
                facts.add_reference(ReferenceKind::Project, r.clone());
            }
            if facts.variants.len() < MAX_VARIANTS {
                facts.variants.push(v);
            }
        }
    }
    if evaluated == 0 && !files.is_empty() {
        return Err(facts
            .unresolved
            .first()
            .cloned()
            .unwrap_or_else(|| "no project could be evaluated".into()));
    }
    if let Some(sdk) = sdk {
        facts.metadata.push(("dotnet.sdk".into(), sdk));
    }
    if central {
        facts
            .metadata
            .push(("dotnet.central-packages".into(), "true".into()));
    }
    let mut seen = BTreeSet::new();
    inputs.retain(|p| seen.insert(p.clone()));
    Ok(EvaluatedModel { facts, inputs })
}

#[cfg(test)]
#[path = "project_facts_tests.rs"]
mod tests;
