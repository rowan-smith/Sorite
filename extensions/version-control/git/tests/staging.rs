//! Git content and staging against real repositories: staged plus
//! unstaged edits, partial hunk and line staging and unstaging, renames,
//! binary files, new files, line endings, stale previews and attributes
//! that convert content. Every result is checked with Git itself
//! (`git show :path`, `git diff`).

mod common;

use std::fs;
use std::path::Path;

use common::{ctx, git, repo, temp, write};
use ide_vcs::diff::{self, Content, DiffLimits, Selection, Snapshot};
use ide_vcs::{Cancel, ChangeRequest, PartialChange, Repository, VcsError, VcsProvider};
use ide_vcs_git::changes::{HEAD, INDEX, STAGE, UNSTAGE};
use ide_vcs_git::{GitProvider, GlobalExcludes};

fn setup(
    files: &[(&str, &str)],
) -> (
    tempfile::TempDir,
    std::path::PathBuf,
    GitProvider,
    Repository,
) {
    let (t, base) = temp();
    let ws = base.join("ws");
    repo(&ws);
    for (name, text) in files {
        write(&ws.join(name), text);
    }
    git(&ws, &["add", "."]);
    git(&ws, &["commit", "-q", "-m", "files"]);
    let provider = GitProvider::discovered(GlobalExcludes::None);
    let repo = ide_vcs_git::probe(&ws).remove(0);
    (t, ws, provider, repo)
}

fn text(s: &Snapshot) -> String {
    match &s.content {
        Content::Text(t) => t.clone(),
        Content::Missing => String::new(),
        other => panic!("not text: {other:?}"),
    }
}

/// Preview `left -> right` for `path` like the core does and return the
/// partial change selecting `pick(hunks)`.
fn preview(
    provider: &GitProvider,
    repo: &Repository,
    path: &Path,
    left: &str,
    right: Option<&str>,
    pick: impl Fn(&[diff::Hunk]) -> Selection,
) -> PartialChange {
    let ctx = ctx(&repo.root);
    let l = provider.content(repo, path, left, &ctx).unwrap();
    let r = match right {
        Some(rev) => provider.content(repo, path, rev, &ctx).unwrap(),
        None => diff::read_working(path).unwrap(),
    };
    let d = diff::diff_texts(&text(&l), &text(&r), DiffLimits::default(), &Cancel::new()).unwrap();
    PartialChange {
        left_token: l.token,
        right_token: r.token,
        selection: pick(&d.hunks),
        hunks: d.hunks,
    }
}

fn apply(
    provider: &GitProvider,
    repo: &Repository,
    action: &str,
    path: &Path,
    partial: Option<PartialChange>,
) -> Result<(), VcsError> {
    provider.apply_change(
        repo,
        &ChangeRequest {
            action: action.into(),
            path: path.to_path_buf(),
            old_path: None,
            partial,
        },
        &ctx(&repo.root),
    )
}

fn lines(n: usize) -> String {
    (1..=n).map(|i| format!("line {i}\n")).collect()
}

