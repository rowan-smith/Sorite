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

/// Phase 3 task 007: change marks for an open editor, a comparison read
/// by the core with its hunks and Git's actions, and staging one hunk of
/// it, checked with Git.
#[test]
fn change_marks_comparisons_and_staging_through_the_host() {
    use sorite_web::vcs_diff::{WireComparison, WireDiffSide, WireSelection};
    let s = session();
    let text: String = (1..=12).map(|i| format!("line {i}\n")).collect();
    fs::write(s.ws.join("src/lib.txt"), &text).unwrap();
    git(&s.ws, &["add", "."]);
    git(&s.ws, &["commit", "-q", "-m", "lib"]);
    fs::write(
        s.ws.join("src/lib.txt"),
        text.replace("line 2\n", "line two\n")
            .replace("line 11\n", "line eleven\n"),
    )
    .unwrap();
    s.until("a ready repository", |s| {
        s.state()
            .repositories
            .iter()
            .any(|r| matches!(r.status, WireRepoStatus::Ready { .. }))
            .then_some(())
    });

    // The editor's marks: two modified lines against the index.
    let opened = s
        .owner
        .call_deferred_blocking(&s.g, |o, r| o.open_document("src/lib.txt", None, r))
        .unwrap();
    let doc = opened.doc.clone();
    let marks = s.until("change marks", |s| {
        let d = doc.clone();
        s.call(move |o| o.vcs_document_changes(&d)).unwrap()
    });
    assert_eq!(marks.base_label, "Index (staged)");
    assert_eq!(marks.revision, opened.state.revision);
    assert_eq!(marks.hunks.len(), 2);
    assert_eq!(marks.base_lines[0], vec!["line 2".to_owned()]);

    // What the provider offers for the file.
    let offer = s
        .call(|o| o.vcs_file_offer("src/lib.txt"))
        .unwrap()
        .expect("an offer");
    assert_eq!(offer.provider, "git");
    assert_eq!(offer.comparisons[0].id, "git.index-working");
    assert!(
        offer
            .actions
            .iter()
            .any(|a| a.id == "git.stage" && a.partial)
    );

    // Index ↔ disk, read by the core.
    let preset = offer.comparisons[0].clone();
    let id = s
        .call(move |o| o.vcs_compare("src/lib.txt", &preset.left, &preset.right))
        .unwrap();
    let comparison = s.until("the comparison", |s| {
        let id = id.clone();
        match s.call(move |o| o.vcs_comparison(&id)).unwrap() {
            WireComparison::Loading => None,
            other => Some(other),
        }
    });
    let WireComparison::Ready(ready) = comparison else {
        panic!("{comparison:?}")
    };
    let sorite_web::vcs_diff::WireReadyComparison {
        hunks,
        actions,
        left,
        right,
        unsaved,
        ..
    } = *ready;
    assert_eq!(left.label, "Index (staged)");
    assert_eq!(right.side, WireDiffSide::Disk);
    assert!(!unsaved);
    let hunks = hunks.unwrap();
    assert_eq!(hunks.len(), 2);
    assert_eq!(
        actions.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["git.stage"]
    );

    // Stage the first hunk only.
    let (cid, first) = (id.clone(), hunks[0].clone());
    s.call(move |o| {
        o.vcs_apply_change(
            "src/lib.txt",
            "git.stage",
            Some(&cid),
            Some(&WireSelection {
                old_lines: (first.old_start..first.old_start + first.old_len).collect(),
                new_lines: (first.new_start..first.new_start + first.new_len).collect(),
            }),
        )
    })
    .unwrap();
    let staged = s.until("the staged hunk", |_| {
        let out = Command::new("git")
            .current_dir(&s.ws)
            .args(["show", ":src/lib.txt"])
            .output()
            .unwrap();
        let shown = String::from_utf8_lossy(&out.stdout).into_owned();
        shown.contains("line two").then_some(shown)
    });
    assert!(
        staged.contains("line 11\n"),
        "only the first hunk: {staged}"
    );
    // The marks follow the new index: one change left.
    s.until("marks against the new index", |s| {
        let d = doc.clone();
        s.call(move |o| o.vcs_document_changes(&d))
            .unwrap()
            .filter(|m| m.hunks.len() == 1)
    });
    // Closing forgets the comparison.
    let cid = id.clone();
    s.call(move |o| o.vcs_close_comparison(&cid)).unwrap();
    assert!(matches!(
        s.call(move |o| o.vcs_comparison(&id)),
        Err(BridgeError::NotFound(_))
    ));
}

