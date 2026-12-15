//! Phase 3 031: profiles taken with a real profiler, Node's built-in V8
//! sampler (`node --cpu-prof`), through a run configuration of kind
//! `profile`. Checks that the hot function is found and opens in the
//! workspace, that a stopped run says why it has no capture, and that a
//! cancelled one leaves nothing behind.
//!
//! Opt-in (`#[ignore]`): `cargo test -p ide-core --test profiling_real --
//! --ignored --test-threads=1`. Without Node the slice says so and stops,
//! unless `PROFILING_REAL_REQUIRED` is set, as the real-toolchains CI job
//! does.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::profiling::{ProfileId, ProfileSource, ProfileState};
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
use ide_core::{Ide, IdeOptions, ProjectsState};

const PACKAGE: &str = r#"{ "name": "busy", "version": "1.0.0", "private": true }"#;

/// `spin` takes nearly all the time; `idle` almost none.
const MAIN: &str = "function spin(n) {
  let x = 0;
  for (let i = 0; i < n; i++) { x = (x * 31 + i) % 1000003; }
  return x;
}
function idle() { return 1; }
const end = Date.now() + Number(process.argv[2] || 600);
let total = 0;
while (Date.now() < end) { total += spin(200000) + idle(); }
if (process.argv[3] === 'wait') { setInterval(() => {}, 1000); }
console.log('done', total > 0);
";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn have_node() -> bool {
    let ok = std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        assert!(
            std::env::var_os("PROFILING_REAL_REQUIRED").is_none(),
            "`node` is needed here"
        );
        eprintln!("`node` not available; skipped");
    }
    ok
}

fn wait(ide: &mut Ide, what: &str, seconds: u64, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {:?}",
            ide.performance_profiles()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A trusted workspace with one JavaScript project and the profile
/// configuration `busy` (`main.js <args>`).
fn open(args: &[&str]) -> (Fixture, Ide) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("busy");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("package.json"), PACKAGE).unwrap();
    fs::write(root.join("main.js"), MAIN).unwrap();
    let f = Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    };
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "project discovery", 60, |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    let project = report
        .projects
        .iter()
        .find(|p| p.language.as_str() == "javascript")
        .unwrap_or_else(|| panic!("no JavaScript project: {:?}", report.projects))
        .id
        .clone();
    let mut config = RunConfiguration::new("busy", "Busy loop", RunKind::Profile);
    config.project = Some(project);
    config.target = Some("main.js".into());
    config.args = args.iter().map(|a| (*a).to_owned()).collect();
    ide.save_run_configuration(config, Scope::Private, None)
        .unwrap();
    (f, ide)
}

fn state(ide: &Ide, id: ProfileId) -> ProfileState {
    ide.performance_profiles()
        .into_iter()
        .find(|p| p.id == id)
        .unwrap()
        .state
}

fn capture_folder(ide: &Ide, id: ProfileId) -> PathBuf {
    ide.profile_capture_folder(id)
        .expect("a profiled run has a private folder")
}

#[test]
#[ignore = "needs Node.js; run with --ignored"]
fn a_node_script_is_profiled_and_its_hot_function_opens_in_the_workspace() {
    if !have_node() {
        return;
    }
    let (f, mut ide) = open(&["600"]);
    let id = ide.profile_run_configuration("busy").unwrap();
    assert_eq!(state(&ide, id), ProfileState::Running);
    let folder = capture_folder(&ide, id);
    assert!(folder.is_dir());
    wait(&mut ide, "the profile", 60, |ide| {
        state(ide, id).is_finished()
    });
    assert_eq!(
        state(&ide, id),
        ProfileState::Ready,
        "{:?}",
        ide.performance_profiles()
    );
    let entry = ide.performance_profiles().pop().unwrap();
    assert_eq!(entry.profiler, "Node --cpu-prof");
    let summary = entry.summary.unwrap();
    assert!(summary.stacks > 50, "{summary:?}");
    assert_eq!(summary.dropped, 0);
    let profile = ide.performance_profile(id).unwrap();
    let top = profile.hotspots(10);
    let spin = top
        .iter()
        .find(|h| profile.frame(h.frame).name == "spin")
        .unwrap_or_else(|| panic!("spin is not hot: {top:?}"));
    // spin holds most of the self time.
    assert!(spin.self_weight * 2 > profile.total(), "{top:?}");
    let (path, line) = ide.profile_frame_location(id, spin.frame).unwrap();
    assert_eq!(path, f.root.join("main.js"));
    assert_eq!(line, Some(1));
    // Node's own frames are never opened as workspace files.
    if let Some(internal) = (0..profile.frames.len() as u32).find(|&i| {
        profile.frame(i).known
            && profile
                .frame(i)
                .file
                .as_deref()
                .is_some_and(|u| u.starts_with("node:"))
    }) {
        assert!(ide.profile_frame_location(id, internal).is_err());
    }
    // Deleting the profile deletes its private capture.
    ide.delete_profile(id).unwrap();
    assert!(!folder.exists());
}

#[test]
#[ignore = "needs Node.js; run with --ignored"]
fn a_stopped_node_profile_says_why_it_has_no_capture_and_a_cancelled_one_leaves_nothing() {
    if !have_node() {
        return;
    }
    let (_f, mut ide) = open(&["100", "wait"]);
    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(&ide, id);
    std::thread::sleep(Duration::from_millis(500));
    ide.stop_profile(id).unwrap();
    wait(&mut ide, "the stopped run", 30, |ide| {
        state(ide, id).is_finished()
    });
    let ProfileState::Failed(why) = state(&ide, id) else {
        panic!("a stopped Node run had a capture: {:?}", state(&ide, id));
    };
    assert!(why.contains("exits by itself"), "{why}");
    assert!(!folder.exists());

    let id = ide.profile_run_configuration("busy").unwrap();
    let folder = capture_folder(&ide, id);
    ide.cancel_profile(id).unwrap();
    assert_eq!(state(&ide, id), ProfileState::Cancelled);
    assert!(!folder.exists());
    assert!(ide.performance_profile(id).is_none());
    // The run itself ends.
    let ProfileSource::Run { run, .. } = ide.performance_profiles().pop().unwrap().source else {
        unreachable!()
    };
    wait(&mut ide, "the cancelled run", 30, |ide| {
        ide.task_run(run).is_none_or(|r| !r.state.is_active())
    });
}