#[test]
fn hunks_and_lines_are_staged_and_unstaged_exactly() {
    let (_t, ws, provider, repo) = setup(&[("f.txt", &lines(20))]);
    let f = ws.join("f.txt");
    // A staged edit (line 2) and three unstaged hunks (lines 8, 14, 18-19).
    let staged = lines(20).replace("line 2\n", "line two\n");
    write(&f, &staged);
    git(&ws, &["add", "f.txt"]);
    let working = staged
        .replace("line 8\n", "line eight\n")
        .replace("line 14\n", "")
        .replace("line 18\nline 19\n", "new a\nnew b\n");
    write(&f, &working);

    // Index ↔ working tree shows only the unstaged hunks.
    let part = preview(&provider, &repo, &f, INDEX, None, |h| {
        assert_eq!(h.len(), 3);
        Selection::hunks(&h[..1])
    });
    apply(&provider, &repo, STAGE, &f, Some(part)).unwrap();
    let index = git(&ws, &["show", ":f.txt"]);
    assert_eq!(index, staged.replace("line 8\n", "line eight\n"));
    assert_eq!(
        fs::read_to_string(&f).unwrap(),
        working,
        "the working tree is untouched"
    );

    // One line of the last hunk: drop `line 18`, add `new a`.
    let part = preview(&provider, &repo, &f, INDEX, None, |h| {
        let last = h.last().unwrap();
        Selection {
            old_lines: [last.old_start].into(),
            new_lines: [last.new_start].into(),
        }
    });
    apply(&provider, &repo, STAGE, &f, Some(part)).unwrap();
    let index = git(&ws, &["show", ":f.txt"]);
    // As `git add -p` does: kept old lines first, then the chosen new one.
    assert!(
        index.contains("line 17\nline 19\nnew a\nline 20\n"),
        "{index}"
    );
    assert!(
        index.contains("line 14\n"),
        "the unselected hunk stays unstaged"
    );

    // Unstage the line-2 hunk from HEAD ↔ index, keep the rest staged.
    let part = preview(&provider, &repo, &f, HEAD, Some(INDEX), |h| {
        let first = h.iter().find(|h| h.old_start == 1).unwrap();
        Selection::hunks(std::slice::from_ref(first))
    });
    apply(&provider, &repo, UNSTAGE, &f, Some(part)).unwrap();
    let index = git(&ws, &["show", ":f.txt"]);
    assert!(index.starts_with("line 1\nline 2\nline 3\n"), "{index}");
    assert!(index.contains("line eight\n") && index.contains("new a\n"));
    let cached = git(&ws, &["diff", "--cached", "--numstat"]);
    assert_eq!(cached.trim(), "2\t2\tf.txt");
    // What `git diff` shows is exactly the rest.
    let unstaged = git(&ws, &["diff", "-U0"]);
    assert!(unstaged.contains("-line 2\n+line two\n"), "{unstaged}");
    assert!(unstaged.contains("-line 14\n"));

    // Whole file: stage then unstage everything.
    apply(&provider, &repo, STAGE, &f, None).unwrap();
    assert_eq!(git(&ws, &["show", ":f.txt"]), working);
    apply(&provider, &repo, UNSTAGE, &f, None).unwrap();
    assert_eq!(git(&ws, &["show", ":f.txt"]), lines(20));
}

#[test]
fn a_preview_that_moved_on_is_refused() {
    let (_t, ws, provider, repo) = setup(&[("f.txt", &lines(5))]);
    let f = ws.join("f.txt");
    write(&f, &lines(5).replace("line 3\n", "three\n"));
    let part = preview(&provider, &repo, &f, INDEX, None, Selection::hunks);
    // The index changes during the preview (another tool stages).
    write(&ws.join("other.txt"), "x\n");
    write(&f, &lines(5).replace("line 1\n", "one\n"));
    git(&ws, &["add", "f.txt"]);
    write(&f, &lines(5).replace("line 3\n", "three\n"));
    let before = git(&ws, &["show", ":f.txt"]);
    assert!(matches!(
        apply(&provider, &repo, STAGE, &f, Some(part)),
        Err(VcsError::Stale(_))
    ));
    assert_eq!(git(&ws, &["show", ":f.txt"]), before, "nothing was written");

    // The working file changes during the preview (an editor saved).
    let part = preview(&provider, &repo, &f, INDEX, None, Selection::hunks);
    write(&f, &lines(5).replace("line 4\n", "four\n"));
    assert!(matches!(
        apply(&provider, &repo, STAGE, &f, Some(part.clone())),
        Err(VcsError::Stale(_))
    ));
    // Forged hunks for the right content are refused too.
    let mut forged = preview(&provider, &repo, &f, INDEX, None, Selection::hunks);
    forged.hunks[0].new_len += 1;
    assert!(matches!(
        apply(&provider, &repo, STAGE, &f, Some(forged)),
        Err(VcsError::Stale(_))
    ));
    // A selection outside the changes is refused.
    let mut outside = preview(&provider, &repo, &f, INDEX, None, Selection::hunks);
    outside.selection = Selection {
        old_lines: [2].into(),
        new_lines: Default::default(),
    };
    assert!(matches!(
        apply(&provider, &repo, STAGE, &f, Some(outside)),
        Err(VcsError::Refused(_))
    ));
    assert_eq!(git(&ws, &["show", ":f.txt"]), before);
}

