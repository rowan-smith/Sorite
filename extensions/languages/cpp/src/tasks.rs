//! C and C++ tasks: CMake configure, build, test and run per
//! configuration (and per preset), Meson setup, compile, test and run,
//! explicit Make targets, and compiling and running standalone sources.
//! Each task is a typed command (program and arguments, never a shell
//! string). Output becomes compiler problems (GCC, Clang, MSVC),
//! sanitizer reports (AddressSanitizer, UndefinedBehaviorSanitizer,
//! ThreadSanitizer, LeakSanitizer) at the first frame in the project,
//! GoogleTest results and CTest or Meson JUnit results, and the
//! executables a build produced (from CMake's File API or Meson's
//! introspection, never guessed from file names).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use regex::Regex;

use crate::model;
use crate::msvc;
use crate::providers::{CONFIGURATIONS, System, build_dir, cxx_for, id, makefile};
use crate::read_small;
use ide_language_api::prelude::{
    BuildArtifact, Invocation, LanguageProvider, OutputParser, OutputStream, ParsedItem,
    Preparation, ProjectDescriptor, ProviderError, ProviderId, ProviderRole, TargetKind,
    TaskAction, TaskDescriptor, TaskDiagnostic, TaskOptions, TaskPlan, TaskSeverity, TestOutcome,
    TestResult,
};

/// Largest test report read.
const MAX_REPORT_BYTES: u64 = 16 * 1024 * 1024;
/// Test results kept per run.
const MAX_RESULTS: usize = 20_000;
/// Lines kept for one failure's message.
const MAX_FAILURE_LINES: usize = 12;

const SANITIZE: &str = "-fsanitize=address,undefined";

/// A path as a CMake `-D` value: forward slashes, since CMake reads some
/// cache values (`CMAKE_RC_COMPILER`) as CMake code, where `\P` in
/// `C:\Program Files` is an invalid escape.
fn cmake_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[derive(Debug)]
pub(crate) struct CppTasks {
    id: ProviderId,
}

impl CppTasks {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.cpp/tasks"),
        }
    }
}

fn cmake_build_type(config: &str) -> &'static str {
    match config {
        "Release" => "Release",
        _ => "Debug",
    }
}

fn make_action(target: &str) -> TaskAction {
    match target {
        "test" | "check" | "tests" => TaskAction::Test,
        _ => TaskAction::Build,
    }
}

fn targets_of(project: &ProjectDescriptor, kinds: &[TargetKind]) -> Vec<String> {
    project
        .targets
        .iter()
        .filter(|t| kinds.contains(&t.kind))
        .map(|t| t.name.clone())
        .collect()
}

