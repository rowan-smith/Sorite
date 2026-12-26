//! Phase 3 039: one mixed multi-root workspace with the real tools,
//! driven through a single `Ide`, as the final acceptance asks.
//!
//! Roots:
//! - `mono`, trusted: one Git repository holding a Cargo workspace, a .NET
//!   solution with a library and an xunit project, a Python project with
//!   its own virtual environment, a Maven project, a TypeScript package with
//!   Jest tests, a
//!   CMake C++ project that is a nested Git repository of its own, a Git
//!   submodule cloned from a local bare repository, and supporting files
//!   (YAML, TOML, JSON with a local schema, JSONC, Markdown, nested ignore
//!   files, EditorConfig).
//! - `mono-wt`, a linked worktree of `mono`, trusted separately.
//! - `scratch`, an unrelated root nobody trusted.
//!
//! The test checks, in order: discovery finds every ecosystem and starts
//! no language service; the untrusted root refuses execution; every
//! ecosystem's tests run through the shared test explorer with the tool's
//! own outcomes; language services start only for opened files and report
//! real diagnostics; supporting files are validated offline against the
//! local schema and EditorConfig is applied; Git finds the four
//! repositories and commits in the nested one through the shared operation
//! framework; local history keeps a copy and an edit is undone; the
//! resource monitor attributes the language services; and shutting down
//! leaves no process behind.
//!
//! Opt-in (`#[ignore]`): `cargo test -p ide-core --test acceptance_real --
//! --ignored --nocapture`. Tools that are missing are reported as skipped
//! in the summary the test prints, unless `ACCEPTANCE_REAL_REQUIRED=1`,
//! which turns a missing tool into a failure. The real-toolchains CI job
//! runs it in the tests-coverage slice.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::history::FileHistory;
use ide_core::languages::testing::TestSelection;
use ide_core::resource_monitor::ResourceKind;
use ide_core::test_explorer::{TestRunId, TestRunState};
use ide_core::text::{EditCommand, IndentUnit, Selection};
use ide_core::trust::Permission;
use ide_core::vcs::RepoStatus;
use ide_core::vcs::ops::RunState;
use ide_core::{Ide, IdeOptions, ProjectsState};
use ide_vcs::OperationRequest;

