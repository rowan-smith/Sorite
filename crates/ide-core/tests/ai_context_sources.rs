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
    assert!(!text.contains("unified diff"), "no file open: status only");

    // Open files carry their changed lines against the provider's base;
    // the secret and the excluded file never do, even when open.
    let mut docs = Vec::new();
    for path in ["src/a.rs", ".env", "private/p.rs"] {
        let doc = ide.open_file(&root.join(path)).unwrap();
        let _ = ide.vcs_document_changes(doc);
        docs.push(doc);
    }
    settle(&mut ide, "the open files' changes", |ide| {
        ide.ai_context(&ContextRequest::VcsChanges)
            .is_ok_and(|i| i.text.contains("+fn a() { 1; }"))
    });
    let text = ide.ai_context(&ContextRequest::VcsChanges).unwrap().text;
    assert!(
        text.contains("--- src/a.rs (")
            && text.contains("@@ -1,1 +1,1 @@\n-fn a() {}\n+fn a() { 1; }"),
        "{text}"
    );
    assert!(
        !text.contains("TOKEN") && !text.contains("fn p()"),
        "{text}"
    );
    for doc in docs {
        ide.close_document(doc, true).unwrap();
    }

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
        "sorite.context.vcs_annotation",
        "sorite.context.locations",
        "sorite.context.symbol_documentation",
        "sorite.context.project_documentation",
        "sorite.context.dependencies",
        "sorite.context.declaration",
        "sorite.context.affected_tests",
        "sorite.context.frameworks",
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

/// Generate Commit Message (036) is a registered command running a
/// registered workflow: it prepares a preview with the instruction and the
/// changed lines, sends nothing until the person approves, and never
/// commits.
#[test]
fn generate_commit_message_prepares_a_preview_and_commits_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/a.rs"), "fn a() {}\n").unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "First"]);
    fs::write(root.join("src/a.rs"), "fn a() { 1; }\n").unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    // Nothing listens there: a send would fail, and none happens.
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = true\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n",
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    ide.vcs_activate();
    let doc = ide.open_file(&root.join("src/a.rs")).unwrap();
    let _ = ide.vcs_document_changes(doc);
    settle(&mut ide, "the changes", |ide| {
        ide.ai_context(&ContextRequest::VcsChanges)
            .is_ok_and(|i| i.text.contains("+fn a() { 1; }"))
    });
    ide.execute_command("ai.generateCommitMessage", Some(doc))
        .unwrap();
    let preview = ide.ai().preview().expect("a preview to approve");
    let body = &preview.prepared.body;
    assert!(body.contains("Write a commit message"), "{body}");
    assert!(body.contains("+fn a() { 1; }"), "{body}");
    assert!(body.contains("provider: Git"), "{body}");
    let status = Command::new("git")
        .current_dir(&root)
        .args(["status", "--porcelain"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&status.stdout), " M src/a.rs\n");
}

/// 036 review: the annotation of an open file (no email addresses, only
/// for the version it was made for) and the project's documentation
/// pages, withholding secret and excluded files.
#[test]
fn annotation_and_documentation_context_share_only_what_may_be_shared() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::create_dir_all(root.join("private")).unwrap();
    for (path, text) in [
        ("src.rs", "one\ntwo\n"),
        ("README.md", "# Project\n\nHow to build.\n"),
        ("docs/guide.md", "# Guide\n"),
        ("private/notes.md", "# Private\n"),
        (".env", "TOKEN=x\n"),
    ] {
        fs::write(root.join(path), text).unwrap();
    }
    git(&root, &["init", "-q"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "First lines"]);
    fs::write(root.join("src.rs"), "one\ntwo\nthree\n").unwrap();
    git(&root, &["commit", "-q", "-am", "Third line"]);
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = false\nexclude = [\"private/**\"]\n",
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();
    ide.vcs_activate();

    // Annotation: ranges of lines with revision, author and subject.
    let doc = ide.open_file(&root.join("src.rs")).unwrap();
    let request = ContextRequest::VcsAnnotation {
        document: doc.as_u64(),
    };
    assert!(matches!(
        ide.ai_context(&request),
        Err(HostError::Unavailable(m)) if m.contains("Annotate")
    ));
    ide.vcs_set_annotate(doc, true).unwrap();
    settle(&mut ide, "the annotation", |ide| {
        ide.ai_context(&request).is_ok()
    });
    let text = ide.ai_context(&request).unwrap().text;
    assert!(
        text.starts_with("annotation of src.rs (provider: Git)\n"),
        "{text}"
    );
    assert!(
        text.contains("lines 1-2: ") && text.contains("First lines"),
        "{text}"
    );
    assert!(
        text.contains("lines 3-3: ") && text.contains("Third line"),
        "{text}"
    );
    assert!(
        text.contains("Tess Author") && !text.contains("example.invalid"),
        "{text}"
    );
    // A secret file's annotation is never shared.
    let env = ide.open_file(&root.join(".env")).unwrap();
    ide.vcs_set_annotate(env, true).unwrap();
    assert!(
        ide.ai_context(&ContextRequest::VcsAnnotation {
            document: env.as_u64()
        })
        .is_err()
    );

    // Documentation: the list of pages, then a page.
    let list = ContextRequest::ProjectDocumentation { path: None };
    let _ = ide.request_file_list();
    settle(&mut ide, "the file list", |ide| {
        ide.ai_context(&list).is_ok()
    });
    let text = ide.ai_context(&list).unwrap().text;
    assert!(
        text.contains("  README.md\n") && text.contains("  docs/guide.md\n"),
        "{text}"
    );
    assert!(!text.contains("private"), "{text}");
    let page = ide
        .ai_context(&ContextRequest::ProjectDocumentation {
            path: Some(root.join("README.md")),
        })
        .unwrap();
    assert!(page.text.contains("How to build."), "{page:?}");
    assert_eq!(page.language, "markdown");
    for refused in [
        root.join("private/notes.md"),
        root.join("src.rs"),
        root.join(".env"),
    ] {
        assert!(
            ide.ai_context(&ContextRequest::ProjectDocumentation {
                path: Some(refused.clone())
            })
            .is_err(),
            "{refused:?}"
        );
    }
}
