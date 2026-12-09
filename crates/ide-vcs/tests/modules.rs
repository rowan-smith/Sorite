//! Git submodules and linked worktrees through the shared operation
//! framework, against real repositories with local remotes: nested
//! submodules that are not initialised, initialised by an approved update,
//! dirty and detached; the parent's gitlink staged separately from the
//! submodule's own index; add and remove with the metadata shown first;
//! worktrees created, listed and removed, with branches already checked
//! out elsewhere refused.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{ctx, git, temp, write};
use ide_vcs::git::{GitProvider, GlobalExcludes};
use ide_vcs::{
    Change, ChangeRequest, Consent, OperationContext, OperationOutcome, OperationRequest,
    Repository, Target, VcsError, VcsProvider,
};

fn local_config(dir: &Path) {
    for (k, v) in [
        ("user.name", "t"),
        ("user.email", "t@example.invalid"),
        ("commit.gpgSign", "false"),
        ("core.autocrlf", "false"),
    ] {
        git(dir, &["config", k, v]);
    }
}

fn new_repo(dir: &Path, file: &str) {
    std::fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    local_config(dir);
    write(&dir.join(file), "hello\n");
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "init"]);
}

/// Local remotes need file transport, which Git disables for submodules
/// unless the person allows it.
fn provider() -> GitProvider {
    GitProvider::discovered(GlobalExcludes::None)
        .with_operation_config(&["protocol.file.allow=always"])
}

fn repo_at(dir: &Path) -> Repository {
    ide_vcs::git::probe(dir)
        .into_iter()
        .find(|r| r.root == dir)
        .unwrap()
}

fn run(
    p: &GitProvider,
    dir: &Path,
    request: OperationRequest,
) -> Result<OperationOutcome, VcsError> {
    let repo = repo_at(dir);
    let target = Target::Repository(&repo);
    p.plan_operation(target, &request)?;
    let ctx = OperationContext {
        status: ctx(dir),
        consent: Consent {
            repository_code: true,
        },
        progress: Arc::new(|_| {}),
    };
    p.run_operation(target, &request, &ctx)
}

fn ok(p: &GitProvider, dir: &Path, request: OperationRequest) -> OperationOutcome {
    let name = request.operation.clone();
    run(p, dir, request).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn op(id: &str) -> OperationRequest {
    OperationRequest::new(id)
}

fn detail<'a>(out: &'a OperationOutcome, value: &str) -> &'a str {
    out.items
        .iter()
        .find(|i| i.value == value)
        .unwrap_or_else(|| panic!("no item {value} in {:?}", out.items))
        .detail
        .as_deref()
        .unwrap_or_default()
}

/// `parent` has submodule `lib`, which has submodule `inner`; `clone` is
/// a fresh clone of `parent` whose submodules were never set up.
struct Nested {
    _t: tempfile::TempDir,
    base: PathBuf,
    clone: PathBuf,
}

fn nested() -> Nested {
    let (t, base) = temp();
    new_repo(&base.join("inner"), "inner.txt");
    new_repo(&base.join("lib"), "lib.txt");
    let lib = base.join("lib");
    git(
        &lib,
        &[
            "submodule",
            "add",
            "-q",
            base.join("inner").to_str().unwrap(),
            "inner",
        ],
    );
    git(&lib, &["commit", "-qm", "add inner"]);
    new_repo(&base.join("parent"), "main.txt");
    let parent = base.join("parent");
    git(
        &parent,
        &["submodule", "add", "-q", lib.to_str().unwrap(), "lib"],
    );
    git(&parent, &["commit", "-qm", "add lib"]);
    git(&base, &["clone", "-q", parent.to_str().unwrap(), "clone"]);
    let clone = base.join("clone");
    local_config(&clone);
    Nested { _t: t, base, clone }
}

