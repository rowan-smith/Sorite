//! AW-012 correction 2 (owner decision 2026-12-24): an agent run's
//! revision vector records what its context was built from (files read,
//! as edited or on disk, their repository's head and state, the project
//! model, consumed evidence and the folders' permission epochs), and the
//! core says what changed since, without polling: open documents by
//! revision, closed files through file watching, repositories and projects
//! from what the core holds. A run whose context is stale is refused a
//! state-changing task; nothing is rebased or overwritten. Loopback model
//! only.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ide_core::agent_revisions::{EvidenceKind, MAX_FILES};
use ide_core::ai_session::AgentStart;
use ide_core::ai_workbench::ActivationCause;
use ide_core::config::ConfigPaths;
use ide_core::text::EditCommand;
use ide_core::watch::WatchLimits;
use ide_core::{Ide, IdeOptions, ProjectsState};

/// Answers every request with a one-step plan; records request bodies.
fn serve() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let bodies = Arc::clone(&seen);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut data = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    if data.len() >= end + 4 + length {
                        bodies
                            .lock()
                            .unwrap()
                            .push(String::from_utf8_lossy(&data[end + 4..]).into_owned());
                        break;
                    }
                }
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => data.extend_from_slice(&buf[..n]),
                }
            }
            let response = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
                 data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"1. Look at the code\"}}]}\n\n\
                 data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
                 data: [DONE]\n\n";
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });
    (url, seen)
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .expect("these tests need git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(git_repo: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("notes.txt"), "one\n").unwrap();
    fs::write(root.join("other.txt"), "two\n").unwrap();
    if git_repo {
        git(&root, &["init", "-q"]);
        git(&root, &["add", "."]);
        git(&root, &["commit", "-q", "-m", "init"]);
    }
    let (url, _) = serve();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        format!(
            "[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{url}\"\nmodels = [\"m\"]\n\n[ai.providers.model_options.\"m\"]\ntools = true\n\n[ai.routes]\nchat = \"local/m\"\nagent = \"local/m\"\n"
        ),
    )
    .unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.watch = WatchLimits {
        debounce: Duration::from_millis(20),
        poll_interval: Duration::from_millis(100),
        ..WatchLimits::default()
    };
    options.vcs.debounce = Duration::from_millis(20);
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    ide.activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    let mut f = Fixture {
        _dir: dir,
        root,
        ide,
    };
    f.settle("the folder listing", |ide| {
        let tree = &ide.workspace().unwrap().tree;
        tree.node(tree.root()).children.is_some()
    });
    f
}

