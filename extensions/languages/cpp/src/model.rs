//! What C and C++ build files say, read as text and never evaluated:
//! CMake listfiles (commands and their literal arguments), the CMake File
//! API codemodel a configure wrote, `CMakePresets.json`, Meson build files
//! and the introspection files `meson setup` wrote, explicit Makefile
//! targets and `compile_commands.json`.
//!
//! Static reading never guesses: a target name built from a variable, or
//! declared inside a condition, is reported as such. Exact facts (artifact
//! paths, include folders, defines) come only from files the build system
//! itself wrote.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::read_small;

/// Most commands read from one listfile.
const MAX_COMMANDS: usize = 20_000;
/// Most targets kept per project.
pub(crate) const MAX_TARGETS: usize = 512;
/// Largest File API or introspection reply read.
const MAX_REPLY_BYTES: u64 = 16 * 1024 * 1024;

// ---- CMake listfiles -------------------------------------------------------------

/// One command invocation: lower-cased name, unquoted arguments, line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Command {
    pub name: String,
    pub args: Vec<String>,
    pub line: u32,
}

/// Split a CMake listfile into commands. Comments (`#`, `#[[ ]]`),
/// quoted arguments and bracket arguments are understood; variable
/// references stay as written.
pub(crate) fn cmake_commands(text: &str) -> Vec<Command> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut line = 1u32;
    let mut out = Vec::new();
    let bracket_len = |chars: &[char], at: usize| -> Option<usize> {
        // `[` `=`* `[` -> number of `=`.
        if chars.get(at) != Some(&'[') {
            return None;
        }
        let mut j = at + 1;
        while chars.get(j) == Some(&'=') {
            j += 1;
        }
        (chars.get(j) == Some(&'[')).then_some(j - at - 1)
    };
    let skip_bracket = |chars: &[char], at: usize, eq: usize, line: &mut u32| -> (usize, String) {
        let mut j = at + eq + 2;
        let start = j;
        while j < chars.len() {
            if chars[j] == ']'
                && chars[j + 1..].iter().take(eq).all(|c| *c == '=')
                && chars.get(j + 1 + eq) == Some(&']')
            {
                let body: String = chars[start..j].iter().collect();
                return (j + eq + 2, body);
            }
            if chars[j] == '\n' {
                *line += 1;
            }
            j += 1;
        }
        (chars.len(), chars[start..].iter().collect())
    };
    while i < chars.len() && out.len() < MAX_COMMANDS {
        let c = chars[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c == '#' {
            if let Some(eq) = bracket_len(&chars, i + 1) {
                i = skip_bracket(&chars, i + 1, eq, &mut line).0;
            } else {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let name: String = chars[start..i].iter().collect::<String>().to_lowercase();
            let at_line = line;
            while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
                i += 1;
            }
            if chars.get(i) != Some(&'(') {
                continue;
            }
            i += 1;
            let mut args = Vec::new();
            let mut depth = 0usize;
            let mut current = String::new();
            let mut has = false;
            while i < chars.len() {
                let c = chars[i];
                match c {
                    '\n' | ' ' | '\t' | '\r' => {
                        if c == '\n' {
                            line += 1;
                        }
                        if has {
                            args.push(std::mem::take(&mut current));
                            has = false;
                        }
                        i += 1;
                    }
                    '"' => {
                        i += 1;
                        while i < chars.len() && chars[i] != '"' {
                            if chars[i] == '\\' && i + 1 < chars.len() {
                                i += 1;
                                current.push(match chars[i] {
                                    'n' => '\n',
                                    't' => '\t',
                                    other => other,
                                });
                            } else {
                                if chars[i] == '\n' {
                                    line += 1;
                                }
                                current.push(chars[i]);
                            }
                            i += 1;
                        }
                        i += 1;
                        has = true;
                    }
                    '[' if !has && bracket_len(&chars, i).is_some() => {
                        let eq = bracket_len(&chars, i).unwrap_or(0);
                        let (next, body) = skip_bracket(&chars, i, eq, &mut line);
                        i = next;
                        current.push_str(&body);
                        has = true;
                    }
                    '#' => {
                        if has {
                            args.push(std::mem::take(&mut current));
                            has = false;
                        }
                        if let Some(eq) = bracket_len(&chars, i + 1) {
                            i = skip_bracket(&chars, i + 1, eq, &mut line).0;
                        } else {
                            while i < chars.len() && chars[i] != '\n' {
                                i += 1;
                            }
                        }
                    }
                    '(' => {
                        depth += 1;
                        current.push(c);
                        has = true;
                        i += 1;
                    }
                    ')' if depth == 0 => {
                        i += 1;
                        break;
                    }
                    ')' => {
                        depth -= 1;
                        current.push(c);
                        i += 1;
                    }
                    _ => {
                        current.push(c);
                        has = true;
                        i += 1;
                    }
                }
            }
            if has {
                args.push(current);
            }
            out.push(Command {
                name,
                args,
                line: at_line,
            });
        } else {
            i += 1;
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CmakeKind {
    Executable,
    Library,
}

/// A target a listfile declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CmakeTarget {
    pub name: String,
    pub kind: CmakeKind,
    /// Listfile folder relative to the project root (`""` for the root).
    pub dir: String,
    pub sources: Vec<String>,
    /// Test frameworks it links or registers with (GoogleTest, Catch2).
    pub frameworks: Vec<String>,
    /// Declared inside `if()`: whether it exists depends on evaluation.
    pub conditional: bool,
}

/// What a CMake project's listfiles say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CmakeProject {
    pub name: Option<String>,
    pub languages: Vec<String>,
    pub targets: Vec<CmakeTarget>,
    /// `add_test` names and the targets `*_discover_tests` registers.
    pub tests: Vec<String>,
    pub testing: bool,
    /// Listfile folders read, relative to the root.
    pub dirs: Vec<String>,
    pub unresolved: Vec<String>,
}

const LINK_FRAMEWORKS: &[(&str, &str)] = &[
    ("gtest", "GoogleTest"),
    ("gmock", "GoogleTest"),
    ("catch2", "Catch2"),
    ("doctest", "doctest"),
    ("boost::unit_test", "Boost.Test"),
];

/// The compilers a Meson build folder was set up with, as Meson names them
/// (`meson-info/intro-compilers.json`; the last part when a launcher such
/// as ccache comes first).
pub(crate) fn meson_compilers(build: &Path) -> Vec<PathBuf> {
    let file = build.join("meson-info").join("intro-compilers.json");
    let json: Option<serde_json::Value> =
        crate::read_small(&file).and_then(|t| serde_json::from_str(&t).ok());
    let host = json.as_ref().and_then(|j| j.get("host")?.as_object());
    host.into_iter()
        .flat_map(|languages| languages.values())
        .filter_map(|c| c.get("exelist")?.as_array()?.last()?.as_str())
        .map(PathBuf::from)
        .collect()
}

/// Read `CMakeLists.txt` at `root` and every literal `add_subdirectory`
/// inside the project (depth and count bounded).
pub(crate) fn read_cmake(root: &Path) -> CmakeProject {
    let mut project = CmakeProject::default();
    // In listfile order: a parent's subdirectories as they are added.
    let mut queue = std::collections::VecDeque::from([(String::new(), 0usize)]);
    while let Some((dir, depth)) = queue.pop_front() {
        if project.dirs.len() >= 256 {
            project
                .unresolved
                .push("more than 256 listfiles: the rest were not read".into());
            break;
        }
        let folder = if dir.is_empty() {
            root.to_path_buf()
        } else {
            root.join(&dir)
        };
        let Some(text) = read_small(&folder.join("CMakeLists.txt")) else {
            if !dir.is_empty() {
                project.unresolved.push(format!(
                    "add_subdirectory({dir}): no readable CMakeLists.txt"
                ));
            }
            continue;
        };
        project.dirs.push(dir.clone());
        let mut if_depth = 0usize;
        for command in cmake_commands(&text) {
            let args = &command.args;
            let first = args.first().map(String::as_str).unwrap_or("");
            match command.name.as_str() {
                "if" => if_depth += 1,
                "endif" => if_depth = if_depth.saturating_sub(1),
                "project" if dir.is_empty() && project.name.is_none() => {
                    project.name = Some(first.to_owned());
                    if let Some(at) = args.iter().position(|a| a == "LANGUAGES") {
                        project.languages = args[at + 1..]
                            .iter()
                            .take_while(|a| a.chars().all(|c| c.is_ascii_uppercase()))
                            .cloned()
                            .collect();
                    } else if args.len() > 1
                        && args[1..].iter().all(|a| {
                            matches!(
                                a.as_str(),
                                "C" | "CXX" | "CUDA" | "ASM" | "OBJC" | "OBJCXX" | "NONE"
                            )
                        })
                    {
                        project.languages = args[1..].to_vec();
                    }
                }
                "add_executable" | "add_library" => {
                    if args.iter().any(|a| a == "IMPORTED" || a == "ALIAS") || first.is_empty() {
                        continue;
                    }
                    let name = substitute(first, project.name.as_deref());
                    if name.contains("${") || name.contains("$<") {
                        project.unresolved.push(format!(
                            "{dir_shown}CMakeLists.txt:{}: target name `{first}` comes from a variable; configure to see it",
                            command.line,
                            dir_shown = shown_dir(&dir)
                        ));
                        continue;
                    }
                    let kind = if command.name == "add_executable" {
                        CmakeKind::Executable
                    } else {
                        CmakeKind::Library
                    };
                    let sources = args[1..]
                        .iter()
                        .filter(|a| {
                            !matches!(
                                a.as_str(),
                                "WIN32"
                                    | "MACOSX_BUNDLE"
                                    | "EXCLUDE_FROM_ALL"
                                    | "STATIC"
                                    | "SHARED"
                                    | "MODULE"
                                    | "OBJECT"
                                    | "INTERFACE"
                            )
                        })
                        .cloned()
                        .collect();
                    if project.targets.len() < MAX_TARGETS
                        && !project.targets.iter().any(|t| t.name == name)
                    {
                        project.targets.push(CmakeTarget {
                            name,
                            kind,
                            dir: dir.clone(),
                            sources,
                            frameworks: Vec::new(),
                            conditional: if_depth > 0,
                        });
                    }
                }
                "target_link_libraries" => {
                    let name = substitute(first, project.name.as_deref());
                    let linked: Vec<&str> = LINK_FRAMEWORKS
                        .iter()
                        .filter(|(lib, _)| args[1..].iter().any(|a| a.to_lowercase().contains(lib)))
                        .map(|(_, f)| *f)
                        .collect();
                    if let Some(target) = project.targets.iter_mut().find(|t| t.name == name) {
                        for f in linked {
                            if !target.frameworks.iter().any(|x| x == f) {
                                target.frameworks.push(f.to_owned());
                            }
                        }
                    }
                }
                "enable_testing" => project.testing = true,
                "include" if first == "CTest" => project.testing = true,
                "add_test" => {
                    let name = if first == "NAME" {
                        args.get(1).cloned().unwrap_or_default()
                    } else {
                        first.to_owned()
                    };
                    if !name.is_empty() && project.tests.len() < MAX_TARGETS {
                        project
                            .tests
                            .push(substitute(&name, project.name.as_deref()));
                    }
                }
                "gtest_discover_tests"
                | "gtest_add_tests"
                | "catch_discover_tests"
                | "doctest_discover_tests" => {
                    let target = if first == "TARGET" {
                        args.get(1).map(String::as_str).unwrap_or("")
                    } else {
                        first
                    };
                    let target = substitute(target, project.name.as_deref());
                    let framework = match command.name.as_str() {
                        n if n.starts_with("gtest") => "GoogleTest",
                        n if n.starts_with("catch") => "Catch2",
                        _ => "doctest",
                    };
                    if let Some(t) = project.targets.iter_mut().find(|t| t.name == target)
                        && !t.frameworks.iter().any(|f| f == framework)
                    {
                        t.frameworks.push(framework.to_owned());
                    }
                    if !project.tests.contains(&target) {
                        project.tests.push(target);
                    }
                }
                "add_subdirectory" if depth < 16 => {
                    if first.contains("${") {
                        project.unresolved.push(format!(
                            "{}CMakeLists.txt:{}: add_subdirectory({first}) uses a variable; not read",
                            shown_dir(&dir),
                            command.line
                        ));
                    } else if let Some(sub) = join_inside(&dir, first) {
                        if !project.dirs.contains(&sub) {
                            queue.push_back((sub, depth + 1));
                        }
                    } else {
                        project.unresolved.push(format!(
                            "add_subdirectory({first}) is outside the project; not read"
                        ));
                    }
                }
                "fetchcontent_declare" | "fetchcontent_makeavailable" | "find_package"
                    if !project
                        .unresolved
                        .iter()
                        .any(|u| u.starts_with("dependencies")) =>
                {
                    project.unresolved.push(
                        "dependencies (find_package, FetchContent) are resolved by CMake at configure time".into(),
                    );
                }
                _ => {}
            }
        }
    }
    project.dirs.sort();
    project
}

fn shown_dir(dir: &str) -> String {
    if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    }
}

