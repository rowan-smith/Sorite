//! Git operations through the shared framework against real temporary
//! repositories and a local bare remote: commits and amend, branches,
//! remotes, push/fetch/pull, stash, tags, reflog, merge, rebase
//! (interactive too), cherry-pick, revert and bisect, with conflicts,
//! continue and abort; refused destructive requests; authentication
//! failure and cancellation against a local HTTP server. No personal
//! credentials or network: every remote is a folder or 127.0.0.1.

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{ctx, git, temp, write};
use ide_vcs::git::{GitProvider, GlobalExcludes};
use ide_vcs::{
    Consent, OperationContext, OperationOutcome, OperationRequest, Repository, Target, VcsError,
    VcsProvider,
};

struct Fixture {
    _t: tempfile::TempDir,
    base: PathBuf,
    ws: PathBuf,
    remote: PathBuf,
    provider: GitProvider,
}

/// Settings the provider's own Git reads from the repository (it uses the
/// person's configuration otherwise).
fn local_config(dir: &Path) {
    for (k, v) in [
        ("user.name", "t"),
        ("user.email", "t@example.invalid"),
        ("commit.gpgSign", "false"),
        ("tag.gpgSign", "false"),
        ("credential.helper", ""),
        ("core.autocrlf", "false"),
        ("pull.rebase", "false"),
    ] {
        git(dir, &["config", k, v]);
    }
}

fn fixture() -> Fixture {
    let (t, base) = temp();
    let remote = base.join("remote.git");
    std::fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "-q", "--bare"]);
    let ws = base.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    git(&ws, &["init", "-q"]);
    local_config(&ws);
    write(&ws.join("a.txt"), "one\ntwo\nthree\n");
    git(&ws, &["add", "."]);
    git(&ws, &["commit", "-q", "-m", "init"]);
    git(&ws, &["remote", "add", "origin", remote.to_str().unwrap()]);
    Fixture {
        _t: t,
        base,
        ws,
        remote,
        provider: GitProvider::discovered(GlobalExcludes::None),
    }
}

impl Fixture {
    fn repo(&self) -> Repository {
        ide_vcs::git::probe(&self.ws).remove(0)
    }

    fn run(&self, request: OperationRequest) -> Result<OperationOutcome, VcsError> {
        let repo = self.repo();
        run_on(
            &self.provider,
            Target::Repository(&repo),
            &request,
            &self.ws,
            true,
        )
    }

    fn ok(&self, request: OperationRequest) -> OperationOutcome {
        let name = request.operation.clone();
        self.run(request).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.ws, args).trim().to_owned()
    }

    fn commit_file(&self, name: &str, text: &str, message: &str) {
        write(&self.ws.join(name), text);
        git(&self.ws, &["add", "."]);
        git(&self.ws, &["commit", "-q", "-m", message]);
    }
}

fn run_on(
    provider: &GitProvider,
    target: Target<'_>,
    request: &OperationRequest,
    workspace: &Path,
    consent: bool,
) -> Result<OperationOutcome, VcsError> {
    provider.plan_operation(target, request)?;
    let ctx = OperationContext {
        status: ctx(workspace),
        consent: Consent {
            repository_code: consent,
        },
        progress: Arc::new(|_| {}),
    };
    provider.run_operation(target, request, &ctx)
}

fn op(id: &str) -> OperationRequest {
    OperationRequest::new(id)
}

