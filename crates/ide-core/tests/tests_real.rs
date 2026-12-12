//! Phase 3 026: test discovery and runs against the real test tools, one
//! slice per ecosystem. Each slice discovers statically, lists, runs all
//! (pass, fail, skip), runs one test, reruns failures, cancels, marks
//! stale results, and is refused in an untrusted folder; representative
//! slices also debug one test.
//!
//! Opt-in (`#[ignore]`): `cargo test -p ide-core --test tests_real --
//! --ignored --test-threads=1`. The real-toolchains CI job runs them.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::testing::{TestKind, TestRef, TestSelection};
use ide_core::test_explorer::{TestRunId, TestRunState, TestStatus};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions, ProjectsState};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(name);
        fs::create_dir_all(&root).unwrap();
        Fixture {
            root: ide_core::workspace::canonicalize(&root).unwrap(),
            config: dir.path().join("config"),
            _dir: dir,
        }
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn open(&self, trusted: bool) -> Ide {
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&self.config)));
        ide.open_workspace(&self.root).unwrap();
        if trusted {
            ide.set_workspace_trust(true).unwrap();
        }
        ide.request_projects().unwrap();
        wait(&mut ide, "project discovery", 60, |ide| {
            matches!(ide.projects(), ProjectsState::Ready(_))
        });
        ide
    }
}

fn wait(ide: &mut Ide, what: &str, seconds: u64, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The one project with a tests provider, once static discovery ran.
fn project(ide: &mut Ide) -> String {
    wait(ide, "static test discovery", 60, |ide| {
        ide.test_projects().iter().any(|p| p.scanned)
    });
    let projects = ide.test_projects();
    assert_eq!(projects.len(), 1, "{projects:?}");
    projects[0].id.clone()
}

fn finish(ide: &mut Ide, run: TestRunId, seconds: u64) -> ide_core::test_explorer::TestRun {
    wait(ide, "the test run", seconds, |ide| {
        ide.test_run(run)
            .is_some_and(|r| r.state != TestRunState::Running)
    });
    ide.test_run(run).unwrap()
}

fn status(ide: &Ide, project: &str, id: &str) -> TestStatus {
    ide.test_node(project, id)
        .unwrap_or_else(|| {
            let ids: Vec<String> = ide
                .test_nodes(project)
                .into_iter()
                .map(|n| n.item.id)
                .collect();
            panic!("no test {id} in {ids:?}")
        })
        .status
}

fn ids(ide: &Ide, project: &str, kind: TestKind) -> Vec<String> {
    ide.test_nodes(project)
        .into_iter()
        .filter(|n| n.item.kind == kind)
        .map(|n| n.item.id)
        .collect()
}

/// The checks every ecosystem shares. `tests` are (id, expected status
/// after running all); `single` is a passing test; `slow` sleeps long
/// enough to be cancelled; `edit` is a file and a line to edit.
struct Slice<'a> {
    fixture: &'a Fixture,
    tests: &'a [(&'a str, TestStatus)],
    single: &'a str,
    slow: Option<&'a str>,
    /// Created before the slow test runs: it sleeps only while this file
    /// exists, so the full run stays quick.
    slow_flag: &'a str,
    edit: &'a str,
    seconds: u64,
}

