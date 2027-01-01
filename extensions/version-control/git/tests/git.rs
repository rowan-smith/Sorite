//! The Git provider against real repositories: a nested repository, a
//! submodule (set up and not), a linked worktree with a detached head, a
//! bare repository, status of every kind of change, ignore explanations
//! compared with `git check-ignore`, and repository configuration that
//! would run code during a read.

mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use common::{ctx, git, repo, temp, write};
use ide_vcs::{Change, Limits, Registry, VcsError, VcsProvider};
use ide_vcs_git::{self as git, GitProvider, GlobalExcludes};

fn provider() -> Arc<GitProvider> {
    Arc::new(GitProvider::discovered(GlobalExcludes::None))
}

fn registry() -> Registry {
    Registry::new(vec![provider() as Arc<dyn VcsProvider>])
}

#[test]
fn discovery_finds_nested_submodule_worktree_and_bare_repositories() {
    let (_t, base) = temp();
    let ws = base.join("ws");
    repo(&ws);
    // A nested clone that is not a submodule.
    repo(&ws.join("vendor").join("nested"));
    // A submodule that is set up, and one that is not.
    let upstream = base.join("upstream");
    repo(&upstream);
    let up = upstream.to_str().unwrap();
    git(&ws, &["submodule", "add", "-q", up, "sub"]);
    git(&ws, &["submodule", "add", "-q", up, "lib"]);
    git(&ws, &["commit", "-q", "-m", "submodules"]);
    git(&ws, &["submodule", "deinit", "-q", "-f", "lib"]);
    // A linked worktree with a detached head.
    let wt = base.join("wt");
    git(
        &ws,
        &["worktree", "add", "-q", "--detach", wt.to_str().unwrap()],
    );
    // A bare repository inside the workspace (inspection only).
    git(
        &base,
        &[
            "clone",
            "-q",
            "--bare",
            ws.to_str().unwrap(),
            "ws/archive.git",
        ],
    );

    let mut registry = registry();
    let found = registry.discover(
        &[ws.clone(), wt.clone()],
        Limits::default(),
        &|_| false,
        &ide_vcs::Cancel::new(),
    );
    assert!(!found.truncated);
    registry.apply(found);
    let by_root = |p: &Path| {
        registry
            .repositories()
            .iter()
            .find(|r| r.root == p)
            .unwrap_or_else(|| panic!("{} not found: {:#?}", p.display(), registry.repositories()))
            .clone()
    };

    let main = by_root(&ws);
    assert_eq!(main.revision.as_deref(), Some("main"));
    assert!(main.labels.is_empty(), "{main:?}");
    assert_eq!(main.storage, ws.join(".git"));

    let nested = by_root(&ws.join("vendor").join("nested"));
    assert!(nested.labels.is_empty());

    let sub = by_root(&ws.join("sub"));
    assert!(sub.has_label(git::SUBMODULE), "{sub:?}");
    assert!(sub.initialised);
    assert_eq!(sub.storage, ws.join(".git").join("modules").join("sub"));

    let lib = by_root(&ws.join("lib"));
    assert!(lib.has_label(git::UNINITIALISED) && !lib.initialised);

    let worktree = by_root(&wt);
    assert!(worktree.has_label(git::WORKTREE) && worktree.has_label(git::DETACHED));
    assert_eq!(worktree.common_storage, ws.join(".git"));
    assert_ne!(worktree.storage, worktree.common_storage);
    assert!(
        worktree
            .revision
            .as_deref()
            .unwrap()
            .starts_with("detached at ")
    );

    let bare = by_root(&ws.join("archive.git"));
    assert!(bare.has_label(git::BARE) && bare.read_only && !bare.working_tree);

    // The deepest working tree owns a path.
    let owner = |p: &Path| registry.owner(p).map(|r| r.root.clone());
    assert_eq!(owner(&ws.join("README.md")), Some(ws.clone()));
    assert_eq!(
        owner(&ws.join("vendor/nested/README.md")),
        Some(ws.join("vendor/nested"))
    );
    assert_eq!(owner(&ws.join("sub/README.md")), Some(ws.join("sub")));
    assert_eq!(owner(&ws.join("lib/anything")), Some(ws.join("lib")));
    // A bare repository owns no working files: its folder stays the outer
    // repository's.
    assert_eq!(owner(&ws.join("archive.git/HEAD")), Some(ws.clone()));
    assert_eq!(owner(&base.join("elsewhere")), None);

    // Status of an uninitialised submodule and a bare repository is refused,
    // not attempted.
    let p = provider();
    assert_eq!(p.status(&lib, &ctx(&ws)), Err(VcsError::NotInitialised));
    assert!(matches!(
        p.status(&bare, &ctx(&ws)),
        Err(VcsError::Unsupported(_))
    ));

    // A workspace root inside a repository finds the enclosing one.
    let inner = ws.join("docs");
    fs::create_dir_all(&inner).unwrap();
    let found = registry.discover(
        std::slice::from_ref(&inner),
        Limits::default(),
        &|_| false,
        &ide_vcs::Cancel::new(),
    );
    assert!(found.repositories.iter().any(|r| r.root == ws));

    // Removing the worktree root forgets what only it needed.
    registry.retain_roots(std::slice::from_ref(&ws));
    assert!(registry.repositories().iter().all(|r| r.root != wt));
}

