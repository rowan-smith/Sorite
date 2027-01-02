//! Maven, Gradle and standalone `javac`/`java` tasks, with compiler
//! problems and JUnit XML reports as structured results.
//!
//! A project's wrapper (`mvnw`, `gradlew`) is preferred to an installed
//! tool, as the project asks; running either runs workspace code, which
//! the host allows only in a trusted folder. Tasks get `JAVA_HOME` set to
//! the project's resolved JDK ([`LanguageProvider::task_home_variables`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use crate::providers::{BuildKind, id};
use ide_language_api::prelude::{
    Invocation, LanguageProvider, OutputParser, OutputStream, ParsedItem, ProjectDescriptor,
    ProviderError, ProviderId, ProviderRole, TargetKind, TaskAction, TaskDescriptor,
    TaskDiagnostic, TaskPlan, TaskSeverity, TestOutcome, TestResult,
};

const MAX_TASKS: usize = 100;
/// Largest JUnit XML file read, and how many are read per run.
pub(crate) const MAX_REPORT: u64 = 16 * 1024 * 1024;
pub(crate) const MAX_REPORTS: usize = 256;
const MAX_XML_NODES: u32 = 500_000;
/// Sources passed to `javac` for a standalone build.
const MAX_STANDALONE_SOURCES: usize = 500;

#[derive(Debug)]
pub(crate) struct JavaTasks {
    id: ProviderId,
}

impl JavaTasks {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.java/tasks"),
        }
    }
}

/// The project's wrapper when it has one, else the installed tool.
pub(crate) fn program(root: &Path, wrapper: &str, tool: &str) -> PathBuf {
    // Maven's Windows wrapper is `mvnw.cmd`, Gradle's `gradlew.bat`.
    let script = if cfg!(windows) && wrapper == "gradlew" {
        format!("{wrapper}.bat")
    } else if cfg!(windows) {
        format!("{wrapper}.cmd")
    } else {
        wrapper.to_owned()
    };
    if root.join(&script).is_file() {
        PathBuf::from(".").join(script)
    } else {
        PathBuf::from(tool)
    }
}

/// `app/core` -> `:app:core`.
pub(crate) fn gradle_path(package: &str) -> String {
    if package == "." || package.is_empty() {
        String::new()
    } else {
        format!(":{}", package.replace('/', ":"))
    }
}

fn module_of<'a>(project: &'a ProjectDescriptor, package: &str) -> Option<&'a str> {
    project
        .targets
        .iter()
        .find(|t| t.kind == TargetKind::Package && t.package.as_deref() == Some(package))
        .map(|t| t.name.as_str())
}

