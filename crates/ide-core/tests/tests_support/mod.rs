//! The synthetic tests providers and fixture shared by the test explorer
//! and coverage tests (Phase 3 026, 027).
#![allow(dead_code)]
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::provider::{
    AgentTests, BuildDefinition, BuildVariables, CancelToken, Invocation, LanguageProvider,
    OutputParser, OutputStream, ParsedItem, ProjectDescriptor, ProviderError, ProviderId,
    ProviderRole, TaskPlan, TestOutcome, TestResult, WorkspaceSnapshot, definition_plan,
};
use ide_core::languages::testing::{
    CoverageSetup, TestFile, TestItem, TestKind, TestRequest, TestSelection, TestSource,
};
use ide_core::test_explorer::{TestRunId, TestRunState, TestStatus};
use ide_core::{Ide, IdeOptions, ProjectsState};

pub fn built(package: &str, bin: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("{bin}{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", package, "--bin", bin])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// Language `lang`: projects marked by `<lang>.proj`, tests declared as
/// `test NAME` lines in `*.<lang>t` files (id `<file>::NAME`). Runs print
/// the lines of `.results.txt` (`PASS id`, `FAIL id message`, `SKIP id`,
/// `ERR id`, `SLEEP ms`) for the selected tests, and `SKIP id` for every
/// other result line, as runners report filtered-out tests. Listings print
/// `FOUND id` for each line of `.found.txt`.
#[derive(Debug)]
pub struct Spec {
    pub id: ProviderId,
    pub lang: &'static str,
    pub proc: PathBuf,
}

impl LanguageProvider for Spec {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project, ProviderRole::Tests]
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        _: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        let marker = format!("{}.proj", self.lang);
        Ok(snapshot
            .files()
            .filter(|e| e.file_name() == marker)
            .map(|e| ProjectDescriptor {
                id: format!("{}#{}", self.id, e.folder()),
                provider: self.id.clone(),
                root: snapshot.absolute(e.folder()),
                language: LanguageId::new(self.lang),
                model: Default::default(),
                toolchain: None,
                targets: Vec::new(),
            })
            .collect())
    }
    fn test_files(&self, _: &ProjectDescriptor, snapshot: &WorkspaceSnapshot) -> Vec<TestFile> {
        let suffix = format!(".{}t", self.lang);
        snapshot
            .files()
            .filter(|e| e.path.ends_with(&suffix))
            .map(|e| TestFile {
                path: e.path.clone(),
                context: String::new(),
            })
            .collect()
    }
    fn discover_tests(&self, _: &ProjectDescriptor, source: &TestSource) -> Vec<TestItem> {
        let mut items = vec![TestItem::suite(source.path, source.path, None)];
        for (n, line) in source.text.lines().enumerate() {
            if let Some(name) = line.strip_prefix("test ") {
                items.push(
                    TestItem::test(
                        format!("{}::{name}", source.path),
                        name,
                        Some(source.path.to_owned()),
                    )
                    .at(source.path, u32::try_from(n + 1).unwrap()),
                );
            }
        }
        items
    }
    fn coverage(
        &self,
        project: &ProjectDescriptor,
        folder: &Path,
    ) -> Result<CoverageSetup, ProviderError> {
        self.coverage_setup(project, folder)
    }
    fn resolve_tests(
        &self,
        project: &ProjectDescriptor,
        request: &TestRequest,
    ) -> Result<TaskPlan, ProviderError> {
        let read = |name: &str| fs::read_to_string(project.root.join(name)).unwrap_or_default();
        let mut steps = Vec::new();
        match request {
            TestRequest::List => {
                for id in read(".found.txt").lines() {
                    steps.push(format!("out:FOUND {id}"));
                }
            }
            // Coverage: `spec` copies `.coverage.src` into the folder with
            // the tests (one step); `spek` copies it in a report step.
            TestRequest::CoverageReport { folder } => {
                steps.push(format!(
                    "copy:{}=>{}",
                    project.root.join(".coverage.src").display(),
                    folder.join("report.info").display()
                ));
            }
            TestRequest::Run(selection) | TestRequest::Coverage { selection, .. } => {
                if let TestRequest::Coverage { folder, .. } = request
                    && self.lang == "spec"
                {
                    steps.push(format!(
                        "copy:{}=>{}",
                        project.root.join(".coverage.src").display(),
                        folder.join("lcov.info").display()
                    ));
                }
                let wanted = |id: &str| match selection {
                    TestSelection::All => true,
                    TestSelection::Items(items) => items.iter().any(|r| {
                        r.id == id
                            || (r.kind == TestKind::Suite && id.starts_with(&format!("{}::", r.id)))
                    }),
                };
                for line in read(".results.txt").lines() {
                    let mut words = line.splitn(3, ' ');
                    let (verb, id) = (words.next().unwrap(), words.next().unwrap_or(""));
                    if verb == "SLEEP" {
                        steps.push(format!("sleep:{id}"));
                    } else if wanted(id) {
                        steps.push(format!("out:{line}"));
                    } else {
                        steps.push(format!("out:SKIP {id}"));
                    }
                }
            }
        }
        if self.lang == "spec" && matches!(request, TestRequest::Coverage { .. }) {
            // The report lands as the tests finish, after the results.
            let copy = steps.remove(0);
            steps.push(copy);
        }
        if let TestRequest::Coverage {
            folder,
            by_test: true,
            ..
        } = request
        {
            steps.push(format!(
                "copy:{}=>{}",
                project.root.join(".line-tests.src").display(),
                folder.join("line-tests.json").display()
            ));
        }
        let mut args = vec!["script".to_owned()];
        args.extend(steps);
        Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program: self.proc.clone(),
                args,
                cwd: project.root.clone(),
                env: Default::default(),
            },
            parser: Box::new(Lines),
        })
    }

    /// The definition is the project's file.
    fn agent_tests(
        &self,
        project: &ProjectDescriptor,
        request: Option<&TestRequest>,
        _: &BuildVariables<'_>,
    ) -> Result<AgentTests, ProviderError> {
        let mut definition = BuildDefinition::default();
        definition
            .files
            .insert(project.root.join(format!("{}.proj", self.lang)));
        definition
            .programs
            .insert("runner".into(), self.proc.clone());
        Ok(AgentTests {
            plan: match request {
                Some(request) => self.resolve_tests(project, request)?,
                None => definition_plan(&self.proc, &project.root, Default::default()),
            },
            builds: !project.root.join(".built-before").exists(),
            definition,
        })
    }
}