#[test]
fn discovery_is_bounded_and_cancellable() {
    let (_t, base) = temp();
    for i in 0..30 {
        fs::create_dir_all(base.join(format!("d{i}")).join("x")).unwrap();
    }
    let registry = registry();
    let limits = Limits {
        max_dirs: 10,
        ..Limits::default()
    };
    let found = registry.discover(
        std::slice::from_ref(&base),
        limits,
        &|_| false,
        &ide_vcs::Cancel::new(),
    );
    assert!(found.truncated);
    let cancel = ide_vcs::Cancel::new();
    cancel.cancel();
    let found = registry.discover(
        std::slice::from_ref(&base),
        Limits::default(),
        &|_| false,
        &cancel,
    );
    assert!(found.cancelled && found.repositories.is_empty());
}

#[test]
fn status_reports_every_kind_of_change() {
    let (_t, base) = temp();
    let ws = base.join("ws");
    repo(&ws);
    write(&ws.join("a.txt"), "a\n");
    write(&ws.join("gone.txt"), "g\n");
    write(&ws.join("old.txt"), "rename me, long enough to be found\n");
    write(&ws.join("both.txt"), "base\n");
    git(&ws, &["add", "."]);
    git(&ws, &["commit", "-q", "-m", "files"]);
    // A conflict on both.txt.
    git(&ws, &["checkout", "-q", "-b", "other"]);
    write(&ws.join("both.txt"), "theirs\n");
    git(&ws, &["commit", "-q", "-am", "theirs"]);
    git(&ws, &["checkout", "-q", "main"]);
    write(&ws.join("both.txt"), "ours\n");
    git(&ws, &["commit", "-q", "-am", "ours"]);
    let merge = std::process::Command::new("git")
        .current_dir(&ws)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@e",
            "merge",
            "-q",
            "other",
        ])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", &ws)
        .output()
        .unwrap();
    assert!(!merge.status.success(), "the merge must conflict");
    // Staged, unstaged, untracked, deleted, renamed.
    write(&ws.join("a.txt"), "a changed\n");
    git(&ws, &["add", "a.txt"]);
    write(&ws.join("a.txt"), "a changed again\n");
    fs::remove_file(ws.join("gone.txt")).unwrap();
    git(&ws, &["mv", "old.txt", "new.txt"]);
    write(&ws.join("staged-new.txt"), "n\n");
    git(&ws, &["add", "staged-new.txt"]);
    write(&ws.join("loose/one.txt"), "u\n");
    write(&ws.join("untracked.txt"), "u\n");

    let registry = {
        let mut r = registry();
        let d = r.discover(
            std::slice::from_ref(&ws),
            Limits::default(),
            &|_| false,
            &ide_vcs::Cancel::new(),
        );
        r.apply(d);
        r
    };
    let repo = registry.owner(&ws).unwrap().clone();
    let report = provider().status(&repo, &ctx(&ws)).expect("status");
    let find = |name: &str| {
        report
            .files
            .iter()
            .find(|f| f.path == ws.join(name))
            .unwrap_or_else(|| panic!("{name}: {:#?}", report.files))
    };
    let a = find("a.txt");
    assert_eq!(a.change, Change::Modified);
    let states: Vec<&str> = a.states.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(states, ["git.staged", "git.unstaged"]);
    assert_eq!(find("gone.txt").change, Change::Deleted);
    assert_eq!(
        find("new.txt").change,
        Change::Renamed {
            from: ws.join("old.txt")
        }
    );
    assert_eq!(find("staged-new.txt").change, Change::Added);
    assert_eq!(find("both.txt").change, Change::Conflicted);
    assert_eq!(find("untracked.txt").change, Change::Untracked);
    let loose = find("loose");
    assert!(loose.is_dir && loose.change == Change::Untracked);
    assert_eq!(report.revision.as_deref(), Some("main"));

    // Bounded.
    let mut small = ctx(&ws);
    small.max_files = 2;
    let report = provider().status(&repo, &small).unwrap();
    assert!(report.truncated && report.files.len() == 2);

    // Cancelled before it starts.
    let cancelled = ctx(&ws);
    cancelled.cancel.cancel();
    assert_eq!(
        provider().status(&repo, &cancelled),
        Err(VcsError::Cancelled)
    );

    // Without Git, status says so and discovery still works.
    let none = GitProvider::new(None, GlobalExcludes::None);
    assert!(matches!(
        none.status(&repo, &ctx(&ws)),
        Err(VcsError::ToolMissing(_))
    ));
}

