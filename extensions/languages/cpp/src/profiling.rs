//! CPU profiling of C and C++ programs with Linux `perf` (Phase 3 033),
//! through the shared native plan ([`perf_plan`]). The target is a built
//! executable: its path, or its name in a usual build folder. Source
//! lines need debug information (`-g`, or CMake's `Debug` or
//! `RelWithDebInfo`). Nothing is built here.
//!
//! Allocation profiles (P4-025) run the same binary under Valgrind Massif
//! through the shared [`massif_plan`] (Linux only).

use std::path::PathBuf;

use ide_language_api::prelude::*;
use ide_language_api::profiling::{
    ProfileKind, ProfilePlan, ProfileRequest, massif_plan, perf_plan,
};

/// Folders searched for a named executable, two levels down at most.
const BUILD_FOLDERS: [&str; 4] = ["build", "builddir", "out", "cmake-build-debug"];

pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &ProfileRequest,
) -> Result<ProfilePlan, ProviderError> {
    let target = request.target.as_deref().ok_or_else(|| {
        ProviderError::Invalid("name the executable to profile (its path or name)".into())
    })?;
    let program = executable(project, request, target).ok_or_else(|| {
        ProviderError::Invalid(format!(
            "`{target}` has not been built (not found under {}); build it first",
            BUILD_FOLDERS.join(", ")
        ))
    })?;
    match request.kind {
        ProfileKind::Cpu => perf_plan(&program, &request.args, &request.folder),
        ProfileKind::Allocations => massif_plan(&program, &request.args, &request.folder),
    }
    .map_err(ProviderError::Invalid)
}

fn executable(
    project: &ProjectDescriptor,
    request: &ProfileRequest,
    target: &str,
) -> Option<PathBuf> {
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
    for folder in BUILD_FOLDERS {
        let base = project.root.join(folder);
        let mut level = vec![base];
        for _ in 0..3 {
            let mut next = Vec::new();
            for dir in &level {
                let candidate = dir.join(&name);
                if candidate.is_file() {
                    return Some(candidate);
                }
                if let Ok(entries) = std::fs::read_dir(dir) {
                    next.extend(
                        entries
                            .flatten()
                            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                            .map(|e| e.path())
                            .take(64),
                    );
                }
            }
            level = next;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn project(root: &Path) -> ProjectDescriptor {
        ProjectDescriptor {
            id: "cpp#.".into(),
            provider: ProviderId::parse("sorite.cpp/project").unwrap(),
            root: root.to_path_buf(),
            language: LanguageId::new("cpp"),
            targets: Vec::new(),
            model: Default::default(),
            toolchain: None,
        }
    }

    #[test]
    fn a_built_executable_is_found_in_a_build_folder_or_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let request = ProfileRequest {
            target: Some("hot".into()),
            args: Vec::new(),
            cwd: root.to_path_buf(),
            folder: root.join("capture"),
            kind: Default::default(),
        };
        let e = plan(&project(root), &request).unwrap_err().to_string();
        assert!(e.contains("has not been built"), "{e}");
        let exe = root
            .join("build/src")
            .join(format!("hot{}", std::env::consts::EXE_SUFFIX));
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        assert_eq!(executable(&project(root), &request, "hot"), Some(exe));
    }
}
