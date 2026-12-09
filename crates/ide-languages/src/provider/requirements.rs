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
//! `ide_toolchains::requirements::read`. The JavaScript, Java and C++
//! readers and the shared `.tool-versions` and mise files stay here until
//! tasks 014 to 016 give those ecosystems crates.

use std::path::Path;

use ide_language_api::prelude::RootMarker;
pub use ide_toolchains::requirements::read::{MAX_FILE_BYTES, ProjectRequirements};
use ide_toolchains::requirements::read::{
    Parsed, ProjectReader, first_line, project, version_or_prefix,
};
use ide_toolchains::requirements::{Comparator, Constraint, Op, Requirement};

#[cfg(feature = "python")]
pub use ide_lang_python::pep440;

/// Requirements kept per project.
pub const MAX_REQUIREMENTS: usize = 64;

/// Requirement files of the ecosystems without a crate yet, and the
/// shared version files.
const OTHER_REQUIREMENT_FILES: &[RootMarker] = &[
    RootMarker::File(".nvmrc"),
    RootMarker::File(".node-version"),
    RootMarker::File("package.json"),
    RootMarker::File(".java-version"),
    RootMarker::File(".sdkmanrc"),
    RootMarker::File("pom.xml"),
    RootMarker::File("build.gradle"),
    RootMarker::File("build.gradle.kts"),
    RootMarker::File(".tool-versions"),
    RootMarker::File("mise.toml"),
    RootMarker::File(".mise.toml"),
    RootMarker::File("CMakePresets.json"),
];