/// Repository configuration that would run a program during `git status`
/// must not run it when the provider reads status.
#[cfg(unix)]
#[test]
fn reading_status_runs_nothing_the_repository_configures() {
    use std::os::unix::fs::PermissionsExt;

    let (_t, base) = temp();
    let ws = base.join("ws");
    repo(&ws);
    let sentinels = base.join("sentinels");
    fs::create_dir_all(&sentinels).unwrap();
    let script = |name: &str| {
        let path = base.join("bin").join(name);
        // Filters must still pass content through for the control run.
        write(
            &path,
            &format!(
                "#!/bin/sh\ntouch '{}'\ncat\n",
                sentinels.join(name).display()
            ),
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    };
    let hooks = base.join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    for hook in ["post-index-change", "pre-commit", "post-checkout"] {
        let path = hooks.join(hook);
        write(
            &path,
            &format!("#!/bin/sh\ntouch '{}'\n", sentinels.join(hook).display()),
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    write(&ws.join(".gitattributes"), "*.txt filter=evil diff=evil\n");
    write(&ws.join("data.txt"), "1234\n");
    git(&ws, &["add", "."]);
    git(&ws, &["commit", "-q", "-m", "data"]);
    let config = [
        ("core.fsmonitor", script("fsmonitor")),
        ("core.hooksPath", hooks.display().to_string()),
        ("filter.evil.clean", script("clean")),
        ("filter.evil.smudge", script("smudge")),
        ("filter.evil.required", "true".into()),
        ("diff.evil.textconv", script("textconv")),
        ("diff.external", script("external-diff")),
        ("core.pager", script("pager")),
        ("status.submoduleSummary", "true".into()),
        ("credential.helper", script("credential")),
    ];
    for (key, value) in &config {
        git(&ws, &["config", key, value]);
    }
    // Same size, new content, new time: Git must read the file to know
    // whether it changed, which runs the clean filter.
    let change = || {
        write(&ws.join("data.txt"), "5678\n");
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        fs::File::options()
            .write(true)
            .open(ws.join("data.txt"))
            .unwrap()
            .set_modified(later)
            .unwrap();
    };
    let ran = || -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&sentinels)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };

    // Control: plain `git status` runs the monitor and the filter, so the
    // sentinels can detect a run.
    change();
    let control = std::process::Command::new("git")
        .current_dir(&ws)
        .args(["status", "--porcelain"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", &base)
        .output()
        .unwrap();
    assert!(control.status.success());
    let control_ran = ran();
    assert!(
        control_ran.contains(&"fsmonitor".to_owned()) && control_ran.contains(&"clean".to_owned()),
        "the control run must trip the sentinels: {control_ran:?}"
    );
    for entry in fs::read_dir(&sentinels).unwrap().flatten() {
        fs::remove_file(entry.path()).unwrap();
    }
    git(&ws, &["checkout", "-q", "--", "data.txt"]);
    for entry in fs::read_dir(&sentinels).unwrap().flatten() {
        fs::remove_file(entry.path()).unwrap();
    }

    change();
    let mut registry = registry();
    let found = registry.discover(
        std::slice::from_ref(&ws),
        Limits::default(),
        &|_| false,
        &ide_vcs::Cancel::new(),
    );
    registry.apply(found);
    let repo = registry.owner(&ws).unwrap().clone();
    let report = provider().status(&repo, &ctx(&ws)).expect("status");
    assert_eq!(ran(), Vec::<String>::new(), "nothing may run during a read");
    let data = report
        .files
        .iter()
        .find(|f| f.path == ws.join("data.txt"))
        .expect("the change is still seen");
    assert_eq!(data.change, Change::Modified);
}

/// Every ignore decision and the rule that made it match `git
/// check-ignore -v --no-index`.
#[test]
fn ignore_explanations_match_git_check_ignore() {
    let (_t, base) = temp();
    let ws = base.join("ws");
    repo(&ws);
    write(
        &ws.join(".gitignore"),
        "# comment\n*.log\n!keep.log\nbuild/\n/anchored.txt\ntrailing.txt   \n",
    );
    write(&ws.join("sub/.gitignore"), "*.tmp\n!*.log\n");
    write(&ws.join(".git/info/exclude"), "secret.*\n");
    let paths = [
        "a.log",
        "keep.log",
        "build/out/x.o",
        "anchored.txt",
        "sub/anchored.txt",
        "trailing.txt",
        "sub/b.tmp",
        "sub/c.log",
        "secret.env",
        "plain.rs",
    ];
    for p in paths {
        write(&ws.join(p), "x\n");
    }
    let rules = provider().ignore_rules().unwrap();
    for p in paths {
        let out = std::process::Command::new("git")
            .current_dir(&ws)
            .args(["check-ignore", "-v", "--no-index", "-n", p])
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", &base)
            .env("XDG_CONFIG_HOME", base.join(".xdg"))
            .output()
            .unwrap();
        let line = String::from_utf8_lossy(&out.stdout).trim_end().to_owned();
        // `<source>:<line>:<pattern>\t<path>`, or `::\t<path>`.
        let (rule, _) = line.split_once('\t').unwrap();
        let mine = rules.explain(&ws.join(p), false);
        if rule == "::" {
            assert_eq!(mine, None, "{p}");
            continue;
        }
        let mut parts = rule.splitn(3, ':');
        let (source, number, pattern) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap(),
        );
        let mine = mine.unwrap_or_else(|| panic!("{p}: git says {rule}"));
        assert_eq!(mine.source, ws.join(source), "{p}");
        assert_eq!(mine.line.to_string(), number, "{p}");
        assert_eq!(mine.pattern, pattern, "{p}");
        assert_eq!(mine.negated, pattern.starts_with('!'), "{p}");
        let status = rules.status(&ws.join(p), false).unwrap();
        assert_eq!(status.ignored_by_rule, !mine.negated, "{p}");
    }
    // A rule on a folder above explains files below it.
    let below = rules.explain(&ws.join("build/out/x.o"), false).unwrap();
    assert_eq!(below.via_parent, Some(ws.join("build")));

    // Proposals anchor and escape the path, and the proposed rule really
    // ignores it.
    let odd = ws.join("docs/#notes [draft].md");
    write(&odd, "x\n");
    let proposal = rules.propose(&odd, false).unwrap();
    assert_eq!(proposal.file, ws.join(".gitignore"));
    assert_eq!(proposal.line, "/docs/#notes \\[draft\\].md");
    let mut text = fs::read_to_string(&proposal.file).unwrap();
    text.push_str(&proposal.line);
    text.push('\n');
    fs::write(&proposal.file, text).unwrap();
    assert!(rules.file_changed(&proposal.file));
    assert!(rules.status(&odd, false).unwrap().ignored_by_rule);
    let check = std::process::Command::new("git")
        .current_dir(&ws)
        .args(["check-ignore", "-q", "--no-index", "docs/#notes [draft].md"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", &base)
        .status()
        .unwrap();
    assert!(check.success(), "Git agrees the proposed rule ignores it");
}

/// Filter discovery fails closed, and a filter that appears between
/// inspection and execution makes the read stale instead of trusted.
#[test]
fn filter_discovery_failures_and_late_filters_are_refused() {
    let (_t, base) = temp();
    let ws = base.join("ws");
    repo(&ws);
    write(&ws.join("data.txt"), "one\n");
    git(&ws, &["add", "."]);
    git(&ws, &["commit", "-qm", "data"]);
    let mut registry = registry();
    let found = registry.discover(
        std::slice::from_ref(&ws),
        Limits::default(),
        &|_| false,
        &ide_vcs::Cancel::new(),
    );
    registry.apply(found);
    let repo = registry.owner(&ws).unwrap().clone();
    let c = ctx(&ws);
    let bin = git::command::find_git(&ide_toolchains::Host::current(), &[]).expect("git");

    // The filters configured so far (the machine's own, such as Git LFS,
    // or none: Git's silent exit 1 is an empty list).
    let none = git::command::named_programs(&bin, &repo.root, &repo.storage, &c, 1).unwrap();
    assert!(!none.contains(&"filter.late".to_owned()));

    // A filter appears after the list was taken: the read is stale.
    git(&ws, &["config", "filter.late.clean", "cat"]);
    let err = git::command::confirm_filters(&bin, &repo.root, &repo.storage, &none, &c, 1)
        .expect_err("a new filter is noticed");
    assert!(matches!(err, VcsError::Stale(_)), "{err:?}");
    // With the filter known, the same check passes.
    let now = git::command::named_programs(&bin, &repo.root, &repo.storage, &c, 1).unwrap();
    assert!(now.contains(&"filter.late".to_owned()));
    git::command::confirm_filters(&bin, &repo.root, &repo.storage, &now, &c, 1).unwrap();

    // A configuration file Git cannot parse: discovery refuses, and status
    // does not run unprotected.
    let config = repo.storage.join("config");
    let good = fs::read_to_string(&config).unwrap();
    fs::write(&config, format!("{good}\n[broken\n")).unwrap();
    let err = git::command::named_programs(&bin, &repo.root, &repo.storage, &c, 1)
        .expect_err("a malformed configuration is not 'no filters'");
    assert!(
        matches!(err, VcsError::Refused(_) | VcsError::Failed(_)),
        "{err:?}"
    );
    let err = provider().status(&repo, &c).expect_err("status is refused");
    assert!(!matches!(err, VcsError::Stale(_)), "{err:?}");
    fs::write(&config, good).unwrap();
    provider().status(&repo, &c).expect("status after the fix");
}

/// PF-006 (R-23): a session does not look for Git until version control
/// first needs it.
#[test]
fn a_lazy_provider_looks_for_git_on_first_use_only() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let provider = GitProvider::lazy(
        move || {
            counted.fetch_add(1, Ordering::SeqCst);
            None
        },
        GlobalExcludes::None,
    );
    assert!(!provider.git_resolved());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(provider.git().is_none());
    assert!(provider.git().is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 1, "looked for once");
    assert!(provider.git_resolved());
}

/// `linguist-generated` answers match `git check-attr`: deeper files win,
/// the last matching line wins, `info/attributes` wins over all, and unset
/// or false values say "not generated".
#[test]
fn generated_attributes_match_git_check_attr() {
    let (_t, base) = temp();
    let ws = base.join("ws");
    repo(&ws);
    write(
        &ws.join(".gitattributes"),
        "# generated code\n*.g.cs linguist-generated\ndist/** linguist-generated=true\n\
         dist/keep.js -linguist-generated\n*.pb.go text linguist-generated eol=lf\n\
         [attr]macro linguist-generated\n\"quoted.txt\" linguist-generated\n",
    );
    write(
        &ws.join("sub/.gitattributes"),
        "*.g.cs linguist-generated=false\nlocal.txt linguist-generated\n",
    );
    write(
        &ws.join(".git/info/attributes"),
        "forced.g.cs -linguist-generated\n",
    );
    let paths = [
        "a.g.cs",
        "sub/b.g.cs",
        "dist/app.js",
        "dist/keep.js",
        "dist/deep/x.js",
        "api.pb.go",
        "sub/local.txt",
        "local.txt",
        "forced.g.cs",
        "plain.rs",
    ];
    for p in paths {
        write(&ws.join(p), "x\n");
    }
    let rules = provider().ignore_rules().unwrap();
    for p in paths {
        let out = std::process::Command::new("git")
            .current_dir(&ws)
            .args(["check-attr", "linguist-generated", "--", p])
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", &base)
            .env("XDG_CONFIG_HOME", base.join(".xdg"))
            .output()
            .unwrap();
        // `<path>: linguist-generated: <set|unset|unspecified|true|false>`.
        let line = String::from_utf8_lossy(&out.stdout).trim_end().to_owned();
        let value = line.rsplit(": ").next().unwrap();
        let git = match value {
            "set" | "true" => Some(true),
            "unset" | "false" => Some(false),
            "unspecified" => None,
            other => panic!("{p}: {other}"),
        };
        assert_eq!(rules.generated(&ws.join(p)), git, "{p}: git says {line}");
    }
    // Editing an attributes file is seen after the change is reported.
    write(&ws.join(".gitattributes"), "*.rs linguist-generated\n");
    assert!(rules.file_changed(&ws.join(".gitattributes")));
    assert_eq!(rules.generated(&ws.join("plain.rs")), Some(true));
    // Outside any repository there is no answer.
    let loose = base.join("loose.g.cs");
    write(&loose, "x\n");
    assert_eq!(rules.generated(&loose), None);
}

/// Rules with another text in a rule file decide as Git does once the
/// file has it, and change nothing until then.
#[test]
fn supposed_rules_decide_as_git_would_with_them() {
    let (_t, base) = temp();
    let ws = base.join("ws");
    repo(&ws);
    write(&ws.join(".gitignore"), "*.log\n");
    write(&ws.join("sub/.gitignore"), "!*.log\n");
    let paths = [
        "a.log",
        "b.tmp",
        "sub/c.log",
        "sub/d.tmp",
        "out/e.rs",
        "new/f.rs",
    ];
    for p in paths {
        write(&ws.join(p), "x\n");
    }
    let rules = provider().ignore_rules().unwrap();
    let now = |r: &dyn ide_vcs::IgnoreRules| {
        paths.map(|p| r.status(&ws.join(p), false).unwrap().ignored_by_rule)
    };
    assert_eq!(now(&*rules), [true, false, false, false, false, false]);

    let file = ws.join(".gitignore");
    let text = "*.tmp\nout/\n!sub/d.tmp\n";
    let then = rules.supposing(&file, text).unwrap();
    // A second file on top of the first, which is not there yet.
    let third = ws.join("new/.gitignore");
    let both = then.supposing(&third, "*.rs\n").unwrap();
    let supposed = now(&*both);
    assert_eq!(now(&*rules), [true, false, false, false, false, false]);
    assert!(!third.exists());

    write(&file, text);
    write(&third, "*.rs\n");
    let git = paths.map(|p| {
        std::process::Command::new("git")
            .current_dir(&ws)
            .args(["check-ignore", "-q", "--no-index", p])
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", &base)
            .env("XDG_CONFIG_HOME", base.join(".xdg"))
            .status()
            .unwrap()
            .success()
    });
    assert_eq!(supposed, git);
    assert_eq!(git, [false, true, false, false, true, true]);
    let why = both.explain(&ws.join("out/e.rs"), false).unwrap();
    assert_eq!((why.line, why.pattern.as_str()), (2, "out/"));
    // Only a rule file can be supposed.
    assert!(rules.supposing(&ws.join("a.log"), "x").is_none());
}