impl LanguageProvider for JavaTasks {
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
    fn records_running(&self, program: &str) -> bool {
        crate::profiling::is_java(program)
    }
    fn attach_profile(
        &self,
        _project: &ProjectDescriptor,
        request: &ide_language_api::profiling::AttachRequest,
    ) -> Result<ide_language_api::profiling::AttachPlan, ProviderError> {
        Ok(crate::profiling::attach(request))
    }
    fn locate_profile_frames(
        &self,
        project: &ProjectDescriptor,
        request: &ide_language_api::profiling::ProfileRequest,
        frames: &[ide_language_api::profiling::FrameQuery],
    ) -> Vec<Option<ide_language_api::profiling::FrameSource>> {
        crate::profiling::locate(project, request, frames)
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
        crate::testing::discover(source.path, source.context, source.text)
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
    fn task_home_variables(&self) -> &[(&'static str, &'static str)] {
        &[("JAVA_HOME", "java")]
    }

    /// javac's lints and Error Prone run in the compile step.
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
        let kind = BuildKind::of(&project.root);
        let modules = project
            .targets
            .iter()
            .filter(|t| t.kind == TargetKind::Package)
            .count();
        let mut tasks = Vec::new();
        match kind {
            BuildKind::Maven => {
                tasks.push(task(
                    "maven:compile".into(),
                    "mvn compile".into(),
                    None,
                    TaskAction::Build,
                ));
                tasks.push(task(
                    "maven:test".into(),
                    "mvn test".into(),
                    None,
                    TaskAction::Test,
                ));
                tasks.push(task(
                    "maven:package".into(),
                    "mvn package".into(),
                    None,
                    TaskAction::Build,
                ));
            }
            BuildKind::Gradle => {
                tasks.push(task(
                    "gradle:build".into(),
                    "gradle build".into(),
                    None,
                    TaskAction::Build,
                ));
                tasks.push(task(
                    "gradle:test".into(),
                    "gradle test".into(),
                    None,
                    TaskAction::Test,
                ));
            }
            BuildKind::Standalone => {
                tasks.push(task(
                    "java:build".into(),
                    "javac".into(),
                    None,
                    TaskAction::Build,
                ));
            }
        }
        for target in &project.targets {
            let package = target.package.clone().unwrap_or_else(|| ".".into());
            let module = module_of(project, &package).unwrap_or(&package).to_owned();
            match (kind, target.kind) {
                (BuildKind::Maven, TargetKind::Test) if modules > 1 => tasks.push(task(
                    format!("maven:test:{package}"),
                    format!("mvn test ({module})"),
                    Some(target.name.clone()),
                    TaskAction::Test,
                )),
                (BuildKind::Gradle, TargetKind::Test) if modules > 1 => tasks.push(task(
                    format!("gradle:test:{package}"),
                    format!("gradle {}:test", gradle_path(&package)),
                    Some(target.name.clone()),
                    TaskAction::Test,
                )),
                (_, TargetKind::Binary) => {
                    let spring = target.frameworks.iter().any(|f| f == "spring-boot");
                    let application = target.frameworks.iter().any(|f| f == "application");
                    let (verb, label) = match kind {
                        BuildKind::Maven if spring => ("maven:spring-boot", "mvn spring-boot:run"),
                        BuildKind::Maven => ("maven:run", "mvn exec:java"),
                        BuildKind::Gradle if spring => ("gradle:bootRun", "gradle bootRun"),
                        BuildKind::Gradle if application => ("gradle:run", "gradle run"),
                        // Gradle has no generic way to run a class the
                        // build does not name.
                        BuildKind::Gradle => continue,
                        BuildKind::Standalone => ("java:run", "java"),
                    };
                    tasks.push(task(
                        format!("{verb}:{package}:{}", target.name),
                        format!("{label} ({})", target.name),
                        Some(target.name.clone()),
                        TaskAction::Run,
                    ));
                }
                _ => {}
            }
        }
        tasks.truncate(MAX_TASKS);
        Ok(tasks)
    }

