//! Task execution against a real child process (`ide-fake-proc`): argv
//! without a shell, trust at queue and start, revocation, cancellation of
//! whole process trees, bounded output, exit codes, provider parsing and
//! the read-only AI snapshot.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::provider::{
    CancelToken, Invocation, LanguageProvider, OutputParser, OutputStream, ParsedItem,
    ProjectDescriptor, ProjectTarget, ProviderError, ProviderId, ProviderRole, TargetKind,
    TaskAction, TaskDescriptor, TaskDiagnostic, TaskPlan, TaskSeverity, TestOutcome, TestResult,
    WorkspaceSnapshot,
};
use ide_core::launch_record::VariableSource;
use ide_core::tasks::{EnvOverride, RunId, RunState, TaskCommand, TaskConfig, TaskLimits};
use ide_core::{Ide, IdeEvent, IdeOptions, ProjectsState};

fn fake_proc() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-proc{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-process", "--bin", "ide-fake-proc"])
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

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    fs::create_dir_all(root.join("sub dir")).unwrap();
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    }
}

fn ide(
    f: &Fixture,
    limits: TaskLimits,
    extra: Vec<String>,
    providers: Vec<Arc<dyn LanguageProvider>>,
) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.tasks = limits;
    options.extra_extensions = extra;
    options.providers = providers;
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide
}

fn trusted(f: &Fixture) -> Ide {
    let mut ide = ide(f, TaskLimits::default(), Vec::new(), Vec::new());
    ide.set_workspace_trust(true).unwrap();
    ide
}

fn custom(ide: &mut Ide, label: &str, args: &[&str]) -> ide_core::tasks::TaskId {
    let mut config = TaskConfig::custom(label, TaskAction::Run, fake_proc().to_string_lossy());
    if let TaskCommand::Custom { args: a, .. } = &mut config.command {
        *a = args.iter().map(|s| s.to_string()).collect();
    }
    ide.add_custom_task(config).unwrap()
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) -> Vec<IdeEvent> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut events = Vec::new();
    loop {
        events.extend(ide.poll(Instant::now()));
        if done(ide) {
            return events;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn state(ide: &Ide, run: RunId) -> RunState {
    ide.task_run(run).unwrap().state
}

fn wait_finished(ide: &mut Ide, run: RunId) -> RunState {
    wait(ide, "the run to finish", |ide| !state(ide, run).is_active());
    state(ide, run)
}

fn stdout(ide: &Ide, run: RunId) -> String {
    ide.task_output(run, OutputStream::Stdout).unwrap()
}

/// Whether a process id is still alive (Linux only; used for descendants).
#[cfg(target_os = "linux")]
fn alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|s| !s.split_whitespace().nth(2).is_some_and(|st| st == "Z"))
}

fn grandchild(ide: &mut Ide, run: RunId) -> u32 {
    wait(ide, "the process tree", |ide| {
        stdout(ide, run).contains("pids ")
    });
    let out = stdout(ide, run);
    let line = out.lines().find(|l| l.starts_with("pids ")).unwrap();
    line.split_whitespace().nth(2).unwrap().parse().unwrap()
}

#[test]
fn arguments_reach_the_program_exactly_without_a_shell() {
    let f = fixture(&[]);
    let mut ide = trusted(&f);
    let tricky = [
        "has space",
        "$HOME",
        "a;b|c&&d",
        "`whoami`",
        "*",
        "\"quoted\" 'single'",
        "%PATH%",
        "",
    ];
    let mut args = vec!["args"];
    args.extend(tricky);
    let id = custom(&mut ide, "args", &args);
    let mut config = ide.task_config(&id).unwrap().clone();
    config.cwd = Some(PathBuf::from("sub dir"));
    ide.update_task(config).unwrap();
    let run = ide.run_task(&id).unwrap();
    let RunState::Exited { code, success, .. } = wait_finished(&mut ide, run) else {
        panic!("{:?}", state(&ide, run));
    };
    assert_eq!((code, success), (Some(0), true));
    let out = stdout(&ide, run);
    let lines: Vec<&str> = out.lines().collect();
    let cwd = PathBuf::from(lines[0].strip_prefix("cwd:").unwrap());
    assert_eq!(
        ide_core::workspace::canonicalize(&cwd).unwrap(),
        f.root.join("sub dir")
    );
    let received: Vec<&str> = lines[1..]
        .iter()
        .map(|l| l.strip_prefix("arg:").unwrap())
        .collect();
    assert_eq!(received, tricky);
}

