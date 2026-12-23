//! Phase 3 task 007: diffs in the core. Comparisons and editor change
//! marks are computed the same way for Git and for a synthetic provider
//! that offers content but no actions; the buffer, the file on disk and
//! the provider's revisions stay apart; staging from a comparison uses the
//! file on disk, is refused while the editor holds unsaved changes, and
//! refreshes the marks and the comparison after.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::text::EditCommand;
use ide_core::vcs::RepoStatus;
use ide_core::vcs::diff::{ComparisonState, DiffSide};
use ide_core::{Ide, IdeOptions};
use ide_vcs::diff::{Content, Selection, Snapshot};
use ide_vcs::model::capabilities;
use ide_vcs::{
    Capability, Comparison, Offer, Repository, Side, StatusContext, StatusReport, VcsError,
    VcsProvider,
};

fn git(dir: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Repositories hold `.synthetic/`; the base of `x` is `.synthetic/base/x`.
#[derive(Debug)]
struct Synthetic;

impl VcsProvider for Synthetic {
    fn id(&self) -> &str {
        "synthetic"
    }
    fn label(&self) -> &str {
        "Synthetic"
    }
    fn offer(&self) -> Offer {
        Offer {
            contract: ide_vcs::CONTRACT_VERSION,
            capabilities: capabilities(&[Capability::Status, Capability::Content]),
            provider_capabilities: Vec::new(),
        }
    }
    fn metadata_names(&self) -> &[&str] {
        &[".synthetic"]
    }
    fn probe(&self, dir: &Path) -> Vec<Repository> {
        let storage = dir.join(".synthetic");
        if !storage.is_dir() {
            return Vec::new();
        }
        vec![Repository {
            provider: "synthetic".into(),
            root: dir.to_path_buf(),
            storage: storage.clone(),
            common_storage: storage,
            working_tree: true,
            initialised: true,
            read_only: false,
            labels: Vec::new(),
            revision: Some("have".into()),
        }]
    }
    fn status(&self, _: &Repository, _: &StatusContext) -> Result<StatusReport, VcsError> {
        Ok(StatusReport::default())
    }
    fn base_revision(&self, _: &Repository) -> Option<String> {
        Some("have".into())
    }
    fn revision_label(&self, revision: &str) -> String {
        format!("Depot {revision}")
    }
    fn comparisons(&self, _: &Repository) -> Vec<Comparison> {
        vec![Comparison {
            id: "synthetic.have".into(),
            label: "Changes since sync".into(),
            left: Side::Revision("have".into()),
            right: Side::Working,
        }]
    }
    fn content(
        &self,
        repo: &Repository,
        path: &Path,
        revision: &str,
        _: &StatusContext,
    ) -> Result<Snapshot, VcsError> {
        assert_eq!(revision, "have");
        let rel = path.strip_prefix(&repo.root).unwrap();
        match fs::read_to_string(repo.storage.join("base").join(rel)) {
            Ok(text) => Ok(Snapshot {
                token: format!("have:{}", text.len()),
                content: Content::Text(text),
            }),
            Err(_) => Ok(Snapshot::missing()),
        }
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    git(&root, &["init", "-q"]);
    let text: String = (1..=10).map(|i| format!("line {i}\n")).collect();
    fs::write(root.join("src/a.txt"), &text).unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "init"]);
    let depot = root.join("depot");
    fs::create_dir_all(depot.join(".synthetic/base")).unwrap();
    fs::write(depot.join(".synthetic/base/asset.txt"), "a\nb\nc\n").unwrap();
    fs::write(depot.join("asset.txt"), "a\nB\nc\n").unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.vcs.debounce = Duration::from_millis(20);
    options.vcs_providers = vec![Arc::new(Synthetic)];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.vcs_activate();
    let mut f = Fixture {
        _dir: dir,
        root,
        ide,
    };
    f.settle("discovery and status", |ide| {
        let repos = ide.vcs_repositories();
        !ide.vcs_discovering()
            && repos.len() == 2
            && repos
                .iter()
                .all(|r| matches!(r.status, RepoStatus::Ready(_)))
    });
    f
}