/// `${PROJECT_NAME}` and `${CMAKE_PROJECT_NAME}` are the one substitution
/// made: the root `project()` call states them literally.
fn substitute(text: &str, project: Option<&str>) -> String {
    match project {
        Some(p) => text
            .replace("${PROJECT_NAME}", p)
            .replace("${CMAKE_PROJECT_NAME}", p),
        None => text.to_owned(),
    }
}

/// `dir/rel` normalised; `None` when it leaves the root.
pub(crate) fn join_inside(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    if rel.starts_with('/') || rel.contains(':') {
        return None;
    }
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

// ---- CMake presets ------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Presets {
    /// Visible configure presets: name, display name, architecture.
    pub configure: Vec<(String, Option<String>, Option<String>)>,
    pub build: Vec<String>,
    pub test: Vec<String>,
}

/// The build folder of configure preset `name`: its `binaryDir`, or an
/// inherited one, with `${sourceDir}`, `${sourceParentDir}`,
/// `${sourceDirName}` and `${presetName}` expanded. `None` when no preset
/// of the files states one, or it uses another macro (not guessed).
pub(crate) fn preset_binary_dir(root: &Path, name: &str) -> Option<std::path::PathBuf> {
    let mut presets: Vec<Value> = Vec::new();
    for file in ["CMakePresets.json", "CMakeUserPresets.json"] {
        if let Some(text) = read_small(&root.join(file))
            && let Ok(json) = serde_json::from_str::<Value>(&text)
            && let Some(list) = json.get("configurePresets").and_then(Value::as_array)
        {
            presets.extend(list.iter().take(256).cloned());
        }
    }
    let find = |n: &str| {
        presets
            .iter()
            .find(|p| p.get("name").and_then(Value::as_str) == Some(n))
    };
    // Depth-first through `inherits`, the first stated `binaryDir` wins.
    let mut stack = vec![name.to_owned()];
    let mut seen = 0;
    let written = loop {
        let current = stack.pop()?;
        seen += 1;
        if seen > 64 {
            return None;
        }
        let preset = find(&current)?;
        if let Some(dir) = preset.get("binaryDir").and_then(Value::as_str) {
            break dir.to_owned();
        }
        match preset.get("inherits") {
            Some(Value::String(parent)) => stack.push(parent.clone()),
            Some(Value::Array(parents)) => {
                stack.extend(
                    parents
                        .iter()
                        .rev()
                        .filter_map(Value::as_str)
                        .map(str::to_owned),
                );
            }
            _ => {}
        }
    };
    let source = root.to_string_lossy();
    let parent = root
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir_name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let expanded = written
        .replace("${sourceDir}", &source)
        .replace("${sourceParentDir}", &parent)
        .replace("${sourceDirName}", &dir_name)
        .replace("${presetName}", name);
    if expanded.contains("${") || expanded.contains("$env{") {
        return None;
    }
    // Rebuilt from its components: `${sourceDir}/out` gives native
    // separators on Windows too.
    let path: std::path::PathBuf = std::path::PathBuf::from(expanded).components().collect();
    Some(if path.is_absolute() {
        path
    } else {
        root.join(path)
    })
}

