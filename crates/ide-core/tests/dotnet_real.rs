//! The .NET vertical slice against the real SDK: solution discovery
//! (`.slnx` and `.sln`), SDK selection with `global.json`, `dotnet` tasks
//! (build, run, test, failures, artifacts, a missing SDK, untrusted
//! folders) and csharp-ls (diagnostics, hover, completion, definition).
//!
//! Every test needs the .NET SDK (`dotnet`) on PATH and network access to
//! nuget.org for the test project's packages; the language-server test
//! also needs `csharp-ls`. They are opt-in:
//! `cargo test -p ide-core --test dotnet_real -- --ignored`. CI runs them
//! in the real-toolchains job.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::lsp::ServiceState;
use ide_core::languages::lsp::semantic::CompletionTrigger;
use ide_core::languages::provider::{
    DebugRequest, OutputStream, TargetKind, TaskSeverity, TestOutcome, ToolchainStatus,
};
use ide_core::tasks::{EnvOverride, RunId, RunState, TaskId};
use ide_core::text::{Selection, TextPosition};
use ide_core::{Ide, IdeEvent, IdeOptions, ProjectsState, SemanticStatus};

const CORE: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup>
</Project>
"#;

const PRICING: &str = "namespace Shop.Core;

public static class Pricing
{
    /// <summary>Adds 20% VAT to a net price.</summary>
    public static decimal WithVat(decimal net) => net * 1.2m;
}
";

const APP: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup><ProjectReference Include="..\Shop.Core\Shop.Core.csproj" /></ItemGroup>
</Project>
"#;

const PROGRAM: &str = "using Shop.Core;