#[test]
fn submodules_are_inspected_and_updated_only_when_asked() {
    let n = nested();
    let p = provider();
    // Discovery only reads files: the submodule is declared, not set up.
    let found = ide_vcs::git::probe(&n.clone);
    let lib = found
        .iter()
        .find(|r| r.root == n.clone.join("lib"))
        .unwrap();
    assert!(!lib.initialised && lib.has_label("git.uninitialised"));
    assert!(!n.clone.join("lib/lib.txt").exists());
    let list = ok(&p, &n.clone, op("git.submodule-list"));
    assert_eq!(list.items.len(), 1);
    assert!(detail(&list, "lib").contains("not initialised"));

    // A recursive update downloads: it needs confirmation (the core asks
    // before running it) and says nested submodules are included.
    let repo = repo_at(&n.clone);
    let plan = p
        .plan_operation(
            Target::Repository(&repo),
            &op("git.submodule-update").arg("recursive", "true"),
        )
        .unwrap();
    assert!(plan.impact.network && plan.impact.needs_confirmation());
    assert!(plan.impact.runs_repository_code && plan.impact.changes_working_tree);
    assert!(plan.warnings.iter().any(|w| w.contains("Nested")));
    assert!(plan.commands[0].contains("--recursive") && plan.commands[0].contains("--init"));
    // Without permission to run repository code it is refused.
    let ctx_no = OperationContext {
        status: ctx(&n.clone),
        consent: Consent::default(),
        progress: Arc::new(|_| {}),
    };
    assert!(matches!(
        p.run_operation(
            Target::Repository(&repo),
            &op("git.submodule-update").arg("recursive", "true"),
            &ctx_no
        ),
        Err(VcsError::Refused(_))
    ));
    assert!(!n.clone.join("lib/lib.txt").exists());
    // Unknown paths are refused.
    assert!(run(&p, &n.clone, op("git.submodule-update").arg("path", "nope")).is_err());

    ok(
        &p,
        &n.clone,
        op("git.submodule-update").arg("recursive", "true"),
    );
    assert!(n.clone.join("lib/inner/inner.txt").exists());
    let list = ok(&p, &n.clone, op("git.submodule-list"));
    assert_eq!(list.items.len(), 2, "{:?}", list.items);
    let d = detail(&list, "lib");
    assert!(
        d.contains("detached HEAD") && !d.contains("differs") && !d.contains("modified"),
        "{d}"
    );
    assert!(
        list.items
            .iter()
            .any(|i| i.value == "lib/inner" && i.label.starts_with("  "))
    );
    // Not recursive: only the first level.
    let flat = ok(
        &p,
        &n.clone,
        op("git.submodule-list").arg("recursive", "false"),
    );
    assert_eq!(flat.items.len(), 1);

    // Dirty and moved states.
    write(&n.clone.join("lib/lib.txt"), "changed\n");
    write(&n.clone.join("lib/new.txt"), "untracked\n");
    let d = ok(&p, &n.clone, op("git.submodule-list"));
    let d = detail(&d, "lib");
    assert!(d.contains("modified") && d.contains("untracked"), "{d}");

    // Parent gitlink vs submodule staging: committing inside the
    // submodule moves its HEAD; the parent shows the submodule changed and
    // stages only the new gitlink.
    let lib_dir = n.clone.join("lib");
    local_config(&lib_dir);
    let lib_repo = repo_at(&lib_dir);
    assert!(lib_repo.has_label("git.submodule"));
    let c = ctx(&n.clone);
    p.apply_change(
        &lib_repo,
        &ChangeRequest {
            action: "git.stage".into(),
            path: lib_dir.join("lib.txt"),
            old_path: None,
            partial: None,
        },
        &c,
    )
    .unwrap();
    assert_eq!(
        git(&lib_dir, &["diff", "--cached", "--name-only"]).trim(),
        "lib.txt"
    );
    assert_eq!(
        git(&n.clone, &["diff", "--cached", "--name-only"]).trim(),
        ""
    );
    git(&lib_dir, &["commit", "-qm", "lib change"]);
    let moved = git(&lib_dir, &["rev-parse", "HEAD"]).trim().to_owned();
    let d = ok(&p, &n.clone, op("git.submodule-list"));
    assert!(detail(&d, "lib").contains("(differs)"));
    let status = p.status(&repo_at(&n.clone), &c).unwrap();
    let entry = status.files.iter().find(|f| f.path == lib_dir).unwrap();
    assert_eq!(entry.change, Change::Modified);
    assert!(entry.states.iter().any(|s| s.id == "git.submodule"));
    p.apply_change(
        &repo_at(&n.clone),
        &ChangeRequest {
            action: "git.stage".into(),
            path: lib_dir.clone(),
            old_path: None,
            partial: None,
        },
        &c,
    )
    .unwrap();
    let staged = git(&n.clone, &["ls-files", "-s", "--", "lib"]);
    assert!(
        staged.starts_with("160000 ") && staged.contains(&moved),
        "{staged}"
    );
    assert_eq!(
        git(&n.clone, &["diff", "--cached", "--name-only"]).trim(),
        "lib"
    );
    // Each submodule is its own repository: its history is its own.
    let history = p
        .history(
            &lib_repo,
            &ide_vcs::HistoryQuery {
                scope: ide_vcs::HistoryScope::Repository,
                filter: Default::default(),
                cursor: None,
                limit: 10,
            },
            &c,
        )
        .unwrap();
    assert_eq!(history.revisions[0].subject, "lib change");

    // Sync rewrites configuration only.
    let repo = repo_at(&n.clone);
    let sync = p
        .plan_operation(
            Target::Repository(&repo),
            &op("git.submodule-sync").arg("recursive", "true"),
        )
        .unwrap();
    assert!(!sync.impact.needs_confirmation() && !sync.impact.runs_repository_code);
    ok(
        &p,
        &n.clone,
        op("git.submodule-sync").arg("recursive", "true"),
    );
}