pub(crate) fn read_presets(root: &Path) -> Result<Option<Presets>, String> {
    let mut out = Presets::default();
    let mut found = false;
    for file in ["CMakePresets.json", "CMakeUserPresets.json"] {
        let Some(text) = read_small(&root.join(file)) else {
            continue;
        };
        found = true;
        let json: Value = serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
        let visible = |p: &&Value| !p.get("hidden").and_then(Value::as_bool).unwrap_or(false);
        let name = |p: &Value| p.get("name").and_then(Value::as_str).map(str::to_owned);
        for preset in json
            .get("configurePresets")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(visible)
            .take(64)
        {
            if let Some(n) = name(preset) {
                let display = preset
                    .get("displayName")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let arch = preset.get("architecture").and_then(|a| {
                    a.as_str()
                        .or_else(|| a.get("value").and_then(Value::as_str))
                        .map(str::to_owned)
                });
                out.configure.push((n, display, arch));
            }
        }
        for (key, list) in [
            ("buildPresets", &mut out.build),
            ("testPresets", &mut out.test),
        ] {
            for preset in json
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(visible)
                .take(64)
            {
                if let Some(n) = name(preset) {
                    list.push(n);
                }
            }
        }
    }
    Ok(found.then_some(out))
}

// ---- CMake File API -----------------------------------------------------------------

