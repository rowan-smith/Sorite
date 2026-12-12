//! What a C or C++ project needs from the toolchain service, read
//! statically from `CMakePresets.json`: the compilers its presets name
//! and whether a toolchain file is involved (which only CMake can
//! evaluate). `.tool-versions` and mise files are shared and read by the
//! registry.

use std::path::Path;

use ide_language_api::prelude::RootMarker;
use ide_toolchains::requirements::Constraint;
use ide_toolchains::requirements::Requirement;
use ide_toolchains::requirements::read::{Parsed, ProjectReader, project, version_or_prefix};

/// Files whose change means the requirements must be read again.
pub const REQUIREMENT_FILES: &[RootMarker] = &[RootMarker::File("CMakePresets.json")];

/// The project folder's `CMakePresets.json`.
pub fn read_manifests(reader: &mut ProjectReader) {
    reader.here("CMakePresets.json", cmake_presets);
}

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