System.Console.WriteLine($\"total={Pricing.WithVat(10m)}\");
";

const TESTS: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework><IsPackable>false</IsPackable></PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Microsoft.NET.Test.Sdk" Version="18.12.0" />
    <PackageReference Include="xunit" Version="2.9.3" />
    <PackageReference Include="xunit.runner.visualstudio" Version="3.1.5" />
  </ItemGroup>
  <ItemGroup><ProjectReference Include="../../src/Shop.Core/Shop.Core.csproj" /></ItemGroup>
</Project>
"#;

fn pricing_tests(expected: &str) -> String {
    format!(
        "using Shop.Core;
using Xunit;

namespace Shop.Tests;

public class PricingTests
{{
    [Fact]
    public void AddsVat() => Assert.Equal({expected}m, Pricing.WithVat(10m));

    [Fact(Skip = \"later\")]
    public void Later() {{ }}
}}
"
    )
}

const SLNX: &str = r#"<Solution>
  <Folder Name="/src/">
    <Project Path="src/Shop.App/Shop.App.csproj" />
    <Project Path="src/Shop.Core/Shop.Core.csproj" />
  </Folder>
  <Project Path="tests/Shop.Tests/Shop.Tests.csproj" />
</Solution>
"#;

const SLN: &str = r#"
Microsoft Visual Studio Solution File, Format Version 12.00
Project("{FAE04EC0-301F-11D3-BF4B-00C04F79EFBC}") = "Shop.App", "src\Shop.App\Shop.App.csproj", "{11111111-1111-1111-1111-111111111111}"
EndProject
Project("{FAE04EC0-301F-11D3-BF4B-00C04F79EFBC}") = "Shop.Core", "src\Shop.Core\Shop.Core.csproj", "{22222222-2222-2222-2222-222222222222}"
EndProject
Project("{FAE04EC0-301F-11D3-BF4B-00C04F79EFBC}") = "Shop.Tests", "tests\Shop.Tests\Shop.Tests.csproj", "{33333333-3333-3333-3333-333333333333}"
EndProject
"#;

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

impl Fixture {
    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

/// A solution: library `Shop.Core`, console app `Shop.App` and xunit tests
/// `Shop.Tests`, both referencing the library. `slnx` picks the format.
fn fixture(slnx: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop");
    fs::create_dir_all(&root).unwrap();
    let f = Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        dir,
    };
    if slnx {
        f.write("Shop.slnx", SLNX);
    } else {
        f.write("Shop.sln", SLN);
    }
    f.write("src/Shop.Core/Shop.Core.csproj", CORE);
    f.write("src/Shop.Core/Pricing.cs", PRICING);
    f.write("src/Shop.App/Shop.App.csproj", APP);
    f.write("src/Shop.App/Program.cs", PROGRAM);
    f.write("tests/Shop.Tests/Shop.Tests.csproj", TESTS);
    f.write("tests/Shop.Tests/PricingTests.cs", &pricing_tests("12"));
    f
}

fn ide(f: &Fixture, trusted: bool) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    if trusted {
        ide.set_workspace_trust(true).unwrap();
    }
    ide
}

fn wait(ide: &mut Ide, what: &str, limit: Duration, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + limit;
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn discover(ide: &mut Ide) {
    ide.request_projects().unwrap();
    wait(ide, "project discovery", Duration::from_secs(30), |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
}

fn task(ide: &Ide, suffix: &str) -> TaskId {
    let ids: Vec<TaskId> = ide.task_configs().iter().map(|c| c.id.clone()).collect();
    ids.iter()
        .find(|id| id.0.ends_with(&format!("#{suffix}")))
        .unwrap_or_else(|| panic!("no task `{suffix}` in {ids:?}"))
        .clone()
}

fn run(ide: &mut Ide, suffix: &str) -> (RunId, RunState) {
    let id = task(ide, suffix);
    let run = ide.run_task(&id).unwrap();
    wait(ide, suffix, Duration::from_secs(600), |ide| {
        !ide.task_run(run).unwrap().state.is_active()
    });
    (run, ide.task_run(run).unwrap().state)
}

fn succeeded(state: &RunState) -> bool {
    matches!(state, RunState::Exited { success: true, .. })
}

fn output(ide: &Ide, run: RunId) -> String {
    format!(
        "{}\n{}",
        ide.task_output(run, OutputStream::Stdout).unwrap(),
        ide.task_output(run, OutputStream::Stderr).unwrap()
    )
}

#[test]
#[ignore = "requires the .NET SDK on PATH"]
fn solutions_are_discovered_statically_in_both_formats() {
    for slnx in [true, false] {
        let f = fixture(slnx);
        let mut ide = ide(&f, false);
        discover(&mut ide);
        let ProjectsState::Ready(report) = ide.projects() else {
            unreachable!()
        };
        let csharp: Vec<_> = report
            .projects
            .iter()
            .filter(|p| p.language.as_str() == "csharp")
            .collect();
        assert_eq!(csharp.len(), 1, "{csharp:?}");
        let project = csharp[0];
        assert_eq!(project.root, f.root);
        let shape: Vec<(TargetKind, &str)> = project
            .targets
            .iter()
            .map(|t| (t.kind, t.name.as_str()))
            .collect();
        assert_eq!(
            shape,
            [
                (TargetKind::Solution, "Shop"),
                (TargetKind::Binary, "Shop.App"),
                (TargetKind::Library, "Shop.Core"),
                (TargetKind::Test, "Shop.Tests"),
            ]
        );
        let app = &project.targets[1];
        assert_eq!(app.references, ["Shop.Core"]);
        assert_eq!(app.frameworks, ["net10.0"]);
        assert!(
            project.targets.iter().all(|t| t.unresolved.is_empty()),
            "{:?}",
            project.targets
        );
        // The SDK is read from disk, not by running `dotnet`.
        match ide.toolchain_status(&project.id) {
            Some(Ok(ToolchainStatus::Found { version, .. })) => {
                assert!(version.as_deref().is_some_and(|v| v.starts_with("SDK ")));
            }
            other => panic!("{other:?}"),
        }
        assert!(!f.root.join("src/Shop.App/obj").exists(), "nothing was run");
    }
}

/// Diagnostics for a failed build: the installed SDKs, a cold build of a
/// fresh copy of the fixture outside Sorite (does a first build fail on its
/// own?), and the same build again in the fixture itself, all with normal
/// verbosity.
fn direct_build(f: &Fixture) -> String {
    let run = |cwd: &std::path::Path, args: &[&str]| {
        std::process::Command::new("dotnet")
            .args(args)
            .current_dir(cwd)
            .env("MSBUILDTERMINALLOGGER", "off")
            .output()
            .map(|o| {
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr)
                );
                let lines: Vec<&str> = text.lines().collect();
                let tail = lines[lines.len().saturating_sub(80)..].join("\n");
                format!("({}) {tail}", o.status)
            })
            .unwrap_or_else(|e| e.to_string())
    };
    let fresh = tempfile::tempdir().unwrap();
    copy_sources(&f.root, fresh.path());
    let like_sorite_env = tempfile::tempdir().unwrap();
    copy_sources(&f.root, like_sorite_env.path());
    let like_sorite_group = tempfile::tempdir().unwrap();
    copy_sources(&f.root, like_sorite_group.path());
    let dropped: Vec<String> = std::env::vars_os()
        .filter_map(|(name, _)| name.to_str().map(str::to_owned))
        .filter(|name| looks_secret(name))
        .collect();
    format!(
        "dotnet --version: {}\ndotnet --list-sdks: {}\ncold build of a fresh copy: {}\ndotnet build again in the fixture: {}\nvariables Sorite withholds (names only): {dropped:?}\nfresh copy, Sorite's arguments and environment: {}\nfresh copy, Sorite's arguments, full environment, own process group, no stdin: {}",
        run(&f.root, &["--version"]),
        run(&f.root, &["--list-sdks"]),
        run(fresh.path(), &["build", "Shop.slnx", "-nologo", "-v:m"]),
        run(&f.root, &["build", "Shop.slnx", "-nologo", "-v:m"]),
        like_sorite(like_sorite_env.path(), true),
        like_sorite(like_sorite_group.path(), false),
    )
}

/// The supervisor's secret-name markers (ide-process `SECRET_MARKERS`).
fn looks_secret(name: &str) -> bool {
    const MARKERS: &[&str] = &[
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "API_KEY",
        "APIKEY",
        "PRIVATE_KEY",
        "ACCESS_KEY",
        "CREDENTIAL",
        "AUTH",
        "SESSION",
        "COOKIE",
    ];
    let upper = name.to_ascii_uppercase();
    MARKERS.iter().any(|m| upper.contains(m))
}

/// `dotnet build Shop.slnx -nologo` started the way the task runner starts
/// it: its own process group, no stdin, the provider's variables, and (when
/// `filtered`) the inherited environment without secret-like names.
fn like_sorite(cwd: &std::path::Path, filtered: bool) -> String {
    let mut command = std::process::Command::new("dotnet");
    command
        .args(["build", "Shop.slnx", "-nologo"])
        .current_dir(cwd)
        .stdin(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    if filtered {
        command.env_clear();
        command.envs(
            std::env::vars_os()
                .filter(|(name, _)| name.to_str().is_some_and(|name| !looks_secret(name))),
        );
    }
    command
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .env("DOTNET_NOLOGO", "1")
        .env("MSBUILDTERMINALLOGGER", "off")
        .env("DOTNET_CLI_USE_MSBUILD_SERVER", "false")
        .env("MSBUILDDISABLENODEREUSE", "1");
    command
        .output()
        .map(|o| {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            let lines: Vec<&str> = text.lines().collect();
            let tail = lines[lines.len().saturating_sub(40)..].join("\n");
            format!("({}) {tail}", o.status)
        })
        .unwrap_or_else(|e| e.to_string())
}

/// Copy a source tree without build output.
fn copy_sources(from: &std::path::Path, to: &std::path::Path) {
    for entry in fs::read_dir(from).unwrap().flatten() {
        let name = entry.file_name();
        if name == "bin" || name == "obj" {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type().unwrap().is_dir() {
            fs::create_dir_all(&target).unwrap();
            copy_sources(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Two folders, two tasks at once: a restore that ends while a build in
/// another folder is still running. A build process left by the first task
/// (a reusable MSBuild node, or the MSBuild server that SDK 11 starts by
/// default) is killed with that task's process group; the build must not
/// depend on it. Before the fix this failed on SDK 11 with only the
/// restore lines and exit code 1.
#[test]
#[ignore = "requires the .NET SDK on PATH and nuget.org"]
fn a_task_ending_never_breaks_a_build_running_in_another_folder() {
    for round in 0..2 {
        let (a, b) = (fixture(true), fixture(true));
        let (mut ide_a, mut ide_b) = (ide(&a, true), ide(&b, true));
        discover(&mut ide_a);
        discover(&mut ide_b);
        let restore = ide_b.run_task(&task(&ide_b, "restore")).unwrap();
        let build = ide_a.run_task(&task(&ide_a, "build")).unwrap();
        wait(&mut ide_b, "restore", Duration::from_secs(600), |ide| {
            !ide.task_run(restore).unwrap().state.is_active()
        });
        wait(&mut ide_a, "build", Duration::from_secs(600), |ide| {
            !ide.task_run(build).unwrap().state.is_active()
        });
        let state = ide_b.task_run(restore).unwrap().state;
        assert!(
            succeeded(&state),
            "round {round}: restore {state:?}\n{}",
            output(&ide_b, restore)
        );
        let state = ide_a.task_run(build).unwrap().state;
        assert!(
            succeeded(&state),
            "round {round}: build {state:?}\n{}",
            output(&ide_a, build)
        );
    }
}

#[test]
#[ignore = "requires the .NET SDK on PATH and nuget.org"]
fn dotnet_tasks_build_run_and_test_with_structured_results() {
    let f = fixture(true);
    let mut ide = ide(&f, true);
    discover(&mut ide);

    let (build, state) = run(&mut ide, "build");
    assert!(
        succeeded(&state),
        "{state:?}\n{}\n--- the same build, run directly (minimal verbosity):\n{}",
        output(&ide, build),
        direct_build(&f)
    );
    let view = ide.task_run(build).unwrap();
    assert!(
        view.problems
            .iter()
            .all(|p| p.diagnostic.severity != TaskSeverity::Error),
        "{:?}",
        view.problems
    );
    let app = view
        .artifacts
        .iter()
        .find(|a| a.target == "Shop.App")
        .unwrap_or_else(|| panic!("{:?}", view.artifacts));
    assert!(app.executable.is_file());
    assert!(app.executable.starts_with(f.root.join("src/Shop.App/bin")));

    let (run_app, state) = run(&mut ide, "run:src/Shop.App/Shop.App.csproj");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, run_app));
    assert!(output(&ide, run_app).contains("total=12.0"));

    let (tests, state) = run(&mut ide, "test:tests/Shop.Tests/Shop.Tests.csproj");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, tests));
    let mut results: Vec<(String, TestOutcome)> = ide
        .task_run(tests)
        .unwrap()
        .tests
        .iter()
        .map(|t| (t.result.name.clone(), t.result.outcome))
        .collect();
    // TRX order is the runner's, not the source's.
    results.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        results,
        [
            (
                "Shop.Tests.PricingTests.AddsVat".into(),
                TestOutcome::Passed
            ),
            ("Shop.Tests.PricingTests.Later".into(), TestOutcome::Skipped),
        ]
    );

    // A debug plan uses the assembly MSBuild reported.
    match ide.debug_launch_plan(build, "Shop.App", Vec::new()) {
        Ok(plan) => match plan.request {
            DebugRequest::Launch { program, .. } => assert_eq!(program, app.executable),
            other => panic!("{other:?}"),
        },
        Err(err) => assert!(err.contains("netcoredbg was not found"), "{err}"),
    }

    // Failures: a compiler error and a failing test.
    f.write("tests/Shop.Tests/PricingTests.cs", &pricing_tests("13"));
    let (tests, state) = run(&mut ide, "test:tests/Shop.Tests/Shop.Tests.csproj");
    assert!(
        matches!(state, RunState::Exited { success: false, .. }),
        "{state:?}"
    );
    let view = ide.task_run(tests).unwrap();
    let failed = view
        .tests
        .iter()
        .find(|t| t.result.outcome == TestOutcome::Failed)
        .unwrap_or_else(|| panic!("{:?}", view.tests));
    assert_eq!(failed.result.name, "Shop.Tests.PricingTests.AddsVat");
    assert!(
        failed
            .result
            .message
            .as_deref()
            .is_some_and(|m| m.contains("Expected: 13"))
    );
    assert_eq!(
        failed.location.as_deref(),
        Some(f.root.join("tests/Shop.Tests/PricingTests.cs").as_path())
    );

    f.write(
        "src/Shop.Core/Bad.cs",
        "namespace Shop.Core;\n\nclass Bad { int y = \"s\"; }\n",
    );
    let (build, state) = run(&mut ide, "build");
    assert!(
        matches!(state, RunState::Exited { success: false, .. }),
        "{state:?}"
    );
    let view = ide.task_run(build).unwrap();
    let errors: Vec<_> = view
        .problems
        .iter()
        .filter(|p| p.diagnostic.severity == TaskSeverity::Error)
        .collect();
    assert_eq!(errors.len(), 1, "reported once: {errors:?}");
    assert!(
        errors[0].diagnostic.message.starts_with("CS0029:"),
        "{errors:?}"
    );
    assert_eq!(errors[0].diagnostic.line, 3);
    assert_eq!(
        errors[0].location.as_deref(),
        Some(f.root.join("src/Shop.Core/Bad.cs").as_path())
    );
}

/// P4E-054: the log of the SDK on this machine is read, also by the oldest
/// SDK that is supported, and it says why the second build did its work.
#[test]
#[ignore = "requires the .NET SDK on PATH and nuget.org"]
fn a_build_with_a_report_says_why_it_was_built_again() {
    use ide_core::build_reports::EXTENSION;
    use ide_core::build_reports::tools::{Tool, Why};
    let f = fixture(true);
    let mut ide = ide(&f, true);
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    discover(&mut ide);
    let build = task(&ide, "build");
    for round in 0..2 {
        if round == 1 {
            f.write(
                "src/Shop.Core/Pricing.cs",
                &PRICING.replace("1.2m", "1.20m"),
            );
        }
        ide.build_with_report(&build).unwrap();
        let limit = Duration::from_secs(600);
        wait(&mut ide, "the report", limit, |ide| {
            ide.build_report_run().is_none() && !ide.reading_build_report()
        });
        assert_eq!(ide.build_report_failure(), None);
    }
    let report = &ide.build_reports()[0].report;
    assert_eq!((report.tool, report.ok), (Tool::MsBuild, Some(true)));
    let reasons = report.reasons.as_deref().unwrap();
    let compiled: Vec<_> = (reasons.iter())
        .filter(|r| r.step == "CoreCompile")
        .filter(|r| matches!(&r.why, Why::Newer { .. }))
        .filter_map(|r| r.file.as_deref())
        .collect();
    assert!(
        compiled.iter().any(|file| file.ends_with("Pricing.cs")),
        "{reasons:?}"
    );
    let logs = ide_core::workspace::canonicalize(&f.root).unwrap();
    assert!(!logs.join("build.binlog").exists(), "none is left behind");
}

/// P4E-057: the compiler keeps what its generators make in memory. Asked
/// to, a build writes it down, also when everything was up to date.
#[test]
#[ignore = "requires the .NET SDK on PATH and nuget.org"]
fn what_source_generators_make_is_kept_when_asked() {
    use ide_core::generated_code::EXTENSION;
    let f = fixture(true);
    let words = "using System.Text.RegularExpressions;\n\nnamespace Shop.Core;\n\n\
                 public static partial class Words\n{\n    \
                 [GeneratedRegex(\"^[a-z]+$\")]\n    public static partial Regex Lower();\n}\n";
    f.write("src/Shop.Core/Words.cs", words);
    let mut ide = ide(&f, true);
    ide.set_extension_enabled(EXTENSION, true).unwrap();
    discover(&mut ide);
    let build = task(&ide, "build");
    let limit = Duration::from_secs(600);
    let run = ide.run_task(&build).unwrap();
    wait(&mut ide, "the first build", limit, |ide| {
        ide.task_run(run).is_some_and(|r| r.state.is_finished())
    });
    let by_regex = |ide: &Ide| {
        let found = ide.generated_files().unwrap().0;
        let of = |f: &&ide_core::generated_code::File| f.generator == "RegexGenerator";
        found.files.iter().filter(of).count()
    };
    ide.look_for_generated().unwrap();
    wait(&mut ide, "the files", limit, |ide| {
        !ide.looking_for_generated()
    });
    assert_eq!(by_regex(&ide), 0, "a usual build writes none");
    ide.build_with_generated(&build).unwrap();
    wait(&mut ide, "the files of the build", limit, |ide| {
        ide.building_generated().is_none() && !ide.looking_for_generated()
    });
    assert_eq!(by_regex(&ide), 1);
}

#[test]
#[ignore = "requires the .NET SDK on PATH"]
fn sdk_mismatch_missing_sdk_and_untrusted_folders_never_run() {
    let f = fixture(true);
    let mut ide = ide(&f, false);
    discover(&mut ide);
    let build = task(&ide, "build");
    let err = ide.run_task(&build).unwrap_err();
    assert!(err.contains("trust") || err.contains("restricted"), "{err}");

    ide.set_workspace_trust(true).unwrap();
    // A global.json that no installed SDK satisfies.
    f.write(
        "global.json",
        r#"{ "sdk": { "version": "5.0.100", "rollForward": "disable" } }"#,
    );
    let err = ide.run_task(&build).unwrap_err();
    assert!(
        err.contains("asks for SDK 5.0.100 (rollForward disable)"),
        "{err}"
    );
    assert!(err.contains("never installs"), "{err}");
    fs::remove_file(f.root.join("global.json")).unwrap();

    // No `dotnet` on the task's PATH.
    let empty = f.dir.path().join("empty-bin");
    fs::create_dir_all(&empty).unwrap();
    let mut config = ide.task_config(&build).unwrap().clone();
    config.env.push(EnvOverride {
        name: "PATH".into(),
        value: empty.to_string_lossy().into_owned(),
        secret: false,
    });
    ide.update_task(config).unwrap();
    // The program is looked up on the task's own PATH when the run starts
    // (since 013D), so the run fails before anything is started.
    let run = ide.run_task(&build).unwrap();
    wait(
        &mut ide,
        "the run to fail",
        Duration::from_secs(30),
        |ide| {
            ide.task_run(run)
                .is_some_and(|r| matches!(r.state, RunState::Failed(_)))
        },
    );
    let RunState::Failed(reason) = ide.task_run(run).unwrap().state else {
        unreachable!()
    };
    assert!(reason.contains("was not found on PATH"), "{reason}");
    assert!(!f.root.join("src/Shop.App/obj").exists());
}

fn poll_for(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(300);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn caret(ide: &mut Ide, doc: DocumentId, line: usize, column: usize) -> usize {
    let offset = ide
        .document(doc)
        .unwrap()
        .text
        .position_to_char(TextPosition::new(line, column));
    ide.set_selection(doc, Selection::caret(offset));
    offset
}

#[test]
#[ignore = "requires the .NET SDK, csharp-ls on PATH and nuget.org"]
fn csharp_ls_serves_the_solution() {
    serves_the_solution("csharp-ls");
}

/// ADR 0108 stage 1: the experimental alternative, held to the same
/// checks.
#[test]
#[ignore = "requires the .NET SDK, roslyn-language-server on PATH and nuget.org"]
fn roslyn_language_server_serves_the_solution() {
    serves_the_solution(ROSLYN);
}

/// The selected target framework and configuration reach the server
/// (P4-037): diagnostics are those of the chosen `#if` branch, another
/// framework needs no restart, and a configuration does.
#[test]
#[ignore = "requires the .NET SDK, roslyn-language-server on PATH and nuget.org"]
fn roslyn_language_server_follows_the_selected_framework_and_configuration() {
    use ide_core::semantics::ContextState;
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("multi");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("App.csproj"),
        "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFrameworks>net10.0;netstandard2.0</TargetFrameworks></PropertyGroup></Project>",
    )
    .unwrap();
    fs::write(
        root.join("A.cs"),
        "public class A\n{\n#if NET10_0\n    int Modern;\n#else\n    int Old;\n#endif\n#if RELEASE\n    int Shipped;\n#endif\n    int F() => Modern;\n    int G() => Old;\n    int H() => Shipped;\n}\n",
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    choose_server(&mut ide, ROSLYN);
    discover(&mut ide);
    let (restore, state) = run(&mut ide, "restore");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, restore));
    let project = "sorite.csharp/project#.";
    let doc = ide.open_file(&root.join("A.cs")).unwrap();
    // The names the compiler does not know, in order.
    let unknown = |ide: &Ide| -> Vec<String> {
        let mut found: Vec<String> = ide
            .document(doc)
            .unwrap()
            .diagnostics
            .iter()
            .filter(|d| d.message.contains("does not exist"))
            .filter_map(|d| d.message.split('\'').nth(1).map(str::to_owned))
            .collect();
        found.sort();
        found
    };
    // With nothing selected the server answers for the framework it loaded
    // first, which differs from start to start.
    poll_for(&mut ide, "the default's diagnostics", |ide| {
        let found = unknown(ide);
        found == ["Old", "Shipped"] || found == ["Modern", "Shipped"]
    });
    let spawned = ide.services_spawned();

    let select = |ide: &mut Ide, key: &str, value: &str| {
        ide.set_project_setting(project, key, Some(value)).unwrap();
    };
    select(&mut ide, "project.variant", "App net10.0");
    poll_for(&mut ide, "the selected framework's diagnostics", |ide| {
        unknown(ide) == ["Old", "Shipped"]
            && ide.semantic_context(project).states == [ContextState::Verified]
    });
    select(&mut ide, "project.variant", "App netstandard2.0");
    poll_for(&mut ide, "the other framework's diagnostics", |ide| {
        unknown(ide) == ["Modern", "Shipped"]
    });
    assert_eq!(ide.services_spawned(), spawned, "no restart");
    let context = ide.semantic_context(project);
    assert!(context.applied);
    assert_eq!(context.states, [ContextState::Verified], "{context:?}");

    select(&mut ide, "project.configuration", "Release");
    poll_for(&mut ide, "the configuration's diagnostics", |ide| {
        unknown(ide) == ["Modern"]
    });
    assert_eq!(ide.services_spawned(), spawned + 1);
    let context = ide.semantic_context(project);
    let state = |key: &str| {
        let at = context.selected.iter().position(|(k, _)| k == key).unwrap();
        context.states[at]
    };
    // The server has no request that reports the configuration.
    assert_eq!(state("project.configuration"), ContextState::Applied);
    assert_eq!(state("project.variant"), ContextState::Verified);
}

/// A project built for two target frameworks with a use in the `#if` code of
/// each: the uses `server` finds of `Both`, what Sorite says about them, and
/// what the review of a rename says.
fn uses_across_frameworks(server: &str) -> (usize, Vec<String>, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("multi");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("Lib.csproj"),
        "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFrameworks>net10.0;netstandard2.0</TargetFrameworks></PropertyGroup></Project>",
    )
    .unwrap();
    let text = "public static class A\n{\n    public static int Both() => 1;\n    public static int Use()\n    {\n        int sum = Both();\n#if NET10_0\n        sum += Both();\n#else\n        sum += Both();\n#endif\n        return sum;\n    }\n}\n";
    fs::write(root.join("A.cs"), text).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    choose_server(&mut ide, server);
    discover(&mut ide);
    let (restore, state) = run(&mut ide, "restore");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, restore));
    let doc = ide.open_file(&root.join("A.cs")).unwrap();
    caret(&mut ide, doc, 2, 23);
    // Asked again while the server reads the project.
    poll_for(&mut ide, "the uses", |ide| {
        let _ = ide.find_references(doc);
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.locations().is_some_and(|l| {
            l.items.len() >= 3 && !l.partial.iter().any(|p| p.contains("ask again"))
        })
    });
    let found = ide.locations().unwrap();
    let (count, said) = (found.items.len(), found.partial.clone());
    let mut review = None;
    poll_for(&mut ide, "the rename", |ide| {
        caret(ide, doc, 2, 23);
        if ide.prepare_rename(doc).is_err() {
            return false;
        }
        let until = Instant::now() + Duration::from_secs(10);
        while ide.rename_target().is_none() && Instant::now() < until {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        if ide.rename("Each").is_err() {
            return false;
        }
        while review.is_none() && Instant::now() < until {
            review = ide.poll(Instant::now()).into_iter().find_map(|e| match e {
                IdeEvent::Review(p) => Some(p.explanation.clone()),
                _ => None,
            });
            std::thread::sleep(Duration::from_millis(50));
        }
        review.is_some()
    });
    (count, said, review.unwrap())
}

