//! C and C++ facts for the logical project model (P4-009, ADR 0103/0104).
//!
//! **Static** facts come from what discovery already read: the CMake or
//! Meson project as the group, CMake presets as configurations, the
//! listfile folder of each declared target as its source set (tests
//! marked), and build folders excluded. Listfiles are never evaluated, so a
//! target declared in a condition or named by a variable leaves the facts
//! partial.
//!
//! **Evaluated** facts come from configuring the project into a private
//! build folder outside the workspace, only when the person evaluates the
//! model in a trusted folder: CMake writes its File API codemodel there
//! (configurations, targets, their source folders, include folders,
//! defines and dependencies, and every listfile the configure read), and
//! for Meson `meson setup` then `meson introspect`. Configuring runs the
//! project's build scripts; nothing is built and the project's own build
//! folders are not touched.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ide_language_api::prelude::{Invocation, ProjectDescriptor};
use ide_language_api::project_model::{
    EvaluatedModel, Evaluation, EvaluationOutput, EvaluationStep, FactOrigin, GroupKind,
    MAX_EVALUATION_INPUTS, MAX_VARIANTS, ProjectFacts, ProjectGroup, REPORTED_TOOLCHAIN,
    ReferenceKind, SourceSet, SourceSetKind, Variant, normalize,
};
use serde_json::Value;

use crate::model::{CmakeProject, MesonProject, Presets};
use crate::providers::cxx_for;

/// Build folders inside a project, excluded from its sources.
const BUILD_FOLDERS: &[&str] = &[
    "build",
    "out",
    "builddir",
    ".cache",
    "cmake-build-debug",
    "cmake-build-release",
];
/// Defines kept per evaluated target.
const MAX_DEFINES: usize = 64;
/// Source folders kept per evaluated target.
const MAX_TARGET_FOLDERS: usize = 32;
/// Largest File API reply file read.
const MAX_REPLY: u64 = 16 * 1024 * 1024;

/// The build system a project was found by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Cmake,
    Meson,
    Other,
}

fn push_set(sets: &mut Vec<SourceSet>, kind: SourceSetKind, path: PathBuf, target: Option<&str>) {
    if !sets
        .iter()
        .any(|s| s.path == path && s.target.as_deref() == target)
    {
        sets.push(SourceSet {
            kind,
            path,
            target: target.map(str::to_owned),
        });
    }
}

fn base_facts(root: &Path) -> ProjectFacts {
    ProjectFacts {
        exclusions: BUILD_FOLDERS.iter().map(|b| root.join(b)).collect(),
        ..ProjectFacts::default()
    }
}

/// Static facts of a CMake project from its listfiles and presets.
pub(crate) fn cmake_facts(
    root: &Path,
    listfiles: &CmakeProject,
    presets: Option<&Presets>,
) -> ProjectFacts {
    let mut facts = base_facts(root);
    facts.group = Some(ProjectGroup {
        kind: GroupKind::CMakeProject,
        name: listfiles.name.clone().unwrap_or_else(|| dir_name(root)),
        file: root.join("CMakeLists.txt"),
    });
    if let Some(p) = presets {
        facts.configurations = p.configure.iter().map(|(n, _, _)| n.clone()).collect();
        if !p.configure.is_empty() {
            facts.exclusions.push(root.join("out"));
        }
    }
    // Without presets, Sorite's own CMake tasks configure one build folder
    // per built-in configuration (`build`, `build-release`, `build-asan`).
    if facts.configurations.is_empty() {
        facts.configurations = crate::providers::CONFIGURATIONS
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .collect();
    }
    for t in &listfiles.targets {
        let test = listfiles.tests.iter().any(|n| n == &t.name) || !t.frameworks.is_empty();
        let dir = if t.dir.is_empty() {
            root.to_path_buf()
        } else {
            normalize(&root.join(&t.dir))
        };
        let kind = if test && t.kind == crate::model::CmakeKind::Executable {
            SourceSetKind::Test
        } else {
            SourceSetKind::Main
        };
        push_set(&mut facts.source_sets, kind, dir, Some(&t.name));
        if t.conditional {
            facts
                .unresolved
                .push(format!("target {} is declared in a condition", t.name));
        }
    }
    facts
        .unresolved
        .extend(listfiles.unresolved.iter().cloned());
    if !facts.unresolved.is_empty() {
        facts.origin = FactOrigin::Partial;
    }
    facts.exclusions.dedup();
    facts
}