    fn resolve_task(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        let unknown = || ProviderError::Invalid(format!("unknown Java task `{}`", task.id));
        let mut parts = task.id.splitn(3, ':');
        let (tool, verb, rest) = (
            parts.next().unwrap_or(""),
            parts.next().unwrap_or(""),
            parts.next(),
        );
        // Ids name modules and classes discovery found; anything else is
        // refused, so a task id cannot smuggle arguments.
        let package = rest.map(|r| r.split_once(':').map_or(r, |(p, _)| p));
        let class = rest.and_then(|r| r.split_once(':').map(|(_, c)| c));
        if let Some(package) = package
            && module_of(project, package).is_none()
        {
            return Err(unknown());
        }
        if let Some(class) = class
            && !project.targets.iter().any(|t| {
                t.kind == TargetKind::Binary && t.name == class && t.package.as_deref() == package
            })
        {
            return Err(unknown());
        }
        let kind = BuildKind::of(&project.root);
        let mut parser = JavaParser::new(project.root.clone());
        let (program, args) = match (kind, tool, verb, package, class) {
            (BuildKind::Maven, "maven", "compile" | "test" | "package", None, None) => {
                if verb != "compile" {
                    parser.expect_reports(maven_reports(project));
                }
                (program(&project.root, "mvnw", "mvn"), maven_args(&[verb]))
            }
            (BuildKind::Maven, "maven", "test", Some(package), None) => {
                parser.expect_reports(vec![
                    project.root.join(package).join("target/surefire-reports"),
                ]);
                let mut args = maven_args(&["test"]);
                args.extend([
                    "-pl".into(),
                    package.to_owned(),
                    "-am".into(),
                    "-Dsurefire.failIfNoSpecifiedTests=false".into(),
                ]);
                (program(&project.root, "mvnw", "mvn"), args)
            }
            (BuildKind::Maven, "maven", "run" | "spring-boot", Some(package), Some(class)) => {
                let mut args = maven_args(&[]);
                if package != "." {
                    args.extend(["-pl".into(), package.to_owned()]);
                }
                if verb == "run" {
                    args.extend([
                        "compile".into(),
                        "org.codehaus.mojo:exec-maven-plugin:3.5.0:java".into(),
                        format!("-Dexec.mainClass={class}"),
                    ]);
                } else {
                    args.extend([
                        "compile".into(),
                        "spring-boot:run".into(),
                        format!("-Dspring-boot.run.main-class={class}"),
                    ]);
                }
                parser.reactor_module = package != ".";
                (program(&project.root, "mvnw", "mvn"), args)
            }
            (BuildKind::Gradle, "gradle", "build" | "test", None, None) => {
                parser.expect_reports(gradle_reports(project));
                (
                    program(&project.root, "gradlew", "gradle"),
                    gradle_args(&[verb.to_owned()]),
                )
            }
            (BuildKind::Gradle, "gradle", "test", Some(package), None) => {
                parser.expect_reports(vec![
                    project.root.join(package).join("build/test-results/test"),
                ]);
                (
                    program(&project.root, "gradlew", "gradle"),
                    gradle_args(&[format!("{}:test", gradle_path(package))]),
                )
            }
            (BuildKind::Gradle, "gradle", "run" | "bootRun", Some(package), Some(_)) => (
                program(&project.root, "gradlew", "gradle"),
                gradle_args(&[format!("{}:{verb}", gradle_path(package))]),
            ),
            (BuildKind::Standalone, "java", "build", None, None) => {
                let sources = standalone_sources(&project.root);
                if sources.is_empty() {
                    return Err(ProviderError::Invalid("no Java sources to compile".into()));
                }
                let mut args = vec![
                    "-d".to_owned(),
                    output_dir().to_string_lossy().into_owned(),
                    "-Xlint:all".into(),
                ];
                args.extend(sources);
                (PathBuf::from("javac"), args)
            }
            (BuildKind::Standalone, "java", "run", Some(_), Some(class)) => {
                let file = source_of(&project.root, class).ok_or_else(|| {
                    ProviderError::Invalid(format!("the source of {class} was not found"))
                })?;
                // The source launcher (JEP 330, several files from Java
                // 22) compiles in memory: nothing is written.
                (PathBuf::from("java"), vec![file])
            }
            _ => return Err(unknown()),
        };
        Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program,
                args,
                cwd: project.root.clone(),
                env: BTreeMap::new(),
            },
            parser: Box::new(parser),
        })
    }
}

/// Batch mode, no download progress, no colour.
pub(crate) fn maven_args(goals: &[&str]) -> Vec<String> {
    let mut args: Vec<String> = vec!["-B".into(), "-ntp".into(), "-Dstyle.color=never".into()];
    args.extend(goals.iter().map(|g| (*g).to_owned()));
    args
}

pub(crate) fn gradle_args(tasks: &[String]) -> Vec<String> {
    let mut args: Vec<String> = vec!["--console=plain".into()];
    args.extend(tasks.iter().cloned());
    args
}

fn module_dirs(project: &ProjectDescriptor) -> Vec<PathBuf> {
    project
        .targets
        .iter()
        .filter(|t| t.kind == TargetKind::Package)
        .filter_map(|t| t.package.as_deref())
        .map(|p| project.root.join(p))
        .collect()
}

fn maven_reports(project: &ProjectDescriptor) -> Vec<PathBuf> {
    module_dirs(project)
        .into_iter()
        .map(|d| d.join("target").join("surefire-reports"))
        .collect()
}

fn gradle_reports(project: &ProjectDescriptor) -> Vec<PathBuf> {
    module_dirs(project)
        .into_iter()
        .map(|d| d.join("build").join("test-results").join("test"))
        .collect()
}

static OUTPUTS: AtomicU64 = AtomicU64::new(0);

/// A fresh folder for a standalone build's classes, outside the
/// workspace.
fn output_dir() -> PathBuf {
    ide_language_api::support::private_temp_dir().join(format!(
        "sorite-javac-{}-{}",
        std::process::id(),
        OUTPUTS.fetch_add(1, Ordering::Relaxed)
    ))
}

