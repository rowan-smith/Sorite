//! JavaScript and TypeScript tasks: `package.json` scripts through the
//! workspace's package manager, the package manager's install, TypeScript
//! checks and builds with the project's own TypeScript, Vitest and Jest
//! runs with structured results, and Node runs of single files. Each
//! task is a typed command (program and arguments, never a shell
//! string); its output is read into problems and test results.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use regex::Regex;
use serde_json::Value;

use crate::model::{self, Manager, Package};
use crate::providers::{id, installed_package, is_typescript, workspace_typescript};
use crate::read_small;
use ide_language_api::prelude::{
    Invocation, LanguageProvider, OutputParser, OutputStream, ParsedItem, ProjectDescriptor,
    ProviderError, ProviderId, ProviderRole, TargetKind, TaskAction, TaskDescriptor,
    TaskDiagnostic, TaskPlan, TaskSeverity, TestOutcome, TestResult,
};

/// Largest test report read.
const MAX_REPORT_BYTES: u64 = 16 * 1024 * 1024;
/// Test results kept per run.
const MAX_RESULTS: usize = 20_000;

#[derive(Debug)]
pub(crate) struct JsTasks {
    id: ProviderId,
}

impl JsTasks {
    pub(crate) fn new() -> Self {
        Self {
            id: id("sorite.javascript/tasks"),
        }
    }
}

/// The package (relative folder) targets of a project.
fn packages(project: &ProjectDescriptor) -> impl Iterator<Item = (&str, &str)> {
    project
        .targets
        .iter()
        .filter(|t| t.kind == TargetKind::Package)
        .filter_map(|t| Some((t.package.as_deref()?, t.name.as_str())))
}

fn package_dir(project: &ProjectDescriptor, rel: &str) -> PathBuf {
    if rel == "." {
        project.root.clone()
    } else {
        project.root.join(rel)
    }
}

fn read_package(dir: &Path) -> Option<Package> {
    model::parse_package(&read_small(&dir.join("package.json"))?).ok()
}

/// The workspace's package manager (see [`Manager::decide`]).
pub(crate) fn manager(project: &ProjectDescriptor) -> Manager {
    let field = read_package(&project.root).and_then(|p| p.package_manager);
    Manager::decide(field.as_deref(), |f| project.root.join(f).is_file()).0
}

/// The file that says the workspace uses Bun, which Sorite does not run.
fn bun(project: &ProjectDescriptor) -> Option<&'static str> {
    let field = read_package(&project.root).and_then(|p| p.package_manager);
    if field.is_some_and(|f| f.split('@').next() == Some("bun")) {
        return Some("packageManager in package.json");
    }
    let mut locks = ["bun.lock", "bun.lockb"].into_iter();
    locks.find(|f| project.root.join(f).is_file())
}

/// What a script does, for grouping: test, build, check or run.
pub(crate) fn script_action(name: &str) -> TaskAction {
    let base = name.split(':').next().unwrap_or(name);
    match base {
        "test" | "e2e" | "spec" => TaskAction::Test,
        "build" | "compile" | "bundle" => TaskAction::Build,
        "lint" | "typecheck" | "type-check" | "check" | "format" | "fmt" => TaskAction::Check,
        _ => TaskAction::Run,
    }
}

/// The test runner a package uses, by declared dependency.
fn runner(package: &Package) -> Option<&'static str> {
    model::TEST_RUNNERS
        .iter()
        .find(|(d, _)| package.depends_on(d))
        .map(|(_, n)| *n)
}