/// Static facts of a Meson project from its build files.
pub(crate) fn meson_facts(root: &Path, files: &MesonProject) -> ProjectFacts {
    let mut facts = base_facts(root);
    facts.group = Some(ProjectGroup {
        kind: GroupKind::MesonProject,
        name: files.name.clone().unwrap_or_else(|| dir_name(root)),
        file: root.join("meson.build"),
    });
    facts.unresolved.extend(files.unresolved.iter().cloned());
    if !facts.unresolved.is_empty() {
        facts.origin = FactOrigin::Partial;
    }
    facts
}

/// Static facts of a Makefile, compile-database or loose-source project.
pub(crate) fn other_facts(root: &Path) -> ProjectFacts {
    base_facts(root)
}

fn dir_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "(root)".into())
}

fn kind_of(project: &ProjectDescriptor) -> Kind {
    match project.model.group.as_ref().map(|g| g.kind) {
        Some(GroupKind::CMakeProject) => Kind::Cmake,
        Some(GroupKind::MesonProject) => Kind::Meson,
        _ => Kind::Other,
    }
}

/// The private build folder an evaluation configures into (outside the
/// workspace, one per project root).
pub(crate) fn private_build(project: &ProjectDescriptor) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    project.root.hash(&mut h);
    ide_language_api::support::private_temp_dir()
        .join(format!("sorite-cpp-model-{:016x}", h.finish()))
}

pub(crate) fn consent(project: &ProjectDescriptor) -> Option<String> {
    let tool = match kind_of(project) {
        Kind::Cmake => "CMake (configure only)",
        Kind::Meson => "Meson (`meson setup`, then `meson introspect`)",
        Kind::Other => return None,
    };
    Some(format!(
        "Sorite will run {tool} for {} into a private build folder ({}). Configuring runs the \
         project's build scripts, which the project controls. Nothing is built, and the \
         project's own build folders are not touched.",
        project.root.display(),
        private_build(project).display()
    ))
}

pub(crate) fn next_step(
    project: &ProjectDescriptor,
    done: &[EvaluationOutput],
) -> Result<Option<EvaluationStep>, String> {
    let build = private_build(project);
    let build_arg = build.to_string_lossy().into_owned();
    let root_arg = project.root.to_string_lossy().into_owned();
    // The compiler chosen for the project, as its tasks use it. MSVC needs a
    // whole environment that only the tasks set up.
    let compiler = project
        .toolchain
        .as_deref()
        .filter(|c| !crate::msvc::is_cl(c));
    let mut env = std::collections::BTreeMap::new();
    let (program, args, label) = match (kind_of(project), done.len()) {
        (Kind::Cmake, 0) => {
            // Ask for the codemodel and the list of files the configure
            // read (CMake 3.14+ writes the replies at configure time).
            let query = build.join(".cmake").join("api").join("v1").join("query");
            std::fs::create_dir_all(&query).map_err(|e| format!("{}: {e}", query.display()))?;
            for name in ["codemodel-v2", "cmakeFiles-v1", "toolchains-v1"] {
                std::fs::write(query.join(name), b"")
                    .map_err(|e| format!("{}: {e}", query.display()))?;
            }
            let mut args = Vec::new();
            // A preset only when the first configuration is one (without
            // presets the configurations are Sorite's build folders).
            let presets = crate::model::read_presets(&project.root).ok().flatten();
            if let Some(preset) = project.model.configurations.first().filter(|name| {
                presets
                    .as_ref()
                    .is_some_and(|p| p.configure.iter().any(|(n, _, _)| n == *name))
            }) {
                args.extend(["--preset".to_owned(), preset.clone()]);
            }
            args.extend([
                "-S".to_owned(),
                root_arg,
                "-B".to_owned(),
                build_arg,
                "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON".to_owned(),
            ]);
            if let Some(c) = compiler {
                let value = |p: &Path| p.to_string_lossy().replace('\\', "/");
                args.push(format!("-DCMAKE_C_COMPILER={}", value(c)));
                args.push(format!("-DCMAKE_CXX_COMPILER={}", value(&cxx_for(c))));
            }
            ("cmake", args, "cmake (configure)")
        }
        (Kind::Meson, 0) => {
            let mut args = vec!["setup".to_owned()];
            if build.join("meson-info").is_dir() {
                args.push("--reconfigure".to_owned());
            }
            args.extend([build_arg, root_arg]);
            if let Some(c) = compiler {
                env.insert("CC".into(), c.to_string_lossy().into_owned());
                env.insert("CXX".into(), cxx_for(c).to_string_lossy().into_owned());
            }
            ("meson", args, "meson setup")
        }
        (Kind::Meson, 1) if done[0].success => (
            "meson",
            vec![
                "introspect".to_owned(),
                "--targets".to_owned(),
                "--buildsystem-files".to_owned(),
                "--projectinfo".to_owned(),
                build_arg,
            ],
            "meson introspect",
        ),
        _ => return Ok(None),
    };
    Ok(Some(EvaluationStep {
        invocation: Invocation {
            program: PathBuf::from(program),
            args,
            cwd: project.root.clone(),
            env,
        },
        label: label.to_owned(),
    }))
}