#[test]
fn commits_branches_remotes_and_tags() {
    let f = fixture();
    // Commit staged and tracked changes, then amend the message.
    write(&f.ws.join("a.txt"), "one\nTWO\nthree\n");
    f.ok(op("git.commit").arg("message", "second").arg("all", "true"));
    assert_eq!(f.git(&["log", "-1", "--format=%s"]), "second");
    f.ok(op("git.commit")
        .arg("message", "second, amended")
        .arg("amend", "true"));
    assert_eq!(f.git(&["log", "-1", "--format=%s"]), "second, amended");
    assert_eq!(f.git(&["rev-list", "--count", "HEAD"]), "2");
    assert!(matches!(
        f.run(op("git.commit")),
        Err(VcsError::Refused(m)) if m.contains("message")
    ));

    // Push with upstream, then branches.
    f.ok(op("git.push")
        .arg("remote", "origin")
        .arg("set_upstream", "true"));
    assert_eq!(
        git(&f.remote, &["log", "-1", "--format=%s", "main"]).trim(),
        "second, amended"
    );
    f.ok(op("git.branch-create").arg("name", "topic"));
    assert_eq!(f.git(&["branch", "--show-current"]), "topic");
    f.ok(op("git.switch").arg("branch", "main"));
    f.ok(op("git.branch-create")
        .arg("name", "side")
        .arg("switch", "false"));
    assert_eq!(f.git(&["branch", "--show-current"]), "main");
    f.ok(op("git.branch-rename")
        .arg("branch", "side")
        .arg("new_name", "side2"));
    assert!(f.git(&["branch", "--list", "side2"]).contains("side2"));
    f.ok(op("git.branch-delete").arg("branch", "side2"));
    assert!(f.git(&["branch", "--list", "side2"]).is_empty());
    // Renaming onto an existing branch is refused by Git (`-m`, not `-M`).
    let err = f
        .run(
            op("git.branch-rename")
                .arg("branch", "topic")
                .arg("new_name", "main"),
        )
        .unwrap_err();
    assert!(err.to_string().contains("already exists"), "{err}");

    // Remote configuration.
    let other = f.base.join("other.git");
    f.ok(op("git.remote-add")
        .arg("name", "backup")
        .arg("url", other.to_str().unwrap()));
    f.ok(op("git.remote-rename")
        .arg("name", "backup")
        .arg("new_name", "spare"));
    f.ok(op("git.remote-set-url")
        .arg("name", "spare")
        .arg("url", f.remote.to_str().unwrap()));
    f.ok(op("git.fetch").arg("remote", "spare").arg("prune", "true"));
    f.ok(op("git.set-upstream").arg("upstream", "spare/main"));
    assert_eq!(f.git(&["rev-parse", "--abbrev-ref", "@{u}"]), "spare/main");
    f.ok(op("git.remote-remove").arg("name", "spare"));
    assert_eq!(f.git(&["remote"]), "origin");

    // Tags and the reflog.
    f.ok(op("git.tag-create").arg("name", "v1"));
    f.ok(op("git.tag-create")
        .arg("name", "v2")
        .arg("message", "Release two"));
    assert_eq!(f.git(&["cat-file", "-t", "v2"]), "tag");
    let tags = f.ok(op("git.tag-list"));
    let names: Vec<&str> = tags.items.iter().map(|c| c.value.as_str()).collect();
    assert!(names.contains(&"v1") && names.contains(&"v2"), "{names:?}");
    let shown = f.ok(op("git.tag-show").arg("tag", "v2"));
    assert!(
        shown.items.iter().any(|c| c.label.contains("Release two")),
        "{shown:?}"
    );
    let reflog = f.ok(op("git.reflog"));
    assert!(reflog.items.len() >= 3);

    // Choices for the UI come from the repository.
    let ctx = ctx(&f.ws);
    let branches = f
        .provider
        .choices(&f.repo(), "git.branches", &op("x"), &ctx)
        .unwrap();
    assert!(branches.iter().any(|c| c.value == "topic"));
    let remotes = f
        .provider
        .choices(&f.repo(), "git.remotes", &op("x"), &ctx)
        .unwrap();
    assert_eq!(remotes.len(), 1);
}

