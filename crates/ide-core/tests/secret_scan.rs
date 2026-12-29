//! No secret in what Sorite writes down (P4H-013): one session uses secrets
//! where a person has them, with every log message there is switched on.
//! Then the log and every file of the settings and cache folders are
//! searched for them. What goes to a model has tests of its own
//! (`ai_privacy.rs`, `conversations.rs`), and a report too
//! (`problem_report.rs`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::indexing::text::TextIndexer;
use ide_core::languages::provider::{OutputStream, TaskAction};
use ide_core::search::{SearchLimits, SearchQuery, SearchState};
use ide_core::tasks::{EnvOverride, TaskCommand, TaskConfig};
use ide_core::vcs::ops::RunState;
use ide_core::{Ide, IdeOptions};
use ide_vcs::OperationRequest;

const IN_ADDRESS: &str = "Pw7xQ2mV9kLs";
const IN_VARIABLE: &str = "Vb3nR8tYc5Wz";
const IN_FILE: &str = "Hf6jD1gKp4Xe";
const PRINTED: &str = "ghp_a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8";

static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[derive(Debug)]
struct Everything;

impl log::Log for Everything {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, record: &log::Record<'_>) {
        let line = format!("{} {}", record.target(), record.args());
        LOG.lock().unwrap().push(line);
    }
    fn flush(&self) {}
}

fn until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(10));
    }
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        if entry.file_type().unwrap().is_dir() {
            files(&entry.path(), out);
        } else {
            out.push(entry.path());
        }
    }
}

fn fake_proc() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-proc{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let made = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-process", "--bin", "ide-fake-proc"])
            .status();
        assert!(made.unwrap().success());
    }
    path
}

/// Whether `secret` is in `bytes`, in upper or lower case (the search index
/// keeps lower case).
fn holds(bytes: &[u8], secret: &str) -> bool {
    let lower = bytes.to_ascii_lowercase();
    let secret = secret.to_ascii_lowercase();
    lower.windows(secret.len()).any(|w| w == secret.as_bytes())
}

#[test]
fn a_session_writes_none_of_its_secrets_down() {
    log::set_boxed_logger(Box::new(Everything)).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let (root, config) = (base.join("shop"), base.join("config"));
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join(".env"), format!("PASSWORD={IN_FILE}\n")).unwrap();
    fs::write(root.join("main.txt"), "nothing secret\n").unwrap();
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .current_dir(&root)
            .args(args)
            .status();
        assert!(done.unwrap().success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    // Nobody listens there.
    let address = format!("https://ann:{IN_ADDRESS}@127.0.0.1:9/shop.git");
    git(&["remote", "add", "origin", &address]);

    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.indexers = vec![Arc::new(TextIndexer::default())];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();

    // A run that is given a secret and prints it, and one that prints a
    // token nobody told Sorite of.
    let program = fake_proc().to_string_lossy().into_owned();
    let mut task = TaskConfig::custom("print", TaskAction::Run, &program);
    if let TaskCommand::Custom { args, .. } = &mut task.command {
        *args = vec!["getenv".into(), "SHOP_KEY".into(), "SHOP_PLAIN".into()];
    }
    let variable = |name: &str, value: &str, secret| EnvOverride {
        name: name.into(),
        value: value.into(),
        secret,
    };
    task.env = vec![
        variable("SHOP_KEY", IN_VARIABLE, true),
        variable("SHOP_PLAIN", PRINTED, false),
    ];
    let task = ide.add_custom_task(task).unwrap();
    let run = ide.run_task(&task).unwrap();
    until(&mut ide, "the run", |ide| {
        !ide.task_run(run).unwrap().state.is_active()
    });
    let printed = ide.task_output(run, OutputStream::Stdout).unwrap();
    assert!(printed.contains("SHOP_KEY=***"), "{printed}");

    // A fetch that fails, with the password in the address.
    ide.vcs_activate();
    until(&mut ide, "the repository", |ide| {
        !ide.vcs_discovering() && ide.vcs_repositories().len() == 1
    });
    let target = ide.vcs_operations(&root)[0].target.clone();
    let fetch = OperationRequest::new("git.fetch").arg("remote", "origin");
    let plan = ide.vcs_plan_operation(&target, fetch).unwrap();
    let run = ide.vcs_run_operation(plan.id, true).unwrap();
    until(&mut ide, "the fetch", |ide| {
        let state = ide.vcs_operation_run(run).map(|r| &r.state);
        !matches!(state, None | Some(RunState::Running { .. }))
    });
    let shown = format!("{:?}", ide.vcs_operation_run(run).unwrap());
    assert!(!shown.contains(IN_ADDRESS), "{shown}");

    // The index is made; a search still finds what is in the file.
    until(&mut ide, "the index", Ide::indexing_idle);
    let query = SearchQuery {
        pattern: "PASSWORD".into(),
        ..SearchQuery::default()
    };
    ide.search_workspace(&query, SearchLimits::default())
        .unwrap();
    until(&mut ide, "the search", |ide| {
        matches!(ide.search_state(), SearchState::Done(_))
    });
    let SearchState::Done(found) = ide.search_state() else {
        unreachable!()
    };
    assert_eq!(found.hits.len(), 1);
    ide.shutdown();
    drop(ide);

    let secrets = [IN_ADDRESS, IN_VARIABLE, IN_FILE, PRINTED];
    let log = LOG.lock().unwrap().join("\n");
    assert!(!log.is_empty(), "nothing was logged");
    let mut wrong = Vec::new();
    for secret in secrets {
        if holds(log.as_bytes(), secret) {
            let line = log.lines().find(|l| holds(l.as_bytes(), secret));
            wrong.push(format!("the log: {line:?}"));
        }
    }
    let mut stored = Vec::new();
    files(&config, &mut stored);
    assert!(stored.len() > 2, "{stored:?}");
    for file in &stored {
        let bytes = fs::read(file).unwrap();
        for secret in secrets {
            if holds(&bytes, secret) {
                wrong.push(format!("{}: {secret}", file.display()));
            }
        }
    }
    // Where the person entered it: the settings keep a value that was not
    // marked as a secret.
    wrong.retain(|w| !(w.contains(PRINTED) && w.contains("tasks")));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