impl LanguageProvider for CppTasks {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[
            ProviderRole::Tasks,
            ProviderRole::Tests,
            ProviderRole::Profiling,
        ]
    }
    fn profile(
        &self,
        project: &ProjectDescriptor,
        request: &ide_language_api::profiling::ProfileRequest,
    ) -> Result<ide_language_api::profiling::ProfilePlan, ProviderError> {
        crate::profiling::plan(project, request)
    }
    fn test_files(
        &self,
        project: &ProjectDescriptor,
        snapshot: &ide_language_api::prelude::WorkspaceSnapshot,
    ) -> Vec<ide_language_api::testing::TestFile> {
        crate::testing::test_files(project, snapshot)
    }
    fn discover_tests(
        &self,
        _project: &ProjectDescriptor,
        source: &ide_language_api::testing::TestSource,
    ) -> Vec<ide_language_api::testing::TestItem> {
        crate::testing::discover(source.path, source.text)
    }
    fn resolve_tests(
        &self,
        project: &ProjectDescriptor,
        request: &ide_language_api::testing::TestRequest,
    ) -> Result<TaskPlan, ProviderError> {
        crate::testing::plan(project, request)
    }
    fn agent_tests(
        &self,
        project: &ProjectDescriptor,
        request: Option<&ide_language_api::testing::TestRequest>,
        variables: &ide_language_api::build_definition::BuildVariables<'_>,
    ) -> Result<ide_language_api::build_definition::AgentTests, ProviderError> {
        crate::testing::agent_plan(project, request, variables)
    }
    fn debug_tests(
        &self,
        project: &ProjectDescriptor,
        selection: &ide_language_api::testing::TestSelection,
    ) -> Result<ide_language_api::testing::TestDebug, ProviderError> {
        crate::testing::debug_plan(project, selection)
    }
    fn coverage(
        &self,
        project: &ProjectDescriptor,
        folder: &std::path::Path,
    ) -> Result<ide_language_api::testing::CoverageSetup, ProviderError> {
        crate::testing::coverage(project, folder)
    }

    /// The compiler's warnings (and clang-tidy run by the build, where configured).
    fn workspace_analysis_action(&self) -> Option<TaskAction> {
        Some(TaskAction::Build)
    }

    fn tasks(&self, project: &ProjectDescriptor) -> Result<Vec<TaskDescriptor>, ProviderError> {
        let task = |id: String, label: String, target: Option<String>, action| TaskDescriptor {
            id,
            label,
            provider: self.id.clone(),
            project: project.id.clone(),
            target,
            action,
        };
        let mut tasks = Vec::new();
        match System::of(project) {
            Some(System::Cmake) => {
                for (config, dir) in CONFIGURATIONS {
                    tasks.push(task(
                        format!("cmake:configure:{config}"),
                        format!("CMake: configure {config} ({dir})"),
                        None,
                        TaskAction::Restore,
                    ));
                    tasks.push(task(
                        format!("cmake:build:{config}"),
                        format!("CMake: build {config}"),
                        None,
                        TaskAction::Build,
                    ));
                    tasks.push(task(
                        format!("cmake:test:{config}"),
                        format!("CTest: {config}"),
                        None,
                        TaskAction::Test,
                    ));
                }
                for name in targets_of(
                    project,
                    &[TargetKind::Binary, TargetKind::Library, TargetKind::Test],
                ) {
                    tasks.push(task(
                        format!("cmake:target:Debug:{name}"),
                        format!("CMake: build {name} (Debug)"),
                        Some(name.clone()),
                        TaskAction::Build,
                    ));
                }
                for name in targets_of(project, &[TargetKind::Binary, TargetKind::Test]) {
                    tasks.push(task(
                        format!("cmake:run:{name}"),
                        format!("Run {name} (Debug)"),
                        Some(name.clone()),
                        TaskAction::Run,
                    ));
                }
                if let Ok(Some(presets)) = model::read_presets(&project.root) {
                    for (name, display, _) in &presets.configure {
                        tasks.push(task(
                            format!("cmake:preset:{name}"),
                            format!(
                                "CMake: configure preset {}",
                                display.as_deref().unwrap_or(name)
                            ),
                            None,
                            TaskAction::Restore,
                        ));
                    }
                    for name in &presets.build {
                        tasks.push(task(
                            format!("cmake:build-preset:{name}"),
                            format!("CMake: build preset {name}"),
                            None,
                            TaskAction::Build,
                        ));
                    }
                    for name in &presets.test {
                        tasks.push(task(
                            format!("cmake:test-preset:{name}"),
                            format!("CTest: preset {name}"),
                            None,
                            TaskAction::Test,
                        ));
                    }
                }
            }
            Some(System::Meson) => {
                tasks.push(task(
                    "meson:setup".into(),
                    "Meson: set up (build)".into(),
                    None,
                    TaskAction::Restore,
                ));
                tasks.push(task(
                    "meson:compile".into(),
                    "Meson: compile".into(),
                    None,
                    TaskAction::Build,
                ));
                tasks.push(task(
                    "meson:test".into(),
                    "Meson: test".into(),
                    None,
                    TaskAction::Test,
                ));
                for name in targets_of(project, &[TargetKind::Binary, TargetKind::Test]) {
                    if name != "meson tests" {
                        tasks.push(task(
                            format!("meson:run:{name}"),
                            format!("Run {name}"),
                            Some(name.clone()),
                            TaskAction::Run,
                        ));
                    }
                }
            }
            Some(System::Make) => {
                if let Some(text) = makefile(&project.root).and_then(|p| read_small(&p)) {
                    for target in model::make_targets(&text) {
                        tasks.push(task(
                            format!("make:{target}"),
                            format!("make {target}"),
                            None,
                            make_action(&target),
                        ));
                    }
                }
            }
            Some(System::Standalone) => {
                for file in targets_of(project, &[TargetKind::Binary]) {
                    tasks.push(task(
                        format!("cc:build:{file}"),
                        format!("Compile {file}"),
                        Some(file.clone()),
                        TaskAction::Build,
                    ));
                    tasks.push(task(
                        format!("cc:asan:{file}"),
                        format!("Compile {file} with sanitizers"),
                        Some(file.clone()),
                        TaskAction::Build,
                    ));
                    tasks.push(task(
                        format!("cc:run:{file}"),
                        format!("Run {file}"),
                        Some(file.clone()),
                        TaskAction::Run,
                    ));
                }
            }
            Some(System::Database) | None => {}
        }
        Ok(tasks)
    }

    /// CMake, in the build folders Sorite sets up.
    fn builds_configurations(&self, project: &ProjectDescriptor) -> bool {
        System::of(project) == Some(System::Cmake)
            && project
                .model
                .configurations
                .iter()
                .any(|c| build_dir(c).is_some())
    }

    fn resolve_task_with(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
        options: &TaskOptions,
    ) -> Result<TaskPlan, ProviderError> {
        let Some(config) = &options.configuration else {
            return self.resolve_task(project, task);
        };
        if build_dir(config).is_none() {
            return Err(ProviderError::Invalid(format!(
                "`{config}` is a CMake preset: use the preset's own task and clear the build configuration"
            )));
        }
        let mut wanted = task.clone();
        let mut parts = task.id.splitn(4, ':');
        wanted.id = match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some("cmake"), Some(verb @ ("configure" | "build" | "test")), Some(_), None) => {
                format!("cmake:{verb}:{config}")
            }
            (Some("cmake"), Some("target"), Some(_), Some(name)) => {
                format!("cmake:target:{config}:{name}")
            }
            (Some("cmake"), Some("run"), Some(_), _) => {
                format!("cmake:run:@{config}:{}", &task.id["cmake:run:".len()..])
            }
            _ => return Err(options.refuse_configuration(config)),
        };
        self.resolve_task(project, &wanted)
    }

    fn resolve_task(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        let unknown = || ProviderError::Invalid(format!("unknown C or C++ task `{}`", task.id));
        let root = project.root.clone();
        let mut parser = CppParser::new(root.clone());
        let mut env = BTreeMap::new();
        let mut prepare = Vec::new();
        let tests: Vec<String> = targets_of(project, &[TargetKind::Test]);
        let selected = project.toolchain.clone();
        // Windows: MSVC (the default compiler there, or the selected one)
        // with the environment a Developer Command Prompt would give it.
        let msvc = if cfg!(windows) {
            let (program_files, kits) = msvc::system_folders();
            msvc::find(selected.as_deref(), &program_files, &kits)
        } else {
            None
        };
        let (program, args, cwd) = if let Some(config) = task.id.strip_prefix("cmake:configure:") {
            let dir = build_dir(config).ok_or_else(unknown)?;
            let build = root.join(dir);
            // Ask CMake (3.14+) for its codemodel: exact targets and
            // artifacts for discovery, run and debug.
            let query = model::file_api_query(&build);
            prepare.push(Preparation::EmptyFile(query));
            let mut args = vec![
                "-S".to_owned(),
                root.to_string_lossy().into_owned(),
                "-B".into(),
                build.to_string_lossy().into_owned(),
                format!("-DCMAKE_BUILD_TYPE={}", cmake_build_type(config)),
                "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON".into(),
            ];
            let fresh = !build.join("CMakeCache.txt").is_file();
            if let Some(m) = msvc.as_ref().filter(|_| fresh) {
                // Ninja (Visual Studio's own) rather than the Visual Studio
                // generator, so CMake writes the compile database clangd
                // reads; cl named, so a GCC on PATH is not picked instead.
                // An existing build folder keeps its generator.
                if let Some(ninja) = &m.ninja {
                    args.push("-G".into());
                    args.push("Ninja".into());
                    args.push(format!("-DCMAKE_MAKE_PROGRAM={}", cmake_path(ninja)));
                }
                args.push(format!("-DCMAKE_C_COMPILER={}", cmake_path(&m.cl)));
                args.push(format!("-DCMAKE_CXX_COMPILER={}", cmake_path(&m.cl)));
                if let Some(rc) = &m.rc {
                    args.push(format!("-DCMAKE_RC_COMPILER={}", cmake_path(rc)));
                }
                if let Some(mt) = &m.mt {
                    args.push(format!("-DCMAKE_MT={}", cmake_path(mt)));
                }
                // Errors with columns: CMake starts a new build folder's
                // flags from CFLAGS and CXXFLAGS (a user's are kept). Not
                // through `CL`, which ccache refuses.
                for var in ["CFLAGS", "CXXFLAGS"] {
                    let user = std::env::var(var).ok();
                    env.insert(var.into(), msvc::with_columns(user.as_deref()));
                }
            } else if let Some(c) = &selected {
                args.push(format!("-DCMAKE_C_COMPILER={}", cmake_path(c)));
                args.push(format!("-DCMAKE_CXX_COMPILER={}", cmake_path(&cxx_for(c))));
                if other_cmake_compiler(&build, c) {
                    // For another compiler CMake deletes its cache and
                    // starts over without this command's `-D` values. New
                    // caches start from these variables, so the build type
                    // and the compile database are kept.
                    env.insert("CMAKE_BUILD_TYPE".into(), cmake_build_type(config).into());
                    env.insert("CMAKE_EXPORT_COMPILE_COMMANDS".into(), "ON".into());
                    if config == "ASan" {
                        let flags = format!("{SANITIZE} -fno-omit-frame-pointer");
                        env.insert("CFLAGS".into(), flags.clone());
                        env.insert("CXXFLAGS".into(), flags);
                        env.insert("LDFLAGS".into(), SANITIZE.into());
                    }
                }
            }
            if config == "ASan" && msvc.is_some() {
                // MSVC's AddressSanitizer: no UBSan, and not with /RTC1,
                // which CMake's Debug flags have.
                for lang in ["C", "CXX"] {
                    args.push(format!(
                        "-DCMAKE_{lang}_FLAGS=/fsanitize=address {}",
                        msvc::COLUMNS
                    ));
                    args.push(format!("-DCMAKE_{lang}_FLAGS_DEBUG=/Zi /Ob0 /Od"));
                }
            } else if config == "ASan" {
                let flags = format!("{SANITIZE} -fno-omit-frame-pointer");
                args.push(format!("-DCMAKE_C_FLAGS={flags}"));
                args.push(format!("-DCMAKE_CXX_FLAGS={flags}"));
                args.push(format!("-DCMAKE_EXE_LINKER_FLAGS={SANITIZE}"));
                args.push(format!("-DCMAKE_SHARED_LINKER_FLAGS={SANITIZE}"));
            }
            parser.cwd = root.clone();
            (PathBuf::from("cmake"), args, root.clone())
        } else if let Some(config) = task.id.strip_prefix("cmake:build:") {
            let build = configured(&root, config)?;
            parser.cwd = build.clone();
            parser.artifacts = Artifacts::Codemodel {
                build: build.clone(),
                config: cmake_build_type(config).into(),
                tests,
                only: None,
            };
            (
                PathBuf::from("cmake"),
                vec![
                    "--build".into(),
                    build.to_string_lossy().into_owned(),
                    "--config".into(),
                    cmake_build_type(config).into(),
                ],
                root.clone(),
            )
        } else if let Some(rest) = task.id.strip_prefix("cmake:target:") {
            let (config, name) = rest.split_once(':').ok_or_else(unknown)?;
            if !project
                .targets
                .iter()
                .any(|t| t.name == name && t.kind != TargetKind::Package)
            {
                return Err(unknown());
            }
            let build = configured(&root, config)?;
            parser.cwd = build.clone();
            parser.artifacts = Artifacts::Codemodel {
                build: build.clone(),
                config: cmake_build_type(config).into(),
                tests,
                only: Some(name.to_owned()),
            };
            (
                PathBuf::from("cmake"),
                vec![
                    "--build".into(),
                    build.to_string_lossy().into_owned(),
                    "--config".into(),
                    cmake_build_type(config).into(),
                    "--target".into(),
                    name.to_owned(),
                ],
                root.clone(),
            )
        } else if let Some(config) = task.id.strip_prefix("cmake:test:") {
            let build = configured(&root, config)?;
            let report = report_path("ctest");
            parser.cwd = build.clone();
            parser.report = Some(Report {
                path: report.clone(),
                remove: true,
                since: None,
            });
            (
                PathBuf::from("ctest"),
                vec![
                    "--test-dir".into(),
                    build.to_string_lossy().into_owned(),
                    "-C".into(),
                    cmake_build_type(config).into(),
                    "--output-on-failure".into(),
                    "--output-junit".into(),
                    report.to_string_lossy().into_owned(),
                ],
                root.clone(),
            )
        } else if let Some(rest) = task.id.strip_prefix("cmake:run:") {
            // `@<configuration>:` comes from `resolve_task_with` only.
            let (config, name) = rest
                .strip_prefix('@')
                .and_then(|r| r.split_once(':'))
                .unwrap_or(("Debug", rest));
            if !targets_of(project, &[TargetKind::Binary, TargetKind::Test])
                .iter()
                .any(|t| t == name)
            {
                return Err(unknown());
            }
            let build = configured(&root, config)?;
            let program = model::read_codemodel(&build, Some(cmake_build_type(config)))
                .ok()
                .and_then(|targets| {
                    targets
                        .into_iter()
                        .find(|t| t.name == name && t.kind == "EXECUTABLE")
                })
                .and_then(|t| t.artifacts.into_iter().find(|a| a.is_file()))
                .ok_or_else(|| {
                    ProviderError::Failed(format!(
                        "{name} has not been built: run “CMake: build {config}” first"
                    ))
                })?;
            parser.tests_from_output = tests.iter().any(|t| t == name);
            let cwd = program
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or(root.clone());
            parser.cwd = cwd.clone();
            if let Some(path) = msvc.as_ref().and_then(msvc::run_path) {
                env.insert("PATH".into(), path);
            }
            (program, Vec::new(), cwd)
        } else if let Some(name) = task.id.strip_prefix("cmake:preset:") {
            preset_exists(&root, name, |p| {
                p.configure.iter().any(|(n, _, _)| n == name)
            })
            .then_some(())
            .ok_or_else(unknown)?;
            (
                PathBuf::from("cmake"),
                vec!["--preset".into(), name.to_owned()],
                root.clone(),
            )
        } else if let Some(name) = task.id.strip_prefix("cmake:build-preset:") {
            preset_exists(&root, name, |p| p.build.iter().any(|n| n == name))
                .then_some(())
                .ok_or_else(unknown)?;
            (
                PathBuf::from("cmake"),
                vec!["--build".into(), "--preset".into(), name.to_owned()],
                root.clone(),
            )
        } else if let Some(name) = task.id.strip_prefix("cmake:test-preset:") {
            preset_exists(&root, name, |p| p.test.iter().any(|n| n == name))
                .then_some(())
                .ok_or_else(unknown)?;
            let report = report_path("ctest");
            parser.report = Some(Report {
                path: report.clone(),
                remove: true,
                since: None,
            });
            (
                PathBuf::from("ctest"),
                vec![
                    "--preset".into(),
                    name.to_owned(),
                    "--output-on-failure".into(),
                    "--output-junit".into(),
                    report.to_string_lossy().into_owned(),
                ],
                root.clone(),
            )
        } else if task.id == "meson:setup" {
            let build = root.join("build");
            let mut args = vec!["setup".to_owned()];
            if build.join("meson-info").is_dir() {
                // Reconfiguring keeps the compiler the folder was set up
                // with, whatever is asked for; `--wipe` starts over with
                // the same options.
                let other = selected
                    .as_deref()
                    .is_some_and(|c| other_meson_compiler(&build, c));
                args.push(if other { "--wipe" } else { "--reconfigure" }.into());
            }
            args.push("build".into());
            if let Some(c) = &selected {
                env.insert("CC".into(), c.to_string_lossy().into_owned());
                env.insert("CXX".into(), cxx_for(c).to_string_lossy().into_owned());
            }
            (PathBuf::from("meson"), args, root.clone())
        } else if task.id == "meson:compile" {
            let build = meson_build(&root)?;
            parser.cwd = build.clone();
            parser.artifacts = Artifacts::Meson {
                build: build.clone(),
                tests,
            };
            (
                PathBuf::from("meson"),
                vec!["compile".into(), "-C".into(), "build".into()],
                root.clone(),
            )
        } else if task.id == "meson:test" {
            let build = meson_build(&root)?;
            parser.cwd = build.clone();
            parser.report = Some(Report {
                path: build.join("meson-logs").join("testlog.junit.xml"),
                remove: false,
                since: Some(SystemTime::now()),
            });
            (
                PathBuf::from("meson"),
                vec!["test".into(), "-C".into(), "build".into()],
                root.clone(),
            )
        } else if let Some(name) = task.id.strip_prefix("meson:run:") {
            let build = meson_build(&root)?;
            let program = model::read_meson_targets(&build)
                .ok()
                .and_then(|t| {
                    t.into_iter()
                        .find(|t| t.name == name && t.kind == "executable")
                })
                .and_then(|t| t.files.into_iter().find(|f| f.is_file()))
                .ok_or_else(|| {
                    ProviderError::Failed(format!(
                        "{name} has not been built: run “Meson: compile” first"
                    ))
                })?;
            let cwd = program
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or(root.clone());
            parser.cwd = cwd.clone();
            parser.tests_from_output = tests.iter().any(|t| t == name);
            (program, Vec::new(), cwd)
        } else if let Some(target) = task.id.strip_prefix("make:") {
            let listed = makefile(&root)
                .and_then(|p| read_small(&p))
                .is_some_and(|t| model::make_targets(&t).iter().any(|x| x == target));
            if !listed {
                return Err(unknown());
            }
            parser.cwd = root.clone();
            if let Some(c) = selected.as_ref().filter(|_| msvc.is_none()) {
                // Make's own rules use these; a Makefile that names its
                // compiler still wins.
                env.insert("CC".into(), c.to_string_lossy().into_owned());
                env.insert("CXX".into(), cxx_for(c).to_string_lossy().into_owned());
            }
            (PathBuf::from("make"), vec![target.to_owned()], root.clone())
        } else if let Some(file) = task
            .id
            .strip_prefix("cc:build:")
            .or_else(|| task.id.strip_prefix("cc:asan:"))
        {
            let sanitize = task.id.starts_with("cc:asan:");
            let source = standalone_source(project, file).ok_or_else(unknown)?;
            let output = standalone_output(&root, file, sanitize);
            if let Some(parent) = output.parent() {
                prepare.push(Preparation::Folder(parent.to_owned()));
            }
            let cpp = model::is_cpp_source(file);
            let compiler = match &selected {
                Some(c) if cpp => cxx_for(c),
                Some(c) => c.clone(),
                None if cfg!(windows) => PathBuf::from("cl"),
                None if cpp => PathBuf::from("c++"),
                None => PathBuf::from("cc"),
            };
            let compiler = match &msvc {
                Some(m) if msvc::is_cl(&compiler) => m.cl.clone(),
                _ => compiler,
            };
            let msvc = msvc::is_cl(&compiler);
            let mut args: Vec<String> = if msvc {
                vec![
                    "/nologo".into(),
                    "/Zi".into(),
                    "/EHsc".into(),
                    "/W4".into(),
                    msvc::COLUMNS.into(),
                ]
            } else {
                vec!["-g".into(), "-O0".into(), "-Wall".into(), "-Wextra".into()]
            };
            if sanitize {
                if msvc {
                    args.push("/fsanitize=address".into());
                } else {
                    args.push(SANITIZE.into());
                    args.push("-fno-omit-frame-pointer".into());
                }
            }
            if msvc {
                args.push(format!("/Fe:{}", output.display()));
                args.push(format!(
                    "/Fo:{}\\",
                    output.parent().unwrap_or(&root).display()
                ));
            } else {
                args.push("-o".into());
                args.push(output.to_string_lossy().into_owned());
            }
            args.push(source.to_string_lossy().into_owned());
            let cwd = source
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or(root.clone());
            parser.cwd = cwd.clone();
            parser.artifacts = Artifacts::Single {
                target: file.to_owned(),
                path: output,
                since: SystemTime::now(),
            };
            (compiler, args, cwd)
        } else if let Some(file) = task.id.strip_prefix("cc:run:") {
            standalone_source(project, file).ok_or_else(unknown)?;
            let program = [false, true]
                .into_iter()
                .map(|s| standalone_output(&root, file, s))
                .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
                .max_by_key(|(t, _)| *t)
                .map(|(_, p)| p)
                .ok_or_else(|| {
                    ProviderError::Failed(format!(
                        "{file} has not been compiled: run “Compile {file}” first"
                    ))
                })?;
            parser.cwd = root
                .join(file)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or(root.clone());
            if let Some(path) = msvc.as_ref().and_then(msvc::run_path) {
                env.insert("PATH".into(), path);
            }
            (program, Vec::new(), parser.cwd.clone())
        } else {
            return Err(unknown());
        };
        if let Some(m) = &msvc {
            // What the compiler, CMake, Meson and the linker read; a run
            // of a sanitized program finds its runtime next to cl.
            for (name, value) in m.variables() {
                env.entry(name).or_insert(value);
            }
        }
        if cfg!(target_os = "macos")
            && std::env::var_os("SDKROOT").is_none()
            && let Some(sdk) = macos_sdk(
                std::env::var_os("DEVELOPER_DIR").map(PathBuf::from),
                Path::new(XCODE_SELECT_LINK),
            )
        {
            env.insert("SDKROOT".into(), sdk.to_string_lossy().into_owned());
        }
        Ok(TaskPlan {
            prepare,
            invocation: Invocation {
                program,
                args,
                cwd,
                env,
            },
            parser: Box::new(parser),
        })
    }
}