/// csharp-ls answers for one target framework. If this fails because it has
/// learnt the others, `leaves_out` of its provider has to go (P4E-072).
#[test]
#[ignore = "requires the .NET SDK, csharp-ls on PATH and nuget.org"]
fn csharp_ls_leaves_out_other_frameworks_and_sorite_says_so() {
    let (count, said, review) = uses_across_frameworks("csharp-ls");
    assert_eq!(count, 3, "one of the four is in the other framework's code");
    assert!(
        said.iter()
            .any(|s| s.contains("net10.0, netstandard2.0") && s.contains("missing")),
        "{said:?}"
    );
    assert!(review.contains("keep the old name"), "{review}");
}

#[test]
#[ignore = "requires the .NET SDK, roslyn-language-server on PATH and nuget.org"]
fn roslyn_language_server_finds_the_uses_of_every_framework() {
    let (count, said, review) = uses_across_frameworks(ROSLYN);
    assert_eq!((count, said), (4, Vec::new()));
    assert!(!review.contains("keep the old name"), "{review}");
}

const ROSLYN: &str = "roslyn-language-server";

/// Use `server` for C#: the default, or the experiment turned on.
fn choose_server(ide: &mut Ide, server: &str) {
    if server == ROSLYN {
        ide.set_experimental_server("sorite.csharp/roslyn", true)
            .unwrap();
    }
}