/// The query file that asks CMake (3.14+) to write the codemodel at
/// configure time.
pub(crate) fn file_api_query(build: &Path) -> PathBuf {
    build
        .join(".cmake")
        .join("api")
        .join("v1")
        .join("query")
        .join("codemodel-v2")
}

/// A target as CMake's codemodel describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelTarget {
    pub name: String,
    /// `EXECUTABLE`, `STATIC_LIBRARY`, `SHARED_LIBRARY`, `UTILITY`, ...
    pub kind: String,
    /// Absolute artifact paths.
    pub artifacts: Vec<PathBuf>,
    pub languages: Vec<String>,
    pub includes: usize,
    pub defines: usize,
}

/// The newest codemodel reply in `build`, for configuration `config`
/// (the first one when `None`, as single-config generators write one).
pub(crate) fn read_codemodel(
    build: &Path,
    config: Option<&str>,
) -> Result<Vec<ModelTarget>, String> {
    let reply = build.join(".cmake").join("api").join("v1").join("reply");
    let mut indexes: Vec<PathBuf> = std::fs::read_dir(&reply)
        .map_err(|_| "no CMake File API reply: configure first".to_owned())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("index-") && n.ends_with(".json"))
        })
        .collect();
    indexes.sort();
    let index = indexes
        .pop()
        .ok_or("no CMake File API index: configure first")?;
    let read_json = |path: &Path| -> Result<Value, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.len() > MAX_REPLY_BYTES {
            return Err(format!("{} is too large", path.display()));
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    };
    let index = read_json(&index)?;
    let model_file = index
        .get("objects")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|o| o.get("kind").and_then(Value::as_str) == Some("codemodel"))
        .and_then(|o| o.get("jsonFile").and_then(Value::as_str))
        .ok_or("the CMake File API reply has no codemodel")?;
    let model = read_json(&reply.join(safe_name(model_file)?))?;
    let build_root = model
        .pointer("/paths/build")
        .and_then(Value::as_str)
        .map_or_else(|| build.to_path_buf(), PathBuf::from);
    let configs = model
        .get("configurations")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let chosen = configs
        .iter()
        .find(|c| config.is_none_or(|n| c.get("name").and_then(Value::as_str) == Some(n)))
        .or_else(|| configs.first())
        .ok_or("the codemodel has no configuration")?;
    let mut out = Vec::new();
    for target in chosen
        .get("targets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_TARGETS)
    {
        let Some(file) = target.get("jsonFile").and_then(Value::as_str) else {
            continue;
        };
        let Ok(detail) = read_json(&reply.join(safe_name(file)?)) else {
            continue;
        };
        let name = detail
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let kind = detail
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let artifacts = detail
            .get("artifacts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|a| a.get("path").and_then(Value::as_str))
            .map(|p| {
                let p = Path::new(p);
                if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    build_root.join(p)
                }
            })
            .collect();
        let groups = detail
            .get("compileGroups")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut languages: Vec<String> = groups
            .iter()
            .filter_map(|g| g.get("language").and_then(Value::as_str).map(str::to_owned))
            .collect();
        languages.sort();
        languages.dedup();
        let count = |key: &str| {
            groups
                .iter()
                .map(|g| g.get(key).and_then(Value::as_array).map_or(0, Vec::len))
                .sum()
        };
        out.push(ModelTarget {
            name,
            kind,
            artifacts,
            languages,
            includes: count("includes"),
            defines: count("defines"),
        });
    }
    Ok(out)
}