#[test]
fn environment_overrides_apply_and_secrets_stay_out_of_debug_and_snapshots() {
    let f = fixture(&[]);
    let mut ide = trusted(&f);
    let id = custom(
        &mut ide,
        "env",
        &["getenv", "SORITE_PLAIN", "SORITE_TOKEN", "SORITE_UNSET"],
    );
    let mut config = ide.task_config(&id).unwrap().clone();
    config.env = vec![
        EnvOverride {
            name: "SORITE_PLAIN".into(),
            value: "visible".into(),
            secret: false,
        },
        EnvOverride {
            name: "SORITE_TOKEN".into(),
            value: "s3cr3t-value".into(),
            secret: true,
        },
    ];
    assert!(!format!("{config:?}").contains("s3cr3t-value"));
    ide.update_task(config).unwrap();
    let run = ide.run_task(&id).unwrap();
    wait_finished(&mut ide, run);
    let out = stdout(&ide, run);
    assert!(out.contains("SORITE_PLAIN=visible"), "{out}");
    // The child gets it exactly (the whole value printed is what is
    // masked), and the kept output never holds it (Phase 3 018).
    assert!(
        out.lines().any(|l| l == "SORITE_TOKEN=******"),
        "the child gets it: {out}"
    );
    assert!(!out.contains("s3cr3t-value"), "{out}");
    assert!(out.contains("SORITE_UNSET unset"));
    // The program printed it, so redaction is the only defence here: the
    // snapshot never contains configured values, and redacts the output.
    let snapshot = ide.task_result_snapshot(run).unwrap();
    assert!(
        !format!("{snapshot:?}").contains("s3cr3t-value"),
        "{snapshot:?}"
    );

    // What it was started with is on record, without the secret (P4-037A).
    let launch = ide.task_launch(run).unwrap();
    assert!(launch.program.is_absolute(), "the program that was found");
    assert_eq!(launch.args[..2], ["getenv", "SORITE_PLAIN"]);
    assert!(!format!("{launch:?}").contains("s3cr3t-value"));
    let of = |name: &str| launch.env.iter().find(|v| v.name == name).unwrap();
    let plain = of("SORITE_PLAIN");
    assert_eq!(plain.value.as_deref(), Some("visible"));
    assert_eq!(plain.source, VariableSource::Run);
    assert_eq!(of("SORITE_TOKEN").value, None);
    let inherited =
        |v: &&ide_core::launch_record::LaunchVariable| v.source == VariableSource::Inherited;
    assert!(launch.env.iter().any(|v| inherited(&v)));

    // Invalid names are refused before anything runs.
    let mut bad = ide.task_config(&id).unwrap().clone();
    bad.env.push(EnvOverride {
        name: "A=B".into(),
        value: String::new(),
        secret: false,
    });
    assert!(ide.update_task(bad).is_err());
}