/// `.java` files below `root`, relative, sorted, bounded; hidden folders
/// and build output skipped.
fn standalone_sources(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    let mut visited = 0;
    while let Some(dir) = stack.pop() {
        visited += 1;
        if visited > 2000 {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir()
                && !name.starts_with('.')
                && !matches!(name.as_str(), "target" | "build" | "out")
            {
                stack.push(entry.path());
            } else if kind.is_file()
                && name.ends_with(".java")
                && let Ok(rel) = entry.path().strip_prefix(root)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out.truncate(MAX_STANDALONE_SOURCES);
    out
}

/// The source of `class` in a standalone project: by package path, else
/// by file name.
fn source_of(root: &Path, class: &str) -> Option<String> {
    let by_package = format!("{}.java", class.replace('.', "/"));
    if root.join(&by_package).is_file() {
        return Some(by_package);
    }
    let file = format!("{}.java", class.rsplit('.').next().unwrap_or(class));
    standalone_sources(root)
        .into_iter()
        .find(|f| f.rsplit('/').next() == Some(file.as_str()))
}

// ---- output -----------------------------------------------------------------------------

/// Compiler problems (Maven's `[ERROR] path:[l,c]` and javac's
/// `path:l: error:`), uncaught exceptions mapped to project sources,
/// missing-JDK guidance, and the JUnit XML reports written during the
/// run.
#[derive(Debug)]
pub struct JavaParser {
    root: PathBuf,
    reports: Vec<PathBuf>,
    started: SystemTime,
    /// The last `Exception in thread` line, waiting for its first frame
    /// in the project.
    exception: Option<String>,
    /// A javac diagnostic waiting for its continuation lines.
    pending: Option<TaskDiagnostic>,
    /// Running one module of a reactor (sibling modules must be
    /// installed).
    reactor_module: bool,
    guidance: Vec<String>,
}

impl JavaParser {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            reports: Vec::new(),
            // Reports from before this run are not this run's; file times
            // can be coarse, so allow a little slack.
            started: SystemTime::now()
                .checked_sub(std::time::Duration::from_secs(2))
                .unwrap_or(SystemTime::UNIX_EPOCH),
            exception: None,
            pending: None,
            reactor_module: false,
            guidance: Vec::new(),
        }
    }

    fn expect_reports(&mut self, dirs: Vec<PathBuf>) {
        self.reports = dirs;
    }

    fn flush(&mut self, out: &mut Vec<ParsedItem>) {
        if let Some(d) = self.pending.take() {
            out.push(ParsedItem::Diagnostic(d));
        }
    }

    fn guide(&mut self, text: &str) {
        if !self.guidance.iter().any(|g| g == text) {
            self.guidance.push(text.to_owned());
        }
    }

    /// `at shop.app.Main.run(Main.java:12)` -> the project file, when one
    /// matches the class's package and file name.
    pub(crate) fn frame(&self, line: &str) -> Option<(PathBuf, u32)> {
        let inner = line.trim().strip_prefix("at ")?;
        let (method, location) = inner.split_once('(')?;
        let location = location.strip_suffix(')')?;
        let (file, number) = location.rsplit_once(':')?;
        let number: u32 = number.parse().ok()?;
        // Drop a module prefix (`java.base/`) and the method name.
        let method = method.rsplit('/').next()?;
        let class = method.rsplit_once('.')?.0;
        let package = class.rsplit_once('.').map_or("", |(p, _)| p);
        let rel = if package.is_empty() {
            file.to_owned()
        } else {
            format!("{}/{file}", package.replace('.', "/"))
        };
        source_roots(&self.root)
            .into_iter()
            .map(|r| r.join(&rel))
            .find(|p| p.is_file())
            .map(|p| (p, number))
    }
}

