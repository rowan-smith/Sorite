//! The shared merge editor model: a synthetic (non-Git) provider's
//! conflict resolved through the same sessions as Git's; blocks taken as
//! undoable edits; resolving refused while unsaved, with markers left, or
//! when the sides or the file on disk changed since they were shown.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::vcs::merge::{MergeState, MergeView};
use ide_core::watch::WatchLimits;
use ide_core::{Ide, IdeOptions};
use ide_vcs::diff::{Content, Snapshot};
use ide_vcs::merge::{ConflictInfo, ConflictSide, Role, Take};
use ide_vcs::model::capabilities;
use ide_vcs::{
    Capability, Change, FileStatus, Label, Offer, Repository, StatusContext, StatusReport,
    VcsError, VcsProvider,
};

fn git(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .expect("these tests need git on PATH")
        .status
        .success()
}

/// A provider whose one file `f.txt` is in conflict until resolved. The
/// sides' token is the content of `.synthetic/token`.
#[derive(Debug, Default)]
struct Synthetic {
    resolved: Mutex<Vec<(PathBuf, String)>>,
}

fn text(t: &str) -> Snapshot {
    Snapshot {
        content: Content::Text(t.into()),
        token: t.into(),
    }
}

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
            capabilities: capabilities(&[Capability::Status, Capability::Conflicts]),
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
            revision: Some("tip".into()),
        }]
    }
    fn status(&self, repo: &Repository, _: &StatusContext) -> Result<StatusReport, VcsError> {
        let done = !self.resolved.lock().unwrap().is_empty();
        Ok(StatusReport {
            files: if done {
                Vec::new()
            } else {
                vec![FileStatus {
                    path: repo.root.join("f.txt"),
                    is_dir: false,
                    change: Change::Conflicted,
                    states: Vec::new(),
                }]
            },
            revision: repo.revision.clone(),
            ..StatusReport::default()
        })
    }
    fn conflict(
        &self,
        repo: &Repository,
        path: &Path,
        _: &StatusContext,
    ) -> Result<ConflictInfo, VcsError> {
        if !self.resolved.lock().unwrap().is_empty() {
            return Err(VcsError::Refused("no conflict".into()));
        }
        let side = |role, label: &str, t: &str| ConflictSide {
            role,
            label: label.into(),
            detail: None,
            content: text(t),
        };
        Ok(ConflictInfo {
            path: path.to_path_buf(),
            operation: Label::new("synthetic.integrate", "Integrate"),
            kind: Label::new("synthetic.edit", "Edited on both sides"),
            sides: vec![
                side(Role::Base, "Shelved base", "a\nb\nc\n"),
                side(Role::Ours, "My edit", "a\nmine\nc\n"),
                side(Role::Theirs, "Their edit", "a\ntheirs\nc\n"),
            ],
            token: fs::read_to_string(repo.storage.join("token")).unwrap(),
        })
    }
    fn resolve_conflict(
        &self,
        repo: &Repository,
        path: &Path,
        token: &str,
        _: &StatusContext,
    ) -> Result<(), VcsError> {
        if fs::read_to_string(repo.storage.join("token")).unwrap() != token {
            return Err(VcsError::Stale("the conflict".into()));
        }
        self.resolved
            .lock()
            .unwrap()
            .push((path.to_path_buf(), fs::read_to_string(path).unwrap()));
        Ok(())
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
    synthetic: Arc<Synthetic>,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join("depot/.synthetic")).unwrap();
    fs::write(root.join("depot/.synthetic/token"), "t1").unwrap();
    fs::write(root.join("depot/f.txt"), "a\nb\nc\n").unwrap();
    let app = root.join("app");
    fs::create_dir_all(&app).unwrap();
    assert!(git(&app, &["init", "-q"]));
    fs::write(app.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    assert!(git(&app, &["add", "."]));
    assert!(git(&app, &["commit", "-qm", "init"]));
    assert!(git(&app, &["switch", "-qc", "topic"]));
    fs::write(app.join("a.txt"), "one\ntopic\nthree\n").unwrap();
    assert!(git(&app, &["commit", "-qam", "topic"]));
    assert!(git(&app, &["switch", "-q", "main"]));
    fs::write(app.join("a.txt"), "one\nmain\nthree\n").unwrap();
    assert!(git(&app, &["commit", "-qam", "main"]));
    assert!(!git(&app, &["merge", "topic"]), "the merge conflicts");
    let synthetic = Arc::new(Synthetic::default());
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.watch = WatchLimits {
        debounce: Duration::from_millis(20),
        poll_interval: Duration::from_millis(100),
        ..WatchLimits::default()
    };
    options.vcs.debounce = Duration::from_millis(20);
    options.vcs_providers = vec![synthetic.clone()];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
        synthetic,
    }
}

