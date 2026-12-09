//! The shared ignore service against real Git: nested rules, negation,
//! escapes and whitespace, case, anchoring, `**`, an ignored parent that
//! cannot be re-included, `info/exclude`, the global excludes file, a
//! tracked file that matches a rule, a nested repository and a link out.
//! Every decision is compared with `git check-ignore` on the same tree.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ide_core::exclusions::{Consumer, Exclusions, GlobalExcludes};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir.join(".xdg"))
        .output()
        .expect("these tests need git on PATH");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

struct Tree {
    _dir: tempfile::TempDir,
    root: PathBuf,
    global: PathBuf,
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn tree() -> Tree {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("repo");
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q"]);
    write(
        &root.join(".gitignore"),
        concat!(
            "# comment\n",
            "*.log\n",
            "!keep.log\n",
            "/anchored.txt\n",
            "build/\n",
            "!build/keep/\n",
            "docs/**/draft-*\n",
            "trailing.txt   \n",
            "escaped\\ space.txt\\ \n",
            "\\#hash.txt\n",
            "\\!bang.txt\n",
            "Upper.TXT\n",
            "dir-only/\n",
        ),
    );
    write(
        &root.join("src/.gitignore"),
        "generated.rs\n!important.log\n",
    );
    write(&root.join(".git/info/exclude"), "local-only.txt\n");
    let global = base.join("global-ignore");
    write(&global, "*.swp\n");
    for file in [
        "a.log",
        "keep.log",
        "src/b.log",
        "src/important.log",
        "src/generated.rs",
        "src/lib.rs",
        "anchored.txt",
        "src/anchored.txt",
        "build/out.o",
        "build/keep/kept.txt",
        "docs/x/y/draft-1.md",
        "docs/final.md",
        "trailing.txt",
        "escaped space.txt ",
        "#hash.txt",
        "!bang.txt",
        "Upper.TXT",
        "upper.txt",
        "dir-only",
        "nested/dir-only/inside.txt",
        "local-only.txt",
        "notes.swp",
        "tracked.log",
    ] {
        write(&root.join(file), "x\n");
    }
    // A tracked file that matches a rule stays tracked.
    git(&root, &["add", "-f", "tracked.log", "src/lib.rs"]);
    git(&root, &["commit", "-q", "-m", "init"]);
    // A nested repository: the outer rules stop at its boundary.
    let inner = root.join("vendor/inner");
    fs::create_dir_all(&inner).unwrap();
    git(&inner, &["init", "-q"]);
    write(&inner.join("x.log"), "x\n");
    write(&inner.join(".gitignore"), "only-inner.txt\n");
    write(&inner.join("only-inner.txt"), "x\n");
    Tree {
        _dir: dir,
        root,
        global,
    }
}

/// Paths Git reports as ignored, relative to `repo`.
fn git_ignored(repo: &Path, global: &Path, paths: &[&str]) -> Vec<String> {
    let excludes = format!("core.excludesFile={}", global.display());
    let mut args = vec!["-c", excludes.as_str(), "check-ignore"];
    args.extend_from_slice(paths);
    let mut out: Vec<String> = git(repo, &args).lines().map(str::to_owned).collect();
    out.sort();
    out
}

#[test]
fn decisions_match_git_check_ignore() {
    let t = tree();
    let service = Exclusions::with_git([], GlobalExcludes::File(t.global.clone()));
    let paths = [
        "a.log",
        "keep.log",
        "src/b.log",
        "src/important.log",
        "src/generated.rs",
        "src/lib.rs",
        "anchored.txt",
        "src/anchored.txt",
        "build/out.o",
        "build/keep/kept.txt",
        "docs/x/y/draft-1.md",
        "docs/final.md",
        "trailing.txt",
        "escaped space.txt ",
        "#hash.txt",
        "!bang.txt",
        "Upper.TXT",
        "upper.txt",
        "dir-only",
        "nested/dir-only/inside.txt",
        "local-only.txt",
        "notes.swp",
        "tracked.log",
    ];
    let expected = git_ignored(&t.root, &t.global, &paths);
    assert!(
        expected.contains(&"build/keep/kept.txt".to_owned()),
        "{expected:?}"
    );
    let mut ours: Vec<String> = paths
        .iter()
        .filter(|p| service.status(&t.root.join(p), false).ignored())
        .map(|p| (*p).to_owned())
        .collect();
    ours.sort();
    assert_eq!(ours, expected);

    // Tracked status is separate from the rule match.
    let tracked = service.status(&t.root.join("tracked.log"), false);
    assert!(tracked.vcs_ignored && tracked.tracked && !tracked.ignored());
    // Folders: `build` is ignored, `src` is not, and holds tracked files.
    assert!(service.status(&t.root.join("build"), true).ignored());
    assert!(service.status(&t.root.join("src"), true).tracked);
}

#[test]
fn nested_repositories_and_case_are_their_own() {
    let t = tree();
    let service = Exclusions::with_git([], GlobalExcludes::File(t.global.clone()));
    let inner = t.root.join("vendor/inner");
    // The outer `*.log` does not reach into the nested repository; its own
    // rules do.
    for (path, ignored) in [("x.log", false), ("only-inner.txt", true)] {
        assert_eq!(
            service.status(&inner.join(path), false).ignored(),
            ignored,
            "{path}"
        );
        let git = git_ignored(&inner, &t.global, &[path]);
        assert_eq!(!git.is_empty(), ignored, "git: {path}");
    }
    // With core.ignorecase, case does not matter (as Git on macOS and
    // Windows); the change is seen once the configuration is reported.
    // `git init` turns it on by itself on case-insensitive file systems
    // (macOS, Windows), so start from an explicit `false`.
    git(&t.root, &["config", "core.ignorecase", "false"]);
    let service = Exclusions::with_git([], GlobalExcludes::File(t.global.clone()));
    let upper = t.root.join("upper.txt");
    assert!(!service.status(&upper, false).ignored());
    git(&t.root, &["config", "core.ignorecase", "true"]);
    assert!(!git_ignored(&t.root, &t.global, &["upper.txt"]).is_empty());
    assert!(!service.status(&upper, false).ignored(), "cached");
    assert!(service.file_changed(&t.root.join(".git/config")));
    assert!(service.status(&upper, false).ignored());
}

#[test]
fn outside_a_repository_nothing_is_ignored_and_changes_invalidate() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    write(&base.join(".gitignore"), "*.log\n");
    write(&base.join("a.log"), "x\n");
    let service = Exclusions::with_git(["node_modules".to_owned()], GlobalExcludes::None);
    assert!(!service.status(&base.join("a.log"), false).ignored());
    // Indexing exclusions apply everywhere, by folder name.
    let deps = base.join("node_modules/pkg/index.js");
    assert!(service.status(&deps, false).excluded);
    assert!(!service.visits(
        Consumer::Search {
            include_ignored: true
        },
        &deps,
        false
    ));
    assert!(service.visits(Consumer::Explorer, &deps, false));