/// What `xcode-select -p` reads: a link to the selected developer folder.
const XCODE_SELECT_LINK: &str = "/var/db/xcode_select_link";

/// The macOS SDK of the selected developer folder (`DEVELOPER_DIR`, else
/// the `xcode-select` choice, else Xcode, else the Command Line Tools).
/// Compilers Sorite resolves inside a toolchain folder are not the
/// `/usr/bin` launchers that find the SDK through `xcrun`: without
/// `SDKROOT` they find no system headers (MV-3, macOS runners). Nothing
/// runs: only the file system is read.
fn macos_sdk(developer_dir: Option<PathBuf>, select_link: &Path) -> Option<PathBuf> {
    let developer = developer_dir
        .into_iter()
        .chain(std::fs::read_link(select_link).ok())
        .chain([
            PathBuf::from("/Applications/Xcode.app/Contents/Developer"),
            PathBuf::from("/Library/Developer/CommandLineTools"),
        ]);
    developer
        .flat_map(|d| {
            [
                d.join("Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk"),
                d.join("SDKs/MacOSX.sdk"),
            ]
        })
        .find(|sdk| sdk.is_dir())
}

/// Whether the CMake build folder `build` was configured with a compiler
/// other than `c`, compared as CMake does: by its text.
fn other_cmake_compiler(build: &Path, c: &Path) -> bool {
    let Some(cache) = read_small(&build.join("CMakeCache.txt")) else {
        return false;
    };
    [
        ("CMAKE_C_COMPILER:", cmake_path(c)),
        ("CMAKE_CXX_COMPILER:", cmake_path(&cxx_for(c))),
    ]
    .iter()
    .any(|(key, wanted)| {
        let entry = cache.lines().find_map(|l| l.strip_prefix(key));
        entry
            .and_then(|e| e.split_once('='))
            .is_some_and(|(_, used)| used != wanted)
    })
}