fn failure(output: &EvaluationOutput) -> String {
    let message = output
        .stderr_tail
        .iter()
        .rev()
        .map(String::as_str)
        .chain(output.stdout.lines().rev())
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("no message");
    format!("{} failed ({}): {message}", output.label, output.status)
}

pub(crate) fn read_evaluation(
    project: &ProjectDescriptor,
    outputs: &[EvaluationOutput],
) -> Result<EvaluatedModel, String> {
    let build = private_build(project);
    let mut result = if let Some(bad) = outputs.iter().find(|o| !o.success) {
        Err(failure(bad))
    } else {
        match kind_of(project) {
            Kind::Cmake => read_cmake_reply(project, &build),
            Kind::Meson => match outputs.get(1) {
                Some(out) => read_meson_introspection(project, &out.stdout),
                None => Err("meson introspect did not run".into()),
            },
            Kind::Other => Err("this project's build system cannot be evaluated".into()),
        }
    };
    if let Ok(model) = &mut result
        && let Some(compiler) = used_compiler(project, &build)
    {
        model
            .facts
            .metadata
            .push((REPORTED_TOOLCHAIN.into(), compiler));
    }
    // The private build folder is not kept: the next evaluation configures
    // afresh, and nothing accumulates in the temporary folder.
    let _ = std::fs::remove_dir_all(&build);
    result
}

/// The compiler the build tool says it used: the chosen one when its C or
/// C++ program is among them.
fn used_compiler(project: &ProjectDescriptor, build: &Path) -> Option<String> {
    let used: Vec<PathBuf> = match kind_of(project) {
        Kind::Meson => crate::model::meson_compilers(build),
        // CMake 3.20 or later.
        _ => {
            let reply = build.join(".cmake").join("api").join("v1").join("reply");
            let file = std::fs::read_dir(&reply)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .find(|p| {
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                    name.starts_with("toolchains-v1") && name.ends_with(".json")
                })?;
            let json = read_json(&file).ok()?;
            let toolchains = json.get("toolchains")?.as_array()?;
            toolchains
                .iter()
                .filter_map(|t| t.pointer("/compiler/path")?.as_str())
                .map(PathBuf::from)
                .collect()
        }
    };
    let chosen = project
        .toolchain
        .as_ref()
        .filter(|c| used.contains(c) || used.contains(&cxx_for(c)));
    Some(chosen.or(used.first())?.to_string_lossy().into_owned())
}

fn read_json(path: &Path) -> Result<Value, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_REPLY {
        return Err(format!("{} is too large", path.display()));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// A reply file name, never a path that leaves the reply folder.
fn reply_file(reply: &Path, name: &str) -> Result<PathBuf, String> {
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        Err(format!("unexpected File API file name `{name}`"))
    } else {
        Ok(reply.join(name))
    }
}

fn absolute(base: &Path, p: &str) -> PathBuf {
    let path = Path::new(p);
    normalize(&if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    })
}