impl Fixture {
    fn settle(&mut self, what: &str, mut done: impl FnMut(&Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            if done(&self.ide) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn start(&mut self) -> ide_ai::run::RunId {
        let start = AgentStart {
            accept_unknown_cost: true,
            writes: true,
            ..AgentStart::new("change it")
        };
        self.ide
            .with_ai(|ai, ide| ai.agent_start_run(ide, start))
            .unwrap()
    }

    fn stale(&self, run: ide_ai::run::RunId) -> ide_core::agent_revisions::Staleness {
        let slot = self.ide.ai().agent_slot(run).unwrap();
        self.ide
            .agent_staleness(&slot.roots, slot.agent.tools.revisions())
    }
}

#[test]
fn the_persons_unsaved_and_saved_edits_after_a_read_are_named() {
    let mut f = fixture(false);
    let run = f.start();
    let notes = f.root.join("notes.txt");
    let doc = f.ide.open_file(&notes).unwrap();
    f.ide.agent_note_read_for_test(run, &notes);
    assert!(f.stale(run).is_empty(), "nothing changed yet");
    // Unsaved typing.
    f.ide.edit(doc, EditCommand::Type("x".into()));
    let report = f.stale(run);
    assert_eq!(report.files, std::slice::from_ref(&notes));
    assert!(
        report
            .summary()
            .contains("files changed since read: notes.txt"),
        "{}",
        report.summary()
    );
    // Reading it again (as edited) brings the context up to date.
    f.ide.agent_note_read_for_test(run, &notes);
    assert!(f.stale(run).is_empty());
    // Closing it unsaved: what it read was never on disk.
    f.ide.edit(doc, EditCommand::Type("y".into()));
    f.ide.agent_note_read_for_test(run, &notes);
    f.ide.close_document(doc, true).unwrap();
    assert_eq!(f.stale(run).files, [notes]);
}

#[test]
fn a_closed_file_changed_on_disk_arrives_through_file_watching() {
    let mut f = fixture(false);
    let run = f.start();
    let notes = f.root.join("notes.txt");
    let other = f.root.join("other.txt");
    f.ide.agent_note_read_for_test(run, &notes);
    f.ide.agent_note_read_for_test(run, &other);
    assert!(f.stale(run).is_empty());
    thread::sleep(Duration::from_millis(20));
    fs::write(&notes, "changed outside\n").unwrap();
    f.settle("the watcher event", |ide| {
        let slot = ide.ai().agent_slot(run).unwrap();
        !ide.agent_staleness(&slot.roots, slot.agent.tools.revisions())
            .files
            .is_empty()
    });
    assert_eq!(f.stale(run).files, [notes], "only the changed file");
}

#[test]
fn evidence_predating_a_change_is_out_of_date_until_consumed_again() {
    let mut f = fixture(false);
    let run = f.start();
    let notes = f.root.join("notes.txt");
    let doc = f.ide.open_file(&notes).unwrap();
    f.ide
        .agent_note_evidence_for_test(run, EvidenceKind::Diagnostics, Some(&notes));
    f.ide
        .agent_note_evidence_for_test(run, EvidenceKind::TaskResults, None);
    assert!(f.stale(run).is_empty());
    f.ide.edit(doc, EditCommand::Type("x".into()));
    let report = f.stale(run);
    assert_eq!(
        report.evidence,
        ["diagnostics of notes.txt", "task and test results"],
        "{report:?}"
    );
    f.ide
        .agent_note_evidence_for_test(run, EvidenceKind::Diagnostics, Some(&notes));
    assert_eq!(f.stale(run).evidence, ["task and test results"]);
}

#[test]
fn repository_head_and_project_changes_are_named() {
    let mut f = fixture(true);
    f.ide.vcs_activate();
    f.settle("the repository", |ide| {
        ide.vcs_repositories()
            .first()
            .is_some_and(|r| matches!(r.status, ide_core::vcs::RepoStatus::Ready(_)))
    });
    let _ = f.ide.request_projects();
    f.settle("projects", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let run = f.start();
    let notes = f.root.join("notes.txt");
    f.ide.agent_note_read_for_test(run, &notes);
    f.ide
        .agent_note_evidence_for_test(run, EvidenceKind::Project, None);
    assert!(f.stale(run).is_empty(), "{:?}", f.stale(run));
    // A commit elsewhere moves the head.
    fs::write(f.root.join("other.txt"), "three\n").unwrap();
    git(&f.root, &["commit", "-q", "-am", "more"]);
    f.settle("the new head", |ide| {
        let slot = ide.ai().agent_slot(run).unwrap();
        !ide.agent_staleness(&slot.roots, slot.agent.tools.revisions())
            .repositories
            .is_empty()
    });
    assert_eq!(f.stale(run).repositories, [f.root.clone()]);
    // A new project changes the project model.
    fs::write(
        f.root.join("Lib.csproj"),
        "<Project Sdk=\"Microsoft.NET.Sdk\"></Project>\n",
    )
    .unwrap();
    // The watcher reports the manifest and discovery waits to be asked
    // again (as the Project tool window would).
    let end = Instant::now() + Duration::from_secs(15);
    while !f.stale(run).project {
        assert!(Instant::now() < end, "the project model to change");
        if matches!(f.ide.projects(), ProjectsState::NotRequested) {
            let _ = f.ide.request_projects();
        }
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
        thread::sleep(Duration::from_millis(10));
    }
    assert!(f.stale(run).evidence.contains(&"project facts".to_owned()));
}

#[test]
fn folder_permission_changes_are_named_and_tracking_is_bounded() {
    let mut f = fixture(false);
    let run = f.start();
    for i in 0..(MAX_FILES + 10) {
        let p = f.root.join(format!("f{i}.txt"));
        fs::write(&p, "x").unwrap();
        f.ide.agent_note_read_for_test(run, &p);
    }
    let vector = f
        .ide
        .ai()
        .agent_slot(run)
        .unwrap()
        .agent
        .tools
        .revisions()
        .clone();
    assert_eq!(vector.files(), MAX_FILES);
    assert_eq!(vector.dropped(), 10);
    f.ide.set_workspace_trust(false).unwrap();
    let report = f.stale(run);
    assert_eq!(report.folders, [f.root.clone()]);
}
