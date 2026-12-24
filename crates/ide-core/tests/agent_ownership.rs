//! AW-012 correction 1 (owner decision 2026-12-24): a writer agent run
//! owns the folders it was authorised for. Writers in independent folders
//! work at once; overlapping, nested or aliased folders, folders sharing a
//! repository, folders linked by projects and folders whose independence
//! cannot be established still conflict. Only the person widens a run's
//! folders; ownership is released when a run ends or a folder's
//! permission changes. Loopback model only.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ide_core::access::CallContext;
use ide_core::ai_session::{AgentStart, StartRefusal};
use ide_core::ai_workbench::ActivationCause;
use ide_core::config::ConfigPaths;
use ide_core::contracts::wire::{
    self, CallerRecord, Change, Expect, Position, RelPath, RootId, TextEdit, TextTarget,
    WorkspacePath,
};
use ide_core::proposals::file_version;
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
    base: PathBuf,
    roots: Vec<PathBuf>,
    ide: Ide,
}

/// Open `folders` (relative to a temporary base, created with a
/// `src/lib.rs`) after `setup` prepared the base; projects are discovered
/// when `discover`.
fn fixture(folders: &[&str], setup: impl FnOnce(&Path), discover: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let roots: Vec<PathBuf> = folders.iter().map(|f| base.join(f)).collect();
    for root in &roots {
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 {\n    1\n}\n").unwrap();
    }
    setup(&base);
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
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&roots[0]).unwrap();
    if roots.len() > 1 {
        ide.add_roots(roots[1..].to_vec()).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while ide.roots().len() < roots.len() {
            assert!(Instant::now() < end, "the folders to open");
            ide.poll(Instant::now());
            ide.wait_for_background(Duration::from_millis(5));
        }
    }
    ide.set_workspace_trust(true).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    ide.activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    let mut f = Fixture {
        _dir: dir,
        base,
        roots,
        ide,
    };
    if discover {
        f.discover();
    }
    f
}