/// Read the File API replies a configure wrote into `build`.
pub(crate) fn read_cmake_reply(
    project: &ProjectDescriptor,
    build: &Path,
) -> Result<EvaluatedModel, String> {
    let reply = build.join(".cmake").join("api").join("v1").join("reply");
    let mut indexes: Vec<PathBuf> = std::fs::read_dir(&reply)
        .map_err(|_| "CMake wrote no File API reply (CMake 3.14 or newer is needed)".to_owned())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("index-") && n.ends_with(".json"))
        })
        .collect();
    indexes.sort();
    let index = read_json(&indexes.pop().ok_or("CMake wrote no File API index")?)?;
    let object = |kind: &str| {
        index
            .get("objects")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|o| o.get("kind").and_then(Value::as_str) == Some(kind))
            .and_then(|o| o.get("jsonFile").and_then(Value::as_str))
            .map(str::to_owned)
    };
    let version = index
        .pointer("/cmake/version/string")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let model = read_json(&reply_file(
        &reply,
        &object("codemodel").ok_or("the File API reply has no codemodel")?,
    )?)?;
    let source_root = model
        .pointer("/paths/source")
        .and_then(Value::as_str)
        .map_or_else(|| project.root.clone(), PathBuf::from);
    let build_root = model
        .pointer("/paths/build")
        .and_then(Value::as_str)
        .map_or_else(|| build.to_path_buf(), PathBuf::from);

    let mut facts = project.model.clone();
    facts
        .unresolved
        .retain(|u| !u.contains("declared in a condition"));
    facts.source_sets.retain(|s| s.target.is_none());
    let configurations: Vec<&Value> = model
        .get("configurations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .collect();
    let names: Vec<String> = configurations
        .iter()
        .filter_map(|c| c.get("name").and_then(Value::as_str))
        .map(|n| {
            if n.is_empty() {
                "(default)".to_owned()
            } else {
                n.to_owned()
            }
        })
        .collect();
    if facts.configurations.is_empty() {
        facts.configurations = names.clone();
    }
    let chosen = configurations
        .first()
        .ok_or("the codemodel has no configuration")?;
    // Each target: its folder and the folders of its sources, includes,
    // defines and the folders of the targets it depends on.
    let mut targets: Vec<(String, String, PathBuf)> = Vec::new(); // id, name, dir
    let mut details = Vec::new();
    for t in chosen
        .get("targets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(crate::model::MAX_TARGETS)
    {
        let Some(file) = t.get("jsonFile").and_then(Value::as_str) else {
            continue;
        };
        let Ok(detail) = read_json(&reply_file(&reply, file)?) else {
            continue;
        };
        let id = t
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let name = detail
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let dir = detail
            .pointer("/paths/source")
            .and_then(Value::as_str)
            .map_or_else(|| source_root.clone(), |p| absolute(&source_root, p));
        targets.push((id, name, dir));
        details.push(detail);
    }
    for ((_, name, dir), detail) in targets.iter().zip(&details) {
        let kind = detail
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if kind == "UTILITY" {
            continue;
        }
        let was_test = project
            .model
            .source_sets
            .iter()
            .any(|s| s.target.as_deref() == Some(name) && s.kind == SourceSetKind::Test);
        let main = if was_test {
            SourceSetKind::Test
        } else {
            SourceSetKind::Main
        };
        push_set(&mut facts.source_sets, main, dir.clone(), Some(name));
        let mut folders = BTreeSet::new();
        for s in detail
            .get("sources")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(path) = s.get("path").and_then(Value::as_str) else {
                continue;
            };
            let path = absolute(&source_root, path);
            let Some(folder) = path.parent() else {
                continue;
            };
            if s.get("isGenerated").and_then(Value::as_bool) == Some(true)
                || folder.starts_with(&build_root)
            {
                if folders.len() < MAX_TARGET_FOLDERS
                    && folders.insert((true, folder.to_path_buf()))
                {
                    push_set(
                        &mut facts.source_sets,
                        SourceSetKind::Generated,
                        folder.to_path_buf(),
                        Some(name),
                    );
                }
            } else if folder.starts_with(&project.root)
                && folder != dir
                && folders.len() < MAX_TARGET_FOLDERS
                && folders.insert((false, folder.to_path_buf()))
            {
                push_set(
                    &mut facts.source_sets,
                    main,
                    folder.to_path_buf(),
                    Some(name),
                );
            }
        }
        let mut defines = Vec::new();
        let mut includes = BTreeSet::new();
        for g in detail
            .get("compileGroups")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            for d in g
                .get("defines")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(d) = d.get("define").and_then(Value::as_str)
                    && defines.len() < MAX_DEFINES
                    && !defines.iter().any(|x| x == d)
                {
                    defines.push(d.to_owned());
                }
            }
            for i in g
                .get("includes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(p) = i.get("path").and_then(Value::as_str) {
                    includes.insert(absolute(&source_root, p));
                }
            }
            if let Some(std) = g
                .pointer("/languageStandard/standard")
                .and_then(Value::as_str)
            {
                let lang = g.get("language").and_then(Value::as_str).unwrap_or("");
                let entry = format!("std={lang}{std}");
                if !defines.contains(&entry) && defines.len() < MAX_DEFINES {
                    defines.push(entry);
                }
            }
        }
        let mut references = Vec::new();
        for d in detail
            .get("dependencies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(id) = d.get("id").and_then(Value::as_str) else {
                continue;
            };
            if let Some((_, _, dep_dir)) = targets.iter().find(|(i, _, _)| i == id)
                && dep_dir != dir
                && !references.contains(dep_dir)
            {
                references.push(dep_dir.clone());
            }
        }
        for r in &references {
            facts.add_reference(ReferenceKind::Build, r.clone());
        }
        let outside: usize = includes
            .iter()
            .filter(|i| !i.starts_with(&project.root))
            .count();
        if facts.variants.len() < MAX_VARIANTS {
            facts.variants.retain(|v| v.target.as_deref() != Some(name));
            facts.variants.push(Variant {
                name: names.first().cloned().unwrap_or_default(),
                target: Some(name.clone()),
                references,
                packages: Vec::new(),
                defines,
            });
            facts.metadata.push((
                format!("cmake.includes.{name}"),
                format!("{} ({} outside the project)", includes.len(), outside),
            ));
        }
    }
    // What the configure read: the files whose change makes this stale.
    let mut inputs = vec![project.root.join("CMakeLists.txt")];
    for p in ["CMakePresets.json", "CMakeUserPresets.json"] {
        let file = project.root.join(p);
        if file.is_file() {
            inputs.push(file);
        }
    }
    if let Some(file) = object("cmakeFiles")
        && let Ok(files) = read_json(&reply_file(&reply, &file)?)
    {
        for f in files
            .get("inputs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let external = f.get("isExternal").and_then(Value::as_bool) == Some(true)
                || f.get("isCMake").and_then(Value::as_bool) == Some(true)
                || f.get("isGenerated").and_then(Value::as_bool) == Some(true);
            if let Some(path) = f.get("path").and_then(Value::as_str)
                && !external
            {
                let path = absolute(&source_root, path);
                if path.starts_with(&project.root) && !inputs.contains(&path) {
                    inputs.push(path);
                }
            }
        }
    }
    inputs.truncate(MAX_EVALUATION_INPUTS);
    facts.origin = FactOrigin::Evaluated(Evaluation {
        tool: "CMake".into(),
        version,
        command: "cmake -S <project> -B <private build>".into(),
    });
    Ok(EvaluatedModel { facts, inputs })
}