/// Folders sources live in: the project root (standalone), and the main
/// and test roots of the root and of its modules one and two levels down.
pub(crate) fn source_roots(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.to_path_buf()];
    let mut modules = vec![root.to_path_buf()];
    for level in 0..2 {
        let mut next = Vec::new();
        for dir in &modules {
            for sub in ["src/main/java", "src/test/java"] {
                let candidate = dir.join(sub);
                if candidate.is_dir() {
                    out.push(candidate);
                }
            }
            if (level == 0 || out.len() < 64)
                && let Ok(entries) = std::fs::read_dir(dir)
            {
                next.extend(
                    entries
                        .flatten()
                        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                        .map(|e| e.path())
                        .filter(|p| p.join("src").is_dir())
                        .take(64),
                );
            }
        }
        modules = next;
    }
    out
}

/// `text` without its error (first) or warning (second) prefix.
fn severity_prefix<'a>(text: &'a str, prefixes: &[&str; 2]) -> Option<(TaskSeverity, &'a str)> {
    [TaskSeverity::Error, TaskSeverity::Warning]
        .into_iter()
        .zip(prefixes)
        .find_map(|(severity, prefix)| text.strip_prefix(prefix).map(|rest| (severity, rest)))
}

/// `[ERROR] /p/A.java:[12,5] cannot find symbol` (Maven's compiler
/// plugin).
fn maven_problem(line: &str) -> Option<TaskDiagnostic> {
    let (severity, rest) = severity_prefix(line, &["[ERROR] ", "[WARNING] "])?;
    let (path, rest) = rest.split_once(".java:[")?;
    let (position, message) = rest.split_once(']')?;
    let (line_no, column) = position.split_once(',').unwrap_or((position, ""));
    // On Windows Maven prints a URI-style path: `/C:/p/A.java`.
    let path = path.trim();
    let path = match path.strip_prefix('/') {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest,
        _ => path,
    };
    Some(TaskDiagnostic {
        source: None,
        code: None,
        path: PathBuf::from(format!("{path}.java")),
        line: line_no.trim().parse().ok()?,
        column: column.trim().parse().ok(),
        severity,
        message: message.trim().to_owned(),
    })
}

/// `/p/A.java:12: error: cannot find symbol` (javac, also inside Gradle).
fn javac_problem(line: &str) -> Option<TaskDiagnostic> {
    let (path, rest) = line.split_once(".java:")?;
    let (number, rest) = rest.split_once(": ")?;
    let (severity, message) = severity_prefix(rest, &["error: ", "warning: "])?;
    Some(TaskDiagnostic {
        source: None,
        code: None,
        path: PathBuf::from(format!("{}.java", path.trim())),
        line: number.trim().parse().ok()?,
        column: None,
        severity,
        message: message.trim().to_owned(),
    })
}

impl OutputParser for JavaParser {
    fn line(&mut self, _stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if line.contains("JAVA_HOME")
            && (line.contains("not defined correctly")
                || line.contains("invalid directory")
                || line.contains("is not set"))
        {
            self.guide("No usable JDK: install one or select a JDK for this project (the task gets JAVA_HOME from the JDK the project resolved).");
        }
        if line.contains("release version") && line.contains("not supported") {
            self.guide("The project's Java release is newer than the JDK that ran the build: select a newer JDK for this project.");
        }
        if self.reactor_module && line.contains("Could not resolve dependencies") {
            self.guide("Running one module of a Maven reactor uses the other modules from your local repository: run `mvn install` once (or use the reactor build), then run again.");
        }
        if let Some(d) = maven_problem(line) {
            self.flush(out);
            out.push(ParsedItem::Diagnostic(d));
            return;
        }
        if let Some(d) = javac_problem(line) {
            self.flush(out);
            self.pending = Some(d);
            return;
        }
        if let Some(pending) = &mut self.pending {
            // javac repeats the source line and a caret; `symbol:` and
            // `location:` lines belong to the message.
            let trimmed = line.trim();
            if trimmed.starts_with("symbol:") || trimmed.starts_with("location:") {
                pending.message.push_str("; ");
                pending.message.push_str(trimmed);
                return;
            }
            if line.starts_with(' ') || line.starts_with('\t') {
                if trimmed == "^" {
                    let column = line.find('^').map(|c| c as u32 + 1);
                    pending.column = pending.column.or(column);
                }
                return;
            }
            self.flush(out);
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("Exception in thread") || trimmed.starts_with("Caused by: ") {
            self.exception = Some(trimmed.to_owned());
            return;
        }
        if trimmed.starts_with("at ")
            && self.exception.is_some()
            && let Some((path, number)) = self.frame(trimmed)
        {
            out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                source: None,
                code: None,
                path,
                line: number,
                column: None,
                severity: TaskSeverity::Error,
                message: self.exception.take().unwrap_or_default(),
            }));
        }
    }

    fn finish(&mut self, out: &mut Vec<ParsedItem>) {
        self.flush(out);
        for message in std::mem::take(&mut self.guidance) {
            out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                source: None,
                code: None,
                path: PathBuf::new(),
                line: 0,
                column: None,
                severity: TaskSeverity::Error,
                message,
            }));
        }
        let mut read = 0;
        for dir in std::mem::take(&mut self.reports) {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension().is_some_and(|e| e == "xml")
                        && p.file_name()
                            .is_some_and(|n| n.to_string_lossy().starts_with("TEST-"))
                })
                .collect();
            files.sort();
            for file in files {
                if read >= MAX_REPORTS {
                    out.push(ParsedItem::Malformed(format!(
                        "only the first {MAX_REPORTS} test reports were read"
                    )));
                    return;
                }
                let Ok(meta) = std::fs::symlink_metadata(&file) else {
                    continue;
                };
                let fresh = meta.modified().is_ok_and(|m| m >= self.started);
                if !meta.is_file() || !fresh {
                    continue;
                }
                read += 1;
                if meta.len() > MAX_REPORT {
                    out.push(ParsedItem::Malformed(format!(
                        "{} is too large",
                        file.display()
                    )));
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&file) else {
                    continue;
                };
                match parse_junit(&text, |frame| self.frame(frame)) {
                    Ok(results) => out.extend(results.into_iter().map(ParsedItem::Test)),
                    Err(err) => {
                        out.push(ParsedItem::Malformed(format!("{}: {err}", file.display())))
                    }
                }
            }
        }
    }
}

