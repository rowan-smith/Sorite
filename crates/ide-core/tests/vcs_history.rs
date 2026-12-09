//! Phase 3 task 009: history and annotations in the core. A synthetic
//! provider with linear history shows revisions and annotations through
//! the shared views, without a graph; Git history pages through a merge
//! graph and answers per repository in a mixed workspace; a document's
//! annotation tells unsaved from uncommitted lines and follows edits;
//! revision changes open in the shared diff view; an older revision is
//! annotated with its own text.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::text::{EditCommand, Selection};
use ide_core::vcs::RepoStatus;
use ide_core::vcs::diff::ComparisonState;
use ide_core::vcs::history::{AnnotationState, DetailState, LineOrigin, RevisionAnnotationState};
use ide_core::watch::WatchLimits;
use ide_core::{Ide, IdeOptions};
use ide_vcs::diff::{Content, Snapshot};
use ide_vcs::model::capabilities;
use ide_vcs::{
    AnnotateTarget, AnnotatedRevision, Annotation, Capability, Change, HistoryFilter, HistoryPage,
    HistoryQuery, Offer, Repository, RevisionChange, RevisionDetail, RevisionInfo, StatusContext,
    StatusReport, VcsError, VcsProvider,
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
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .expect("these tests need git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn commit(dir: &Path, file: &str, text: &str, message: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// Linear history of three changes (`c3` newest); every file's lines are
/// attributed to `c1` except the last, which is `c3`'s.
#[derive(Debug)]
struct Synthetic;

fn change(n: usize) -> RevisionInfo {
    RevisionInfo {
        id: format!("c{n}"),
        short_id: format!("c{n}"),
        parents: if n > 1 {
            vec![format!("c{}", n - 1)]
        } else {
            Vec::new()
        },
        author: "s".into(),
        email: String::new(),
        time: n as i64,
        subject: format!("change {n}"),
        refs: Vec::new(),
        path: None,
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
            contract_version: ide_vcs::CONTRACT_VERSION,
            capabilities: capabilities(&[
                Capability::Status,
                Capability::Content,
                Capability::History,
                Capability::Annotation,
            ]),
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
            revision: Some("change 3".into()),
        }]
    }
    fn status(&self, repo: &Repository, _: &StatusContext) -> Result<StatusReport, VcsError> {
        Ok(StatusReport {
            revision: repo.revision.clone(),
            ..StatusReport::default()
        })
    }
    fn content(
        &self,
        _: &Repository,
        path: &Path,
        revision: &str,
        _: &StatusContext,
    ) -> Result<Snapshot, VcsError> {
        let text = fs::read_to_string(path).unwrap_or_default();
        Ok(Snapshot {
            content: Content::Text(format!("{revision}:{text}")),
            token: revision.into(),
        })
    }
    fn history(
        &self,
        _: &Repository,
        query: &HistoryQuery,
        _: &StatusContext,
    ) -> Result<HistoryPage, VcsError> {
        // Two per page at most, newest first.
        let start: usize = query.cursor.as_deref().map_or(3, |c| c.parse().unwrap());
        let end = start.saturating_sub(query.limit.min(2));
        let revisions = ((end + 1)..=start).rev().map(change).collect();
        Ok(HistoryPage {
            revisions,
            graph: None,
            next: (end > 0).then(|| end.to_string()),
        })
    }
    fn revision(
        &self,
        repo: &Repository,
        id: &str,
        _: &StatusContext,
    ) -> Result<RevisionDetail, VcsError> {
        let n: usize = id[1..]
            .parse()
            .map_err(|_| VcsError::Refused("no".into()))?;
        Ok(RevisionDetail {
            info: change(n),
            committer: "s".into(),
            commit_time: n as i64,
            message: format!("change {n}\n\nbody"),
            message_truncated: false,
            compared_with: if n > 1 {
                format!("c{}", n - 1)
            } else {
                ide_vcs::history::EMPTY_REVISION.into()
            },
            changes: vec![RevisionChange {
                path: repo.root.join("f.txt"),
                old_path: None,
                change: Change::Modified,
            }],
            changes_truncated: false,
        })
    }
    fn annotate(
        &self,
        repo: &Repository,
        _path: &Path,
        target: &AnnotateTarget,
        _: &StatusContext,
    ) -> Result<Annotation, VcsError> {
        let text = match target {
            AnnotateTarget::Working(Some(t)) => t.clone(),
            _ => "a\nb\n".into(),
        };
        let n = text.lines().count();
        let rev = |n: usize| AnnotatedRevision {
            id: format!("c{n}"),
            short_id: format!("c{n}"),
            author: "s".into(),
            time: n as i64,
            subject: format!("change {n}"),
            path: repo.root.join("f.txt"),
            previous: None,
        };
        Ok(Annotation {
            lines: (0..n).map(|i| Some(u32::from(i + 1 == n))).collect(),
            revisions: vec![rev(1), rev(3)],
        })
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    commit(dir, "a.txt", "one\ntwo\n", "init");
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    repo(&root.join("app"));
    repo(&root.join("lib"));
    fs::create_dir_all(root.join("depot/.synthetic")).unwrap();
    fs::write(root.join("depot/f.txt"), "a\nb\n").unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.watch = WatchLimits {
        debounce: Duration::from_millis(20),
        poll_interval: Duration::from_millis(100),
        ..WatchLimits::default()
    };
    options.vcs.debounce = Duration::from_millis(20);
    options.vcs_providers = vec![Arc::new(Synthetic)];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

impl Fixture {
    fn settle(&mut self, what: &str, mut done: impl FnMut(&Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            if done(&self.ide) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn ready(&mut self) {
        self.ide.vcs_activate();
        self.settle("every status", |ide| {
            let repos = ide.vcs_repositories();
            !ide.vcs_discovering()
                && repos.len() == 3
                && repos
                    .iter()
                    .all(|r| !r.refreshing && !matches!(r.status, RepoStatus::Loading))
        });
    }

    fn loaded(&mut self, id: u64) {
        self.settle("a history page", |ide| {
            ide.vcs_history(id).is_some_and(|v| !v.loading)
        });
    }

    fn detail(&mut self, root: &Path, rev: &str) -> RevisionDetail {
        self.ide.vcs_request_revision(root, rev).unwrap();
        self.settle("revision details", |ide| {
            !matches!(
                ide.vcs_revision_detail(root, rev),
                Some(DetailState::Loading)
            )
        });
        match self.ide.vcs_revision_detail(root, rev) {
            Some(DetailState::Ready(d)) => (**d).clone(),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_synthetic_provider_shows_linear_history_and_annotations_without_a_graph() {
    let mut f = fixture();
    f.ready();
    let depot = f.root.join("depot");
    let id = f.ide.vcs_open_history(&depot, true).unwrap();
    f.loaded(id);
    // Pages until the provider says there are no more.
    while f.ide.vcs_history(id).unwrap().more {
        f.ide.vcs_history_more(id);
        f.loaded(id);
    }
    let view = f.ide.vcs_history(id).unwrap();
    let ids: Vec<&str> = view.revisions.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["c3", "c2", "c1"]);
    assert!(view.graph.is_none() && view.error.is_none());

    let detail = f.detail(&depot, "c1");
    assert_eq!(detail.compared_with, ide_vcs::history::EMPTY_REVISION);
    // The change opens in the shared diff view; before the first revision
    // the file is empty.
    let cmp = f.ide.vcs_compare_revision_change(&depot, "c1", 0).unwrap();
    f.settle("the comparison", |ide| {
        !matches!(ide.vcs_comparison(cmp), Some(ComparisonState::Loading))
    });
    match f.ide.vcs_comparison(cmp) {
        Some(ComparisonState::Ready(v)) => {
            assert_eq!(v.left.content, Content::Missing);
            assert_eq!(v.right.content, Content::Text("c1:a\nb\n".into()));
        }
        other => panic!("{other:?}"),
    }

    // Annotation through the shared path.
    let doc = f.ide.open_file(&depot.join("f.txt")).unwrap();
    f.ide.vcs_set_annotate(doc, true).unwrap();
    f.settle("the annotation", |ide| {
        matches!(
            ide.vcs_document_annotation(doc),
            Some(AnnotationState::Ready(_))
        )
    });
    let Some(AnnotationState::Ready(a)) = f.ide.vcs_document_annotation(doc) else {
        unreachable!()
    };
    assert_eq!(a.lines, [LineOrigin::Revision(0), LineOrigin::Revision(1)]);
    assert_eq!(a.revisions[1].subject, "change 3");
}

#[test]
fn git_history_pages_a_merge_graph_and_answers_per_repository() {
    let mut f = fixture();
    let app = f.root.join("app");
    let lib = f.root.join("lib");
    git(&app, &["switch", "-q", "-c", "topic"]);
    commit(&app, "t.txt", "t\n", "topic work");
    git(&app, &["switch", "-q", "main"]);
    commit(&app, "a.txt", "one\ntwo\nthree\n", "main work");
    git(
        &app,
        &["merge", "-q", "--no-ff", "-m", "merge topic", "topic"],
    );
    for i in 0..150 {
        commit(&lib, "l.txt", &format!("{i}\n"), &format!("lib {i}"));
    }
    f.ready();

    let id = f.ide.vcs_open_history(&app, true).unwrap();
    f.loaded(id);
    let view = f.ide.vcs_history(id).unwrap().clone();
    assert_eq!(view.revisions[0].subject, "merge topic");
    assert_eq!(view.revisions.len(), 4);
    assert!(!view.more);
    let graph = view.graph.expect("Git draws a graph");
    assert_eq!(graph[0].down.len(), 2);
    assert!(!view.revisions.iter().any(|r| r.subject.starts_with("lib")));

    // Another repository: its own history, a page at a time.
    let lib_view = f.ide.vcs_open_history(&lib, true).unwrap();
    f.loaded(lib_view);
    let v = f.ide.vcs_history(lib_view).unwrap();
    assert_eq!(v.revisions.len(), ide_core::vcs::history::PAGE);
    assert!(v.more && v.revisions[0].subject == "lib 149");
    f.ide.vcs_history_more(lib_view);
    f.loaded(lib_view);
    let v = f.ide.vcs_history(lib_view).unwrap();
    assert_eq!(v.revisions.len(), 151);
    assert!(!v.more);
    assert_eq!(v.graph.as_ref().map(Vec::len), Some(151));

    // A filter starts again from the newest revision.
    f.ide
        .vcs_history_filter(
            lib_view,
            HistoryFilter {
                text: "lib 14".into(),
                ..HistoryFilter::default()
            },
        )
        .unwrap();
    f.loaded(lib_view);
    let v = f.ide.vcs_history(lib_view).unwrap();
    // lib 14 and lib 140..149.
    assert_eq!(v.revisions.len(), 11);
    assert!(v.graph.is_none());

    // A file's history and a merge's details.
    let file = f.ide.vcs_open_history(&app.join("t.txt"), false).unwrap();
    f.loaded(file);
    let fv = f.ide.vcs_history(file).unwrap();
    assert_eq!(fv.revisions.len(), 1);
    assert_eq!(fv.revisions[0].subject, "topic work");
    let merge = view.revisions[0].id.clone();
    let detail = f.detail(&app, &merge);
    assert_eq!(detail.changes[0].path, app.join("t.txt"));
    // At most four views stay open.
    for _ in 0..4 {
        f.ide.vcs_open_history(&lib, true).unwrap();
    }
    assert!(f.ide.vcs_history(id).is_none(), "the oldest view closed");
    assert!(
        f.ide
            .vcs_open_history(&f.root.join("nowhere"), true)
            .is_err()
    );
}

#[test]
fn annotations_mark_unsaved_and_uncommitted_lines_and_follow_edits() {
    let mut f = fixture();
    let app = f.root.join("app");
    commit(&app, "a.txt", "one\ntwo\nthree\n", "add three");
    // Saved but not committed.
    fs::write(app.join("a.txt"), "one\ntwo\nthree\nfour\n").unwrap();
    f.ready();
    let doc = f.ide.open_file(&app.join("a.txt")).unwrap();
    f.ide.vcs_set_annotate(doc, true).unwrap();
    let ready = |ide: &Ide, n: usize| match ide.vcs_document_annotation(doc) {
        Some(AnnotationState::Ready(a)) => a.lines.len() == n,
        _ => false,
    };
    f.settle("the annotation", |ide| ready(ide, 4));
    let lines = |ide: &Ide| match ide.vcs_document_annotation(doc) {
        Some(AnnotationState::Ready(a)) => (
            a.lines.clone(),
            a.revisions
                .iter()
                .map(|r| r.subject.clone())
                .collect::<Vec<_>>(),
        ),
        other => panic!("{other:?}"),
    };
    let (marks, subjects) = lines(&f.ide);
    let subject = |m: &LineOrigin| match m {
        LineOrigin::Revision(i) => subjects[*i as usize].clone(),
        other => format!("{other:?}"),
    };
    assert_eq!(
        marks.iter().map(subject).collect::<Vec<_>>(),
        ["init", "init", "add three", "Uncommitted"]
    );
    // An unsaved edit: the new line is unsaved; the annotation follows.
    f.ide.set_selection(doc, Selection::caret(0));
    f.ide.edit(doc, EditCommand::Type("zero\n".into()));
    f.settle("the annotation after the edit", |ide| ready(ide, 5));
    let (marks, _) = lines(&f.ide);
    assert_eq!(marks[0], LineOrigin::Unsaved);
    assert_eq!(marks[4], LineOrigin::Uncommitted);
    assert!(matches!(marks[1], LineOrigin::Revision(_)));

    // An older revision, with its own text.
    let first = git(&app, &["rev-parse", "HEAD~1"]);
    let id = f
        .ide
        .vcs_annotate_revision(&app.join("a.txt"), &first)
        .unwrap();
    f.settle("the revision annotation", |ide| {
        !matches!(
            ide.vcs_revision_annotation(id),
            Some(RevisionAnnotationState::Loading)
        )
    });
    match f.ide.vcs_revision_annotation(id) {
        Some(RevisionAnnotationState::Ready(r)) => {
            assert_eq!(r.text, "one\ntwo\n");
            assert_eq!(r.annotation.lines.len(), 2);
            assert_eq!(r.annotation.revisions[0].id, first);
        }
        other => panic!("{other:?}"),
    }
    // Turning it off cancels and forgets; closing the document does too.
    f.ide.vcs_set_annotate(doc, false).unwrap();
    assert!(f.ide.vcs_document_annotation(doc).is_none());
    f.ide.vcs_set_annotate(doc, true).unwrap();
    f.ide.close_document(doc, true).unwrap();
    f.settle("the annotation dropped", |ide| {
        ide.vcs_document_annotation(doc).is_none() && ide.vcs_history_running() == 0
    });
}
