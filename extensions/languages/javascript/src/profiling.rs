//! CPU profiling with Node's built-in V8 profiler (`--cpu-prof`), which
//! writes a Chrome `.cpuprofile` when the program exits (Phase 3 031).
//! Node writes it only on a normal exit, so a stopped run leaves none.
//! TypeScript (Phase 3 033) runs through Node's own type stripping
//! (Node 22.6 or later), which keeps every position, so frames open at
//! the right line of the `.ts` file; nothing is compiled first.
//!
//! Allocation profiles (P4-025) use Node's sampling heap profiler
//! (`--heap-prof`): a `.heapprofile` of the sampled allocations still
//! live when the program exits, by allocation stack.

use ide_language_api::prelude::*;
use ide_language_api::profiling::{CaptureFormat, ProfileKind, ProfilePlan, ProfileRequest};

/// The capture's file name inside the host's folder.
pub(crate) const CAPTURE: &str = "profile.cpuprofile";
/// The allocation capture's file name.
pub(crate) const HEAP_CAPTURE: &str = "profile.heapprofile";
/// Average bytes between heap samples (V8's default is 512 KiB).
const HEAP_INTERVAL: &str = "32768";
/// Sampling interval in microseconds (V8's default is 1000).
const INTERVAL_US: &str = "500";

fn script(target: &str) -> bool {
    [".js", ".mjs", ".cjs"].iter().any(|e| target.ends_with(e)) || typescript(target)
}

fn typescript(target: &str) -> bool {
    [".ts", ".mts", ".cts"].iter().any(|e| target.ends_with(e))
}

pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &ProfileRequest,
) -> Result<ProfilePlan, ProviderError> {
    let target = request.target.as_deref().ok_or_else(|| {
        ProviderError::Invalid(
            "name the script to profile (a .js, .mjs, .cjs, .ts, .mts or .cts file)".into(),
        )
    })?;
    if !script(target) {
        return Err(ProviderError::Invalid(format!(
            "`{target}` is not a JavaScript or TypeScript file"
        )));
    }
    let path = request.cwd.join(target);
    let path = if path.is_file() {
        path
    } else {
        project.root.join(target)
    };
    if !path.is_file() {
        return Err(ProviderError::Invalid(format!("`{target}` does not exist")));
    }
    let heap = request.kind == ProfileKind::Allocations;
    let (capture, format, profiler) = if heap {
        (
            HEAP_CAPTURE,
            CaptureFormat::V8HeapProfile,
            "Node --heap-prof",
        )
    } else {
        (CAPTURE, CaptureFormat::ChromeCpuProfile, "Node --cpu-prof")
    };
    let mut args = if heap {
        vec![
            "--heap-prof".to_owned(),
            "--heap-prof-dir".to_owned(),
            request.folder.display().to_string(),
            "--heap-prof-name".to_owned(),
            HEAP_CAPTURE.to_owned(),
            "--heap-prof-interval".to_owned(),
            HEAP_INTERVAL.to_owned(),
        ]
    } else {
        vec![
            "--cpu-prof".to_owned(),
            "--cpu-prof-dir".to_owned(),
            request.folder.display().to_string(),
            "--cpu-prof-name".to_owned(),
            CAPTURE.to_owned(),
            "--cpu-prof-interval".to_owned(),
            INTERVAL_US.to_owned(),
        ]
    };
    if typescript(target) {
        args.push("--experimental-strip-types".into());
    }
    args.push(path.display().to_string());
    args.extend(request.args.iter().cloned());
    Ok(ProfilePlan {
        profiler: profiler.into(),
        program: "node".into(),
        args,
        env: Vec::new(),
        capture: request.folder.join(capture),
        format,
        capture_on_stop: false,
        requires: if typescript(target) {
            "Node.js 22.6 or later on the PATH (TypeScript runs through its type stripping)".into()
        } else {
            "Node.js 12 or later on the PATH".into()
        },
        convert: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn project(root: &Path) -> ProjectDescriptor {
        ProjectDescriptor {
            id: "js#.".into(),
            provider: ProviderId::parse("sorite.javascript/tasks").unwrap(),
            root: root.to_path_buf(),
            language: LanguageId::new("javascript"),
            targets: Vec::new(),
            model: Default::default(),
            toolchain: None,
        }
    }

    #[test]
    fn a_script_runs_under_the_v8_profiler_into_the_hosts_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.js"), "1").unwrap();
        let folder = dir.path().join("capture");
        let request = ProfileRequest {
            target: Some("main.js".into()),
            args: vec!["--fast".into()],
            cwd: dir.path().to_path_buf(),
            folder: folder.clone(),
            kind: Default::default(),
        };
        let plan = plan(&project(dir.path()), &request).unwrap();
        assert_eq!(plan.program, "node");
        assert_eq!(plan.format, CaptureFormat::ChromeCpuProfile);
        assert_eq!(plan.capture, folder.join(CAPTURE));
        assert!(!plan.capture_on_stop);
        assert_eq!(plan.args[0], "--cpu-prof");
        assert!(plan.args.contains(&folder.display().to_string()));
        assert_eq!(plan.args.last().unwrap(), "--fast");
        std::fs::write(dir.path().join("main.ts"), "1").unwrap();
        let ts = ProfileRequest {
            target: Some("main.ts".into()),
            ..request.clone()
        };
        let p = super::plan(&project(dir.path()), &ts).unwrap();
        let strip = p
            .args
            .iter()
            .position(|a| a == "--experimental-strip-types")
            .unwrap();
        assert!(p.args[strip + 1].ends_with("main.ts"));
        assert!(p.requires.contains("22.6"));
        let heap = ProfileRequest {
            kind: ProfileKind::Allocations,
            ..request.clone()
        };
        let p = super::plan(&project(dir.path()), &heap).unwrap();
        assert_eq!(p.args[0], "--heap-prof");
        assert_eq!(p.format, CaptureFormat::V8HeapProfile);
        assert_eq!(p.capture, folder.join(HEAP_CAPTURE));
        for bad in [None, Some("main.py"), Some("missing.js")] {
            let r = ProfileRequest {
                target: bad.map(Into::into),
                ..request.clone()
            };
            assert!(super::plan(&project(dir.path()), &r).is_err(), "{bad:?}");
        }
    }
}