/// A reply file name, never a path that leaves the reply folder.
fn safe_name(name: &str) -> Result<&str, String> {
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        Err(format!("unexpected File API file name `{name}`"))
    } else {
        Ok(name)
    }
}

// ---- Meson ----------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MesonProject {
    pub name: Option<String>,
    pub languages: Vec<String>,
    /// `(name, executable?)`.
    pub targets: Vec<(String, bool)>,
    pub tests: Vec<String>,
    pub unresolved: Vec<String>,
}

/// Read `meson.build` at `root` and its literal `subdir()` calls.
pub(crate) fn read_meson(root: &Path) -> MesonProject {
    let call = regex::Regex::new(
        r"(?m)^\s*(?:\w+\s*=\s*)?(project|executable|library|shared_library|static_library|both_libraries|shared_module|test|subdir)\s*\(\s*([^,)]*)([^)]*)",
    )
    .expect("valid");
    let literal = |s: &str| {
        let s = s.trim();
        (s.len() >= 2 && s.starts_with('\'') && s.ends_with('\''))
            .then(|| s[1..s.len() - 1].to_owned())
    };
    let mut out = MesonProject::default();
    let mut queue = vec![String::new()];
    let mut read = 0;
    while let Some(dir) = queue.pop() {
        read += 1;
        if read > 256 {
            break;
        }
        let folder = if dir.is_empty() {
            root.to_path_buf()
        } else {
            root.join(&dir)
        };
        let Some(text) = read_small(&folder.join("meson.build")) else {
            continue;
        };
        for c in call.captures_iter(&text) {
            let kind = &c[1];
            let Some(name) = literal(&c[2]) else {
                if kind != "project" {
                    out.unresolved.push(format!(
                        "{}meson.build: {kind}() with a computed name; set up the build to see it",
                        shown_dir(&dir)
                    ));
                }
                continue;
            };
            match kind {
                "project" if out.name.is_none() => {
                    out.name = Some(name);
                    for lang in c[3].split(',') {
                        if let Some(l) =
                            literal(lang.trim().trim_start_matches('[').trim_end_matches(']'))
                            && matches!(l.as_str(), "c" | "cpp")
                        {
                            out.languages.push(l);
                        }
                    }
                }
                "test" => out.tests.push(name),
                "subdir" => {
                    if let Some(sub) = join_inside(&dir, &name) {
                        queue.push(sub);
                    }
                }
                "executable" => out.targets.push((name, true)),
                "project" => {}
                _ => out.targets.push((name, false)),
            }
        }
    }
    out.targets.truncate(MAX_TARGETS);
    out
}