#[test]
fn short_secrets_and_secrets_cut_by_the_line_limit_are_masked() {
    // A 4-byte line limit keeps "SORITE_TOKEN=s3cr3t-value" in parts, so
    // a part may end inside the value; a two-byte secret is masked too
    // (ADR 0063 amendment 1).
    let f = fixture(&[]);
    let limits = TaskLimits {
        max_line_bytes: 4,
        ..TaskLimits::default()
    };
    let mut ide = ide(&f, limits, Vec::new(), Vec::new());
    ide.set_workspace_trust(true).unwrap();
    let id = custom(&mut ide, "env", &["getenv", "SORITE_TOKEN", "SORITE_PIN"]);
    let mut config = ide.task_config(&id).unwrap().clone();
    config.env = vec![
        EnvOverride {
            name: "SORITE_TOKEN".into(),
            value: "s3cr3t-value".into(),
            secret: true,
        },
        EnvOverride {
            name: "SORITE_PIN".into(),
            value: "42".into(),
            secret: true,
        },
    ];
    ide.update_task(config).unwrap();
    let run = ide.run_task(&id).unwrap();
    wait_finished(&mut ide, run);
    let out = stdout(&ide, run);
    assert!(out.contains("SORITE_TOKEN=******"), "{out}");
    assert!(out.contains("SORITE_PIN=******"), "{out}");
    for part in ["s3cr", "3t-value", "42"] {
        assert!(!out.contains(part), "{part} in {out}");
    }
}