impl Fixture {
    fn discover(&mut self) {
        let _ = self.ide.request_projects();
        let end = Instant::now() + Duration::from_secs(20);
        while !matches!(self.ide.projects(), ProjectsState::Ready(_)) {
            assert!(Instant::now() < end, "projects: {:?}", self.ide.projects());
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    fn start(&mut self, scope: Option<Vec<PathBuf>>) -> Result<ide_ai::run::RunId, StartRefusal> {
        let start = AgentStart {
            accept_unknown_cost: true,
            writes: true,
            scope,
            ..AgentStart::new("change it")
        };
        self.ide.with_ai(|ai, ide| ai.agent_start_run(ide, start))
    }

    fn start_in(&mut self, folders: &[&Path]) -> Result<ide_ai::run::RunId, StartRefusal> {
        self.start(Some(folders.iter().map(|p| p.to_path_buf()).collect()))
    }

    fn end(&mut self, run: ide_ai::run::RunId) {
        self.ide.with_ai(|ai, ide| ai.agent_end(ide, run, "done"));
        let end = Instant::now() + Duration::from_secs(10);
        while self.ide.ai().agent_slot(run).is_some_and(|s| s.live()) {
            assert!(Instant::now() < end, "the run to end");
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    /// The run's own tool caller, with its ownership attached.
    fn context(&self, run: ide_ai::run::RunId) -> CallContext {
        self.ide.ai().agent_slot(run).unwrap().agent.tools.context()
    }

    fn edit(&self, root: usize, rel: &str) -> wire::Proposal {
        wire::Proposal {
            title: format!("Edit {rel}"),
            source: CallerRecord::User,
            explanation: String::new(),
            evidence: Vec::new(),
            changes: vec![Change::Text {
                target: TextTarget::File {
                    path: WorkspacePath {
                        root: RootId(self.ide.roots()[root].id().0),
                        path: RelPath::parse(rel).unwrap(),
                    },
                },
                expect: Expect::File {
                    version: file_version(&self.roots[root].join(rel)).unwrap(),
                },
                edits: vec![TextEdit {
                    start: Position {
                        line: 1,
                        character: 0,
                    },
                    end: Position {
                        line: 1,
                        character: 5,
                    },
                    text: "    2".into(),
                }],
            }],
        }
    }
}

fn refused_because(refusal: StartRefusal, holder: ide_ai::run::RunId) -> String {
    match refusal {
        StartRefusal::Writer { run, why, .. } => {
            assert_eq!(run, holder);
            why
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn writers_in_independent_folders_work_at_once_and_propose_only_in_their_own() {
    let mut f = fixture(&["a", "b"], |_| {}, true);
    let (a, b) = (f.roots[0].clone(), f.roots[1].clone());
    let ra = f.start_in(&[&a]).unwrap();
    let rb = f.start_in(&[&b]).expect("independent folders");
    assert_eq!(
        f.ide.ai().agent_slot(ra).unwrap().ownership.paths(),
        std::slice::from_ref(&a)
    );
    assert_eq!(
        f.context(rb).write_scope().unwrap(),
        std::slice::from_ref(&b)
    );
    // Each proposes in its own folder; not in the other's.
    let in_a = f.edit(0, "src/lib.rs");
    let in_b = f.edit(1, "src/lib.rs");
    f.ide
        .submit_proposal(&f.context(ra), &in_a, Instant::now())
        .unwrap();
    f.ide
        .submit_proposal(&f.context(rb), &in_b, Instant::now())
        .unwrap();
    let outside = f
        .ide
        .submit_proposal(&f.context(ra), &in_b, Instant::now())
        .unwrap_err();
    assert!(
        outside
            .to_string()
            .contains("outside the folders this agent run owns"),
        "{outside}"
    );
    // A writer over both is refused, naming the holder (two runs per
    // workspace at most, so one ends first).
    f.end(rb);
    let why = refused_because(f.start(None).unwrap_err(), ra);
    assert!(why.contains("already changes files in"), "{why}");
}

#[test]
fn a_run_that_names_no_folders_owns_every_open_folder() {
    let mut f = fixture(&["a", "b"], |_| {}, true);
    let all = f.start(None).unwrap();
    assert_eq!(
        f.ide.ai().agent_slot(all).unwrap().ownership.paths(),
        f.roots
    );
    let b = f.roots[1].clone();
    refused_because(f.start_in(&[&b]).unwrap_err(), all);
    // A read-only run is never an owner.
    let reader = f
        .ide
        .with_ai(|ai, ide| {
            ai.agent_start_run(
                ide,
                AgentStart {
                    accept_unknown_cost: true,
                    writes: false,
                    ..AgentStart::new("look")
                },
            )
        })
        .unwrap();
    assert!(
        f.ide
            .ai()
            .agent_slot(reader)
            .unwrap()
            .ownership
            .folders
            .is_empty()
    );
}

#[test]
fn nested_folders_and_symlink_aliases_overlap() {
    let mut f = fixture(&["a"], |_| {}, true);
    let a = f.roots[0].clone();
    let held = f.start_in(&[&a.join("src")]).unwrap();
    let why = refused_because(f.start_in(&[&a]).unwrap_err(), held);
    assert!(why.contains("overlaps"), "{why}");
    #[cfg(unix)]
    {
        let link = a.join("alias");
        std::os::unix::fs::symlink(a.join("src"), &link).unwrap();
        let why = refused_because(f.start_in(&[&link]).unwrap_err(), held);
        assert!(
            why.contains("already changes files in"),
            "an alias is the same folder: {why}"
        );
    }
    // A folder outside the open ones cannot be owned.
    let outside = f.base.join("elsewhere");
    fs::create_dir_all(&outside).unwrap();
    assert!(matches!(
        f.start_in(&[&outside]),
        Err(StartRefusal::Other(_))
    ));
}

#[test]
fn folders_of_one_repository_and_its_worktrees_overlap() {
    let mut f = fixture(
        &["repo/a", "repo/b", "wt"],
        |base| {
            let repo = base.join("repo");
            git(&repo, &["init", "-q"]);
            git(&repo, &["add", "."]);
            git(&repo, &["commit", "-q", "-m", "init"]);
            fs::remove_dir_all(base.join("wt")).unwrap();
            git(&repo, &["worktree", "add", "-q", "../wt"]);
        },
        true,
    );
    let (a, b, wt) = (f.roots[0].clone(), f.roots[1].clone(), f.roots[2].clone());
    let held = f.start_in(&[&a]).unwrap();
    let why = refused_because(f.start_in(&[&b]).unwrap_err(), held);
    assert!(why.contains("one repository"), "{why}");
    let why = refused_because(f.start_in(&[&wt]).unwrap_err(), held);
    assert!(
        why.contains("one repository"),
        "a linked worktree shares it: {why}"
    );
}

#[test]
fn folders_a_project_may_reach_overlap() {
    let mut f = fixture(
        &["app", "lib"],
        |base| {
            fs::write(
                base.join("app/App.csproj"),
                "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><ProjectReference Include=\"../lib/Lib.csproj\" /></ItemGroup></Project>\n",
            )
            .unwrap();
            fs::write(
                base.join("lib/Lib.csproj"),
                "<Project Sdk=\"Microsoft.NET.Sdk\"></Project>\n",
            )
            .unwrap();
        },
        true,
    );
    let (app, lib) = (f.roots[0].clone(), f.roots[1].clone());
    let held = f.start_in(&[&app]).unwrap();
    // The .NET provider reads a reference out of its folder as a note,
    // not a path: independence is not established.
    let why = refused_because(f.start_in(&[&lib]).unwrap_err(), held);
    assert!(why.contains("cannot tell") && why.contains("App"), "{why}");
}

#[test]
fn independence_is_not_assumed_before_projects_are_known() {
    let mut f = fixture(&["a", "b"], |_| {}, false);
    let (a, b) = (f.roots[0].clone(), f.roots[1].clone());
    let held = f.start_in(&[&a]).unwrap();
    let why = refused_because(f.start_in(&[&b]).unwrap_err(), held);
    assert!(why.contains("cannot tell"), "{why}");
    f.discover();
    f.start_in(&[&b])
        .expect("independent once the projects are known");
}

#[test]
fn ownership_is_released_when_a_run_ends_or_permission_changes() {
    let mut f = fixture(&["a"], |_| {}, true);
    let a = f.roots[0].clone();
    let first = f.start_in(&[&a]).unwrap();
    refused_because(f.start_in(&[&a]).unwrap_err(), first);
    f.end(first);
    let second = f.start_in(&[&a]).expect("released when the run ended");
    // A permission change releases it too, though the run is still live.
    f.ide.set_workspace_trust(false).unwrap();
    f.ide.set_workspace_trust(true).unwrap();
    let held = f.ide.ai().agent_slot(second).unwrap().ownership.clone();
    assert!(!f.ide.agent_ownership_current(&held));
    let third = f
        .start_in(&[&a])
        .expect("released by the permission change");
    assert_ne!(third, second);
}

#[test]
fn only_the_person_widens_a_runs_folders_and_never_over_another_writer() {
    let mut f = fixture(&["a", "b", "c"], |_| {}, true);
    let (a, b, c) = (f.roots[0].clone(), f.roots[1].clone(), f.roots[2].clone());
    let ra = f.start_in(&[&a]).unwrap();
    let rc = f.start_in(&[&c]).unwrap();
    // An agent (or anyone but the person) cannot.
    let by_agent = f.context(ra);
    assert!(
        f.ide
            .agent_widen_scope(&by_agent, ra, std::slice::from_ref(&b))
            .is_err()
    );
    // Not over another writer's folder.
    let err = f
        .ide
        .agent_widen_scope(&ide_core::access::user(), ra, std::slice::from_ref(&c))
        .unwrap_err();
    assert!(err.contains(&format!("agent run {}", rc.0)), "{err}");
    // The person widens it to a free folder: proposals there now pass.
    f.ide
        .agent_widen_scope(&ide_core::access::user(), ra, std::slice::from_ref(&b))
        .unwrap();
    assert_eq!(f.ide.ai().agent_slot(ra).unwrap().ownership.paths(), [a, b]);
    let in_b = f.edit(1, "src/lib.rs");
    f.ide
        .submit_proposal(&f.context(ra), &in_b, Instant::now())
        .unwrap();
}

#[test]
fn folders_inside_one_project_overlap() {
    // A Cargo workspace around two member folders opened as one folder:
    // its build reaches both.
    let mut f = fixture(
        &["ws"],
        |base| {
            let ws = base.join("ws");
            fs::write(
                ws.join("Cargo.toml"),
                "[workspace]\nmembers = [\"one\", \"two\"]\n",
            )
            .unwrap();
            for m in ["one", "two"] {
                fs::create_dir_all(ws.join(m).join("src")).unwrap();
                fs::write(
                    ws.join(m).join("Cargo.toml"),
                    format!("[package]\nname = \"{m}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
                )
                .unwrap();
                fs::write(ws.join(m).join("src/lib.rs"), "").unwrap();
            }
        },
        true,
    );
    let ws = f.roots[0].clone();
    let held = f.start_in(&[&ws.join("one")]).unwrap();
    let why = refused_because(f.start_in(&[&ws.join("two")]).unwrap_err(), held);
    assert!(why.contains("links both folders"), "{why}");
}

/// An external agent driver that asks for nothing (P4-034A).
struct Quiet;
impl ide_ai::interop::ExternalAgent for Quiet {
    fn info(&self) -> ide_ai::interop::AdapterInfo {
        ide_ai::interop::AdapterInfo {
            id: "acme.quiet/agent".into(),
            name: "Quiet".into(),
        }
    }
    fn start(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn next_request(&mut self) -> Option<ide_ai::interop::AgentRequest> {
        None
    }
    fn reply(&mut self, _: ide_ai::interop::AgentReply) {}
    fn cancel(&mut self) {}
}

/// P4-034A: an external agent may propose changes, so it owns every open
/// folder: it and Sorite's own writers exclude each other, and its
/// ownership ends with it.
#[test]
fn an_external_agent_and_an_internal_writer_exclude_each_other() {
    let mut f = fixture(&["a", "b"], |_| {}, true);
    // An external agent needs every folder shared explicitly.
    let second = f.ide.roots()[1].id();
    f.ide
        .set_root_permission(second, ide_core::trust::Permission::ExternalSharing, true)
        .unwrap();
    let id = f
        .ide
        .with_ai(|ai, _| ai.register_external_agent(Box::new(Quiet), "Quiet"))
        .unwrap();
    let internal = f.start_in(&[&f.roots[0].clone()]).unwrap();
    let refused = f
        .ide
        .with_ai(|ai, ide| ai.start_external_agent(ide, &id, "look around"))
        .unwrap_err();
    assert!(refused.contains("already changes files"), "{refused}");
    f.end(internal);
    let external = f
        .ide
        .with_ai(|ai, ide| ai.start_external_agent(ide, &id, "look around"))
        .unwrap();
    let runs = f.ide.ai().external_runs(&f.ide);
    assert_eq!(runs[0].owns.len(), 2, "every open folder");
    let Err(StartRefusal::Writer { .. }) = f.start_in(&[&f.roots[1].clone()]) else {
        panic!("an internal writer started beside the external one");
    };
    f.ide
        .with_ai(|ai, ide| ai.cancel_external_agent(ide, external, "stopped by you"));
    assert!(f.ide.ai().external_runs(&f.ide).is_empty());
    f.start_in(&[&f.roots[1].clone()]).expect("free again");
}