#[test]
fn renames_new_binary_and_line_ending_files() {
    let (_t, ws, provider, repo) = setup(&[("a.txt", &lines(30)), ("bin.dat", "x")]);
    let ctx = ctx(&ws);
    // A rename: the old path's content at HEAD, the new path's at the index.
    git(&ws, &["mv", "a.txt", "b.txt"]);
    let old = provider
        .content(&repo, &ws.join("a.txt"), HEAD, &ctx)
        .unwrap();
    assert_eq!(text(&old), lines(30));
    assert_eq!(
        provider
            .content(&repo, &ws.join("a.txt"), INDEX, &ctx)
            .unwrap(),
        Snapshot::missing()
    );
    provider
        .apply_change(
            &repo,
            &ChangeRequest {
                action: UNSTAGE.into(),
                path: ws.join("b.txt"),
                old_path: Some(ws.join("a.txt")),
                partial: None,
            },
            &ctx,
        )
        .unwrap();
    assert_eq!(git(&ws, &["show", ":a.txt"]), lines(30));
    assert!(git(&ws, &["ls-files", "b.txt"]).is_empty());

    // Binary content is summarised and only staged whole.
    fs::write(ws.join("bin.dat"), [0u8, 1, 2, 3]).unwrap();
    let working = diff::read_working(&ws.join("bin.dat")).unwrap();
    assert_eq!(working.content, Content::Binary { size: 4 });
    let part = PartialChange {
        left_token: provider
            .content(&repo, &ws.join("bin.dat"), INDEX, &ctx)
            .unwrap()
            .token,
        right_token: working.token,
        hunks: Vec::new(),
        selection: Selection::default(),
    };
    assert!(matches!(
        apply(&provider, &repo, STAGE, &ws.join("bin.dat"), Some(part)),
        Err(VcsError::Refused(_))
    ));
    apply(&provider, &repo, STAGE, &ws.join("bin.dat"), None).unwrap();
    assert_eq!(
        git(&ws, &["diff", "--cached", "--numstat", "--", "bin.dat"]).trim(),
        "-\t-\tbin.dat"
    );

    // Part of a new, untracked file becomes a new index entry.
    let new = ws.join("dir").join("new.txt");
    write(&new, "first\nsecond\n");
    let part = preview(&provider, &repo, &new, INDEX, None, |h| Selection {
        old_lines: Default::default(),
        new_lines: [h[0].new_start].into(),
    });
    apply(&provider, &repo, STAGE, &new, Some(part)).unwrap();
    assert_eq!(git(&ws, &["show", ":dir/new.txt"]), "first\n");

    // CRLF on disk against an LF index: only real changes, staged as LF.
    write(&ws.join("crlf.txt"), "a\nb\nc\n");
    git(&ws, &["add", "crlf.txt"]);
    write(&ws.join("crlf.txt"), "a\r\nB\r\nc\r\n");
    let part = preview(&provider, &repo, &ws.join("crlf.txt"), INDEX, None, |h| {
        assert_eq!(h.len(), 1, "line endings alone are no change");
        Selection::hunks(h)
    });
    apply(&provider, &repo, STAGE, &ws.join("crlf.txt"), Some(part)).unwrap();
    assert_eq!(git(&ws, &["show", ":crlf.txt"]), "a\nB\nc\n");
}

