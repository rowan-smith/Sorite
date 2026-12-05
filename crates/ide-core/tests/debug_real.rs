//! Real debug adapters through the core: lldb-dap for a Cargo-built
//! executable, debugpy for a Python file, netcoredbg for a .NET assembly.
//! Each launches, stops at a breakpoint, inspects a local, steps, resumes
//! to the end and leaves no process behind.
//!
//! Opt-in (`cargo test -p ide-core --test debug_real -- --ignored`); each
//! test needs its adapter installed by the user (CI's real-toolchains job
//! installs them):
//! - Rust: `cargo` and `lldb-dap` (or `lldb-dap-<version>`) on PATH;
//! - Python: `python3` with debugpy importable;
//! - .NET: the .NET SDK and `netcoredbg` on PATH, and nuget.org.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::debug::{Children, SessionState, SourceMatch};
use ide_core::languages::provider::OutputStream;
use ide_core::tasks::{RunId, RunState, TaskId};
use ide_core::{Ide, IdeOptions, ProjectsState};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("project");
    for (rel, text) in files {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    let mut f = Fixture {
        _dir: dir,
        root,
        ide,
    };
    wait(&mut f.ide, "discovery", Duration::from_secs(30), |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    f
}

fn wait(ide: &mut Ide, what: &str, limit: Duration, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + limit;
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        if let Some(SessionState::Failed(message)) = ide.debug_session().map(|s| s.state().clone())
        {
            panic!("debugging failed while waiting for {what}: {message}");
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: at {:?}, {:?}",
            ide.debug_position(),
            ide.debug_session().map(|s| (
                s.state().clone(),
                s.console().map(|l| l.text.clone()).collect::<Vec<_>>()
            ))
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn run_task(ide: &mut Ide, suffix: &str) -> RunId {
    let id: TaskId = ide
        .task_configs()
        .iter()
        .map(|c| c.id.clone())
        .find(|id| id.0.ends_with(&format!("#{suffix}")))
        .unwrap_or_else(|| panic!("no task {suffix}"));
    let run = ide.run_task(&id).unwrap();
    wait(ide, suffix, Duration::from_secs(600), |ide| {
        !ide.task_run(run).unwrap().state.is_active()
    });
    let state = ide.task_run(run).unwrap().state;
    assert!(
        matches!(state, RunState::Exited { success: true, .. }),
        "{state:?}\n{}\n{}",
        ide.task_output(run, OutputStream::Stdout).unwrap(),
        ide.task_output(run, OutputStream::Stderr).unwrap()
    );
    run
}

fn paused_at(ide: &Ide, path: &Path, line: u32) -> bool {
    ide.debug_position() == Some((path, line))
        && ide
            .debug_session()
            .is_some_and(|s| *s.state() == SessionState::Stopped && !s.scopes().is_empty())
}

/// Expand the first scope and find a variable's value.
fn local(ide: &mut Ide, name: &str) -> String {
    let reference = ide.debug_session().unwrap().scopes()[0].reference;
    ide.debug_expand(reference).unwrap();
    wait(ide, "locals", Duration::from_secs(60), |ide| {
        matches!(
            ide.debug_session().unwrap().children(reference),
            Some(Children::Loaded { .. })
        )
    });
    let Some(Children::Loaded { items, .. }) = ide.debug_session().unwrap().children(reference)
    else {
        unreachable!()
    };
    items
        .iter()
        .find(|v| v.name == name)
        .map(|v| v.value.clone())
        .unwrap_or_else(|| panic!("no {name} in {items:?}"))
}

fn gone(pid: u32) -> bool {
    if !cfg!(target_os = "linux") {
        return true;
    }
    fs::read_to_string(format!("/proc/{pid}/status")).map_or(true, |s| s.contains("zombie"))
}

/// Step once, resume to the end, and check nothing is left running.
fn step_resume_and_end(ide: &mut Ide, path: &Path, from: u32, to: u32) {
    ide.debug_step_over().unwrap();
    wait(ide, "the step", Duration::from_secs(60), |ide| {
        paused_at(ide, path, to)
    });
    assert!(from != to);
    let session = ide.debug_session().unwrap();
    let pids: Vec<u32> = std::iter::once(session.adapter_pid())
        .chain(session.debuggee_pid())
        .collect();
    // Remove breakpoints so the program runs to its end.
    for (file, lines) in ide.breakpoints().clone() {
        for line in lines {
            ide.toggle_breakpoint(&file, line).unwrap();
        }
    }
    ide.debug_continue().unwrap();
    wait(ide, "the end", Duration::from_secs(60), |ide| {
        ide.debug_session().is_some_and(|s| !s.state().is_live())
    });
    assert_eq!(
        *ide.debug_session().unwrap().state(),
        SessionState::Ended,
        "console: {:?}",
        ide.debug_session().unwrap().console().collect::<Vec<_>>()
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !pids.iter().all(|p| gone(*p)) && Instant::now() < deadline {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(pids.iter().all(|p| gone(*p)), "left running: {pids:?}");
}

const PYTHON_MAIN: &str = "def total(items):
    result = 0
    for item in items:
        result += item
    return result


value = total([1, 2, 3])
print(f\"value={value}\")
";

#[test]
#[ignore = "requires python3 with debugpy"]
fn debugpy_stops_inspects_steps_and_ends() {
    let mut f = fixture(&[
        (
            "pyproject.toml",
            "[project]\nname = \"calc\"\nversion = \"1.0\"\n",
        ),
        ("main.py", PYTHON_MAIN),
    ]);
    let main = f.root.join("main.py");
    f.ide.toggle_breakpoint(&main, 5).unwrap();
    f.ide
        .debug_program("axiom.python/project#.", &main)
        .unwrap();
    wait(
        &mut f.ide,
        "the breakpoint",
        Duration::from_secs(60),
        |ide| paused_at(ide, &main, 5),
    );
    assert!(f.ide.breakpoint_status(&main, 5).unwrap().verified);
    assert_eq!(local(&mut f.ide, "result"), "6");
    wait(&mut f.ide, "evidence", Duration::from_secs(10), |ide| {
        ide.debug_source_match(&main) != SourceMatch::Unknown
    });
    assert_eq!(f.ide.debug_source_match(&main), SourceMatch::Verified);
    let watch = f.ide.debug_add_watch("result * 2").unwrap();
    f.ide.debug_evaluate_watch(watch).unwrap();
    wait(&mut f.ide, "the watch", Duration::from_secs(30), |ide| {
        matches!(&ide.debug_session().unwrap().watches()[0].result,
            ide_core::debug::WatchResult::Value { value, .. } if value == "12")
    });
    // Stepping over `return` lands back in the caller.
    step_resume_and_end(&mut f.ide, &main, 5, 8);
    assert!(
        f.ide
            .debug_session()
            .unwrap()
            .console()
            .any(|l| l.text.contains("value=6")),
        "{:?}",
        f.ide.debug_session().unwrap().console().collect::<Vec<_>>()
    );
}

const RUST_MAIN: &str = "fn total(items: &[i32]) -> i32 {
    let mut result = 0;
    for item in items {
        result += item;
    }
    result
}

fn main() {
    let value = total(&[1, 2, 3]);
    println!(\"value={value}\");
}
";

#[test]
#[ignore = "requires cargo and lldb-dap"]
fn lldb_dap_stops_inspects_steps_and_ends() {
    let mut f = fixture(&[
        (
            "Cargo.toml",
            "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("src/main.rs", RUST_MAIN),
    ]);
    let build = run_task(&mut f.ide, "build");
    let main = f.root.join("src/main.rs");
    f.ide.toggle_breakpoint(&main, 6).unwrap();
    f.ide.debug_artifact(build, "calc").unwrap();
    wait(
        &mut f.ide,
        "the breakpoint",
        Duration::from_secs(60),
        |ide| paused_at(ide, &main, 6),
    );
    assert!(f.ide.breakpoint_status(&main, 6).unwrap().verified);
    assert_eq!(local(&mut f.ide, "result"), "6");
    wait(&mut f.ide, "evidence", Duration::from_secs(10), |ide| {
        ide.debug_source_match(&main) != SourceMatch::Unknown
    });
    assert_eq!(f.ide.debug_source_match(&main), SourceMatch::Verified);
    step_resume_and_end(&mut f.ide, &main, 6, 7);
}

const CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework></PropertyGroup>
</Project>
"#;

const PROGRAM_CS: &str = "static int Total(int[] items)
{
    var result = 0;
    foreach (var item in items) result += item;
    return result;
}

var value = Total(new[] { 1, 2, 3 });
System.Console.WriteLine($\"value={value}\");
";

#[test]
#[ignore = "requires the .NET SDK, netcoredbg and nuget.org"]
fn netcoredbg_stops_inspects_steps_and_ends() {
    let mut f = fixture(&[("Calc.csproj", CSPROJ), ("Program.cs", PROGRAM_CS)]);
    let build = run_task(&mut f.ide, "build");
    let program = f.root.join("Program.cs");
    f.ide.toggle_breakpoint(&program, 5).unwrap();
    f.ide.debug_artifact(build, "Calc").unwrap();
    wait(
        &mut f.ide,
        "the breakpoint",
        Duration::from_secs(120),
        |ide| paused_at(ide, &program, 5),
    );
    assert!(f.ide.breakpoint_status(&program, 5).unwrap().verified);
    assert_eq!(local(&mut f.ide, "result"), "6");
    step_resume_and_end(&mut f.ide, &program, 5, 6);
}