fn serves_the_solution(server: &str) {
    let f = fixture(true);
    f.write(
        "src/Shop.App/Program.cs",
        "using Shop.Core;\n\nvar total = Pricing.WithVat(10m);\nint wrong = \"text\";\nPricing.\nSystem.Console.WriteLine(total);\n",
    );
    f.write(
        "src/Shop.Core/Discounts.cs",
        "namespace Shop.Core;\n\npublic interface IDiscount { }\n\npublic class Seasonal : IDiscount { }\n",
    );
    let mut ide = ide(&f, true);
    choose_server(&mut ide, server);
    discover(&mut ide);
    // The server loads restored projects.
    let (restore, state) = run(&mut ide, "restore");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, restore));

    let program = ide
        .open_file(&f.root.join("src/Shop.App/Program.cs"))
        .unwrap();
    let pricing = ide
        .open_file(&f.root.join("src/Shop.Core/Pricing.cs"))
        .unwrap();
    poll_for(&mut ide, "the server", |ide| {
        if let SemanticStatus::Service {
            state: ServiceState::Failed { message },
            ..
        } = ide.language_status(program).semantic
        {
            panic!("{server} failed to start: {message}");
        }
        [program, pricing].iter().all(|d| {
            matches!(
                ide.language_status(*d).semantic,
                SemanticStatus::Service {
                    state: ServiceState::Running,
                    ..
                }
            )
        })
    });
    assert_eq!(ide.service_root_of(program), Some(f.root.as_path()));
    assert_eq!(ide.services_spawned(), 1, "one server for the solution");
    assert_eq!(ide.service_statuses()[0].key.server_id, server);

    poll_for(&mut ide, "diagnostics", |ide| {
        let doc = ide.document(program).unwrap();
        doc.diagnostics
            .iter()
            .any(|d| doc.text.char_to_position(d.range.start).line == 3)
    });

    let at = caret(&mut ide, program, 2, 22);
    poll_for(&mut ide, "hover", |ide| {
        let _ = ide.request_hover(program, at);
        for _ in 0..20 {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.hover().is_some_and(|h| h.text.contains("Adds 20% VAT"))
    });

    caret(&mut ide, program, 4, 8);
    poll_for(&mut ide, "completion", |ide| {
        let _ = ide.request_completion(program, CompletionTrigger::Invoked);
        for _ in 0..20 {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.completion()
            .is_some_and(|c| c.entries.iter().any(|e| e.label.starts_with("WithVat")))
    });
    ide.completion_close();

    caret(&mut ide, program, 2, 22);
    poll_for(&mut ide, "definition", |ide| {
        let _ = ide.goto_definition(program);
        let mut navigated = None;
        for _ in 0..40 {
            for event in ide.poll(Instant::now()) {
                if let IdeEvent::Navigate(doc) = event {
                    navigated = Some(doc);
                }
            }
            if navigated.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        navigated == Some(pricing)
            && ide
                .caret_display(pricing)
                .is_some_and(|(line, _)| line == 6)
    });

    // P4-011: usages in three projects, from the one solution server,
    // grouped by project; warm latency recorded (advisory).
    caret(&mut ide, pricing, 5, 28);
    let mut timings = Vec::new();
    for round in 0..21 {
        let started = Instant::now();
        ide.find_references(pricing).unwrap();
        // A tight loop: the latency is not rounded to a poll interval.
        let deadline = Instant::now() + Duration::from_secs(60);
        while !ide
            .locations()
            .is_some_and(|l| l.searching == 0 && l.items.len() >= 3)
        {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for references"
            );
            ide.poll(Instant::now());
            ide.wait_for_background(Duration::from_millis(1));
        }
        if round > 0 {
            timings.push(started.elapsed());
        }
        if round < 20 {
            ide.close_locations();
        }
    }
    let list = ide.locations().unwrap().clone();
    let mut projects: Vec<&str> = list
        .items
        .iter()
        .filter_map(|i| i.project.as_deref())
        .collect();
    projects.sort();
    projects.dedup();
    assert_eq!(
        projects,
        ["Shop.App", "Shop.Core", "Shop.Tests"],
        "{list:?}"
    );
    assert!(list.title.ends_with("in 3 projects"), "{}", list.title);
    timings.sort();
    eprintln!(
        "P4-011 find references ({server}, warm, 3 projects): p50 {:?} p95 {:?} over {} runs",
        timings[timings.len() / 2],
        timings[timings.len() * 95 / 100],
        timings.len()
    );

    // P4-012: callers of WithVat as a tree, from the server.
    use ide_core::semantics::{Hierarchy, TreeStatus};
    let settled = |ide: &Ide| {
        ide.hierarchy()
            .is_some_and(|t| t.status != TreeStatus::Preparing && t.loading() == 0)
    };
    caret(&mut ide, pricing, 5, 28);
    ide.open_hierarchy(pricing, Hierarchy::IncomingCalls)
        .unwrap();
    poll_for(&mut ide, "the call hierarchy", |ide| settled(ide));
    let tree = ide.hierarchy().unwrap().clone();
    assert_eq!(tree.status, TreeStatus::Ready, "{tree:?}");
    assert!(tree.nodes[0].name.contains("WithVat"), "{tree:?}");
    let callers: Vec<&str> = tree
        .children(0)
        .iter()
        .map(|&i| tree.nodes[i].name.as_str())
        .collect();
    assert!(
        callers.iter().any(|c| c.contains("AddsVat()")),
        "{callers:?}"
    );
    assert_eq!(callers.len(), 2, "{callers:?}");
    // The test's callers: asked when expanded.
    let adds = tree.children(0)[callers
        .iter()
        .position(|c| c.contains("AddsVat()"))
        .unwrap()];
    ide.expand_hierarchy_node(adds).unwrap();
    poll_for(&mut ide, "the test's callers", |ide| settled(ide));
    eprintln!(
        "P4-012 {server}: AddsVat callers {:?}",
        ide.hierarchy().unwrap().nodes[adds].children
    );

    // Types: the interface's implementation, and back.
    let discounts = ide
        .open_file(&f.root.join("src/Shop.Core/Discounts.cs"))
        .unwrap();
    caret(&mut ide, discounts, 2, 20);
    poll_for(&mut ide, "the type hierarchy", |ide| {
        let _ = ide.open_hierarchy(discounts, Hierarchy::Subtypes);
        for _ in 0..40 {
            ide.poll(Instant::now());
            if settled(ide) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        ide.hierarchy().is_some_and(|t| {
            t.children(0)
                .iter()
                .any(|&i| t.nodes[i].name.contains("Seasonal"))
        })
    });
    ide.reverse_hierarchy().unwrap();
    poll_for(&mut ide, "supertypes", |ide| settled(ide));
    eprintln!(
        "P4-012 {server} supertypes: {:?}",
        ide.hierarchy()
            .map(|t| t.nodes.iter().map(|n| n.name.clone()).collect::<Vec<_>>())
    );

    // Source to test by name: Pricing.cs -> PricingTests.cs.
    ide.go_to_test_or_source(pricing).unwrap();
    let tests = f.root.join("tests/Shop.Tests/PricingTests.cs");
    poll_for(&mut ide, "the tests file", |ide| {
        for event in ide.poll(Instant::now()) {
            if let IdeEvent::Notice(n) = event {
                eprintln!("notice: {n:?}");
            }
        }
        ide.documents().any(|d| d.path == tests)
            || ide
                .locations()
                .is_some_and(|l| l.items.iter().any(|i| i.path == tests))
    });
    eprintln!(
        "P4-012 {server} go to test: {:?}",
        ide.locations()
            .map(|l| (&l.title, l.items.len(), &l.partial))
    );
}

/// The folder of the installation the `dotnet` on PATH belongs to, links
/// followed (`/usr/bin/dotnet` -> `/usr/lib/dotnet`).
#[cfg(unix)]
fn real_dotnet_root() -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("dotnet"))
        .find(|candidate| candidate.is_file())
        .and_then(|found| fs::canonicalize(found).ok())
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
}