#[test]
fn pull_push_rejection_and_clone() {
    let f = fixture();
    f.ok(op("git.push")
        .arg("remote", "origin")
        .arg("set_upstream", "true"));
    // Another clone pushes a commit.
    let target = Target::Folder(&f.base);
    run_on(
        &f.provider,
        target,
        &op("git.clone")
            .arg("url", f.remote.to_str().unwrap())
            .arg("name", "other"),
        &f.base,
        true,
    )
    .unwrap();
    let other = f.base.join("other");
    assert!(other.join("a.txt").is_file());
    local_config(&other);
    write(&other.join("b.txt"), "b\n");
    git(&other, &["add", "."]);
    git(&other, &["commit", "-q", "-m", "from other"]);
    git(&other, &["push", "-q", "origin", "main"]);
    // Cloning onto an existing folder is refused.
    assert!(
        f.provider
            .plan_operation(
                target,
                &op("git.clone")
                    .arg("url", f.remote.to_str().unwrap())
                    .arg("name", "other"),
            )
            .is_err()
    );

    // A diverged push is rejected, never forced.
    f.commit_file("c.txt", "c\n", "local");
    let err = f.run(op("git.push").arg("remote", "origin")).unwrap_err();
    assert!(err.to_string().contains("never forces"), "{err}");
    // Fast-forward-only pull refuses to merge diverged history; merge works.
    assert!(f.run(op("git.pull").arg("remote", "origin")).is_err());
    f.ok(op("git.pull")
        .arg("remote", "origin")
        .arg("branch", "main")
        .arg("mode", "merge"));
    assert!(f.ws.join("b.txt").is_file());
    f.ok(op("git.push").arg("remote", "origin"));

    // Initialise a new folder.
    let fresh = f.base.join("fresh");
    std::fs::create_dir_all(&fresh).unwrap();
    run_on(
        &f.provider,
        Target::Folder(&fresh),
        &op("git.init"),
        &f.base,
        false,
    )
    .unwrap();
    assert!(fresh.join(".git").is_dir());
}

#[test]
fn stash_create_inspect_apply_and_delete() {
    let f = fixture();
    write(&f.ws.join("a.txt"), "changed\n");
    write(&f.ws.join("new.txt"), "untracked\n");
    f.ok(op("git.stash-push")
        .arg("message", "wip")
        .arg("untracked", "true"));
    assert_eq!(f.git(&["status", "--porcelain"]), "");
    let list = f.ok(op("git.stash-list"));
    assert_eq!(list.items.len(), 1);
    assert_eq!(list.items[0].value, "stash@{0}");
    assert!(list.items[0].label.contains("wip"));
    let shown = f.ok(op("git.stash-show").arg("stash", "stash@{0}"));
    assert!(shown.items.iter().any(|c| c.label.contains("a.txt")));
    f.ok(op("git.stash-apply").arg("stash", "stash@{0}"));
    assert_eq!(
        std::fs::read_to_string(f.ws.join("a.txt")).unwrap(),
        "changed\n"
    );
    assert!(f.ws.join("new.txt").is_file());
    assert!(matches!(
        f.run(op("git.stash-drop").arg("stash", "stash@{0}; rm -rf")),
        Err(VcsError::Refused(_))
    ));
    f.ok(op("git.stash-drop").arg("stash", "stash@{0}"));
    assert!(f.ok(op("git.stash-list")).items.is_empty());
}

/// `main` and `topic` both change line two of `a.txt`.
fn diverged(f: &Fixture) {
    git(&f.ws, &["switch", "-q", "-c", "topic"]);
    f.commit_file("a.txt", "one\ntopic\nthree\n", "topic change");
    git(&f.ws, &["switch", "-q", "main"]);
    f.commit_file("a.txt", "one\nmain\nthree\n", "main change");
}