impl LanguageProvider for JsTasks {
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
        _project: &ProjectDescriptor,
        folder: &std::path::Path,
    ) -> Result<ide_language_api::testing::CoverageSetup, ProviderError> {
        Ok(crate::testing::coverage(folder))
    }

    /// Only checking scripts and `tsc --noEmit`: a `format` script is a
    /// check task too, but it rewrites files.
    fn is_analysis_task(&self, task: &str, action: TaskAction) -> bool {
        if action != TaskAction::Check {
            return false;
        }
        if task.starts_with("tsc:check:") {
            return true;
        }
        // `script:<package folder>:<script>`; exact names only, so
        // `lint:fix` (which rewrites files) is never run.
        let script = task
            .strip_prefix("script:")
            .and_then(|t| t.split_once(':'))
            .map(|(_, s)| s);
        matches!(script, Some("lint" | "typecheck" | "type-check" | "check"))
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
        let pm = manager(project).program();
        let mut tasks = Vec::new();
        let several = packages(project).count() > 1;
        if project.root.join("package.json").is_file() {
            tasks.push(task(
                "install".into(),
                format!("{pm} install"),
                None,
                TaskAction::Restore,
            ));
        }
        if project.root.join("tsconfig.json").is_file() {
            tasks.push(task(
                "tsc:build".into(),
                "tsc -b".into(),
                None,
                TaskAction::Build,
            ));
        }
        for (rel, name) in packages(project) {
            let dir = package_dir(project, rel);
            let suffix = if several {
                format!(" ({name})")
            } else {
                String::new()
            };
            if let Some(package) = read_package(&dir) {
                for script in package.scripts.keys() {
                    tasks.push(task(
                        format!("script:{rel}:{script}"),
                        format!("{pm} run {script}{suffix}"),
                        Some(name.to_owned()),
                        script_action(script),
                    ));
                }
                if let Some(runner) = runner(&package) {
                    tasks.push(task(
                        format!("test:{rel}"),
                        format!("{runner}{suffix}"),
                        Some(format!("{name} tests")),
                        TaskAction::Test,
                    ));
                }
            }
            // The root's TypeScript is checked by `tsc:build` (often a
            // solution file with only references).
            if rel != "." && dir.join("tsconfig.json").is_file() {
                tasks.push(task(
                    format!("tsc:check:{rel}"),
                    format!("tsc --noEmit{suffix}"),
                    Some(name.to_owned()),
                    TaskAction::Check,
                ));
            }
        }
        for target in project
            .targets
            .iter()
            .filter(|t| t.kind == TargetKind::Binary && t.frameworks.iter().any(|f| f == "node"))
        {
            tasks.push(task(
                format!("node:run:{}", target.name),
                format!("node {}", target.name),
                Some(target.name.clone()),
                TaskAction::Run,
            ));
        }
        Ok(tasks)
    }

    fn build_limits(&self, project: &ProjectDescriptor) -> Vec<String> {
        let used = manager(project).program();
        bun(project)
            .map(|file| {
                format!(
                    "This workspace uses Bun ({file}). Sorite does not run Bun: its scripts are started with {used}."
                )
            })
            .into_iter()
            .collect()
    }

    fn resolve_task(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        let unknown = || ProviderError::Invalid(format!("unknown JavaScript task `{}`", task.id));
        let known_package = |rel: &str| packages(project).any(|(r, _)| r == rel);
        let mut parser = JsParser::new(project.root.clone());
        let pm = manager(project);
        let node = PathBuf::from("node");
        let (program, args, cwd) = if task.id == "install" {
            (
                PathBuf::from(pm.program()),
                vec!["install".to_owned()],
                project.root.clone(),
            )
        } else if task.id == "tsc:build" {
            let tsc = tsc_script(&project.root, &project.root)?;
            parser.cwd = project.root.clone();
            (
                node,
                vec![tsc, "-b".into(), "--pretty".into(), "false".into()],
                project.root.clone(),
            )
        } else if let Some(rest) = task.id.strip_prefix("script:") {
            // `script:<package folder>:<script>`: the folder never holds a
            // `:`-free script name ambiguity because folders come first
            // and must be a discovered package.
            let (rel, script) = rest
                .split_once(':')
                .filter(|(rel, _)| known_package(rel))
                .ok_or_else(unknown)?;
            let dir = package_dir(project, rel);
            let package = read_package(&dir).ok_or_else(unknown)?;
            if !package.scripts.contains_key(script) {
                return Err(unknown());
            }
            parser.cwd = dir.clone();
            parser.dev_server = crate::providers::SERVER_SCRIPTS.contains(&script);
            (
                PathBuf::from(pm.program()),
                vec!["run".into(), script.to_owned()],
                dir,
            )
        } else if let Some(rel) = task.id.strip_prefix("test:") {
            if !known_package(rel) {
                return Err(unknown());
            }
            let dir = package_dir(project, rel);
            let package = read_package(&dir).ok_or_else(unknown)?;
            let runner = runner(&package).ok_or_else(unknown)?;
            let script = runner_script(&dir, &project.root, runner)?;
            let report = report_path(runner);
            parser.cwd = dir.clone();
            let args = match runner {
                "vitest" => {
                    parser.report = Some((Report::Junit, report.clone()));
                    vec![
                        script,
                        "run".into(),
                        "--reporter=default".into(),
                        "--reporter=junit".into(),
                        format!("--outputFile.junit={}", report.display()),
                    ]
                }
                _ => {
                    parser.report = Some((Report::Jest, report.clone()));
                    vec![
                        script,
                        "--ci".into(),
                        "--json".into(),
                        "--testLocationInResults".into(),
                        format!("--outputFile={}", report.display()),
                    ]
                }
            };
            (node, args, dir)
        } else if let Some(rel) = task.id.strip_prefix("tsc:check:") {
            if !known_package(rel) {
                return Err(unknown());
            }
            let dir = package_dir(project, rel);
            if !dir.join("tsconfig.json").is_file() {
                return Err(unknown());
            }
            let tsc = tsc_script(&dir, &project.root)?;
            parser.cwd = dir.clone();
            (
                node,
                vec![
                    tsc,
                    "--noEmit".into(),
                    "--pretty".into(),
                    "false".into(),
                    "-p".into(),
                    "tsconfig.json".into(),
                ],
                dir,
            )
        } else if let Some(file) = task.id.strip_prefix("node:run:") {
            let target = project
                .targets
                .iter()
                .find(|t| {
                    t.kind == TargetKind::Binary
                        && t.name == file
                        && t.frameworks.iter().any(|f| f == "node")
                })
                .ok_or_else(unknown)?;
            let path = project.root.join(&target.name);
            let cwd = path.parent().map(Path::to_path_buf).unwrap_or_default();
            parser.cwd = cwd.clone();
            let mut args = vec!["--enable-source-maps".to_owned()];
            if is_typescript(file) {
                match installed_package(&cwd, &project.root, "tsx")
                    .and_then(|(dir, p)| Some(bin_path(&dir, p.bin.get("tsx")?)))
                {
                    Some(tsx) => args = vec![tsx.to_string_lossy().into_owned()],
                    None => args.push("--experimental-strip-types".into()),
                }
            }
            args.push(path.to_string_lossy().into_owned());
            (node, args, cwd)
        } else {
            return Err(unknown());
        };
        Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program,
                args,
                cwd,
                env: BTreeMap::new(),
            },
            parser: Box::new(parser),
        })
    }
}