#[test]
fn submodules_are_added_and_removed_with_their_metadata_shown() {
    let n = nested();
    let p = provider();
    let ws = n.clone.clone();
    let repo = repo_at(&ws);
    let url = n.base.join("inner");
    let url = url.to_str().unwrap();
    for bad in ["../outside", "-x", ".git/x", "lib"] {
        assert!(
            p.plan_operation(
                Target::Repository(&repo),
                &op("git.submodule-add").arg("url", url).arg("path", bad)
            )
            .is_err(),
            "{bad}"
        );
    }
    assert!(
        p.plan_operation(
            Target::Repository(&repo),
            &op("git.submodule-add")
                .arg("url", "ext::sh -c x")
                .arg("path", "v")
        )
        .is_err()
    );
    let request = op("git.submodule-add")
        .arg("url", url)
        .arg("path", "vendor/inner");
    let plan = p
        .plan_operation(Target::Repository(&repo), &request)
        .unwrap();
    assert!(
        plan.affected
            .iter()
            .any(|a| a.starts_with(".gitmodules: [submodule \"vendor/inner\"]"))
    );
    assert!(plan.impact.needs_confirmation());
    assert_eq!(plan.creates, Some(ws.join("vendor").join("inner")));
    ok(&p, &ws, request);
    let modules = std::fs::read_to_string(ws.join(".gitmodules")).unwrap();
    assert!(modules.contains("path = vendor/inner"));
    assert!(ws.join("vendor/inner/inner.txt").exists());
    git(&ws, &["commit", "-qm", "add vendor/inner"]);

    // Removal is destructive and refused by Git while it has changes.
    let remove = op("git.submodule-remove").arg("path", "vendor/inner");
    let plan = p
        .plan_operation(Target::Repository(&repo_at(&ws)), &remove)
        .unwrap();
    assert!(plan.impact.destructive);
    assert!(plan.affected.iter().any(|a| a.contains(".gitmodules")));
    write(&ws.join("vendor/inner/inner.txt"), "local edit\n");
    assert!(run(&p, &ws, remove.clone()).is_err());
    assert!(ws.join("vendor/inner/inner.txt").exists());
    git(&ws.join("vendor/inner"), &["checkout", "--", "inner.txt"]);
    ok(&p, &ws, remove);
    let modules = std::fs::read_to_string(ws.join(".gitmodules")).unwrap();
    assert!(!modules.contains("vendor/inner"));
    assert!(!ws.join("vendor/inner/inner.txt").exists());
}

