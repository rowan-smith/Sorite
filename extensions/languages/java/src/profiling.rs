//! CPU profiling with Java Flight Recorder, built into the JDK (Phase 3
//! 032). The program runs with `-XX:StartFlightRecording`, which writes a
//! recording when the JVM exits; the JDK's own `jfr` tool then prints its
//! execution samples as JSON for the host to read (contract 3.9). Frames
//! carry a class, a method and a line; they are located in the project's
//! sources by package and file name, as stack traces are.
//!
//! What can be profiled: a single-file program (`Main.java`, run by the
//! source launcher), a jar (`app.jar`), or a main class of a built
//! project (`shop.App`, from `target/classes` or
//! `build/classes/java/main`). Nothing is built here: a class that has
//! not been built is refused with the reason.
//!
//! The same recording gives allocation profiles (P4-025): its
//! `jdk.ObjectAllocationSample` events, each weighted with the bytes it
//! stands for. GC pauses and lock waits (`jdk.GarbageCollection`,
//! `jdk.JavaMonitorEnter`) are printed with either kind as the profile's
//! timeline.

use std::path::{Path, PathBuf};

use ide_language_api::prelude::*;
use ide_language_api::profiling::{
    CAPTURE_PLACEHOLDER, CaptureFormat, FrameQuery, FrameSource, ProfileConversion, ProfileKind,
    ProfilePlan, ProfileRequest,
};

/// The recording's file name inside the host's folder.
pub(crate) const CAPTURE: &str = "recording.jfr";
/// Where Maven and Gradle put a project's main classes.
const CLASS_FOLDERS: [&str; 2] = ["target/classes", "build/classes/java/main"];
/// Classes of the runtime itself, never in the project.
const RUNTIME_PACKAGES: [&str; 5] = ["java.", "javax.", "jdk.", "sun.", "com.sun."];

pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &ProfileRequest,
) -> Result<ProfilePlan, ProviderError> {
    let target = request.target.as_deref().ok_or_else(|| {
        ProviderError::Invalid(
            "name what to profile: a .java file, a .jar, or a built main class".into(),
        )
    })?;
    let existing = |name: &str| {
        [request.cwd.join(name), project.root.join(name)]
            .into_iter()
            .find(|p| p.is_file())
    };
    let capture = request.folder.join(CAPTURE);
    let mut args = vec![format!(
        "-XX:StartFlightRecording=filename={},settings=profile",
        capture.display()
    )];
    if target.ends_with(".java") || target.ends_with(".jar") {
        let path = existing(target)
            .ok_or_else(|| ProviderError::Invalid(format!("`{target}` does not exist")))?;
        if target.ends_with(".jar") {
            args.push("-jar".into());
        }
        args.push(path.display().to_string());
    } else if is_class_name(target) {
        let classes = CLASS_FOLDERS
            .iter()
            .map(|f| project.root.join(f))
            .find(|f| {
                f.join(format!("{}.class", target.replace('.', "/")))
                    .is_file()
            })
            .ok_or_else(|| {
                ProviderError::Invalid(format!(
                    "{target} has not been built (no {} under target/classes or build/classes/java/main); build the project first",
                    format_args!("{}.class", target.replace('.', "/"))
                ))
            })?;
        args.push("-cp".into());
        args.push(classes.display().to_string());
        args.push(target.to_owned());
    } else {
        return Err(ProviderError::Invalid(format!(
            "`{target}` is not a .java file, a .jar or a main class name"
        )));
    }
    args.extend(request.args.iter().cloned());
    Ok(ProfilePlan {
        profiler: match request.kind {
            ProfileKind::Cpu => "Java Flight Recorder",
            ProfileKind::Allocations => "Java Flight Recorder (allocations)",
        }
        .into(),
        program: "java".into(),
        args,
        env: Vec::new(),
        capture,
        format: CaptureFormat::JfrJson,
        // The recording is written when the JVM shuts down; a program
        // that is killed writes none.
        capture_on_stop: false,
        requires: "a JDK 11 or later (java and jfr)".into(),
        convert: Some(ProfileConversion {
            program: "jfr".into(),
            args: vec![
                "print".into(),
                "--json".into(),
                "--events".into(),
                match request.kind {
                    ProfileKind::Cpu => {
                        "jdk.ExecutionSample,jdk.GarbageCollection,jdk.JavaMonitorEnter"
                    }
                    ProfileKind::Allocations => {
                        "jdk.ObjectAllocationSample,jdk.GarbageCollection,jdk.JavaMonitorEnter"
                    }
                }
                .into(),
                CAPTURE_PLACEHOLDER.into(),
            ],
            requires: "the JDK's jfr tool (JDK 11 or later) on the PATH".into(),
            output: None,
        }),
    })
}

/// `shop.App`, `App`: Java identifiers joined by dots.
fn is_class_name(text: &str) -> bool {
    !text.is_empty()
        && text.split('.').all(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
                && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        })
}