/// The SDK feature band of the `dotnet` on PATH (`10.0.115` -> 10).
#[cfg(unix)]
fn installed_major() -> u32 {
    let out = std::process::Command::new("dotnet")
        .arg("--version")
        .current_dir(std::env::temp_dir())
        .output()
        .expect("dotnet on PATH");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .split('.')
        .next()
        .and_then(|m| m.parse().ok())
        .expect("a version")
}

/// A home with a newer SDK under `~/.dotnet` whose `dotnet` is not on
/// `PATH` and does not work, as a half-removed `dotnet-install` leaves it.
#[cfg(unix)]
fn home_with_stray_dotnet(dir: &std::path::Path, major: u32) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let home = dir.join("home");
    let root = home.join(".dotnet");
    fs::create_dir_all(root.join(format!("sdk/{major}.0.998"))).unwrap();
    fs::create_dir_all(root.join(format!("shared/Microsoft.NETCore.App/{major}.0.98"))).unwrap();
    fs::write(
        root.join("dotnet"),
        "#!/bin/sh\necho stray dotnet >&2\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(root.join("dotnet"), fs::Permissions::from_mode(0o755)).unwrap();
    home
}

#[cfg(unix)]
fn ide_with_home(f: &Fixture, home: &std::path::Path) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    let mut env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    env.insert("HOME".into(), home.display().to_string());
    // The real installation stays findable as it is for its owner: hosted
    // macOS runners keep it in the real `~/.dotnet` (behind the
    // `/usr/local/bin/dotnet` link), which the stand-in home hides. Name
    // it the way an installer does, through DOTNET_ROOT.
    match real_dotnet_root() {
        Some(root) => env.insert("DOTNET_ROOT".into(), root.display().to_string()),
        None => env.remove("DOTNET_ROOT"),
    };
    options.toolchain_host = Some(ide_toolchains::Host::new(
        ide_toolchains::Os::current(),
        ide_toolchains::Arch::current(),
        Some(home.to_path_buf()),
        env,
    ));
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide
}