/// Results from a JUnit XML report (Surefire's and Gradle's), read
/// without DTDs. A failure's location is the first stack frame that is a
/// project file.
pub(crate) fn parse_junit(
    text: &str,
    frame: impl Fn(&str) -> Option<(PathBuf, u32)>,
) -> Result<Vec<TestResult>, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        entity_resolver: None,
    };
    let doc = roxmltree::Document::parse_with_options(text, options).map_err(|e| e.to_string())?;
    let mut results = Vec::new();
    for case in doc.descendants().filter(|n| n.has_tag_name("testcase")) {
        // Gradle writes JUnit 5 methods as `name()`, Surefire as `name`.
        let name = match (
            case.attribute("classname"),
            case.attribute("name")
                .map(|n| n.strip_suffix("()").unwrap_or(n)),
        ) {
            (Some(class), Some(name)) if !class.is_empty() => format!("{class}.{name}"),
            (_, Some(name)) => name.to_owned(),
            _ => continue,
        };
        let child = |tag: &str| case.children().find(|n| n.has_tag_name(tag));
        let (outcome, detail) = if let Some(node) = child("failure").or_else(|| child("error")) {
            (TestOutcome::Failed, Some(node))
        } else if let Some(node) = child("skipped") {
            (TestOutcome::Skipped, Some(node))
        } else {
            (TestOutcome::Passed, None)
        };
        let message = detail
            .and_then(|n| {
                n.attribute("message")
                    .map(str::to_owned)
                    .or_else(|| n.text().and_then(|t| t.lines().next()).map(str::to_owned))
            })
            .map(|m| m.trim().to_owned())
            .filter(|m| !m.is_empty());
        let location = detail
            .filter(|_| outcome == TestOutcome::Failed)
            .and_then(|n| n.text())
            .and_then(|body| body.lines().find_map(|l| frame(l.trim())));
        let details = detail
            .filter(|_| outcome == TestOutcome::Failed)
            .and_then(|n| n.text())
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty());
        let duration = case
            .attribute("time")
            .and_then(|t| t.replace(',', "").parse::<f64>().ok())
            .filter(|t| t.is_finite() && *t >= 0.0)
            .map(std::time::Duration::from_secs_f64);
        results.push(TestResult {
            case: None,
            duration,
            details,
            name,
            outcome,
            message,
            location,
        });
    }
    Ok(results)
}

#[cfg(test)]
mod tests;