impl Fixture {
    fn settle(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            if done(&mut self.ide) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn compared(&mut self, id: u64) -> Box<ide_core::vcs::diff::ComparisonView> {
        let mut view = None;
        self.settle("a comparison", |ide| match ide.vcs_comparison(id) {
            Some(ComparisonState::Ready(v)) => {
                view = Some(v.clone());
                true
            }
            Some(ComparisonState::Failed(e)) => panic!("comparison failed: {e}"),
            _ => false,
        });
        view.unwrap()
    }
}

#[test]
fn a_provider_without_actions_gets_marks_and_diffs_through_the_same_path() {
    let mut f = fixture();
    let asset = f.root.join("depot/asset.txt");
    let offer = f.ide.vcs_file_offer(&asset).unwrap();
    assert_eq!(offer.provider, "synthetic");
    assert!(offer.actions.is_empty(), "no staging or other action");
    let id = f
        .ide
        .vcs_compare(&asset, DiffSide::Revision("have".into()), DiffSide::Disk)
        .unwrap();
    let view = f.compared(id);
    assert_eq!(view.left.label, "Depot have");
    assert_eq!(view.right.label, "On disk");
    let d = view.diff.as_ref().unwrap();
    assert_eq!(
        (d.hunks.len(), d.hunks[0].old_start, d.hunks[0].new_len),
        (1, 1, 1)
    );
    assert!(view.actions.is_empty());
    assert!(
        f.ide
            .vcs_apply_change(&asset, "git.stage", None, None)
            .unwrap_err()
            .contains("no action")
    );

    // VCS change markers of an open document follow its unsaved edits.
    let doc = f.ide.open_file(&asset).unwrap();
    assert_eq!(f.ide.vcs_document_changes(doc), None);
    f.settle("marks", |ide| ide.vcs_document_changes(doc).is_some());
    let marks = f.ide.vcs_document_changes(doc).unwrap();
    assert_eq!(marks.base_label, "Depot have");
    assert_eq!(marks.hunks.len(), 1);
    assert_eq!(marks.base_lines, vec![vec!["b".to_owned()]]);
    f.ide.edit(doc, EditCommand::Type("new\n".into()));
    f.settle("marks after typing", |ide| {
        ide.vcs_document_changes(doc)
            .is_some_and(|m| m.hunks.len() == 2 && m.hunks[0].old_len == 0)
    });
    let (_, docs) = f.ide.vcs_take_diff_changes();
    assert!(docs.contains(&doc));
}

#[test]
fn buffer_disk_and_index_stay_apart_and_staging_uses_the_saved_file() {
    let mut f = fixture();
    let a = f.root.join("src/a.txt");
    let doc = f.ide.open_file(&a).unwrap();
    f.ide.vcs_document_changes(doc);
    f.ide.edit(doc, EditCommand::Type("unsaved\n".into()));
    f.settle("marks for the unsaved line", |ide| {
        ide.vcs_document_changes(doc)
            .is_some_and(|m| m.hunks.len() == 1 && m.base_label == "Index (staged)")
    });

    // Index ↔ disk: nothing; index ↔ editor: the unsaved line.
    let index = || DiffSide::Revision(":index".into());
    let disk = f.ide.vcs_compare(&a, index(), DiffSide::Disk).unwrap();
    let buffer = f.ide.vcs_compare(&a, index(), DiffSide::Buffer).unwrap();
    let disk_view = f.compared(disk);
    let buffer_view = f.compared(buffer);
    assert!(disk_view.diff.as_ref().unwrap().hunks.is_empty());
    assert!(
        disk_view.unsaved,
        "the view says the editor holds unsaved changes"
    );
    assert_eq!(buffer_view.right.label, "Editor (unsaved)");
    assert_eq!(buffer_view.diff.as_ref().unwrap().hunks.len(), 1);
    assert!(buffer_view.actions.is_empty(), "the buffer is never staged");
    assert_eq!(
        disk_view
            .actions
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        ["git.stage"]
    );

    // Staging while the editor holds unsaved changes is refused.
    let err = f
        .ide
        .vcs_apply_change(&a, "git.stage", None, None)
        .unwrap_err();
    assert!(err.starts_with("Save a.txt first"), "{err}");

    // Saved: two hunks on disk; stage only the first.
    f.ide.edit(doc, EditCommand::Type("".into()));
    f.ide.save(doc).unwrap();
    let mut text = fs::read_to_string(&a).unwrap();
    text = text.replace("line 9\n", "line nine\n");
    fs::write(&a, &text).unwrap();
    f.ide.check_external_changes_async();
    f.settle("the editor reloads", |ide| {
        ide.document(doc).unwrap().text.text() == text
    });
    f.ide.vcs_reread_comparison(disk);
    let view = f.compared(disk);
    let hunks = view.diff.as_ref().unwrap().hunks.clone();
    assert_eq!(hunks.len(), 2);
    f.ide
        .vcs_apply_change(
            &a,
            "git.stage",
            Some(disk),
            Some(Selection::hunks(&hunks[..1])),
        )
        .unwrap();
    f.settle("staging", |ide| ide.vcs_applying() == 0);
    let staged = git(&f.root, &["show", ":src/a.txt"]);
    assert!(
        staged.starts_with("unsaved\nline 1\n") && staged.contains("line 9\n"),
        "{staged}"
    );
    // The comparison and the marks follow the new index.
    f.settle("the comparison is read again", |ide| {
        matches!(ide.vcs_comparison(disk), Some(ComparisonState::Ready(v))
            if v.diff.as_ref().is_some_and(|d| d.hunks.len() == 1))
    });
    f.settle("marks against the new index", |ide| {
        ide.vcs_document_changes(doc)
            .is_some_and(|m| m.hunks.len() == 1 && m.hunks[0].new_start == 9)
    });
    // A selection from a comparison that moved on is refused by Git.
    fs::write(&a, text.replace("line 2\n", "line two\n")).unwrap();
    f.ide
        .vcs_apply_change(
            &a,
            "git.stage",
            Some(disk),
            Some(Selection::hunks(&hunks[1..])),
        )
        .unwrap();
    f.settle("refused staging", |ide| ide.vcs_applying() == 0);
    assert_eq!(
        git(&f.root, &["show", ":src/a.txt"]),
        staged,
        "nothing staged"
    );
    let notices: Vec<String> = f
        .ide
        .take_notices()
        .into_iter()
        .map(|n| format!("{n:?}"))
        .collect();
    assert!(
        notices.iter().any(|n| n.contains("review it again")),
        "{notices:?}"
    );

    // Closing cancels and forgets.
    f.ide.vcs_close_comparison(disk);
    assert_eq!(f.ide.vcs_comparison(disk), None);
}

#[test]
fn comparisons_are_bounded_and_need_an_open_folder() {
    let mut f = fixture();
    let a = f.root.join("src/a.txt");
    let ids: Vec<u64> = (0..ide_core::vcs::diff::MAX_COMPARISONS + 2)
        .map(|_| {
            f.ide
                .vcs_compare(&a, DiffSide::Revision("HEAD".into()), DiffSide::Disk)
                .unwrap()
        })
        .collect();
    assert_eq!(f.ide.vcs_comparison(ids[0]), None, "the oldest was dropped");
    assert_eq!(f.ide.vcs_comparison(ids[1]), None);
    assert!(f.ide.vcs_comparison(ids[2]).is_some());
    assert!(
        f.ide
            .vcs_compare(Path::new("/elsewhere/x"), DiffSide::Disk, DiffSide::Buffer)
            .is_err()
    );
    let missing = f
        .ide
        .vcs_compare(
            &a,
            DiffSide::Revision("no-such-branch".into()),
            DiffSide::Disk,
        )
        .unwrap();
    f.settle("a refused revision", |ide| {
        matches!(ide.vcs_comparison(missing), Some(ComparisonState::Failed(e)) if e.contains("no revision"))
    });
}

/// Editor against disk needs no provider, so it is compared in a folder
/// with no repository too (NF-R27: Compare with Saved draws the core's
/// hunks in both frontends). A revision side still needs one.
#[test]
fn editor_against_disk_is_compared_outside_a_repository() {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("plain");
    fs::create_dir_all(&root).unwrap();
    let a = root.join("notes.txt");
    fs::write(&a, "one\ntwo\nthree\n").unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(root.join("..").join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.vcs.debounce = Duration::from_millis(20);
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.vcs_activate();
    let mut f = Fixture {
        _dir: dir,
        root: root.clone(),
        ide,
    };
    f.settle("discovery", |ide| !ide.vcs_discovering());
    assert!(f.ide.vcs_repositories().is_empty());
    let doc = f.ide.open_file(&a).unwrap();
    f.ide.edit(doc, EditCommand::Type("zero\n".into()));
    let id = f
        .ide
        .vcs_compare(&a, DiffSide::Disk, DiffSide::Buffer)
        .unwrap();
    let view = f.compared(id);
    assert_eq!(view.left.label, "On disk");
    assert_eq!(view.right.label, "Editor (unsaved)");
    assert_eq!(view.diff.as_ref().unwrap().hunks.len(), 1);
    assert!(view.actions.is_empty(), "no provider, no actions");
    assert!(view.provider.is_empty());
    assert_eq!(view.repo_root, f.root);
    assert!(view.unsaved);
    let revision = f
        .ide
        .vcs_compare(&a, DiffSide::Revision("HEAD".into()), DiffSide::Disk)
        .unwrap();
    f.settle("a refused revision", |ide| {
        matches!(ide.vcs_comparison(revision), Some(ComparisonState::Failed(e)) if e.contains("no version control repository"))
    });
}

/// P4-023 comparison modes: whitespace-only changes can be ignored (and
/// then no provider action is offered, since it would not apply them),
/// and the clipboard's text compares with the editor's.
#[test]
fn whitespace_can_be_ignored_and_the_clipboard_compared() {
    let mut f = fixture();
    let a = f.root.join("src/a.txt");
    let text = fs::read_to_string(&a)
        .unwrap()
        .replace("line 2\n", "line  2\t\n")
        .replace("line 9\n", "line nine\n");
    fs::write(&a, &text).unwrap();
    let index = DiffSide::Revision(":index".into());
    let id = f.ide.vcs_compare(&a, index, DiffSide::Disk).unwrap();
    let exact = f.compared(id);
    assert_eq!(exact.diff.as_ref().unwrap().hunks.len(), 2);
    assert!(!exact.ignore_whitespace);
    assert!(!exact.actions.is_empty(), "staging offered");

    f.ide.vcs_set_comparison_whitespace(id, true);
    let loose = f.compared(id);
    assert!(loose.ignore_whitespace);
    let hunks = &loose.diff.as_ref().unwrap().hunks;
    assert_eq!(hunks.len(), 1, "only the changed word");
    assert_eq!(hunks[0].old_start, 8);
    assert!(
        loose.actions.is_empty(),
        "no staging while whitespace is ignored"
    );
    f.ide.vcs_set_comparison_whitespace(id, false);
    assert_eq!(f.compared(id).diff.as_ref().unwrap().hunks.len(), 2);

    let doc = f.ide.open_file(&a).unwrap();
    let copied = text.replace("line 5\n", "");
    let clip = f
        .ide
        .vcs_compare(&a, DiffSide::Clipboard(copied.into()), DiffSide::Buffer)
        .unwrap();
    let view = f.compared(clip);
    assert_eq!(view.left.label, "Clipboard");
    assert_eq!(view.diff.as_ref().unwrap().hunks.len(), 1);
    assert!(view.actions.is_empty());
    let _ = doc;
}