#[cfg(unix)]
fn toolchains_settled(ide: &mut Ide) -> ide_core::project_requirements::RequirementsView {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
        let view = ide.project_toolchains();
        if !view.reading && !view.projects.is_empty() {
            return view;
        }
        assert!(
            Instant::now() < deadline,
            "toolchains never settled: {view:#?}"
        );
    }
}

/// Regression (Ubuntu 26.04 under WSL, multi-solution monorepo): the SDK
/// Sorite reports is the one the `dotnet` on PATH uses in each folder,
/// following nested `global.json` files; a nested pin that cannot be met
/// shows the host's own reason; a newer SDK under another `dotnet` is
/// reported, never chosen.
#[cfg(unix)]
#[test]
#[ignore = "requires the .NET SDK on PATH"]
fn nested_global_json_is_resolved_by_the_dotnet_that_runs() {
    let major = installed_major();
    let f = fixture(true);
    f.write(
        "global.json",
        &format!("{{ \"sdk\": {{ \"version\": \"{major}.0.100\", \"rollForward\": \"latestFeature\" }} }}\n"),
    );
    // A second solution with its own pin, which this machine cannot meet.
    f.write(
        "legacy/global.json",
        &format!("{{ \"sdk\": {{ \"version\": \"{major}.0.999\", \"rollForward\": \"latestPatch\" }} }}\n"),
    );
    f.write(
        "legacy/Legacy.slnx",
        "<Solution>\n  <Project Path=\"Old/Old.csproj\" />\n</Solution>\n",
    );
    f.write(
        "legacy/Old/Old.csproj",
        "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><OutputType>Exe</OutputType></PropertyGroup></Project>\n",
    );
    f.write("legacy/Old/Program.cs", "System.Console.WriteLine(1);\n");
    let home = home_with_stray_dotnet(f.dir.path(), major);
    let mut ide = ide_with_home(&f, &home);
    discover(&mut ide);
    let view = toolchains_settled(&mut ide);

    let expected = std::process::Command::new("dotnet")
        .arg("--version")
        .current_dir(&f.root)
        .output()
        .unwrap();
    let expected = String::from_utf8_lossy(&expected.stdout).trim().to_owned();
    let sdk_of = |root: &std::path::Path| {
        view.projects
            .iter()
            .find(|p| p.root == root)
            .unwrap_or_else(|| panic!("no project at {}: {view:#?}", root.display()))
            .resolutions
            .iter()
            .find(|r| r.requirement.tool == "dotnet-sdk")
            .unwrap()
            .clone()
    };
    let main = sdk_of(&f.root);
    assert_eq!(
        main.chosen().and_then(|c| c.version.as_deref()),
        Some(expected.as_str()),
        "{main:#?}"
    );
    assert!(
        main.explanation.contains("Confirmed"),
        "{}",
        main.explanation
    );
    assert!(
        main.problems
            .iter()
            .any(|p| p.contains(&format!("{major}.0.998")) && p.contains("is not used")),
        "{:?}",
        main.problems
    );

    let legacy = sdk_of(&f.root.join("legacy"));
    assert!(legacy.chosen().is_none(), "{legacy:#?}");
    assert!(
        legacy
            .problems
            .iter()
            .any(|p| p.contains(&format!("{major}.0.999")) && p.contains("global.json")),
        "the host's own reason: {:?}",
        legacy.problems
    );
}

/// Regression: tasks run the `dotnet` on PATH, not one beside a newer SDK
/// somewhere else (which here fails on purpose).
#[cfg(unix)]
#[test]
#[ignore = "requires the .NET SDK on PATH"]
fn builds_use_the_dotnet_that_runs_in_a_terminal() {
    let major = installed_major();
    let f = fixture(true);
    // No test project: this needs no packages from nuget.org.
    fs::remove_dir_all(f.root.join("tests")).unwrap();
    f.write("Shop.slnx", "<Solution>\n  <Project Path=\"src/Shop.Core/Shop.Core.csproj\" />\n  <Project Path=\"src/Shop.App/Shop.App.csproj\" />\n</Solution>\n");
    for p in [
        "src/Shop.Core/Shop.Core.csproj",
        "src/Shop.App/Shop.App.csproj",
    ] {
        let text = fs::read_to_string(f.root.join(p)).unwrap();
        f.write(p, &text.replace("net10.0", &format!("net{major}.0")));
    }
    let home = home_with_stray_dotnet(f.dir.path(), major);
    let mut ide = ide_with_home(&f, &home);
    discover(&mut ide);
    toolchains_settled(&mut ide);
    let (build, state) = run(&mut ide, "build");
    let out = output(&ide, build);
    assert!(succeeded(&state), "{state:?}\n{out}");
    assert!(!out.contains("stray dotnet"), "{out}");
}

/// The project targets of the folder's C# project, once discovery is Ready
/// (empty while it is not).
fn csharp_targets(ide: &Ide) -> Vec<ide_core::languages::provider::ProjectTarget> {
    match ide.projects() {
        ProjectsState::Ready(report) => report
            .projects
            .iter()
            .filter(|p| p.language.as_str() == "csharp")
            .flat_map(|p| p.targets.clone())
            .collect(),
        _ => Vec::new(),
    }
}