impl Fixture {
    fn settle(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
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

    fn ready(&mut self) {
        self.ide.vcs_activate();
        self.settle("discovery", |ide| {
            !ide.vcs_discovering() && ide.vcs_repositories().len() == 2
        });
    }

    fn view(&mut self, path: &Path) -> MergeView {
        let p = path.to_path_buf();
        self.settle("the merge", |ide| {
            matches!(ide.vcs_merge(&p), Some(MergeState::Ready(v)) if !v.resolving)
                || matches!(ide.vcs_merge(&p), Some(MergeState::Failed(_)))
        });
        match self.ide.vcs_merge(path) {
            Some(MergeState::Ready(v)) => *v,
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_synthetic_conflict_is_resolved_through_the_shared_merge_editor() {
    let mut f = fixture();
    f.ready();
    let path = f.root.join("depot/f.txt");
    let doc = f.ide.open_file(&path).unwrap();
    f.ide.vcs_open_merge(&path).unwrap();
    let v = f.view(&path);
    assert_eq!(v.provider, "synthetic");
    assert_eq!(v.operation.label, "Integrate");
    let labels: Vec<&str> = v.sides.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, ["Shelved base", "My edit", "Their edit"]);
    assert!(v.textual);
    assert_eq!(v.regions.len(), 1);
    assert_eq!(v.regions[0].ours, 1..2);
    // The provider writes no markers: the file has no blocks until the
    // automatic merge is filled in.
    assert!(v.blocks.is_empty());
    f.ide.vcs_merge_reset(&path).unwrap();
    let v = f.view(&path);
    assert_eq!(v.blocks.len(), 1);
    assert_eq!(v.blocks[0].ours_label, "My edit");
    assert!(v.blocks[0].has_base);
    // Taking both is one undoable edit; a stale revision is refused.
    assert!(
        f.ide
            .vcs_merge_take(&path, 0, Take::Both, v.revision + 1)
            .is_err()
    );
    f.ide
        .vcs_merge_take(&path, 0, Take::Both, v.revision)
        .unwrap();
    assert_eq!(
        f.ide.document(doc).unwrap().text.text(),
        "a\nmine\ntheirs\nc\n"
    );
    f.ide.undo(doc);
    assert_eq!(f.view(&path).blocks.len(), 1);
    // Markers left: refused, even once saved.
    f.ide.save(doc).unwrap();
    assert!(
        f.ide
            .vcs_merge_resolve(&path)
            .unwrap_err()
            .contains("marker")
    );
    let v = f.view(&path);
    f.ide
        .vcs_merge_take(&path, 0, Take::Theirs, v.revision)
        .unwrap();
    // Unsaved: refused.
    assert!(f.ide.vcs_merge_resolve(&path).unwrap_err().contains("Save"));
    f.ide.save(doc).unwrap();
    // The sides changed since they were shown: stale, and shown again.
    fs::write(f.root.join("depot/.synthetic/token"), "t2").unwrap();
    f.ide.vcs_merge_resolve(&path).unwrap();
    f.settle("the stale answer", |ide| !ide.vcs_merge_busy());
    assert!(f.synthetic.resolved.lock().unwrap().is_empty());
    assert!(matches!(f.ide.vcs_merge(&path), Some(MergeState::Ready(_))));
    // Now it goes through, with the saved result.
    f.ide.vcs_merge_resolve(&path).unwrap();
    f.settle("resolved", |ide| ide.vcs_merge(&path).is_none());
    assert_eq!(
        *f.synthetic.resolved.lock().unwrap(),
        vec![(path.clone(), "a\ntheirs\nc\n".to_owned())]
    );
}

#[test]
fn a_git_merge_conflict_is_resolved_and_disk_changes_are_caught() {
    let mut f = fixture();
    f.ready();
    let path = f.root.join("app/a.txt");
    let app = f.root.join("app");
    let doc = f.ide.open_file(&path).unwrap();
    f.ide.vcs_open_merge(&path).unwrap();
    let v = f.view(&path);
    assert_eq!(v.provider, "git");
    assert_eq!(v.operation.id, "git.merge");
    assert_eq!(v.sides[1].label, "main");
    assert_eq!(v.sides[2].label, "topic");
    assert_eq!(v.sides[1].text.as_deref(), Some("one\nmain\nthree\n"));
    // Git wrote its markers into the file.
    assert_eq!(v.blocks.len(), 1);
    assert!(!v.blocks[0].has_base);
    assert!(
        f.ide
            .vcs_merge_take(&path, 0, Take::Base, v.revision)
            .is_err(),
        "Git's default markers have no base section"
    );
    f.ide
        .vcs_merge_take(&path, 0, Take::Ours, v.revision)
        .unwrap();
    f.ide.save(doc).unwrap();
    // Changed on disk behind the editor's back: refused as stale.
    fs::write(&path, "one\nsomething else\nthree\n").unwrap();
    f.ide.vcs_merge_resolve(&path).unwrap();
    f.settle("the stale answer", |ide| !ide.vcs_merge_busy());
    assert!(
        !Command::new("git")
            .current_dir(&app)
            .args(["ls-files", "-u"])
            .output()
            .unwrap()
            .stdout
            .is_empty()
    );
    fs::write(&path, "one\nmain\nthree\n").unwrap();
    f.settle("the editor and disk agree", |ide| {
        let d = ide.document(doc).unwrap();
        !d.is_dirty() && d.text.text() == "one\nmain\nthree\n"
    });
    f.ide.vcs_merge_resolve(&path).unwrap();
    f.settle("resolved", |ide| ide.vcs_merge(&path).is_none());
    let unmerged = Command::new("git")
        .current_dir(&app)
        .args(["ls-files", "-u"])
        .output()
        .unwrap();
    assert!(unmerged.stdout.is_empty());
    let staged = Command::new("git")
        .current_dir(&app)
        .args(["show", ":a.txt"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&staged.stdout),
        "one\nmain\nthree\n"
    );
    // Opening a merge for a file with no conflict fails plainly.
    f.ide.vcs_open_merge(&path).unwrap();
    f.settle("the answer", |ide| {
        matches!(ide.vcs_merge(&path), Some(MergeState::Failed(_)))
    });
}

/// A file with CRLF endings is saved with them: marking it resolved
/// compares what the save wrote, not the editor's LF text (NF-R24; Windows
/// runners check out with `core.autocrlf=true`).
#[test]
fn a_crlf_file_is_marked_resolved_after_its_save() {
    let mut f = fixture();
    let app = f.root.join("app");
    let path = app.join("crlf.txt");
    assert!(git(&app, &["merge", "--abort"]));
    fs::write(&path, "one\r\ntwo\r\nthree\r\n").unwrap();
    assert!(git(&app, &["add", "."]));
    assert!(git(&app, &["commit", "-qm", "crlf"]));
    assert!(git(&app, &["switch", "-qc", "crlf-topic"]));
    fs::write(&path, "one\r\ntopic\r\nthree\r\n").unwrap();
    assert!(git(&app, &["commit", "-qam", "topic"]));
    assert!(git(&app, &["switch", "-q", "main"]));
    fs::write(&path, "one\r\nmain\r\nthree\r\n").unwrap();
    assert!(git(&app, &["commit", "-qam", "main"]));
    assert!(!git(&app, &["merge", "crlf-topic"]), "the merge conflicts");
    f.ready();
    let doc = f.ide.open_file(&path).unwrap();
    f.ide.vcs_open_merge(&path).unwrap();
    let v = f.view(&path);
    f.ide
        .vcs_merge_take(&path, 0, Take::Ours, v.revision)
        .unwrap();
    f.ide.save(doc).unwrap();
    f.settle("the save", |ide| !ide.document(doc).unwrap().is_dirty());
    assert!(fs::read(&path).unwrap().windows(2).any(|w| w == b"\r\n"));
    f.ide.vcs_merge_resolve(&path).unwrap();
    f.settle("resolved", |ide| ide.vcs_merge(&path).is_none());
    let unmerged = Command::new("git")
        .current_dir(&app)
        .args(["ls-files", "-u"])
        .output()
        .unwrap();
    assert!(unmerged.stdout.is_empty(), "{unmerged:?}");
}