#[test]
fn revisions_are_validated_and_converted_paths_refused() {
    let (_t, ws, provider, repo) = setup(&[("f.txt", "a\n")]);
    let ctx = ctx(&ws);
    let f = ws.join("f.txt");
    for bad in ["--output=/tmp/x", "HEAD foo", ":0", "", "a\nb"] {
        assert!(
            matches!(
                provider.content(&repo, &f, bad, &ctx),
                Err(VcsError::Refused(_))
            ),
            "{bad:?}"
        );
    }
    assert!(matches!(
        provider.content(&repo, &f, "no-such-branch", &ctx),
        Err(VcsError::Refused(_))
    ));
    git(&ws, &["branch", "topic"]);
    write(&f, "b\n");
    git(&ws, &["commit", "-qam", "b"]);
    assert_eq!(
        text(&provider.content(&repo, &f, "topic", &ctx).unwrap()),
        "a\n"
    );
    assert_eq!(
        text(&provider.content(&repo, &f, "HEAD~1", &ctx).unwrap()),
        "a\n"
    );
    // Pathspec magic in a file name is just a name: `[f].txt` would match
    // the tracked `f.txt` as a glob. (Brackets are valid on every platform.)
    write(&ws.join("[f].txt"), "glob\n");
    assert_eq!(
        provider
            .content(&repo, &ws.join("[f].txt"), INDEX, &ctx)
            .unwrap(),
        Snapshot::missing()
    );

    // A path converted by a filter attribute is never staged unconverted.
    write(&ws.join(".gitattributes"), "*.lfs filter=lfs\n");
    write(&ws.join("big.lfs"), "data\n");
    let err = apply(&provider, &repo, STAGE, &ws.join("big.lfs"), None).unwrap_err();
    assert!(
        matches!(err, VcsError::Refused(ref m) if m.contains("filter")),
        "{err}"
    );
    assert!(git(&ws, &["ls-files", "big.lfs"]).is_empty());
}

#[test]
fn an_unborn_branch_has_no_head_content() {
    let (_t, base) = temp();
    let ws = base.join("ws");
    fs::create_dir_all(&ws).unwrap();
    git(&ws, &["init", "-q"]);
    write(&ws.join("f.txt"), "a\nb\n");
    let provider = GitProvider::discovered(GlobalExcludes::None);
    let repo = ide_vcs_git::probe(&ws).remove(0);
    let ctx = ctx(&ws);
    assert_eq!(
        provider
            .content(&repo, &ws.join("f.txt"), HEAD, &ctx)
            .unwrap(),
        Snapshot::missing()
    );
    apply(&provider, &repo, STAGE, &ws.join("f.txt"), None).unwrap();
    assert_eq!(git(&ws, &["show", ":f.txt"]), "a\nb\n");
    apply(&provider, &repo, UNSTAGE, &ws.join("f.txt"), None).unwrap();
    assert!(git(&ws, &["ls-files"]).is_empty());
}