#[test]
fn worktrees_are_listed_created_and_branch_conflicts_refused() {
    let (_t, base) = temp();
    let ws = base.join("ws");
    new_repo(&ws, "a.txt");
    git(&ws, &["branch", "topic"]);
    let p = provider();
    let list = ok(&p, &ws, op("git.worktree-list"));
    assert_eq!(list.items.len(), 1);
    assert!(
        list.items[0]
            .detail
            .as_deref()
            .unwrap()
            .contains("main worktree")
    );
    assert!(list.message.contains("share") && list.message.contains("own HEAD, index"));

    // The current branch is checked out here already.
    let refused = run(
        &p,
        &ws,
        op("git.worktree-add")
            .arg("path", "wt")
            .arg("branch", "main"),
    );
    assert!(matches!(refused, Err(VcsError::Refused(m)) if m.contains("already checked out")));
    let out = ok(
        &p,
        &ws,
        op("git.worktree-add")
            .arg("path", "wt")
            .arg("branch", "topic"),
    );
    assert!(!out.message.is_empty());
    let wt = base.join("wt");
    let wt_repo = repo_at(&wt);
    assert!(wt_repo.has_label("git.worktree"));
    assert_eq!(wt_repo.revision.as_deref(), Some("topic"));
    assert_eq!(wt_repo.common_storage, repo_at(&ws).storage);
    let list = ok(&p, &ws, op("git.worktree-list"));
    assert_eq!(list.items.len(), 2);
    let linked = list.items.iter().find(|i| i.value.ends_with("wt")).unwrap();
    assert!(linked.detail.as_deref().unwrap().contains("branch topic"));
    // Topic is busy in the linked worktree: switching to it here is refused,
    // and so is a second worktree for it.
    assert!(matches!(
        run(&p, &ws, op("git.switch").arg("branch", "topic")),
        Err(VcsError::Refused(m)) if m.contains("already checked out")
    ));
    assert!(
        run(
            &p,
            &ws,
            op("git.worktree-add")
                .arg("path", "wt2")
                .arg("branch", "topic")
        )
        .is_err()
    );
    // A new branch is fine.
    ok(
        &p,
        &ws,
        op("git.worktree-add")
            .arg("path", "wt2")
            .arg("new_branch", "fresh"),
    );
    assert_eq!(
        repo_at(&base.join("wt2")).revision.as_deref(),
        Some("fresh")
    );
    // An existing folder is never reused.
    assert!(
        run(
            &p,
            &ws,
            op("git.worktree-add")
                .arg("path", "ws")
                .arg("new_branch", "x")
        )
        .is_err()
    );

    // Removing: never the one you are in; refused by Git with changes.
    let wt_s = wt.to_str().unwrap().to_owned();
    assert!(matches!(
        run(&p, &wt, op("git.worktree-remove").arg("worktree", &wt_s)),
        Err(VcsError::Refused(_))
    ));
    write(&wt.join("scratch.txt"), "x\n");
    assert!(run(&p, &ws, op("git.worktree-remove").arg("worktree", &wt_s)).is_err());
    assert!(wt.exists());
    std::fs::remove_file(wt.join("scratch.txt")).unwrap();
    let plan = p
        .plan_operation(
            Target::Repository(&repo_at(&ws)),
            &op("git.worktree-remove").arg("worktree", &wt_s),
        )
        .unwrap();
    assert!(plan.impact.destructive);
    ok(&p, &ws, op("git.worktree-remove").arg("worktree", &wt_s));
    assert!(!wt.exists());
    // Topic is free again.
    ok(&p, &ws, op("git.switch").arg("branch", "topic"));
    // A worktree folder deleted by hand is pruned.
    std::fs::remove_dir_all(base.join("wt2")).unwrap();
    let list = ok(&p, &ws, op("git.worktree-list"));
    assert!(
        list.items
            .iter()
            .any(|i| i.detail.as_deref().unwrap().contains("pruned"))
    );
    ok(&p, &ws, op("git.worktree-prune"));
    assert_eq!(ok(&p, &ws, op("git.worktree-list")).items.len(), 1);
}
