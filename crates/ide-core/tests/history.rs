//! Phase 3 task 004: local history without a repository. Opt-in per
//! folder; copies on open, save, reload and reviewed changes; bounds and
//! secret exclusion; restore as a reviewed, undoable change; a conflicting
//! disk edit during review; rename and delete with unsaved buffers; and
//! recovery of a deleted file.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::history::FileHistory;
use ide_core::text::EditCommand;
use ide_core::transaction::Conflict;
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
    ide: Ide,
}

fn fixture(settings: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/a.txt"), "one\n").unwrap();
    fs::write(root.join(".env"), "TOKEN=secret\n").unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("settings.toml"), settings).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        root,
        config,
        ide,
    }
}

impl Fixture {
    fn settle(&mut self, mut done: impl FnMut(&mut Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            if done(&mut self.ide) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The copies of `path` once the background work is done.
    fn history(&mut self, path: &Path) -> Vec<(String, String)> {
        self.ide.wait_for_background(Duration::from_secs(5));
        let mut out = Vec::new();
        let path = path.to_path_buf();
        self.settle(|ide| match ide.file_history(&path) {
            FileHistory::Ready(entries) => {
                out = entries.into_iter().map(|e| (e.id, e.label)).collect();
                true
            }
            FileHistory::Loading => false,
            other => panic!("{other:?}"),
        });
        out
    }

    fn text_of(&mut self, id: &str) -> String {
        self.ide.request_history_text(id).unwrap();
        let id = id.to_owned();
        let mut text = None;
        self.settle(|ide| {
            text = ide.history_text(&id).cloned();
            text.is_some()
        });
        text.unwrap().unwrap()
    }

    fn enable(&mut self) {
        let root = self.root.clone();
        self.ide.set_history_enabled(&root, true).unwrap();
    }
}

#[test]
fn history_is_off_until_turned_on_and_never_copies_secrets() {
    let mut f = fixture("");
    let a = f.root.join("src/a.txt");
    f.ide.open_file(&a).unwrap();
    f.ide.wait_for_background(Duration::from_secs(5));
    assert_eq!(f.ide.file_history(&a), FileHistory::Off);
    assert!(!f.config.join("history/files").exists(), "nothing written");

    f.enable();
    let env = f.root.join(".env");
    let doc = f.ide.open_file(&env).unwrap();
    f.ide.edit(doc, EditCommand::Insert("X=1\n".into()));
    f.ide.save(doc).unwrap();
    assert!(matches!(f.ide.file_history(&env), FileHistory::Excluded(_)));
    f.ide.wait_for_background(Duration::from_secs(5));
    let files = f.config.join("history/files");
    let stored: Vec<_> = fs::read_dir(&files)
        .map(|r| r.flatten().collect())
        .unwrap_or_default();
    assert!(stored.is_empty(), "no copy of a secret file: {stored:?}");

    // Turning it on is remembered per folder across sessions.
    let mut again = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    again.open_workspace(&f.root).unwrap();
    assert!(again.history_enabled(&f.root));
}

#[test]
fn opening_saving_and_reloading_keep_bounded_private_copies() {
    let mut f = fixture("[history]\nmax_entries_per_file = 3\nmax_file_kib = 1\n");
    f.enable();
    let a = f.root.join("src/a.txt");
    let doc = f.ide.open_file(&a).unwrap();
    let opened = f.history(&a);
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].1, "Opened");
    // Opening again with the same content adds nothing.
    let other = f.ide.open_file(&f.root.join("src/a.txt")).unwrap();
    assert_eq!(other, doc);
    for n in 0..5 {
        f.ide.edit(doc, EditCommand::Insert(format!("{n}")));
        f.ide.save(doc).unwrap();
    }
    let entries = f.history(&a);
    assert_eq!(entries.len(), 3, "bounded per file: {entries:?}");
    assert!(entries.iter().all(|(_, l)| l == "Saved"));
    assert_eq!(f.text_of(&entries[2].0), "01234one\n");

    // A reload over unsaved changes keeps them.
    f.ide.edit(doc, EditCommand::Insert("unsaved ".into()));
    fs::write(&a, "from outside\n").unwrap();
    f.ide.reload(doc).unwrap();
    let entries = f.history(&a);
    let last = entries.last().unwrap();
    assert_eq!(last.1, "Unsaved changes replaced by reload");
    assert_eq!(f.text_of(&last.0), "01234unsaved one\n");