/// Whether the Meson build folder `build` was set up with a compiler other
/// than `c` (links followed: `cc` is often `gcc`).
fn other_meson_compiler(build: &Path, c: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let used = crate::model::meson_compilers(build);
    !used.is_empty()
        && !used
            .iter()
            .any(|u| [real(c), real(&cxx_for(c))].contains(&real(u)))
}

/// The build folder of a configured CMake configuration.
fn configured(root: &Path, config: &str) -> Result<PathBuf, ProviderError> {
    let dir = build_dir(config)
        .ok_or_else(|| ProviderError::Invalid(format!("unknown configuration `{config}`")))?;
    let build = root.join(dir);
    if !build.join("CMakeCache.txt").is_file() {
        return Err(ProviderError::Failed(format!(
            "{config} is not configured yet: run “CMake: configure {config} ({dir})” first"
        )));
    }
    Ok(build)
}

fn meson_build(root: &Path) -> Result<PathBuf, ProviderError> {
    let build = root.join("build");
    if !build.join("meson-info").is_dir() {
        return Err(ProviderError::Failed(
            "the Meson build is not set up yet: run “Meson: set up (build)” first".into(),
        ));
    }
    Ok(build)
}

fn preset_exists(root: &Path, _name: &str, has: impl Fn(&model::Presets) -> bool) -> bool {
    model::read_presets(root)
        .ok()
        .flatten()
        .is_some_and(|p| has(&p))
}