#[test]
#[ignore = "requires the .NET SDK on PATH and nuget.org"]
fn evaluation_resolves_conditions_and_testing_platform_tests_report_results() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lab");
    fs::create_dir_all(&root).unwrap();
    let f = Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        dir,
    };
    f.write(
        "Lab.slnx",
        "<Solution>\n  <Project Path=\"App/App.csproj\" />\n  <Project Path=\"Calc.Tests/Calc.Tests.csproj\" />\n</Solution>\n",
    );
    // A framework and output type that only MSBuild can tell.
    f.write(
        "Directory.Build.props",
        "<Project><PropertyGroup><LabFramework>net10.0</LabFramework></PropertyGroup></Project>\n",
    );
    f.write(
        "App/App.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup Condition="'$(LabFramework)' != ''"><TargetFramework>$(LabFramework)</TargetFramework><OutputType>Exe</OutputType></PropertyGroup>
</Project>
"#,
    );
    f.write("App/Program.cs", "System.Console.WriteLine(\"hi\");\n");
    // An MSTest.Sdk project: Microsoft.Testing.Platform, run as a program.
    f.write(
        "Calc.Tests/Calc.Tests.csproj",
        r#"<Project Sdk="MSTest.Sdk/4.0.2">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
</Project>
"#,
    );
    f.write(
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
        var difference = 5 - 2;
        Assert.AreEqual(4, difference);
    }
}
",
    );
    let mut ide = ide(&f, true);
    discover(&mut ide);
    let app = |ide: &Ide| {
        csharp_targets(ide)
            .into_iter()
            .find(|t| t.package.as_deref() == Some("App/App.csproj"))
    };
    let before = app(&ide).unwrap();
    assert!(before.frameworks.is_empty(), "{before:?}");
    assert_eq!(before.kind, TargetKind::Library);
    assert!(!before.unresolved.is_empty());

    let (eval, state) = run(&mut ide, "evaluate:App/App.csproj");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, eval));
    assert!(f.root.join("App/obj/sorite-evaluation-v1.json").is_file());
    // A successful restore-kind task rediscovers: the evaluated values.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !app(&ide).is_some_and(|t| t.frameworks == ["net10.0"]) {
        assert!(Instant::now() < deadline, "rediscovery: {:?}", app(&ide));
        // Discovery runs again on request once the task asked for it.
        ide.request_projects().unwrap();
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(20));
    }
    let after = app(&ide).unwrap();
    assert_eq!(after.kind, TargetKind::Binary);
    assert!(after.unresolved.is_empty(), "{:?}", after.unresolved);
    let ids: Vec<String> = ide.task_configs().iter().map(|c| c.id.0.clone()).collect();
    assert!(
        ids.iter().any(|id| id.ends_with("#run:App/App.csproj")),
        "{ids:?}"
    );
    assert!(
        !ids.iter().any(|id| id.contains("#evaluate:App")),
        "{ids:?}"
    );

    // `dotnet test` (VSTest mode) refuses the solution's MTP project: the
    // whole-solution task says so before running anything.
    let (_, state) = run(&mut ide, "test");
    assert!(
        matches!(&state, RunState::Failed(why) if why.contains("Calc.Tests/Calc.Tests.csproj")),
        "{state:?}"
    );

    let (tests, state) = run(&mut ide, "test:Calc.Tests/Calc.Tests.csproj");
    assert!(
        matches!(state, RunState::Exited { success: false, .. }),
        "{state:?}\n{}",
        output(&ide, tests)
    );
    let view = ide.task_run(tests).unwrap();
    let mut results: Vec<(String, TestOutcome)> = view
        .tests
        .iter()
        .map(|t| (t.result.name.clone(), t.result.outcome))
        .collect();
    results.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        results,
        [
            ("Calc.Tests.CalcTests.Adds".into(), TestOutcome::Passed),
            ("Calc.Tests.CalcTests.Subtracts".into(), TestOutcome::Failed),
        ],
        "{}",
        output(&ide, tests)
    );
    let failed = view
        .tests
        .iter()
        .find(|t| t.result.outcome == TestOutcome::Failed)
        .unwrap();
    assert_eq!(
        failed.location.as_deref(),
        Some(f.root.join("Calc.Tests/CalcTests.cs").as_path())
    );
}

/// Phase 3 022: decompiled C# of an inspected assembly, made by ILSpy's
/// `ilspycmd` (MIT; `dotnet tool install --global ilspycmd`) found
/// through the toolchain service and run on a private copy.
#[test]
#[ignore = "requires the .NET runtime and ilspycmd (a dotnet global tool)"]
fn ilspycmd_decompiles_an_inspected_assembly() {
    use ide_core::artifacts::{ArtifactView, DocumentView, Provenance};
    let f = fixture(true);
    let assembly = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/languages/dotnet/tests/fixtures/assembly/portable/Fix.dll");
    let dll = f.root.join("lib/Fix.dll");
    fs::create_dir_all(dll.parent().unwrap()).unwrap();
    fs::copy(&assembly, &dll).unwrap();
    let before = fs::read(&dll).unwrap();

    // Untrusted: nothing runs.
    let mut untrusted = ide(&f, false);
    let id = untrusted.inspect_artifact(&dll).unwrap();
    wait(
        &mut untrusted,
        "inspection",
        Duration::from_secs(20),
        |ide| {
            matches!(
                ide.artifact(id).map(|e| &e.view),
                Some(ArtifactView::Ready(_))
            )
        },
    );
    untrusted
        .open_artifact_document(id, "cs/Acme.Tools.Calculator")
        .unwrap();
    match untrusted
        .artifact(id)
        .and_then(|e| e.document("cs/Acme.Tools.Calculator"))
    {
        Some(DocumentView::Failed(why)) => assert!(why.contains("runs a program"), "{why}"),
        other => panic!("{other:?}"),
    }
    drop(untrusted);

    let mut ide = ide(&f, true);
    let id = ide.inspect_artifact(&dll).unwrap();
    wait(&mut ide, "inspection", Duration::from_secs(20), |ide| {
        matches!(
            ide.artifact(id).map(|e| &e.view),
            Some(ArtifactView::Ready(_))
        )
    });
    let key = "cs/Acme.Tools.Calculator";
    ide.open_artifact_document(id, key).unwrap();
    wait(&mut ide, "the decompiler", Duration::from_secs(60), |ide| {
        !matches!(
            ide.artifact(id).and_then(|e| e.document(key)),
            Some(DocumentView::Loading)
        )
    });
    let document = match ide.artifact(id).and_then(|e| e.document(key)) {
        Some(DocumentView::Ready(d)) => std::sync::Arc::clone(d),
        other => panic!("ilspycmd did not decompile: {other:?}"),
    };
    assert_eq!(document.provenance, Provenance::Decompiled);
    assert_eq!(document.language.as_deref(), Some("csharp"));
    for expected in [
        "class Calculator",
        "public int Add(int a, int b)",
        "DivideByZeroException",
        "class Nested",
    ] {
        assert!(
            document.text.contains(expected),
            "{expected} not in\n{}",
            document.text
        );
    }
    // Only the requested type.
    assert!(
        !document.text.contains("interface IShape"),
        "{}",
        document.text
    );
    // The artifact itself is never written.
    assert_eq!(fs::read(&dll).unwrap(), before);
}

#[test]
#[ignore = "requires dotnet and csharp-ls on PATH"]
fn symbol_search_answers_from_syntax_then_csharp_ls_replaces_it() {
    symbol_search_is_replaced_by("csharp-ls");
}

#[test]
#[ignore = "requires dotnet and roslyn-language-server on PATH"]
fn symbol_search_answers_from_syntax_then_roslyn_language_server_replaces_it() {
    symbol_search_is_replaced_by(ROSLYN);
}

