//! Project requirements read statically from ecosystem files (Phase 3
//! task 013B): what each project needs from the toolchain service.
//!
//! Every reader is a pure function of a file's text. Nothing is
//! evaluated: no MSBuild, Gradle, CMake or script. Files are untrusted:
//! at most [`MAX_FILE_BYTES`], and JSON and XML nesting is bounded by
//! their parsers. A file can state a version, never a path to run: a
//! path it names becomes at most the tool's name. Readers return
//! requirements in priority order: a dedicated version file
//! (`.nvmrc`) decides before a shared one (`.tool-versions`), which
//! decides before a manifest range (`engines`).
//!
//! Rust, .NET and Python read their own files in their ecosystem crates
//! (ADR 0042); the shared reading lives in
//! `ide_toolchains::requirements::read`. The JavaScript and C++
//! readers and the shared `.tool-versions` and mise files stay here until
//! tasks 014 to 016 give those ecosystems crates.

use std::path::Path;

use ide_language_api::prelude::RootMarker;
pub use ide_toolchains::requirements::read::{MAX_FILE_BYTES, ProjectRequirements};
use ide_toolchains::requirements::read::{Parsed, ProjectReader, project, version_or_prefix};
use ide_toolchains::requirements::{Constraint, Requirement};

#[cfg(feature = "javascript")]
pub use ide_lang_javascript::semver_range;
#[cfg(feature = "python")]
pub use ide_lang_python::pep440;

/// Requirements kept per project.
pub const MAX_REQUIREMENTS: usize = 64;

/// Requirement files of the ecosystems without a crate yet, and the
/// shared version files.
const OTHER_REQUIREMENT_FILES: &[RootMarker] = &[
    RootMarker::File(".tool-versions"),
    RootMarker::File("mise.toml"),
    RootMarker::File(".mise.toml"),
    RootMarker::File("CMakePresets.json"),
];

/// Whether a change to a file named `name` means the requirements must be
/// read again.
pub fn is_requirement_file(name: &str) -> bool {
    let ecosystems: [&[RootMarker]; 5] = [
        #[cfg(feature = "rust")]
        ide_lang_rust::REQUIREMENT_FILES,
        #[cfg(not(feature = "rust"))]
        &[],
        #[cfg(feature = "dotnet")]
        ide_lang_dotnet::REQUIREMENT_FILES,
        #[cfg(not(feature = "dotnet"))]
        &[],
        #[cfg(feature = "python")]
        ide_lang_python::REQUIREMENT_FILES,
        #[cfg(not(feature = "python"))]
        &[],
        #[cfg(feature = "java")]
        ide_lang_java::REQUIREMENT_FILES,
        #[cfg(not(feature = "java"))]
        &[],
        #[cfg(feature = "javascript")]
        ide_lang_javascript::REQUIREMENT_FILES,
        #[cfg(not(feature = "javascript"))]
        &[],
    ];
    OTHER_REQUIREMENT_FILES
        .iter()
        .chain(ecosystems.into_iter().flatten())
        .any(|m| m.matches(name))
}

/// Read the requirements of a project of `ecosystems` (probe ecosystem
/// names: `rust`, `dotnet`, `python`, `javascript`, `java`, `cpp`) whose
/// folder is `project`, looking for version files up to `boundary` (its
/// workspace folder).
pub fn read_project(project: &Path, boundary: &Path, ecosystems: &[&str]) -> ProjectRequirements {
    let has = |e: &str| ecosystems.contains(&e);
    let mut reader = ProjectReader::new(project, boundary);
    #[cfg(feature = "rust")]
    if has("rust") {
        ide_lang_rust::read_version_files(&mut reader);
    }
    #[cfg(feature = "dotnet")]
    if has("dotnet") {
        ide_lang_dotnet::read_version_files(&mut reader);
    }
    #[cfg(feature = "python")]
    if has("python") {
        ide_lang_python::read_version_files(&mut reader);
    }
    #[cfg(feature = "javascript")]
    if has("javascript") {
        ide_lang_javascript::read_version_files(&mut reader);
    }
    #[cfg(feature = "java")]
    if has("java") {
        ide_lang_java::read_version_files(&mut reader);
    }
    let tools: Vec<&str> = TOOL_VERSIONS
        .iter()
        .filter(|(_, _, e)| has(e))
        .map(|(_, tool, _)| *tool)
        .collect();
    if !tools.is_empty() {
        reader.nearest(&[".tool-versions"], |f, t| tool_versions(f, t, &tools));
        reader.nearest(&["mise.toml", ".mise.toml"], |f, t| mise(f, t, &tools));
    }
    #[cfg(feature = "python")]
    if has("python") {
        ide_lang_python::read_manifests(&mut reader);
    }
    #[cfg(feature = "javascript")]
    if has("javascript") {
        ide_lang_javascript::read_manifests(&mut reader);
    }
    #[cfg(feature = "java")]
    if has("java") {
        ide_lang_java::read_manifests(&mut reader);
    }
    if has("cpp") {
        reader.here("CMakePresets.json", cmake_presets);
    }
    reader.finish(MAX_REQUIREMENTS)
}

// --- Shared version files ---------------------------------------------------

