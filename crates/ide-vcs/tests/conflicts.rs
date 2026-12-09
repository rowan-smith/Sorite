//! Git conflicts through the shared conflict model: the sides of a merge,
//! rebase and cherry-pick conflict are labelled for the operation, the
//! shared three-way merge agrees with Git, and resolving checks that the
//! sides are still the ones reviewed.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{ctx, git, temp, write};
use ide_vcs::diff::{Content, DiffLimits};
use ide_vcs::git::{GitProvider, GlobalExcludes};
use ide_vcs::merge::{self, MarkerLabels, Role, Take};
use ide_vcs::{Cancel, Capability, Repository, VcsError, VcsProvider};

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

/// Run the fixture Git and allow it to fail (a conflict stops it).
fn git_try(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .env("GIT_EDITOR", ":")
        .output()
        .unwrap()
        .status
        .success()
}

/// `main` and `topic` both change the second line of `a.txt`.
fn diverged() -> (tempfile::TempDir, PathBuf) {
    let (t, base) = temp();
    let ws = base.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    git(&ws, &["init", "-q"]);
    local_config(&ws);
    write(&ws.join("a.txt"), "one\ntwo\nthree\n");
    write(&ws.join("gone.txt"), "keep\n");
    git(&ws, &["add", "."]);
    git(&ws, &["commit", "-q", "-m", "init"]);
    git(&ws, &["switch", "-q", "-c", "topic"]);
    write(&ws.join("a.txt"), "one\ntopic\nthree\n");
    write(&ws.join("gone.txt"), "changed on topic\n");
    git(&ws, &["commit", "-qam", "topic change"]);
    git(&ws, &["switch", "-q", "main"]);
    write(&ws.join("a.txt"), "one\nmain\nthree\n");
    git(&ws, &["rm", "-q", "gone.txt"]);
    git(&ws, &["commit", "-qam", "main change"]);
    (t, ws)
}

fn repo(ws: &Path) -> Repository {
    ide_vcs::git::probe(ws).remove(0)
}

fn text(info: &ide_vcs::ConflictInfo, role: Role) -> String {
    info.side(role)
        .unwrap()
        .content
        .content
        .text()
        .unwrap_or("<none>")
        .to_owned()
}

#[test]
fn merge_conflicts_are_labelled_merged_and_resolved() {
    let (_t, ws) = diverged();
    let p = GitProvider::discovered(GlobalExcludes::None);
    assert!(p.offer().has(Capability::Conflicts));
    assert!(!git_try(&ws, &["merge", "topic"]));
    let r = repo(&ws);
    let c = ctx(&ws);
    let info = p.conflict(&r, &ws.join("a.txt"), &c).unwrap();
    assert_eq!(info.operation.id, "git.merge");
    assert_eq!(info.kind.label, "Modified by both");
    assert_eq!(info.side(Role::Ours).unwrap().label, "main");
    assert_eq!(info.side(Role::Theirs).unwrap().label, "topic");
    assert_eq!(text(&info, Role::Base), "one\ntwo\nthree\n");
    assert_eq!(text(&info, Role::Ours), "one\nmain\nthree\n");
    assert_eq!(text(&info, Role::Theirs), "one\ntopic\nthree\n");
    assert!(info.textual());

    // The shared merge finds the conflict Git found, and Git's own
    // markers in the working file are blocks the editor can resolve.
    let m = merge::merge(
        &text(&info, Role::Base),
        &text(&info, Role::Ours),
        &text(&info, Role::Theirs),
        DiffLimits::default(),
        &Cancel::new(),
    )
    .unwrap();
    assert_eq!(m.conflicts(), 1);
    let rendered = merge::render(
        &text(&info, Role::Base),
        &text(&info, Role::Ours),
        &text(&info, Role::Theirs),
        &m,
        &MarkerLabels {
            ours: "main".into(),
            base: "base".into(),
            theirs: "topic".into(),
        },
    );
    let working = std::fs::read_to_string(ws.join("a.txt")).unwrap();
    let blocks = merge::blocks(&working);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].theirs_label, "topic");
    assert_eq!(
        merge::take(&working, &blocks[0], Take::Both).unwrap(),
        "main\ntopic\n"
    );
    assert_eq!(merge::blocks(&rendered).len(), 1);

    // Deleted on one side, changed on the other.
    let gone = p.conflict(&r, &ws.join("gone.txt"), &c).unwrap();
    assert_eq!(gone.kind.label, "Deleted by us");
    assert_eq!(
        gone.side(Role::Ours).unwrap().content.content,
        Content::Missing
    );
    assert!(!gone.textual());

    // Resolving names the reviewed sides.
    write(&ws.join("a.txt"), "one\nmain and topic\nthree\n");
    assert!(matches!(
        p.resolve_conflict(&r, &ws.join("a.txt"), "stale", &c),
        Err(VcsError::Stale(_))
    ));
    p.resolve_conflict(&r, &ws.join("a.txt"), &info.token, &c)
        .unwrap();
    assert_eq!(git(&ws, &["ls-files", "-u", "--", "a.txt"]), "");
    assert_eq!(
        git(&ws, &["show", ":a.txt"]),
        "one\nmain and topic\nthree\n"
    );
    assert!(matches!(
        p.conflict(&r, &ws.join("a.txt"), &c),
        Err(VcsError::Refused(_))
    ));
    // The working tree is the result: deleting the file resolves to a
    // deletion.
    std::fs::remove_file(ws.join("gone.txt")).unwrap();
    p.resolve_conflict(&r, &ws.join("gone.txt"), &gone.token, &c)
        .unwrap();
    assert_eq!(git(&ws, &["ls-files", "--", "gone.txt"]), "");
}