/// The project's own `tsc` (TypeScript's `lib/tsc.js`), never a global
/// one: a build must use the version the project pins.
fn tsc_script(dir: &Path, root: &Path) -> Result<String, ProviderError> {
    let (folder, _) = workspace_typescript(dir, root).ok_or_else(|| {
        ProviderError::Failed(
            "TypeScript is not installed in this project. Add it (`npm install --save-dev typescript`) and run the package manager's install; Sorite never installs packages.".into(),
        )
    })?;
    Ok(folder
        .join("lib")
        .join("tsc.js")
        .to_string_lossy()
        .into_owned())
}

/// The script of an installed test runner's command.
fn runner_script(dir: &Path, root: &Path, runner: &str) -> Result<String, ProviderError> {
    let missing = || {
        ProviderError::Failed(format!(
            "{runner} is declared but not installed. Run the package manager's install first; Sorite never installs packages."
        ))
    };
    let (folder, package) = installed_package(dir, root, runner).ok_or_else(missing)?;
    let bin = package.bin.get(runner).ok_or_else(missing)?;
    Ok(bin_path(&folder, bin).to_string_lossy().into_owned())
}

/// A package's `bin` script (`./bin/jest.js`) inside its folder.
pub(crate) fn bin_path(folder: &Path, bin: &str) -> PathBuf {
    // One component at a time, so the path uses the platform's separator.
    bin.split('/')
        .filter(|c| !c.is_empty() && *c != ".")
        .fold(folder.to_path_buf(), |path, c| path.join(c))
}