/// Read `meson introspect --targets --buildsystem-files --projectinfo`.
pub(crate) fn read_meson_introspection(
    project: &ProjectDescriptor,
    stdout: &str,
) -> Result<EvaluatedModel, String> {
    let json: Value =
        serde_json::from_str(stdout.trim()).map_err(|e| format!("meson introspect: {e}"))?;
    let mut facts = project.model.clone();
    let version = json
        .pointer("/projectinfo/version")
        .and_then(Value::as_str)
        .map(str::to_owned);
    for t in json
        .get("targets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(crate::model::MAX_TARGETS)
    {
        let name = t
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let defined = t
            .get("defined_in")
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| project.root.clone());
        push_set(
            &mut facts.source_sets,
            SourceSetKind::Main,
            normalize(&defined),
            Some(&name),
        );
        let mut defines = Vec::new();
        for s in t
            .get("target_sources")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            for p in s
                .get("parameters")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if let Some(d) = p.strip_prefix("-D").or_else(|| p.strip_prefix("/D"))
                    && defines.len() < MAX_DEFINES
                    && !defines.iter().any(|x| x == d)
                {
                    defines.push(d.to_owned());
                }
                if let Some(std) = p.strip_prefix("-std=")
                    && defines.len() < MAX_DEFINES
                {
                    let entry = format!("std={std}");
                    if !defines.contains(&entry) {
                        defines.push(entry);
                    }
                }
            }
        }
        if facts.variants.len() < MAX_VARIANTS {
            facts.variants.push(Variant {
                name: "default".into(),
                target: Some(name),
                references: Vec::new(),
                packages: Vec::new(),
                defines,
            });
        }
    }
    let mut inputs = vec![project.root.join("meson.build")];
    for f in json
        .get("buildsystem_files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let path = normalize(Path::new(f));
        if path.starts_with(&project.root) && !inputs.contains(&path) {
            inputs.push(path);
        }
    }
    inputs.truncate(MAX_EVALUATION_INPUTS);
    facts.unresolved.clear();
    facts.origin = FactOrigin::Evaluated(Evaluation {
        tool: "Meson".into(),
        version,
        command: "meson setup <private build>; meson introspect".into(),
    });
    Ok(EvaluatedModel { facts, inputs })
}

#[cfg(test)]
#[path = "project_facts_tests.rs"]
mod tests;