fn standalone_source(project: &ProjectDescriptor, file: &str) -> Option<PathBuf> {
    project
        .targets
        .iter()
        .any(|t| t.kind == TargetKind::Binary && t.name == file)
        .then(|| project.root.join(file))
        .filter(|p| p.is_file())
}

/// Where a standalone source is compiled to: outside the workspace, one
/// folder per project and file.
pub(crate) fn standalone_output(root: &Path, file: &str, sanitize: bool) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    root.hash(&mut hasher);
    file.hash(&mut hasher);
    let stem = Path::new(file)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "program".into());
    let name = format!(
        "{stem}{}{}",
        if sanitize { "-asan" } else { "" },
        std::env::consts::EXE_SUFFIX
    );
    ide_language_api::support::private_temp_dir()
        .join("sorite-cc")
        .join(format!("{:016x}", hasher.finish()))
        .join(name)
}

static REPORTS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn report_path(tool: &str) -> PathBuf {
    let n = REPORTS.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    ide_language_api::support::private_temp_dir().join(format!(
        "sorite-{tool}-{}-{stamp}-{n}.xml",
        std::process::id()
    ))
}

/// A CTest report of ours, removed once read.
pub(crate) fn ctest_report(path: PathBuf) -> Report {
    Report {
        path,
        remove: true,
        since: None,
    }
}

