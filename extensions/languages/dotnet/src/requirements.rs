//! What a .NET project needs from the toolchain service, read statically
//! from `global.json` and the project files' target frameworks. MSBuild
//! is never evaluated.

use std::path::{Path, PathBuf};

use ide_language_api::prelude::RootMarker;
use ide_toolchains::requirements::read::{Parsed, ProjectReader, architecture, project};
use ide_toolchains::requirements::{Comparator, Constraint, Op, RollForward};

/// Files whose change means the requirements must be read again.
pub const REQUIREMENT_FILES: &[RootMarker] = &[
    RootMarker::File("global.json"),
    RootMarker::Suffix(".csproj"),
    RootMarker::Suffix(".fsproj"),
    RootMarker::Suffix(".vbproj"),
];

/// `global.json` (nearest first) and the target frameworks of the project
/// files in the project folder.
pub fn read_version_files(reader: &mut ProjectReader) {
    reader.nearest(&["global.json"], global_json);
    read_project_files(reader);
}

/// `TargetFramework(s)` of the project files in the project folder.
pub fn read_project_files(reader: &mut ProjectReader) {
    let Ok(entries) = std::fs::read_dir(reader.project()) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("csproj" | "fsproj" | "vbproj")
            )
        })
        .take(16)
        .collect();
    files.sort();
    for f in files {
        reader.read(&f, &msbuild_project);
    }
}

/// `global.json` `sdk`: `version`, `rollForward`, `allowPrerelease`;
/// `paths` is refused.
fn global_json(file: &Path, text: &str) -> Parsed {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let Some(sdk) = json.get("sdk") else {
        return Ok(Vec::new());
    };
    if sdk.get("paths").is_some() {
        return Err(
            "`sdk.paths` is not followed: a project file cannot name where SDKs are".into(),
        );
    }
    let version = sdk.get("version").and_then(|v| v.as_str());
    let policy_name =
        sdk.get("rollForward")
            .and_then(|v| v.as_str())
            .unwrap_or(if version.is_some() {
                "latestPatch"
            } else {
                "latestMajor"
            });
    let policy = RollForward::parse(policy_name)
        .ok_or_else(|| format!("unknown rollForward `{policy_name}`"))?;
    let allow_prerelease = sdk
        .get("allowPrerelease")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let constraint = match version {
        Some(v) => {
            if ide_toolchains::requirements::numbers(v).len() < 3 {
                return Err(format!("`{v}` is not an SDK version"));
            }
            Constraint::RollForward {
                version: v.into(),
                policy,
                allow_prerelease,
                band: 100,
            }
        }
        None => Constraint::Any,
    };
    let needle = version.map_or("\"sdk\"".to_owned(), |v| format!("\"{v}\""));
    Ok(vec![project("dotnet-sdk", constraint, file, text, &needle)])
}

/// The workload a target framework's platform needs (`net10.0-ios18.0`):
/// Windows and none need none.
fn workload_of(platform: &str) -> Option<&'static str> {
    ["android", "maccatalyst", "macos", "tvos", "ios"]
        .into_iter()
        .find(|p| platform.starts_with(p))
}

/// `TargetFramework`/`TargetFrameworks` as declared: each `netX.Y` needs
/// that runtime, and the SDK must be at least the highest one. Conditional
/// or computed values are unresolved, never guessed.
fn msbuild_project(file: &Path, text: &str) -> Parsed {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut highest: Option<(u64, String)> = None;
    let mut workloads: Vec<String> = Vec::new();
    // The declared target architecture (unconditional only).
    let target = doc
        .descendants()
        .filter(|n| {
            n.is_element()
                && matches!(n.tag_name().name(), "PlatformTarget" | "RuntimeIdentifier")
                && !n.ancestors().any(|a| a.attribute("Condition").is_some())
        })
        .find_map(|n| architecture(n.text().unwrap_or("").trim()));
    for node in doc.descendants().filter(|n| {
        n.is_element() && matches!(n.tag_name().name(), "TargetFramework" | "TargetFrameworks")
    }) {
        let value = node.text().unwrap_or("").trim();
        let conditional = node.ancestors().any(|a| a.attribute("Condition").is_some());
        if conditional || value.contains("$(") {
            out.push(project(
                "dotnet-runtime",
                Constraint::Unresolved("the target framework is conditional or computed".into()),
                file,
                text,
                value,
            ));
            continue;
        }
        for tfm in value.split(';').map(str::trim).filter(|t| !t.is_empty()) {
            // `net8.0`, `net8.0-windows`; `net48` is .NET Framework.
            let Some(rest) = tfm.strip_prefix("net") else {
                continue;
            };
            let (version, platform) = rest.split_once('-').unwrap_or((rest, ""));
            if let Some(workload) = workload_of(platform) {
                let id = format!("workload:{workload}");
                if !workloads.contains(&id) {
                    workloads.push(id);
                }
            }
            let parts = ide_toolchains::requirements::numbers(version);
            if !version.contains('.') || parts.first().is_none_or(|m| *m < 5) {
                continue;
            }
            out.push(project(
                "dotnet-runtime",
                Constraint::Prefix(format!("{}.{}", parts[0], parts.get(1).unwrap_or(&0))),
                file,
                text,
                tfm,
            ));
            if highest.as_ref().is_none_or(|(m, _)| parts[0] > *m) {
                highest = Some((parts[0], tfm.to_owned()));
            }
        }
    }
    for r in &mut out {
        r.architecture = target;
    }
    if let Some((major, tfm)) = highest {
        out.push(project(
            "dotnet-sdk",
            Constraint::Range(vec![vec![Comparator::new(
                Op::Ge,
                format!("{major}.0.100"),
            )]]),
            file,
            text,
            &tfm,
        ));
        if let Some(last) = out.last_mut() {
            last.architecture = target;
            last.components = workloads;
        }
    }
    Ok(out)
}