fn symbol_search_is_replaced_by(server: &str) {
    use ide_core::symbols::{Confidence, SymbolScope};
    let f = fixture(false);
    let mut ide = ide(&f, true);
    choose_server(&mut ide, server);
    poll_for(&mut ide, "the symbol index", |ide| {
        ide.indexing_status().is_some() && ide.indexing_idle()
    });
    ide.request_symbols("WithVat", SymbolScope::All).unwrap();
    poll_for(&mut ide, "the index's answer", |ide| {
        ide.workspace_symbols().is_some_and(|s| !s.index_pending)
    });
    let s = ide.workspace_symbols().unwrap();
    let found = s
        .items
        .iter()
        .find(|i| i.name == "WithVat")
        .expect("WithVat from syntax");
    assert_eq!(found.confidence, Confidence::Approximate);
    discover(&mut ide);
    let (restore, state) = run(&mut ide, "restore");
    assert!(succeeded(&state), "{state:?}\n{}", output(&ide, restore));
    let doc = ide
        .open_file(&f.root.join("src/Shop.Core/Pricing.cs"))
        .unwrap();
    poll_for(&mut ide, "the server", |ide| {
        let status = ide.language_status(doc).semantic;
        // A start that fails (for example csharp-ls missing the start
        // limit) says why instead of waiting out the deadline.
        if let SemanticStatus::Service {
            state: ServiceState::Failed { message },
            ..
        } = &status
        {
            panic!("{server} did not start: {message}");
        }
        matches!(
            status,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    poll_for(&mut ide, "a derived answer", |ide| {
        let settled = ide
            .workspace_symbols()
            .is_some_and(|s| s.pending == 0 && !s.index_pending);
        if settled
            && ide.workspace_symbols().is_some_and(|s| {
                s.items
                    .iter()
                    .any(|i| i.name.contains("WithVat") && i.confidence == Confidence::Derived)
            })
        {
            return true;
        }
        if settled {
            std::thread::sleep(Duration::from_millis(500));
            ide.request_symbols("WithVat", SymbolScope::All).unwrap();
        }
        false
    });
    let s = ide.workspace_symbols().unwrap();
    let rows: Vec<_> = s
        .items
        .iter()
        // csharp-ls names it `decimal Pricing.WithVat(decimal net)`.
        .filter(|i| i.name.contains("WithVat") && i.path.ends_with("src/Shop.Core/Pricing.cs"))
        .collect();
    assert_eq!(rows.len(), 1, "one row: {rows:?}");
    assert_eq!(rows[0].confidence, Confidence::Derived);
}

/// P4-008: MSBuild evaluation of a multi-targeted solution with a
/// condition, central package management and `Directory.Build.props`.
/// Each target framework gets its own references and packages; nothing
/// runs while the folder is restricted, and evaluation writes nothing.
#[test]
#[ignore = "requires the .NET SDK on PATH"]
fn msbuild_evaluates_each_target_framework_only_when_trusted() {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("multi");
    let write = |rel: &str, text: &str| {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "Directory.Build.props",
        "<Project><PropertyGroup><DefineConstants>$(DefineConstants);FROM_PROPS</DefineConstants></PropertyGroup></Project>",
    );
    write(
        "Directory.Packages.props",
        r#"<Project>
  <PropertyGroup><ManagePackageVersionsCentrally>true</ManagePackageVersionsCentrally></PropertyGroup>
  <ItemGroup>
    <PackageVersion Include="Newtonsoft.Json" Version="13.0.3" />
    <PackageVersion Include="System.Memory" Version="4.5.5" />
  </ItemGroup>
</Project>"#,
    );
    write(
        "src/Lib/Lib.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFrameworks>net8.0;net10.0</TargetFrameworks></PropertyGroup>
  <ItemGroup><PackageReference Include="Newtonsoft.Json" /></ItemGroup>
  <ItemGroup Condition="'$(TargetFramework)' == 'net8.0'">
    <ProjectReference Include="..\Legacy\Legacy.csproj" />
    <PackageReference Include="System.Memory" />
  </ItemGroup>
</Project>"#,
    );
    write(
        "src/Legacy/Legacy.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net8.0</TargetFramework></PropertyGroup></Project>"#,
    );
    write(
        "Multi.slnx",
        r#"<Solution><Project Path="src/Lib/Lib.csproj" /><Project Path="src/Legacy/Legacy.csproj" /></Solution>"#,
    );
    let config = dir.path().join("config");
    let id = "sorite.csharp/project#.";
    let open = |trusted: bool| {
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
        ide.open_workspace(&root).unwrap();
        if trusted {
            ide.set_workspace_trust(true).unwrap();
        }
        discover(&mut ide);
        ide
    };

    let mut restricted = open(false);
    let model = restricted.project_model();
    assert_eq!(
        model.project(id).unwrap().origin(),
        &ide_core::languages::project_model::FactOrigin::Partial
    );
    assert!(restricted.evaluate_project(id).is_err());
    drop(restricted);

    let mut ide = open(true);
    ide.evaluate_project(id).unwrap();
    wait(
        &mut ide,
        "the evaluation",
        Duration::from_secs(180),
        |ide| {
            !matches!(
                ide.project_evaluation(id),
                ide_core::project_model::EvaluationStatus::Running { .. }
            )
        },
    );
    assert!(
        matches!(
            ide.project_evaluation(id),
            ide_core::project_model::EvaluationStatus::Ready { .. }
        ),
        "{:?}",
        ide.project_evaluation(id)
    );
    let model = ide.project_model();
    let facts = model.project(id).unwrap().facts();
    assert!(facts.unresolved.is_empty(), "{:?}", facts.unresolved);
    let variant = |name: &str| {
        facts
            .variants
            .iter()
            .find(|v| v.name == name)
            .unwrap_or_else(|| panic!("{name} in {:?}", facts.variants))
    };
    let lib8 = variant("Lib net8.0");
    let lib10 = variant("Lib net10.0");
    assert_eq!(lib8.references, [root.join("src/Legacy/Legacy.csproj")]);
    assert!(lib10.references.is_empty());
    assert_eq!(
        lib8.packages,
        ["Newtonsoft.Json@13.0.3", "System.Memory@4.5.5"]
    );
    assert_eq!(lib10.packages, ["Newtonsoft.Json@13.0.3"]);
    assert!(lib8.defines.iter().any(|d| d == "FROM_PROPS"));
    assert_eq!(facts.meta("dotnet.central-packages"), Some("true"));
    // Evaluation only: no restore or build output appeared.
    for project in ["src/Lib", "src/Legacy"] {
        assert!(
            !root.join(project).join("obj").exists(),
            "{project}/obj written"
        );
        assert!(
            !root.join(project).join("bin").exists(),
            "{project}/bin written"
        );
    }
}

/// Workspace analysis builds each project with MSBuild, which runs the
/// compiler and Roslyn analysers: their findings arrive with the rule
/// code, are confirmed, and follow the inspection settings (P4-016).
#[test]
#[ignore = "requires the .NET SDK on PATH"]
fn workspace_analysis_builds_with_the_roslyn_rule_codes() {
    use ide_core::documents::Severity;
    use ide_core::inspections::Level;
    use ide_core::workspace_analysis::{AnalysisScope, UnitState};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lib");
    fs::create_dir_all(&root).unwrap();
    let f = Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        dir,
    };
    f.write("Lib.csproj", CORE);
    f.write(
        "Lib.cs",
        "namespace Lib;\n\npublic static class Calc\n{\n    public static int Zero()\n    {\n        int unused;\n        return 0;\n    }\n}\n",
    );
    let mut ide = ide(&f, true);
    discover(&mut ide);
    assert_eq!(ide.start_workspace_analysis(AnalysisScope::All).unwrap(), 1);
    wait(&mut ide, "the analysis", Duration::from_secs(300), |ide| {
        !ide.workspace_analysis_running()
    });
    let status = ide.workspace_analysis_status();
    assert!(
        matches!(status[0].state, UnitState::Done { success: true, .. }),
        "{status:?}"
    );
    let page = ide.workspace_analysis_page(None, 0, 100);
    let unused = page
        .findings
        .iter()
        .find(|x| x.code.as_deref() == Some("CS0168"))
        .unwrap_or_else(|| panic!("{page:?}"));
    assert_eq!(unused.severity, Severity::Warning);
    assert_eq!(unused.line, 7);
    assert_eq!(
        unused.certainty,
        Some(ide_core::languages::inspections::Certainty::Confirmed)
    );
    assert_eq!(
        unused.path.as_deref(),
        Some(f.root.join("Lib.cs").as_path())
    );
    ide.set_inspection_level("CS0168", Some(Level::Error))
        .unwrap();
    let page = ide.workspace_analysis_page(None, 0, 100);
    assert!(
        page.findings
            .iter()
            .any(|x| x.code.as_deref() == Some("CS0168") && x.severity == Severity::Error)
    );
}