#[derive(Debug)]
pub(crate) struct Report {
    path: PathBuf,
    /// A temporary file of ours (CTest), removed once read.
    remove: bool,
    /// Read only when written after this (Meson rewrites its own log).
    since: Option<SystemTime>,
}

/// Where a build's executables are learnt.
#[derive(Debug)]
pub(crate) enum Artifacts {
    None,
    Codemodel {
        build: PathBuf,
        config: String,
        tests: Vec<String>,
        only: Option<String>,
    },
    Meson {
        build: PathBuf,
        tests: Vec<String>,
    },
    Single {
        target: String,
        path: PathBuf,
        since: SystemTime,
    },
}

/// A sanitizer report waiting for its first frame in the project.
#[derive(Debug)]
struct Sanitizer {
    message: String,
    done: bool,
}

/// A GoogleTest failure waiting for its test's result line.
#[derive(Debug, Default)]
struct Failure {
    location: Option<(PathBuf, u32)>,
    lines: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct CppParser {
    root: PathBuf,
    /// The folder relative paths are printed from.
    pub(crate) cwd: PathBuf,
    pub(crate) report: Option<Report>,
    pub(crate) artifacts: Artifacts,
    /// GoogleTest lines become results (a test program run directly).
    pub(crate) tests_from_output: bool,
    sanitizer: Option<Sanitizer>,
    failure: Option<Failure>,
    results: usize,
    patterns: &'static Patterns,
}

/// What the tools print. Compiled once: a folder's tasks are all resolved
/// when it opens, each with a parser of its own.
#[derive(Debug)]
struct Patterns {
    gcc: Regex,
    gcc_no_column: Regex,
    ubsan: Regex,
    msvc: Regex,
    sanitizer_head: Regex,
    frame: Regex,
    gtest: Regex,
    gtest_failure: Regex,
    make_dir: Regex,
}

impl Patterns {
    fn get() -> &'static Self {
        static PATTERNS: OnceLock<Patterns> = OnceLock::new();
        PATTERNS.get_or_init(|| Self {
            gcc: Regex::new(r"^(.+?):(\d+):(\d+): (fatal error|error|warning|note): (.*)$")
                .expect("valid"),
            gcc_no_column: Regex::new(r"^([^\s:][^:]*\.\w+):(\d+): (error|warning): (.*)$")
                .expect("valid"),
            ubsan: Regex::new(r"^(.+?):(\d+):(\d+): runtime error: (.*)$").expect("valid"),
            msvc: Regex::new(
                r"^\s*(?:\d+>)?(.+?)\((\d+)(?:,(\d+))?\)\s?: (fatal error|error|warning) ([A-Z]+\d+)\s*: (.*?)(?: \[.*\])?$",
            )
            .expect("valid"),
            sanitizer_head: Regex::new(
                r"^(?:==\d+==ERROR: |WARNING: )((?:Address|Leak|Memory|Thread)Sanitizer): (.*?)(?: on (?:unknown )?address.*| \(pid=\d+\))?$",
            )
            .expect("valid"),
            frame: Regex::new(
                // macOS prints only the file name (`in fill overflow.c:5`).
                r"^\s*#\d+ (?:0x[0-9a-fA-F]+ in )?(.+?) ((?:/|[A-Za-z]:[\\/])[^:]+?|[^\s:/(][^\s:(]*):(\d+)(?::(\d+))?(?: \(.*\))?\s*$",
            )
            .expect("valid"),
            gtest: Regex::new(r"^\[\s+(OK|FAILED|SKIPPED)\s+\] (\S+) \(\d+ ms\)$").expect("valid"),
            // `file:line: Failure`; MSVC builds print `file(line): error: …`.
            gtest_failure: Regex::new(r"^(?:(.+?):(\d+): Failure|(.+?)\((\d+)\): error: .*)$")
                .expect("valid"),
            make_dir: Regex::new(r"^\w*make(?:\[\d+\])?: Entering directory [`'](.+)'$")
                .expect("valid"),
        })
    }
}

