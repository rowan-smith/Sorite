//! Tasks over the bridge, against the real Rust provider and Cargo: lazy
//! discovery, trust before running, the build's problems navigable,
//! output read incrementally in bounded chunks, and cancellation.

use std::fs;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sorite_web::owner::{Owner, OwnerHandle, OwnerOptions};
use sorite_web::protocol::{BridgeError, Event};
use sorite_web::tasks::{
    MAX_OUTPUT_CHUNK, TaskListReply, WireDiscovery, WireResultKind, WireRunState, WireStream,
    WireTaskAction, WireTaskSeverity,
};

struct Session {
    _dir: tempfile::TempDir,
    owner: OwnerHandle,
    g: String,
    events: mpsc::Receiver<Event>,
}

impl Session {
    fn call<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Owner) -> Result<R, BridgeError> + Send + 'static,
    ) -> Result<R, BridgeError> {
        self.owner.call_blocking(&self.g, f)
    }

    fn list(&self) -> TaskListReply {
        self.call(|o| o.task_list()).unwrap()
    }

    /// Re-read the list on each `tasksChanged` until `ok`.
    fn list_until(&self, what: &str, ok: impl Fn(&TaskListReply) -> bool) -> TaskListReply {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let list = self.list();
            if ok(&list) {
                return list;
            }
            let left = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or_else(|| panic!("timed out waiting for {what}: {list:?}"));
            let _ = self
                .events
                .recv_timeout(left.min(Duration::from_millis(500)));
        }
    }

    fn finished(&self, run: &str) -> WireRunState {
        let r = run.to_owned();
        let list = self.list_until("the run to finish", move |l| {
            l.runs.iter().any(|x| {
                x.run == r
                    && !matches!(
                        x.state,
                        WireRunState::Queued
                            | WireRunState::Starting
                            | WireRunState::Running
                            | WireRunState::Cancelling
                    )
            })
        });
        list.runs.into_iter().find(|x| x.run == run).unwrap().state
    }

    /// The whole stream, read as the panel does: chunk after chunk.
    fn output(&self, run: &str, stream: WireStream) -> (String, usize) {
        let mut text = String::new();
        let mut offset = "0".to_owned();
        let mut chunks = 0;
        loop {
            let (r, o) = (run.to_owned(), offset.clone());
            let chunk = self
                .call(move |owner| owner.task_output(&r, stream, &o))
                .unwrap();
            assert!(chunk.text.len() <= MAX_OUTPUT_CHUNK);
            assert_eq!(chunk.skipped, "0");
            text.push_str(&chunk.text);
            chunks += 1;
            offset = chunk.end;
            if !chunk.more {
                return (text, chunks);
            }
        }
    }
}

fn session(trusted: bool) -> Session {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(ws.join("src")).unwrap();
    fs::write(
        ws.join("Cargo.toml"),
        "[package]\nname = \"broken\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    )
    .unwrap();
    fs::write(
        ws.join("src/main.rs"),
        "fn main() {\n    let x: i32 = \"text\";\n}\n",
    )
    .unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let (tx, events) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            if trusted {
                o.ide.set_workspace_trust(true).unwrap();
            }
            Ok(())
        })
        .unwrap();
    Session {
        _dir: dir,
        owner,
        g,
        events,
    }
}

#[test]
fn discovery_is_lazy_and_running_needs_trust() {
    let s = session(false);
    // Nothing is discovered until the panel asks.
    let before = s
        .call(|o| {
            Ok(matches!(
                o.ide.projects(),
                ide_core::ProjectsState::NotRequested
            ))
        })
        .unwrap();
    assert!(before);
    let list = s.list_until("discovery", |l| {
        matches!(l.discovery, WireDiscovery::Ready { .. })
    });
    let build = list
        .tasks
        .iter()
        .find(|t| t.action == WireTaskAction::Build)
        .expect("a Cargo build task");
    assert!(!build.custom);
    assert!(build.project.is_some());
    let id = build.id.clone();
    let refused = s.call(move |o| o.run_task(&id)).unwrap_err();
    assert!(
        matches!(&refused, BridgeError::Refused(m) if m.contains("trust")),
        "{refused:?}"
    );
    assert!(s.list().runs.is_empty());
    // Unknown tasks and runs are refused without touching the core.
    assert!(matches!(
        s.call(|o| o.run_task("nope")),
        Err(BridgeError::NotFound(_))
    ));
    assert!(s.call(|o| o.cancel_task("x")).is_err());
    assert!(s.call(|o| o.cancel_task("99")).is_err());
}

