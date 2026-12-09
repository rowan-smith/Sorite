//! Version control through the host (Phase 3 task 006): nothing runs until
//! the page asks, then repositories and status arrive with `vcsChanged`,
//! explorer entries carry badges, ignore rules are explained, and ignoring
//! a file goes through the review.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sorite_web::files::FolderReply;
use sorite_web::navigation::ReviewOutcome;
use sorite_web::owner::{Owner, OwnerHandle, OwnerOptions};
use sorite_web::protocol::{BridgeError, Event};
use sorite_web::vcs::{WireRepoStatus, WireVcsState};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "init.defaultBranch=main"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .expect("these tests need git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

struct Session {
    _dir: tempfile::TempDir,
    ws: std::path::PathBuf,
    owner: OwnerHandle,
    g: String,
    events: mpsc::Receiver<Event>,
}

impl Session {
    fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Owner) -> Result<T, BridgeError> + Send + 'static,
    ) -> Result<T, BridgeError> {
        self.owner.call_blocking(&self.g, f)
    }

    fn until<T>(&self, what: &str, mut f: impl FnMut(&Self) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(v) = f(self) {
                return v;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            let _ = self.events.recv_timeout(Duration::from_millis(50));
        }
    }

    fn state(&self) -> WireVcsState {
        self.call(|o| o.vcs_state()).unwrap()
    }

    fn listed(&self, path: &'static str) -> Vec<sorite_web::files::WireEntry> {
        self.until("the folder listing", |s| {
            match s.call(move |o| o.list_folder(path)).unwrap() {
                FolderReply::Listed { entries, .. } => Some(entries),
                FolderReply::Loading => None,
            }
        })
    }
}

fn session() -> Session {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(ws.join("src")).unwrap();
    git(&ws, &["init", "-q"]);
    fs::write(ws.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(ws.join(".gitignore"), "*.log\n").unwrap();
    git(&ws, &["add", "."]);
    git(&ws, &["commit", "-q", "-m", "init"]);
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws.clone()),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let (tx, events) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            Ok(())
        })
        .unwrap();
    Session {
        _dir: dir,
        ws,
        owner,
        g,
        events,
    }
}

#[test]
fn status_reaches_the_explorer_and_status_bar_after_the_page_asks() {
    let s = session();
    fs::write(s.ws.join("src/main.rs"), "fn main() { changed() }\n").unwrap();
    fs::write(s.ws.join("debug.log"), "x\n").unwrap();
    // Off until asked: no badges.
    let root = s.listed("");
    assert!(root.iter().all(|e| e.vcs.is_none()), "{root:?}");

    let state = s.until("a ready repository", |s| {
        let state = s.state();
        let ready = state
            .repositories
            .iter()
            .any(|r| matches!(r.status, WireRepoStatus::Ready { .. }));
        ready.then_some(state)
    });
    assert!(state.providers.iter().any(|p| p.id == "git"));
    let repo = &state.repositories[0];
    assert_eq!(repo.provider, "git");
    assert_eq!(repo.path, "", "the repository is the folder itself");
    assert_eq!(repo.revision.as_deref(), Some("main"));
    assert!(repo.capabilities.contains(&"ignore".to_owned()));
    assert!(
        matches!(repo.status, WireRepoStatus::Ready { changes: 1, .. }),
        "{repo:?}"
    );

    // Badges: the folder summarises, the file has its own. (debug.log was
    // written while the folder was first listed and watched: it is read
    // again once watched.)
    let root = s.until("debug.log listed", |s| {
        let root = s.listed("");
        root.iter().any(|e| e.path == "debug.log").then_some(root)
    });
    let src = root.iter().find(|e| e.path == "src").unwrap();
    let badge = src.vcs.as_ref().expect("folder badge");
    assert!(badge.inherited && badge.change == "modified");
    let files = s.listed("src");
    let main = files.iter().find(|e| e.path == "src/main.rs").unwrap();
    assert_eq!(main.vcs.as_ref().unwrap().change, "modified");
    let changes = {
        let id = repo.id.clone();
        s.call(move |o| o.vcs_changes(&id)).unwrap()
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "src/main.rs");

    // Ignored: explained, with the rule's file and line.
    let log = root.iter().find(|e| e.path == "debug.log").unwrap();
    assert!(log.ignored);
    let why = s
        .call(|o| o.vcs_explain_ignore("debug.log"))
        .unwrap()
        .expect("a rule");
    assert_eq!(why.source.as_deref(), Some(".gitignore"));
    assert_eq!((why.line, why.pattern.as_str()), (1, "*.log"));
    assert!(!why.negated && !why.tracked);
    assert_eq!(
        s.call(|o| o.vcs_explain_ignore("src/main.rs")).unwrap(),
        None
    );
    assert!(matches!(
        s.call(|o| o.vcs_explain_ignore("missing.txt")),
        Err(BridgeError::NotFound(_))
    ));
    assert!(matches!(
        s.call(|o| o.vcs_changes("nope")),
        Err(BridgeError::NotFound(_))
    ));
}

#[test]
fn ignoring_a_file_is_a_reviewed_edit() {
    let s = session();
    fs::write(s.ws.join("notes.txt"), "n\n").unwrap();
    s.until("the listing", |s| {
        s.listed("")
            .iter()
            .any(|e| e.path == "notes.txt")
            .then_some(())
    });
    s.call(|o| o.vcs_ignore("notes.txt")).unwrap();
    let review = s.call(|o| Ok(o.review_state())).unwrap().expect("review");
    assert!(review.title.contains("notes.txt"), "{review:?}");
    assert!(review.files[0].path.ends_with(".gitignore"), "{review:?}");
    assert_eq!(
        fs::read_to_string(s.ws.join(".gitignore")).unwrap(),
        "*.log\n",
        "nothing is written before the review"
    );
    assert_eq!(
        s.call(|o| o.review_answer(true, &[])).unwrap(),
        ReviewOutcome::Applied
    );
    // Applied to the open buffer; saving it is the user's step (the core
    // test covers the saved rule taking effect).
    assert_eq!(
        fs::read_to_string(s.ws.join(".gitignore")).unwrap(),
        "*.log\n",
        "nothing is written until saved"
    );
}