/// A target `meson setup` described in `meson-info/intro-targets.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MesonTarget {
    pub name: String,
    pub kind: String,
    pub files: Vec<PathBuf>,
}

pub(crate) fn read_meson_targets(build: &Path) -> Result<Vec<MesonTarget>, String> {
    let path = build.join("meson-info").join("intro-targets.json");
    let meta = std::fs::metadata(&path).map_err(|_| "not set up yet".to_owned())?;
    if meta.len() > MAX_REPLY_BYTES {
        return Err(format!("{} is too large", path.display()));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let json: Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(json
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_TARGETS)
        .map(|t| MesonTarget {
            name: t
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            kind: t
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            files: t
                .get("filename")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect(),
        })
        .collect())
}

// ---- Make -----------------------------------------------------------------------------

/// Explicit targets of a Makefile, in order: no pattern rules, no special
/// targets, nothing built from a variable.
pub(crate) fn make_targets(text: &str) -> Vec<String> {
    let rule = regex::Regex::new(
        r"^([A-Za-z0-9_][A-Za-z0-9_./+-]*(?:\s+[A-Za-z0-9_][A-Za-z0-9_./+-]*)*)\s*::?(?:[^=]|$)",
    )
    .expect("valid");
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.starts_with('\t') || line.starts_with('#') {
            continue;
        }
        let Some(c) = rule.captures(line) else {
            continue;
        };
        // `x := 1` and `x ::= 1` are assignments.
        let after = &line[c.get(1).map_or(0, |m| m.end())..];
        if after.trim_start().starts_with(":=") || after.trim_start().starts_with("::=") {
            continue;
        }
        for name in c[1].split_whitespace() {
            if !out.iter().any(|t| t == name) && out.len() < 64 {
                out.push(name.to_owned());
            }
        }
    }
    out
}

// ---- compile_commands.json ------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CompileDatabase {
    pub path: PathBuf,
    pub entries: usize,
    /// Compiler program names, as written.
    pub compilers: Vec<String>,
    /// `-std=` values seen.
    pub standards: Vec<String>,
    /// Entries whose source is inside a build folder (generated).
    pub generated: usize,
}

/// Where clangd looks first: the project folder, then `build/`.
pub(crate) fn find_compile_database(root: &Path) -> Option<PathBuf> {
    ["compile_commands.json", "build/compile_commands.json"]
        .iter()
        .map(|p| root.join(p))
        .find(|p| p.is_file())
}