/// Another Git process holding the index lock: staging is refused with a
/// plain reason, and the other process's lock is left alone.
#[test]
fn a_held_index_lock_is_reported_and_left_alone() {
    let (_t, ws, provider, repo) = setup(&[("f.txt", "a\n")]);
    write(&ws.join("f.txt"), "a\nb\n");
    let lock = repo.storage.join("index.lock");
    fs::write(&lock, b"").unwrap();
    let err = apply(&provider, &repo, STAGE, &ws.join("f.txt"), None).expect_err("refused");
    match &err {
        VcsError::Refused(m) => assert!(m.contains("index.lock"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(lock.exists(), "the other process's lock stays");
    fs::remove_file(&lock).unwrap();
    apply(&provider, &repo, STAGE, &ws.join("f.txt"), None).unwrap();
    assert_eq!(git(&ws, &["show", ":f.txt"]), "a\nb\n");
}

#[cfg(unix)]
#[test]
fn staging_runs_no_hook_or_filter() {
    use std::os::unix::fs::PermissionsExt;
    let (_t, ws, provider, repo) = setup(&[("f.txt", &lines(5))]);
    let base = ws.parent().unwrap().to_path_buf();
    let sentinels = base.join("sentinels");
    fs::create_dir_all(&sentinels).unwrap();
    let hooks = base.join("hooks");
    for hook in ["post-index-change", "pre-commit"] {
        let path = hooks.join(hook);
        write(
            &path,
            &format!("#!/bin/sh\ntouch '{}'\n", sentinels.join(hook).display()),
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let clean = base.join("bin").join("clean");
    write(
        &clean,
        &format!(
            "#!/bin/sh\ntouch '{}'\ncat\n",
            sentinels.join("clean").display()
        ),
    );
    fs::set_permissions(&clean, fs::Permissions::from_mode(0o755)).unwrap();
    git(&ws, &["config", "core.hooksPath", hooks.to_str().unwrap()]);
    git(
        &ws,
        &["config", "filter.evil.clean", clean.to_str().unwrap()],
    );
    git(&ws, &["config", "core.fsmonitor", clean.to_str().unwrap()]);

    let f = ws.join("f.txt");
    write(&f, &lines(5).replace("line 2\n", "two\n"));
    let part = preview(&provider, &repo, &f, INDEX, None, Selection::hunks);
    apply(&provider, &repo, STAGE, &f, Some(part)).unwrap();
    apply(&provider, &repo, UNSTAGE, &f, None).unwrap();
    apply(&provider, &repo, STAGE, &f, None).unwrap();
    let ran: Vec<_> = fs::read_dir(&sentinels).unwrap().flatten().collect();
    assert!(ran.is_empty(), "ran: {ran:?}");
    assert_eq!(
        git(&ws, &["show", ":f.txt"]),
        lines(5).replace("line 2\n", "two\n")
    );
    // Control: Git itself runs the hook when it writes the index.
    write(&f, &lines(5));
    git(&ws, &["add", "f.txt"]);
    assert!(sentinels.join("post-index-change").exists());
}

/// Another Git process stages files all the time while Sorite stages and
/// unstages lines of one: every change is made as shown or refused with its
/// reason, and nothing the other process staged is lost.
#[test]
fn staging_beside_another_busy_git_loses_nothing() {
    let (_t, ws, provider, repo) = setup(&[("f.txt", &lines(20))]);
    let f = ws.join("f.txt");
    let stop = std::sync::atomic::AtomicBool::new(false);
    let theirs = std::thread::scope(|s| {
        let other = s.spawn(|| {
            let mut made = Vec::new();
            while !stop.load(std::sync::atomic::Ordering::Relaxed) || made.len() < 40 {
                let name = format!("other/{}.txt", made.len());
                write(&ws.join(&name), &name);
                // It meets Sorite's lock too, and tries again.
                while !std::process::Command::new("git")
                    .current_dir(&ws)
                    .args(["add", "--", &name])
                    .output()
                    .unwrap()
                    .status
                    .success()
                {}
                made.push(name);
            }
            made
        });
        let mut done = 0;
        for round in 0..30 {
            let changed = lines(20).replace("line 7\n", &format!("line seven, {round}\n"));
            write(&f, &changed);
            let part = preview(&provider, &repo, &f, INDEX, None, Selection::hunks);
            match apply(&provider, &repo, STAGE, &f, Some(part)) {
                Ok(()) => {
                    assert_eq!(git(&ws, &["show", ":f.txt"]), changed, "round {round}");
                    done += 1;
                }
                Err(VcsError::Refused(why)) => assert!(why.contains("index.lock"), "{why}"),
                Err(e) => panic!("round {round}: {e}"),
            }
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(done >= 25, "only {done} of 30 were staged");
        other.join().unwrap()
    });
    let staged = git(&ws, &["ls-files", "other"]);
    for name in theirs {
        assert!(staged.lines().any(|l| l == name), "{name} was lost");
    }
    git(&ws, &["fsck", "--strict"]);
}
