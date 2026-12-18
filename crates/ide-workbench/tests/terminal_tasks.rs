//! NF-016: the Run window's task model and the terminal against the core:
//! bounded output reading, and a slow or disconnected workspace that never
//! blocks the view.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::provider::TaskAction;
use ide_core::tasks::{TaskCommand, TaskConfig};
use ide_core::testing::TestTarget;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::tasks::Tasks;
use ide_workbench::model::terminal::Terminals;

struct Rig {
    ide: Ide,
    _root: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("notes.md"), "notes\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Rig {
        ide,
        _root: root,
        _dir: dir,
    }
}

fn task(ide: &mut Ide, label: &str, program: &str, args: &[&str]) -> ide_core::tasks::TaskId {
    let mut config = TaskConfig::custom(label, TaskAction::Run, label);
    config.command = TaskCommand::Custom {
        program: program.into(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
    };
    ide.add_custom_task(config).unwrap()
}

#[cfg(unix)]
#[test]
fn a_flood_of_output_is_read_in_bounded_steps_and_kept_bounded() {
    use ide_workbench::model::tasks::{READ_PER_FRAME, SHOWN_OUTPUT};
    let mut r = rig();
    let id = task(&mut r.ide, "flood", "seq", &["1", "200000"]);
    let run = r.ide.run_task(&id).unwrap();
    let mut tasks = Tasks::default();
    tasks.show_run(run);
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        r.ide.poll(Instant::now());
        let view = tasks.view(&r.ide);
        let finished = view.run().is_some_and(|v| !v.state.is_active());
        let before = tasks.output().map_or(0, |b| b.offset);
        // What this step can read: when the reader falls behind (a slow
        // runner), the core's bounded buffer drops older output and the
        // offset jumps by the dropped bytes, which are not read.
        let skipped = r
            .ide
            .task_output_since(
                run,
                ide_core::languages::provider::OutputStream::Stdout,
                before,
                READ_PER_FRAME,
            )
            .map_or(0, |c| c.skipped);
        let more = tasks.sync_output(&r.ide);
        let after = tasks.output().map_or(0, |b| b.offset);
        assert!(
            after - before <= READ_PER_FRAME as u64 + skipped,
            "one step reads at most its bound"
        );
        if finished && !more {
            break;
        }
        assert!(Instant::now() < end, "the run never finished");
        std::thread::sleep(Duration::from_millis(2));
    }
    let buffer = tasks.output().unwrap();
    assert!(buffer.text.len() <= SHOWN_OUTPUT, "{}", buffer.text.len());
    assert!(buffer.trimmed);
    assert_eq!(buffer.line(buffer.lines() - 1), "200000");
    // The shown text starts at a line: its first line is a whole number.
    assert!(buffer.line(0).parse::<u32>().is_ok() || buffer.line(0).starts_with("[…"));
}

#[test]
fn a_slow_or_disconnected_root_never_blocks_the_views() {
    let mut r = rig();
    let id = task(&mut r.ide, "quick", "true", &[]);
    let root = r.ide.workspace().unwrap().id();
    let remote = TestTarget::attach(&mut r.ide, root, "box");
    remote.set_latency(Duration::from_secs(2));
    let mut tasks = Tasks::default();
    let mut terminals = Terminals::default();
    let mut slowest = Duration::ZERO;
    for _ in 0..50 {
        let t = Instant::now();
        r.ide.poll(Instant::now());
        let _ = tasks.view(&r.ide);
        let _ = tasks.sync_output(&r.ide);
        let _ = terminals.tabs(&r.ide);
        slowest = slowest.max(t.elapsed());
    }
    assert!(slowest < Duration::from_millis(500), "{slowest:?}");

    // Disconnected: nothing starts there, and the reason is given.
    remote.disconnect(&mut r.ide);
    let err = r.ide.open_terminal(24, 80).unwrap_err();
    assert!(!err.is_empty());
    let started = r.ide.run_task(&id);
    let view = tasks.view(&r.ide);
    match started {
        Err(e) => assert!(!e.is_empty()),
        Ok(run) => {
            // Queued runs report the target instead of starting.
            let run = view.runs.iter().find(|v| v.id == run);
            assert!(run.is_some_and(|v| !matches!(v.state, ide_core::tasks::RunState::Running)));
        }
    }
    remote.reconnect(&mut r.ide);
    let _ = tasks.view(&r.ide);
}