/// asdf and mise tool names → (tool id, ecosystem).
const TOOL_VERSIONS: &[(&str, &str, &str)] = &[
    ("nodejs", "node", "javascript"),
    ("node", "node", "javascript"),
    ("python", "python", "python"),
    ("java", "java", "java"),
    ("rust", "rustc", "rust"),
    ("dotnet", "dotnet-sdk", "dotnet"),
    ("dotnet-core", "dotnet-sdk", "dotnet"),
    ("maven", "maven", "java"),
    ("gradle", "gradle", "java"),
    ("pnpm", "pnpm", "javascript"),
    ("yarn", "yarn", "javascript"),
    ("cmake", "cmake", "cpp"),
];

fn shared_tool(name: &str, wanted: &[&str]) -> Option<&'static str> {
    TOOL_VERSIONS
        .iter()
        .find(|(n, tool, _)| *n == name && wanted.contains(tool))
        .map(|(_, tool, _)| *tool)
}

/// A version as asdf and mise write it: `temurin-21.0.2` → `21.0.2`;
/// `system` and `latest` are any.
fn shared_version(value: &str) -> Option<Constraint> {
    match value {
        "system" | "latest" => return Some(Constraint::Any),
        v if v.starts_with("lts") => {
            return Some(Constraint::Unresolved(format!("`{v}` needs release data")));
        }
        _ => {}
    }
    let version = value
        .rsplit_once('-')
        .filter(|(_, v)| v.starts_with(|c: char| c.is_ascii_digit()))
        .map_or(value, |(_, v)| v);
    version_or_prefix(version)
}

/// `.tool-versions`: `nodejs 20.11.0`, one tool per line; the first
/// version listed is the one used.
fn tool_versions(file: &Path, text: &str, wanted: &[&str]) -> Parsed {
    let mut out = Vec::new();
    for line in text
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
    {
        let mut words = line.split_whitespace();
        let (Some(name), Some(value)) = (words.next(), words.next()) else {
            continue;
        };
        let Some(tool) = shared_tool(name, wanted) else {
            continue;
        };
        let constraint =
            shared_version(value).ok_or_else(|| format!("`{line}` is not a version"))?;
        out.push(project(tool, constraint, file, text, line));
    }
    Ok(out)
}

/// `mise.toml` `[tools]`: `node = "20"`, `python = ["3.12", "3.11"]`.
fn mise(file: &Path, text: &str, wanted: &[&str]) -> Parsed {
    let doc: toml::Table = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    let Some(tools) = doc.get("tools").and_then(|t| t.as_table()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (name, value) in tools {
        let Some(tool) = shared_tool(name, wanted) else {
            continue;
        };
        let version = match value {
            toml::Value::String(s) => s.clone(),
            toml::Value::Array(a) => a.first().and_then(|v| v.as_str()).unwrap_or("").to_owned(),
            toml::Value::Table(t) => t
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned(),
            _ => String::new(),
        };
        let constraint = shared_version(&version)
            .ok_or_else(|| format!("`{name} = {version}` is not a version"))?;
        out.push(project(tool, constraint, file, text, &version));
    }
    Ok(out)
}

// --- C and C++ --------------------------------------------------------------

/// `CMakePresets.json` compiler hints: `CMAKE_C_COMPILER` and
/// `CMAKE_CXX_COMPILER` name a compiler (only its name is kept: a project
/// file never chooses what runs); a toolchain file needs CMake to
/// evaluate.
fn cmake_presets(file: &Path, text: &str) -> Parsed {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let presets = json
        .get("configurePresets")
        .and_then(|p| p.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default();
    for preset in presets.iter().take(64) {
        if let Some(toolchain) = preset.get("toolchainFile").and_then(|v| v.as_str()) {
            out.push(project(
                "cmake",
                Constraint::Unresolved("a CMake toolchain file is evaluated by CMake".into()),
                file,
                text,
                toolchain,
            ));
        }
        let vars = preset.get("cacheVariables");
        for key in ["CMAKE_CXX_COMPILER", "CMAKE_C_COMPILER"] {
            let value = vars.and_then(|v| v.get(key)).and_then(|v| {
                v.as_str()
                    .or_else(|| v.get("value").and_then(|x| x.as_str()))
            });
            let Some(value) = value else {
                continue;
            };
            let name = Path::new(value)
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or(value);
            let tool = match name {
                n if n.starts_with("clang") => "clang",
                n if n.starts_with("gcc") || n.starts_with("g++") => "gcc",
                "cl" => "cl",
                _ => continue,
            };
            // `clang-18` asks for that major.
            let constraint = name
                .rsplit_once('-')
                .and_then(|(_, v)| version_or_prefix(v))
                .unwrap_or(Constraint::Any);
            if !out.iter().any(|r: &Requirement| r.tool == tool) {
                out.push(project(tool, constraint, file, text, value));
            }
        }
    }
    Ok(out)
}

// The table covers every ecosystem, so it runs in the default build.
#[cfg(all(
    test,
    feature = "rust",
    feature = "dotnet",
    feature = "python",
    feature = "javascript"
))]
#[path = "requirements_tests.rs"]
mod tests;
