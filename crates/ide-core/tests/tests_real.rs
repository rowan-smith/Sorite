//! Phase 3 026: test discovery and runs against the real test tools, one
//! slice per ecosystem. Each slice discovers statically, lists, runs all
//! (pass, fail, skip), runs one test, reruns failures, cancels, marks
//! stale results, and is refused in an untrusted folder; representative
//! slices also debug one test.
//!
//! Opt-in (`#[ignore]`): `cargo test -p ide-core --test tests_real --
//! --ignored --test-threads=1`. The real-toolchains CI job runs them with
//! `TESTS_REAL_REQUIRED=1`, so a missing tool fails instead of skipping.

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
        ide_core::containment::use_test_supervisor();
        fs::create_dir_all(&self.config).unwrap();
        fs::write(
            self.config.join("settings.toml"),
            "[ai]\nenabled = true\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n",
        )
        .unwrap();
        let mut options = IdeOptions::new(ConfigPaths::at(&self.config));
        options.credentials = ide_core::credentials::CredentialChoice::Store(std::sync::Arc::new(
            ide_core::credentials::MemoryStore::default(),
        ));
        let mut ide = Ide::new(options);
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

/// The same tests as an agent session runs them (AG-020): in the form that
/// installs and downloads nothing, held to the build definition as it was
/// when the session was approved. They end like the person's own `run`.
fn agent_runs_the_same(ide: &mut Ide, project: &str, own: &ide_core::test_explorer::TestRun) {
    use ide_contracts::wire::{CharterRequest, RootId};
    use ide_core::access::{AgentBinding, CallContext, Caller, CancelToken, Deadline};
    const RUN: u64 = 7;
    let request = CharterRequest {
        roots: ide.roots().iter().map(|w| RootId(w.id().0)).collect(),
        configurations: Vec::new(),
        tests: vec![project.to_owned()],
        classes: vec!["tests.run".into()],
        budgets: None,
        purpose: "verify".into(),
    };
    let route = ide_core::agent_sessions::RouteBinding {
        provider: "p".into(),
        model: "m".into(),
        endpoint: "http://127.0.0.1:9/v1".into(),
    };
    let draft = ide.agent_charter_draft(RUN, route, &request).unwrap();
    let session = ide.approve_agent_charter(draft).unwrap();
    let cx = CallContext::new(
        Caller::Agent {
            run: RUN,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
    .in_agent_session(AgentBinding {
        session,
        generation: ide.agent_session(session).unwrap().generation,
    })
    .with_route_endpoint("http://127.0.0.1:9/v1");
    let run = ide.agent_tests_run(&cx, project, &[], false).unwrap();
    wait(ide, "the agent's test run", 600, |ide| {
        ide.agent_test_settled(session, run)
    });
    let ended = ide.test_run(TestRunId(run)).unwrap();
    assert_eq!(
        (ended.passed, ended.failed),
        (own.passed, own.failed),
        "{}",
        explain(ide, &ended)
    );
    assert_eq!(
        ide.agent_test_results(&cx, run).unwrap().approval,
        None,
        "nothing changed"
    );
    ide.end_agent_session(session);
}

/// The run with its task: the command and the tail of its output, so a
/// failure on a CI system says what the tool did.
fn explain(ide: &Ide, run: &ide_core::test_explorer::TestRun) -> String {
    use ide_core::languages::provider::OutputStream;
    let mut text = format!("{run:?}");
    if let Some(task) = run.task {
        let tail = |stream| {
            let out = ide.task_output(task, stream).unwrap_or_default();
            let start = out.len().saturating_sub(4000);
            let start = (start..out.len())
                .find(|&i| out.is_char_boundary(i))
                .unwrap_or(out.len());
            out[start..].to_owned()
        };
        let view = ide.task_runs().into_iter().find(|r| r.id == task);
        text.push_str(&format!(
            "\ntask: {view:?}\nstdout:\n{}\nstderr:\n{}",
            tail(OutputStream::Stdout),
            tail(OutputStream::Stderr)
        ));
    }
    text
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
    /// The tool lists tests by the names its results carry.
    listing: bool,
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
    let project = self::project(&mut ide);

    // Listing.
    if slice.listing {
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
    } else {
        // The provider refuses when the run is prepared: the run fails
        // with its reason, and nothing known is lost.
        let before = ids(&ide, &project, TestKind::Test);
        let run = ide.list_tests(&project).unwrap();
        let listed = finish(&mut ide, run, slice.seconds);
        assert!(
            matches!(&listed.state, TestRunState::Failed(r) if r.contains("source")),
            "{listed:?}"
        );
        assert_eq!(ids(&ide, &project, TestKind::Test), before);
    }

    // Everything: each test gets the tool's own outcome.
    let run = ide.run_tests(&project, TestSelection::All).unwrap();
    let all = finish(&mut ide, run, slice.seconds);
    assert_eq!(all.state, TestRunState::Finished, "{all:?}");
    for (id, want) in slice.tests {
        assert_eq!(status(&ide, &project, id), *want, "{id} after the full run");
    }
    agent_runs_the_same(&mut ide, &project, &all);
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
    assert_eq!((one.passed, one.failed), (1, 0), "{}", explain(&ide, &one));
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
        assert_eq!(
            cancelled.state,
            TestRunState::Cancelled,
            "{}",
            explain(&ide, &cancelled)
        );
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

/// The cases of a parametrised test, each with its last result.
fn cases(ide: &Ide, project: &str, id: &str) -> Vec<(String, TestStatus)> {
    let node = ide.test_node(project, id).unwrap();
    let cases = node.cases.into_iter();
    let mut all: Vec<_> = (cases.map(|c| (c.name, *c.results.last().unwrap()))).collect();
    // xUnit runs them in an order of its own.
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

fn have(tool: &str) -> bool {
    // Found as Sorite finds it: on Windows npm, Maven and Gradle are
    // `.cmd`/`.bat` launchers, which `Command::new("mvn")` does not try.
    let Some(program) = ide_toolchains::find_on_path(tool, std::env::var_os("PATH").as_deref())
    else {
        return false;
    };
    // Some tools (Windows LLVM's lldb-dap) have `--help` but no `--version`.
    ["--version", "--help"].iter().any(|flag| {
        std::process::Command::new(&program)
            .arg(flag)
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

// ---- Rust ---------------------------------------------------------------------------------

/// A tool this suite needs is not here. Under `TESTS_REAL_REQUIRED=1`, as
/// the real-toolchains CI slice sets, that fails the test; otherwise the
/// leg is skipped and says so (independent review RC-2: no silent skips).
fn missing(tool: &str) {
    // A tool the platform has no build of is named by the job (for
    // example netcoredbg on arm64 macOS) and reported, never silently
    // dropped: the platform matrix records it as unsupported.
    let unsupported = std::env::var("TESTS_REAL_UNSUPPORTED").unwrap_or_default();
    if unsupported.split_whitespace().any(|t| t == tool) {
        eprintln!("{tool}: unsupported on this platform (TESTS_REAL_UNSUPPORTED); not run");
        return;
    }
    assert!(
        std::env::var_os("TESTS_REAL_REQUIRED").is_none_or(|v| v != "1"),
        "{tool} is required here (TESTS_REAL_REQUIRED=1) but was not found"
    );
    eprintln!("{tool} not found; skipped");
}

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
        listing: true,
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
    } else {
        missing("lldb-dap");
    }
}

// ---- .NET ---------------------------------------------------------------------------------

const XUNIT_PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework><IsPackable>false</IsPackable></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="18.12.0" />
    <PackageReference Include="xunit" Version="2.9.3" />
    <PackageReference Include="xunit.runner.visualstudio" Version="3.1.5" />
  </ItemGroup>
</Project>
"#;

fn xunit_tests(flag: &std::path::Path) -> String {
    format!(
        r#"using System.IO;
using System.Threading;
using Xunit;

namespace Shop.Tests;

public class PricingTests
{{
    [Fact]
    public void Adds() => Assert.Equal(4, 2 + 2);

    [Fact]
    public void Wrong()
    {{
        Assert.Equal(5, 2 + 2);
    }}

    [Fact(Skip = "later")]
    public void Later() {{ }}

    [Theory]
    [InlineData(1)]
    [InlineData(2)]
    public void Cases(int x) => Assert.Equal(1, x);

    [Fact(DisplayName = "a named test")]
    public void Named() {{ }}

    [Fact]
    public void Slow()
    {{
        if (File.Exists(@"{}")) Thread.Sleep(60000);
    }}
}}
"#,
        flag.display()
    )
}

#[test]
#[ignore = "needs the .NET SDK and the xunit and MSTest packages"]
fn dotnet_tests_through_vstest_and_the_testing_platform() {
    if !have("dotnet") {
        missing("dotnet");
        return;
    }
    let f = Fixture::new("shop");
    f.write("tests/Shop.Tests/Shop.Tests.csproj", XUNIT_PROJECT);
    f.write(
        "tests/Shop.Tests/PricingTests.cs",
        &xunit_tests(&f.root.join("slow.flag")),
    );
    // Without a solution the project is the project file's folder: ids
    // are relative to it.
    let p = "Shop.Tests.csproj::Shop.Tests.PricingTests";
    let id = |m: &str| format!("{p}.{m}");
    let (adds, wrong, later, cases, named, slow) = (
        id("Adds"),
        id("Wrong"),
        id("Later"),
        id("Cases"),
        id("Named"),
        id("Slow"),
    );
    let (mut ide, project) = shared_checks(Slice {
        fixture: &f,
        tests: &[
            (&adds, TestStatus::Passed),
            (&wrong, TestStatus::Failed),
            (&later, TestStatus::Skipped),
            // One of the two cases fails: the worst result stands.
            (&cases, TestStatus::Failed),
            // A display name does not hide the method.
            (&named, TestStatus::Passed),
            (&slow, TestStatus::Passed),
        ],
        single: &adds,
        slow: Some(&slow),
        slow_flag: "slow.flag",
        edit: "tests/Shop.Tests/PricingTests.cs",
        seconds: 300,
        listing: false,
    });
    assert_eq!(
        self::cases(&ide, &project, &cases),
        [
            ("x: 1".to_owned(), TestStatus::Passed),
            ("x: 2".to_owned(), TestStatus::Failed),
        ]
    );
    let node = ide.test_node(&project, &wrong).unwrap();
    assert_eq!(node.failure_line, Some(15), "{node:?}");
    assert!(
        node.duration.is_some() && node.details.is_some(),
        "{node:?}"
    );
    // The class suite runs its tests only.
    let run = ide
        .run_tests(&project, TestSelection::Items(vec![TestRef::suite(p)]))
        .unwrap();
    let suite = finish(&mut ide, run, 300);
    assert!(suite.passed >= 3 && suite.failed >= 2, "{suite:?}");
    // VSTest-hosted tests cannot be debugged yet, and say so.
    let refused = ide
        .debug_tests(&project, TestSelection::Items(vec![TestRef::test(&adds)]))
        .unwrap_err();
    assert!(refused.contains("VSTest"), "{refused}");

    // A Microsoft.Testing.Platform application (MSTest.Sdk): run as a
    // program with its own filter, and debugged after a build.
    let g = Fixture::new("calc");
    g.write(
        "Calc.Tests/Calc.Tests.csproj",
        r#"<Project Sdk="MSTest.Sdk/4.0.2">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
</Project>
"#,
    );
    g.write(
        "Calc.Tests/CalcTests.cs",
        "using Microsoft.VisualStudio.TestTools.UnitTesting;

namespace Calc.Tests;

[TestClass]
public class CalcTests
{
    [TestMethod]
    public void Adds() => Assert.AreEqual(3, 1 + 2);

    [TestMethod]
    public void Subtracts()
    {
        Assert.AreEqual(4, 5 - 2);
    }
}
",
    );
    let mut ide = g.open(true);
    let project = self::project(&mut ide);
    let adds = "Calc.Tests.csproj::Calc.Tests.CalcTests.Adds";
    let subtracts = "Calc.Tests.csproj::Calc.Tests.CalcTests.Subtracts";
    let run = ide.run_tests(&project, TestSelection::All).unwrap();
    let all = finish(&mut ide, run, 300);
    assert_eq!((all.passed, all.failed), (1, 1), "{all:?}");
    agent_runs_the_same(&mut ide, &project, &all);
    assert_eq!(status(&ide, &project, adds), TestStatus::Passed);
    assert_eq!(status(&ide, &project, subtracts), TestStatus::Failed);
    let run = ide
        .run_tests(&project, TestSelection::Items(vec![TestRef::test(adds)]))
        .unwrap();
    let one = finish(&mut ide, run, 300);
    assert_eq!((one.passed, one.failed), (1, 0), "{one:?}");
    if have("netcoredbg") {
        let run = ide
            .debug_tests(&project, TestSelection::Items(vec![TestRef::test(adds)]))
            .unwrap();
        let debug = finish(&mut ide, run, 300);
        assert!(debug.debug_session.is_some(), "{debug:?}");
    } else {
        missing("netcoredbg");
    }
}

// ---- Python -------------------------------------------------------------------------------

#[test]
#[ignore = "needs Python with pytest (and debugpy to debug)"]
fn python_tests_through_pytest_and_unittest() {
    let python = if cfg!(windows) { "python" } else { "python3" };
    let pytest = std::process::Command::new(python)
        .args(["-m", "pytest", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !pytest {
        missing("pytest");
        return;
    }
    let f = Fixture::new("shop");
    f.write(
        "pyproject.toml",
        "[project]\nname = \"shop\"\nversion = \"0.1.0\"\n\n[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\n",
    );
    f.write(
        "src/shop/__init__.py",
        "def total(xs):\n    return sum(xs)\n",
    );
    f.write(
        "tests/test_cart.py",
        &format!(
            r#"import os
import time

import pytest

from shop import total


def test_total():
    assert total([1, 2]) == 3


def test_wrong():
    assert total([2, 2]) == 5, "two and two"


@pytest.mark.skip(reason="later")
def test_later():
    pass


@pytest.mark.parametrize("x", [1, 2])
def test_cases(x):
    assert x == 1


class TestCart:
    def test_empty(self):
        assert total([]) == 0


def test_slow():
    if os.path.exists(r"{}"):
        time.sleep(60)
"#,
            f.root.join("slow.flag").display()
        ),
    );
    let (mut ide, project) = shared_checks(Slice {
        fixture: &f,
        tests: &[
            ("tests/test_cart.py::test_total", TestStatus::Passed),
            ("tests/test_cart.py::test_wrong", TestStatus::Failed),
            ("tests/test_cart.py::test_later", TestStatus::Skipped),
            ("tests/test_cart.py::test_cases", TestStatus::Failed),
            (
                "tests/test_cart.py::TestCart::test_empty",
                TestStatus::Passed,
            ),
            ("tests/test_cart.py::test_slow", TestStatus::Passed),
        ],
        single: "tests/test_cart.py::test_total",
        slow: Some("tests/test_cart.py::test_slow"),
        slow_flag: "slow.flag",
        edit: "tests/test_cart.py",
        seconds: 120,
        listing: true,
    });
    assert_eq!(
        self::cases(&ide, &project, "tests/test_cart.py::test_cases"),
        [
            ("1".to_owned(), TestStatus::Passed),
            ("2".to_owned(), TestStatus::Failed),
        ]
    );
    let node = ide
        .test_node(&project, "tests/test_cart.py::test_wrong")
        .unwrap();
    assert!(
        node.message
            .as_deref()
            .is_some_and(|m| m.contains("two and two")),
        "{node:?}"
    );
    assert_eq!(node.failure_line, Some(14), "{node:?}");
    let run = ide
        .run_tests(
            &project,
            TestSelection::Items(vec![TestRef::suite("tests/test_cart.py::TestCart")]),
        )
        .unwrap();
    let suite = finish(&mut ide, run, 120);
    assert_eq!((suite.passed, suite.failed), (1, 0), "{suite:?}");
    let debugpy = std::process::Command::new(python)
        .args(["-c", "import debugpy"])
        .output()
        .is_ok_and(|o| o.status.success());
    if debugpy {
        let run = ide
            .debug_tests(
                &project,
                TestSelection::Items(vec![TestRef::test("tests/test_cart.py::test_total")]),
            )
            .unwrap();
        let debug = finish(&mut ide, run, 120);
        assert!(debug.debug_session.is_some(), "{debug:?}");
    } else {
        missing("debugpy");
    }

    // A project without pytest configuration runs unittest.
    let g = Fixture::new("calc");
    g.write(
        "setup.py",
        "from setuptools import setup\nsetup(name=\"calc\")\n",
    );
    g.write(
        "tests/test_calc.py",
        "import unittest\n\n\nclass Calc(unittest.TestCase):\n    def test_adds(self):\n        self.assertEqual(1 + 2, 3)\n\n    def test_wrong(self):\n        self.assertEqual(2 + 2, 5)\n",
    );
    let mut ide = g.open(true);
    let project = self::project(&mut ide);
    let run = ide.run_tests(&project, TestSelection::All).unwrap();
    let all = finish(&mut ide, run, 120);
    assert_eq!((all.passed, all.failed), (1, 1), "{all:?}");
    agent_runs_the_same(&mut ide, &project, &all);
    assert_eq!(
        status(&ide, &project, "tests/test_calc.py::Calc::test_wrong"),
        TestStatus::Failed
    );
    let node = ide
        .test_node(&project, "tests/test_calc.py::Calc::test_wrong")
        .unwrap();
    assert_eq!(node.failure_line, Some(9), "{node:?}");
    let run = ide
        .run_tests(
            &project,
            TestSelection::Items(vec![TestRef::test("tests/test_calc.py::Calc::test_adds")]),
        )
        .unwrap();
    let one = finish(&mut ide, run, 120);
    assert_eq!(
        (one.passed, one.failed, one.unexpected),
        (1, 0, 0),
        "{one:?}"
    );
}

// ---- Java ---------------------------------------------------------------------------------

#[test]
#[ignore = "needs a JDK, Maven and the JUnit packages"]
fn java_tests_through_maven_surefire() {
    if !have("mvn") {
        missing("mvn");
        return;
    }
    let f = Fixture::new("shop");
    f.write(
        "pom.xml",
        "<project xmlns=\"http://maven.apache.org/POM/4.0.0\"><modelVersion>4.0.0</modelVersion>
  <groupId>shop</groupId><artifactId>shop</artifactId><version>1.0</version>
  <properties><maven.compiler.release>17</maven.compiler.release><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties>
  <dependencies><dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.11.4</version><scope>test</scope></dependency></dependencies>
  <build><plugins><plugin><groupId>org.apache.maven.plugins</groupId><artifactId>maven-surefire-plugin</artifactId><version>3.5.2</version></plugin></plugins></build>
</project>",
    );
    f.write(
        "src/main/java/shop/Cart.java",
        "package shop;\n\npublic class Cart {\n    public static int total(int a, int b) {\n        return a + b;\n    }\n}\n",
    );
    f.write(
        "src/test/java/shop/CartTest.java",
        &format!(
            r#"package shop;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.nio.file.Files;
import java.nio.file.Path;
import org.junit.jupiter.api.Disabled;
import org.junit.jupiter.api.Nested;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.ValueSource;

class CartTest {{
    @Test
    void adds() {{
        assertEquals(4, Cart.total(2, 2));
    }}

    @Test
    void wrong() {{
        assertEquals(5, Cart.total(2, 2), "two and two");
    }}

    @Test
    @Disabled("later")
    void later() {{}}

    @ParameterizedTest
    @ValueSource(ints = {{1, 2}})
    void cases(int x) {{
        assertEquals(1, x);
    }}

    @Test
    void slow() throws Exception {{
        if (Files.exists(Path.of("{}"))) Thread.sleep(60000);
    }}

    @Nested
    class Empty {{
        @Test
        void isZero() {{
            assertEquals(0, Cart.total(0, 0));
        }}
    }}
}}
"#,
            f.root
                .join("slow.flag")
                .display()
                .to_string()
                .replace('\\', "/")
        ),
    );
    let id = |m: &str| format!(".::shop.CartTest.{m}");
    let (adds, wrong, later, cases, slow) = (
        id("adds"),
        id("wrong"),
        id("later"),
        id("cases"),
        id("slow"),
    );
    let inner = ".::shop.CartTest$Empty.isZero".to_owned();
    let (mut ide, project) = shared_checks(Slice {
        fixture: &f,
        tests: &[
            (&adds, TestStatus::Passed),
            (&wrong, TestStatus::Failed),
            (&later, TestStatus::Skipped),
            (&cases, TestStatus::Failed),
            (&slow, TestStatus::Passed),
            (&inner, TestStatus::Passed),
        ],
        single: &adds,
        slow: Some(&slow),
        slow_flag: "slow.flag",
        edit: "src/test/java/shop/CartTest.java",
        seconds: 300,
        listing: false,
    });
    assert_eq!(
        self::cases(&ide, &project, &cases),
        [
            ("1".to_owned(), TestStatus::Passed),
            ("2".to_owned(), TestStatus::Failed),
        ]
    );
    let node = ide.test_node(&project, &wrong).unwrap();
    assert!(
        node.message
            .as_deref()
            .is_some_and(|m| m.contains("two and two")),
        "{node:?}"
    );
    assert_eq!(node.failure_line, Some(21), "{node:?}");
    let run = ide
        .run_tests(
            &project,
            TestSelection::Items(vec![TestRef::suite(".::shop.CartTest$Empty")]),
        )
        .unwrap();
    let suite = finish(&mut ide, run, 300);
    // It gave no results once in CI, and nothing said why.
    assert_eq!(
        (suite.passed, suite.failed),
        (1, 0),
        "{}",
        explain(&ide, &suite)
    );
    let refused = ide
        .debug_tests(&project, TestSelection::Items(vec![TestRef::test(&adds)]))
        .unwrap_err();
    assert!(refused.contains("not supported"), "{refused}");

    // The same tests through Gradle: `--tests` filters per module.
    if have("gradle") {
        // A JDK the installed Gradle runs on, not the newest installed
        // (CI: 17; here 21, as Gradle 8 cannot run on 25).
        let jdk = std::env::var("TESTS_GRADLE_JDK").unwrap_or_else(|_| "21".into());
        let g = Fixture::new("store");
        g.write(
            "settings.gradle",
            "rootProject.name = 'store'\ninclude 'app'\n",
        );
        g.write(".java-version", &format!("{jdk}\n"));
        g.write(
            "app/build.gradle",
            &format!(
                "plugins {{ id 'java' }}
java {{ toolchain {{ languageVersion = JavaLanguageVersion.of({jdk}) }} }}
repositories {{ mavenCentral() }}
dependencies {{
    testImplementation 'org.junit.jupiter:junit-jupiter:5.11.4'
    testRuntimeOnly 'org.junit.platform:junit-platform-launcher:1.11.4'
}}
test {{ useJUnitPlatform() }}
"
            ),
        );
        g.write(
            "app/src/main/java/shop/Cart.java",
            "package shop;\n\npublic class Cart {\n    public static int total(int a, int b) {\n        return a + b;\n    }\n}\n",
        );
        g.write(
            "app/src/test/java/shop/CartTest.java",
            "package shop;\n\nimport static org.junit.jupiter.api.Assertions.assertEquals;\n\nimport org.junit.jupiter.api.Test;\n\nclass CartTest {\n    @Test\n    void adds() {\n        assertEquals(4, Cart.total(2, 2));\n    }\n\n    @Test\n    void wrong() {\n        assertEquals(5, Cart.total(2, 2));\n    }\n}\n",
        );
        let mut ide = g.open(true);
        let project = self::project(&mut ide);
        // Requirement files are read when first asked for: the project's
        // JDK, not the newest one, becomes JAVA_HOME.
        ide.project_toolchains();
        wait(&mut ide, "the project's JDK", 60, |ide| {
            let descriptor = match ide.projects() {
                ProjectsState::Ready(r) => r.projects.iter().find(|p| p.id == project).cloned(),
                _ => None,
            };
            ide.task_environment(descriptor.as_ref())
                .homes
                .iter()
                .any(|(_, home)| home.to_string_lossy().contains(jdk.as_str()))
        });
        let run = ide.run_tests(&project, TestSelection::All).unwrap();
        let all = finish(&mut ide, run, 600);
        let errors = all
            .task
            .and_then(|t| ide.task_output(t, ide_core::languages::provider::OutputStream::Stderr));
        assert_eq!((all.passed, all.failed), (1, 1), "{all:?}\n{errors:?}");
        agent_runs_the_same(&mut ide, &project, &all);
        let run = ide
            .run_tests(
                &project,
                TestSelection::Items(vec![TestRef::test("app::shop.CartTest.adds")]),
            )
            .unwrap();
        let one = finish(&mut ide, run, 600);
        assert_eq!((one.passed, one.failed), (1, 0), "{one:?}");
        assert_eq!(
            status(&ide, &project, "app::shop.CartTest.wrong"),
            TestStatus::Failed
        );
    } else {
        missing("gradle");
    }
}

// ---- JavaScript ---------------------------------------------------------------------------

/// `npm install` in a fixture; false when npm or the registry is missing.
fn npm_install(f: &Fixture) -> bool {
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    std::process::Command::new(npm)
        .args(["install", "--no-audit", "--no-fund", "--loglevel=error"])
        .current_dir(&f.root)
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
#[ignore = "needs Node.js, npm and the registry (Jest and Vitest are installed into the fixtures)"]
fn javascript_tests_through_jest_and_vitest() {
    if !have("node") {
        missing("node");
        return;
    }
    let f = Fixture::new("shop");
    f.write(
        "package.json",
        r#"{"name":"shop","version":"1.0.0","private":true,"scripts":{"test":"jest"},"devDependencies":{"jest":"30.2.0"}}"#,
    );
    f.write(
        "src/cart.js",
        "exports.total = (xs) => xs.reduce((a, b) => a + b, 0);\n",
    );
    f.write(
        "src/cart.test.js",
        &format!(
            r#"const {{ total }} = require("./cart");
const fs = require("fs");

describe("Cart", () => {{
  test("adds", () => {{
    expect(total([1, 2])).toBe(3);
  }});

  test("wrong", () => {{
    expect(total([2, 2])).toBe(5);
  }});

  test.skip("later", () => {{}});

  describe("empty", () => {{
    it("is zero", () => {{
      expect(total([])).toBe(0);
    }});
  }});
}});

test("slow", () => {{
  if (fs.existsSync({:?})) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 60000);
}}, 120000);
"#,
            f.root.join("slow.flag").display().to_string()
        ),
    );
    assert!(npm_install(&f), "npm install (jest)");
    let (mut ide, project) = shared_checks(Slice {
        fixture: &f,
        tests: &[
            ("src/cart.test.js::Cart > adds", TestStatus::Passed),
            ("src/cart.test.js::Cart > wrong", TestStatus::Failed),
            ("src/cart.test.js::Cart > later", TestStatus::Skipped),
            (
                "src/cart.test.js::Cart > empty > is zero",
                TestStatus::Passed,
            ),
            ("src/cart.test.js::slow", TestStatus::Passed),
        ],
        single: "src/cart.test.js::Cart > adds",
        slow: Some("src/cart.test.js::slow"),
        slow_flag: "slow.flag",
        edit: "src/cart.test.js",
        seconds: 120,
        listing: false,
    });
    let node = ide
        .test_node(&project, "src/cart.test.js::Cart > wrong")
        .unwrap();
    assert_eq!(node.failure_line, Some(10), "{node:?}");
    assert!(
        node.duration.is_some() && node.details.is_some(),
        "{node:?}"
    );
    let run = ide
        .run_tests(
            &project,
            TestSelection::Items(vec![TestRef::suite("src/cart.test.js::Cart > empty")]),
        )
        .unwrap();
    let suite = finish(&mut ide, run, 120);
    assert_eq!((suite.passed, suite.failed), (1, 0), "{suite:?}");

    // Debug one test: js-debug runs the Jest script (CI installs it in
    // $JS_DEBUG_HOME).
    if std::env::var_os("JS_DEBUG_HOME").is_some() {
        let run = ide
            .debug_tests(
                &project,
                TestSelection::Items(vec![TestRef::test("src/cart.test.js::Cart > adds")]),
            )
            .unwrap();
        let debug = finish(&mut ide, run, 300);
        assert!(debug.debug_session.is_some(), "{debug:?}");
    } else {
        missing("JS_DEBUG_HOME (vscode-js-debug)");
    }

    // Vitest: the same ids from its Jest-compatible report.
    let g = Fixture::new("calc");
    g.write(
        "package.json",
        r#"{"name":"calc","version":"1.0.0","private":true,"type":"module","devDependencies":{"vitest":"3.2.4"}}"#,
    );
    g.write(
        "calc.test.js",
        "import { describe, expect, test } from \"vitest\";\n\ndescribe(\"calc\", () => {\n  test(\"adds\", () => {\n    expect(1 + 2).toBe(3);\n  });\n\n  test(\"wrong\", () => {\n    expect(2 + 2).toBe(5);\n  });\n});\n",
    );
    assert!(npm_install(&g), "npm install (vitest)");
    let mut ide = g.open(true);
    let project = self::project(&mut ide);
    let run = ide.run_tests(&project, TestSelection::All).unwrap();
    let all = finish(&mut ide, run, 120);
    assert_eq!((all.passed, all.failed), (1, 1), "{all:?}");
    agent_runs_the_same(&mut ide, &project, &all);
    let node = ide
        .test_node(&project, "calc.test.js::calc > wrong")
        .unwrap();
    assert_eq!(node.failure_line, Some(9), "{node:?}");
    let run = ide
        .run_tests(
            &project,
            TestSelection::Items(vec![TestRef::test("calc.test.js::calc > adds")]),
        )
        .unwrap();
    let one = finish(&mut ide, run, 120);
    assert_eq!((one.passed, one.failed, one.skipped), (1, 0, 0), "{one:?}");
}

// ---- C and C++ ----------------------------------------------------------------------------

/// Runs one of the project's tasks to success (CTest runs need a build).
fn build_task(ide: &mut Ide, suffix: &str) {
    let configs = ide.task_configs();
    let id = configs
        .iter()
        .find(|c| c.id.0.ends_with(&format!("#{suffix}")))
        .unwrap_or_else(|| panic!("no task {suffix}"))
        .id
        .clone();
    let run = ide.run_task(&id).unwrap();
    wait(ide, suffix, 600, |ide| {
        !ide.task_run(run).unwrap().state.is_active()
    });
    let state = ide.task_run(run).unwrap().state;
    assert!(
        matches!(
            state,
            ide_core::tasks::RunState::Exited { success: true, .. }
        ),
        "{suffix}: {state:?}\n{}",
        ide.task_output(run, ide_core::languages::provider::OutputStream::Stdout)
            .unwrap()
    );
}

#[test]
#[ignore = "needs CMake, a C++ compiler, GoogleTest and Catch2"]
fn cpp_tests_through_ctest() {
    if !have("cmake") || !have("ctest") {
        missing("cmake");
        return;
    }
    let f = Fixture::new("shop");
    f.write(
        "CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.20)\nproject(shop CXX)\nset(CMAKE_CXX_STANDARD 17)\nenable_testing()\nfind_package(GTest REQUIRED)\nfind_package(Catch2 3 REQUIRED)\ninclude(GoogleTest)\ninclude(Catch)\nadd_executable(cart_test tests/cart_test.cpp)\ntarget_link_libraries(cart_test PRIVATE GTest::gtest_main)\ngtest_discover_tests(cart_test)\nadd_executable(catch_test tests/catch_test.cpp)\ntarget_link_libraries(catch_test PRIVATE Catch2::Catch2WithMain)\ncatch_discover_tests(catch_test)\nadd_test(NAME smoke COMMAND cart_test --gtest_filter=Cart.Adds)\n",
    );
    let flag = f.root.join("slow.flag");
    f.write(
        "tests/cart_test.cpp",
        &format!(
            r#"#include <gtest/gtest.h>

#include <chrono>
#include <filesystem>
#include <thread>

TEST(Cart, Adds) {{
  EXPECT_EQ(2 + 2, 4);
}}

TEST(Cart, Wrong) {{
  EXPECT_EQ(2 + 2, 5) << "two and two";
}}

TEST(Cart, Later) {{
  GTEST_SKIP() << "later";
}}

TEST(Cart, Slow) {{
  while (std::filesystem::exists("{}")) {{
    std::this_thread::sleep_for(std::chrono::milliseconds(50));
  }}
}}
"#,
            // A C string: backslashes would be escapes.
            flag.display().to_string().replace('\\', "/")
        ),
    );
    f.write(
        "tests/catch_test.cpp",
        "#include <catch2/catch_test_macros.hpp>\n\nTEST_CASE(\"adds two numbers\", \"[cart]\") {\n  REQUIRE(1 + 1 == 2);\n}\n",
    );
    {
        let mut ide = f.open(true);
        build_task(&mut ide, "cmake:configure:Debug");
        build_task(&mut ide, "cmake:build:Debug");
        // The shared checks start untrusted.
        ide.set_workspace_trust(false).unwrap();
    }
    let (mut ide, project) = shared_checks(Slice {
        fixture: &f,
        tests: &[
            ("Cart.Adds", TestStatus::Passed),
            ("Cart.Wrong", TestStatus::Failed),
            ("Cart.Later", TestStatus::Skipped),
            ("Cart.Slow", TestStatus::Passed),
            ("adds two numbers", TestStatus::Passed),
            ("smoke", TestStatus::Passed),
        ],
        single: "Cart.Adds",
        slow: Some("Cart.Slow"),
        slow_flag: "slow.flag",
        edit: "tests/cart_test.cpp",
        seconds: 120,
        listing: true,
    });
    let node = ide.test_node(&project, "Cart.Wrong").unwrap();
    // The assertion's own line: `file:12: Failure`, or with MSVC
    // `file(12): error: Expected …`.
    assert!(
        node.message
            .as_deref()
            .is_some_and(|m| m.contains(":12: Failure") || m.contains("(12): error:")),
        "{node:?}"
    );
    assert!(
        node.details
            .as_deref()
            .is_some_and(|d| d.contains("two and two")),
        "{node:?}"
    );
    assert_eq!(node.failure_line, Some(12), "{node:?}");
    // A GoogleTest suite runs every test in it.
    let run = ide
        .run_tests(
            &project,
            TestSelection::Items(vec![TestRef::suite("tests/cart_test.cpp::Cart")]),
        )
        .unwrap();
    let suite = finish(&mut ide, run, 120);
    assert_eq!((suite.passed, suite.failed), (2, 1), "{suite:?}");
    // Debugging is refused with a reason.
    let refused = ide
        .debug_tests(
            &project,
            TestSelection::Items(vec![TestRef::test("Cart.Adds")]),
        )
        .unwrap_err();
    assert!(refused.contains("not supported"), "{refused}");
}