    // Larger files are not copied.
    let big = f.root.join("big.txt");
    fs::write(&big, "x".repeat(4096)).unwrap();
    f.ide.open_file(&big).unwrap();
    assert!(f.history(&big).is_empty());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let store = f.config.join("history");
        assert_eq!(mode(&store), 0o700);
        let key_dir = fs::read_dir(store.join("files"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        for file in fs::read_dir(key_dir).unwrap().flatten() {
            assert_eq!(mode(&file.path()), 0o600, "{}", file.path().display());
        }
    }
}

#[test]
fn restore_is_a_reviewed_undoable_change_and_refuses_a_conflicting_disk_edit() {
    let mut f = fixture("");
    f.enable();
    let a = f.root.join("src/a.txt");
    let doc = f.ide.open_file(&a).unwrap();
    f.ide.edit(doc, EditCommand::Insert("changed ".into()));
    f.ide.save(doc).unwrap();
    let entries = f.history(&a);
    let (first, _) = entries.first().unwrap().clone();
    assert_eq!(f.text_of(&first), "one\n");

    // Open document with unsaved edits: the restore replaces the buffer,
    // reviewed and undoable, after keeping the text it replaces.
    f.ide.edit(doc, EditCommand::Insert("draft ".into()));
    let proposal = f.ide.propose_history_restore(&a, &first).unwrap();
    let reviewed = f.ide.preview_proposal(&proposal).unwrap();
    let txn = f
        .ide
        .apply_reviewed(&proposal, &|_, _| true, &reviewed)
        .unwrap();
    assert_eq!(f.ide.document(doc).unwrap().text.text(), "one\n");
    assert_eq!(
        fs::read_to_string(&a).unwrap(),
        "changed one\n",
        "not saved"
    );
    // The text it replaced was kept first.
    let labels: Vec<_> = f.history(&a).into_iter().map(|(_, l)| l).collect();
    assert!(
        labels.iter().any(|l| l.starts_with("Before: Restore")),
        "{labels:?}"
    );
    f.ide.undo_transaction(txn).unwrap();
    assert_eq!(
        f.ide.document(doc).unwrap().text.text(),
        "changed draft one\n"
    );

    // Closed file: a change on disk during the review is refused.
    f.ide.close_document(doc, true).unwrap();
    let proposal = f.ide.propose_history_restore(&a, &first).unwrap();
    let reviewed = f.ide.preview_proposal(&proposal).unwrap();
    fs::write(&a, "edited elsewhere\n").unwrap();
    let refused = f
        .ide
        .apply_reviewed(&proposal, &|_, _| true, &reviewed)
        .unwrap_err();
    assert!(
        refused.iter().any(|c| matches!(c, Conflict::Stale(_))),
        "{refused:?}"
    );
    assert_eq!(fs::read_to_string(&a).unwrap(), "edited elsewhere\n");
}

#[test]
fn renamed_files_keep_history_and_deleted_ones_can_be_recovered() {
    let mut f = fixture("");
    f.enable();
    let a = f.root.join("src/a.txt");
    let doc = f.ide.open_file(&a).unwrap();
    f.history(&a);

    // Rename (the open document follows) keeps the history.
    f.ide.rename_path(&a, "b.txt").unwrap();
    let b = f.root.join("src/b.txt");
    f.settle(|ide| ide.document(doc).is_some_and(|d| d.path.ends_with("b.txt")));
    assert_eq!(f.history(&b).len(), 1);
    assert!(f.history(&a).is_empty());

    // Delete with unsaved changes (explicitly discarded): the buffer the
    // user saw is kept and the file is listed as recoverable.
    f.ide.edit(doc, EditCommand::Insert("unsaved ".into()));
    assert!(f.ide.delete_path(&b, false).is_err(), "unsaved protects");
    f.ide.delete_path(&b, true).unwrap();
    f.settle(|ide| ide.document(doc).is_none());
    assert!(!b.exists());
    let mut deleted = None;
    f.settle(|ide| {
        deleted = ide.deleted_with_history();
        deleted.is_some()
    });
    let deleted = deleted.unwrap();
    assert_eq!(deleted.len(), 1, "{deleted:?}");
    let (path, entry) = &deleted[0];
    assert_eq!(path, &b);
    assert_eq!(entry.label, "Deleted (with unsaved changes)");
    assert_eq!(f.text_of(&entry.id.clone()), "unsaved one\n");

    // Recovery creates an unsaved new file; saving writes it.
    let proposal = f.ide.propose_history_restore(&b, &entry.id).unwrap();
    let reviewed = f.ide.preview_proposal(&proposal).unwrap();
    let txn = f
        .ide
        .apply_reviewed(&proposal, &|_, _| true, &reviewed)
        .unwrap();
    assert!(!b.exists(), "nothing written before saving");
    f.ide.save_transaction(txn).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while f.ide.transaction_saving(txn) {
        f.ide.poll(std::time::Instant::now());
        f.ide
            .wait_for_background(std::time::Duration::from_millis(10));
        assert!(std::time::Instant::now() < deadline, "save timed out");
    }
    let report = f.ide.transaction_save_report(txn).unwrap();
    assert_eq!(
        report.outcome,
        ide_core::transaction_save::SaveOutcome::Saved,
        "{report:?}"
    );
    assert_eq!(fs::read_to_string(&b).unwrap(), "unsaved one\n");

    // Clearing removes every copy of the folder's files.
    f.history(&b);
    let root = f.root.clone();
    f.ide.clear_history(Some(&root));
    assert!(f.history(&b).is_empty());
}

/// A copy is a side of the ordinary comparison (NF-028 audit): compared
/// with the editor or the disk without a repository, labelled as a copy,
/// with no actions; another file's copy is refused.
#[test]
fn a_copy_is_compared_with_the_editor_and_the_disk() {
    use ide_core::vcs::diff::{ComparisonState, DiffSide};
    let mut f = fixture("");
    f.enable();
    let a = f.root.join("src/a.txt");
    let doc = f.ide.open_file(&a).unwrap();
    let opened = f.history(&a)[0].0.clone();
    f.ide.edit(doc, EditCommand::Insert("zero\n".into()));
    let compared = |f: &mut Fixture, left: DiffSide, right: DiffSide| {
        let id = f.ide.vcs_compare(&a, left, right).unwrap();
        let mut out = None;
        f.settle(|ide| match ide.vcs_comparison(id) {
            Some(ComparisonState::Loading) | None => false,
            Some(other) => {
                out = Some(other.clone());
                true
            }
        });
        out.unwrap()
    };
    let ComparisonState::Ready(view) = compared(
        &mut f,
        DiffSide::LocalCopy(opened.clone()),
        DiffSide::Buffer,
    ) else {
        panic!("not compared");
    };
    assert_eq!(view.left.label, "Copy from Opened");
    assert_eq!(view.right.label, "Editor (unsaved)");
    assert_eq!(view.diff.as_ref().unwrap().hunks.len(), 1);
    assert!(view.actions.is_empty());
    let ComparisonState::Ready(view) =
        compared(&mut f, DiffSide::Disk, DiffSide::LocalCopy(opened.clone()))
    else {
        panic!("not compared");
    };
    assert_eq!(view.right.label, "Copy from Opened");
    assert!(view.diff.as_ref().unwrap().hunks.is_empty(), "same as disk");

    // A copy of another file is not a side of this one.
    let b = f.root.join("src/b.txt");
    fs::write(&b, "bee\n").unwrap();
    f.ide.open_file(&b).unwrap();
    let other = f.history(&b)[0].0.clone();
    let refused = compared(&mut f, DiffSide::LocalCopy(other), DiffSide::Disk);
    assert!(
        matches!(&refused, ComparisonState::Failed(e) if e.contains("no such local history copy")),
        "{refused:?}"
    );
}

/// Clearing a folder in a new session, before anything asked for its
/// history, removes the stored copies.
#[test]
fn clearing_a_folder_removes_copies_the_session_has_not_read() {
    let mut f = fixture("");
    f.enable();
    let a = f.root.join("src/a.txt");
    f.ide.open_file(&a).unwrap();
    assert_eq!(f.history(&a).len(), 1);

    f.ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    f.ide.open_workspace(&f.root).unwrap();
    let root = f.root.clone();
    f.ide.clear_history(Some(&root));
    assert!(f.history(&a).is_empty());
    let left = fs::read_dir(f.config.join("history/files")).map_or(0, |d| d.count());
    assert_eq!(left, 0);
}
