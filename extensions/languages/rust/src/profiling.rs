//! CPU profiling of Rust programs with Linux `perf` (Phase 3 033),
//! through the shared native plan ([`perf_plan`]): the built binary runs
//! under `perf record` with DWARF unwinding, and `perf script` prints the
//! samples with source lines. A debug build has the line tables this
//! needs; a release build needs `debug = "line-tables-only"` or more.
//! Nothing is built here.
//!
//! Allocation profiles (P4-025) run the same binary under Valgrind Massif
//! through the shared [`massif_plan`] (Linux only).

use std::path::{Path, PathBuf};

use ide_language_api::prelude::*;
use ide_language_api::profiling::{
    ProfileKind, ProfilePlan, ProfileRequest, massif_plan, perf_plan,
};

pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &ProfileRequest,
) -> Result<ProfilePlan, ProviderError> {
    let target = request.target.as_deref().ok_or_else(|| {
        ProviderError::Invalid("name the binary to profile (a Cargo binary or its path)".into())
    })?;
    let binary = binary(project, request, target).ok_or_else(|| {
        ProviderError::Invalid(format!(
            "`{target}` has not been built (not under target/debug or target/release); build it first"
        ))
    })?;
    match request.kind {
        ProfileKind::Cpu => perf_plan(&binary, &request.args, &request.folder),
        ProfileKind::Allocations => massif_plan(&binary, &request.args, &request.folder),
    }
    .map_err(ProviderError::Invalid)
}

/// A path to a file, else the newest `target/{debug,release}/<name>`.
fn binary(project: &ProjectDescriptor, request: &ProfileRequest, target: &str) -> Option<PathBuf> {
    if let Some(path) = [request.cwd.join(target), project.root.join(target)]
        .into_iter()
        .find(|p| p.is_file())
    {
        return Some(path);
    }
    if target.contains(['/', '\\']) {
        return None;
    }
    let name = format!("{target}{}", std::env::consts::EXE_SUFFIX);
    ["debug", "release"]
        .iter()
        .map(|profile| project.root.join("target").join(profile).join(&name))
        .filter(|p| p.is_file())
        .max_by_key(|p| modified(p))
}

fn modified(path: &Path) -> std::time::SystemTime {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .unwrap_or(std::time::UNIX_EPOCH)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::profiling::CaptureFormat;

    fn project(root: &Path) -> ProjectDescriptor {
        ProjectDescriptor {
            id: "rust#.".into(),
            provider: ProviderId::parse("sorite.rust/project").unwrap(),
            root: root.to_path_buf(),
            language: LanguageId::new("rust"),
            targets: Vec::new(),
            model: Default::default(),
            toolchain: None,
        }
    }

    #[test]
    fn a_built_binary_runs_under_perf_and_an_unbuilt_one_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let request = ProfileRequest {
            target: Some("hot".into()),
            args: vec!["5".into()],
            cwd: root.to_path_buf(),
            folder: root.join("capture"),
            kind: Default::default(),
        };
        let e = plan(&project(root), &request).unwrap_err().to_string();
        assert!(e.contains("has not been built"), "{e}");
        let bin = root
            .join("target/debug")
            .join(format!("hot{}", std::env::consts::EXE_SUFFIX));
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        std::fs::write(&bin, "").unwrap();
        match plan(&project(root), &request) {
            Ok(p) => {
                assert_eq!(p.program, "perf");
                assert_eq!(p.format, CaptureFormat::PerfScript);
                let dash = p.args.iter().position(|a| a == "--").unwrap();
                assert_eq!(p.args[dash + 1], bin.display().to_string());
                assert_eq!(p.args.last().unwrap(), "5");
                assert!(p.args.contains(&"dwarf,16384".to_owned()));
                assert_eq!(p.convert.unwrap().program, "perf");
            }
            // Other platforms, or a kernel that forbids it: the reason.
            Err(e) => {
                let e = e.to_string();
                assert!(
                    e.contains("Linux perf") || e.contains("perf_event_paranoid"),
                    "{e}"
                );
            }
        }
    }
}