#[test]
fn merge_conflicts_continue_and_abort() {
    let f = fixture();
    diverged(&f);
    let out = f.ok(op("git.merge").arg("revision", "topic"));
    assert_eq!(out.interrupted.as_deref(), Some("merge"));
    assert_eq!(out.conflicts, vec![f.ws.join("a.txt")]);
    // Continue and abort are offered while it is in progress.
    let ids: Vec<String> = f
        .provider
        .operations(Target::Repository(&f.repo()))
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert!(ids.contains(&"git.continue".to_owned()) && ids.contains(&"git.abort".to_owned()));
    f.ok(op("git.abort"));
    assert_eq!(f.git(&["status", "--porcelain"]), "");
    assert!(
        !f.provider
            .operations(Target::Repository(&f.repo()))
            .iter()
            .any(|s| s.id == "git.abort")
    );

    // Resolve and continue.
    let out = f.ok(op("git.merge").arg("revision", "topic"));
    assert_eq!(out.interrupted.as_deref(), Some("merge"));
    write(&f.ws.join("a.txt"), "one\nboth\nthree\n");
    git(&f.ws, &["add", "a.txt"]);
    f.ok(op("git.continue"));
    assert_eq!(f.git(&["rev-list", "--count", "--merges", "HEAD"]), "1");
    assert!(f.run(op("git.continue")).is_err());
}

#[test]
fn rebase_cherry_pick_and_revert() {
    let f = fixture();
    diverged(&f);
    // Rebase with a conflict, then abort: nothing changed.
    let before = f.git(&["rev-parse", "HEAD"]);
    let out = f.ok(op("git.rebase").arg("onto", "topic"));
    assert_eq!(out.interrupted.as_deref(), Some("rebase"));
    f.ok(op("git.abort"));
    assert_eq!(f.git(&["rev-parse", "HEAD"]), before);

    // Cherry-pick with a conflict, resolved and continued.
    let topic = f.git(&["rev-parse", "topic"]);
    let out = f.ok(op("git.cherry-pick").arg("commit", &topic));
    assert_eq!(out.interrupted.as_deref(), Some("cherry-pick"));
    write(&f.ws.join("a.txt"), "one\npicked\nthree\n");
    git(&f.ws, &["add", "a.txt"]);
    f.ok(op("git.continue"));
    assert_eq!(f.git(&["log", "-1", "--format=%s"]), "topic change");

    // A clean cherry-pick and a revert.
    f.commit_file("x.txt", "x\n", "add x");
    let x = f.git(&["rev-parse", "HEAD"]);
    f.ok(op("git.revert").arg("commit", &x));
    assert!(!f.ws.join("x.txt").exists());
    f.ok(op("git.cherry-pick").arg("commit", &x));
    assert!(f.ws.join("x.txt").is_file());

    // A rebase without conflicts.
    git(&f.ws, &["switch", "-q", "-c", "feature", "topic"]);
    f.commit_file("f.txt", "f\n", "feature work");
    f.ok(op("git.rebase").arg("onto", "main"));
    assert_eq!(f.git(&["merge-base", "--is-ancestor", "main", "HEAD"]), "");
}