pub(crate) fn read_compile_database(path: &Path, build: &Path) -> Result<CompileDatabase, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > 4 * MAX_REPLY_BYTES {
        return Err(format!(
            "{} is larger than 64 MiB; not read",
            path.display()
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let json: Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let entries = json
        .as_array()
        .ok_or("compile_commands.json is not a list")?;
    let mut out = CompileDatabase {
        path: path.to_path_buf(),
        entries: entries.len(),
        ..CompileDatabase::default()
    };
    let mut compilers: BTreeMap<String, ()> = BTreeMap::new();
    let mut standards: BTreeMap<String, ()> = BTreeMap::new();
    for entry in entries.iter().take(100_000) {
        let args: Vec<String> = match entry.get("arguments").and_then(Value::as_array) {
            Some(a) => a
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            None => entry
                .get("command")
                .and_then(Value::as_str)
                .map(|c| c.split_whitespace().map(str::to_owned).collect())
                .unwrap_or_default(),
        };
        if let Some(first) = args.first() {
            let name = Path::new(first)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(first)
                .to_owned();
            compilers.insert(name, ());
        }
        for a in &args {
            if let Some(std) = a.strip_prefix("-std=").or_else(|| a.strip_prefix("/std:")) {
                standards.insert(std.to_owned(), ());
            }
        }
        let dir = entry.get("directory").and_then(Value::as_str).unwrap_or("");
        if let Some(file) = entry.get("file").and_then(Value::as_str) {
            let file = Path::new(dir).join(file);
            if file.starts_with(build) {
                out.generated += 1;
            }
        }
    }
    out.compilers = compilers.into_keys().take(8).collect();
    out.standards = standards.into_keys().take(8).collect();
    Ok(out)
}

pub(crate) fn is_cpp_source(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| {
        matches!(
            e,
            "cpp" | "cc" | "cxx" | "c++" | "C" | "hpp" | "hh" | "hxx" | "ipp" | "ixx" | "cppm"
        )
    })
}

pub(crate) fn is_c_source(name: &str) -> bool {
    name.ends_with(".c")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmake_commands_understand_quotes_brackets_and_comments() {
        let text = "# comment\nproject(demo LANGUAGES C CXX)\n#[[ block\nadd_executable(no) ]]\nadd_executable(app \"src/main file.cpp\" [=[b.cpp]=]) # tail\nif(WIN32)\n  add_library(win STATIC w.c)\nendif()\n";
        let commands = cmake_commands(text);
        let names: Vec<&str> = commands.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            ["project", "add_executable", "if", "add_library", "endif"]
        );
        assert_eq!(commands[1].args, ["app", "src/main file.cpp", "b.cpp"]);
        assert_eq!(commands[1].line, 5);
        assert_eq!(commands[3].line, 7);
    }

    #[test]
    fn cmake_projects_follow_literal_subdirectories() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("lib")).unwrap();
        std::fs::create_dir_all(root.join("tests")).unwrap();
        std::fs::write(
            root.join("CMakeLists.txt"),
            "cmake_minimum_required(VERSION 3.20)\nproject(demo LANGUAGES CXX)\nenable_testing()\nadd_subdirectory(lib)\nadd_subdirectory(tests)\nadd_subdirectory(${EXTRA})\nadd_executable(${PROJECT_NAME} main.cpp)\ntarget_link_libraries(${PROJECT_NAME} PRIVATE core)\nif(BUILD_TOOLS)\nadd_executable(tool tool.cpp)\nendif()\nadd_executable(${NAME}_x x.cpp)\n",
        )
        .unwrap();
        std::fs::write(
            root.join("lib/CMakeLists.txt"),
            "add_library(core core.cpp core.h)\nadd_library(core::core ALIAS core)\n",
        )
        .unwrap();
        std::fs::write(
            root.join("tests/CMakeLists.txt"),
            "find_package(GTest REQUIRED)\nadd_executable(unit unit.cpp)\ntarget_link_libraries(unit GTest::gtest_main core)\ninclude(GoogleTest)\ngtest_discover_tests(unit)\nadd_test(NAME smoke COMMAND demo --version)\n",
        )
        .unwrap();
        let p = read_cmake(root);
        assert_eq!(p.name.as_deref(), Some("demo"));
        assert_eq!(p.languages, ["CXX"]);
        assert!(p.testing);
        let names: Vec<(&str, &str, bool)> = p
            .targets
            .iter()
            .map(|t| (t.name.as_str(), t.dir.as_str(), t.conditional))
            .collect();
        assert!(names.contains(&("demo", "", false)));
        assert!(names.contains(&("tool", "", true)));
        assert!(names.contains(&("core", "lib", false)));
        assert!(names.contains(&("unit", "tests", false)));
        let unit = p.targets.iter().find(|t| t.name == "unit").unwrap();
        assert_eq!(unit.frameworks, ["GoogleTest"]);
        assert!(p.tests.contains(&"unit".to_owned()));
        assert!(p.tests.contains(&"smoke".to_owned()));
        assert!(p.unresolved.iter().any(|u| u.contains("${EXTRA}")));
        assert!(p.unresolved.iter().any(|u| u.contains("${NAME}_x")));
        assert!(p.unresolved.iter().any(|u| u.contains("find_package")));
    }

    #[test]
    fn presets_list_visible_presets_with_their_architecture() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("CMakePresets.json"),
            r#"{"version":6,"configurePresets":[{"name":"base","hidden":true},{"name":"x64-debug","displayName":"x64 Debug","architecture":{"value":"x64","strategy":"external"}},{"name":"linux"}],"buildPresets":[{"name":"x64-debug","configurePreset":"x64-debug"}],"testPresets":[{"name":"t","configurePreset":"linux"}]}"#,
        )
        .unwrap();
        let p = read_presets(dir.path()).unwrap().unwrap();
        assert_eq!(p.configure.len(), 2);
        assert_eq!(p.configure[0].2.as_deref(), Some("x64"));
        assert_eq!(p.build, ["x64-debug"]);
        assert_eq!(p.test, ["t"]);
        assert!(read_presets(&dir.path().join("none")).unwrap().is_none());
    }

    #[test]
    fn codemodel_replies_give_exact_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let build = dir.path().join("build");
        let reply = build.join(".cmake/api/v1/reply");
        std::fs::create_dir_all(&reply).unwrap();
        std::fs::write(
            reply.join("index-2026-01-01T00-00-00-0000.json"),
            r#"{"objects":[{"kind":"codemodel","version":{"major":2},"jsonFile":"codemodel-v2-1.json"}]}"#,
        )
        .unwrap();
        std::fs::write(
            reply.join("codemodel-v2-1.json"),
            format!(
                r#"{{"paths":{{"build":{:?},"source":"/src"}},"configurations":[{{"name":"Debug","targets":[{{"name":"app","jsonFile":"target-app.json"}},{{"name":"bad","jsonFile":"../x.json"}}]}}]}}"#,
                build.to_string_lossy()
            ),
        )
        .unwrap();
        std::fs::write(
            reply.join("target-app.json"),
            r#"{"name":"app","type":"EXECUTABLE","artifacts":[{"path":"bin/app"}],"compileGroups":[{"language":"CXX","includes":[{"path":"/i"}],"defines":[{"define":"X=1"}]}]}"#,
        )
        .unwrap();
        let err = read_codemodel(&build, Some("Debug")).unwrap_err();
        assert!(err.contains("unexpected"), "{err}");
        std::fs::write(
            reply.join("codemodel-v2-1.json"),
            format!(
                r#"{{"paths":{{"build":{:?}}},"configurations":[{{"name":"Debug","targets":[{{"name":"app","jsonFile":"target-app.json"}}]}}]}}"#,
                build.to_string_lossy()
            ),
        )
        .unwrap();
        let targets = read_codemodel(&build, Some("Debug")).unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].artifacts, [build.join("bin/app")]);
        assert_eq!(targets[0].languages, ["CXX"]);
        assert_eq!((targets[0].includes, targets[0].defines), (1, 1));
        assert!(read_codemodel(&dir.path().join("none"), None).is_err());
    }

    #[test]
    fn meson_files_name_their_literal_targets() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("meson.build"),
            "project('calc', ['c', 'cpp'], version : '1.0')\nsubdir('src')\nexe = executable('calc', 'main.c', link_with : lib)\ntest('basic', exe)\nexecutable(name, 'x.c')\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("src/meson.build"),
            "lib = static_library('ops', 'ops.c')\n",
        )
        .unwrap();
        let m = read_meson(dir.path());
        assert_eq!(m.name.as_deref(), Some("calc"));
        assert_eq!(m.languages, ["c", "cpp"]);
        assert!(m.targets.contains(&("calc".into(), true)));
        assert!(m.targets.contains(&("ops".into(), false)));
        assert_eq!(m.tests, ["basic"]);
        assert_eq!(m.unresolved.len(), 1);
    }

    #[test]
    fn makefiles_offer_only_explicit_targets() {
        let text = "CC := gcc\nCFLAGS = -O2\n.PHONY: all clean\nall: app\napp: main.o util.o\n\t$(CC) -o $@ $^\n%.o: %.c\n\t$(CC) -c $<\nclean:\n\trm -f app *.o\n$(OUT): x\ninstall check:\n";
        assert_eq!(
            make_targets(text),
            ["all", "app", "clean", "install", "check"]
        );
    }

    #[test]
    fn compile_databases_summarise_compilers_and_standards() {
        let dir = tempfile::tempdir().unwrap();
        let build = dir.path().join("build");
        std::fs::create_dir_all(&build).unwrap();
        let db = build.join("compile_commands.json");
        std::fs::write(
            &db,
            format!(
                r#"[{{"directory":{b:?},"command":"/usr/bin/c++ -std=c++20 -I/x -o a.o -c /src/a.cpp","file":"/src/a.cpp"}},{{"directory":{b:?},"arguments":["/usr/bin/cc","-std=c11","-c","gen/version.c"],"file":"gen/version.c"}}]"#,
                b = build.to_string_lossy()
            ),
        )
        .unwrap();
        assert_eq!(find_compile_database(dir.path()), Some(db.clone()));
        let summary = read_compile_database(&db, &build).unwrap();
        assert_eq!(summary.entries, 2);
        assert_eq!(summary.compilers, ["c++", "cc"]);
        assert_eq!(summary.standards, ["c++20", "c11"]);
        assert_eq!(summary.generated, 1);
    }
}