static REPORTS: AtomicU64 = AtomicU64::new(0);

/// A fresh report file name in the temporary folder, removed after it is
/// read.
pub(crate) fn report_path(runner: &str) -> PathBuf {
    let n = REPORTS.fetch_add(1, Ordering::Relaxed);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let ext = if runner == "vitest" { "xml" } else { "json" };
    ide_language_api::support::private_temp_dir().join(format!(
        "sorite-{runner}-{}-{stamp}-{n}.{ext}",
        std::process::id()
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Report {
    Junit,
    Jest,
}

/// Problems from `tsc`, ESLint's default output and uncaught Node errors
/// (mapped through source maps to the source a person wrote), and test
/// results from the runner's report file.
#[derive(Debug)]
pub(crate) struct JsParser {
    root: PathBuf,
    /// The folder relative paths are printed from.
    pub(crate) cwd: PathBuf,
    pub(crate) report: Option<(Report, PathBuf)>,
    /// A development server: its loopback address is noted.
    pub(crate) dev_server: bool,
    eslint_file: Option<PathBuf>,
    /// An error message waiting for its first stack frame in the project.
    pending_error: Option<String>,
    patterns: &'static Patterns,
}

/// What the tools print. Compiled once: a folder's tasks are all resolved
/// when it opens, each with a parser of its own.
#[derive(Debug)]
struct Patterns {
    tsc: Regex,
    tsc_pretty: Regex,
    eslint: Regex,
    frame: Regex,
    error_head: Regex,
}

impl Patterns {
    fn get() -> &'static Self {
        static PATTERNS: OnceLock<Patterns> = OnceLock::new();
        PATTERNS.get_or_init(|| Self {
            tsc: Regex::new(r"^(.+?)\((\d+),(\d+)\): (error|warning|message) (TS\d+): (.*)$")
                .expect("valid"),
            tsc_pretty: Regex::new(r"^(.+?):(\d+):(\d+) - (error|warning) (TS\d+): (.*)$")
                .expect("valid"),
            eslint: Regex::new(r"^\s+(\d+):(\d+)\s+(error|warning)\s+(.+?)(?:\s{2,}(\S+))?\s*$")
                .expect("valid"),
            frame: Regex::new(r"^\s+at (?:.*? \()?(?:file://)?(.+?):(\d+):(\d+)\)?\s*$")
                .expect("valid"),
            error_head: Regex::new(
                r"^(?:Uncaught )?((?:[A-Z]\w*)?(?:Error|Exception)(?: \[[A-Z_0-9]+\])?: .*)$",
            )
            .expect("valid"),
        })
    }
}

impl JsParser {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            cwd: root.clone(),
            root,
            report: None,
            dev_server: false,
            eslint_file: None,
            pending_error: None,
            patterns: Patterns::get(),
        }
    }

    fn path(&self, printed: &str) -> PathBuf {
        let p = Path::new(printed);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.cwd.join(p)
        }
    }

    /// A frame of the project's own code (not Node's, not a dependency's).
    fn own_frame(&self, path: &Path) -> bool {
        path.starts_with(&self.root) && !path.components().any(|c| c.as_os_str() == "node_modules")
    }
}