#[test]
fn interactive_rebase_follows_the_reviewed_plan() {
    let f = fixture();
    for (i, name) in ["one", "two", "three", "four"].iter().enumerate() {
        f.commit_file(&format!("{name}.txt"), &format!("{i}\n"), name);
    }
    let repo = f.repo();
    let base = "HEAD~4";
    let commits = f
        .provider
        .choices(
            &repo,
            "git.rebase-todo",
            &op("x").arg("base", base),
            &ctx(&f.ws),
        )
        .unwrap();
    assert_eq!(commits.len(), 4);
    assert!(commits[0].label.ends_with("one"));
    let id = |i: usize| commits[i].value[..12].to_owned();
    let plan = format!(
        "pick {}\nreword {} Second, reworded\nfixup {}\ndrop {}\n",
        id(0),
        id(1),
        id(2),
        id(3)
    );
    let request = op("git.rebase-interactive")
        .arg("base", base)
        .arg("plan", &plan);
    let reviewed = f
        .provider
        .plan_operation(Target::Repository(&repo), &request)
        .unwrap();
    assert!(reviewed.impact.rewrites_history && reviewed.impact.destructive);
    f.ok(request);
    assert_eq!(
        f.git(&["log", "--format=%s", "-3"]),
        "Second, reworded\none\ninit"
    );
    assert!(f.ws.join("three.txt").is_file());
    assert!(!f.ws.join("four.txt").exists());

    // A plan that leaves a commit out is stale, not a silent drop.
    f.commit_file("five.txt", "5\n", "five");
    f.commit_file("six.txt", "6\n", "six");
    let commits = f
        .provider
        .choices(
            &f.repo(),
            "git.rebase-todo",
            &op("x").arg("base", "HEAD~2"),
            &ctx(&f.ws),
        )
        .unwrap();
    let partial = format!("pick {}\n", &commits[0].value[..12]);
    let err = f
        .run(
            op("git.rebase-interactive")
                .arg("base", "HEAD~2")
                .arg("plan", &partial),
        )
        .unwrap_err();
    assert!(matches!(err, VcsError::Stale(_)), "{err}");
    assert_eq!(f.git(&["log", "-1", "--format=%s"]), "six");
}

#[test]
fn bisect_finds_the_first_bad_commit() {
    let f = fixture();
    for i in 1..=8 {
        let text = if i >= 5 { "bad" } else { "good" };
        f.commit_file("state.txt", &format!("{text} {i}\n"), &format!("c{i}"));
    }
    let good = f.git(&["rev-parse", "HEAD~7"]);
    let mut out = f.ok(op("git.bisect-start").arg("good", &good));
    let mut steps = 0;
    while !out.message.contains("first bad commit") {
        steps += 1;
        assert!(steps < 10, "bisect did not finish: {out:?}");
        let bad = std::fs::read_to_string(f.ws.join("state.txt"))
            .unwrap()
            .starts_with("bad");
        out = f.ok(op(if bad {
            "git.bisect-bad"
        } else {
            "git.bisect-good"
        }));
    }
    let first = f.git(&["log", "-1", "--format=%H", "--grep=^c5$", "main"]);
    assert!(out.message.starts_with(&first), "{}", out.message);
    f.ok(op("git.bisect-reset"));
    assert_eq!(f.git(&["branch", "--show-current"]), "main");
}

#[test]
fn destructive_and_unconsented_requests_are_refused() {
    let f = fixture();
    git(&f.ws, &["switch", "-q", "-c", "unmerged"]);
    f.commit_file("u.txt", "u\n", "unmerged work");
    git(&f.ws, &["switch", "-q", "main"]);
    let err = f
        .run(op("git.branch-delete").arg("branch", "unmerged"))
        .unwrap_err();
    assert!(err.to_string().contains("not fully merged"), "{err}");
    assert!(!f.git(&["branch", "--list", "unmerged"]).is_empty());
    for (id, arg) in [("git.push", "force"), ("git.branch-delete", "force")] {
        assert!(
            f.run(op(id).arg("branch", "unmerged").arg(arg, "true"))
                .is_err()
        );
    }
    for id in ["git.reset", "git.clean", "git.checkout-paths"] {
        assert!(matches!(f.run(op(id)), Err(VcsError::Refused(_))), "{id}");
    }
    // Without execution permission: hooks may run on commit, so it is
    // refused; ref-only operations run hardened.
    let repo = f.repo();
    let hook = f.ws.join(".git/hooks/pre-commit");
    write(&hook, "#!/bin/sh\ntouch hook-ran\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    write(&f.ws.join("a.txt"), "x\n");
    let err = run_on(
        &f.provider,
        Target::Repository(&repo),
        &op("git.commit").arg("message", "m").arg("all", "true"),
        &f.ws,
        false,
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("allow running workspace code"),
        "{err}"
    );
    run_on(
        &f.provider,
        Target::Repository(&repo),
        &op("git.branch-create")
            .arg("name", "plain")
            .arg("switch", "false"),
        &f.ws,
        false,
    )
    .unwrap();
    assert!(!f.ws.join("hook-ran").exists());
    // With consent the person's hooks run, as Git would run them.
    f.ok(op("git.commit").arg("message", "m").arg("all", "true"));
    #[cfg(unix)]
    assert!(f.ws.join("hook-ran").exists());
}

/// A local HTTP server: `401` with a Basic challenge, or (hang) never
/// answering.
fn http_server(hang: bool) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/repo.git",
        listener.local_addr().unwrap().port()
    );
    let handle = std::thread::spawn(move || {
        listener.set_nonblocking(false).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buf = [0u8; 4096];
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = stream.read(&mut buf);
            if hang {
                std::thread::sleep(Duration::from_secs(15));
                break;
            }
            let _ = stream.write_all(
                b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"t\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            if Instant::now() > deadline {
                break;
            }
            if buf.starts_with(b"GET") && buf.windows(9).any(|w| w == b"info/refs") {
                // One challenge is enough for Git to give up.
                break;
            }
        }
    });
    (url, handle)
}