/// Whether a change to a file named `name` means the requirements must be
/// read again.
pub fn is_requirement_file(name: &str) -> bool {
    let ecosystems: [&[RootMarker]; 3] = [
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
    if has("javascript") {
        reader.nearest(&[".nvmrc", ".node-version"], node_version);
    }
    if has("java") {
        reader.nearest(&[".java-version"], java_version);
        reader.nearest(&[".sdkmanrc"], sdkmanrc);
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
    if has("javascript") {
        reader.here("package.json", package_json);
    }
    if has("java") {
        reader.here("pom.xml", pom);
        reader.here("build.gradle", gradle);
        reader.here("build.gradle.kts", gradle);
    }
    if has("cpp") {
        reader.here("CMakePresets.json", cmake_presets);
    }
    reader.finish(MAX_REQUIREMENTS)
}

// --- JavaScript -----------------------------------------------------------

/// `.nvmrc` or `.node-version`: a version, a prefix, `node` (the newest)
/// or an alias such as `lts/*`, which needs release data.
fn node_version(file: &Path, text: &str) -> Parsed {
    let line = first_line(text).ok_or("empty")?;
    let constraint = match line {
        "node" | "stable" | "latest" | "current" => Constraint::Any,
        l if l.starts_with("lts") => Constraint::Unresolved(format!(
            "`{l}` needs Node release data to know which line is LTS"
        )),
        l => version_or_prefix(l.trim_end_matches(".x"))
            .or_else(|| semver_range(l))
            .ok_or_else(|| format!("`{l}` is not a Node version"))?,
    };
    Ok(vec![project("node", constraint, file, text, line)])
}

/// `engines.node`, `engines.npm`, and `packageManager` (`pnpm@8.15.0`).
fn package_json(file: &Path, text: &str) -> Parsed {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if let Some(engines) = json.get("engines").and_then(|e| e.as_object()) {
        for (name, tool) in [
            ("node", "node"),
            ("npm", "npm"),
            ("pnpm", "pnpm"),
            ("yarn", "yarn"),
        ] {
            if let Some(range) = engines.get(name).and_then(|v| v.as_str()) {
                let constraint = semver_range(range)
                    .ok_or_else(|| format!("engines.{name} `{range}` is not a version range"))?;
                out.push(project(tool, constraint, file, text, range));
            }
        }
    }
    if let Some(pm) = json.get("packageManager").and_then(|v| v.as_str()) {
        let (name, version) = pm
            .split_once('@')
            .ok_or("packageManager needs name@version")?;
        // `pnpm@8.15.0+sha512.…`: the hash is for Corepack.
        let version = version.split('+').next().unwrap_or(version);
        if !matches!(name, "npm" | "pnpm" | "yarn") {
            return Err(format!("packageManager `{name}` is not known"));
        }
        let constraint =
            version_or_prefix(version).ok_or_else(|| format!("`{version}` is not a version"))?;
        out.push(project(name, constraint, file, text, pm));
    }
    Ok(out)
}

/// npm semver ranges: `^18.0.0`, `~1.2`, `>=18 <21`, `18.x`, `1.2 - 1.4`,
/// `a || b`.
pub fn semver_range(range: &str) -> Option<Constraint> {
    let mut alternatives = Vec::new();
    for alt in range.split("||").map(str::trim) {
        let mut all = Vec::new();
        let tokens: Vec<&str> = alt.split_whitespace().collect();
        let mut k = 0;
        while k < tokens.len() {
            if tokens.get(k + 1) == Some(&"-") && k + 2 < tokens.len() {
                all.push(Comparator::new(Op::Ge, partial(tokens[k])?.0));
                let (upper, given) = partial(tokens[k + 2])?;
                all.push(if given < 3 {
                    Comparator::new(Op::Lt, bump(&upper, given)?)
                } else {
                    Comparator::new(Op::Le, upper)
                });
                k += 3;
                continue;
            }
            all.extend(semver_token(tokens[k])?);
            k += 1;
        }
        if all.is_empty() {
            return Some(Constraint::Any);
        }
        alternatives.push(all);
    }
    (!alternatives.is_empty()).then_some(Constraint::Range(alternatives))
}

fn semver_token(token: &str) -> Option<Vec<Comparator>> {
    let (op, rest) = [">=", "<=", ">", "<", "=", "^", "~"]
        .iter()
        .find_map(|op| token.strip_prefix(op).map(|r| (*op, r)))
        .unwrap_or(("", token));
    if matches!(rest, "" | "*" | "x" | "X") {
        return Some(Vec::new());
    }
    let (v, given) = partial(rest)?;
    let full = given == 3;
    // The components actually written (`18` of `18.x`).
    let short = v.split('.').take(given).collect::<Vec<_>>().join(".");
    Some(match op {
        ">=" => vec![Comparator::new(Op::Ge, v)],
        ">" if full => vec![Comparator::new(Op::Gt, v)],
        ">" => vec![Comparator::new(Op::Ge, bump(&v, given)?)],
        "<=" if full => vec![Comparator::new(Op::Le, v)],
        "<=" => vec![Comparator::new(Op::Lt, bump(&v, given)?)],
        "<" => vec![Comparator::new(Op::Lt, v)],
        "^" => {
            let n = ide_toolchains::requirements::numbers(&v);
            // The first non-zero component given stays fixed.
            let fixed = n
                .iter()
                .take(given)
                .position(|x| *x != 0)
                .unwrap_or(given.saturating_sub(1));
            vec![
                Comparator::new(Op::Ge, v.clone()),
                Comparator::new(Op::Lt, bump(&v, fixed + 1)?),
            ]
        }
        "~" if given >= 2 => vec![
            Comparator::new(Op::Ge, v.clone()),
            Comparator::new(Op::Lt, bump(&v, 2)?),
        ],
        "~" => vec![Comparator::new(Op::Prefix, short)],
        _ if full => vec![Comparator::new(Op::Eq, v)],
        _ => vec![Comparator::new(Op::Prefix, short)],
    })
}

/// A version with missing or wildcard parts: (zero-filled, parts given).
fn partial(text: &str) -> Option<(String, usize)> {
    let text = text.trim_start_matches(['v', 'V', '=']);
    let mut parts = Vec::new();
    for p in text.split('.') {
        if matches!(p, "x" | "X" | "*") {
            break;
        }
        // `1.2.3-beta.1`: keep the pre-release on the last part.
        let num: String = p.chars().take_while(char::is_ascii_digit).collect();
        if num.is_empty() {
            return None;
        }
        parts.push(p.to_owned());
        if parts.len() == 3 {
            break;
        }
    }
    if parts.is_empty() {
        return None;
    }
    let given = parts.len();
    while parts.len() < 3 {
        parts.push("0".into());
    }
    Some((parts.join("."), given))
}

/// `v` with component `at` (1-based) increased and the rest zeroed.
fn bump(v: &str, at: usize) -> Option<String> {
    let mut n = ide_toolchains::requirements::numbers(v);
    n.resize(3, 0);
    let i = at.checked_sub(1)?;
    *n.get_mut(i)? += 1;
    for x in n.iter_mut().skip(i + 1) {
        *x = 0;
    }
    Some(n.iter().map(u64::to_string).collect::<Vec<_>>().join("."))
}

// --- Java -----------------------------------------------------------------

/// jenv's `.java-version` (`17`, `21.0.2`, `temurin64-21.0.2`).
fn java_version(file: &Path, text: &str) -> Parsed {
    let line = first_line(text).ok_or("empty")?;
    let version = line.rsplit('-').next().unwrap_or(line);
    let constraint =
        version_or_prefix(version).ok_or_else(|| format!("`{line}` is not a Java version"))?;
    Ok(vec![project("java", constraint, file, text, line)])
}

/// SDKMAN's `.sdkmanrc`: `java=21.0.2-tem`, `maven=3.9.6`, `gradle=8.5`.
fn sdkmanrc(file: &Path, text: &str) -> Parsed {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let tool = match name.trim() {
            "java" => "java",
            "maven" => "maven",
            "gradle" => "gradle",
            _ => continue,
        };
        let version = value.trim().split('-').next().unwrap_or("");
        let constraint =
            version_or_prefix(version).ok_or_else(|| format!("`{line}` is not a version"))?;
        out.push(project(tool, constraint, file, text, line));
    }
    Ok(out)
}

/// Maven: `maven.compiler.release` (or `source`), and the toolchains
/// plugin's `<jdk><version>` range, as declared.
fn pom(file: &Path, text: &str) -> Parsed {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for name in [
        "maven.compiler.release",
        "maven.compiler.source",
        "maven.compiler.target",
    ] {
        if let Some(node) = doc.descendants().find(|n| n.has_tag_name(name)) {
            let value = node.text().unwrap_or("").trim();
            let constraint = if value.contains("${") {
                Constraint::Unresolved("the release is a property".into())
            } else {
                // Release 17 compiles with any JDK from 17 on.
                let v = value.trim_start_matches("1.");
                version_or_prefix(v)
                    .map(|_| Constraint::Range(vec![vec![Comparator::new(Op::Ge, v)]]))
                    .ok_or_else(|| format!("`{value}` is not a Java release"))?
            };
            out.push(project("java", constraint, file, text, value));
            break;
        }
    }
    if let Some(jdk) = doc.descendants().find(|n| n.has_tag_name("jdk"))
        && let Some(version) = jdk.children().find(|n| n.has_tag_name("version"))
    {
        let value = version.text().unwrap_or("").trim();
        let constraint =
            maven_range(value).ok_or_else(|| format!("`{value}` is not a version range"))?;
        out.push(project("java", constraint, file, text, value));
    }
    Ok(out)
}

/// Maven ranges: `17`, `[17,)`, `[11,18)`, `(,21]`.
fn maven_range(text: &str) -> Option<Constraint> {
    let t = text.trim();
    if !t.starts_with(['[', '(']) {
        return version_or_prefix(t).map(|_| Constraint::Prefix(t.into()));
    }
    let inclusive_low = t.starts_with('[');
    let inclusive_high = t.ends_with(']');
    let inner = &t[1..t.len().checked_sub(1)?];
    let (low, high) = inner.split_once(',').unwrap_or((inner, inner));
    let mut all = Vec::new();
    if !low.trim().is_empty() {
        all.push(Comparator::new(
            if inclusive_low { Op::Ge } else { Op::Gt },
            low.trim(),
        ));
    }
    if !high.trim().is_empty() {
        all.push(Comparator::new(
            if inclusive_high { Op::Le } else { Op::Lt },
            high.trim(),
        ));
    }
    (!all.is_empty()).then_some(Constraint::Range(vec![all]))
}

/// Gradle's toolchain declaration `JavaLanguageVersion.of(17)`, as
/// written (the build is never run).
fn gradle(file: &Path, text: &str) -> Parsed {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r#"JavaLanguageVersion\.of\(\s*"?([^)"\s]+)"?\s*\)"#).expect("valid")
    });
    let Some(c) = re.captures(text) else {
        return Ok(Vec::new());
    };
    let value = &c[1];
    let constraint = match version_or_prefix(value) {
        Some(_) => Constraint::Prefix(value.into()),
        None => Constraint::Unresolved("the language version is computed by the build".into()),
    };
    Ok(vec![project("java", constraint, file, text, &c[0])])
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
#[cfg(all(test, feature = "rust", feature = "dotnet", feature = "python"))]
#[path = "requirements_tests.rs"]
mod tests;