fn severity(text: &str) -> TaskSeverity {
    match text {
        "error" => TaskSeverity::Error,
        "warning" => TaskSeverity::Warning,
        _ => TaskSeverity::Note,
    }
}

impl OutputParser for JsParser {
    fn line(&mut self, _stream: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        let line = line.trim_end_matches('\r');
        if let Some(c) = self
            .patterns
            .tsc
            .captures(line)
            .or_else(|| self.patterns.tsc_pretty.captures(line))
        {
            out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                source: None,
                code: None,
                path: self.path(&c[1]),
                line: c[2].parse().unwrap_or(1),
                column: c[3].parse().ok(),
                severity: severity(&c[4]),
                message: format!("{} ({})", &c[6], &c[5]),
            }));
            return;
        }
        // ESLint "stylish": a file name line, then indented problems.
        let trimmed = line.trim();
        if !line.starts_with(' ') && Path::new(trimmed).is_absolute() && !trimmed.contains("  ") {
            self.eslint_file = Some(PathBuf::from(trimmed));
            return;
        }
        if let Some(file) = &self.eslint_file
            && let Some(c) = self.patterns.eslint.captures(line)
        {
            let rule = c
                .get(5)
                .map(|r| format!(" ({})", r.as_str()))
                .unwrap_or_default();
            out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                source: None,
                code: None,
                path: file.clone(),
                line: c[1].parse().unwrap_or(1),
                column: c[2].parse().ok(),
                severity: severity(&c[3]),
                message: format!("{}{rule}", &c[4]),
            }));
            return;
        }
        if trimmed.is_empty() {
            self.eslint_file = None;
        }
        if let Some(c) = self.patterns.error_head.captures(trimmed) {
            self.pending_error = Some(c[1].to_owned());
            return;
        }
        if self.pending_error.is_some()
            && let Some(c) = self.patterns.frame.captures(line)
        {
            let path = self.path(&c[1]);
            if !self.own_frame(&path) {
                return;
            }
            let (mut path, mut line_no, mut column) =
                (path, c[2].parse().unwrap_or(1), c[3].parse().ok());
            // Without `--enable-source-maps` the frame is in generated
            // code: map it to the source.
            if let Some(Ok(map)) = crate::sourcemap::for_generated(&path)
                && let Some(original) = map.original(line_no, column.unwrap_or(1))
            {
                path = original.path;
                line_no = original.line;
                column = Some(original.column);
            }
            out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                source: None,
                code: None,
                path,
                line: line_no,
                column,
                severity: TaskSeverity::Error,
                message: self.pending_error.take().unwrap_or_default(),
            }));
            return;
        }
        if self.dev_server
            && let Some(url) = crate::debug::dev_server_url(line)
        {
            self.dev_server = false;
            out.push(ParsedItem::Diagnostic(TaskDiagnostic {
                source: None,
                code: None,
                path: self.cwd.join("package.json"),
                line: 1,
                column: None,
                severity: TaskSeverity::Note,
                message: format!("development server at {url}"),
            }));
        }
    }

    fn finish(&mut self, out: &mut Vec<ParsedItem>) {
        let Some((kind, path)) = self.report.take() else {
            return;
        };
        let size = std::fs::metadata(&path).map(|m| m.len()).ok();
        let text = match size {
            Some(n) if n <= MAX_REPORT_BYTES => std::fs::read_to_string(&path).ok(),
            Some(_) => {
                out.push(ParsedItem::Malformed(format!(
                    "{} is larger than {MAX_REPORT_BYTES} bytes; results not read",
                    path.display()
                )));
                None
            }
            None => None,
        };
        let _ = std::fs::remove_file(&path);
        let Some(text) = text else {
            return;
        };
        let results = match kind {
            Report::Junit => parse_junit(&text, &self.cwd),
            Report::Jest => parse_jest(&text),
        };
        match results {
            Ok(results) => out.extend(results.into_iter().map(ParsedItem::Test)),
            Err(e) => out.push(ParsedItem::Malformed(e)),
        }
    }
}

