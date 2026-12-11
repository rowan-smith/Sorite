//! EM-005C: VCS change markers are provider-neutral. A synthetic
//! provider, with Git absent, gets added, modified and deleted markers
//! through the same path as Git; a provider that declares no change
//! actions is offered none; turning version control off drops the
//! markers instead of leaving stale ones.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::invalidations::Invalidation;
use ide_core::text::EditCommand;
use ide_core::vcs::RepoStatus;
use ide_core::{Ide, IdeOptions};
use ide_vcs::diff::{ChangeMarker, Content, Snapshot};
use ide_vcs::model::capabilities;
use ide_vcs::{Capability, Offer, Repository, StatusContext, StatusReport, VcsError, VcsProvider};

/// Folders holding `.depot/`; the base of `x` is `.depot/base/x`. Status
/// and content only: no change actions, no index, no staging.
#[derive(Debug)]
struct Depot;

impl VcsProvider for Depot {
    fn id(&self) -> &str {
        "depot"
    }
    fn label(&self) -> &str {
        "Depot"
    }
    fn offer(&self) -> Offer {
        Offer {
            contract: ide_vcs::CONTRACT_VERSION,
            capabilities: capabilities(&[Capability::Status, Capability::Content]),
            provider_capabilities: Vec::new(),
        }
    }
    fn metadata_names(&self) -> &[&str] {
        &[".depot"]
    }
    fn probe(&self, dir: &Path) -> Vec<Repository> {
        let storage = dir.join(".depot");
        if !storage.is_dir() {
            return Vec::new();
        }
        vec![Repository {
            provider: "depot".into(),
            root: dir.to_path_buf(),
            storage: storage.clone(),
            common_storage: storage,
            working_tree: true,
            initialised: true,
            read_only: false,
            labels: Vec::new(),
            revision: Some("synced".into()),
        }]
    }
    fn status(&self, _: &Repository, _: &StatusContext) -> Result<StatusReport, VcsError> {
        Ok(StatusReport::default())
    }
    fn base_revision(&self, _: &Repository) -> Option<String> {
        Some("synced".into())
    }
    fn revision_label(&self, revision: &str) -> String {
        format!("Depot {revision}")
    }
    fn content(
        &self,
        repo: &Repository,
        path: &Path,
        _: &str,
        _: &StatusContext,
    ) -> Result<Snapshot, VcsError> {
        let rel = path.strip_prefix(&repo.root).unwrap();
        match fs::read_to_string(repo.storage.join("base").join(rel)) {
            Ok(text) => Ok(Snapshot {
                token: format!("synced:{}", text.len()),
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
    fs::create_dir_all(root.join(".depot/base")).unwrap();
    fs::write(root.join(".depot/base/notes.txt"), "a\nb\nc\nd\ne\nf\n").unwrap();
    // b modified, d deleted, g added.
    fs::write(root.join("notes.txt"), "a\nB\nc\ne\nf\ng\n").unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.vcs.debounce = Duration::from_millis(20);
    // Git absent: the session's Git provider points at no program.
    options.git = Some(base.join("no-git-here"));
    options.vcs_providers = vec![Arc::new(Depot)];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.vcs_activate();
    let mut f = Fixture {
        _dir: dir,
        root,
        ide,
    };
    f.settle("discovery", |ide| {
        let repos = ide.vcs_repositories();
        !ide.vcs_discovering()
            && repos.len() == 1
            && matches!(repos[0].status, RepoStatus::Ready(_))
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
}

fn markers(ide: &mut Ide, doc: ide_core::documents::DocumentId) -> Vec<(ChangeMarker, usize)> {
    ide.vcs_document_changes(doc)
        .map(|c| c.hunks.iter().map(|h| (h.marker(), h.new_start)).collect())
        .unwrap_or_default()
}

#[test]
fn markers_come_from_any_provider_without_git() {
    let mut f = fixture();
    assert_eq!(f.ide.vcs_repositories()[0].provider, "depot");
    let doc = f.ide.open_file(&f.root.join("notes.txt")).unwrap();
    f.settle("markers", |ide| ide.vcs_document_changes(doc).is_some());
    assert_eq!(
        markers(&mut f.ide, doc),
        [
            (ChangeMarker::Modified, 1),
            (ChangeMarker::Deleted, 3),
            (ChangeMarker::Added, 5)
        ]
    );
    let changes = f.ide.vcs_document_changes(doc).unwrap();
    assert_eq!(
        changes.base_label, "Depot synced",
        "the provider's baseline"
    );
    // Unsaved edits move the markers.
    f.ide.edit(doc, EditCommand::Type("top\n".into()));
    f.settle("markers after typing", |ide| {
        ide.vcs_document_changes(doc)
            .is_some_and(|c| c.hunks.first().is_some_and(|h| h.new_start == 0))
    });
    assert_eq!(markers(&mut f.ide, doc)[0], (ChangeMarker::Added, 0));
}

#[test]
fn a_provider_without_change_actions_is_offered_none() {
    let mut f = fixture();
    let path = f.root.join("notes.txt");
    let offer = f.ide.vcs_file_offer(&path).unwrap();
    assert_eq!(offer.provider, "depot");
    assert!(offer.actions.is_empty(), "no stage, revert or other action");
    for action in ["git.stage", "revert"] {
        assert!(
            f.ide
                .vcs_apply_change(&path, action, None, None)
                .unwrap_err()
                .contains("no action"),
            "{action}"
        );
    }
    let depot = f
        .ide
        .vcs_providers()
        .into_iter()
        .find(|p| p.id == "depot")
        .unwrap();
    assert!(depot.provider_capabilities.is_empty());
}

#[test]
fn turning_version_control_off_drops_the_markers() {
    let mut f = fixture();
    let doc = f.ide.open_file(&f.root.join("notes.txt")).unwrap();
    f.settle("markers", |ide| ide.vcs_document_changes(doc).is_some());
    f.ide.take_invalidations();
    f.ide.vcs_deactivate();
    assert!(f.ide.take_invalidations().contains(&Invalidation::Vcs));
    assert!(!f.ide.vcs_active());
    assert!(f.ide.vcs_repositories().is_empty());
    // Asking again starts version control over: never the old markers.
    assert_eq!(f.ide.vcs_document_changes(doc), None);
    f.settle("markers again", |ide| {
        ide.vcs_document_changes(doc).is_some()
    });
    assert_eq!(markers(&mut f.ide, doc).len(), 3);
}
