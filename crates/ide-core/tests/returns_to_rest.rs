//! P4H-002: what a project started ends when the project is left. A folder
//! is opened, worked in and left for an empty one, again and again, and
//! afterwards the process holds as many open files, threads and programs
//! as after the first rounds. This may fail a build: it counts and does not
//! measure time. How much memory is kept is written down by `soak.rs`.
//!
//! The second half makes a leak of each kind on purpose, so that the check
//! is known to see one. Linux only: the figures come from `/proc`.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::{ServerConfig, ServerReadiness};
use ide_core::search::{SearchLimits, SearchQuery, SearchState};
use ide_core::tasks::{RunState, TaskConfig};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

#[path = "tests_support/held.rs"]
mod held;
use held::{Held, held};

/// Rounds before the count is taken: pools and caches are made once.
const FIRST: usize = 3;
const ROUNDS: usize = 12;
/// The process is counted as a whole, so one test at a time.
static ALONE: Mutex<()> = Mutex::new(());
/// A wait that ends as soon as the count is right; only a leak takes it all.
const PATIENCE: Duration = Duration::from_secs(30);

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let path = exe.parent().unwrap().parent().unwrap().join("ide-fake-lsp");
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

struct Place {
    _dir: tempfile::TempDir,
    project: PathBuf,
    empty: PathBuf,
}

fn session() -> (Place, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(dir.path()).unwrap();
    let project = base.join("project");
    let empty = base.join("empty");
    for folder in [&project.join("src"), &empty, &base.join("config")] {
        fs::create_dir_all(folder).unwrap();
    }
    for n in 0..20 {
        let body = format!("fn part_{n}(x: u32) -> u32 {{\n    x + {n}\n}}\n");
        fs::write(project.join(format!("src/part_{n}.rs")), body).unwrap();
    }
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "fake".into(),
            command: fake_server(),
            args: Vec::new(),
            settings: None,
            inherit_env: Vec::new(),
            runtimes: Vec::new(),
            runtime_gap: None,
            env: Vec::new(),
            initialization_options: None,
            approved: None,
            client_commands: Vec::new(),
            startup: None,
            save_check: None,
            readiness: ServerReadiness::default(),
        }),
    )];
    let place = Place {
        _dir: dir,
        project,
        empty,
    };
    (place, Ide::new(options))
}

/// Ordinary work in the project, then the empty folder instead of it.
fn round(ide: &mut Ide, place: &Place, n: usize) {
    ide.open_workspace(&place.project).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let ids: Vec<_> = (0..4)
        .map(|k| {
            let file = place.project.join(format!("src/part_{}.rs", (n + k) % 20));
            ide.open_file(&file).unwrap()
        })
        .collect();
    for id in &ids {
        ide.edit(*id, EditCommand::Type("// x\n".into()));
        ide.request_hover(*id, 0).ok();
    }
    ide.search_workspace(
        &SearchQuery {
            pattern: "part_".into(),
            ..SearchQuery::default()
        },
        SearchLimits::default(),
    )
    .unwrap();
    wait(ide, "the search", |ide| {
        matches!(ide.search_state(), SearchState::Done(_))
    });
    let task = ide
        .add_custom_task(TaskConfig::custom(
            format!("say {n}"),
            ide_core::languages::provider::TaskAction::Run,
            "echo",
        ))
        .unwrap();
    let run = ide.run_task(&task).unwrap();
    wait(ide, "the task", |ide| {
        ide.task_run(run)
            .is_none_or(|r| matches!(r.state, RunState::Exited { .. }))
    });
    let terminal = ide.open_terminal(24, 80).unwrap();
    ide.poll(Instant::now());
    ide.close_terminal(terminal);
    for id in ids {
        ide.close_document(id, true).unwrap();
    }
    ide.open_workspace(&place.empty).unwrap();
}

/// What is open, by name: a count alone does not say what stayed.
fn open_files() -> Vec<PathBuf> {
    let mut names: Vec<_> = fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|fd| fs::read_link(fd.ok()?.path()).ok())
        .collect();
    names.sort();
    names
}

/// Waits until nothing is held beyond `rest`; what is, when it stays.
fn beyond(ide: &mut Ide, rest: Held, patience: Duration) -> Option<String> {
    let deadline = Instant::now() + patience;
    loop {
        ide.poll(Instant::now());
        let more = held().beyond(rest);
        if more.is_none() || Instant::now() >= deadline {
            return more;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The least the session holds between two rounds: work that is ending
/// only adds to it. The empty folder has an index of its own, with a file
/// and a thread, opened in the background: a count from before it was there
/// made it look like a leak on a busy machine (4 of 320 runs, CI run
/// 52199491353).
fn at_rest(ide: &mut Ide) -> Held {
    wait(ide, "the empty folder's own index", |ide| {
        ide.index_store().is_some()
    });
    let mut least = held();
    let mut same_since = Instant::now();
    let deadline = Instant::now() + PATIENCE;
    while same_since.elapsed() < Duration::from_millis(500) && Instant::now() < deadline {
        ide.poll(Instant::now());
        let now = held();
        if now.beyond(least).is_none() && least.beyond(now).is_some() {
            least = now;
            same_since = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    least
}

#[test]
fn a_project_that_was_left_holds_nothing() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let (place, mut ide) = session();
    for n in 0..FIRST {
        round(&mut ide, &place, n);
    }
    let rest = at_rest(&mut ide);
    for n in FIRST..FIRST + ROUNDS {
        round(&mut ide, &place, n);
    }
    let more = beyond(&mut ide, rest, PATIENCE);
    assert_eq!(
        more,
        None,
        "after {ROUNDS} more rounds, beyond {rest:?}; open now: {:#?}",
        open_files()
    );
}

/// Each kind of leak, one more in every round, is seen and named.
#[test]
fn a_leak_of_each_kind_is_seen() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let (place, mut ide) = session();
    for n in 0..FIRST {
        round(&mut ide, &place, n);
    }
    let rest = at_rest(&mut ide);
    let short = Duration::from_secs(2);

    let files: Vec<_> = (0..3)
        .map(|_| fs::File::open(place.project.join("src/part_0.rs")).unwrap())
        .collect();
    let said = beyond(&mut ide, rest, short).expect("three open files");
    assert!(said.contains("3 open files"), "{said}");
    drop(files);

    let (stop, stopped) = mpsc::channel::<()>();
    let thread = std::thread::spawn(move || stopped.recv().ok());
    let said = beyond(&mut ide, rest, short).expect("a thread");
    assert!(said.contains("1 threads"), "{said}");
    drop(stop);
    thread.join().unwrap();

    let mut program = Command::new("sleep").arg("600").spawn().unwrap();
    let said = beyond(&mut ide, rest, short).expect("a program");
    program.kill().unwrap();
    program.wait().unwrap();
    assert!(said.contains("1 programs"), "{said}");

    assert_eq!(beyond(&mut ide, rest, PATIENCE), None);
}