impl CppParser {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            cwd: root.clone(),
            root,
            report: None,
            artifacts: Artifacts::None,
            tests_from_output: false,
            sanitizer: None,
            failure: None,
            results: 0,
            patterns: Patterns::get(),
        }
    }

    fn path(&self, printed: &str) -> PathBuf {
        let p = Path::new(printed);
        // `C:\x` is absolute in MSVC output whatever the host says.
        let drive = printed.as_bytes().get(1) == Some(&b':')
            && printed
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphabetic);
        if p.is_absolute() || drive {
            p.to_path_buf()
        } else {
            self.cwd.join(p)
        }
    }

    fn diagnostic(
        &self,
        path: &str,
        line: &str,
        column: Option<&str>,
        severity: TaskSeverity,
        message: String,
    ) -> Option<ParsedItem> {
        Some(ParsedItem::Diagnostic(TaskDiagnostic {
            source: None,
            code: None,
            path: self.path(path),
            line: line.parse().ok()?,
            column: column.and_then(|c| c.parse().ok()),
            severity,
            message,
        }))
    }
}

fn severity(word: &str) -> TaskSeverity {
    match word {
        "warning" => TaskSeverity::Warning,
        "note" => TaskSeverity::Note,
        _ => TaskSeverity::Error,
    }
}

impl OutputParser for CppParser {
    fn line(&mut self, _stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        let line = line.trim_end_matches('\r');
        if let Some(c) = self.patterns.make_dir.captures(line) {
            self.cwd = PathBuf::from(&c[1]);
            return;
        }
        // Sanitizer reports: the message, then the stack.
        if let Some(c) = self.patterns.sanitizer_head.captures(line) {
            self.sanitizer = Some(Sanitizer {
                message: format!("{}: {}", &c[1], c[2].trim()),
                done: false,
            });
            return;
        }
        if let Some(s) = &mut self.sanitizer {
            if line.starts_with("SUMMARY: ") {
                self.sanitizer = None;
                return;
            }
            if !s.done
                && let Some(c) = self.patterns.frame.captures(line)
            {
                let printed = Path::new(&c[2]);
                // Rooted counts as printed in full: on Windows a path such
                // as `/w/src/a.c` has a root but no drive, so it is not
                // "absolute", yet it is not a bare file name either.
                let rooted = printed.is_absolute() || printed.has_root();
                let path = if rooted {
                    printed.to_path_buf()
                } else {
                    // A bare file name is the compiled file's, in the
                    // folder the program ran in.
                    self.cwd.join(printed)
                };
                if path.starts_with(&self.root) && (rooted || path.is_file()) {
                    s.done = true;
                    out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                        source: None,
                        code: None,
                        path,
                        line: c[3].parse().unwrap_or(1),
                        column: c.get(4).and_then(|m| m.as_str().parse().ok()),
                        severity: TaskSeverity::Error,
                        message: format!("{} (in {})", s.message, &c[1]),
                    }));
                }
                return;
            }
        }
        if let Some(c) = self.patterns.ubsan.captures(line) {
            out.extend(self.diagnostic(
                &c[1],
                &c[2],
                Some(&c[3]),
                TaskSeverity::Error,
                format!("UndefinedBehaviorSanitizer: {}", &c[4]),
            ));
            return;
        }
        if self.tests_from_output {
            if let Some(c) = self.patterns.gtest_failure.captures(line) {
                let (file, number) = match (c.get(1), c.get(2)) {
                    (Some(f), Some(n)) => (f.as_str(), n.as_str()),
                    _ => (&c[3], &c[4]),
                };
                let location = Some((self.path(file), number.parse().unwrap_or(1)));
                let failure = self.failure.get_or_insert_with(Failure::default);
                if failure.location.is_none() {
                    failure.location = location;
                }
                return;
            }
            if let Some(c) = self.patterns.gtest.captures(line) {
                let failure = self.failure.take();
                if self.results < MAX_RESULTS {
                    self.results += 1;
                    let outcome = match &c[1] {
                        "OK" => TestOutcome::Passed,
                        "SKIPPED" => TestOutcome::Skipped,
                        _ => TestOutcome::Failed,
                    };
                    let failed = outcome == TestOutcome::Failed;
                    out.push(ParsedItem::Test(TestResult {
                        case: None,
                        duration: None,
                        details: None,
                        name: c[2].to_owned(),
                        outcome,
                        message: failure
                            .as_ref()
                            .filter(|_| failed)
                            .map(|f| f.lines.join("\n")),
                        location: failure.and_then(|f| f.location).filter(|_| failed),
                    }));
                }
                return;
            }
            if line.starts_with("[ RUN      ]") {
                self.failure = None;
                return;
            }
            if let Some(f) = &mut self.failure
                && f.lines.len() < MAX_FAILURE_LINES
            {
                f.lines.push(line.to_owned());
                return;
            }
        }
        if let Some(c) = self.patterns.gcc.captures(line) {
            out.extend(self.diagnostic(
                &c[1],
                &c[2],
                Some(&c[3]),
                severity(&c[4]),
                c[5].to_owned(),
            ));
        } else if let Some(c) = self.patterns.msvc.captures(line) {
            out.extend(self.diagnostic(
                &c[1],
                &c[2],
                c.get(3).map(|m| m.as_str()),
                severity(&c[4]),
                format!("{} {}", &c[5], &c[6]),
            ));
        } else if let Some(c) = self.patterns.gcc_no_column.captures(line) {
            out.extend(self.diagnostic(&c[1], &c[2], None, severity(&c[3]), c[4].to_owned()));
        }
    }

    fn finish(&mut self, out: &mut Vec<ParsedItem>) {
        match std::mem::replace(&mut self.artifacts, Artifacts::None) {
            Artifacts::None => {}
            Artifacts::Codemodel {
                build,
                config,
                tests,
                only,
            } => match model::read_codemodel(&build, Some(&config)) {
                Ok(targets) => {
                    for t in targets {
                        if t.kind != "EXECUTABLE" || only.as_ref().is_some_and(|o| *o != t.name) {
                            continue;
                        }
                        if let Some(executable) = t.artifacts.into_iter().find(|a| a.is_file()) {
                            out.push(ParsedItem::Artifact(BuildArtifact {
                                fresh: false,
                                test: tests.contains(&t.name),
                                target: t.name,
                                kind: "executable".into(),
                                executable,
                            }));
                        }
                    }
                }
                Err(e) => out.push(ParsedItem::Malformed(format!(
                    "built executables are not known: {e}"
                ))),
            },
            Artifacts::Meson { build, tests } => {
                if let Ok(targets) = model::read_meson_targets(&build) {
                    for t in targets {
                        if t.kind != "executable" {
                            continue;
                        }
                        if let Some(executable) = t.files.into_iter().find(|f| f.is_file()) {
                            out.push(ParsedItem::Artifact(BuildArtifact {
                                fresh: false,
                                test: tests.contains(&t.name),
                                target: t.name,
                                kind: "executable".into(),
                                executable,
                            }));
                        }
                    }
                }
            }
            Artifacts::Single {
                target,
                path,
                since,
            } => {
                let fresh = std::fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t >= since);
                if fresh {
                    out.push(ParsedItem::Artifact(BuildArtifact {
                        fresh: false,
                        target,
                        kind: "executable".into(),
                        executable: path,
                        test: false,
                    }));
                }
            }
        }
        let Some(report) = self.report.take() else {
            return;
        };
        let meta = std::fs::metadata(&report.path).ok();
        let fresh = match (report.since, meta.as_ref().and_then(|m| m.modified().ok())) {
            (Some(since), Some(written)) => written >= since,
            (Some(_), None) => false,
            (None, _) => true,
        };
        let text = match meta.map(|m| m.len()) {
            Some(n) if n > MAX_REPORT_BYTES => {
                out.push(ParsedItem::Malformed(format!(
                    "{} is larger than {MAX_REPORT_BYTES} bytes; results not read",
                    report.path.display()
                )));
                None
            }
            Some(_) if fresh => std::fs::read_to_string(&report.path).ok(),
            _ => None,
        };
        if report.remove {
            let _ = std::fs::remove_file(&report.path);
        }
        if let Some(text) = text {
            match parse_junit(&text, &self.cwd) {
                Ok(results) => out.extend(results.into_iter().map(ParsedItem::Test)),
                Err(e) => out.push(ParsedItem::Malformed(e)),
            }
        }
    }
}

