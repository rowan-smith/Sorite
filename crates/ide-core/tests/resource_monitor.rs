//! The resource monitor against real processes: a hidden monitor starts
//! no sampler, a shown one attributes a task's whole tree and a terminal's
//! shell to their owners, controls go through the owners and touch nothing
//! else, and a stale control is refused. Linux reads every process from
//! `/proc`; Windows reads each supervised tree through its job object and
//! each confirmed member's memory through E-06; macOS walks this
//! process's children through E-06 (approved 2026-12-16).
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::provider::TaskAction;
use ide_core::resource_monitor::{
    MemoryMeasure, ResourceAction, ResourceKind, ResourceView, Sampling,
};
use ide_core::tasks::{RunId, RunState, TaskCommand, TaskConfig};
use ide_core::{Ide, IdeOptions};

fn fake_proc() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-proc{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-process", "--bin", "ide-fake-proc"])
            .args((!cfg!(debug_assertions)).then_some("--release"))
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    fs::create_dir_all(&root).unwrap();
    Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    }
}

fn trusted(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn tree_task(ide: &mut Ide) -> RunId {
    let mut config = TaskConfig::custom("tree", TaskAction::Run, fake_proc().to_string_lossy());
    if let TaskCommand::Custom { args, .. } = &mut config.command {
        *args = vec!["tree".into()];
    }
    let task = ide.add_custom_task(config).unwrap();
    let run = ide.run_task(&task).unwrap();
    wait(ide, "the task's tree", |ide| {
        ide.task_output(run, ide_core::languages::provider::OutputStream::Stdout)
            .is_some_and(|o| o.contains("pids "))
    });
    run
}

#[cfg(target_os = "linux")]
fn alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|s| !s.split_whitespace().nth(2).is_some_and(|st| st == "Z"))
}

/// Wait for a sample taken after `after` that `done` accepts.
fn sample_where(
    ide: &mut Ide,
    what: &str,
    after: Instant,
    mut done: impl FnMut(&ResourceView) -> bool,
) -> ResourceView {
    // On a failure: what the last sample held, and how many there were.
    struct Last(Option<String>, usize);
    impl Drop for Last {
        fn drop(&mut self) {
            if std::thread::panicking() {
                eprintln!("{} fresh looks; the last: {:?}", self.1, self.0);
            }
        }
    }
    let mut found = None;
    let mut last = Last(None, 0);
    wait(ide, what, |ide| {
        let view = ide.resource_view();
        let fresh = view.sample.as_ref().is_some_and(|s| s.taken > after);
        if fresh && done(&view) {
            found = Some(view);
            true
        } else {
            if fresh {
                last.0 = view.sample.as_ref().map(|s| {
                    let rows = s.rows.iter();
                    let rows: Vec<_> = rows
                        .map(|r| (r.kind, r.label.clone(), r.processes, r.pids.clone()))
                        .collect();
                    let terminals: Vec<_> = ide
                        .terminals()
                        .iter()
                        .filter_map(|(id, _)| ide.terminal(*id))
                        .map(|t| (t.program().to_owned(), t.pid(), t.exit(), t.contents()))
                        .collect();
                    format!(
                        "{rows:?}, unavailable {:?}, {:?}; terminals {terminals:?}",
                        s.unavailable, s.cost
                    )
                });
                last.1 += 1;
                ide.refresh_resources();
            }
            false
        }
    });
    found.unwrap()
}

