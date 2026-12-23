//! CPU profiling with py-spy (Phase 3 033), a sampling profiler for
//! CPython (MIT) that the person installs (`pip install py-spy`). It
//! starts the program with the project's interpreter, samples it from
//! outside without changing it, and writes a speedscope file when the
//! program exits. Frames carry the file and line, so nothing has to be
//! located.
//!
//! py-spy reads the program's memory. On Linux the program is py-spy's
//! own child, which needs no extra privilege under the default Yama
//! setting; Sorite never asks for more (no `sudo`, no attaching to other
//! processes). On macOS py-spy needs root, so a profile there fails with
//! py-spy's own message.
//!
//! Allocation profiles (P4-025) use memray (Apache-2.0), installed in the
//! project's interpreter (`pip install memray`): the script runs under
//! `python -m memray run`, and `memray transform speedscope` turns the
//! capture into speedscope with byte weights, at the moment of peak heap
//! use. memray runs on Linux and macOS only.

use ide_language_api::prelude::*;
use ide_language_api::profiling::{
    CAPTURE_PLACEHOLDER, CaptureFormat, ProfileConversion, ProfileKind, ProfilePlan, ProfileRequest,
};

/// The capture's file name inside the host's folder.
const CAPTURE: &str = "profile.speedscope.json";
/// Samples per second (py-spy's default is 100).
const RATE: &str = "250";
/// memray's capture, and its speedscope conversion.
const MEMRAY_CAPTURE: &str = "memray.bin";
const MEMRAY_SPEEDSCOPE: &str = "memray.speedscope.json";
const MEMRAY_INSTALL: &str =
    "memray in the project's interpreter (`pip install memray`, Linux or macOS)";

pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &ProfileRequest,
) -> Result<ProfilePlan, ProviderError> {
    let target = request
        .target
        .as_deref()
        .ok_or_else(|| ProviderError::Invalid("name the script to profile (a .py file)".into()))?;
    if !target.ends_with(".py") {
        return Err(ProviderError::Invalid(format!(
            "`{target}` is not a Python script; py-spy profiles .py files"
        )));
    }
    let script = [request.cwd.join(target), project.root.join(target)]
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| ProviderError::Invalid(format!("`{target}` does not exist")))?;
    // The selected interpreter, else the project's `.venv`, as for its
    // dependencies.
    let interpreter = crate::dependencies::interpreter(project);
    if request.kind == ProfileKind::Allocations {
        return memray(project, request, &interpreter, &script);
    }
    let capture = request.folder.join(CAPTURE);
    let mut args = vec![
        "record".to_owned(),
        "--format".into(),
        "speedscope".into(),
        "--rate".into(),
        RATE.into(),
        "--output".into(),
        capture.display().to_string(),
        "--".into(),
        interpreter.display().to_string(),
        script.display().to_string(),
    ];
    args.extend(request.args.iter().cloned());
    Ok(ProfilePlan {
        profiler: "py-spy".into(),
        program: "py-spy".into(),
        args,
        env: crate::providers::python_env(project).into_iter().collect(),
        capture,
        format: CaptureFormat::Speedscope,
        capture_on_stop: false,
        requires: "py-spy on the PATH (`pip install py-spy`); on macOS py-spy must run as root, which Sorite never does".into(),
        convert: None,
    })
}

fn memray(
    project: &ProjectDescriptor,
    request: &ProfileRequest,
    interpreter: &std::path::Path,
    script: &std::path::Path,
) -> Result<ProfilePlan, ProviderError> {
    if cfg!(windows) {
        return Err(ProviderError::Invalid(
            "allocation profiles of Python use memray, which does not run on Windows".into(),
        ));
    }
    let capture = request.folder.join(MEMRAY_CAPTURE);
    let output = request.folder.join(MEMRAY_SPEEDSCOPE);
    let mut args = vec![
        "-m".to_owned(),
        "memray".into(),
        "run".into(),
        "--quiet".into(),
        "--force".into(),
        "--output".into(),
        capture.display().to_string(),
        script.display().to_string(),
    ];
    args.extend(request.args.iter().cloned());
    let interpreter = interpreter.display().to_string();
    Ok(ProfilePlan {
        profiler: "memray".into(),
        program: interpreter.clone(),
        args,
        env: crate::providers::python_env(project).into_iter().collect(),
        capture,
        format: CaptureFormat::Speedscope,
        capture_on_stop: false,
        requires: MEMRAY_INSTALL.into(),
        convert: Some(ProfileConversion {
            program: interpreter,
            args: vec![
                "-m".into(),
                "memray".into(),
                "transform".into(),
                "speedscope".into(),
                "--force".into(),
                "--output".into(),
                output.display().to_string(),
                CAPTURE_PLACEHOLDER.into(),
            ],
            requires: MEMRAY_INSTALL.into(),
            output: Some(output),
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn project(root: &Path) -> ProjectDescriptor {
        ProjectDescriptor {
            id: "python#.".into(),
            provider: ProviderId::parse("sorite.python/project").unwrap(),
            root: root.to_path_buf(),
            language: LanguageId::new("python"),
            targets: Vec::new(),
            model: Default::default(),
            toolchain: Some(PathBuf::from("/venv/bin/python")),
        }
    }

    #[test]
    fn a_script_runs_under_py_spy_with_the_projects_interpreter() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("hot.py"), "1").unwrap();
        let request = ProfileRequest {
            target: Some("hot.py".into()),
            args: vec!["--fast".into()],
            cwd: dir.path().to_path_buf(),
            folder: dir.path().join("capture"),
            kind: Default::default(),
        };
        let p = plan(&project(dir.path()), &request).unwrap();
        assert_eq!(p.program, "py-spy");
        assert_eq!(p.format, CaptureFormat::Speedscope);
        assert_eq!(p.capture, dir.path().join("capture").join(CAPTURE));
        let dash = p.args.iter().position(|a| a == "--").unwrap();
        assert_eq!(p.args[dash + 1], "/venv/bin/python");
        assert!(p.args[dash + 2].ends_with("hot.py"));
        assert_eq!(p.args.last().unwrap(), "--fast");
        assert!(p.env.iter().any(|(k, _)| k == "PYTHONUNBUFFERED"));
        let alloc = ProfileRequest {
            kind: ProfileKind::Allocations,
            ..request.clone()
        };
        match plan(&project(dir.path()), &alloc) {
            Ok(p) => {
                assert_eq!(p.program, "/venv/bin/python");
                assert_eq!(&p.args[..3], ["-m", "memray", "run"]);
                let c = p.convert.unwrap();
                assert_eq!(
                    c.output,
                    Some(dir.path().join("capture").join(MEMRAY_SPEEDSCOPE))
                );
                assert_eq!(c.args.last().unwrap(), CAPTURE_PLACEHOLDER);
            }
            Err(e) => assert!(cfg!(windows) && e.to_string().contains("Windows")),
        }
        for (bad, why) in [
            (None, "name the script"),
            (Some("hot.rb"), "not a Python script"),
            (Some("missing.py"), "does not exist"),
        ] {
            let r = ProfileRequest {
                target: bad.map(Into::into),
                ..request.clone()
            };
            let e = plan(&project(dir.path()), &r).unwrap_err().to_string();
            assert!(e.contains(why), "{bad:?}: {e}");
        }
    }
}
