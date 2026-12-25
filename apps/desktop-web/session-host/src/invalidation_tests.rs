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
    pub owed: Option<usize>,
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
        let marks = o.ide.take_invalidations();
        self.observe(o, step, &marks);
    }

    /// As [`check`](Self::check), against marks drained by the caller.
    pub fn observe(&mut self, o: &Owner, step: usize, marks: &[Invalidation]) {
        let marked = marks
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
                adapter_version: None,
                request: DebugRequest::Launch {
                    program: program.clone(),
                    args: Vec::new(),
                },
                arguments: serde_json::json!({ "program": program }),
                cwd: root.clone(),
                locals_without_side_effects: false,
                transport: ide_core::languages::provider::AdapterTransport::Stdio,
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

#[test]
fn every_search_change_is_marked() {
    use ide_core::search::{SearchLimits, SearchQuery};
    let h = harness(|ws| {
        for i in 0..40 {
            std::fs::write(
                ws.join(format!("f{i}.txt")),
                "needle\nhay\nneedle\n".repeat(i + 1),
            )
            .unwrap();
        }
    });
    h.owner
        .call_blocking(&h.g, |o| {
            let root = o.ide.workspace().unwrap().root().to_path_buf();
            let mut w = Watch::new(
                o,
                |o| o.search_fingerprint(),
                |v| matches!(v, Invalidation::Search),
            );
            let mut rng = Rng(17);
            for step in 0..40 {
                match rng.below(6) {
                    0 | 1 => {
                        let q = SearchQuery::literal(if step % 2 == 0 { "needle" } else { "hay" });
                        let _ = o.ide.search_workspace(&q, SearchLimits::default());
                    }
                    2 => o.ide.cancel_search(),
                    3 => {
                        let _ = o.ide.request_file_list();
                    }
                    4 => {
                        std::fs::write(root.join(format!("new{step}.txt")), "needle\n").unwrap();
                    }
                    _ => {
                        let _ = o.ide.request_workspace_symbols("x");
                    }
                }
                w.settle(o, step, Duration::from_millis(120));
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

#[test]
fn every_diagnostic_change_is_marked() {
    use ide_core::text::EditCommand;
    let h = harness(|ws| {
        for i in 0..3 {
            std::fs::write(ws.join(format!("d{i}.json")), format!("{{\"a\": {i}}}\n")).unwrap();
        }
    });
    h.owner
        .call_blocking(&h.g, |o| {
            let root = o.ide.workspace().unwrap().root().to_path_buf();
            let mut w = Watch::new(
                o,
                |o| o.diagnostics_fingerprint(),
                |v| matches!(v, Invalidation::Diagnostics { .. }),
            );
            let mut rng = Rng(23);
            let mut open = Vec::new();
            for step in 0..60 {
                let pick = rng.below(3) as usize;
                let action = rng.below(7);
                match action {
                    0 | 1 => {
                        if let Ok(d) = o.ide.open_file(&root.join(format!("d{pick}.json")))
                            && !open.contains(&d)
                        {
                            open.push(d);
                        }
                    }
                    2 | 3 => {
                        if let Some(&d) = open.get(pick % open.len().max(1)) {
                            o.ide.edit(d, EditCommand::Insert("}".into()));
                        }
                    }
                    4 => {
                        if let Some(&d) = open.get(pick % open.len().max(1)) {
                            o.ide.edit(d, EditCommand::Backspace);
                        }
                    }
                    5 => {
                        if !open.is_empty() {
                            let d = open.remove(pick % open.len());
                            let _ = o.ide.close_document(d, true);
                        }
                    }
                    _ => {
                        std::fs::write(
                            root.join(format!("d{pick}.json")),
                            if step % 2 == 0 {
                                "{\"a\": }\n"
                            } else {
                                "{\"a\": 1}\n"
                            },
                        )
                        .unwrap();
                    }
                }
                w.settle(o, step, Duration::from_millis(150));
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

fn fake_server() -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// Popups, outline, folds, hints, tokens, lenses and server diagnostics,
/// driven through the fake language server.
#[test]
fn every_semantic_and_server_diagnostic_change_is_marked() {
    use ide_core::languages::LanguageId;
    use ide_core::languages::lsp::ServerConfig;
    use ide_core::languages::lsp::semantic::CompletionTrigger;
    use ide_core::text::{EditCommand, Movement};
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(
        ws.join("Cargo.toml"),
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let source = "mod m {\n    fn f() {}\n}\nfn main() { f(); }\n// é\n";
    std::fs::write(ws.join("src/main.rs"), source).unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws.clone()),
        server_overrides: vec![(
            LanguageId::new("rust"),
            Some(ServerConfig {
                id: "fake".into(),
                command: fake_server(),
                args: vec!["--semantic".into()],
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
        )],
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    owner
        .call_blocking(&g, move |o| {
            o.ide.set_workspace_trust(true).unwrap();
            let main = ws.join("src/main.rs");
            let mut doc = Some(o.ide.open_file(&main).unwrap());
            // Two watches over one drain: a mark counts for both.
            let mut sem = Watch::new(
                o,
                |o| o.semantic_fingerprint(),
                |v| matches!(v, Invalidation::Semantics { .. }),
            );
            let mut diag = Watch::new(
                o,
                |o| o.diagnostics_fingerprint(),
                |v| matches!(v, Invalidation::Diagnostics { .. }),
            );
            let mut rng = Rng(31);
            for step in 0..120 {
                let Some(d) = doc else {
                    doc = o.ide.open_file(&main).ok();
                    continue;
                };
                let len = o.ide.document(d).map_or(0, |x| x.text.len_chars());
                let at = rng.below(len.max(1) as u64) as usize;
                let _ = match rng.below(19) {
                    0 => o.ide.request_completion(d, CompletionTrigger::Invoked),
                    1 => {
                        o.ide.completion_close();
                        Ok(())
                    }
                    2 => {
                        o.ide.completion_select(1);
                        Ok(())
                    }
                    3 => o.ide.request_hover(d, at),
                    4 => {
                        o.ide.clear_hover();
                        Ok(())
                    }
                    5 => o.ide.request_outline(d),
                    6 => o.ide.request_occurrences(d, at),
                    7 => o.ide.request_folds(d),
                    8 => o.ide.request_inlay_hints(d, 0..len),
                    9 => o.ide.request_semantic_tokens(d),
                    10 => o.ide.request_code_lenses(d),
                    11 => o.ide.request_signature_help(d, None, false),
                    12 => o.ide.request_code_actions(d),
                    13 => {
                        o.ide.close_code_actions();
                        Ok(())
                    }
                    14 => {
                        o.ide.edit(d, EditCommand::Insert("ERROR ".into()));
                        Ok(())
                    }
                    15 => {
                        o.ide.edit(d, EditCommand::Backspace);
                        Ok(())
                    }
                    16 => {
                        o.ide.move_caret(d, Movement::Right, false);
                        Ok(())
                    }
                    17 => {
                        o.ide.close_signature_help();
                        Ok(())
                    }
                    _ => {
                        let _ = o.ide.close_document(d, true);
                        doc = None;
                        Ok(())
                    }
                };
                // Settle: poll until nothing is owed and nothing moved.
                let deadline = Instant::now() + Duration::from_secs(30);
                let mut still = Instant::now();
                let mut last = (sem.changes, diag.changes);
                loop {
                    std::thread::sleep(Duration::from_millis(20));
                    let _ = o.ide.poll(Instant::now());
                    let marks = o.ide.take_invalidations();
                    sem.observe(o, step, &marks);
                    diag.observe(o, step, &marks);
                    if (sem.changes, diag.changes) != last {
                        last = (sem.changes, diag.changes);
                        still = Instant::now();
                    }
                    let owed = sem.owed.is_some() || diag.owed.is_some();
                    if !owed && still.elapsed() >= Duration::from_millis(150) {
                        break;
                    }
                    assert!(Instant::now() < deadline, "did not settle at step {step}");
                }
            }
            assert!(
                sem.changes > 20,
                "semantic state must change: {}",
                sem.changes
            );
            assert!(
                diag.changes > 2,
                "diagnostics must change: {}",
                diag.changes
            );
            Ok(())
        })
        .unwrap();
}

/// Explorer, roots, version control and local history, driven through
/// files on disk, folders added and removed, saves and refreshes.
#[test]
fn every_tree_root_vcs_and_history_change_is_marked() {
    use ide_core::text::EditCommand;
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("o.txt"), "o\n").unwrap();
    let h = harness(|ws| {
        std::fs::write(ws.join("a.txt"), "a\n").unwrap();
        let _ = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(ws)
            .status();
    });
    let other_path = other.path().to_path_buf();
    h.owner
        .call_blocking(&h.g, move |o| {
            let root = o.ide.workspace().unwrap().root().to_path_buf();
            let hash = |a: u64, b: u64| a.wrapping_mul(1_000_003).wrapping_add(b);
            type Oracle = Box<dyn Fn(&Owner) -> u64>;
            type Wanted = fn(&Invalidation) -> bool;
            let oracles: [(Oracle, Wanted); 4] = [
                (Box::new(|o: &Owner| o.tree_version()), |v| {
                    matches!(v, Invalidation::Explorer)
                }),
                (Box::new(|o: &Owner| o.ide.vcs_version()), |v| {
                    matches!(v, Invalidation::Vcs)
                }),
                (
                    Box::new(move |o: &Owner| {
                        hash(o.ide.history_version(), o.ide.resources_version())
                    }),
                    |v| matches!(v, Invalidation::History),
                ),
                (
                    Box::new(move |o: &Owner| {
                        hash(o.ide.workspace_epoch(), o.ide.roots_generation())
                    }),
                    |v| matches!(v, Invalidation::Roots),
                ),
            ];
            let mut watches: Vec<Watch<Oracle>> = oracles
                .into_iter()
                .map(|(f, wanted)| Watch::new(o, f, wanted))
                .collect();
            let mut rng = Rng(41);
            let mut history = false;
            for step in 0..60 {
                match rng.below(6) {
                    0 => std::fs::write(root.join(format!("n{step}.txt")), "n\n").unwrap(),
                    1 => o.ide.vcs_refresh(),
                    2 => {
                        history = !history;
                        let _ = o.ide.set_history_enabled(&root, history);
                    }
                    3 => {
                        if let Ok(d) = o.ide.open_file(&root.join("a.txt")) {
                            o.ide.edit(d, EditCommand::Insert("x".into()));
                            let _ = o.ide.save(d);
                        }
                    }
                    4 => {
                        if o.ide.roots().len() > 1 {
                            let id = o.ide.roots()[1].id();
                            let _ = o.ide.remove_root(id);
                        } else {
                            let _ = o.ide.add_roots(vec![other_path.clone()]);
                        }
                    }
                    _ => {
                        let _ = std::fs::remove_file(root.join(format!("n{}.txt", step - 1)));
                    }
                }
                // Settle all four on the same drains.
                let deadline = Instant::now() + Duration::from_secs(30);
                let mut still = Instant::now();
                let mut last: Vec<usize> = watches.iter().map(|w| w.changes).collect();
                loop {
                    std::thread::sleep(Duration::from_millis(20));
                    let _ = o.ide.poll(Instant::now());
                    let marks = o.ide.take_invalidations();
                    for w in &mut watches {
                        w.observe(o, step, &marks);
                    }
                    let now: Vec<usize> = watches.iter().map(|w| w.changes).collect();
                    if now != last {
                        last = now;
                        still = Instant::now();
                    }
                    let owed = watches.iter().any(|w| w.owed.is_some());
                    if !owed && still.elapsed() >= Duration::from_millis(200) {
                        break;
                    }
                    assert!(Instant::now() < deadline, "did not settle at step {step}");
                }
            }
            let changes: Vec<usize> = watches.iter().map(|w| w.changes).collect();
            assert!(
                changes.iter().all(|&c| c > 2),
                "every area must change: {changes:?}"
            );
            Ok(())
        })
        .unwrap();
}