#[test]
fn a_failed_build_reports_navigable_problems_and_its_output() {
    let s = session(true);
    s.list_until("discovery", |l| {
        matches!(l.discovery, WireDiscovery::Ready { .. })
    });
    let doc = s
        .owner
        .call_deferred_blocking(&s.g, |o, r| o.open_document("src/main.rs", None, r))
        .unwrap()
        .doc;
    // The Build command picks the build task of the file's project.
    let run = s
        .call(move |o| o.run_task_action(WireTaskAction::Build, Some(&doc)))
        .unwrap();
    let state = s.finished(&run);
    assert!(
        matches!(state, WireRunState::Exited { success: false, .. }),
        "{state:?}"
    );
    let r = run.clone();
    let results = s.call(move |o| o.run_results(&r)).unwrap();
    let index = results
        .problems
        .iter()
        .position(|p| p.severity == WireTaskSeverity::Error && p.line == 2)
        .unwrap_or_else(|| panic!("{results:?}"));
    assert!(results.problems[index].navigable);
    assert!(results.problems[index].path.ends_with("main.rs"));
    // Opening it navigates to the line (0-based in the event).
    let r = run.clone();
    s.call(move |o| o.open_task_result(&r, WireResultKind::Problem, index))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .expect("navigate");
        if let Ok(Event::Navigate { line, .. }) = s.events.recv_timeout(left) {
            assert_eq!(line, 1);
            break;
        }
    }
    let r = run.clone();
    assert!(
        s.call(move |o| o.open_task_result(&r, WireResultKind::Problem, 999))
            .is_err()
    );
    // Cargo prints progress on stderr and the compiler's messages (JSON)
    // on stdout.
    let (stderr, _) = s.output(&run, WireStream::Stderr);
    assert!(stderr.contains("could not compile"), "{stderr}");
    let (stdout, _) = s.output(&run, WireStream::Stdout);
    assert!(stdout.contains("mismatched types"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn large_output_arrives_in_bounded_chunks_and_runs_can_be_cancelled() {
    use ide_core::languages::provider::TaskAction;
    use ide_core::tasks::TaskConfig;
    let s = session(true);
    let add = |s: &Session, label: &str, script: &str| {
        let (label, script) = (label.to_owned(), script.to_owned());
        s.call(move |o| {
            let mut config = TaskConfig::custom(label, TaskAction::Run, "sh");
            if let ide_core::tasks::TaskCommand::Custom { args, .. } = &mut config.command {
                *args = vec!["-c".into(), script];
            }
            Ok(o.ide.add_custom_task(config).unwrap().0)
        })
        .unwrap()
    };
    // 300,000 bytes with a two-byte character in every line of 20.
    let chatty = add(
        &s,
        "chatty",
        "i=0; while [ $i -lt 15000 ]; do echo 'output line é 0123'; i=$((i+1)); done",
    );
    let run = s.call(move |o| o.run_task(&chatty)).unwrap();
    let state = s.finished(&run);
    assert!(
        matches!(state, WireRunState::Exited { success: true, .. }),
        "{state:?}"
    );
    let (stdout, chunks) = s.output(&run, WireStream::Stdout);
    assert_eq!(stdout, "output line é 0123\n".repeat(15000));
    assert!(chunks >= 300_000 / MAX_OUTPUT_CHUNK, "{chunks} chunks");
    // A read from the end is empty; a bad offset is refused.
    let r = run.clone();
    let end = s
        .call(move |o| o.task_output(&r, WireStream::Stdout, "300000"))
        .unwrap();
    assert_eq!((end.text.as_str(), end.more), ("", false));
    let r = run.clone();
    assert!(
        s.call(move |o| o.task_output(&r, WireStream::Stdout, "-1"))
            .is_err()
    );

    let slow = add(&s, "slow", "echo started; sleep 30");
    let run = s.call(move |o| o.run_task(&slow)).unwrap();
    let r = run.clone();
    s.list_until("the slow task to start", move |l| {
        l.runs
            .iter()
            .any(|x| x.run == r && x.state == WireRunState::Running)
    });
    let r = run.clone();
    s.call(move |o| o.cancel_task(&r)).unwrap();
    let started = Instant::now();
    assert_eq!(s.finished(&run), WireRunState::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[cfg(unix)]
#[test]
fn the_editor_adds_and_changes_commands_without_revealing_secrets() {
    use sorite_web::tasks::{WireEnv, WireTaskDraft};
    let s = session(true);
    let list = s.list_until("discovery", |l| {
        matches!(l.discovery, WireDiscovery::Ready { .. })
    });
    let draft = WireTaskDraft {
        id: None,
        label: "greet".into(),
        action: WireTaskAction::Run,
        program: Some("sh".into()),
        provider: None,
        args: vec![
            "-c".into(),
            "echo \"$GREETING $TOKEN\"; [ \"$TOKEN\" = s3cret ] && echo received".into(),
        ],
        cwd: "src".into(),
        env: vec![
            WireEnv {
                name: "GREETING".into(),
                value: Some("hello".into()),
                secret: false,
            },
            WireEnv {
                name: "TOKEN".into(),
                value: Some("s3cret".into()),
                secret: true,
            },
        ],
    };
    let d = draft.clone();
    let id = s.call(move |o| o.save_task(d)).unwrap();
    // The page gets the secret's name, never its value.
    let i = id.clone();
    let shown = s.call(move |o| o.task_draft(&i)).unwrap();
    assert_eq!(shown.env[1].value, None);
    assert!(shown.env[1].secret);
    assert_eq!(shown.cwd, "src");
    // Saving it back unchanged keeps the secret.
    let mut renamed = shown.clone();
    renamed.label = "greet twice".into();
    let r = renamed.clone();
    s.call(move |o| o.save_task(r)).unwrap();
    let i = id.clone();
    let run = s.call(move |o| o.run_task(&i)).unwrap();
    s.finished(&run);
    let (stdout, _) = s.output(&run, WireStream::Stdout);
    // The program gets the value; the kept output masks it (018).
    assert_eq!(stdout, "hello ******\nreceived\n");
    assert!(
        s.list()
            .tasks
            .iter()
            .any(|t| t.id == id && t.label == "greet twice" && t.custom)
    );

    // The core's checks: a folder outside the workspace, no program, a
    // secret without a value on a new command.
    for bad in [
        WireTaskDraft {
            cwd: "../elsewhere".into(),
            ..draft.clone()
        },
        WireTaskDraft {
            program: Some(" ".into()),
            ..draft.clone()
        },
        WireTaskDraft {
            env: vec![WireEnv {
                name: "TOKEN".into(),
                value: None,
                secret: true,
            }],
            ..draft.clone()
        },
    ] {
        assert!(s.call(move |o| o.save_task(bad)).is_err());
    }

    // A provider task keeps its command; extra arguments are its own.
    let build = list
        .tasks
        .iter()
        .find(|t| t.action == WireTaskAction::Build)
        .unwrap()
        .id
        .clone();
    let b = build.clone();
    let mut provided = s.call(move |o| o.task_draft(&b)).unwrap();
    assert_eq!(provided.program, None);
    assert!(provided.provider.is_some());
    provided.args = vec!["--offline".into()];
    provided.program = Some("rm".into());
    let p = provided.clone();
    s.call(move |o| o.save_task(p)).unwrap();
    let b = build.clone();
    let after = s.call(move |o| o.task_draft(&b)).unwrap();
    assert_eq!(
        (after.program, after.args),
        (None, vec!["--offline".to_owned()])
    );
    let b = build.clone();
    assert!(s.call(move |o| o.remove_task(&b)).is_err());
    let i = id.clone();
    s.call(move |o| o.remove_task(&i)).unwrap();
    assert!(!s.list().tasks.iter().any(|t| t.id == id));
}