#[test]
fn remote_authentication_failure_is_reported_without_prompting() {
    let f = fixture();
    let (url, server) = http_server(false);
    git(&f.ws, &["remote", "add", "locked", &url]);
    let started = Instant::now();
    let err = f.run(op("git.fetch").arg("remote", "locked")).unwrap_err();
    assert!(err.to_string().contains("refused the credentials"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(60));
    let _ = server.join();
}

/// SSH is told never to prompt on a terminal: it asks a program that
/// declines (`SSH_ASKPASS_REQUIRE=force`), so a passphrase or host-key
/// question fails at once instead of stopping the process.
#[cfg(unix)]
#[test]
fn ssh_never_prompts_on_a_terminal() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    let seen = f.ws.parent().unwrap().join("ssh-env.txt");
    let fake = f.ws.parent().unwrap().join("fake-ssh");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho \"require=$SSH_ASKPASS_REQUIRE askpass=$SSH_ASKPASS\" > '{}'\n\"$SSH_ASKPASS\" 'passphrase?' && exit 0\necho 'Permission denied (publickey).' >&2\nexit 255\n",
            seen.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    git(
        &f.ws,
        &["config", "core.sshCommand", fake.to_str().unwrap()],
    );
    git(
        &f.ws,
        &["remote", "add", "far", "ssh://git@example.invalid/x.git"],
    );
    let started = Instant::now();
    let err = f.run(op("git.fetch").arg("remote", "far")).unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(60), "{err}");
    let env = std::fs::read_to_string(&seen).expect("ssh ran");
    assert!(env.contains("require=force"), "{env}");
    assert!(
        env.contains("askpass=/usr/bin/false") || env.contains("askpass=/bin/false"),
        "{env}"
    );
}

#[test]
fn a_hanging_remote_can_be_cancelled() {
    let f = fixture();
    let (url, _server) = http_server(true);
    git(&f.ws, &["remote", "add", "slow", &url]);
    let repo = f.repo();
    let status = ctx(&f.ws);
    let cancel = status.cancel.clone();
    let ctx = OperationContext {
        status,
        consent: Consent {
            repository_code: true,
        },
        progress: Arc::new(|_| {}),
    };
    let request = op("git.fetch").arg("remote", "slow");
    let provider = &f.provider;
    let started = Instant::now();
    let result = std::thread::scope(|s| {
        let run = s.spawn(|| provider.run_operation(Target::Repository(&repo), &request, &ctx));
        std::thread::sleep(Duration::from_millis(500));
        cancel.cancel();
        run.join().unwrap()
    });
    assert!(matches!(result, Err(VcsError::Cancelled)), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
}
