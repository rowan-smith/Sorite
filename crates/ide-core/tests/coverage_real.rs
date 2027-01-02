//! Phase 3 027: coverage runs against each ecosystem's real coverage tool.
//! Every slice has a source file with one function the tests call and one
//! they never do; it runs the tests with coverage, checks that the called
//! function's body is marked covered and the other's not, and that an
//! edit marks the file's coverage stale.
//!
//! Opt-in (`#[ignore]`): `cargo test -p ide-core --test coverage_real --
//! --ignored --test-threads=1`. A slice whose tools are missing says so
//! and stops, unless `COVERAGE_REAL_REQUIRED` is set, as the
//! real-toolchains CI job does, where a missing tool is a failure.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::coverage::{CoverageRunState, LineState};
use ide_core::languages::testing::TestSelection;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions, ProjectsState};

#[path = "tests_support/tool_name.rs"]
mod tool_name;
use tool_name::tool;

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

    fn open(&self) -> Ide {
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&self.config)));
        ide.open_workspace(&self.root).unwrap();
        ide.set_workspace_trust(true).unwrap();
        ide.request_projects().unwrap();
        wait(&mut ide, "project discovery", 60, |ide| {
            matches!(ide.projects(), ProjectsState::Ready(_))
        });
        wait(&mut ide, "static test discovery", 60, |ide| {
            ide.test_projects().iter().any(|p| p.scanned)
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

/// Whether `program args` runs; when not, the slice stops (or fails in CI).
fn have(program: &str, args: &[&str]) -> bool {
    let ok = std::process::Command::new(tool(program))
        .args(args)
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        assert!(
            std::env::var_os("COVERAGE_REAL_REQUIRED").is_none(),
            "`{program} {}` is needed here",
            args.join(" ")
        );
        eprintln!("`{program} {}` not available; skipped", args.join(" "));
    }
    ok
}

/// The project with tests whose id or root contains `fragment`, once
/// static discovery has found them.
fn project(ide: &mut Ide, fragment: &str) -> String {
    let like = |p: &ide_core::test_explorer::TestProject| {
        (p.id.contains(fragment) || p.root.to_string_lossy().contains(fragment)) && p.tests > 0
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        ide.poll(Instant::now());
        if let Some(p) = ide.test_projects().iter().find(|p| like(p)) {
            return p.id.clone();
        }
        assert!(
            Instant::now() < deadline,
            "no project with tests like {fragment}: {:?}",
            ide.test_projects()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Run with coverage; `covered` and `uncovered` are one-based lines of
/// `source`.
fn check(f: &Fixture, fragment: &str, source: &str, covered: u32, uncovered: u32, seconds: u64) {
    check_with(f, fragment, source, covered, uncovered, seconds, |_, _| {});
}

/// [`check`], with `prepare` run on the project before the coverage run.
fn check_with(
    f: &Fixture,
    fragment: &str,
    source: &str,
    covered: u32,
    uncovered: u32,
    seconds: u64,
    prepare: impl FnOnce(&mut Ide, &str),
) {
    let mut ide = f.open();
    let project = project(&mut ide, fragment);
    prepare(&mut ide, &project);
    let run = ide
        .run_tests_with_coverage(&project, TestSelection::All)
        .unwrap();
    wait(&mut ide, "the coverage run", seconds, |ide| {
        ide.coverage_run(run).is_some_and(|r| {
            !matches!(
                r.state,
                CoverageRunState::Running | CoverageRunState::Reading
            )
        })
    });
    let result = ide.coverage_run(run).unwrap();
    let output: String = ide
        .test_runs()
        .last()
        .and_then(|r| r.task)
        .and_then(|t| ide.task_output(t, ide_core::languages::provider::OutputStream::Stdout))
        .unwrap_or_default();
    assert_eq!(
        result.state,
        CoverageRunState::Ready,
        "{result:?}\n--- test output ---\n{output}"
    );
    assert!(result.files >= 1, "{result:?}");
    let doc = ide.open_file(&f.root.join(source)).unwrap();
    let marks = ide
        .coverage_marks(doc)
        .unwrap_or_else(|| panic!("no coverage for {source}: {:?}", ide.coverage_files(run)));
    assert!(!marks.stale);
    let state = |line: u32| {
        marks
            .lines
            .iter()
            .find(|l| l.line + 1 == line)
            .map(|l| l.state)
    };
    assert!(
        matches!(
            state(covered),
            Some(LineState::Covered | LineState::Partial)
        ),
        "line {covered}: {:?}",
        marks.lines
    );
    assert_eq!(
        state(uncovered),
        Some(LineState::Uncovered),
        "line {uncovered}: {:?}",
        marks.lines
    );
    assert!(
        marks.totals.lines.covered >= 1 && marks.totals.lines.covered < marks.totals.lines.total
    );
    // An edit: the coverage describes another text now.
    ide.edit(doc, EditCommand::Insert(" ".into()));
    assert!(ide.coverage_marks(doc).unwrap().stale);
}

// ---- Rust: cargo llvm-cov -----------------------------------------------------------

#[test]
#[ignore = "needs cargo-llvm-cov and the llvm-tools component"]
fn rust_coverage_through_cargo_llvm_cov() {
    if !have("cargo", &["llvm-cov", "--version"]) {
        return;
    }
    let f = Fixture::new("calc");
    f.write(
        "Cargo.toml",
        "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    f.write(
        "src/lib.rs",
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\npub fn unused() -> i32 {\n    7\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {\n        assert_eq!(super::add(1, 2), 3);\n    }\n}\n",
    );
    check(&f, "calc", "src/lib.rs", 2, 6, 600);
}

// ---- .NET: coverlet ------------------------------------------------------------------

#[test]
#[ignore = "needs the .NET SDK and the xunit and coverlet packages"]
fn dotnet_coverage_through_coverlet() {
    if !have("dotnet", &["--version"]) {
        return;
    }
    let f = Fixture::new("shop");
    f.write(
        "src/Shop/Shop.csproj",
        "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>\n</Project>\n",
    );
    f.write(
        "src/Shop/Cart.cs",
        "namespace Shop;\n\npublic static class Cart\n{\n    public static int Total(int a, int b)\n    {\n        return a + b;\n    }\n\n    public static int Unused()\n    {\n        return 7;\n    }\n}\n",
    );
    f.write(
        "tests/Shop.Tests/Shop.Tests.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework><IsPackable>false</IsPackable></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="18.12.0" />
    <PackageReference Include="xunit" Version="2.9.3" />
    <PackageReference Include="xunit.runner.visualstudio" Version="3.1.5" />
    <PackageReference Include="coverlet.collector" Version="6.0.4" />
  </ItemGroup>
  <ItemGroup><ProjectReference Include="../../src/Shop/Shop.csproj" /></ItemGroup>
</Project>
"#,
    );
    f.write(
        "tests/Shop.Tests/CartTests.cs",
        "using Xunit;\n\nnamespace Shop.Tests;\n\npublic class CartTests\n{\n    [Fact]\n    public void Adds() => Assert.Equal(3, Shop.Cart.Total(1, 2));\n}\n",
    );
    check(&f, "Shop.Tests", "src/Shop/Cart.cs", 7, 12, 900);
}

// ---- Python: coverage.py ---------------------------------------------------------------

#[test]
#[ignore = "needs Python with pytest and coverage"]
fn python_coverage_through_coverage_py() {
    let python = if cfg!(windows) { "python" } else { "python3" };
    if !have(python, &["-m", "coverage", "--version"])
        || !have(python, &["-m", "pytest", "--version"])
    {
        return;
    }
    let f = Fixture::new("shop");
    f.write(
        "pyproject.toml",
        "[project]\nname = \"shop\"\nversion = \"0.1.0\"\n\n[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\npythonpath = [\"src\"]\n",
    );
    f.write(
        "src/shop/__init__.py",
        "def add(a, b):\n    return a + b\n\n\ndef unused():\n    return 7\n",
    );
    f.write(
        "tests/test_cart.py",
        "from shop import add\n\n\ndef test_adds():\n    assert add(1, 2) == 3\n",
    );
    check(&f, "shop", "src/shop/__init__.py", 2, 6, 300);
}

/// P4E-049: with Coverage Lens on, pytest notes which test ran each line,
/// under the names that the test explorer uses. Where the project has
/// contexts of its own, those stay and the coverage counts without it.
#[test]
#[ignore = "needs Python with pytest and coverage.py"]
fn python_coverage_by_test() {
    let python = if cfg!(windows) { "python" } else { "python3" };
    if !have(python, &["-m", "coverage", "--version"])
        || !have(python, &["-m", "pytest", "--version"])
    {
        return;
    }
    let project_file = "[project]\nname = \"shop\"\nversion = \"0.1.0\"\n\n[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\npythonpath = [\"src\"]\n";
    let f = Fixture::new("shop");
    f.write("pyproject.toml", project_file);
    f.write(
        "src/shop/__init__.py",
        "def price(n):\n    if n > 3:\n        return n - 1\n    return n\n\n\nSTART = price(1)\n",
    );
    f.write(
        "tests/test_cart.py",
        "import pytest\n\nfrom shop import price\n\n\ndef test_few():\n    assert price(2) == 2\n\n\nclass TestMany:\n    @pytest.mark.parametrize(\"n\", [4, 5])\n    def test_less(self, n):\n        assert price(n) < n\n",
    );
    let mut ide = f.open();
    ide.set_extension_enabled("sorite.coverage-lens", true)
        .unwrap();
    let id = project(&mut ide, "shop");
    let cover = |ide: &mut Ide| {
        let run = ide
            .run_tests_with_coverage(&id, TestSelection::All)
            .unwrap();
        wait(ide, "the coverage run", 300, |ide| {
            let state = ide.coverage_run(run).unwrap().state;
            !matches!(state, CoverageRunState::Running | CoverageRunState::Reading)
        });
        ide.coverage_run(run).unwrap()
    };
    let run = cover(&mut ide);
    assert_eq!(run.state, CoverageRunState::Ready, "{run:?}");
    assert!(run.by_test && !run.exact_counts, "{run:?}");
    assert_eq!(
        (run.files, run.unresolved),
        (2, 0),
        "its own file is not counted"
    );
    let doc = ide.open_file(&f.root.join("src/shop/__init__.py")).unwrap();
    let ran = |ide: &Ide, line: u32| ide.coverage_line(doc, line - 1).unwrap().tests;
    let (few, many) = (
        "tests/test_cart.py::test_few",
        "tests/test_cart.py::TestMany::test_less",
    );
    assert_eq!(ran(&ide, 3).unwrap(), [many]);
    assert_eq!(ran(&ide, 4).unwrap(), [few]);
    let both = ran(&ide, 2).unwrap();
    assert!(both.len() == 2 && both.iter().all(|t| [few, many].contains(&t.as_str())));
    assert!(
        ran(&ide, 7).unwrap().is_empty(),
        "it ran while it was loaded"
    );
    for id_of in [few, many] {
        assert!(ide.test_node(&id, id_of).is_some(), "{id_of}");
    }

    let own = "\n[tool.coverage.run]\ndynamic_context = \"test_function\"\n";
    f.write("pyproject.toml", &format!("{project_file}{own}"));
    let run = cover(&mut ide);
    assert_eq!(run.state, CoverageRunState::Ready, "{run:?}");
    let tests = ran(&ide, 3).unwrap_or_default();
    assert!(tests.iter().all(|t| t == many), "{tests:?}");
}

// ---- Java: JaCoCo through Maven ------------------------------------------------------

#[test]
#[ignore = "needs a JDK, Maven and the JUnit and JaCoCo packages"]
fn java_coverage_through_jacoco() {
    if !have("mvn", &["--version"]) {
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
        "package shop;\n\npublic class Cart {\n    public static int total(int a, int b) {\n        return a + b;\n    }\n\n    public static int unused() {\n        return 7;\n    }\n}\n",
    );
    f.write(
        "src/test/java/shop/CartTest.java",
        "package shop;\n\nimport static org.junit.jupiter.api.Assertions.assertEquals;\n\nimport org.junit.jupiter.api.Test;\n\nclass CartTest {\n    @Test\n    void adds() {\n        assertEquals(3, Cart.total(1, 2));\n    }\n}\n",
    );
    check(&f, "shop", "src/main/java/shop/Cart.java", 5, 9, 900);
}

#[test]
#[ignore = "needs Gradle and a JDK it runs on"]
fn java_coverage_through_jacoco_in_gradle() {
    if !have("gradle", &["--version"]) {
        return;
    }
    // A JDK the installed Gradle runs on, as in tests_real (CI: 17).
    let jdk = std::env::var("TESTS_GRADLE_JDK").unwrap_or_else(|_| "21".into());
    let f = Fixture::new("store");
    f.write(
        "settings.gradle",
        "rootProject.name = 'store'\ninclude 'app'\n",
    );
    f.write(".java-version", &format!("{jdk}\n"));
    f.write(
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
    f.write(
        "app/src/main/java/shop/Cart.java",
        "package shop;\n\npublic class Cart {\n    public static int total(int a, int b) {\n        return a + b;\n    }\n\n    public static int unused() {\n        return 7;\n    }\n}\n",
    );
    f.write(
        "app/src/test/java/shop/CartTest.java",
        "package shop;\n\nimport static org.junit.jupiter.api.Assertions.assertEquals;\n\nimport org.junit.jupiter.api.Test;\n\nclass CartTest {\n    @Test\n    void adds() {\n        assertEquals(3, Cart.total(1, 2));\n    }\n}\n",
    );
    check_with(
        &f,
        "store",
        "app/src/main/java/shop/Cart.java",
        5,
        9,
        900,
        |ide, project| {
            // Requirement files are read when toolchains are first asked for.
            ide.project_toolchains();
            let project = project.to_string();
            wait(ide, "the project's JDK", 60, |ide| {
                let descriptor = match ide.projects() {
                    ProjectsState::Ready(r) => r.projects.iter().find(|p| p.id == project).cloned(),
                    _ => None,
                };
                ide.task_environment(descriptor.as_ref())
                    .homes
                    .iter()
                    .any(|(_, home)| home.to_string_lossy().contains(jdk.as_str()))
            });
        },
    );
}

// ---- JavaScript: Jest ----------------------------------------------------------------

#[test]
#[ignore = "needs Node.js, npm and the registry (Jest is installed into the fixture)"]
fn javascript_coverage_through_jest() {
    let npm = &tool("npm");
    if !have("node", &["--version"]) || !have(npm, &["--version"]) {
        return;
    }
    let f = Fixture::new("shop");
    f.write(
        "package.json",
        r#"{"name":"shop","version":"1.0.0","private":true,"scripts":{"test":"jest"},"devDependencies":{"jest":"30.2.0"}}"#,
    );
    f.write(
        "src/cart.js",
        "exports.total = (a, b) => {\n  return a + b;\n};\nexports.unused = () => {\n  return 7;\n};\n",
    );
    f.write(
        "src/cart.test.js",
        "const { total } = require(\"./cart\");\n\ntest(\"adds\", () => {\n  expect(total(1, 2)).toBe(3);\n});\n",
    );
    let installed = std::process::Command::new(npm)
        .args(["install", "--no-audit", "--no-fund", "--loglevel=error"])
        .current_dir(&f.root)
        .output()
        .is_ok_and(|o| o.status.success());
    assert!(installed, "npm install failed");
    check(&f, "shop", "src/cart.js", 2, 5, 300);
}

// ---- C and C++: gcovr after CTest --------------------------------------------------

/// Runs one of the project's tasks to success.
fn build_task(ide: &mut Ide, suffix: &str) {
    let id = ide
        .task_configs()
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
        "{suffix}: {state:?}"
    );
}

#[test]
#[ignore = "needs CMake, GCC and gcovr"]
fn cpp_coverage_through_gcovr() {
    if !have("cmake", &["--version"]) || !have("gcovr", &["--version"]) {
        return;
    }
    let f = Fixture::new("shop");
    // The project builds itself for coverage: Sorite does not change a
    // project's build.
    f.write(
        "CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.20)\nproject(shop CXX)\nset(CMAKE_CXX_FLAGS \"${CMAKE_CXX_FLAGS} --coverage\")\nenable_testing()\nadd_executable(cart_test tests/cart_test.cpp src/cart.cpp)\nadd_test(NAME cart COMMAND cart_test)\n",
    );
    f.write(
        "src/cart.cpp",
        "int total(int a, int b) {\n  return a + b;\n}\n\nint unused() {\n  return 7;\n}\n",
    );
    f.write(
        "tests/cart_test.cpp",
        "int total(int a, int b);\n\nint main() {\n  return total(1, 2) == 3 ? 0 : 1;\n}\n",
    );
    {
        let mut ide = f.open();
        build_task(&mut ide, "cmake:configure:Debug");
        build_task(&mut ide, "cmake:build:Debug");
    }
    check(&f, "shop", "src/cart.cpp", 2, 6, 300);
}