#[test]
fn rebase_and_cherry_pick_sides_say_what_they_are() {
    let (_t, ws) = diverged();
    let p = GitProvider::discovered(GlobalExcludes::None);
    let c = ctx(&ws);
    // Rebase topic onto main: "ours" is main, "theirs" the topic commit.
    git(&ws, &["switch", "-q", "topic"]);
    assert!(!git_try(&ws, &["rebase", "main"]));
    let info = p.conflict(&repo(&ws), &ws.join("a.txt"), &c).unwrap();
    assert_eq!(info.operation.id, "git.rebase");
    let ours = info.side(Role::Ours).unwrap();
    assert!(ours.label.starts_with("Upstream (onto "), "{}", ours.label);
    assert_eq!(text(&info, Role::Ours), "one\nmain\nthree\n");
    let theirs = info.side(Role::Theirs).unwrap();
    assert!(theirs.label.starts_with("Your commit "), "{}", theirs.label);
    assert!(
        theirs
            .detail
            .as_deref()
            .unwrap()
            .starts_with("topic change")
    );
    assert_eq!(text(&info, Role::Theirs), "one\ntopic\nthree\n");
    git(&ws, &["rebase", "--abort"]);

    // Cherry-pick the topic commit onto main.
    git(&ws, &["switch", "-q", "main"]);
    assert!(!git_try(&ws, &["cherry-pick", "topic"]));
    let info = p.conflict(&repo(&ws), &ws.join("a.txt"), &c).unwrap();
    assert_eq!(info.operation.id, "git.cherry-pick");
    assert_eq!(info.side(Role::Ours).unwrap().label, "main");
    assert!(
        info.side(Role::Theirs)
            .unwrap()
            .label
            .starts_with("Cherry-picked ")
    );
    // The token changes when a side does: resolving after the incoming
    // side moved on is refused.
    let token = info.token.clone();
    git(&ws, &["cherry-pick", "--abort"]);
    git(&ws, &["switch", "-q", "topic"]);
    write(
        &ws.join("a.txt"),
        "one
topic, again
three
",
    );
    git(&ws, &["commit", "-qam", "again"]);
    git(&ws, &["switch", "-q", "main"]);
    assert!(!git_try(&ws, &["merge", "topic"]));
    assert!(matches!(
        p.resolve_conflict(&repo(&ws), &ws.join("a.txt"), &token, &c),
        Err(VcsError::Stale(_))
    ));
}
