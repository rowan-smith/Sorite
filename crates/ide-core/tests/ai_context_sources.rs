//! Context sources added in Phase 3 036, against a real Git repository:
//! uncommitted changes and an opened history view through the
//! provider-neutral version-control interfaces, with provenance, and
//! secret, excluded and email data never shared.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::ai::host::{AiHost, ContextRequest, HostError};
use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Tess Author",
            "-c",
            "user.email=tess@example.invalid",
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

fn settle(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done(ide) {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn version_control_context_has_provenance_and_withholds_what_is_not_shared() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("private")).unwrap();
    for (path, text) in [
        ("src/a.rs", "fn a() {}\n"),
        (".env", "TOKEN=old\n"),
        ("private/p.rs", "fn p() {}\n"),
    ] {
        fs::write(root.join(path), text).unwrap();
    }
    git(&root, &["init", "-q"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "First change subject"]);
    fs::write(root.join("src/a.rs"), "fn a() { 1; }\n").unwrap();
    fs::write(root.join(".env"), "TOKEN=new\n").unwrap();
    fs::write(root.join("private/p.rs"), "fn p() { 2; }\n").unwrap();
    fs::write(root.join("src/new.rs"), "fn n() {}\n").unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = false\nexclude = [\"private/**\"]\n",
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();

    // Not active: says so, and nothing is started for it.
    assert!(matches!(
        ide.ai_context(&ContextRequest::VcsChanges),
        Err(HostError::Unavailable(m)) if m.contains("not active")
    ));
    ide.vcs_activate();
    settle(&mut ide, "the status", |ide| {
        let repos = ide.vcs_repositories();
        !ide.vcs_discovering()
            && repos.iter().any(|r| r.changes > 0)
            && repos.iter().all(|r| !r.refreshing)
    });
    let item = ide.ai_context(&ContextRequest::VcsChanges).unwrap();
    let text = item.text;
    assert!(
        text.starts_with("repository . (provider: Git, revision: main)"),
        "{text}"
    );
    assert!(text.contains("modified src/a.rs"), "{text}");
    assert!(text.contains("untracked src/new.rs"), "{text}");
    // A secret file and an excluded folder are counted, never named.
    assert!(
        !text.contains(".env") && !text.contains("private"),
        "{text}"
    );
    assert!(text.contains("2 more not listed"), "{text}");

    // An opened history view: revisions with author, never email.
    let id = ide.vcs_open_history(&root, true).unwrap();
    settle(&mut ide, "the history", |ide| {
        ide.vcs_history(id).is_some_and(|v| !v.loading)
    });
    let history = ide
        .ai_context(&ContextRequest::VcsHistory { history: id })
        .unwrap()
        .text;
    assert!(
        history.starts_with("history of the whole repository in repository . (provider: Git)"),
        "{history}"
    );
    assert!(
        history.contains("Tess Author First change subject"),
        "{history}"
    );
    assert!(!history.contains("example.invalid"), "{history}");
    ide.vcs_close_history(id);
    assert!(
        ide.ai_context(&ContextRequest::VcsHistory { history: id })
            .is_err()
    );

    // Sharing turned off: nothing.
    ide.set_workspace_sharing(false).unwrap();
    assert!(ide.ai_context(&ContextRequest::VcsChanges).is_err());
}

#[test]
fn the_new_sources_are_registered() {
    let dir = tempfile::tempdir().unwrap();
    let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path())));
    let ids: Vec<String> = ide
        .context_sources()
        .into_iter()
        .map(|s| s.id.into_owned())
        .collect();
    for id in [
        "sorite.context.vcs_changes",
        "sorite.context.vcs_history",
        "sorite.context.tests",
        "sorite.context.coverage",
        "sorite.context.profile",
    ] {
        assert!(ids.iter().any(|i| i == id), "{id} in {ids:?}");
    }
}

#[test]
fn coverage_and_profile_context_say_what_was_measured_and_share_only_shared_files() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("private")).unwrap();
    fs::write(root.join("src/cart.rs"), "a\nb\n").unwrap();
    fs::write(root.join("private/p.rs"), "a\nb\n").unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = false\nexclude = [\"private/**\"]\n",
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();
    let outside = base.join("reports");
    fs::create_dir_all(&outside).unwrap();

    let report = outside.join("lcov.info");
    fs::write(
        &report,
        format!(
            "SF:{}\nDA:1,1\nDA:2,0\nend_of_record\nSF:{}\nDA:1,0\nDA:2,0\nend_of_record\n",
            root.join("src/cart.rs").display(),
            root.join("private/p.rs").display()
        ),
    )
    .unwrap();
    let run = ide.import_coverage(&report).unwrap();
    settle(&mut ide, "the coverage", |ide| {
        ide.coverage_run(run)
            .is_some_and(|r| r.state == ide_core::coverage::CoverageRunState::Ready)
    });
    let text = ide
        .ai_context(&ContextRequest::Coverage { run: None })
        .unwrap()
        .text;
    assert!(text.contains("lines 25.0% (1/4)"), "{text}");
    assert!(text.contains("src/cart.rs: lines 50.0% (1/2)"), "{text}");
    assert!(!text.contains("private"), "{text}");

    let folded = outside.join("perf.folded");
    fs::write(&folded, "main;hot 8\nmain;cold 2\n").unwrap();
    let id = ide.import_profile(&folded).unwrap();
    settle(&mut ide, "the profile", |ide| {
        ide.performance_profile(id).is_some()
    });
    let text = ide
        .ai_context(&ContextRequest::Profile { profile: id.0 })
        .unwrap()
        .text;
    assert!(text.contains("sampled, not exact"), "{text}");
    assert!(text.contains(" 80.0%  80.0% hot"), "{text}");

    // Without a workspace, nothing.
    let none = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("other"))));
    assert!(
        none.ai_context(&ContextRequest::Profile { profile: id.0 })
            .is_err()
    );
}