#[test]
fn a_hidden_monitor_takes_no_samples() {
    let f = fixture();
    let mut ide = trusted(&f);
    for _ in 0..20 {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    let view = ide.resource_view();
    assert_eq!(view.sampling, Sampling::Off);
    assert!(view.sample.is_none());
    assert_eq!(
        ide.resource_samplers_started(),
        0,
        "no sampler while hidden"
    );
    assert!(!ide.resource_sampler_running());
    // In-process work is read from the counters when asked, without a
    // sampler.
    assert!(view.in_process.iter().any(|r| r.id == "processes"));
    assert!(
        view.in_process
            .iter()
            .all(|r| r.cpu_percent.is_none() && r.memory.pss_kib.is_none() && r.processes == 0)
    );

    // Shown, then hidden: the sampler stops and nothing more arrives.
    ide.set_resource_monitor_visible(true);
    assert!(ide.resource_sampler_running());
    wait(&mut ide, "a first sample", |ide| {
        ide.resource_view().sample.is_some()
    });
    // A status bar reads the monitor's totals; it never samples itself.
    let summary = ide.resource_summary().expect("totals while sampling");
    if cfg!(any(target_os = "linux", target_os = "macos", windows)) {
        // macOS reads through E-06 since its integration (2026-12-16).
        assert!(summary.processes >= 1);
    } else {
        // No per-process reader here yet: nothing is counted, and the
        // sample says so instead of showing zeros as figures.
        assert_eq!(summary.processes, 0);
        let sample = ide.resource_view().sample.unwrap();
        assert!(!sample.limitations.is_empty());
    }
    if cfg!(target_os = "linux") {
        // Not always in the first sample: while a process of another test
        // ends, its memory cannot be read, and then there is no total.
        wait(&mut ide, "a total", |ide| {
            ide.resource_summary()
                .and_then(|s| s.headline())
                .is_some_and(|(m, _)| m == MemoryMeasure::Pss)
        });
    }
    ide.set_resource_monitor_visible(false);
    assert!(!ide.resource_sampler_running(), "hiding stops the sampler");
    assert!(
        ide.resource_summary().is_none(),
        "no totals while hidden: nothing samples for them"
    );
    let last = ide.resource_view().sample.unwrap().cost.samples;
    for _ in 0..20 {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(ide.resource_view().sample.unwrap().cost.samples, last);
    assert_eq!(ide.resource_samplers_started(), 1);

    // Sampling while hidden is the person's choice, and saved.
    ide.set_resource_sampling_when_hidden(true).unwrap();
    assert_eq!(ide.resource_view().sampling, Sampling::WhenHidden);
    assert!(ide.resource_sampler_running());
    assert!(ide.resource_summary().is_some(), "the opt-in shows totals");
    ide.set_resource_sampling_when_hidden(false).unwrap();
    assert!(!ide.resource_sampler_running());
}

/// P4-040: two views read the same sampler. Hiding one never takes the
/// samples from the other, and hiding both ends them.
#[test]
fn two_views_share_one_sampler_until_both_are_hidden() {
    let f = fixture();
    let mut ide = trusted(&f);
    ide.set_resource_monitor_visible(true);
    ide.set_extension_resources_visible(true);
    assert_eq!(ide.resource_samplers_started(), 1);
    wait(&mut ide, "a first sample", |ide| {
        ide.resource_view().sample.is_some()
    });
    for shown in [false, true, false] {
        ide.set_resource_monitor_visible(shown);
        assert!(ide.resource_sampler_running(), "the other view shows it");
    }
    let seen = ide.resource_view().sample.unwrap().cost.samples;
    wait(&mut ide, "samples for the view that is left", |ide| {
        ide.resource_view()
            .sample
            .is_some_and(|s| s.cost.samples > seen)
    });
    assert_eq!(ide.resource_samplers_started(), 1, "one for both");
    ide.set_extension_resources_visible(false);
    assert!(!ide.resource_sampler_running());
}

/// Windows: a task's job reports its whole tree (CPU once, on the first
/// process), memory is named working set and private commit (never PSS)
/// and is not summed over processes it was not read for, terminals are
/// reported as unmeasured, and an ended task's row goes.
#[cfg(windows)]
#[test]
fn job_trees_are_attributed_with_windows_measures() {
    let f = fixture();
    let mut ide = trusted(&f);
    let _terminal = ide.open_terminal(24, 80).unwrap();
    let run = tree_task(&mut ide);
    let started = Instant::now();
    ide.set_resource_monitor_visible(true);
    let view =
        sample_where(&mut ide, "a task row with CPU for its job", started, |v| {
            v.sample.as_ref().unwrap().rows.iter().any(|r| {
                r.kind == ResourceKind::Task && r.processes >= 2 && r.cpu_percent.is_some()
            })
        });
    let sample = view.sample.unwrap();
    assert!(sample.unavailable.is_none(), "{:?}", sample.unavailable);
    assert_eq!(
        sample.measures,
        [MemoryMeasure::PrivateCommit, MemoryMeasure::WorkingSet]
    );
    let sorite = sample
        .rows
        .iter()
        .find(|r| r.kind == ResourceKind::Sorite)
        .unwrap();
    assert!(
        sorite.memory.private_commit_kib.is_some_and(|k| k > 0),
        "{sorite:?}"
    );
    assert!(
        sorite.memory.working_set_kib.is_some_and(|k| k > 0),
        "{sorite:?}"
    );
    // Own CPU time through E-06 (the first sample has no earlier one to
    // compare with, so a later sample carries the figure).
    let task = sample
        .rows
        .iter()
        .find(|r| r.kind == ResourceKind::Task)
        .unwrap();
    assert_eq!(task.actions, vec![ResourceAction::CancelTask(run)]);
    assert_eq!(task.memory.working_set_kib, None, "no working-set sum");
    // Every member's private commit is read (E-06, confirmed in the job
    // after opening), so the row sums it.
    assert!(
        task.memory.private_commit_kib.is_some_and(|k| k > 0),
        "{task:?} {:?}",
        sample.limitations
    );
    for row in &sample.rows {
        assert_eq!(row.memory.pss_kib, None, "nothing is labelled PSS");
        assert_eq!(row.memory.private_kib, None);
    }
    // The terminal's shell is not in a job: its row is unmeasured, so no
    // total claims to be complete.
    assert_eq!(sample.total.private_commit_kib, None, "no partial total");
    assert!(
        !sample.limitations.iter().any(|l| l.contains("own CPU")),
        "{:?}",
        sample.limitations
    );
    assert!(
        sample.limitations.iter().any(|l| l.contains("terminals")),
        "{:?}",
        sample.limitations
    );
    let counted: usize = sample.rows.iter().map(|r| r.processes).sum();
    assert_eq!(counted, sample.processes);
    // A later sample carries Sorite's own CPU, and the task's CPU is the
    // job's total, counted once on its first process.
    let later = Instant::now();
    let view = sample_where(&mut ide, "own CPU", later, |v| {
        let s = v.sample.as_ref().unwrap();
        s.rows
            .iter()
            .any(|r| r.kind == ResourceKind::Sorite && r.cpu_percent.is_some())
    });
    let sample = view.sample.unwrap();
    let task = sample
        .rows
        .iter()
        .find(|r| r.kind == ResourceKind::Task)
        .unwrap();
    assert!(task.cpu_percent.is_some(), "{task:?}");

    ide.resource_action(&ResourceAction::CancelTask(run))
        .unwrap();
    wait(&mut ide, "the task to end", |ide| {
        !ide.task_run(run).unwrap().state.is_active()
    });
    let after = Instant::now();
    sample_where(&mut ide, "a sample without the task", after, |v| {
        !v.sample
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .any(|r| r.kind == ResourceKind::Task)
    });
}

/// macOS through E-06: this process and its children are walked, each
/// child confirmed as still the listed process when read; macOS measures
/// only; a task's tree and a terminal's shell are attributed to their
/// owners; nothing unrelated is counted.
#[cfg(target_os = "macos")]
#[test]
fn child_trees_are_attributed_with_macos_measures() {
    let f = fixture();
    let mut ide = trusted(&f);
    let terminal = ide.open_terminal(24, 80).unwrap();
    let shell = ide.terminal(terminal).unwrap().pid().unwrap();
    let run = tree_task(&mut ide);
    let started = Instant::now();
    ide.set_resource_monitor_visible(true);
    let view = sample_where(&mut ide, "a task tree and a terminal", started, |v| {
        let rows = &v.sample.as_ref().unwrap().rows;
        rows.iter()
            .any(|r| r.kind == ResourceKind::Task && r.processes >= 2)
            && rows.iter().any(|r| r.kind == ResourceKind::Terminal)
    });
    let sample = view.sample.unwrap();
    assert!(sample.unavailable.is_none(), "{:?}", sample.unavailable);
    assert_eq!(
        sample.measures,
        [MemoryMeasure::PhysFootprint, MemoryMeasure::Rss]
    );
    let sorite = sample
        .rows
        .iter()
        .find(|r| r.kind == ResourceKind::Sorite)
        .unwrap();
    assert_eq!(sorite.pids, vec![std::process::id()]);
    assert!(
        sorite.memory.phys_footprint_kib.is_some_and(|k| k > 0),
        "{sorite:?}"
    );
    for row in &sample.rows {
        assert_eq!(row.memory.pss_kib, None, "nothing is labelled PSS");
        assert_eq!(row.memory.working_set_kib, None);
        assert_eq!(row.memory.private_commit_kib, None);
    }
    let task = sample
        .rows
        .iter()
        .find(|r| r.kind == ResourceKind::Task)
        .unwrap();
    assert_eq!(task.actions, vec![ResourceAction::CancelTask(run)]);
    assert_eq!(task.memory.rss_kib, None, "no RSS sum over a tree");
    let term = sample
        .rows
        .iter()
        .find(|r| r.kind == ResourceKind::Terminal)
        .unwrap();
    assert_eq!(term.pids[0], shell);
    // Every process is ours: in exactly one row, and none is "Other".
    let counted: usize = sample.rows.iter().map(|r| r.processes).sum();
    assert_eq!(counted, sample.processes);
    assert!(sample.cost.processes_read >= 4);
    // A later sample carries CPU for this process.
    let later = Instant::now();
    sample_where(&mut ide, "own CPU", later, |v| {
        v.sample
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .any(|r| r.kind == ResourceKind::Sorite && r.cpu_percent.is_some())
    });
    // After the task ends, its processes leave the walk.
    ide.resource_action(&ResourceAction::CancelTask(run))
        .unwrap();
    wait(&mut ide, "the task to end", |ide| {
        !ide.task_run(run).unwrap().state.is_active()
    });
    let after = Instant::now();
    sample_where(&mut ide, "a sample without the task", after, |v| {
        !v.sample
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .any(|r| r.kind == ResourceKind::Task)
    });
    ide.shutdown();
}

#[cfg(target_os = "linux")]
#[test]
fn owned_trees_are_attributed_and_controls_reach_only_their_owner() {
    let f = fixture();
    let mut ide = trusted(&f);
    let terminal = ide.open_terminal(24, 80).unwrap();
    let shell = ide.terminal(terminal).unwrap().pid().unwrap();
    let run = tree_task(&mut ide);
    let started = Instant::now();
    ide.set_resource_monitor_visible(true);

    let view = sample_where(
        &mut ide,
        "a task row with its child and grandchild",
        started,
        |v| {
            let rows = &v.sample.as_ref().unwrap().rows;
            rows.iter()
                .any(|r| r.kind == ResourceKind::Task && r.processes >= 2)
                && rows.iter().any(|r| r.kind == ResourceKind::Terminal)
        },
    );
    let sample = view.sample.unwrap();
    assert!(sample.unavailable.is_none());
    assert_eq!(
        sample.measures,
        [
            MemoryMeasure::Pss,
            MemoryMeasure::Private,
            MemoryMeasure::Rss
        ]
    );
    assert!(sample.limitations.is_empty(), "{:?}", sample.limitations);
    let sorite = sample
        .rows
        .iter()
        .find(|r| r.kind == ResourceKind::Sorite)
        .unwrap();
    assert_eq!(sorite.pids, vec![std::process::id()]);
    assert!(sorite.memory.pss_kib.is_some_and(|k| k > 0), "{sorite:?}");
    let task = sample
        .rows
        .iter()
        .find(|r| r.kind == ResourceKind::Task)
        .unwrap();
    assert_eq!(task.label, "tree");
    assert_eq!(task.actions, vec![ResourceAction::CancelTask(run)]);
    assert_eq!(task.memory.rss_kib, None, "no RSS sum over a tree");
    let term = sample
        .rows
        .iter()
        .find(|r| r.kind == ResourceKind::Terminal)
        .unwrap();
    assert_eq!(term.pids[0], shell);
    assert_eq!(term.actions, vec![ResourceAction::CloseTerminal(terminal)]);
    // Every process read is in exactly one row, and the rows' PSS adds up
    // to the total (shared pages counted once).
    let counted: usize = sample.rows.iter().map(|r| r.processes).sum();
    assert_eq!(counted, sample.processes);
    if sample.rows.iter().all(|r| r.memory.pss_kib.is_some()) {
        let sum: u64 = sample.rows.iter().filter_map(|r| r.memory.pss_kib).sum();
        assert_eq!(Some(sum), sample.total.pss_kib);
    }
    assert!(sample.cost.processes_read >= 4);

    // Cancelling the task through the monitor ends the task's tree only.
    let task_pids = task.pids.clone();
    ide.resource_action(&ResourceAction::CancelTask(run))
        .unwrap();
    wait(&mut ide, "the task to end", |ide| {
        !ide.task_run(run).unwrap().state.is_active()
    });
    assert_eq!(ide.task_run(run).unwrap().state, RunState::Cancelled);
    wait(&mut ide, "the task's processes to go", |_| {
        task_pids.iter().all(|p| !alive(*p))
    });
    assert!(alive(shell), "the terminal's shell is untouched");
    assert!(alive(std::process::id()));

    // A control whose owner no longer has it is refused.
    let err = ide
        .resource_action(&ResourceAction::CancelTask(run))
        .unwrap_err();
    assert!(err.contains("no longer running"), "{err}");
    let err = ide
        .resource_action(&ResourceAction::StopDebugSession(77))
        .unwrap_err();
    assert!(err.contains("ended"), "{err}");

    // Closing the terminal goes through the terminal's owner.
    ide.resource_action(&ResourceAction::CloseTerminal(terminal))
        .unwrap();
    assert!(ide.terminal(terminal).is_none());
    wait(&mut ide, "the shell to go", |_| !alive(shell));
    let after = Instant::now();
    let view = sample_where(&mut ide, "a sample without them", after, |v| {
        !v.sample
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .any(|r| matches!(r.kind, ResourceKind::Task | ResourceKind::Terminal))
    });
    // The second and later samples carry CPU.
    let sample = view.sample.unwrap();
    assert!(sample.cost.samples >= 2);
    assert!(sample.total_cpu_percent.is_some());
    ide.shutdown();
}

/// P4-037A: a task's samples are kept from the one sampler, with the process
/// Sorite started told apart from those below it; nothing is kept while the
/// monitor is hidden, and the end of the task is noticed then too.
#[test]
fn a_programs_history_comes_from_the_monitors_own_samples() {
    use ide_core::program_history::ProgramId;
    let f = fixture();
    let mut ide = trusted(&f);
    let run = tree_task(&mut ide);
    assert!(ide.program_histories().is_empty(), "nothing is sampled yet");
    ide.set_resource_monitor_visible(true);
    let samples = |ide: &Ide| {
        (ide.program_histories().iter())
            .find(|p| p.id == ProgramId::Task(run))
            .map_or(0, |p| p.points().len())
    };
    wait(&mut ide, "two samples of the task", |ide| {
        let n = samples(ide);
        if n == 1 {
            ide.refresh_resources();
        }
        n >= 2
    });
    assert_eq!(ide.resource_samplers_started(), 1);
    let program = &ide.program_histories()[0];
    assert_eq!(program.label, "tree");
    assert_eq!(
        program
            .processes
            .iter()
            .filter(|p| p.started_by_sorite)
            .count(),
        1
    );
    assert!(program.processes[0].started_by_sorite);
    let last = program.last().unwrap();
    assert_eq!(last.all.processes, last.below.processes + 1);
    assert!(
        last.below.processes >= 1,
        "its child: {:?}",
        program.processes
    );
    assert_eq!(
        program.processes.len(),
        last.all.processes as usize,
        "{:?}",
        program.processes
    );
    if cfg!(target_os = "linux") {
        assert!(last.all.memory.pss_kib > last.below.memory.pss_kib);
        assert!(program.peaks.all.memory.pss_kib >= last.all.memory.pss_kib);
    }

    // Hidden: no sample is added, and the end is noticed all the same.
    ide.set_resource_monitor_visible(false);
    ide.poll(Instant::now());
    let kept = samples(&ide);
    ide.cancel_task(run);
    wait(&mut ide, "the end of the task", |ide| {
        ide.program_histories()[0].ended.is_some()
    });
    assert_eq!(samples(&ide), kept);
    assert!(ide.program_histories()[0].processes.is_empty());
    let points: Vec<_> = ide.program_histories()[0].points().copied().collect();
    assert!(points.windows(2).all(|w| w[0].at < w[1].at));
    ide.clear_ended_programs();
    assert!(ide.program_histories().is_empty());
}

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// A workspace whose Rust files are served by the fake language server.
fn with_server(f: &Fixture) -> Ide {
    use ide_core::languages::LanguageId;
    use ide_core::languages::lsp::ServerConfig;
    fs::write(f.root.join("main.rs"), "fn main() {}\n").unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "rust-analyzer".into(),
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
            readiness: ide_core::languages::lsp::ServerReadiness::Running,
        }),
    )];
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide
}