#[test]
fn operations_are_planned_confirmed_and_run_through_the_host() {
    use sorite_web::vcs_ops::{WireChoices, WireOperationRunState};
    use std::collections::BTreeMap;
    let s = session();
    let offers = s.call(|o| o.vcs_operations("")).unwrap();
    let git_offer = s.until("the Git repository", |s| {
        s.call(|o| o.vcs_operations(""))
            .unwrap()
            .into_iter()
            .find(|o| o.target.provider == "git" && o.target.repository)
    });
    drop(offers);
    assert!(
        git_offer
            .operations
            .iter()
            .any(|op| op.id == "git.branch-create")
    );
    let target = git_offer.target.clone();

    // Argument values arrive in the background.
    let t = target.clone();
    let id = s
        .call(move |o| o.vcs_operation_choices(&t, "git.branches", &BTreeMap::new()))
        .unwrap();
    let branches = s.until("the branch list", |s| {
        let id = id.clone();
        match s.call(move |o| o.vcs_choices(&id)).unwrap() {
            WireChoices::Ready { choices } => Some(choices),
            WireChoices::Loading => None,
            WireChoices::Failed { message } => panic!("{message}"),
        }
    });
    assert_eq!(branches[0].value, "main");

    // A ref-only operation runs without confirmation or trust.
    let t = target.clone();
    let args: BTreeMap<String, String> = [("name", "topic"), ("switch", "false")]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let plan = s
        .call(move |o| o.vcs_plan_operation(&t, "git.branch-create", &args))
        .unwrap();
    assert!(!plan.needs_confirmation && plan.needs_permission.is_none());
    assert!(plan.commands[0].starts_with("git branch"));
    let p = plan.id.clone();
    assert!(
        s.call(move |o| o.vcs_operation_approval(&p))
            .unwrap()
            .is_none()
    );
    let p = plan.id.clone();
    let run = s.call(move |o| o.vcs_run_operation(&p, false)).unwrap();
    let done = s.until("the run", |s| {
        let run = run.clone();
        s.call(|o| Ok(o.vcs_operation_runs()))
            .unwrap()
            .into_iter()
            .find(|r| r.id == run && !matches!(r.state, WireOperationRunState::Running { .. }))
    });
    assert!(
        matches!(done.state, WireOperationRunState::Done { .. }),
        "{done:?}"
    );

    // A network operation needs the host's confirmation and the folder's
    // permission; the page cannot supply either.
    let remote = s.ws.parent().unwrap().join("remote.git");
    fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "-q", "--bare"]);
    git(
        &s.ws,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    let t = target.clone();
    let args: BTreeMap<String, String> = [("remote".to_owned(), "origin".to_owned())].into();
    let plan = s
        .call(move |o| o.vcs_plan_operation(&t, "git.fetch", &args))
        .unwrap();
    assert!(plan.needs_confirmation && plan.impact.network);
    assert!(plan.needs_permission.is_some());
    let p = plan.id.clone();
    let (title, message) = s
        .call(move |o| o.vcs_operation_approval(&p))
        .unwrap()
        .unwrap();
    assert_eq!(title, "Fetch");
    assert!(message.contains("contacts a remote"), "{message}");
    let p = plan.id.clone();
    let err = s.call(move |o| o.vcs_run_operation(&p, false)).unwrap_err();
    assert!(err.to_string().contains("confirmation"), "{err}");
    // The plan was used up by the refused attempt.
    let p = plan.id.clone();
    assert!(s.call(move |o| o.vcs_run_operation(&p, true)).is_err());
    let t = target.clone();
    let args: BTreeMap<String, String> = [("remote".to_owned(), "origin".to_owned())].into();
    let plan = s
        .call(move |o| o.vcs_plan_operation(&t, "git.fetch", &args))
        .unwrap();
    let p = plan.id.clone();
    let err = s.call(move |o| o.vcs_run_operation(&p, true)).unwrap_err();
    assert!(err.to_string().contains("restricted"), "{err}");
    // Unknown and destructive requests never reach Git.
    let t = target.clone();
    let args: BTreeMap<String, String> = [("force".to_owned(), "true".to_owned())].into();
    assert!(
        s.call(move |o| o.vcs_plan_operation(&t, "git.push", &args))
            .is_err()
    );
    let t = target;
    assert!(
        s.call(move |o| o.vcs_plan_operation(&t, "git.reset", &BTreeMap::new()))
            .is_err()
    );
}
