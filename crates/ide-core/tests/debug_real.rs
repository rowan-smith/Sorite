//! Real debug adapters through the core: lldb-dap for a Cargo-built
//! executable and for a CMake-built C++ executable, debugpy for a Python
//! file, netcoredbg for a .NET assembly.
//! Each launches, stops at a breakpoint, inspects a local, steps, resumes
//! to the end and leaves no process behind.
//!
//! Opt-in (`cargo test -p ide-core --test debug_real -- --ignored`); each
//! test needs its adapter installed by the user (CI's real-toolchains job
//! installs them):
//! - Rust: `cargo` and `lldb-dap` (or `lldb-dap-<version>`) on PATH;
//! - C++: a C++ compiler, CMake and `lldb-dap`;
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
    ide_core::containment::use_test_supervisor();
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
        .debug_program("sorite.python/project#.", &main)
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

const PYTHON_TASKS: &str = "\
import asyncio

async def fetch(number):
    if number == 2:
        found = number
    await asyncio.sleep(30)

async def main():
    jobs = [asyncio.create_task(fetch(n), name=f'fetch {n}') for n in range(3)]
    await asyncio.gather(*jobs)

asyncio.run(main())
";

/// P4-037: asyncio's own list of its tasks, where each is suspended and
/// which wait for which, read by one expression the person asks for.
#[test]
#[ignore = "requires python3 with debugpy"]
fn debugpy_lists_the_asyncio_tasks_when_asked() {
    let mut f = fixture(&[
        (
            "pyproject.toml",
            "[project]\nname = \"calc\"\nversion = \"1.0\"\n",
        ),
        ("main.py", PYTHON_TASKS),
    ]);
    let main = f.root.join("main.py");
    f.ide.toggle_breakpoint(&main, 5).unwrap();
    f.ide
        .debug_program("sorite.python/project#.", &main)
        .unwrap();
    wait(
        &mut f.ide,
        "the breakpoint",
        Duration::from_secs(60),
        |ide| paused_at(ide, &main, 5) && ide.debug_session().unwrap().selected_frame().is_some(),
    );
    assert_eq!(f.ide.debug_tasks(), None);
    f.ide.debug_request_tasks().unwrap();
    wait(&mut f.ide, "the tasks", Duration::from_secs(30), |ide| {
        ide.debug_tasks() != Some(Ok(None))
    });
    let tasks = f.ide.debug_tasks().unwrap().unwrap().unwrap().tasks;
    let of = |name: &str| tasks.iter().position(|t| t.name == name).unwrap();
    let waiting = &tasks[of("fetch 0")];
    assert_eq!(waiting.chain[0].function, "fetch");
    assert_eq!(waiting.chain[0].file.as_deref(), Some(main.as_path()));
    assert_eq!(waiting.chain[0].line, 6);
    assert!(tasks[of("fetch 2")].current, "{tasks:?}");
    // The task of `main` waits for the three it gathered.
    let gatherer = tasks.iter().find(|t| t.chain[0].function == "main");
    let mut names: Vec<&str> = (gatherer.unwrap().waits_for.iter())
        .map(|i| tasks[*i].name.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["fetch 0", "fetch 1", "fetch 2"]);
    // Reading them left the program where it was.
    assert!(paused_at(&f.ide, &main, 5));
    f.ide.debug_stop();
}

const CPP_WAITS: &str = "\
#include <condition_variable>
#include <cstdlib>
#include <future>
#include <mutex>
#include <thread>
std::mutex held, other;
std::condition_variable ready;
std::promise<int> promise;
int main() {
    held.lock();
    std::thread sleeper([] { std::this_thread::sleep_for(std::chrono::seconds(600)); });
    std::thread locker([] { held.lock(); });
    std::thread waiter([] { std::unique_lock<std::mutex> l(other); ready.wait(l); });
    std::thread joiner([&] { sleeper.join(); });
    std::this_thread::sleep_for(std::chrono::seconds(1));
    std::_Exit(0);
}
";

/// P4-037: the functions a real native debugger names on the call stacks of
/// blocked threads say what they wait for.
#[test]
#[ignore = "requires a C++ compiler, CMake and lldb-dap"]
fn lldb_dap_call_stacks_say_what_blocked_threads_wait_for() {
    use ide_core::languages::concurrency::Wait;
    let mut f = fixture(&[
        (
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.21)\nproject(waits CXX)\nfind_package(Threads REQUIRED)\nset(CMAKE_CXX_STANDARD 17)\nadd_executable(waits main.cpp)\ntarget_link_libraries(waits Threads::Threads)\n",
        ),
        ("main.cpp", CPP_WAITS),
    ]);
    run_task(&mut f.ide, "cmake:configure:Debug");
    let build = run_task(&mut f.ide, "cmake:build:Debug");
    let main = f.root.join("main.cpp");
    f.ide.toggle_breakpoint(&main, 16).unwrap();
    f.ide.debug_artifact(build, "waits").unwrap();
    wait(
        &mut f.ide,
        "the breakpoint",
        Duration::from_secs(60),
        |ide| paused_at(ide, &main, 16) && ide.debug_session().unwrap().threads().len() >= 5,
    );
    expect_waits(
        &mut f.ide,
        "main.cpp",
        &[Wait::Time, Wait::Lock, Wait::Condition, Wait::Thread],
    );
    f.ide.debug_stop();
}

/// Read every thread's call stack and check that each of `expected` is
/// what some thread waits for.
fn expect_waits(
    ide: &mut Ide,
    main_file: &str,
    expected: &[ide_core::languages::concurrency::Wait],
) {
    use ide_core::debug::StackState;
    use ide_core::languages::concurrency::{Wait, wait_of};
    let session = ide.debug_session().unwrap();
    let threads: Vec<i64> = session.threads().iter().map(|t| t.id).collect();
    for thread in &threads {
        ide.debug_request_thread_stack(*thread).unwrap();
    }
    wait(ide, "the call stacks", Duration::from_secs(30), |ide| {
        let s = ide.debug_session().unwrap();
        (threads.iter()).all(|t| s.thread_stack(*t) != Some(&StackState::Loading))
    });
    let rules = ide.debug_thread_waits();
    let session = ide.debug_session().unwrap();
    let mut names = Vec::new();
    let mut waits: Vec<Wait> = Vec::new();
    for thread in &threads {
        let Some(StackState::Loaded(frames)) = session.thread_stack(*thread) else {
            panic!("no call stack of {thread}");
        };
        names.push(frames.iter().map(|f| f.name.clone()).collect::<Vec<_>>());
        // As the window reads it (`debug_threads::place`): from the function
        // the program itself called inwards. The system's innermost ones are
        // shared by locks, channels and conditions.
        let own = |f: &ide_core::debug::Frame| {
            (f.path.as_deref()).is_some_and(|p| p.file_name() == Some(main_file.as_ref()))
        };
        let library = frames.iter().position(own).unwrap_or(frames.len());
        waits.extend((frames[..library].iter().rev()).find_map(|f| wait_of(&rules, &f.name)));
    }
    for wait in expected {
        assert!(waits.contains(wait), "{wait:?}: {names:#?}");
    }
}