fn have(tool: &str, arg: &str) -> bool {
    // Found as Sorite finds it (`.cmd`/`.bat` launchers on Windows).
    let Some(program) = ide_toolchains::find_on_path(tool, std::env::var_os("PATH").as_deref())
    else {
        return false;
    };
    Command::new(program)
        .arg(arg)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn required() -> bool {
    std::env::var_os("ACCEPTANCE_REAL_REQUIRED").is_some_and(|v| v == "1")
}

/// What ran and what was skipped: each line is printed when it is known
/// (so a failure still shows what ran before it) and again at the end.
#[derive(Default)]
struct Summary(BTreeMap<String, String>);

impl Summary {
    fn ran(&mut self, what: &str, outcome: impl Into<String>) {
        let outcome = outcome.into();
        eprintln!("acceptance: {what}: {outcome}");
        self.0.insert(what.into(), outcome);
    }

    /// A missing tool: skipped, or a failure when the run requires it.
    fn missing(&mut self, what: &str, tool: &str) {
        assert!(!required(), "{what}: {tool} is required but missing");
        eprintln!("acceptance: {what}: skipped ({tool} not found)");
        self.0
            .insert(what.into(), format!("skipped ({tool} not found)"));
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("this test needs git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn wait(ide: &mut Ide, what: &str, seconds: u64, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The fixture's files. Every test project has two passing tests and one
/// failing one, so each run must report exactly (2, 1).
fn build(base: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let mono = base.join("mono");
    let scratch = base.join("scratch");
    fs::create_dir_all(&scratch).unwrap();
    write(&scratch, "notes.md", "# Scratch\n");

    // Rust: a Cargo workspace with one library.
    write(
        &mono,
        "rust/Cargo.toml",
        "[workspace]\nmembers = [\"calc\"]\nresolver = \"2\"\n",
    );
    write(
        &mono,
        "rust/calc/Cargo.toml",
        "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(
        &mono,
        "rust/calc/src/lib.rs",
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(2, 3), 5);\n    }\n\n    #[test]\n    fn zero() {\n        assert_eq!(super::add(0, 0), 0);\n    }\n\n    #[test]\n    fn wrong() {\n        assert_eq!(super::add(2, 2), 5);\n    }\n}\n",
    );

    // .NET: a solution with a library and an xunit project referencing it.
    write(
        &mono,
        "dotnet/Shop.Core/Shop.Core.csproj",
        "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>\n</Project>\n",
    );
    write(
        &mono,
        "dotnet/Shop.Core/Pricing.cs",
        "namespace Shop.Core;\n\npublic static class Pricing\n{\n    public static int Total(int a, int b) => a + b;\n}\n",
    );
    write(
        &mono,
        "dotnet/Shop.Tests/Shop.Tests.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework><IsPackable>false</IsPackable></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="18.12.0" />
    <PackageReference Include="xunit" Version="2.9.3" />
    <PackageReference Include="xunit.runner.visualstudio" Version="3.1.5" />
  </ItemGroup>
  <ItemGroup><ProjectReference Include="../Shop.Core/Shop.Core.csproj" /></ItemGroup>
</Project>
"#,
    );
    write(
        &mono,
        "dotnet/Shop.Tests/PricingTests.cs",
        "using Shop.Core;\nusing Xunit;\n\nnamespace Shop.Tests;\n\npublic class PricingTests\n{\n    [Fact]\n    public void Adds() => Assert.Equal(4, Pricing.Total(2, 2));\n\n    [Fact]\n    public void Zero() => Assert.Equal(0, Pricing.Total(0, 0));\n\n    [Fact]\n    public void Wrong() => Assert.Equal(5, Pricing.Total(2, 2));\n}\n",
    );

    // Python: a project with pytest tests.
    write(
        &mono,
        "python/pyproject.toml",
        "[project]\nname = \"shop\"\nversion = \"0.1.0\"\n\n[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\n",
    );
    write(
        &mono,
        "python/src/shop/__init__.py",
        "def total(xs):\n    return sum(xs)\n",
    );
    write(
        &mono,
        "python/tests/test_cart.py",
        "from shop import total\n\n\ndef test_total():\n    assert total([1, 2]) == 3\n\n\ndef test_empty():\n    assert total([]) == 0\n\n\ndef test_wrong():\n    assert total([2, 2]) == 5\n",
    );
    write(
        &mono,
        "python/tests/conftest.py",
        "import os\nimport sys\n\nsys.path.insert(0, os.path.join(os.path.dirname(__file__), \"..\", \"src\"))\n",
    );
    write(
        &mono,
        "python/src/shop/typed.py",
        "count: int = \"three\"\n",
    );

    // Java: a Maven project with JUnit 5.
    write(
        &mono,
        "java/pom.xml",
        "<project xmlns=\"http://maven.apache.org/POM/4.0.0\"><modelVersion>4.0.0</modelVersion>
  <groupId>shop</groupId><artifactId>shop</artifactId><version>1.0</version>
  <properties><maven.compiler.release>17</maven.compiler.release><project.build.sourceEncoding>UTF-8</project.build.sourceEncoding></properties>
  <dependencies><dependency><groupId>org.junit.jupiter</groupId><artifactId>junit-jupiter</artifactId><version>5.11.4</version><scope>test</scope></dependency></dependencies>
  <build><plugins><plugin><groupId>org.apache.maven.plugins</groupId><artifactId>maven-surefire-plugin</artifactId><version>3.5.2</version></plugin></plugins></build>
</project>
",
    );
    write(
        &mono,
        "java/src/main/java/shop/Cart.java",
        "package shop;\n\npublic class Cart {\n    public static int total(int a, int b) {\n        return a + b;\n    }\n}\n",
    );
    write(
        &mono,
        "java/src/test/java/shop/CartTest.java",
        "package shop;\n\nimport static org.junit.jupiter.api.Assertions.assertEquals;\n\nimport org.junit.jupiter.api.Test;\n\nclass CartTest {\n    @Test\n    void adds() {\n        assertEquals(4, Cart.total(2, 2));\n    }\n\n    @Test\n    void zero() {\n        assertEquals(0, Cart.total(0, 0));\n    }\n\n    @Test\n    void wrong() {\n        assertEquals(5, Cart.total(2, 2));\n    }\n}\n",
    );

    // JavaScript and TypeScript: a package with a script, a TS source and
    // Jest tests. Every package is pinned with its hash by the lock file.
    write(
        &mono,
        "web/package.json",
        include_str!("fixtures/acceptance-web/package.json"),
    );
    write(
        &mono,
        "web/package-lock.json",
        include_str!("fixtures/acceptance-web/package-lock.json"),
    );
    write(&mono, "web/.gitignore", "node_modules/\n");
    write(
        &mono,
        "web/test/cart.test.cjs",
        "const { total } = require(\"./cart.cjs\");\n\ntest(\"adds\", () => {\n  expect(total([2, 2])).toBe(4);\n});\n\ntest(\"zero\", () => {\n  expect(total([])).toBe(0);\n});\n\ntest(\"wrong\", () => {\n  expect(total([2, 2])).toBe(5);\n});\n",
    );
    write(
        &mono,
        "web/test/cart.cjs",
        "exports.total = (prices) => prices.reduce((a, b) => a + b, 0);\n",
    );
    write(
        &mono,
        "web/tsconfig.json",
        "{\n  // JSONC: comments are allowed here.\n  \"compilerOptions\": { \"strict\": true, \"noEmit\": true },\n  \"include\": [\"src\"]\n}\n",
    );
    write(
        &mono,
        "web/src/typed.ts",
        "export const count: number = \"three\";\n",
    );
    write(
        &mono,
        "web/src/index.ts",
        "export function vat(net: number): number {\n  return net * 1.2;\n}\n",
    );

    // C++: a CMake project with plain CTest tests.
    write(
        &mono,
        "native/CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.20)\nproject(native CXX)\nenable_testing()\nadd_executable(check check.cpp)\nadd_test(NAME adds COMMAND check adds)\nadd_test(NAME zero COMMAND check zero)\nadd_test(NAME wrong COMMAND check wrong)\n",
    );
    write(
        &mono,
        "native/check.cpp",
        "#include <cstring>\n\nint main(int argc, char** argv) {\n  if (argc < 2) return 2;\n  if (std::strcmp(argv[1], \"adds\") == 0) return 2 + 2 == 4 ? 0 : 1;\n  if (std::strcmp(argv[1], \"zero\") == 0) return 0 + 0 == 0 ? 0 : 1;\n  return 2 + 2 == 5 ? 0 : 1;\n}\n",
    );
    write(&mono, "native/.gitignore", "build/\n");

    // Supporting files.
    write(
        &mono,
        ".editorconfig",
        "root = true\n[*]\nindent_style = space\nindent_size = 4\n[*.md]\nindent_size = 3\n",
    );
    write(
        &mono,
        ".gitignore",
        "target/\nbin/\nobj/\n!keep.log\n*.log\n",
    );
    write(&mono, "rust/.gitignore", "/scratch.txt\n");
    write(
        &mono,
        ".github/workflows/ci.yml",
        "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n",
    );
    write(
        &mono,
        "schemas/settings.json",
        r#"{"type": "object", "properties": {"port": {"type": "integer"}}}"#,
    );
    write(
        &mono,
        "config/app.json",
        "{\"$schema\": \"../schemas/settings.json\", \"port\": \"eighty\"}\n",
    );
    write(
        &mono,
        "docs/README.md",
        "---\ntitle: Shop\n---\n\n# Shop\n\n```rust\nfn main() {}\n```\n\nSee [the guide](guide.md).\n",
    );
    write(&mono, "docs/guide.md", "# Guide\n");
    (mono, scratch, base.join("mono-wt"))
}

/// The submodule's source: a bare repository on disk.
fn submodule_source(base: &Path) -> PathBuf {
    let seed = base.join("lib-seed");
    fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "-q"]);
    write(&seed, "lib.txt", "shared\n");
    git(&seed, &["add", "."]);
    git(&seed, &["commit", "-qm", "lib"]);
    let bare = base.join("lib.git");
    git(
        base,
        &[
            "clone",
            "-q",
            "--bare",
            seed.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    bare
}

/// Processes whose parent chain reaches this process (Linux).
fn descendants() -> Vec<(u32, String)> {
    let me = std::process::id();
    let mut parents = BTreeMap::new();
    let mut names = BTreeMap::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let Some(close) = stat.rfind(')') else {
            continue;
        };
        let name = stat[stat.find('(').unwrap_or(0) + 1..close].to_owned();
        let fields: Vec<&str> = stat[close + 2..].split(' ').collect();
        // A zombie is already gone; its parent has yet to reap it.
        if fields.first() == Some(&"Z") {
            continue;
        }
        if let Some(ppid) = fields.get(1).and_then(|p| p.parse::<u32>().ok()) {
            parents.insert(pid, ppid);
            names.insert(pid, name);
        }
    }
    let mut out = Vec::new();
    for &pid in parents.keys() {
        let mut at = pid;
        for _ in 0..64 {
            match parents.get(&at) {
                Some(&p) if p == me => {
                    out.push((pid, names[&pid].clone()));
                    break;
                }
                Some(&p) if p > 1 => at = p,
                _ => break,
            }
        }
    }
    out
}

fn finish(ide: &mut Ide, run: TestRunId, seconds: u64) -> ide_core::test_explorer::TestRun {
    wait(ide, "the test run", seconds, |ide| {
        ide.test_run(run)
            .is_some_and(|r| r.state != TestRunState::Running)
    });
    ide.test_run(run).unwrap()
}

/// Runs a provider task to success (CMake configure and build).
fn task(ide: &mut Ide, suffix: &str) {
    let id = ide
        .task_configs()
        .iter()
        .find(|c| c.id.0.ends_with(suffix))
        .unwrap_or_else(|| {
            let ids: Vec<_> = ide.task_configs().iter().map(|c| c.id.0.clone()).collect();
            panic!("no task {suffix} in {ids:?}")
        })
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

/// The packages of `web`, as its lock file pins them and from npm's cache
/// when they are there (`npm ci` refuses anything else). None of their
/// scripts runs.
fn install_web(mono: &Path) {
    if mono.join("web/node_modules/typescript").is_dir() {
        return;
    }
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let mut args = vec!["ci", "--no-audit", "--no-fund", "--ignore-scripts"];
    args.push(match std::env::var_os("ACCEPTANCE_REAL_OFFLINE") {
        Some(_) => "--offline",
        None => "--prefer-offline",
    });
    let status = Command::new(npm)
        .current_dir(mono.join("web"))
        .args(args)
        .status()
        .expect("npm runs");
    assert!(status.success(), "npm ci of the pinned packages");
}

/// Runs every test of the test project rooted at `folder`; returns
/// (passed, failed).
fn run_tests(ide: &mut Ide, folder: &Path, seconds: u64) -> (usize, usize) {
    wait(ide, "static test discovery", 120, |ide| {
        ide.test_projects()
            .iter()
            .any(|p| p.root.starts_with(folder) && p.scanned)
    });
    let project = ide
        .test_projects()
        .into_iter()
        .find(|p| p.root.starts_with(folder))
        .unwrap()
        .id;
    let run = ide.run_tests(&project, TestSelection::All).unwrap();
    let done = finish(ide, run, seconds);
    assert_eq!(done.state, TestRunState::Finished, "{done:?}");
    // A test file that could not be loaded is not "no test failed".
    assert_eq!(done.errored, 0, "{done:?}");
    (done.passed, done.failed)
}

fn diagnostics(ide: &Ide, doc: DocumentId) -> Vec<String> {
    ide.document(doc)
        .unwrap()
        .diagnostics
        .iter()
        .map(|d| format!("{}: {}", d.code.clone().unwrap_or_default(), d.message))
        .collect()
}

#[test]
#[ignore = "needs git and the real toolchains; see the module comment"]
fn one_mixed_multi_root_workspace_works_end_to_end() {
    let started = Instant::now();
    let mut summary = Summary::default();
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let config = base.join("config");
    let (mono, scratch, worktree) = build(&base);

    // Git: `mono` is a repository, `native` a nested one, `vendor/lib` a
    // submodule, `mono-wt` a linked worktree.
    let native = mono.join("native");
    git(&native, &["init", "-q"]);
    // Commits made through Sorite use the repository's own identity; CI
    // runners have no global one.
    git(&native, &["config", "user.name", "t"]);
    git(&native, &["config", "user.email", "t@example.invalid"]);
    git(&native, &["add", "."]);
    git(&native, &["commit", "-qm", "native"]);
    git(&mono, &["init", "-q"]);
    let bare = submodule_source(&base);
    git(
        &mono,
        &[
            "submodule",
            "add",
            "-q",
            bare.to_str().unwrap(),
            "vendor/lib",
        ],
    );
    write(&mono, "keep.log", "kept by negation\n");
    git(&mono, &["add", "."]);
    git(&mono, &["commit", "-qm", "mixed"]);
    git(
        &mono,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt",
            worktree.to_str().unwrap(),
        ],
    );

    // Python: the project's own virtual environment.
    let python = if cfg!(windows) { "python" } else { "python3" };
    let pytest = Command::new(python)
        .args(["-m", "pytest", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    if pytest {
        let status = Command::new(python)
            .args(["-m", "venv", "--system-site-packages"])
            .arg(mono.join("python/.venv"))
            .status()
            .unwrap();
        assert!(status.success());
    }

    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&mono).unwrap();
    ide.add_roots(vec![worktree.clone(), scratch.clone()])
        .unwrap();
    wait(&mut ide, "the three roots", 30, |ide| {
        ide.roots().len() == 3
    });
    ide.set_workspace_trust(true).unwrap();
    let wt_id = ide
        .roots()
        .iter()
        .find(|r| r.root() == worktree)
        .unwrap()
        .id();
    ide.set_root_permission(wt_id, Permission::WorkspaceExecution, true)
        .unwrap();

    // ---- discovery is lazy and complete ---------------------------------
    ide.request_projects().unwrap();
    wait(&mut ide, "project discovery", 120, |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let ProjectsState::Ready(report) = ide.projects().clone() else {
        unreachable!()
    };
    let languages: Vec<String> = report
        .projects
        .iter()
        .filter(|p| p.root.starts_with(&mono))
        .map(|p| p.language.as_str().to_owned())
        .collect();
    for want in ["rust", "csharp", "python", "java", "typescript", "cpp"] {
        assert!(
            languages
                .iter()
                .any(|l| l == want || (want == "typescript" && l == "javascript")),
            "discovery found {want}: {languages:?} ({:?})",
            report.failures
        );
    }
    assert_eq!(
        ide.services_spawned(),
        0,
        "no language service starts before a file is opened"
    );
    summary.ran(
        "discovery",
        format!("{} projects: {languages:?}", report.projects.len()),
    );

    // ---- the untrusted root refuses execution ---------------------------
    let refused = ide.authorize_in(Permission::WorkspaceExecution, &scratch);
    assert!(refused.is_err(), "scratch was never trusted");
    summary.ran(
        "trust",
        "scratch refused; mono and mono-wt trusted separately",
    );

    // ---- tests through the shared explorer, per ecosystem ---------------
    let tests: [(&str, &str, &str, PathBuf, u64); 6] = [
        (
            "rust tests (cargo)",
            "cargo",
            "--version",
            mono.join("rust"),
            600,
        ),
        (
            "python tests (pytest)",
            python,
            "--version",
            mono.join("python"),
            300,
        ),
        (
            "dotnet tests (VSTest)",
            "dotnet",
            "--version",
            mono.join("dotnet/Shop.Tests"),
            600,
        ),
        (
            "java tests (Maven)",
            "mvn",
            "--version",
            mono.join("java"),
            600,
        ),
        (
            "cpp tests (CTest)",
            "cmake",
            "--version",
            mono.join("native"),
            600,
        ),
        (
            "javascript tests (Jest)",
            "npm",
            "--version",
            mono.join("web"),
            300,
        ),
    ];
    for (what, tool, arg, folder, seconds) in tests {
        if !have(tool, arg) || (tool == python && !pytest) {
            summary.missing(what, if tool == python { "pytest" } else { tool });
            continue;
        }
        if tool == "cmake" {
            task(&mut ide, "cmake:configure:Debug");
            task(&mut ide, "cmake:build:Debug");
        }
        if tool == "npm" {
            install_web(&mono);
        }
        let t = Instant::now();
        let outcome = run_tests(&mut ide, &folder, seconds);
        assert_eq!(outcome, (2, 1), "{what}: (passed, failed)");
        summary.ran(
            what,
            format!(
                "2 passed, 1 failed as written ({:.0} s)",
                t.elapsed().as_secs_f64()
            ),
        );
    }

    // ---- language services start on open and report real diagnostics ----
    let servers: [(&str, &str, PathBuf, &str); 3] = [
        (
            "rust-analyzer diagnostics",
            "rust-analyzer",
            mono.join("rust/calc/src/broken.rs"),
            "mismatched",
        ),
        (
            "pyright diagnostics",
            "pyright-langserver",
            mono.join("python/src/shop/typed.py"),
            "not assignable",
        ),
        (
            "typescript-language-server diagnostics",
            "typescript-language-server",
            mono.join("web/src/typed.ts"),
            "not assignable",
        ),
    ];
    for (what, tool, path, expect) in servers {
        let present = if tool == "pyright-langserver" {
            have("pyright", "--version")
        } else {
            have(tool, "--version")
        };
        if !present {
            summary.missing(what, tool);
            continue;
        }
        if tool == "typescript-language-server" {
            // The workspace's own TypeScript, as the server prefers it.
            install_web(&mono);
        }
        if tool == "rust-analyzer" {
            // A module with a type error, on disk before it is opened (the
            // tests above have run): cargo check reports it.
            write(
                &mono,
                "rust/calc/src/broken.rs",
                "pub fn broken() -> i32 {\n    \"text\"\n}\n",
            );
            let lib = mono.join("rust/calc/src/lib.rs");
            let text = fs::read_to_string(&lib).unwrap();
            fs::write(&lib, format!("pub mod broken;\n{text}")).unwrap();
        }
        let before = ide.services_spawned();
        let doc = ide.open_file(&path).unwrap();
        let t = Instant::now();
        let deadline = Instant::now() + Duration::from_secs(240);
        while !diagnostics(&ide, doc)
            .iter()
            .any(|d| d.to_lowercase().contains(expect))
        {
            assert!(
                Instant::now() < deadline,
                "{what}: {:?}, {:?}",
                diagnostics(&ide, doc),
                ide.language_status(doc)
            );
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(ide.services_spawned() > before, "{what}: a service started");
        summary.ran(
            what,
            format!(
                "{} after {:.1} s",
                diagnostics(&ide, doc).join(" | "),
                t.elapsed().as_secs_f64()
            ),
        );
    }

    // ---- supporting files: offline schema, EditorConfig -----------------
    let app = ide.open_file(&mono.join("config/app.json")).unwrap();
    wait(&mut ide, "the local schema's diagnostic", 30, |ide| {
        ide.wait_for_syntax(Duration::from_millis(50));
        ide.document(app)
            .unwrap()
            .diagnostics
            .iter()
            .any(|d| d.code.as_deref() == Some("schema"))
    });
    let readme = ide.open_file(&mono.join("docs/README.md")).unwrap();
    let pricing = ide
        .open_file(&mono.join("dotnet/Shop.Core/Pricing.cs"))
        .unwrap();
    assert_eq!(ide.indent_unit_of(readme), IndentUnit::Spaces(3));
    assert_eq!(ide.indent_unit_of(pricing), IndentUnit::Spaces(4));
    let tsconfig = ide.open_file(&mono.join("web/tsconfig.json")).unwrap();
    ide.wait_for_syntax(Duration::from_secs(10));
    ide.poll(Instant::now());
    assert!(
        diagnostics(&ide, tsconfig).is_empty(),
        "JSONC comments are allowed: {:?}",
        diagnostics(&ide, tsconfig)
    );
    summary.ran(
        "supporting files",
        "local schema diagnostic offline; JSONC accepted; EditorConfig 3/4 spaces",
    );

    // ---- Git: five repositories; a commit in the nested one -------------
    ide.vcs_activate();
    wait(&mut ide, "every repository's status", 120, |ide| {
        let repos = ide.vcs_repositories();
        !ide.vcs_discovering()
            && repos.len() >= 4
            && repos
                .iter()
                .all(|r| !r.refreshing && !matches!(r.status, RepoStatus::Loading))
    });
    let roots: Vec<PathBuf> = ide.vcs_repositories().into_iter().map(|r| r.root).collect();
    for want in [&mono, &native, &mono.join("vendor/lib"), &worktree] {
        assert!(roots.contains(want), "{} in {roots:?}", want.display());
    }
    write(&native, "NOTES.md", "nested change\n");
    ide.vcs_refresh();
    wait(&mut ide, "the nested change", 60, |ide| {
        ide.vcs_repositories()
            .iter()
            .any(|r| r.root == native && r.changes == 1 && !r.refreshing)
    });
    let target = ide
        .vcs_operations(&native)
        .into_iter()
        .find(|o| o.target.provider == "git")
        .unwrap()
        .target;
    // `all` stages tracked files only; add the new file first.
    git(&native, &["add", "NOTES.md"]);
    let plan = ide
        .vcs_plan_operation(
            &target,
            OperationRequest::new("git.commit")
                .arg("message", "notes")
                .arg("all", "true"),
        )
        .unwrap();
    let run = ide.vcs_run_operation(plan.id, false).unwrap();
    wait(&mut ide, "the commit", 60, |ide| {
        ide.vcs_operations_running() == 0
            && !matches!(
                ide.vcs_operation_run(run).map(|r| &r.state),
                Some(RunState::Running { .. })
            )
    });
    assert!(
        matches!(ide.vcs_operation_run(run).unwrap().state, RunState::Done(_)),
        "{:?}",
        ide.vcs_operation_runs()
    );
    assert_eq!(git(&native, &["log", "-1", "--format=%s"]), "notes");
    // The parent repository is untouched by the nested commit.
    assert_eq!(git(&mono, &["log", "-1", "--format=%s"]), "mixed");
    summary.ran(
        "git",
        format!(
            "{} repositories (repo, nested, submodule, worktree); nested commit",
            roots.len()
        ),
    );

    // ---- local history and undo ----------------------------------------
    ide.set_history_enabled(&mono, true).unwrap();
    let guide = mono.join("docs/guide.md");
    let doc = ide.open_file(&guide).unwrap();
    ide.set_selection(doc, Selection::caret(0));
    ide.edit(doc, EditCommand::Insert("Draft. ".into()));
    ide.save(doc).unwrap();
    wait(
        &mut ide,
        "a history copy",
        30,
        |ide| matches!(ide.file_history(&guide), FileHistory::Ready(ref e) if !e.is_empty()),
    );
    ide.undo(doc);
    assert_eq!(ide.document(doc).unwrap().text.text(), "# Guide\n");
    summary.ran("history", "copy kept on save; edit undone");

    // ---- the resource monitor attributes the services -------------------
    ide.set_resource_monitor_visible(true);
    if cfg!(target_os = "linux") && ide.services_spawned() > 0 {
        wait(&mut ide, "a sample with the language services", 30, |ide| {
            ide.resource_view().sample.is_some_and(|s| {
                s.rows
                    .iter()
                    .any(|r| r.kind == ResourceKind::LanguageService && r.processes > 0)
            })
        });
        let sample = ide.resource_view().sample.unwrap();
        let services: Vec<String> = sample
            .rows
            .iter()
            .filter(|r| r.kind == ResourceKind::LanguageService)
            .map(|r| format!("{} ({} processes)", r.label, r.processes))
            .collect();
        summary.ran("resource monitor", services.join(", "));
    }
    ide.set_resource_monitor_visible(false);

    // ---- shutdown leaves nothing behind ---------------------------------
    ide.shutdown();
    drop(ide);
    if cfg!(target_os = "linux") {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let left = descendants();
            if left.is_empty() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "processes left after shutdown: {left:?}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        summary.ran("shutdown", "no process left");
    }

    eprintln!(
        "\nmixed workspace acceptance ({:.0} s):",
        started.elapsed().as_secs_f64()
    );
    for (what, outcome) in &summary.0 {
        eprintln!("  {what}: {outcome}");
    }
}
