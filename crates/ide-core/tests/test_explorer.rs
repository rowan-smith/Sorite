//! Phase 3 026: the test explorer against synthetic tests providers (two
//! registrants, so nothing depends on one language). Static discovery,
//! gutter marks and filters; trust refusal; how results land (the worst of
//! several, filtered-out skips ignored, no result means unknown, unexpected
//! ids added); bounded history; cancel; stale marking and rescans of
//! edited files; listings; results kept across a new discovery; and the
//! `test.*` commands.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::provider::{
    CancelToken, Invocation, LanguageProvider, OutputParser, OutputStream, ParsedItem,
    ProjectDescriptor, ProviderError, ProviderId, ProviderRole, TaskPlan, TestOutcome, TestResult,
    WorkspaceSnapshot,
};
use ide_core::languages::testing::{
    TestFile, TestItem, TestKind, TestRef, TestRequest, TestSelection, TestSource,
};
use ide_core::test_explorer::{MAX_TEST_HISTORY, TestFilter, TestRunId, TestRunState, TestStatus};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions, ProjectsState};

fn built(package: &str, bin: &str) -> PathBuf {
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
/// the lines of `results.txt` (`PASS id`, `FAIL id message`, `SKIP id`,
/// `ERR id`, `SLEEP ms`) for the selected tests, and `SKIP id` for every
/// other result line, as runners report filtered-out tests. Listings print
/// `FOUND id` for each line of `found.txt`.
#[derive(Debug)]
struct Spec {
    id: ProviderId,
    lang: &'static str,
    proc: PathBuf,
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
    fn resolve_tests(
        &self,
        project: &ProjectDescriptor,
        request: &TestRequest,
    ) -> Result<TaskPlan, ProviderError> {
        let read = |name: &str| fs::read_to_string(project.root.join(name)).unwrap_or_default();
        let mut steps = Vec::new();
        match request {
            TestRequest::List => {
                for id in read("found.txt").lines() {
                    steps.push(format!("out:FOUND {id}"));
                }
            }
            TestRequest::Run(selection) => {
                let wanted = |id: &str| match selection {
                    TestSelection::All => true,
                    TestSelection::Items(items) => items.iter().any(|r| {
                        r.id == id
                            || (r.kind == TestKind::Suite && id.starts_with(&format!("{}::", r.id)))
                    }),
                };
                for line in read("results.txt").lines() {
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
        let mut args = vec!["script".to_owned()];
        args.extend(steps);
        Ok(TaskPlan {
            invocation: Invocation {
                program: self.proc.clone(),
                args,
                cwd: project.root.clone(),
                env: Default::default(),
            },
            parser: Box::new(Lines),
        })
    }
}

#[derive(Debug)]
struct Lines;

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
        let mut result = TestResult::new(id, outcome);
        result.message = words.next().map(str::to_owned);
        out.push(ParsedItem::Test(result));
    }
}

fn manifest(lang: &str) -> String {
    format!(
        "manifest_version = 2\nid = \"test.{lang}\"\nname = \"{lang}\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
         [[contributes.languages]]\nid = \"{lang}\"\nname = \"{lang}\"\nextensions = [\"{lang}t\"]\n\
         providers = {{ project = \"test.{lang}/p\", tests = \"test.{lang}/p\" }}\n"
    )
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

impl Fixture {
    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

const CART: &str = "test adds\ntest wrong\n\ntest cases\ntest quiet\ntest later\ntest broken\n";

/// Project `shop` (language `spec`, nested at `app/shop`) and project
/// `tools` (language `spek`).
fn fixture(trusted: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    for (path, text) in [
        ("app/shop/spec.proj", ""),
        ("app/shop/cart.spect", CART),
        ("app/shop/nested/more.spect", "test deep\n"),
        ("tools/spek.proj", ""),
        ("tools/lint.spekt", "test lints\n"),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let proc = built("ide-process", "ide-fake-proc");
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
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
    ide.open_workspace(&root).unwrap();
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
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn finish(ide: &mut Ide, run: TestRunId) -> ide_core::test_explorer::TestRun {
    wait(ide, "the test run", |ide| {
        ide.test_run(run)
            .is_some_and(|r| r.state != TestRunState::Running)
    });
    ide.test_run(run).unwrap()
}

const SHOP: &str = "test.spec/p#app/shop";

fn id(name: &str) -> String {
    format!("cart.spect::{name}")
}

fn status(ide: &Ide, name: &str) -> TestStatus {
    ide.test_node(SHOP, &id(name)).unwrap().status
}

fn results(f: &Fixture, lines: &[&str]) {
    f.write("app/shop/results.txt", &(lines.join("\n") + "\n"));
}

fn run_all(f: &mut Fixture) -> ide_core::test_explorer::TestRun {
    let run = f.ide.run_tests(SHOP, TestSelection::All).unwrap();
    finish(&mut f.ide, run)
}

#[test]
fn static_discovery_marks_and_filters_need_no_trust_and_runs_do() {
    let mut f = fixture(false);
    let projects = f.ide.test_projects();
    let ids: Vec<&str> = projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, [SHOP, "test.spek/p#tools"], "both registrants");
    assert_eq!(projects[0].tests, 7, "{projects:?}");
    assert!(projects.iter().all(|p| !p.listed));

    // The tree: file suites, tests below them, nested folders included.
    let nested = f
        .ide
        .test_node(SHOP, "nested/more.spect::deep")
        .expect("a test in a nested folder");
    assert_eq!(nested.item.parent.as_deref(), Some("nested/more.spect"));
    assert_eq!(nested.status, TestStatus::Unknown);

    // Gutter marks: zero-based lines of the declarations.
    let doc = f
        .ide
        .open_file(&f.root.join("app/shop/cart.spect"))
        .unwrap();
    let marks = f.ide.test_marks(doc);
    let lines: Vec<(u32, &str)> = marks
        .iter()
        .filter(|m| m.kind == TestKind::Test)
        .map(|m| (m.line, m.id.as_str()))
        .collect();
    assert_eq!(lines[0], (0, "cart.spect::adds"));
    assert_eq!(lines[2], (3, "cart.spect::cases"));

    // Filters search labels and ids across projects.
    let found = f.ide.find_tests(&TestFilter {
        text: "LINT".into(),
        status: None,
    });
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].1.item.id, "lint.spekt::lints");

    // Listing and running execute workspace code: refused here, and so
    // are the commands.
    let refused = f.ide.run_tests(SHOP, TestSelection::All).unwrap_err();
    assert!(refused.contains("trust"), "{refused}");
    assert!(f.ide.list_tests(SHOP).unwrap_err().contains("trust"));
    assert!(f.ide.execute_command("test.runAll", None).is_err());
    assert!(f.ide.test_runs().is_empty());
}

#[test]
fn results_take_the_worst_ignore_filtered_skips_and_never_guess() {
    let mut f = fixture(true);
    results(
        &f,
        &[
            "PASS cart.spect::adds",
            "FAIL cart.spect::wrong two and two",
            // Two parametrised cases: the failure stands.
            "PASS cart.spect::cases",
            "FAIL cart.spect::cases case 2",
            "PASS cart.spect::cases",
            "SKIP cart.spect::later",
            "ERR cart.spect::broken setup failed",
            "PASS cart.spect::generated",
        ],
    );
    let all = run_all(&mut f);
    assert_eq!(all.state, TestRunState::Finished);
    assert_eq!(
        (
            all.passed,
            all.failed,
            all.errored,
            all.skipped,
            all.without_result,
            all.unexpected
        ),
        // Counted per test: `cases` once, as failed.
        (2, 2, 1, 1, 2, 1),
        "{all:?}"
    );
    assert_eq!(status(&f.ide, "adds"), TestStatus::Passed);
    assert_eq!(status(&f.ide, "wrong"), TestStatus::Failed);
    let wrong = f.ide.test_node(SHOP, &id("wrong")).unwrap();
    assert_eq!(wrong.message.as_deref(), Some("two and two"));
    let cases = f.ide.test_node(SHOP, &id("cases")).unwrap();
    assert_eq!(cases.status, TestStatus::Failed);
    assert_eq!(cases.message.as_deref(), Some("case 2"));
    // History holds earlier runs' statuses: three results in one first
    // run leave none.
    assert!(cases.history.is_empty(), "{cases:?}");
    assert_eq!(status(&f.ide, "later"), TestStatus::Skipped);
    assert_eq!(status(&f.ide, "broken"), TestStatus::Errored);
    // A test the tool said nothing about is unknown, though it exited 0.
    let quiet = f.ide.test_node(SHOP, &id("quiet")).unwrap();
    assert_eq!(quiet.status, TestStatus::Unknown);
    assert!(
        quiet.message.as_deref().unwrap().contains("no result"),
        "{quiet:?}"
    );
    // A result for an id discovery did not know is kept.
    assert_eq!(status(&f.ide, "generated"), TestStatus::Passed);

    // One test: the runner reports the others as skipped; they keep
    // their own results and history.
    let before = f.ide.test_node(SHOP, &id("wrong")).unwrap().history.len();
    let run = f
        .ide
        .run_tests(SHOP, TestSelection::Items(vec![TestRef::test(id("adds"))]))
        .unwrap();
    let one = finish(&mut f.ide, run);
    assert_eq!((one.passed, one.skipped), (1, 0), "{one:?}");
    assert_eq!(status(&f.ide, "wrong"), TestStatus::Failed);
    assert_eq!(
        f.ide.test_node(SHOP, &id("wrong")).unwrap().history.len(),
        before
    );

    // Rerun failures: the failed and the errored ones, nothing else.
    let run = f.ide.rerun_failed_tests(SHOP).unwrap();
    let rerun = finish(&mut f.ide, run);
    assert_eq!((rerun.failed, rerun.errored, rerun.passed), (2, 1, 0));

    // A suite selects the tests below it.
    let run = f
        .ide
        .run_tests(
            SHOP,
            TestSelection::Items(vec![TestRef::suite("cart.spect")]),
        )
        .unwrap();
    let suite = finish(&mut f.ide, run);
    assert_eq!(suite.without_result, 2, "quiet and the scan-only ones");

    // History is bounded.
    for _ in 0..MAX_TEST_HISTORY + 2 {
        run_all(&mut f);
    }
    let adds = f.ide.test_node(SHOP, &id("adds")).unwrap();
    assert_eq!(adds.history.len(), MAX_TEST_HISTORY);
    assert!(f.ide.test_runs().len() <= ide_core::test_explorer::MAX_TEST_RUNS);

    // A new discovery keeps the results of projects that remain.
    f.ide.request_projects().unwrap();
    wait(&mut f.ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    wait(&mut f.ide, "static test discovery", |ide| {
        ide.test_projects().iter().all(|p| p.scanned)
    });
    assert_eq!(status(&f.ide, "wrong"), TestStatus::Failed);
}

#[test]
fn a_cancelled_run_leaves_its_tests_unknown() {
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds", "SLEEP 30000"]);
    let run = f.ide.run_tests(SHOP, TestSelection::All).unwrap();
    wait(&mut f.ide, "the run to start", |ide| {
        ide.test_node(SHOP, &id("wrong")).is_some_and(|n| n.running)
    });
    assert!(f.ide.execute_command("test.cancel", None).is_ok());
    let cancelled = finish(&mut f.ide, run);
    assert_eq!(cancelled.state, TestRunState::Cancelled);
    let wrong = f.ide.test_node(SHOP, &id("wrong")).unwrap();
    assert_eq!(wrong.status, TestStatus::Unknown);
    assert!(wrong.message.as_deref().unwrap().contains("cancelled"));
    assert!(!wrong.running);
    // Nothing left to cancel.
    assert!(f.ide.execute_command("test.cancel", None).is_err());
}

#[test]
fn editing_marks_results_stale_and_rescans_the_file() {
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds"]);
    run_all(&mut f);
    let path = f.root.join("app/shop/cart.spect");
    let doc = f.ide.open_file(&path).unwrap();
    f.ide.edit(doc, EditCommand::Insert("test fresh\n".into()));
    let adds = f.ide.test_node(SHOP, &id("adds")).unwrap();
    assert!(adds.stale, "{adds:?}");
    assert_eq!(adds.status, TestStatus::Passed, "kept, but marked");
    // The edited text (not the file on disk) is scanned again.
    wait(&mut f.ide, "the rescan", |ide| {
        ide.test_node(SHOP, &id("fresh")).is_some()
    });
    let marks = f.ide.test_marks(doc);
    assert!(
        marks
            .iter()
            .any(|m| m.id == id("adds") && m.line == 1 && m.stale),
        "{marks:?}"
    );
    // Tests in other files are not stale.
    assert!(
        !f.ide
            .test_node(SHOP, "nested/more.spect::deep")
            .unwrap()
            .stale
    );
}

#[test]
fn a_listing_adds_what_the_tool_knows() {
    let mut f = fixture(true);
    f.write(
        "app/shop/found.txt",
        "cart.spect::adds\ncart.spect::generated\n",
    );
    assert!(f.ide.execute_command("test.discover", None).is_ok());
    wait(&mut f.ide, "the listings", |ide| {
        ide.test_runs()
            .iter()
            .all(|r| r.state != TestRunState::Running)
            && ide.test_projects().iter().all(|p| p.listed)
    });
    let generated = f.ide.test_node(SHOP, &id("generated")).unwrap();
    assert!(generated.from_listing);
    assert!(f.ide.test_node(SHOP, &id("adds")).unwrap().from_listing);
    // Statically found tests stay.
    assert!(f.ide.test_node(SHOP, &id("wrong")).is_some());
}

#[test]
fn the_commands_run_all_projects_and_the_test_at_the_cursor() {
    let mut f = fixture(true);
    results(&f, &["PASS cart.spect::adds", "FAIL cart.spect::wrong no"]);
    f.write("tools/results.txt", "PASS lint.spekt::lints\n");
    assert!(
        f.ide
            .execute_command("test.rerunFailed", None)
            .unwrap_err()
            .contains("no test failed")
    );
    f.ide.execute_command("test.runAll", None).unwrap();
    wait(&mut f.ide, "both runs", |ide| {
        let runs = ide.test_runs();
        runs.len() == 2 && runs.iter().all(|r| r.state == TestRunState::Finished)
    });
    assert_eq!(
        f.ide
            .test_node("test.spek/p#tools", "lint.spekt::lints")
            .unwrap()
            .status,
        TestStatus::Passed
    );
    f.ide.execute_command("test.rerunFailed", None).unwrap();
    wait(&mut f.ide, "the rerun", |ide| {
        let runs = ide.test_runs();
        runs.len() == 3 && runs.iter().all(|r| r.state == TestRunState::Finished)
    });
    let rerun = f.ide.test_runs().last().cloned().unwrap();
    assert_eq!((rerun.failed, rerun.passed), (1, 0), "{rerun:?}");

    // At the cursor: inside `wrong`'s block (on the blank line after it),
    // only that test runs.
    let path: &Path = &f.root.join("app/shop/cart.spect");
    let doc = f.ide.open_file(path).unwrap();
    let blank = CART.find("\n\n").unwrap() + 1;
    f.ide.set_selection(doc, Selection::caret(blank));
    f.ide
        .execute_command("test.runAtCursor", Some(doc))
        .unwrap();
    wait(&mut f.ide, "the cursor run", |ide| {
        let runs = ide.test_runs();
        runs.len() == 4 && runs.iter().all(|r| r.state == TestRunState::Finished)
    });
    let at = f.ide.test_runs().last().cloned().unwrap();
    assert_eq!((at.failed, at.passed, at.skipped), (1, 0, 0), "{at:?}");
}