#[test]
fn restricted_folders_refuse_and_revoking_trust_kills_running_trees() {
    let f = fixture(&[]);
    let mut ide = ide(&f, TaskLimits::default(), Vec::new(), Vec::new());
    let id = custom(&mut ide, "tree", &["tree"]);
    let err = ide.run_task(&id).unwrap_err();
    assert!(err.contains("restricted"), "{err}");

    ide.set_workspace_trust(true).unwrap();
    let run = ide.run_task(&id).unwrap();
    let pid = grandchild(&mut ide, run);
    ide.set_workspace_trust(false).unwrap();
    let state = wait_finished(&mut ide, run);
    assert_eq!(
        state,
        RunState::Failed("stopped because trust was revoked".into())
    );
    #[cfg(target_os = "linux")]
    {
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive(pid) {
            assert!(Instant::now() < deadline, "grandchild {pid} survived");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let _ = pid;
    assert!(ide.run_task(&id).is_err(), "restricted again");
}

#[test]
fn trust_is_checked_again_when_a_queued_task_starts() {
    let f = fixture(&[]);
    let limits = TaskLimits {
        max_running: 1,
        ..TaskLimits::default()
    };
    let mut ide = ide(&f, limits, Vec::new(), Vec::new());
    ide.set_workspace_trust(true).unwrap();
    let sleeper = custom(&mut ide, "sleep", &["sleep"]);
    let quick = custom(&mut ide, "quick", &["exit", "0"]);
    let first = ide.run_task(&sleeper).unwrap();
    let second = ide.run_task(&quick).unwrap();
    wait(&mut ide, "running", |ide| {
        state(ide, first) == RunState::Running
    });
    assert_eq!(state(&ide, second), RunState::Queued);
    ide.set_workspace_trust(false).unwrap();
    wait_finished(&mut ide, first);
    assert_eq!(
        state(&ide, second),
        RunState::Failed("trust was revoked".into()),
        "never started"
    );
}

#[test]
fn cancel_stops_the_whole_tree_and_queue_limits_hold() {
    let f = fixture(&[]);
    let limits = TaskLimits {
        max_running: 1,
        max_queued: 1,
        cancel_grace: Duration::from_millis(200),
        ..TaskLimits::default()
    };
    let mut ide = ide(&f, limits, Vec::new(), Vec::new());
    ide.set_workspace_trust(true).unwrap();
    let tree = custom(&mut ide, "tree", &["tree"]);
    let quick = custom(&mut ide, "quick", &["exit", "0"]);
    let first = ide.run_task(&tree).unwrap();
    let second = ide.run_task(&quick).unwrap();
    let err = ide.run_task(&quick).unwrap_err();
    assert!(err.contains("already waiting"), "{err}");
    let pid = grandchild(&mut ide, first);
    assert_eq!(state(&ide, second), RunState::Queued);
    let expected = [(first, tree.clone()), (second, quick.clone())];
    assert_eq!(ide.active_task_runs(), expected);

    ide.cancel_task(first);
    // SIGTERM may already have ended it on a busy machine.
    assert!(
        matches!(
            state(&ide, first),
            RunState::Cancelling | RunState::Cancelled
        ),
        "{:?}",
        state(&ide, first)
    );
    assert_eq!(wait_finished(&mut ide, first), RunState::Cancelled);
    #[cfg(target_os = "linux")]
    {
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive(pid) {
            assert!(Instant::now() < deadline, "grandchild {pid} survived");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let _ = pid;
    // The queued task gets the slot.
    let RunState::Exited { success: true, .. } = wait_finished(&mut ide, second) else {
        panic!("{:?}", state(&ide, second));
    };
    // Cancelling a queued run drops it.
    let sleeper = custom(&mut ide, "sleep", &["sleep"]);
    let a = ide.run_task(&sleeper).unwrap();
    let b = ide.run_task(&sleeper).unwrap();
    ide.cancel_task(b);
    assert_eq!(state(&ide, b), RunState::Cancelled);
    ide.cancel_task(a);
    wait_finished(&mut ide, a);
    assert_eq!(ide.active_task_runs(), []);
}

#[test]
fn output_floods_are_bounded_with_a_marker() {
    let f = fixture(&[]);
    let limits = TaskLimits {
        output_bytes: 4096,
        ..TaskLimits::default()
    };
    let mut ide = ide(&f, limits, Vec::new(), Vec::new());
    ide.set_workspace_trust(true).unwrap();
    let id = custom(&mut ide, "flood", &["flood", "4000000"]);
    let run = ide.run_task(&id).unwrap();
    let RunState::Exited { success: true, .. } = wait_finished(&mut ide, run) else {
        panic!("{:?}", state(&ide, run));
    };
    let view = ide.task_run(run).unwrap();
    assert!(
        view.stdout_dropped >= 4_000_000 - 4096,
        "{}",
        view.stdout_dropped
    );
    assert!(view.stderr_dropped >= 4_000_000 - 4096);
    for stream in [OutputStream::Stdout, OutputStream::Stderr] {
        let text = ide.task_output(run, stream).unwrap();
        assert!(text.starts_with("[… "), "{}", &text[..40]);
        assert!(text.len() < 4096 + 100, "{}", text.len());
        assert!(text.ends_with(&format!("{}\n", "y".repeat(79))));
    }
}

#[test]
fn exit_codes_are_reported_and_nothing_is_invented_from_them() {
    let f = fixture(&[]);
    let mut ide = trusted(&f);
    let id = custom(
        &mut ide,
        "fails",
        &["script", "err:error: something broke", "exit:3"],
    );
    let run = ide.run_task(&id).unwrap();
    let RunState::Exited {
        code,
        success,
        status,
    } = wait_finished(&mut ide, run)
    else {
        panic!("{:?}", state(&ide, run));
    };
    assert_eq!((code, success), (Some(3), false));
    assert!(status.contains('3'), "{status}");
    let view = ide.task_run(run).unwrap();
    assert!(view.problems.is_empty() && view.tests.is_empty() && view.malformed.is_empty());
    assert!(
        ide.task_output(run, OutputStream::Stderr)
            .unwrap()
            .contains("error: something broke")
    );
}

#[test]
fn programs_and_working_directories_are_checked() {
    let f = fixture(&[("tool.sh", "#!/bin/sh\n")]);
    let mut ide = trusted(&f);
    // Not on PATH: a clear failure, nothing guessed.
    let missing = ide
        .add_custom_task(TaskConfig::custom(
            "missing",
            TaskAction::Build,
            "definitely-not-an-sorite-program",
        ))
        .unwrap();
    let run = ide.run_task(&missing).unwrap();
    let RunState::Failed(reason) = wait_finished(&mut ide, run) else {
        panic!()
    };
    assert!(reason.contains("not found on PATH"), "{reason}");
    // A relative program must stay inside the workspace.
    let outside = ide
        .add_custom_task(TaskConfig::custom(
            "outside",
            TaskAction::Run,
            "../escape/tool",
        ))
        .unwrap();
    let run = ide.run_task(&outside).unwrap();
    let RunState::Failed(reason) = wait_finished(&mut ide, run) else {
        panic!()
    };
    assert!(reason.contains("inside the workspace"), "{reason}");
    // The working directory cannot leave the workspace.
    let mut config = TaskConfig::custom("cwd", TaskAction::Run, "x");
    config.cwd = Some(PathBuf::from("../.."));
    assert!(ide.add_custom_task(config).is_err());
    let mut config = TaskConfig::custom("cwd", TaskAction::Run, "x");
    config.cwd = Some(f.root.clone());
    assert!(
        ide.add_custom_task(config).is_err(),
        "absolute paths are refused"
    );
    // Unknown and empty tasks.
    assert!(
        ide.add_custom_task(TaskConfig::custom("", TaskAction::Run, "x"))
            .is_err()
    );
    assert!(
        ide.run_task(&ide_core::tasks::TaskId("nope".into()))
            .is_err()
    );
}

// ---- a provider with tasks and a parser ------------------------------------

/// Project marker `fake.proj`; tasks `build` and `test`, both running the
/// fake process with a script of output lines.
#[derive(Debug)]
struct FakeTasks {
    id: ProviderId,
    program: PathBuf,
}

impl LanguageProvider for FakeTasks {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project, ProviderRole::Tasks]
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        _: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        Ok(snapshot
            .files()
            .filter(|e| e.file_name() == "fake.proj")
            .map(|e| ProjectDescriptor {
                id: format!("{}#{}", self.id, e.folder()),
                provider: self.id.clone(),
                root: snapshot.absolute(e.folder()),
                language: LanguageId::new("fakelang"),
                model: Default::default(),
                toolchain: None,
                targets: vec![ProjectTarget {
                    name: "app".into(),
                    kind: TargetKind::Package,
                    package: None,
                    ..Default::default()
                }],
            })
            .collect())
    }
    fn tasks(&self, project: &ProjectDescriptor) -> Result<Vec<TaskDescriptor>, ProviderError> {
        Ok([("build", TaskAction::Build), ("test", TaskAction::Test)]
            .into_iter()
            .map(|(id, action)| TaskDescriptor {
                id: id.into(),
                label: format!("fake {id}"),
                provider: self.id.clone(),
                project: project.id.clone(),
                target: Some("app".into()),
                action,
            })
            .collect())
    }
    fn resolve_task(
        &self,
        project: &ProjectDescriptor,
        task: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        let script: &[&str] = match task.action {
            TaskAction::Build => &[
                "out:compiling",
                "err:E src/main.fk:3:5: missing semicolon",
                "err:W ../../outside.fk:1:1: outside the workspace",
                "err:E nonsense without position",
                "out:PANIC",
            ],
            _ => &[
                "out:TEST adds ok",
                "out:TEST divides FAILED expected 2 @src/main.fk:7",
                "out:TEST later SKIPPED not ready",
                "exit:101",
            ],
        };
        let mut args = vec!["script".to_string()];
        args.extend(script.iter().map(|s| s.to_string()));
        Ok(TaskPlan {
            prepare: Vec::new(),
            invocation: Invocation {
                program: self.program.clone(),
                args,
                cwd: project.root.clone(),
                env: Default::default(),
            },
            parser: Box::new(FakeParser),
        })
    }
}

#[derive(Debug)]
struct FakeParser;

impl OutputParser for FakeParser {
    fn line(&mut self, _: OutputStream, line: &str, out: &mut Vec<ParsedItem>) {
        if line == "PANIC" {
            panic!("injected parser bug");
        }
        if let Some(rest) = line.strip_prefix("E ").or_else(|| line.strip_prefix("W ")) {
            let severity = if line.starts_with('E') {
                TaskSeverity::Error
            } else {
                TaskSeverity::Warning
            };
            let parsed = rest.split_once(": ").and_then(|(location, message)| {
                let mut parts = location.rsplitn(3, ':');
                let column = parts.next()?.parse().ok()?;
                let line = parts.next()?.parse().ok()?;
                let path = parts.next()?;
                Some(TaskDiagnostic {
                    source: None,
                    code: None,
                    path: path.into(),
                    line,
                    column: Some(column),
                    severity,
                    message: message.into(),
                })
            });
            out.push(match parsed {
                Some(d) => ParsedItem::Diagnostic(d),
                None => ParsedItem::Malformed(line.into()),
            });
        } else if let Some(rest) = line.strip_prefix("TEST ") {
            let (name, rest) = rest.split_once(' ').unwrap_or((rest, ""));
            let (outcome, message) = if rest == "ok" {
                (TestOutcome::Passed, None)
            } else if let Some(m) = rest.strip_prefix("SKIPPED ") {
                (TestOutcome::Skipped, Some(m.to_string()))
            } else {
                (
                    TestOutcome::Failed,
                    rest.strip_prefix("FAILED ").map(str::to_string),
                )
            };
            let (message, location) = match message.as_deref().and_then(|m| m.split_once(" @")) {
                Some((m, at)) => {
                    let (path, line) = at.rsplit_once(':').unwrap();
                    (
                        Some(m.to_string()),
                        Some((PathBuf::from(path), line.parse().unwrap())),
                    )
                }
                None => (message, None),
            };
            out.push(ParsedItem::Test(TestResult {
                case: None,
                duration: None,
                details: None,
                name: name.into(),
                outcome,
                message,
                location,
            }));
        }
    }
}

fn provider_ide(f: &Fixture) -> Ide {
    let manifest = "manifest_version = 2\nid = \"test.fake\"\nname = \"fake\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
        [[contributes.languages]]\nid = \"fakelang\"\nname = \"Fake\"\nextensions = [\"fk\"]\n\
        providers = { project = \"test.fake/tasks\", tasks = \"test.fake/tasks\" }\n"
        .to_string();
    let provider = FakeTasks {
        id: ProviderId::parse("test.fake/tasks").unwrap(),
        program: fake_proc(),
    };
    let mut ide = ide(
        f,
        TaskLimits::default(),
        vec![manifest],
        vec![Arc::new(provider)],
    );
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    ide
}

#[test]
fn provider_tasks_are_discovered_and_their_output_parsed() {
    let f = fixture(&[
        ("app/fake.proj", ""),
        (
            "app/src/main.fk",
            "one\ntwo\nthree;\nfour\nfive\nsix\nseven\n",
        ),
    ]);
    let mut ide = provider_ide(&f);
    let labels: Vec<_> = ide.task_configs().iter().map(|c| c.label.clone()).collect();
    assert_eq!(labels, ["fake build", "fake test"]);
    let build = ide.task_configs()[0].id.clone();
    assert_eq!(ide.task_configs()[0].target.as_deref(), Some("app"));

    // The user's extra arguments survive rediscovery.
    let mut config = ide.task_config(&build).unwrap().clone();
    config.extra_args = vec!["out:extra arg".into(), "exit:1".into()];
    ide.update_task(config.clone()).unwrap();
    let mut replaced = config.clone();
    replaced.command = TaskCommand::Custom {
        program: "sh".into(),
        args: Vec::new(),
    };
    assert!(ide.update_task(replaced).is_err(), "provider commands stay");

    let run = ide.run_task_action(TaskAction::Build).unwrap();
    let RunState::Exited { code: Some(1), .. } = wait_finished(&mut ide, run) else {
        panic!("{:?}", state(&ide, run));
    };
    let view = ide.task_run(run).unwrap();
    assert!(
        stdout(&ide, run).contains("extra arg"),
        "extra arguments come last"
    );
    let problems: Vec<_> = view
        .problems
        .iter()
        .map(|p| {
            (
                p.diagnostic.severity,
                p.diagnostic.line,
                p.location.is_some(),
            )
        })
        .collect();
    assert_eq!(
        problems,
        [
            (TaskSeverity::Error, 3, true),
            (TaskSeverity::Warning, 1, false)
        ]
    );
    assert_eq!(view.malformed.len(), 2, "{:?}", view.malformed);
    assert!(view.malformed.iter().any(|m| m.contains("parser failed")));
    assert_eq!(
        view.problems[0].location.as_deref(),
        Some(f.root.join("app/src/main.fk").as_path())
    );

    // Clicking the problem opens the file at the position.
    let events = ide.open_task_problem(run, 0);
    let events = {
        let mut all = events;
        all.extend(wait(&mut ide, "the file", |ide| {
            ide.documents().next().is_some()
        }));
        all
    };
    assert!(
        events.iter().any(|e| matches!(e, IdeEvent::Navigate(_))),
        "{events:?}"
    );
    let doc = ide.documents().next().unwrap().id;
    assert_eq!(ide.caret_display(doc), Some((3, 5)));
    // Outside the workspace: listed, not opened.
    let events = ide.open_task_problem(run, 1);
    assert!(
        matches!(events.as_slice(), [IdeEvent::Notice(_)]),
        "{events:?}"
    );

    // Tests.
    let run = ide.run_task_action(TaskAction::Test).unwrap();
    wait_finished(&mut ide, run);
    let view = ide.task_run(run).unwrap();
    let tests: Vec<_> = view
        .tests
        .iter()
        .map(|t| {
            (
                t.result.name.as_str(),
                t.result.outcome,
                t.location.is_some(),
            )
        })
        .collect();
    assert_eq!(
        tests,
        [
            ("adds", TestOutcome::Passed, false),
            ("divides", TestOutcome::Failed, true),
            ("later", TestOutcome::Skipped, false),
        ]
    );
    // The AI host gets a read-only, attributed summary.
    let snapshot = ide.task_result_snapshot(run).unwrap();
    assert_eq!(snapshot.provenance, "provider test.fake/tasks");
    assert_eq!((snapshot.passed_tests, snapshot.skipped_tests), (1, 1));
    let text = snapshot.to_text();
    assert!(text.contains("FAILED divides: expected 2"), "{text}");
    assert!(text.contains("exit code 101"), "{text}");
}

#[test]
fn terminals_need_trust_are_bounded_and_close_on_revoke() {
    let f = fixture(&[]);
    let mut ide = ide(&f, TaskLimits::default(), Vec::new(), Vec::new());
    let err = ide.open_terminal(24, 80).unwrap_err();
    assert!(err.contains("restricted"), "{err}");
    assert!(
        ide.terminals().is_empty(),
        "no terminal at start or when refused"
    );

    ide.set_workspace_trust(true).unwrap();
    let ids: Vec<_> = (0..ide_core::terminals::MAX_TERMINALS)
        .map(|_| ide.open_terminal(24, 80).unwrap())
        .collect();
    assert!(ide.open_terminal(24, 80).is_err(), "bounded");
    let term = ide.terminal(ids[0]).unwrap();
    assert!(term.exit().is_none());
    ide.close_terminal(ids[0]);
    assert_eq!(
        ide.terminals().len(),
        ide_core::terminals::MAX_TERMINALS - 1
    );

    ide.set_workspace_trust(false).unwrap();
    assert!(
        ide.terminals().is_empty(),
        "revoking trust closes terminals"
    );
}

#[test]
fn a_task_queued_while_a_manifest_change_rediscovers_waits_for_the_new_report() {
    // Regression (Phase 3 003): the watcher dropped the project report when
    // a build wrote a lock file, and a provider task queued meanwhile failed
    // with "the task's provider or project is no longer available".
    let f = fixture(&[("app/fake.proj", ""), ("app/src/main.fk", "one\n")]);
    let mut ide = provider_ide(&f);
    fs::write(f.root.join("Cargo.lock"), "# written by a build\n").unwrap();
    wait(&mut ide, "the manifest change", |ide| {
        !matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let run = ide.run_task_action(TaskAction::Test).unwrap();
    let state = wait_finished(&mut ide, run);
    assert!(
        matches!(
            state,
            RunState::Exited {
                code: Some(101),
                ..
            }
        ),
        "{state:?}"
    );
    assert!(matches!(ide.projects(), ProjectsState::Ready(_)));
}

#[test]
fn the_active_files_project_is_chosen_while_discovery_re_runs() {
    let f = fixture(&[
        ("a/fake.proj", ""),
        ("b/fake.proj", ""),
        ("b/src/main.fk", "one\n"),
    ]);
    let mut ide = provider_ide(&f);
    fs::write(f.root.join("Cargo.lock"), "# written by a build\n").unwrap();
    wait(&mut ide, "the manifest change", |ide| {
        !matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let file = f.root.join("b/src/main.fk");
    let run = ide
        .run_task_action_for(TaskAction::Test, Some(&file))
        .unwrap();
    let task = ide.task_run(run).unwrap().task.clone();
    assert!(task.0.contains("#b#"), "{task:?}");
    wait_finished(&mut ide, run);
}

#[test]
fn build_asks_once_when_several_tasks_fit_and_remembers_the_answer() {
    use ide_core::tasks::ActionTask;
    let f = fixture(&[
        ("a/fake.proj", ""),
        ("a/src/main.fk", "one\n"),
        ("b/fake.proj", ""),
        ("b/src/main.fk", "one\n"),
    ]);
    let mut ide = provider_ide(&f);
    let (a, b) = (f.root.join("a/src/main.fk"), f.root.join("b/src/main.fk"));
    let run = |ide: &mut Ide, file| ide.task_for_action(TaskAction::Build, file);

    // One task fits the active file's project: nothing to ask.
    let ActionTask::Run(of_b) = run(&mut ide, Some(&b)) else {
        panic!("b has one build task")
    };
    assert!(of_b.0.contains("#b#"), "{of_b:?}");
    // No active file: both projects' fit.
    let ActionTask::Choose(both) = run(&mut ide, None) else {
        panic!("two projects can be built")
    };
    assert_eq!(both.len(), 2);
    ide.choose_action_task(TaskAction::Build, None, &of_b)
        .unwrap();
    assert_eq!(run(&mut ide, None), ActionTask::Run(of_b.clone()));

    // The folder's own command fits beside the project's; the answer is
    // that project's alone.
    let own = ide
        .add_custom_task(TaskConfig::custom("own build", TaskAction::Build, "true"))
        .unwrap();
    let ActionTask::Choose(for_a) = run(&mut ide, Some(&a)) else {
        panic!("the project's and the folder's own fit")
    };
    assert!(!for_a.contains(&of_b) && for_a.contains(&own), "{for_a:?}");
    assert!(
        ide.choose_action_task(TaskAction::Build, Some(&a), &of_b)
            .is_err(),
        "another project's task is refused"
    );
    ide.choose_action_task(TaskAction::Build, Some(&a), &own)
        .unwrap();
    assert_eq!(run(&mut ide, Some(&a)), ActionTask::Run(own.clone()));
    assert_eq!(run(&mut ide, None), ActionTask::Run(of_b.clone()));
    assert!(matches!(run(&mut ide, Some(&b)), ActionTask::Choose(_)));
    assert_eq!(
        ide.task_for_action(TaskAction::Check, None),
        ActionTask::None
    );

    // A chosen task that is gone is asked about again, never replaced.
    ide.remove_custom_task(&own).unwrap();
    assert!(matches!(run(&mut ide, Some(&a)), ActionTask::Run(t) if t != own));

    // Kept for the next start, outside the workspace.
    drop(ide);
    let mut again = provider_ide(&f);
    assert_eq!(run(&mut again, None), ActionTask::Run(of_b));
    assert!(!f.root.join(".sorite").exists());
}