fn service_pid(ide: &Ide) -> Option<u32> {
    ide.service_statuses().into_iter().find_map(|s| s.pid)
}

#[cfg(target_os = "linux")]
#[test]
fn language_services_restart_and_unload_through_their_owner() {
    use ide_core::notifications::NotificationTarget;
    use ide_core::text::EditCommand;
    let f = fixture();
    let mut ide = with_server(&f);
    let doc = ide.open_file(&f.root.join("main.rs")).unwrap();
    wait(&mut ide, "the server", |ide| service_pid(ide).is_some());
    let first = service_pid(&ide).unwrap();
    let started = Instant::now();
    ide.set_resource_monitor_visible(true);
    let view = sample_where(&mut ide, "the service row", started, |v| {
        v.sample
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .any(|r| r.kind == ResourceKind::LanguageService)
    });
    let row = view
        .sample
        .unwrap()
        .rows
        .into_iter()
        .find(|r| r.kind == ResourceKind::LanguageService)
        .unwrap();
    assert_eq!((row.label.as_str(), row.pids[0]), ("rust-analyzer", first));
    assert!(
        row.facts
            .iter()
            .any(|(k, v)| k == "Open documents" && v == "1")
    );
    let [restart, unload] = &row.actions[..] else {
        panic!("{:?}", row.actions)
    };
    assert!(matches!(restart, ResourceAction::RestartLanguageService(_)));
    assert!(matches!(unload, ResourceAction::UnloadLanguageService(_)));

    // Restart: the owner stops the old server and starts a new one.
    ide.resource_action(restart).unwrap();
    wait(&mut ide, "a new server", |ide| {
        service_pid(ide).is_some_and(|p| p != first)
    });
    wait(&mut ide, "the old server to exit", |_| !alive(first));
    let second = service_pid(&ide).unwrap();
    assert!(alive(std::process::id()));

    // Unload: the owner stops it and detaches its documents.
    ide.resource_action(unload).unwrap();
    wait(&mut ide, "the server to stop", |ide| {
        service_pid(ide).is_none()
    });
    wait(&mut ide, "the process to exit", |_| !alive(second));
    // Unloading lasts: a change that attaches waiting documents (here a
    // new root) does not start the server again behind the user's back.
    let other = f.root.parent().unwrap().join("other-root");
    fs::create_dir_all(&other).unwrap();
    ide.add_roots(vec![other]).unwrap();
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        ide.poll(Instant::now());
        let statuses = ide.service_statuses();
        assert!(
            statuses
                .iter()
                .all(|s| !matches!(s.state.label(), "starting" | "running")),
            "{statuses:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let err = ide.resource_action(unload).unwrap_err();
    assert!(err.contains("no longer running"), "{err}");

    // A crash is reported with a way to the Resources view.
    ide.restart_language_services();
    wait(&mut ide, "the server again", |ide| {
        service_pid(ide).is_some()
    });
    ide.edit(doc, EditCommand::Type("CRASH_NOW".into()));
    wait(&mut ide, "the crash notification", |ide| {
        ide.notifications_since(0).changed.iter().any(|n| {
            n.text.contains("crashed")
                && n.target == Some(NotificationTarget::View("resources".into()))
        })
    });
    ide.shutdown();
}

/// The cost of one sample with a task tree and a terminal open, printed
/// for the validation ledger on every platform CI runs (advisory: nothing
/// is asserted about the numbers). Run with `--nocapture` to see it.
#[test]
fn sample_cost_is_reported_on_every_platform() {
    let f = fixture();
    let mut ide = trusted(&f);
    let _terminal = ide.open_terminal(24, 80).unwrap();
    let _run = tree_task(&mut ide);
    ide.set_resource_monitor_visible(true);
    wait(&mut ide, "a first sample", |ide| {
        ide.resource_view().sample.is_some()
    });
    let mut walls = Vec::new();
    let mut last = ide.resource_view().sample.unwrap().cost.samples;
    while walls.len() < 30 {
        ide.refresh_resources();
        wait(&mut ide, "a sample", |ide| {
            ide.resource_view().sample.unwrap().cost.samples > last
        });
        let s = ide.resource_view().sample.unwrap();
        last = s.cost.samples;
        walls.push(s.cost.last_sample.as_secs_f64() * 1000.0);
    }
    walls.sort_by(f64::total_cmp);
    let sample = ide.resource_view().sample.unwrap();
    println!(
        "{{\"metric\":\"resource_sample_cost\",\"os\":\"{}\",\"processes_read\":{},\"rows\":{},\"sample_ms_median\":{:.2},\"sample_ms_p95\":{:.2},\"sample_ms_max\":{:.2},\"sampler_cpu_ms\":{:?},\"unavailable\":{:?}}}",
        std::env::consts::OS,
        sample.cost.processes_read,
        sample.rows.len(),
        walls[walls.len() / 2],
        walls[(walls.len() - 1) * 95 / 100], // not a size: a percentile
        walls[walls.len() - 1],
        sample.cost.cpu_ms,
        sample.unavailable,
    );
    ide.set_resource_monitor_visible(false);
    assert!(!ide.resource_sampler_running());
}

/// The monitor's own cost, for the ledger (advisory; prints JSON):
/// `cargo test --release -p ide-core --test resource_monitor -- --ignored
/// --nocapture monitor_overhead`.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "measurement"]
fn monitor_overhead() {
    fn process_ticks() -> u64 {
        let text = fs::read_to_string("/proc/self/stat").unwrap();
        let f: Vec<&str> = text[text.rfind(')').unwrap() + 1..]
            .split_whitespace()
            .collect();
        f[11].parse::<u64>().unwrap() + f[12].parse::<u64>().unwrap()
    }
    fn pss_kib() -> u64 {
        let text = fs::read_to_string("/proc/self/smaps_rollup").unwrap();
        text.lines()
            .find_map(|l| l.strip_prefix("Pss:"))
            .and_then(|v| v.split_whitespace().next()?.parse().ok())
            .unwrap()
    }
    /// Poll like a frontend at 60 turns a second for `secs`; the process's
    /// CPU ticks used.
    fn idle(ide: &mut Ide, secs: u64) -> u64 {
        let before = process_ticks();
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(16));
        }
        process_ticks() - before
    }
    let extra: usize = std::env::var("MONITOR_CHILDREN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let secs: u64 = std::env::var("MONITOR_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    let f = fixture();
    let mut ide = trusted(&f);
    let _terminals: Vec<_> = (0..3).map(|_| ide.open_terminal(24, 80).unwrap()).collect();
    let _run = tree_task(&mut ide);
    let mut children: Vec<_> = (0..extra)
        .map(|_| Command::new("sleep").arg("600").spawn().unwrap())
        .collect();

    let pss_hidden = pss_kib();
    let hidden_ticks = idle(&mut ide, secs);
    assert_eq!(ide.resource_samplers_started(), 0);

    ide.set_resource_monitor_visible(true);
    let visible_ticks = idle(&mut ide, secs);
    let pss_visible = pss_kib();
    let sample = ide.resource_view().sample.unwrap();

    // Back-to-back samples: the cost of one.
    let mut walls = Vec::new();
    let mut last = sample.cost.samples;
    while walls.len() < 50 {
        ide.refresh_resources();
        wait(&mut ide, "a sample", |ide| {
            ide.resource_view().sample.unwrap().cost.samples > last
        });
        let s = ide.resource_view().sample.unwrap();
        last = s.cost.samples;
        walls.push(s.cost.last_sample.as_secs_f64() * 1000.0);
    }
    walls.sort_by(f64::total_cmp);
    let cost = ide.resource_view().sample.unwrap().cost;
    println!(
        "{{\"processes_read\":{},\"rows\":{},\"secs_each\":{secs},\"hidden_cpu_ms\":{},\"visible_cpu_ms\":{},\
\"sampler_cpu_ms_total\":{:?},\"samples_total\":{},\"sample_ms_median\":{:.2},\"sample_ms_p95\":{:.2},\
\"sample_ms_max\":{:.2},\"pss_kib_hidden\":{pss_hidden},\"pss_kib_visible\":{pss_visible}}}",
        cost.processes_read,
        sample.rows.len(),
        hidden_ticks * 10,
        visible_ticks * 10,
        cost.cpu_ms,
        cost.samples,
        walls[walls.len() / 2],
        walls[walls.len() * 95 / 100],
        walls[walls.len() - 1],
    );
    for c in &mut children {
        let _ = c.kill();
        let _ = c.wait();
    }
    ide.shutdown();
}