fn shared_checks(slice: Slice<'_>) -> (Ide, String) {
    // Untrusted: static discovery works, listing and running are refused.
    {
        let mut ide = slice.fixture.open(false);
        let project = project(&mut ide);
        let found = ids(&ide, &project, TestKind::Test);
        for (id, _) in slice.tests {
            assert!(
                found.iter().any(|f| f == id),
                "static discovery found {id}: {found:?}"
            );
        }
        let refused = ide.run_tests(&project, TestSelection::All).unwrap_err();
        assert!(refused.contains("trust"), "{refused}");
        assert!(ide.list_tests(&project).is_err());
    }
    let mut ide = slice.fixture.open(true);
    let project = project(&mut ide);

    // Listing.
    let run = ide.list_tests(&project).unwrap();
    let listed = finish(&mut ide, run, slice.seconds);
    assert_eq!(listed.state, TestRunState::Finished, "{listed:?}");
    let found = ids(&ide, &project, TestKind::Test);
    for (id, _) in slice.tests {
        assert!(
            found.iter().any(|f| f == id),
            "listing kept {id}: {found:?}"
        );
        let node = ide.test_node(&project, id).unwrap();
        assert!(node.from_listing, "{id} listed");
    }

    // Everything: each test gets the tool's own outcome.
    let run = ide.run_tests(&project, TestSelection::All).unwrap();
    let all = finish(&mut ide, run, slice.seconds);
    assert_eq!(all.state, TestRunState::Finished, "{all:?}");
    for (id, want) in slice.tests {
        assert_eq!(status(&ide, &project, id), *want, "{id} after the full run");
    }
    let failed = slice
        .tests
        .iter()
        .find(|(_, s)| *s == TestStatus::Failed)
        .expect("each slice has a failing test");
    let node = ide.test_node(&project, failed.0).unwrap();
    assert!(node.message.is_some(), "a failure has a message: {node:?}");

    // One test: only it changes.
    let before = ide.test_node(&project, failed.0).unwrap().history.len();
    let run = ide
        .run_tests(
            &project,
            TestSelection::Items(vec![TestRef::test(slice.single)]),
        )
        .unwrap();
    let one = finish(&mut ide, run, slice.seconds);
    assert_eq!((one.passed, one.failed), (1, 0), "{one:?}");
    assert_eq!(status(&ide, &project, slice.single), TestStatus::Passed);
    assert_eq!(
        ide.test_node(&project, failed.0).unwrap().history.len(),
        before
    );

    // Rerun failures: the failing test runs again and fails again.
    let run = ide.rerun_failed_tests(&project).unwrap();
    let rerun = finish(&mut ide, run, slice.seconds);
    assert!(rerun.failed >= 1, "{rerun:?}");
    assert_eq!(
        ide.test_node(&project, failed.0).unwrap().history.last(),
        Some(&TestStatus::Failed)
    );

    // Cancel: a slow test is stopped and ends unknown, not passed.
    if let Some(slow) = slice.slow {
        slice.fixture.write(slice.slow_flag, "");
        let run = ide
            .run_tests(&project, TestSelection::Items(vec![TestRef::test(slow)]))
            .unwrap();
        wait(&mut ide, "the slow test to start", slice.seconds, |ide| {
            ide.test_node(&project, slow).is_some_and(|n| n.running)
                && ide
                    .task_runs()
                    .iter()
                    .any(|r| r.state == ide_core::tasks::RunState::Running)
        });
        std::thread::sleep(Duration::from_millis(500));
        ide.cancel_test_run(run);
        let cancelled = finish(&mut ide, run, 30);
        assert_eq!(cancelled.state, TestRunState::Cancelled, "{cancelled:?}");
        assert_eq!(status(&ide, &project, slow), TestStatus::Unknown);
        fs::remove_file(slice.fixture.root.join(slice.slow_flag)).unwrap();
    }

    // Stale: editing the file of a test with a result marks it.
    let path = slice.fixture.root.join(slice.edit);
    let doc = ide.open_file(&path).unwrap();
    ide.edit(doc, EditCommand::Insert("\n".into()));
    wait(&mut ide, "stale marking", 5, |ide| {
        ide.test_nodes(&project)
            .iter()
            .any(|n| n.stale && n.location.as_ref().is_some_and(|(p, _)| p == &path))
    });
    (ide, project)
}

fn have(tool: &str) -> bool {
    std::process::Command::new(tool)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

// ---- Rust ---------------------------------------------------------------------------------

#[test]
#[ignore = "needs cargo"]
fn rust_tests_through_cargo() {
    let f = Fixture::new("shop");
    f.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"calc\"]\nresolver = \"2\"\n",
    );
    f.write(
        "calc/Cargo.toml",
        "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    f.write(
        "calc/src/lib.rs",
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), 5);\n    }\n\n    #[test]\n    fn wrong() {\n        assert_eq!(super::add(2, 2), 5, \"two and two\");\n    }\n\n    #[test]\n    #[ignore]\n    fn later() {}\n\n    #[test]\n    fn slow() {\n        if std::path::Path::new(\"slow.flag\").exists() {\n            std::thread::sleep(std::time::Duration::from_secs(60));\n        }\n    }\n}\n",
    );
    f.write(
        "calc/tests/math.rs",
        "#[test]\nfn sums() {\n    assert_eq!(calc::add(1, 1), 2);\n}\n",
    );
    let (mut ide, project) = shared_checks(Slice {
        fixture: &f,
        tests: &[
            ("calc/src/lib.rs::tests::adds", TestStatus::Passed),
            ("calc/src/lib.rs::tests::wrong", TestStatus::Failed),
            ("calc/src/lib.rs::tests::later", TestStatus::Skipped),
            ("calc/src/lib.rs::tests::slow", TestStatus::Passed),
            ("calc/tests/math.rs::sums", TestStatus::Passed),
        ],
        single: "calc/src/lib.rs::tests::adds",
        slow: Some("calc/src/lib.rs::tests::slow"),
        // Unit tests run in the package folder.
        slow_flag: "calc/slow.flag",
        edit: "calc/src/lib.rs",
        seconds: 300,
    });
    let node = ide
        .test_node(&project, "calc/src/lib.rs::tests::wrong")
        .unwrap();
    assert!(
        node.message
            .as_deref()
            .is_some_and(|m| m.contains("two and two")),
        "{node:?}"
    );
    assert_eq!(node.failure_line, Some(14), "{node:?}");
    assert!(node.details.is_some());
    // The suite runs every test below it.
    let run = ide
        .run_tests(
            &project,
            TestSelection::Items(vec![TestRef::suite("calc/tests/math.rs")]),
        )
        .unwrap();
    let suite = finish(&mut ide, run, 300);
    assert_eq!((suite.passed, suite.failed), (1, 0), "{suite:?}");

    // Debug one test: the build runs, then lldb-dap starts on the test
    // executable the build reported.
    if have("lldb-dap") || have("lldb-dap-18") {
        let run = ide
            .debug_tests(
                &project,
                TestSelection::Items(vec![TestRef::test("calc/src/lib.rs::tests::adds")]),
            )
            .unwrap();
        let debug = finish(&mut ide, run, 300);
        assert!(debug.debug_session.is_some(), "{debug:?}");
    }
}