/// A failure's `file:line` line: GoogleTest's `file:line: Failure`
/// (`file(line): error:` with MSVC), Catch2's `file:line: FAILED:`, an
/// assertion.
fn failure_line_re() -> Regex {
    Regex::new(
        r"((?:/|[A-Za-z]:[\\/]|\w)[^\s:()]*\.(?:c|cc|cpp|cxx|h|hpp|hh))(?::(\d+)(?::\d+)?:?|\((\d+)\):) (?:Failure|FAILED|error|Assertion)",
    )
    .expect("valid")
}

/// The first line of a failure's output that names its `file:line`.
pub(crate) fn failure_line(text: &str) -> Option<&str> {
    let re = failure_line_re();
    text.lines().map(str::trim).find(|l| re.is_match(l))
}

/// The first `file:line` a failure's output names.
fn location_in(text: &str, cwd: &Path) -> Option<(PathBuf, u32)> {
    let re = failure_line_re();
    text.lines().find_map(|l| {
        let c = re.captures(l.trim())?;
        let p = Path::new(&c[1]);
        let p = if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        };
        let line = c.get(2).or_else(|| c.get(3))?;
        Some((p, line.as_str().parse().ok()?))
    })
}

/// A JUnit report as CTest (`--output-junit`) and Meson write it.
pub(crate) fn parse_junit(text: &str, cwd: &Path) -> Result<Vec<TestResult>, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 1_000_000,
        entity_resolver: None,
    };
    let doc = roxmltree::Document::parse_with_options(text, options)
        .map_err(|e| format!("JUnit report: {e}"))?;
    let mut out = Vec::new();
    for case in doc.descendants().filter(|n| n.has_tag_name("testcase")) {
        if out.len() >= MAX_RESULTS {
            break;
        }
        let name = case.attribute("name").unwrap_or("?");
        // Newer Meson (1.12 seen) names a case `<project>:<test>`, with the
        // project as its class; the test is the part after it.
        let name = case
            .attribute("classname")
            .and_then(|class| name.strip_prefix(class)?.strip_prefix(':'))
            .filter(|rest| !rest.is_empty())
            .unwrap_or(name);
        let failure = case
            .children()
            .find(|c| c.has_tag_name("failure") || c.has_tag_name("error"));
        let skipped = case.children().any(|c| c.has_tag_name("skipped"))
            || matches!(case.attribute("status"), Some("notrun" | "disabled"));
        let output: String = case
            .children()
            .filter(|c| c.has_tag_name("system-out") || c.has_tag_name("system-err"))
            .filter_map(|c| c.text())
            .collect::<Vec<_>>()
            .join("\n");
        let (outcome, message) = match failure {
            Some(f) => {
                let body = f.text().unwrap_or("").trim();
                let message = f.attribute("message").unwrap_or("").trim();
                let text = if !body.is_empty() {
                    body.to_owned()
                } else if !output.trim().is_empty() {
                    // CTest puts the test's output beside a bare failure.
                    output
                        .lines()
                        .rev()
                        .take(40)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    message.to_owned()
                };
                (TestOutcome::Failed, Some(text))
            }
            None if skipped => (TestOutcome::Skipped, None),
            None => (TestOutcome::Passed, None),
        };
        let location = if outcome == TestOutcome::Failed {
            message
                .as_deref()
                .and_then(|m| location_in(m, cwd))
                .or_else(|| location_in(&output, cwd))
        } else {
            None
        };
        out.push(TestResult {
            case: None,
            duration: case.attribute("time").and_then(crate::testing::seconds),
            details: None,
            name: name.to_owned(),
            outcome,
            message,
            location,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