const RUST_WAITS: &str = "\
use std::sync::{Arc, Condvar, Mutex, RwLock, mpsc};
use std::thread::{park, sleep, spawn};
use std::time::Duration;

fn main() {
    let held = Arc::new(Mutex::new(0));
    let _guard = held.lock().unwrap();
    let read = Arc::new(RwLock::new(0));
    let _writer = read.write().unwrap();
    let (_sender, inbox) = mpsc::channel::<i32>();
    let (again, reader) = (held.clone(), read.clone());
    spawn(move || drop(again.lock()));
    spawn(move || drop(reader.read()));
    spawn(move || drop(inbox.recv()));
    spawn(|| {
        let (other, ready) = (Mutex::new(0), Condvar::new());
        drop(ready.wait(other.lock().unwrap()));
    });
    spawn(park);
    let sleeper = spawn(|| sleep(Duration::from_secs(600)));
    spawn(|| sleeper.join());
    sleep(Duration::from_secs(1));
    println!(\"ready\");
}
";

/// The same for Rust, whose locks and channels never enter the C library.
#[test]
#[ignore = "requires cargo and lldb-dap"]
fn lldb_dap_call_stacks_say_what_blocked_rust_threads_wait_for() {
    use ide_core::languages::concurrency::Wait;
    let mut f = fixture(&[
        (
            "Cargo.toml",
            "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        ),
        ("src/main.rs", RUST_WAITS),
    ]);
    let build = run_task(&mut f.ide, "build");
    let main = f.root.join("src/main.rs");
    f.ide.toggle_breakpoint(&main, 23).unwrap();
    f.ide.debug_artifact(build, "calc").unwrap();
    wait(
        &mut f.ide,
        "the breakpoint",
        Duration::from_secs(60),
        |ide| paused_at(ide, &main, 23) && ide.debug_session().unwrap().threads().len() >= 8,
    );
    expect_waits(
        &mut f.ide,
        "main.rs",
        &[
            Wait::Time,
            Wait::Lock,
            Wait::Condition,
            Wait::Thread,
            Wait::Message,
            Wait::Wake,
        ],
    );
    f.ide.debug_stop();
}

#[test]
#[ignore = "requires python3 with debugpy"]
fn debugpy_debugs_and_runs_a_module_by_name() {
    // A src-layout package started as `python -m calc 4` (P4-026).
    let mut f = fixture(&[
        (
            "pyproject.toml",
            "[project]\nname = \"calc\"\nversion = \"1.0\"\n",
        ),
        ("src/calc/__init__.py", ""),
        (
            "src/calc/__main__.py",
            "import sys\nfrom calc.core import total\n\nprint(f\"value={total(int(sys.argv[1]))}\")\n",
        ),
        (
            "src/calc/core.py",
            "def total(n):\n    result = sum(range(n))\n    return result\n",
        ),
    ]);
    let core = f.root.join("src/calc/core.py");
    f.ide.toggle_breakpoint(&core, 3).unwrap();
    let project = "sorite.python/project#.";
    let mut config = ide_core::runconfig::RunConfiguration::new(
        "calc",
        "calc",
        ide_core::runconfig::RunKind::Launch,
    );
    config.project = Some(project.into());
    config.module = Some("calc".into());
    config.args = vec!["4".into()];
    f.ide
        .save_run_configuration(config, ide_core::runconfig::Scope::Private, None)
        .unwrap();
    f.ide
        .start_run_configuration("calc", ide_core::run_sessions::RunMode::Debug)
        .unwrap();
    wait(
        &mut f.ide,
        "the breakpoint in the module's import",
        Duration::from_secs(60),
        |ide| paused_at(ide, &core, 3),
    );
    assert_eq!(local(&mut f.ide, "result"), "6");
    for (file, lines) in f.ide.breakpoints().clone() {
        for line in lines {
            f.ide.toggle_breakpoint(&file, line).unwrap();
        }
    }
    f.ide.debug_continue().unwrap();
    wait(&mut f.ide, "the end", Duration::from_secs(60), |ide| {
        ide.debug_session().is_some_and(|s| !s.state().is_live())
    });
    let console: Vec<String> = f
        .ide
        .debug_session()
        .unwrap()
        .console()
        .map(|l| l.text.clone())
        .collect();
    assert!(console.iter().any(|l| l.contains("value=6")), "{console:?}");

    // Run starts the same module with the same arguments.
    let session = f
        .ide
        .start_run_configuration("calc", ide_core::run_sessions::RunMode::Run)
        .unwrap();
    wait(&mut f.ide, "the run", Duration::from_secs(60), |ide| {
        ide.run_session(&session).is_some_and(|s| s.is_finished())
    });
    let runs: Vec<RunId> = f.ide.run_session(&session).unwrap().components[0]
        .runs
        .clone();
    let out = f
        .ide
        .task_output(*runs.last().unwrap(), OutputStream::Stdout)
        .unwrap();
    assert!(out.contains("value=6"), "{out}");

    // A file is not a module name, and a debugger without module launches
    // refuses rather than starting something else.
    assert!(
        f.ide
            .debug_module_with(project, "src/calc", Vec::new())
            .is_err()
    );
}

#[test]
#[ignore = "requires python3 with debugpy"]
fn debugpy_attaches_to_a_listening_program_and_detaching_leaves_it_running() {
    // `python -m debugpy --listen 127.0.0.1:<port> --wait-for-client`
    // (P4-026): the person's own program on this computer.
    let mut f = fixture(&[
        (
            "pyproject.toml",
            "[project]\nname = \"svc\"\nversion = \"1.0\"\n",
        ),
        (
            "svc.py",
            "import time\n\ndef tick(n):\n    result = n * 2\n    return result\n\nfor i in range(1, 400):\n    tick(i)\n    time.sleep(0.05)\nprint(\"svc done\")\n",
        ),
    ]);
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    // A program started at that moment by another thread holds a copy of
    // the socket until it runs. Taken for debugpy's below, it would be gone
    // when the debugger attaches.
    let deadline = Instant::now() + Duration::from_secs(30);
    while ide_debug::connection::listener_owners(port).is_some_and(|o| !o.is_empty()) {
        assert!(Instant::now() < deadline, "port {port} stays in use");
        std::thread::sleep(Duration::from_millis(5));
    }
    let script = f.root.join("svc.py");
    let mut program = std::process::Command::new("python3")
        .args(["-m", "debugpy", "--listen"])
        .arg(format!("127.0.0.1:{port}"))
        .arg("--wait-for-client")
        .arg(&script)
        .current_dir(&f.root)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // debugpy takes the first connection as its client, so wait for its
    // listener in the kernel's tables rather than by connecting (other
    // systems: give it time).
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match ide_debug::connection::listener_owners(port) {
            Some(owners) if !owners.is_empty() => break,
            Some(_) => {}
            None => {
                std::thread::sleep(Duration::from_secs(5));
                break;
            }
        }
        assert!(Instant::now() < deadline, "debugpy did not listen");
        std::thread::sleep(Duration::from_millis(50));
    }
    f.ide.toggle_breakpoint(&script, 5).unwrap();
    let id = f
        .ide
        .debug_attach_endpoint("sorite.python/project#.", &format!("localhost:{port}"))
        .unwrap();
    wait(
        &mut f.ide,
        "the breakpoint",
        Duration::from_secs(60),
        |ide| paused_at(ide, &script, 5),
    );
    let doubled: i64 = local(&mut f.ide, "result").parse().unwrap();
    assert_eq!(doubled % 2, 0);
    assert!(f.ide.debug_sessions()[0].attached);
    // Detach: the program goes on to its end by itself.
    for (file, lines) in f.ide.breakpoints().clone() {
        for line in lines {
            f.ide.toggle_breakpoint(&file, line).unwrap();
        }
    }
    f.ide.debug_stop_session(id);
    wait(&mut f.ide, "the detach", Duration::from_secs(30), |ide| {
        ide.debug_session().is_some_and(|s| !s.state().is_live())
    });
    assert!(program.try_wait().unwrap().is_none(), "detaching ended it");
    let status = program.wait().unwrap();
    assert!(status.success());
    let mut out = String::new();
    std::io::Read::read_to_string(&mut program.stdout.take().unwrap(), &mut out).unwrap();
    assert!(out.contains("svc done"), "{out}");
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

/// A build output outside the project (`build.target-dir` or
/// `CARGO_TARGET_DIR` elsewhere) still checks stops against the task's
/// project sources.
#[test]
#[ignore = "requires cargo and lldb-dap"]
fn lldb_dap_verifies_sources_when_the_build_lands_outside_the_project() {
    let mut f = fixture(&[
        (
            "Cargo.toml",
            "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("src/main.rs", RUST_MAIN),
    ]);
    let outside = f.root.parent().unwrap().join("elsewhere");
    fs::create_dir_all(f.root.join(".cargo")).unwrap();
    fs::write(
        f.root.join(".cargo/config.toml"),
        format!(
            "[build]\ntarget-dir = {:?}\n",
            outside.to_string_lossy().replace('\\', "/")
        ),
    )
    .unwrap();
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
    wait(&mut f.ide, "evidence", Duration::from_secs(10), |ide| {
        ide.debug_source_match(&main) != SourceMatch::Unknown
    });
    assert_eq!(f.ide.debug_source_match(&main), SourceMatch::Verified);
    step_resume_and_end(&mut f.ide, &main, 6, 7);
}

// The step stays inside `total`: stepping over its last statement leaves
// the function, and where it lands is the compiler's line table (Linux
// clang stops at the `}`, Apple clang back in `main`).
const CPP_MAIN: &str = "#include <cstdio>

int total(const int *items, int count) {
    int result = 0;
    for (int i = 0; i < count; i++) result += items[i];
    int doubled = result * 2;
    return doubled / 2;
}

int main() {
    int items[] = {1, 2, 3};
    int value = total(items, 3);
    std::printf(\"value=%d\\n\", value);
    return 0;
}
";

#[test]
#[ignore = "requires a C++ compiler, CMake and lldb-dap"]
fn lldb_dap_debugs_a_cmake_built_cpp_program() {
    let mut f = fixture(&[
        (
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.21)\nproject(calc CXX)\nadd_executable(calc main.cpp)\n",
        ),
        ("main.cpp", CPP_MAIN),
    ]);
    run_task(&mut f.ide, "cmake:configure:Debug");
    let build = run_task(&mut f.ide, "cmake:build:Debug");
    let main = f.root.join("main.cpp");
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

// ---- prediction against real adapters -----------------------------------

use ide_core::languages::predict::{PredictEnd, PredictKind, PredictResult};
use ide_core::prediction::PredictionView;

/// Where each program's interesting lines are (1-based).
struct Lines {
    /// A statement in the caller that calls a function.
    main: u32,
    /// `c = a * 2 - b` in `classify`.
    classify: u32,
    /// The `if c > 10` line.
    condition: u32,
    /// `return c / 3` (or `// 3`).
    ret: u32,
    /// `d = c % 4`: never runs for these inputs.
    not_run: u32,
    /// Last line of `classify`.
    classify_end: u32,
    /// `a / b` in `divide`, called with `b == 0`.
    divide: u32,
}

fn predicted(ide: &mut Ide, line: u32) -> std::sync::Arc<PredictResult> {
    wait(ide, "a prediction", Duration::from_secs(30), |ide| {
        matches!(ide.prediction(), PredictionView::Ready { result, .. } if result.path.first() == Some(&line))
            || matches!(ide.prediction(), PredictionView::Ready { result, .. } if matches!(result.end, PredictEnd::Unknown { line: l, .. } if l == line) && result.path.is_empty())
            || matches!(ide.prediction(), PredictionView::Unavailable(why) if !why.contains("Open Locals"))
    });
    match ide.prediction() {
        PredictionView::Ready { result, .. } => std::sync::Arc::clone(result),
        other => panic!("no prediction at line {line}: {other:?}"),
    }
}

/// Open the frame's Locals as a user would (for adapters whose listing
/// may run program code, prediction waits for this).
fn open_locals(ide: &mut Ide) {
    let reference = ide.debug_session().unwrap().scopes()[0].reference;
    if ide.debug_session().unwrap().children(reference).is_none() {
        ide.debug_expand(reference).unwrap();
    }
}

/// Predict at each stop, then compare with what actually happens.
/// `failure`: what the failing call reports; `None` for C and C++, where
/// the failing step is undefined behaviour and must be predicted unknown.
fn predict_then_run(
    f: &mut Fixture,
    source: &Path,
    lines: &Lines,
    open: bool,
    failure: Option<&str>,
) {
    // 1. A call: the prediction stops there and says why.
    wait(&mut f.ide, "main", Duration::from_secs(120), |ide| {
        paused_at(ide, source, lines.main)
    });
    if open {
        open_locals(&mut f.ide);
    }
    let result = predicted(&mut f.ide, lines.main);
    assert!(
        matches!(&result.end, PredictEnd::Unknown { line, reason } if *line == lines.main && reason.contains("calls")),
        "{result:?}"
    );
    assert!(
        result
            .items
            .iter()
            .any(|i| matches!(&i.kind, PredictKind::Unknown(_)))
    );

    // 2. Assignment, branch and return, predicted before anything runs.
    f.ide.debug_continue().unwrap();
    assert!(
        !matches!(f.ide.prediction(), PredictionView::Ready { .. }),
        "hidden on resume"
    );
    wait(&mut f.ide, "classify", Duration::from_secs(60), |ide| {
        paused_at(ide, source, lines.classify)
    });
    if open {
        open_locals(&mut f.ide);
    }
    let result = predicted(&mut f.ide, lines.classify);
    let assigned: Vec<_> = result
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            PredictKind::Assigned { name, value } => Some((name.as_str(), value.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(assigned, [("c", "16")], "{result:?}");
    assert!(
        result
            .items
            .iter()
            .any(|i| i.line == lines.condition && i.kind == PredictKind::Condition(true))
    );
    assert_eq!(
        result.path,
        [lines.classify, lines.condition, lines.ret],
        "{result:?}"
    );
    assert!(
        matches!(&result.end, PredictEnd::Returns { line, value: Some(v) } if *line == lines.ret && v == "5"),
        "{result:?}"
    );
    assert!(
        result
            .evidence
            .iter()
            .any(|e| e.starts_with("a = 9 (observed")),
        "{result:?}"
    );
    // Predicting moved nothing: same stop, same place, same values.
    let session = f.ide.debug_session().unwrap();
    let suspend = session.suspend_generation();
    assert_eq!(*session.state(), SessionState::Stopped);
    assert!(paused_at(&f.ide, source, lines.classify));
    let (snapshot, _) = f.ide.debug_snapshot().unwrap();
    assert!(
        snapshot
            .values
            .iter()
            .any(|v| v.name == "a" && v.value == "9")
    );
    assert_eq!(snapshot.suspend, suspend);

    // Now step for real: the lines run are the predicted ones, and the
    // `d` line never runs.
    let mut visited = vec![lines.classify];
    for _ in 0..8 {
        f.ide.debug_step_over().unwrap();
        wait(&mut f.ide, "a step", Duration::from_secs(60), |ide| {
            ide.debug_session().is_some_and(|s| {
                *s.state() == SessionState::Stopped && s.suspend_generation() > suspend
            }) && ide.debug_position().is_some()
        });
        let (path, line) = f.ide.debug_position().unwrap();
        if path != source || !(lines.classify..=lines.classify_end).contains(&line) {
            break;
        }
        visited.push(line);
    }
    let mut expected = result.path.iter().peekable();
    for line in &visited {
        if expected.peek() == Some(&line) {
            expected.next();
        }
    }
    assert!(
        expected.next().is_none(),
        "predicted {:?}, ran {visited:?}",
        result.path
    );
    assert!(!visited.contains(&lines.not_run), "ran {visited:?}");

    // 3. A certain failure, predicted, then observed.
    f.ide.debug_continue().unwrap();
    wait(&mut f.ide, "divide", Duration::from_secs(60), |ide| {
        paused_at(ide, source, lines.divide)
    });
    if open {
        open_locals(&mut f.ide);
    }
    let result = predicted(&mut f.ide, lines.divide);
    let Some(failure) = failure else {
        assert!(
            matches!(&result.end, PredictEnd::Unknown { line, reason } if *line == lines.divide && reason.contains("undefined behaviour")),
            "{result:?}"
        );
        f.ide.debug_stop();
        wait(&mut f.ide, "the end", Duration::from_secs(30), |ide| {
            ide.debug_session().is_some_and(|s| !s.state().is_live())
        });
        assert_eq!(*f.ide.prediction(), PredictionView::Hidden);
        return;
    };
    assert!(
        matches!(&result.end, PredictEnd::Fails { line, message } if *line == lines.divide && message.contains(failure)),
        "{result:?}"
    );
    for (file, set) in f.ide.breakpoints().clone() {
        for line in set {
            f.ide.toggle_breakpoint(&file, line).unwrap();
        }
    }
    f.ide.debug_continue().unwrap();
    wait(&mut f.ide, "the failure", Duration::from_secs(60), |ide| {
        ide.debug_session().is_some_and(|s| {
            !s.state().is_live()
                || (*s.state() == SessionState::Stopped
                    && s.stop_info().is_some_and(|i| i.reason == "exception"))
        })
    });
    let session = f.ide.debug_session().unwrap();
    let mut seen: Vec<String> = session.console().map(|l| l.text.clone()).collect();
    if let Some(e) = session.exception() {
        seen.push(format!(
            "{} {}",
            e.id,
            e.description.clone().unwrap_or_default()
        ));
    }
    if let Some(stop) = session.stop_info() {
        seen.extend(stop.text.clone());
        seen.extend(stop.description.clone());
    }
    let text = seen.join("\n");
    assert!(text.contains("r=5"), "{text}");
    assert!(text.contains(failure), "{text}");
    assert!(!text.contains("s="), "{text}");
    f.ide.debug_stop();
    wait(&mut f.ide, "the end", Duration::from_secs(30), |ide| {
        ide.debug_session().is_some_and(|s| !s.state().is_live())
    });
    assert_eq!(*f.ide.prediction(), PredictionView::Hidden);
}

const RUST_PREDICT: &str = "fn classify(a: i32, b: i32) -> i32 {
    let c = a * 2 - b;
    if c > 10 {
        return c / 3;
    }
    let d = c % 4;
    d
}

fn divide(a: i32, b: i32) -> i32 {
    let q = a / b;
    q
}

fn main() {
    let r = classify(9, 2);
    println!(\"r={r}\");
    let s = divide(r, r - 5);
    println!(\"s={s}\");
}
";

#[test]
#[ignore = "requires cargo and lldb-dap"]
fn lldb_dap_predictions_match_the_run() {
    let mut f = fixture(&[
        (
            "Cargo.toml",
            "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("src/main.rs", RUST_PREDICT),
    ]);
    let build = run_task(&mut f.ide, "build");
    let main = f.root.join("src/main.rs");
    let lines = Lines {
        main: 16,
        classify: 2,
        condition: 3,
        ret: 4,
        not_run: 6,
        classify_end: 8,
        divide: 11,
    };
    for line in [lines.main, lines.classify, lines.divide] {
        f.ide.toggle_breakpoint(&main, line).unwrap();
    }
    f.ide.debug_artifact(build, "calc").unwrap();
    // lldb-dap lists locals without running program code, so prediction
    // lists them itself.
    predict_then_run(
        &mut f,
        &main,
        &lines,
        false,
        Some("attempt to divide by zero"),
    );
}

const PYTHON_PREDICT: &str = "def classify(a, b):
    c = a * 2 - b
    if c > 10:
        return c // 3
    d = c % 4
    return d


def divide(a, b):
    return a // b


r = classify(9, 2)
print(f\"r={r}\")
s = divide(r, r - 5)
print(f\"s={s}\")
";

#[test]
#[ignore = "requires python3 with debugpy"]
fn debugpy_predictions_match_the_run() {
    let mut f = fixture(&[
        (
            "pyproject.toml",
            "[project]\nname = \"calc\"\nversion = \"1.0\"\n",
        ),
        ("main.py", PYTHON_PREDICT),
    ]);
    let main = f.root.join("main.py");
    let lines = Lines {
        main: 13,
        classify: 2,
        condition: 3,
        ret: 4,
        not_run: 5,
        classify_end: 6,
        divide: 10,
    };
    for line in [lines.main, lines.classify, lines.divide] {
        f.ide.toggle_breakpoint(&main, line).unwrap();
    }
    f.ide
        .debug_program("sorite.python/project#.", &main)
        .unwrap();
    // debugpy shows values with repr(), which can run program code, so
    // prediction uses locals only once the user opened them.
    wait(&mut f.ide, "main", Duration::from_secs(60), |ide| {
        paused_at(ide, &main, lines.main)
    });
    wait(
        &mut f.ide,
        "the request to open Locals",
        Duration::from_secs(30),
        |ide| matches!(ide.prediction(), PredictionView::Unavailable(why) if why.contains("Open Locals")),
    );
    predict_then_run(&mut f, &main, &lines, true, Some("ZeroDivisionError"));
}

const CSHARP_PREDICT: &str = "static int Classify(int a, int b)
{
    var c = a * 2 - b;
    if (c > 10)
        return c / 3;
    var d = c % 4;
    return d;
}

static int Divide(int a, int b)
{
    return a / b;
}

var r = Classify(9, 2);
System.Console.WriteLine($\"r={r}\");
var s = Divide(r, r - 5);
System.Console.WriteLine($\"s={s}\");
";

#[test]
#[ignore = "requires the .NET SDK, netcoredbg and nuget.org"]
fn netcoredbg_predictions_match_the_run() {
    let mut f = fixture(&[("Calc.csproj", CSPROJ), ("Program.cs", CSHARP_PREDICT)]);
    let build = run_task(&mut f.ide, "build");
    let program = f.root.join("Program.cs");
    let lines = Lines {
        main: 15,
        classify: 3,
        condition: 4,
        ret: 5,
        not_run: 6,
        classify_end: 8,
        divide: 12,
    };
    for line in [lines.main, lines.classify, lines.divide] {
        f.ide.toggle_breakpoint(&program, line).unwrap();
    }
    f.ide.debug_artifact(build, "Calc").unwrap();
    predict_then_run(
        &mut f,
        &program,
        &lines,
        true,
        Some("DivideByZeroException"),
    );
}

const CPP_PREDICT: &str = "#include <cstdio>

int classify(int a, int b) {
    int c = a * 2 - b;
    if (c > 10) {
        return c / 3;
    }
    int d = c % 4;
    return d;
}

int divide(int a, int b) {
    return a / b;
}

int main() {
    int r = classify(9, 2);
    std::printf(\"r=%d\\n\", r);
    int s = divide(r, r - 5);
    std::printf(\"s=%d\\n\", s);
}
";

/// Task 020 for C++: lldb-dap lists locals from memory, so prediction runs
/// at once; the division by zero is undefined behaviour and stays unknown.
#[test]
#[ignore = "requires a C++ compiler, CMake and lldb-dap"]
fn lldb_dap_cpp_predictions_match_the_run() {
    let mut f = fixture(&[
        (
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.21)\nproject(calc CXX)\nadd_executable(calc main.cpp)\n",
        ),
        ("main.cpp", CPP_PREDICT),
    ]);
    run_task(&mut f.ide, "cmake:configure:Debug");
    let build = run_task(&mut f.ide, "cmake:build:Debug");
    let main = f.root.join("main.cpp");
    let lines = Lines {
        main: 17,
        classify: 4,
        condition: 5,
        ret: 6,
        not_run: 8,
        classify_end: 10,
        divide: 13,
    };
    for line in [lines.main, lines.classify, lines.divide] {
        f.ide.toggle_breakpoint(&main, line).unwrap();
    }
    f.ide.debug_artifact(build, "calc").unwrap();
    predict_then_run(&mut f, &main, &lines, false, None);
}

// ---- AG-011: the agent inspection policy against real adapters -----------
//
// Each program holds an object whose getter (property, method or
// formatter) writes a marker file. The test stops after the object exists,
// then makes every request the agent inspection path may make: every scope
// (expensive ones too, registers aside), and every child that is not lazy,
// three levels deep, at most 200 expansions. A getter that ran left the
// marker. An adapter whose inspection ran program code must not be in the
// policy table (`agent_observe::adapter_policies`); lldb-dap must never run
// one.

/// Expand what the agent inspection path may expand; returns the names of
/// the values read, so a test can show the object was really inspected.
fn inspect_like_an_agent(ide: &mut Ide) -> Vec<String> {
    let mut queue: std::collections::VecDeque<(i64, usize)> = ide
        .debug_session()
        .unwrap()
        .scopes()
        .iter()
        .filter(|s| !s.registers)
        .map(|s| (s.reference, 0))
        .collect();
    let mut read = 0;
    let mut names = Vec::new();
    while let Some((reference, depth)) = queue.pop_front() {
        if read >= 200 {
            break;
        }
        if ide.debug_session().unwrap().children(reference).is_none() {
            ide.debug_expand(reference).unwrap();
        }
        wait(ide, "children", Duration::from_secs(60), |ide| {
            !matches!(
                ide.debug_session().unwrap().children(reference),
                None | Some(Children::Loading)
            )
        });
        read += 1;
        if let Some(Children::Loaded { items, .. }) =
            ide.debug_session().unwrap().children(reference)
        {
            for v in items {
                names.push(v.name.clone());
                if v.reference > 0 && !v.lazy && depth < 3 {
                    queue.push_back((v.reference, depth + 1));
                }
            }
        }
    }
    names
}

/// The inspection reached the object and a field of it: the fixture is not
/// vacuous (a build without debug information shows no locals).
fn assert_inspected(names: &[String], expected: &[&str]) {
    for &name in expected {
        assert!(
            names.iter().any(|n| n == name),
            "the inspection never read `{name}` (read: {names:?}); is the program built with debug information?"
        );
    }
}

/// Whether the getter ran, and whether the policy admits the adapter.
fn getter_and_policy(ide: &Ide, marker: &Path) -> (bool, bool, String) {
    let focused = ide
        .debug_sessions()
        .iter()
        .find(|s| s.focused)
        .map(|s| s.id)
        .unwrap();
    let (adapter, version) = ide.debug_adapter_of(focused).unwrap();
    let ran = marker.exists();
    let admitted = ide_core::agent_observe::verified_adapter(&adapter, version.as_deref()).is_ok();
    let what = format!("adapterID {adapter}, version {version:?}");
    eprintln!("AG-011 getter fixture: {what}; getter ran: {ran}; policy admits: {admitted}");
    (ran, admitted, what)
}

/// A string literal of `path` for Rust and C++ sources.
fn literal(path: &Path) -> String {
    format!("{:?}", path.display().to_string())
}

fn rust_getter(marker: &Path) -> String {
    format!(
        "use std::fmt;

const MARKER: &str = {m};

struct Widget {{
    size: i32,
}}

impl Widget {{
    fn size(&self) -> i32 {{
        let _ = std::fs::write(MARKER, \"method\");
        self.size
    }}
}}

impl fmt::Display for Widget {{
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {{
        let _ = std::fs::write(MARKER, \"display\");
        write!(f, \"{{}}\", self.size)
    }}
}}

fn main() {{
    let w = Widget {{ size: 3 }};
    let items = vec![1, 2, 3];
    println!(\"{{}}\", items.len());
    if items.len() > 9 {{
        println!(\"{{}} {{}}\", w, w.size());
    }}
}}
",
        m = literal(marker)
    )
}

#[test]
#[ignore = "requires cargo and lldb-dap"]
fn lldb_dap_inspection_never_runs_a_getter_in_rust() {
    let dir = tempfile::tempdir().unwrap();
    let marker = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("getter-ran");
    let source = rust_getter(&marker);
    let mut f = fixture(&[
        (
            "Cargo.toml",
            "[package]\nname = \"getter\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("src/main.rs", &source),
    ]);
    let build = run_task(&mut f.ide, "build");
    let main = f.root.join("src/main.rs");
    f.ide.toggle_breakpoint(&main, 27).unwrap();
    f.ide.debug_artifact(build, "getter").unwrap();
    wait(
        &mut f.ide,
        "the breakpoint",
        Duration::from_secs(60),
        |ide| paused_at(ide, &main, 27),
    );
    assert_inspected(&inspect_like_an_agent(&mut f.ide), &["w", "size"]);
    let (ran, _, what) = getter_and_policy(&f.ide, &marker);
    assert!(!ran, "{what}: inspection ran program code");
    f.ide.debug_stop();
}

const CPP_GETTER: &str = "#include <fstream>

struct Widget {
    int size;
    int get() const {
        std::ofstream(MARKER) << \"method\";
        return size;
    }
};

int main() {
    Widget w{3};
    int items[3] = {1, 2, 3};
    int n = items[0] + items[1];
    if (n > 9) {
        return w.get();
    }
    return 0;
}
";

#[test]
#[ignore = "requires a C++ compiler, CMake and lldb-dap"]
fn lldb_dap_inspection_never_runs_a_getter_in_cpp() {
    let dir = tempfile::tempdir().unwrap();
    let marker = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("getter-ran");
    let source = format!("#define MARKER {}\n{CPP_GETTER}", literal(&marker));
    let mut f = fixture(&[
        (
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.21)\nproject(getter CXX)\nadd_executable(getter main.cpp)\n",
        ),
        ("main.cpp", &source),
    ]);
    run_task(&mut f.ide, "cmake:configure:Debug");
    let build = run_task(&mut f.ide, "cmake:build:Debug");
    let main = f.root.join("main.cpp");
    // `int n = …` (line 14 of the fixture, after the #define line).
    f.ide.toggle_breakpoint(&main, 15).unwrap();
    f.ide.debug_artifact(build, "getter").unwrap();
    wait(
        &mut f.ide,
        "the breakpoint",
        Duration::from_secs(60),
        |ide| paused_at(ide, &main, 15),
    );
    assert_inspected(&inspect_like_an_agent(&mut f.ide), &["w", "size"]);
    let (ran, _, what) = getter_and_policy(&f.ide, &marker);
    assert!(!ran, "{what}: inspection ran program code");
    f.ide.debug_stop();
}

#[test]
#[ignore = "requires python3 with debugpy"]
fn debugpy_inspection_is_refused_unless_it_runs_no_getter() {
    let dir = tempfile::tempdir().unwrap();
    let marker = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("getter-ran");
    let source = format!(
        "MARKER = {:?}


class Widget:
    def __init__(self):
        self._size = 3

    @property
    def size(self):
        open(MARKER, \"w\").write(\"property\")
        return self._size


w = Widget()
items = [1, 2, 3]
print(len(items))
",
        marker.display().to_string()
    );
    let mut f = fixture(&[
        (
            "pyproject.toml",
            "[project]\nname = \"getter\"\nversion = \"1.0\"\n",
        ),
        ("main.py", &source),
    ]);
    let main = f.root.join("main.py");
    f.ide.toggle_breakpoint(&main, 16).unwrap();
    f.ide
        .debug_program("sorite.python/project#.", &main)
        .unwrap();
    wait(
        &mut f.ide,
        "the breakpoint",
        Duration::from_secs(60),
        |ide| paused_at(ide, &main, 16),
    );
    assert_inspected(&inspect_like_an_agent(&mut f.ide), &["w", "_size"]);
    let (ran, admitted, what) = getter_and_policy(&f.ide, &marker);
    assert!(
        !(ran && admitted),
        "{what}: the policy admits an adapter whose inspection ran a getter"
    );
    f.ide.debug_stop();
}

#[test]
#[ignore = "requires the .NET SDK, netcoredbg and nuget.org"]
fn netcoredbg_inspection_is_refused_unless_it_runs_no_getter() {
    let dir = tempfile::tempdir().unwrap();
    let marker = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("getter-ran");
    let source = format!(
        "var w = new Widget();
var items = new[] {{ 1, 2, 3 }};
System.Console.WriteLine(items.Length);
System.Console.WriteLine(items.Length > 9 ? w.Size : 0);

class Widget
{{
    public int Size
    {{
        get {{ System.IO.File.WriteAllText(@\"{}\", \"property\"); return 3; }}
    }}
}}
",
        marker.display()
    );
    let mut f = fixture(&[("Getter.csproj", CSPROJ), ("Program.cs", &source)]);
    let build = run_task(&mut f.ide, "build");
    let program = f.root.join("Program.cs");
    f.ide.toggle_breakpoint(&program, 3).unwrap();
    f.ide.debug_artifact(build, "Getter").unwrap();
    wait(
        &mut f.ide,
        "the breakpoint",
        Duration::from_secs(120),
        |ide| paused_at(ide, &program, 3),
    );
    assert_inspected(&inspect_like_an_agent(&mut f.ide), &["w"]);
    let (ran, admitted, what) = getter_and_policy(&f.ide, &marker);
    assert!(
        !(ran && admitted),
        "{what}: the policy admits an adapter whose inspection ran a getter"
    );
    f.ide.debug_stop();
}

/// AG-011 review F2: lldb-dap sources the person's `~/.lldbinit`, whose
/// formatters can evaluate expressions in the program when a value is
/// shown. The control (a person's session) shows the vector is real; an
/// agent-held session starts lldb-dap without init files, so the same
/// inspection runs nothing. Linux only: there `HOME` locates the init file
/// and lldb-dap 18 is verified (Windows reads the profile folder, macOS
/// has no verified lldb-dap).
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a C++ compiler, CMake and lldb-dap with Python"]
fn lldb_dap_agent_sessions_never_source_the_persons_lldbinit() {
    use ide_core::debug::Holder;
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let marker = base.join("getter-ran");
    let home = base.join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        home.join(".lldbinit"),
        "type summary add Widget --python-script \"valobj.EvaluateExpression('get()'); return 'from lldbinit'\"\n",
    )
    .unwrap();
    let home_text = home.to_string_lossy().into_owned();
    let source = format!("#define MARKER {}\n{CPP_GETTER}", literal(&marker));
    let mut f = fixture(&[
        (
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.21)\nproject(getter CXX)\nadd_executable(getter main.cpp)\n",
        ),
        ("main.cpp", &source),
    ]);
    run_task(&mut f.ide, "cmake:configure:Debug");
    let build = run_task(&mut f.ide, "cmake:build:Debug");
    let main = f.root.join("main.cpp");
    f.ide.toggle_breakpoint(&main, 15).unwrap();
    let env = [("HOME", home_text.as_str())];
    // Only the full tool discovery confirms lldb-dap's version (it runs
    // `lldb --version`); agents are refused until it has.
    wait(
        &mut f.ide,
        "tool discovery",
        Duration::from_secs(120),
        |ide| ide.toolchains().is_some() && !ide.toolchains_discovering(),
    );
    // `lldb --version` can time out on a loaded runner; agents are then
    // refused (fail closed: a version read from the path is not trusted).
    // Discover again, as the person would, a bounded number of times.
    for _ in 0..3 {
        let confirmed = f.ide.toolchains().is_some_and(|s| {
            s.of("lldb-dap").iter().any(|i| {
                i.version.is_some()
                    && matches!(
                        i.version_source,
                        Some(
                            ide_toolchains::VersionSource::Command
                                | ide_toolchains::VersionSource::File(_)
                        )
                    )
            })
        });
        if confirmed {
            break;
        }
        f.ide.toolchains_rediscover();
        wait(
            &mut f.ide,
            "tool discovery again",
            Duration::from_secs(120),
            |ide| ide.toolchains().is_some() && !ide.toolchains_discovering(),
        );
    }
    if let Some(snapshot) = f.ide.toolchains() {
        for i in snapshot.of("lldb-dap") {
            eprintln!(
                "AG-011 lldbinit fixture: {} version {:?} from {:?} ({:?})",
                i.executable.display(),
                i.version,
                i.version_source,
                i.version_note
            );
        }
    }
    for holder in [Holder::Person, Holder::AgentSession(1)] {
        let _ = std::fs::remove_file(&marker);
        let id = f
            .ide
            .debug_artifact_held(build, "getter", holder, &env)
            .unwrap();
        wait(&mut f.ide, "the stop", Duration::from_secs(60), |ide| {
            ide.debug_session_by_id(id)
                .is_some_and(|s| *s.state() == SessionState::Stopped)
        });
        f.ide.debug_focus(id).unwrap();
        wait(
            &mut f.ide,
            "the breakpoint",
            Duration::from_secs(60),
            |ide| paused_at(ide, &main, 15),
        );
        assert_inspected(&inspect_like_an_agent(&mut f.ide), &["w", "size"]);
        let ran = marker.exists();
        eprintln!("AG-011 lldbinit fixture: {holder:?}: getter ran: {ran}");
        match holder {
            Holder::Person => assert!(
                ran,
                "control: the person's lldbinit formatter did not run (lldb without Python?)"
            ),
            Holder::AgentSession(_) => {
                assert!(!ran, "an agent-held lldb-dap sourced the person's lldbinit")
            }
        }
        f.ide.debug_stop();
        wait(&mut f.ide, "the end", Duration::from_secs(30), |ide| {
            ide.debug_session_by_id(id)
                .is_none_or(|s| !s.state().is_live())
        });
    }
}

const PYTHON_NONE: &str = "import os
user = os.environ.get(\"SORITE_SURELY_UNSET_VARIABLE\")
size = 1
print(user.upper())
";

/// P4-027: Pyright's optional-member warning on the predicted path, joined
/// with the observed `None`, forecasts the failure; the run then fails
/// exactly there. Needs debugpy and `pyright-langserver` on PATH.
#[test]
#[ignore = "requires python3 with debugpy and pyright-langserver"]
fn debugpy_and_pyright_forecast_a_none_dereference_that_the_run_confirms() {
    use ide_core::languages::predict::HazardKind;
    use ide_core::prediction_insight::InputClass;
    let mut f = fixture(&[
        (
            "pyproject.toml",
            "[project]\nname = \"calc\"\nversion = \"1.0\"\n",
        ),
        ("main.py", PYTHON_NONE),
    ]);
    let main = f.root.join("main.py");
    // Pyright reports the hazard once the file is open.
    let doc = f.ide.open_file(&main).unwrap();
    wait(
        &mut f.ide,
        "Pyright's optional member warning",
        Duration::from_secs(120),
        |ide| {
            ide.document(doc).is_some_and(|d| {
                d.diagnostics
                    .iter()
                    .any(|x| x.code.as_deref() == Some("reportOptionalMemberAccess"))
            })
        },
    );
    f.ide.toggle_breakpoint(&main, 3).unwrap();
    f.ide
        .debug_program("sorite.python/project#.", &main)
        .unwrap();
    wait(&mut f.ide, "line 3", Duration::from_secs(60), |ide| {
        paused_at(ide, &main, 3)
    });
    open_locals(&mut f.ide);
    let result = predicted(&mut f.ide, 3);
    let insight = f.ide.prediction_insight().expect("insight").clone();
    eprintln!("prediction: {result:?}\ninsight: {insight:?}");
    let hazard = insight
        .hazards
        .iter()
        .find(|h| h.line == 4)
        .expect("the hazard on line 4");
    assert_eq!(hazard.kind, HazardKind::Null);
    assert!(
        hazard.rule.ends_with("reportOptionalMemberAccess"),
        "{hazard:?}"
    );
    let because = hazard.because.as_ref().expect("the observed None");
    assert_eq!(because.name, "user");
    assert_eq!(because.class, InputClass::Observed);
    // The run confirms it: AttributeError on line 4.
    f.ide.debug_continue().unwrap();
    wait(&mut f.ide, "the failure", Duration::from_secs(60), |ide| {
        ide.debug_session().is_some_and(|s| {
            s.console().any(|l| l.text.contains("AttributeError"))
                || (*s.state() == SessionState::Stopped
                    && ide.debug_position().map(|p| p.1) == Some(4))
        })
    });
    if f.ide.debug_position().map(|p| p.1) == Some(4) {
        // Stopped on the uncaught exception, at the line forecast.
        f.ide.debug_continue().unwrap();
    }
    f.ide.debug_stop();
}

/// P4-027 measurement (prints, asserts only that it ran): step latency
/// with prediction on and off, and the time to a prediction; then the
/// null-dereference forecasts on six controlled programs against what
/// each run does. Needs debugpy and `pyright-langserver`.
#[test]
#[ignore = "measurement; requires python3 with debugpy and pyright-langserver"]
fn measure_prediction_step_latency_and_false_forecasts() {
    // ---- step latency -------------------------------------------------
    let steps = 30u32;
    let mut body = String::from("i = 0\n");
    for _ in 0..steps + 2 {
        body.push_str("i = i + 1\n");
    }
    for on in [false, true, false, true] {
        let mut f = fixture(&[
            (
                "pyproject.toml",
                "[project]\nname = \"calc\"\nversion = \"1.0\"\n",
            ),
            ("main.py", &body),
        ]);
        let main = f.root.join("main.py");
        f.ide.set_prediction_enabled(on);
        f.ide.toggle_breakpoint(&main, 2).unwrap();
        f.ide
            .debug_program("sorite.python/project#.", &main)
            .unwrap();
        wait(&mut f.ide, "line 2", Duration::from_secs(60), |ide| {
            paused_at(ide, &main, 2)
        });
        open_locals(&mut f.ide);
        let mut stop_ms = Vec::new();
        let mut predict_ms = Vec::new();
        for n in 0..steps {
            let line = 3 + n;
            let t = Instant::now();
            f.ide.debug_step_over().unwrap();
            wait(&mut f.ide, "the step", Duration::from_secs(60), |ide| {
                paused_at(ide, &main, line)
            });
            stop_ms.push(t.elapsed().as_secs_f64() * 1000.0);
            if on {
                open_locals(&mut f.ide);
                wait(
                    &mut f.ide,
                    "the prediction",
                    Duration::from_secs(60),
                    |ide| matches!(ide.prediction(), PredictionView::Ready { result, .. } if result.path.first() == Some(&line)),
                );
                predict_ms.push(t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let stats = |v: &mut Vec<f64>| {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            (v[v.len() / 2], v[v.len() * 95 / 100])
        };
        let (p50, p95) = stats(&mut stop_ms);
        eprintln!(
            "MEASURE step prediction={on}: stop p50 {p50:.1} ms p95 {p95:.1} ms over {steps} steps"
        );
        if on {
            let (p50, p95) = stats(&mut predict_ms);
            eprintln!("MEASURE step to prediction shown: p50 {p50:.1} ms p95 {p95:.1} ms");
        }
        f.ide.debug_stop();
    }

    // ---- forecasts on controlled programs --------------------------------
    // (name, source, line to stop at, fails when run)
    let programs: [(&str, &str, u32, bool); 6] = [
        (
            "unset environment variable",
            "import os\nuser = os.environ.get(\"SORITE_SURELY_UNSET\")\nsize = 1\nprint(user.upper())\n",
            3,
            true,
        ),
        (
            "set environment variable",
            "import os\nuser = os.environ.get(\"PATH\")\nsize = 1\nprint(user.upper()[:1])\n",
            3,
            false,
        ),
        (
            "conditional None",
            "count = 1\nuser = None if count > 0 else \"x\"\nsize = 1\nprint(user.upper())\n",
            3,
            true,
        ),
        (
            "conditional value",
            "count = 0\nuser = None if count > 0 else \"x\"\nsize = 1\nprint(user.upper())\n",
            3,
            false,
        ),
        (
            "missing key",
            "d = {\"a\": \"x\"}\nuser = d.get(\"b\")\nsize = 1\nprint(user.upper())\n",
            3,
            true,
        ),
        (
            "present key",
            "d = {\"a\": \"x\"}\nuser = d.get(\"a\")\nsize = 1\nprint(user.upper())\n",
            3,
            false,
        ),
    ];
    let (mut right, mut false_forecasts, mut missed) = (0, 0, 0);
    for (name, source, line, fails) in programs {
        let mut f = fixture(&[
            (
                "pyproject.toml",
                "[project]\nname = \"calc\"\nversion = \"1.0\"\n",
            ),
            ("main.py", source),
        ]);
        let main = f.root.join("main.py");
        let doc = f.ide.open_file(&main).unwrap();
        // Pyright's warning first (all six are typed `str | None`).
        wait(&mut f.ide, "Pyright", Duration::from_secs(120), |ide| {
            ide.document(doc).is_some_and(|d| {
                d.diagnostics
                    .iter()
                    .any(|x| x.code.as_deref() == Some("reportOptionalMemberAccess"))
            })
        });
        f.ide.toggle_breakpoint(&main, line).unwrap();
        f.ide
            .debug_program("sorite.python/project#.", &main)
            .unwrap();
        wait(&mut f.ide, "the stop", Duration::from_secs(60), |ide| {
            paused_at(ide, &main, line)
        });
        open_locals(&mut f.ide);
        predicted(&mut f.ide, line);
        let insight = f.ide.prediction_insight().expect("insight").clone();
        let forecast = insight.hazards.iter().any(|h| h.because.is_some());
        let reported = !insight.hazards.is_empty();
        f.ide.toggle_breakpoint(&main, line).unwrap();
        f.ide.debug_continue().unwrap();
        wait(&mut f.ide, "the end", Duration::from_secs(60), |ide| {
            ide.debug_session().is_some_and(|s| {
                !s.state().is_live()
                    || (*s.state() == SessionState::Stopped)
                    || s.console().any(|l| l.text.contains("AttributeError"))
            })
        });
        let failed = f.ide.debug_session().is_some_and(|s| {
            s.console().any(|l| l.text.contains("AttributeError"))
                || (*s.state() == SessionState::Stopped)
        });
        assert_eq!(
            failed, fails,
            "{name}: the controlled program behaves as written"
        );
        match (forecast, failed) {
            (true, false) => false_forecasts += 1,
            (false, true) => missed += 1,
            _ => right += 1,
        }
        eprintln!(
            "MEASURE forecast {name}: analyser reported {reported}, forecast {forecast}, run failed {failed}"
        );
        f.ide.debug_stop();
    }
    eprintln!("MEASURE forecasts: {right} right, {false_forecasts} false, {missed} missed of 6");
}