impl Spec {
    fn coverage_setup(
        &self,
        project: &ProjectDescriptor,
        folder: &Path,
    ) -> Result<CoverageSetup, ProviderError> {
        if project.root.join("no-coverage").exists() {
            return Err(ProviderError::Invalid("no coverage tool here".into()));
        }
        Ok(match self.lang {
            "spec" => CoverageSetup {
                reports: vec![folder.join("lcov.info")],
                line_tests: Some("line-tests.json".into()),
                requires: "the spec coverage tool".into(),
                ..Default::default()
            },
            _ => CoverageSetup {
                files: vec![("settings.txt".into(), "on".into())],
                reports: vec![folder.to_path_buf()],
                report_step: true,
                requires: "the spek coverage tool".into(),
                ..Default::default()
            },
        })
    }
}

#[derive(Debug)]
pub struct Lines;

impl OutputParser for Lines {
    fn line(&mut self, _: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        let mut words = line.splitn(3, ' ');
        let (verb, id) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        let outcome = match verb {
            "PASS" => TestOutcome::Passed,
            "FAIL" => TestOutcome::Failed,
            "SKIP" => TestOutcome::Skipped,
            "ERR" => TestOutcome::Errored,
            "FOUND" => {
                let label = id.rsplit("::").next().unwrap_or(id);
                out.push(ParsedItem::Discovered(TestItem::test(id, label, None)));
                return;
            }
            _ => return,
        };
        // `id[case]` is a case of a parametrised test.
        let (id, case) = match id.strip_suffix(']').and_then(|i| i.split_once('[')) {
            Some((id, case)) => (id, Some(case.to_owned())),
            None => (id, None),
        };
        let mut result = TestResult::new(id, outcome);
        result.case = case;
        result.message = words.next().map(str::to_owned);
        // `\n` in a message makes it the details, as a tool prints them.
        if let Some(all) = result.message.as_mut().filter(|m| m.contains("\\n")) {
            let text = all.replace("\\n", "\n");
            *all = text.lines().next().unwrap_or_default().to_owned();
            result.details = Some(text);
        }
        out.push(ParsedItem::Test(result));
    }
}

