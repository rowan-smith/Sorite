//! AW-012: concurrent agent work against manual edits, as evidence for
//! the worktree-isolation decision (D7). Three scenarios: two runs on
//! different folders of one workspace, a run's proposal and the person
//! editing the same file, and proposals that go stale. Each records what
//! happens now; nothing here implements isolation. Loopback model only.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ide_core::access::{CallContext, Caller, CancelToken, Deadline};
use ide_core::ai_session::{AgentStart, StartRefusal};
use ide_core::ai_workbench::ActivationCause;
use ide_core::config::ConfigPaths;
use ide_core::contracts::wire::{
    self, CallerRecord, Change, ContractError, Expect, Position, RelPath, RootId, TextEdit,
    TextTarget, WorkspacePath,
};
use ide_core::proposals::{ProposalId, file_version};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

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

struct Fixture {
    _dir: tempfile::TempDir,
    roots: Vec<PathBuf>,
    ide: Ide,
}

fn fixture(folders: &[&str]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let roots: Vec<PathBuf> = folders.iter().map(|f| base.join(f)).collect();
    for root in &roots {
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 {\n    1\n}\n").unwrap();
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
    Fixture {
        _dir: dir,
        roots,
        ide,
    }
}

fn start(
    f: &mut Fixture,
    objective: &str,
    writes: bool,
) -> Result<ide_ai::run::RunId, StartRefusal> {
    let start = AgentStart {
        accept_unknown_cost: true,
        writes,
        ..AgentStart::new(objective)
    };
    f.ide.with_ai(|ai, ide| ai.agent_start_run(ide, start))
}

fn agent(run: u64) -> CallContext {
    CallContext::new(
        Caller::Agent {
            run,
            provider: "local".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
}

impl Fixture {
    fn at(&self, root: usize, rel: &str) -> WorkspacePath {
        WorkspacePath {
            root: RootId(self.ide.roots()[root].id().0),
            path: RelPath::parse(rel).unwrap(),
        }
    }

    /// Replace line `line` (0-based) of `rel` in folder `root`, expecting
    /// the file as it is on disk now.
    fn edit(&self, root: usize, rel: &str, line: u32, old_len: u32, text: &str) -> wire::Proposal {
        wire::Proposal {
            title: format!("Edit {rel}"),
            source: CallerRecord::User,
            explanation: String::new(),
            evidence: Vec::new(),
            changes: vec![Change::Text {
                target: TextTarget::File {
                    path: self.at(root, rel),
                },
                expect: Expect::File {
                    version: file_version(&self.roots[root].join(rel)).unwrap(),
                },
                edits: vec![TextEdit {
                    start: Position { line, character: 0 },
                    end: Position {
                        line,
                        character: old_len,
                    },
                    text: text.into(),
                }],
            }],
        }
    }

    fn submit(&mut self, run: u64, p: &wire::Proposal) -> ProposalId {
        self.ide
            .submit_proposal(&agent(run), p, Instant::now())
            .unwrap()
    }

    /// The person reviews and approves all of it: the refusal, if any.
    fn approve(&mut self, id: ProposalId) -> Result<(), ide_core::proposals::Refusal> {
        let (files, ops) = self.ide.review_proposal(id)?;
        self.ide
            .approve_proposal(
                &ide_core::access::user(),
                id,
                &|_, _| true,
                &files,
                &ops,
                Instant::now(),
            )
            .map(|_| ())
    }

    /// Poll until `root`'s `rel` reads as `want` in its editor buffer (an
    /// applied text proposal edits the buffer; the person saves).
    fn until_text(&mut self, root: usize, rel: &str, want: impl Fn(&str) -> bool) {
        let path = self.roots[root].join(rel);
        let doc = self.ide.open_file(&path).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while !want(&self.ide.document(doc).unwrap().text.text()) {
            assert!(Instant::now() < end, "{rel} never changed");
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    fn settle(&mut self) {
        for _ in 0..20 {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }
}

/// Scenario 1: two runs on different folders of one workspace. A run that
/// names no folders owns every open folder, so a second writer is refused
/// even for another folder; a reader works beside it. Runs that name their
/// folders work side by side once the folders are shown to be independent
/// (AW-012 correction, `agent_ownership.rs`). (Runs in different workspaces
/// do not conflict: `agent_runs.rs`.)
#[test]
fn two_writers_in_one_workspace_conflict_unless_they_name_independent_folders() {
    let mut f = fixture(&["a", "b"]);
    let first = start(&mut f, "fix a", true).unwrap();
    let scope = f.ide.ai().agent_slot(first).unwrap().ownership.paths();
    assert_eq!(
        scope, f.roots,
        "a run naming no folders owns every open folder"
    );
    match start(&mut f, "fix b", true).unwrap_err() {
        StartRefusal::Writer { run, roots, .. } => {
            assert_eq!(run, first);
            assert_eq!(roots, f.roots, "both folders are wanted");
        }
        other => panic!("{other:?}"),
    }
    let reader = start(&mut f, "explain b", false).unwrap();
    assert!(!f.ide.ai().agent_slot(reader).unwrap().writes);
    // Proposals of the two folders are independent: both apply.
    let pa = f.edit(0, "src/lib.rs", 1, 5, "    10");
    let pb = f.edit(1, "src/lib.rs", 1, 5, "    20");
    let (ia, ib) = (f.submit(1, &pa), f.submit(1, &pb));
    f.approve(ia).unwrap();
    f.approve(ib).unwrap();
    f.until_text(0, "src/lib.rs", |t| t.contains("    10"));
    f.until_text(1, "src/lib.rs", |t| t.contains("    20"));
}

/// Scenario 2: a run's proposal and the person editing the same file.
/// Unsaved and saved edits both refuse the approval (nothing is rebased
/// or forced, the person's text stays). The run's revision vector (folder
/// epochs) does not notice file edits: the run is not marked stale.
#[test]
fn the_persons_edits_refuse_a_proposal_on_the_same_file_and_keep_their_text() {
    let mut f = fixture(&["a"]);
    let run = start(&mut f, "fix a", true).unwrap();
    let path = f.roots[0].join("src/lib.rs");
    let p = f.edit(0, "src/lib.rs", 1, 5, "    2");
    let id = f.submit(1, &p);
    // Unsaved: the person types in the editor.
    let doc = f.ide.open_file(&path).unwrap();
    f.ide.edit(doc, EditCommand::Type("// mine\n".into()));
    let unsaved = f.approve(id).unwrap_err();
    assert!(!unsaved.conflicts.is_empty(), "{unsaved}");
    eprintln!(
        "AW-012 scenario 2: unsaved edit refuses with {:?}",
        unsaved.conflicts
    );
    // Saved: the file on disk moved past the proposal's base.
    f.ide.save(doc).unwrap();
    f.settle();
    let started = Instant::now();
    let saved = f.approve(id).unwrap_err();
    let check = started.elapsed();
    assert_eq!(saved.error, ContractError::Stale, "{saved}");
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.starts_with("// mine\n") && text.contains("    1\n"),
        "{text}"
    );
    assert!(
        !f.ide.ai().agent_stale(&f.ide, run),
        "file edits do not move the run's revision vector"
    );
    eprintln!("AW-012 scenario 2: stale refusal at approval in {check:?}");
}

/// Scenario 3: stale proposals. Two pending proposals on one file: the
/// first applied, the second is refused at review and approval and says
/// what is current; a proposal for a file the person deleted is refused.
#[test]
fn a_proposal_whose_base_moved_is_refused_never_rebased() {
    let mut f = fixture(&["a"]);
    let first = f.edit(0, "src/lib.rs", 1, 5, "    2");
    let second = f.edit(0, "src/lib.rs", 0, 21, "pub fn one() -> u8 {");
    let (one, two) = (f.submit(1, &first), f.submit(2, &second));
    f.approve(one).unwrap();
    f.until_text(0, "src/lib.rs", |t| t.contains("    2\n"));
    // The applied edit is in the editor, unsaved: the second proposal's
    // base is no longer what the person has.
    let review = f.ide.review_proposal(two).unwrap_err();
    eprintln!(
        "AW-012 scenario 3: second proposal refused at review: {review} {:?}",
        review.conflicts
    );
    assert!(f.approve(two).is_err());
    let doc = f.ide.open_file(&f.roots[0].join("src/lib.rs")).unwrap();
    f.ide.save(doc).unwrap();
    f.settle();
    let review = f.ide.review_proposal(two).unwrap_err();
    assert_eq!(review.error, ContractError::Stale, "after saving: {review}");
    let text = fs::read_to_string(f.roots[0].join("src/lib.rs")).unwrap();
    assert_eq!(text, "pub fn one() -> i32 {\n    2\n}\n", "never rebased");
    // Many stale proposals from one run, on a file not open in an editor:
    // bounded per caller (4), each refused on its own once the file moves
    // on disk. (For an open file the check is against the editor's text,
    // which takes disk changes through file watching.)
    fs::write(
        f.roots[0].join("src/more.rs"),
        "pub fn more() -> i32 {\n    1\n}\n",
    )
    .unwrap();
    let mut ids = Vec::new();
    for i in 0..ide_core::proposals::MAX_PENDING_PER_CALLER {
        let p = f.edit(0, "src/more.rs", 1, 5, &format!("    {i}"));
        ids.push(f.submit(3, &p));
    }
    let over = f.edit(0, "src/more.rs", 1, 5, "    7");
    let err = f
        .ide
        .submit_proposal(&agent(3), &over, Instant::now())
        .unwrap_err();
    assert!(matches!(err.error, ContractError::Limit { .. }), "{err}");
    fs::write(
        f.roots[0].join("src/more.rs"),
        "pub fn more() -> i32 {\n    9\n}\n",
    )
    .unwrap();
    let started = Instant::now();
    let refused = ids
        .iter()
        .filter(|id| f.ide.review_proposal(**id).is_err())
        .count();
    eprintln!(
        "AW-012 scenario 3: {refused} stale reviews in {:?}",
        started.elapsed()
    );
    assert_eq!(refused, ids.len());
}
