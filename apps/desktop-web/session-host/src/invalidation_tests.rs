//! PF-004: every change the old fingerprints saw is marked by the core.
//!
//! Each test drives a subsystem through a pseudo-random sequence of
//! operations on the owner thread. After every step it polls the core and
//! compares the subsystem's former fingerprint (kept under `cfg(test)`)
//! with the invalidations the core marked. A change the fingerprint saw
//! must be marked in the same poll or, for changes made by worker threads
//! while the step ran, in the next one: never missed.

use std::time::{Duration, Instant};

use ide_core::invalidations::Invalidation;

use crate::owner::{Owner, OwnerHandle, OwnerOptions};

pub(crate) struct Harness {
    pub _dir: tempfile::TempDir,
    pub owner: OwnerHandle,
    pub g: String,
}

pub(crate) fn harness(setup: impl FnOnce(&std::path::Path)) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    setup(&ws);
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    Harness {
        _dir: dir,
        owner,
        g,
    }
}

/// Fingerprint versus marks for one subsystem.
pub(crate) struct Watch<F> {
    fingerprint: F,
    wanted: fn(&Invalidation) -> bool,
    seen: u64,
    /// A change the fingerprint saw without a mark yet (worker race).
    owed: Option<usize>,
    pub marks: usize,
    pub changes: usize,
}

impl<F: Fn(&Owner) -> u64> Watch<F> {
    pub fn new(o: &Owner, fingerprint: F, wanted: fn(&Invalidation) -> bool) -> Self {
        let seen = fingerprint(o);
        Self {
            fingerprint,
            wanted,
            seen,
            owed: None,
            marks: 0,
            changes: 0,
        }
    }

    /// Poll the core once and check: a fingerprint change owed from an
    /// earlier round must be marked now; a new one may be marked now or
    /// next round.
    pub fn check(&mut self, o: &mut Owner, step: usize) {
        let _ = o.ide.poll(Instant::now());
        let marked = o
            .ide
            .take_invalidations()
            .iter()
            .any(|v| (self.wanted)(v) || matches!(v, Invalidation::Resync { .. }));
        let now = (self.fingerprint)(o);
        let changed = now != self.seen;
        self.seen = now;
        if marked {
            self.marks += 1;
            self.owed = None;
        }
        if let Some(at) = self.owed.take() {
            panic!("a change seen at step {at} was never marked (step {step})");
        }
        if changed {
            self.changes += 1;
            if !marked {
                self.owed = Some(step);
            }
        }
    }

    /// Keep checking until no change is owed and nothing moved for a while.
    pub fn settle(&mut self, o: &mut Owner, step: usize, quiet: Duration) {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut still_since = Instant::now();
        loop {
            let before = (self.changes, self.owed.is_some());
            std::thread::sleep(Duration::from_millis(20));
            self.check(o, step);
            if (self.changes, self.owed.is_some()) != before {
                still_since = Instant::now();
            }
            if self.owed.is_none() && still_since.elapsed() >= quiet {
                return;
            }
            assert!(Instant::now() < deadline, "did not settle at step {step}");
        }
    }
}

/// A small deterministic generator (no dependency).
pub(crate) struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