/// `file:line:col` in a failure text, for the failure's location.
fn location_in(text: &str, cwd: &Path) -> Option<(PathBuf, u32)> {
    let re =
        Regex::new(r"(?:\(|❯ |at |^)((?:/|[A-Za-z]:\\|\w)[^\s():]*\.[cm]?[jt]sx?):(\d+):(\d+)")
            .expect("valid");
    text.lines().find_map(|l| {
        let c = re.captures(l.trim())?;
        let p = Path::new(&c[1]);
        let p = if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        };
        Some((p, c[2].parse().ok()?))
    })
}

/// Vitest's JUnit report.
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
        let class = case.attribute("classname").unwrap_or("");
        let failure = case
            .children()
            .find(|c| c.has_tag_name("failure") || c.has_tag_name("error"));
        let skipped = case.children().any(|c| c.has_tag_name("skipped"));
        let (outcome, message) = match failure {
            Some(f) => {
                let body = f.text().unwrap_or("").trim();
                let message = f.attribute("message").unwrap_or("").trim();
                let text = if body.is_empty() { message } else { body };
                (TestOutcome::Failed, Some(text.to_owned()))
            }
            None if skipped => (TestOutcome::Skipped, None),
            None => (TestOutcome::Passed, None),
        };
        let location = message
            .as_deref()
            .and_then(|m| location_in(m, cwd))
            .or_else(|| {
                let file = cwd.join(class);
                file.is_file().then_some((file, 1))
            });
        out.push(TestResult {
            case: None,
            duration: None,
            details: None,
            name: if class.is_empty() {
                name.to_owned()
            } else {
                format!("{class} > {name}")
            },
            outcome,
            message,
            location: if outcome == TestOutcome::Failed {
                location
            } else {
                None
            },
        });
    }
    Ok(out)
}

/// Jest's `--json` report.
pub(crate) fn parse_jest(text: &str) -> Result<Vec<TestResult>, String> {
    let json: Value = serde_json::from_str(text).map_err(|e| format!("Jest report: {e}"))?;
    let mut out = Vec::new();
    for file in json
        .get("testResults")
        .and_then(Value::as_array)
        .ok_or("Jest report: no testResults")?
    {
        let path = file.get("name").and_then(Value::as_str).unwrap_or("");
        let assertions = file.get("assertionResults").and_then(Value::as_array);
        if assertions.is_none_or(|a| a.is_empty())
            && file.get("status").and_then(Value::as_str) == Some("failed")
        {
            // The file failed before any test ran (a syntax error).
            out.push(TestResult {
                case: None,
                duration: None,
                details: None,
                name: path.to_owned(),
                outcome: TestOutcome::Failed,
                message: file
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                location: Some((PathBuf::from(path), 1)),
            });
            continue;
        }
        for a in assertions.into_iter().flatten() {
            if out.len() >= MAX_RESULTS {
                return Ok(out);
            }
            let outcome = match a.get("status").and_then(Value::as_str) {
                Some("passed") => TestOutcome::Passed,
                Some("failed") => TestOutcome::Failed,
                _ => TestOutcome::Skipped,
            };
            let message = a
                .get("failureMessages")
                .and_then(Value::as_array)
                .and_then(|m| m.first())
                .and_then(Value::as_str)
                .map(str::to_owned);
            let line = a
                .get("location")
                .and_then(|l| l.get("line"))
                .and_then(Value::as_u64)
                .and_then(|l| u32::try_from(l).ok());
            out.push(TestResult {
                case: None,
                duration: None,
                details: None,
                name: a
                    .get("fullName")
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_owned(),
                outcome,
                location: (outcome == TestOutcome::Failed)
                    .then(|| {
                        message
                            .as_deref()
                            .and_then(|m| location_in(m, Path::new("/")))
                            .filter(|(p, _)| p == Path::new(path))
                            .or_else(|| Some((PathBuf::from(path), line?)))
                    })
                    .flatten(),
                message,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