    // Becoming a repository, and a rule change, are seen after the
    // watcher reports them.
    git(&base, &["init", "-q"]);
    let before = service.version();
    assert!(service.file_changed(&base.join(".git")));
    assert!(service.version() > before);
    assert!(service.status(&base.join("a.log"), false).ignored());
    write(&base.join(".gitignore"), "*.txt\n");
    assert!(
        service.status(&base.join("a.log"), false).ignored(),
        "cached"
    );
    service.file_changed(&base.join(".gitignore"));
    assert!(!service.status(&base.join("a.log"), false).ignored());
    assert!(!service.file_changed(&base.join("a.log")));
}

#[cfg(unix)]
#[test]
fn links_and_worktrees() {
    let t = tree();
    // A link to a folder outside: the link's own path is decided, nothing
    // is read through it.
    let outside = t.root.parent().unwrap().join("outside");
    fs::create_dir_all(&outside).unwrap();
    write(&outside.join(".gitignore"), "*\n");
    std::os::unix::fs::symlink(&outside, t.root.join("link")).unwrap();
    let service = Exclusions::with_git([], GlobalExcludes::None);
    assert!(
        !service
            .status(&t.root.join("link/file.txt"), false)
            .ignored()
    );
    // A rule file that is a link is not read.
    let linked = t.root.join("linked");
    fs::create_dir_all(&linked).unwrap();
    std::os::unix::fs::symlink(outside.join(".gitignore"), linked.join(".gitignore")).unwrap();
    write(&linked.join("f.txt"), "x\n");
    assert!(!service.status(&linked.join("f.txt"), false).ignored());

    // A linked worktree shares info/exclude and has its own index.
    let worktree = t.root.parent().unwrap().join("wt");
    git(
        &t.root,
        &["worktree", "add", "-q", worktree.to_str().unwrap()],
    );
    write(&worktree.join("local-only.txt"), "x\n");
    write(&worktree.join("c.log"), "x\n");
    let service = Exclusions::with_git([], GlobalExcludes::None);
    assert!(
        service
            .status(&worktree.join("local-only.txt"), false)
            .ignored()
    );
    // `.gitignore` is not committed, so the worktree has none.
    assert!(!service.status(&worktree.join("c.log"), false).ignored());
    assert!(git_ignored(&worktree, &t.global, &["c.log"]).is_empty());
    let tracked = service.status(&worktree.join("tracked.log"), false);
    assert!(tracked.tracked, "{tracked:?}");
}
