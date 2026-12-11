//! Change marks of the native editor's gutter (NF-013): built from the
//! core's hunks against Git's index, and carried through edits until the
//! core diffs again.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::changes::{ChangeKind, Changes};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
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

fn settle(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn kinds(c: &Changes) -> Vec<(std::ops::Range<usize>, ChangeKind)> {
    c.marks()
        .iter()
        .map(|m| (m.lines.clone(), m.kind))
        .collect()
}

#[test]
fn marks_come_from_the_core_and_follow_edits_until_it_diffs_again() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q"]);
    let text: String = (1..=10).map(|i| format!("line {i}\n")).collect();
    fs::write(root.join("a.txt"), &text).unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "init"]);
    // On disk: line 2 changed, line 5 removed, a line added after 8.
    let changed = text
        .replace("line 2\n", "line two\n")
        .replace("line 5\n", "")
        .replace("line 8\n", "line 8\nnew\n");
    fs::write(root.join("a.txt"), &changed).unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.vcs.debounce = Duration::from_millis(20);
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.vcs_activate();
    let id = ide.open_file(&root.join("a.txt")).unwrap();
    let mut changes = Changes::default();
    settle(&mut ide, "the marks", |ide| {
        changes.invalidate();
        changes.update(ide, id);
        !changes.marks().is_empty()
    });
    // 0-based lines of the buffer: "line two" is line 1; line 5 was
    // removed below line 3 ("line 4"); "new" is line 7.
    assert_eq!(
        kinds(&changes),
        vec![
            (1..2, ChangeKind::Modified),
            (3..4, ChangeKind::Deleted),
            (7..8, ChangeKind::Added),
        ]
    );
    assert_eq!(changes.at(7).map(|m| m.kind), Some(ChangeKind::Added));
    assert!(changes.at(5).is_none());

    // Two lines typed at the top: the marks move down at once, before the
    // core diffs again (the WebView carries its marks the same way).
    ide.set_selection(id, Selection::caret(0));
    ide.edit(id, EditCommand::Type("x\ny\n".into()));
    changes.update(&mut ide, id);
    assert_eq!(
        kinds(&changes),
        vec![
            (3..4, ChangeKind::Modified),
            (5..6, ChangeKind::Deleted),
            (9..10, ChangeKind::Added),
        ]
    );
    // Then the core's own answer, with the typed lines as a change.
    settle(&mut ide, "the marks after typing", |ide| {
        changes.invalidate();
        changes.update(ide, id);
        changes.marks().len() == 4
    });
    assert_eq!(kinds(&changes)[0], (0..2, ChangeKind::Added));
}