pub fn manifest(lang: &str) -> String {
    format!(
        "manifest_version = 2\nid = \"test.{lang}\"\nname = \"{lang}\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
         [[contributes.languages]]\nid = \"{lang}\"\nname = \"{lang}\"\nextensions = [\"{lang}t\"]\n\
         providers = {{ project = \"test.{lang}/p\", tests = \"test.{lang}/p\" }}\n"
    )
}

pub struct Fixture {
    pub _dir: tempfile::TempDir,
    pub root: PathBuf,
    pub ide: Ide,
}

impl Fixture {
    pub fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

pub const CART: &str = "test adds\ntest wrong\n\ntest cases\ntest quiet\ntest later\ntest broken\n";

/// Project `shop` (language `spec`, nested at `app/shop`) and project
/// `tools` (language `spek`).
pub fn fixture(trusted: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    for (path, text) in [
        ("app/shop/spec.proj", ""),
        ("app/shop/cart.spect", CART),
        ("app/shop/nested/more.spect", "test deep\n"),
        // Six levels below the project root, as Java packages are.
        ("app/shop/nested/a/b/c/d/far.spect", "test far\n"),
        ("tools/spek.proj", ""),
        ("tools/lint.spekt", "test lints\n"),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let ide = open_ide(dir.path(), &root, trusted);
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

/// An Ide on the fixture's configuration folder and workspace, once its
/// projects and static test discovery are ready.
pub fn open_ide(dir: &Path, root: &Path, trusted: bool) -> Ide {
    let proc = built("ide-process", "ide-fake-proc");
    let mut options = IdeOptions::new(ConfigPaths::at(dir.join("config")));
    options.extra_extensions = ["spec", "spek"].iter().map(|l| manifest(l)).collect();
    options.providers = ["spec", "spek"]
        .into_iter()
        .map(|lang| {
            Arc::new(Spec {
                id: ProviderId::parse(&format!("test.{lang}/p")).unwrap(),
                lang,
                proc: proc.clone(),
            }) as Arc<dyn LanguageProvider>
        })
        .collect();
    let mut ide = Ide::new(options);
    ide.open_workspace(root).unwrap();
    if trusted {
        ide.set_workspace_trust(true).unwrap();
    }
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    wait(&mut ide, "static test discovery", |ide| {
        let projects = ide.test_projects();
        projects.len() == 2 && projects.iter().all(|p| p.scanned)
    });
    ide
}

impl Fixture {
    /// Close the Ide (its history is written) and open a new one on the
    /// same folders, as a restart does.
    pub fn restart(&mut self, trusted: bool) {
        self.ide.shutdown();
        self.ide = open_ide(self._dir.path(), &self.root, trusted);
    }
}

pub fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

pub fn finish(ide: &mut Ide, run: TestRunId) -> ide_core::test_explorer::TestRun {
    wait(ide, "the test run", |ide| {
        ide.test_run(run)
            .is_some_and(|r| r.state != TestRunState::Running)
    });
    ide.test_run(run).unwrap()
}

/// Wait until an agent session's test run `run` and its coverage step
/// have settled, reading core state only (no agent call is made, so no
/// operation is counted).
pub fn settle_agent_tests(
    ide: &mut Ide,
    session: ide_core::contracts::wire::AgentSessionId,
    run: u64,
) {
    wait(ide, "the agent test run to settle", |ide| {
        ide.agent_test_settled(session, run)
    });
}

pub const SHOP: &str = "test.spec/p#app/shop";

pub fn id(name: &str) -> String {
    format!("cart.spect::{name}")
}

pub fn status(ide: &Ide, name: &str) -> TestStatus {
    ide.test_node(SHOP, &id(name)).unwrap().status
}

pub fn results(f: &Fixture, lines: &[&str]) {
    f.write("app/shop/.results.txt", &(lines.join("\n") + "\n"));
}

pub fn run_all(f: &mut Fixture) -> ide_core::test_explorer::TestRun {
    let run = f.ide.run_tests(SHOP, TestSelection::All).unwrap();
    finish(&mut f.ide, run)
}