/// The source of each `package.Class.method` frame: the top-level
/// class's file under a source root of the project (or, for a
/// single-file program, that file). Runtime classes and lambdas' hidden
/// classes are not looked for.
pub(crate) fn locate(
    project: &ProjectDescriptor,
    request: &ProfileRequest,
    frames: &[FrameQuery],
) -> Vec<Option<FrameSource>> {
    let roots = crate::tasks::source_roots(&project.root);
    let single = request
        .target
        .as_deref()
        .filter(|t| t.ends_with(".java"))
        .and_then(|t| {
            [request.cwd.join(t), project.root.join(t)]
                .into_iter()
                .find(|p| p.is_file())
        });
    let mut cache: std::collections::HashMap<String, Option<PathBuf>> =
        std::collections::HashMap::new();
    frames
        .iter()
        .map(|frame| {
            let class = frame.name.rsplit_once('.')?.0;
            if RUNTIME_PACKAGES.iter().any(|p| class.starts_with(p)) {
                return None;
            }
            let path = cache
                .entry(class.to_owned())
                .or_insert_with(|| source_of(&roots, single.as_deref(), class))
                .clone()?;
            Some(FrameSource {
                path,
                line: frame.line,
            })
        })
        .collect()
}

fn source_of(roots: &[PathBuf], single: Option<&Path>, class: &str) -> Option<PathBuf> {
    let (package, simple) = class.rsplit_once('.').unwrap_or(("", class));
    // Nested and local classes live in their top-level class's file.
    let top = simple.split('$').next().filter(|s| !s.is_empty())?;
    let file = format!("{top}.java");
    let rel = if package.is_empty() {
        PathBuf::from(&file)
    } else {
        PathBuf::from(package.replace('.', "/")).join(&file)
    };
    roots
        .iter()
        .map(|r| r.join(&rel))
        .find(|p| p.is_file())
        .or_else(|| {
            // The source launcher runs one file whatever its classes are
            // called; its first class is usually named after it.
            single
                .filter(|s| package.is_empty() && s.file_name() == Some(file.as_ref()))
                .map(Path::to_path_buf)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project(root: &Path) -> ProjectDescriptor {
        ProjectDescriptor {
            id: "java#.".into(),
            provider: ProviderId::parse("sorite.java/project").unwrap(),
            root: root.to_path_buf(),
            language: LanguageId::new("java"),
            targets: Vec::new(),
            model: Default::default(),
            toolchain: None,
        }
    }

    fn request(root: &Path, target: Option<&str>) -> ProfileRequest {
        ProfileRequest {
            target: target.map(Into::into),
            args: vec!["--fast".into()],
            cwd: root.to_path_buf(),
            folder: root.join("capture"),
            kind: Default::default(),
        }
    }

    #[test]
    fn files_jars_and_built_classes_run_under_the_flight_recorder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("Hot.java"), "class Hot {}").unwrap();
        fs::write(root.join("app.jar"), "PK").unwrap();
        fs::create_dir_all(root.join("target/classes/shop")).unwrap();
        fs::write(root.join("target/classes/shop/App.class"), "").unwrap();

        let p = plan(&project(root), &request(root, Some("Hot.java"))).unwrap();
        assert_eq!(p.program, "java");
        assert_eq!(p.format, CaptureFormat::JfrJson);
        assert_eq!(p.capture, root.join("capture").join(CAPTURE));
        assert!(p.args[0].starts_with("-XX:StartFlightRecording=filename="));
        assert!(p.args[0].contains("settings=profile"));
        assert_eq!(p.args[1], root.join("Hot.java").display().to_string());
        assert_eq!(p.args.last().unwrap(), "--fast");
        let convert = p.convert.unwrap();
        assert_eq!(convert.program, "jfr");
        assert_eq!(convert.args.last().unwrap(), CAPTURE_PLACEHOLDER);

        let mut alloc = request(root, Some("Hot.java"));
        alloc.kind = ProfileKind::Allocations;
        let p = plan(&project(root), &alloc).unwrap();
        let events = &p.convert.unwrap().args[3];
        assert!(events.starts_with("jdk.ObjectAllocationSample"), "{events}");

        let p = plan(&project(root), &request(root, Some("app.jar"))).unwrap();
        assert_eq!(p.args[1], "-jar");

        let p = plan(&project(root), &request(root, Some("shop.App"))).unwrap();
        assert_eq!(p.args[1], "-cp");
        assert_eq!(Path::new(&p.args[2]), root.join("target").join("classes"));
        assert_eq!(p.args[3], "shop.App");

        for (bad, why) in [
            (None, "name what"),
            (Some("Missing.java"), "does not exist"),
            (Some("shop.Other"), "has not been built"),
            (Some("not a class!"), "is not a .java file"),
        ] {
            let e = plan(&project(root), &request(root, bad))
                .unwrap_err()
                .to_string();
            assert!(e.contains(why), "{bad:?}: {e}");
        }
    }

    #[test]
    fn frames_are_found_by_package_and_top_level_class_only_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src/main/java/shop")).unwrap();
        fs::write(root.join("src/main/java/shop/App.java"), "").unwrap();
        fs::write(root.join("Hot.java"), "").unwrap();
        let q = |name: &str, line| FrameQuery {
            name: name.into(),
            line,
        };
        let frames = [
            q("shop.App.run", Some(12)),
            q("shop.App$Worker.call", Some(30)),
            q("shop.App$$Lambda.0x1234.apply", None),
            q("java.util.ArrayList.add", Some(1)),
            q("shop.Missing.run", Some(1)),
            q("Hot.spin", Some(5)),
            q("noclass", None),
        ];
        let found = locate(&project(root), &request(root, Some("Hot.java")), &frames);
        let app = root.join("src/main/java/shop/App.java");
        assert_eq!(
            found,
            vec![
                Some(FrameSource {
                    path: app.clone(),
                    line: Some(12)
                }),
                Some(FrameSource {
                    path: app,
                    line: Some(30)
                }),
                None,
                None,
                None,
                Some(FrameSource {
                    path: root.join("Hot.java"),
                    line: Some(5)
                }),
                None,
            ]
        );
    }
}