#[cfg(unix)]
#[test]
fn every_task_change_is_marked() {
    use ide_core::languages::provider::TaskAction;
    use ide_core::tasks::TaskConfig;
    let h = harness(|ws| {
        std::fs::write(
            ws.join("Cargo.toml"),
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
    });
    h.owner
        .call_blocking(&h.g, |o| {
            o.ide.set_workspace_trust(true).unwrap();
            let mut w = Watch::new(
                o,
                |o| o.tasks_fingerprint(),
                |v| matches!(v, Invalidation::Tasks),
            );
            let mut rng = Rng(11);
            let mut ids = Vec::new();
            let mut runs = Vec::new();
            for step in 0..60 {
                match rng.below(7) {
                    0 => {
                        let mut c =
                            TaskConfig::custom(format!("t{step}"), TaskAction::Run, "/bin/sh");
                        if let ide_core::tasks::TaskCommand::Custom { args, .. } = &mut c.command {
                            *args = vec![
                                "-c".into(),
                                format!("echo out{step}; echo err >&2; sleep 0.0{}", step % 5),
                            ];
                        }
                        ids.push(o.ide.add_custom_task(c).unwrap());
                    }
                    1 if !ids.is_empty() => {
                        let id = ids[rng.below(ids.len() as u64) as usize].clone();
                        if let Ok(run) = o.ide.run_task(&id) {
                            runs.push(run);
                        }
                    }
                    2 if !runs.is_empty() => {
                        o.ide
                            .cancel_task(runs[rng.below(runs.len() as u64) as usize]);
                    }
                    3 if !ids.is_empty() => {
                        let id = ids[rng.below(ids.len() as u64) as usize].clone();
                        let mut c = o.ide.task_config(&id).unwrap().clone();
                        c.label = format!("renamed {step}");
                        o.ide.update_task(c).unwrap();
                    }
                    4 if ids.len() > 2 => {
                        let id = ids.remove(rng.below(ids.len() as u64) as usize);
                        o.ide.remove_custom_task(&id).unwrap();
                    }
                    5 => {
                        let _ = o.ide.request_projects();
                    }
                    _ => {}
                }
                w.check(o, step);
            }
            w.settle(o, 60, Duration::from_millis(400));
            assert!(
                w.changes > 10,
                "the sequence must change things: {}",
                w.changes
            );
            Ok(())
        })
        .unwrap();
}

#[cfg(unix)]
#[test]
fn every_terminal_change_is_marked() {
    let h = harness(|_| {});
    h.owner
        .call_blocking(&h.g, |o| {
            o.ide.set_workspace_trust(true).unwrap();
            let mut w = Watch::new(
                o,
                |o| o.terminals_fingerprint(),
                |v| matches!(v, Invalidation::Terminals | Invalidation::Terminal { .. }),
            );
            let mut rng = Rng(5);
            let mut open = Vec::new();
            for step in 0..40 {
                match rng.below(6) {
                    0 if open.len() < 3 => {
                        open.push(o.ide.open_terminal(24, 80).unwrap());
                    }
                    1 if !open.is_empty() => {
                        let id = open[rng.below(open.len() as u64) as usize];
                        if let Some(t) = o.ide.terminal(id) {
                            let _ = t.write(format!("echo step{step}\n").as_bytes());
                        }
                    }
                    2 if !open.is_empty() => {
                        let id = open[rng.below(open.len() as u64) as usize];
                        if let Some(t) = o.ide.terminal(id) {
                            t.resize(20 + step as u16 % 10, 80);
                        }
                    }
                    3 if !open.is_empty() => {
                        let id = open[rng.below(open.len() as u64) as usize];
                        if let Some(t) = o.ide.terminal(id) {
                            let _ = t.write(b"exit\n");
                        }
                    }
                    4 if !open.is_empty() => {
                        let id = open.remove(rng.below(open.len() as u64) as usize);
                        o.ide.close_terminal(id);
                    }
                    _ => {}
                }
                w.settle(o, step, Duration::from_millis(60));
            }
            assert!(
                w.changes > 5,
                "the sequence must change things: {}",
                w.changes
            );
            Ok(())
        })
        .unwrap();
}

fn fake_adapter() -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-dap{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-debug", "--bin", "ide-fake-dap"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

#[test]
fn every_debugger_change_is_marked() {
    use ide_core::languages::provider::{DebugRequest, Invocation, LaunchPlan};
    use ide_core::text::EditCommand;
    let adapter = fake_adapter();
    let h = harness(|ws| {
        std::fs::write(ws.join("program.txt"), "a = 1\nb = 2\nc = 3\nprint(c)\n").unwrap();
    });
    h.owner
        .call_blocking(&h.g, move |o| {
            o.ide.set_workspace_trust(true).unwrap();
            let root = o.ide.workspace().unwrap().root().to_path_buf();
            let program = root.join("program.txt");
            let plan = LaunchPlan {
                adapter: Invocation {
                    program: adapter,
                    args: Vec::new(),
                    cwd: root.clone(),
                    env: Default::default(),
                },
                adapter_id: "fake".into(),
                request: DebugRequest::Launch {
                    program: program.clone(),
                    args: Vec::new(),
                },
                arguments: serde_json::json!({ "program": program }),
                cwd: root.clone(),
                locals_without_side_effects: false,
            };
            let mut w = Watch::new(
                o,
                |o| o.debug_fingerprint(),
                |v| matches!(v, Invalidation::Debug),
            );
            o.ide.toggle_breakpoint(&program, 2).unwrap();
            o.ide.toggle_breakpoint(&program, 4).unwrap();
            let mut rng = Rng(3);
            let mut doc = None;
            for step in 0..50 {
                match rng.below(10) {
                    0 => {
                        let _ = o.ide.start_debugging(plan.clone(), "program");
                    }
                    1 => {
                        let _ = o.ide.debug_continue();
                    }
                    2 => {
                        let _ = o.ide.debug_step_over();
                    }
                    3 => {
                        let scopes: Vec<i64> = o
                            .ide
                            .debug_session()
                            .map(|s| s.scopes().iter().map(|s| s.reference).collect())
                            .unwrap_or_default();
                        if let Some(r) = scopes.first() {
                            let _ = o.ide.debug_expand(*r);
                        }
                    }
                    4 => {
                        let _ = o.ide.debug_add_watch("a");
                    }
                    5 => {
                        let frames: Vec<i64> = o
                            .ide
                            .debug_session()
                            .map(|s| s.frames().iter().map(|f| f.id).collect())
                            .unwrap_or_default();
                        if let Some(f) = frames.last() {
                            let _ = o.ide.debug_select_frame(*f);
                        }
                    }
                    6 => {
                        if doc.is_none() {
                            doc = o.ide.open_file(&program).ok();
                        }
                        if let Some(d) = doc {
                            o.ide.edit(d, EditCommand::Insert("# ".into()));
                        }
                    }
                    7 => {
                        std::fs::write(&program, format!("a = {step}\nb = 2\nc = 3\nprint(c)\n"))
                            .unwrap();
                    }
                    8 => o.ide.debug_stop(),
                    _ => o.ide.set_prediction_enabled(step % 2 == 0),
                }
                w.settle(o, step, Duration::from_millis(80));
            }
            assert!(
                w.changes > 10,
                "the sequence must change things: {}",
                w.changes
            );
            Ok(())
        })
        .unwrap();
}
