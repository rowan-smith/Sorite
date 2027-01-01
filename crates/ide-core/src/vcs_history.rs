//! History and annotation for every provider (`sorite.vcs.history`).
//!
//! History views read a page at a time on a background thread and keep at
//! most [`MAX_LOADED`] revisions; asking for more reads the next page with
//! the provider's cursor (which also carries graph lanes, for providers
//! that draw one). Revision details are cached in a small LRU.
//!
//! Annotations are computed only for documents someone asked to annotate,
//! with the editor's text in place of the file, so lines are marked as
//! *unsaved* (the buffer differs from disk there) or *uncommitted* (saved
//! but in no revision yet). They are recomputed after edits stop and when
//! the repository changes, cancelled when no longer wanted, and bounded.
//! The provider is asked about the file on disk, once until the file or
//! the repository changes; an edit only compares the editor's text with it.
//!
//! An annotation is wanted for its column, or for the last change of the
//! caret's line ([`Ide::follow_last_change`]), or both.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ide_vcs::diff::{self, Content, DiffLimits};
use ide_vcs::history::MAX_PAGE;
use ide_vcs::{
    AnnotateTarget, AnnotatedRevision, Annotation, Cancel, Capability, GraphRow, HistoryFilter,
    HistoryPage, HistoryQuery, HistoryScope, RevisionChange, RevisionDetail, RevisionInfo,
    VcsError,
};

use super::super::Ide;
use super::RepoKey;
use crate::documents::DocumentId;

/// History views open at once; the oldest is closed.
pub const MAX_HISTORY_VIEWS: usize = 4;
/// Revisions one view keeps; narrow the filter to see older ones.
pub const MAX_LOADED: usize = 5_000;
/// Revisions read per page.
pub const PAGE: usize = 100;
/// Revision details cached.
pub const MAX_DETAILS: usize = 32;
/// Documents annotated at once; the oldest stops.
pub const MAX_ANNOTATIONS: usize = 8;
/// Revision annotations (of a file at an older revision) kept.
pub const MAX_REVISION_ANNOTATIONS: usize = 4;
/// Quiet time after an edit before a document is annotated again.
const ANNOTATE_DEBOUNCE: Duration = Duration::from_millis(400);

/// One history view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryView {
    pub id: u64,
    /// Bumped when the list starts again (a new filter): what was read
    /// before is gone.
    pub generation: u64,
    pub provider: String,
    pub repo_root: PathBuf,
    pub scope: HistoryScope,
    pub filter: HistoryFilter,
    pub revisions: Vec<RevisionInfo>,
    /// Lanes per revision while the provider draws a graph for this view.
    pub graph: Option<Vec<GraphRow>>,
    pub loading: bool,
    /// The provider has older revisions.
    pub more: bool,
    /// [`MAX_LOADED`] reached: nothing older is read.
    pub capped: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailState {
    Loading,
    Ready(Box<RevisionDetail>),
    Failed(String),
}

/// How a line of an annotated document stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineOrigin {
    /// Index into [`DocumentAnnotation::revisions`].
    Revision(u32),
    /// Saved, but in no revision yet.
    Uncommitted,
    /// The editor's text differs from the file on disk here.
    Unsaved,
}

/// The annotation of an open document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentAnnotation {
    /// The buffer revision it is for.
    pub revision: u64,
    pub provider: String,
    pub repo_root: PathBuf,
    pub lines: Vec<LineOrigin>,
    pub revisions: Vec<AnnotatedRevision>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnnotationState {
    Loading,
    Ready(Box<DocumentAnnotation>),
    Failed(String),
}

/// A file as it was in a revision, with its annotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionAnnotation {
    pub path: PathBuf,
    pub revision: String,
    pub text: String,
    pub annotation: Annotation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevisionAnnotationState {
    Loading,
    Ready(Box<RevisionAnnotation>),
    Failed(String),
}

struct ViewEntry {
    view: HistoryView,
    key: RepoKey,
    cursor: Option<String>,
    /// Bumped when the filter changes; late pages are dropped.
    request: u64,
    cancel: Option<Cancel>,
}

/// What the provider said about the file on disk.
#[derive(Clone)]
struct Saved {
    key: RepoKey,
    /// The repository's epoch, and the text on disk.
    epoch: u64,
    text: u64,
    annotation: Arc<Annotation>,
}

struct AnnotationEntry {
    /// Shown as a column beside the document.
    column: bool,
    /// Asked for the last change of the caret's line.
    lens: bool,
    saved: Option<Saved>,
    key: Option<RepoKey>,
    state: Option<AnnotationState>,
    /// Buffer revision and repository epoch of the last start.
    started: Option<(u64, u64)>,
    running: Option<Cancel>,
    /// The buffer first seen differing from the last start.
    pending_since: Option<Instant>,
}

enum Message {
    Page {
        view: u64,
        request: u64,
        result: Result<HistoryPage, VcsError>,
    },
    Detail {
        key: (PathBuf, String),
        result: Result<Box<RevisionDetail>, VcsError>,
    },
    Annotated {
        doc: DocumentId,
        started: (u64, u64),
        result: Result<(DocumentAnnotation, Option<Saved>), VcsError>,
    },
    RevisionAnnotated {
        id: u64,
        result: Result<RevisionAnnotation, VcsError>,
    },
}

pub(crate) struct HistoryState {
    next_id: u64,
    views: BTreeMap<u64, ViewEntry>,
    details: HashMap<(PathBuf, String), DetailState>,
    detail_order: VecDeque<(PathBuf, String)>,
    annotations: BTreeMap<DocumentId, AnnotationEntry>,
    annotation_order: VecDeque<DocumentId>,
    /// The document whose caret line is followed. Others that were keep
    /// what they have and are not brought up to date.
    followed: Option<DocumentId>,
    revision_annotations: BTreeMap<u64, (RevisionAnnotationState, Cancel)>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    changed_views: Vec<u64>,
    changed_annotations: Vec<DocumentId>,
    changed_revision_annotations: Vec<u64>,
    changed_details: bool,
}

impl Default for HistoryState {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            next_id: 1,
            views: BTreeMap::new(),
            details: HashMap::new(),
            detail_order: VecDeque::new(),
            annotations: BTreeMap::new(),
            annotation_order: VecDeque::new(),
            followed: None,
            revision_annotations: BTreeMap::new(),
            tx,
            rx,
            changed_views: Vec::new(),
            changed_annotations: Vec::new(),
            changed_revision_annotations: Vec::new(),
            changed_details: false,
        }
    }
}

impl HistoryState {
    pub(super) fn clear(&mut self) {
        for v in self.views.values() {
            if let Some(c) = &v.cancel {
                c.cancel();
            }
        }
        self.views.clear();
        for a in self.annotations.values() {
            if let Some(c) = &a.running {
                c.cancel();
            }
        }
        self.annotations.clear();
        self.annotation_order.clear();
        self.followed = None;
        for (_, c) in self.revision_annotations.values() {
            c.cancel();
        }
        self.revision_annotations.clear();
        self.details.clear();
        self.detail_order.clear();
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        self.annotations
            .values()
            .filter_map(|a| a.pending_since.map(|t| t + ANNOTATE_DEBOUNCE))
            .min()
    }

    /// Requests running (tests and diagnostics).
    pub(super) fn running(&self) -> usize {
        self.views.values().filter(|v| v.cancel.is_some()).count()
            + self
                .annotations
                .values()
                .filter(|a| a.running.is_some())
                .count()
    }
}

/// Lines of `text` as the editor counts them for annotation (a final line
/// break ends the last line rather than starting another).
fn line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.lines().count()
    }
}

/// Where each line of `buffer` is from, when `annotation` is that of
/// `disk`: unsaved where the buffer differs from the file, uncommitted
/// where the provider could not attribute the line on disk.
fn origins(
    annotation: &Annotation,
    disk: Option<&str>,
    buffer: &str,
    cancel: &Cancel,
) -> Result<Vec<LineOrigin>, VcsError> {
    let count = line_count(buffer);
    let Some(disk) = disk else {
        return Ok(vec![LineOrigin::Unsaved; count]);
    };
    let on_disk = |line: usize| match annotation.lines.get(line).copied().flatten() {
        Some(r) => LineOrigin::Revision(r),
        None => LineOrigin::Uncommitted,
    };
    if disk == buffer {
        return Ok((0..count).map(on_disk).collect());
    }
    let mut lines = Vec::with_capacity(count);
    let mut old = 0;
    for h in diff::diff_texts(disk, buffer, DiffLimits::default(), cancel)?.hunks {
        lines.extend((old..h.old_start).map(on_disk));
        lines.extend((0..h.new_len).map(|_| LineOrigin::Unsaved));
        old = h.old_end();
    }
    let rest = count.saturating_sub(lines.len());
    lines.extend((old..old + rest).map(on_disk));
    lines.truncate(count);
    Ok(lines)
}

/// A new entry; nothing runs before `pending_since` and the debounce.
fn annotation_entry(column: bool, pending_since: Instant) -> AnnotationEntry {
    AnnotationEntry {
        column,
        lens: !column,
        saved: None,
        key: None,
        state: Some(AnnotationState::Loading),
        started: None,
        running: None,
        pending_since: Some(pending_since),
    }
}

impl HistoryState {
    /// Add an entry; the oldest over the limit goes.
    fn add_annotation(&mut self, doc: DocumentId, entry: AnnotationEntry) {
        while self.annotation_order.len() >= MAX_ANNOTATIONS {
            let Some(old) = self.annotation_order.pop_front() else {
                break;
            };
            self.drop_annotation(old);
        }
        self.annotations.insert(doc, entry);
        self.annotation_order.push_back(doc);
        self.changed_annotations.push(doc);
    }

    fn drop_annotation(&mut self, doc: DocumentId) {
        if let Some(a) = self.annotations.remove(&doc)
            && let Some(c) = a.running
        {
            c.cancel();
        }
        self.annotation_order.retain(|d| *d != doc);
        self.changed_annotations.push(doc);
    }
}

impl Ide {
    fn history_owner(
        &self,
        path: &Path,
    ) -> Result<
        (
            ide_vcs::Repository,
            std::sync::Arc<dyn ide_vcs::VcsProvider>,
        ),
        String,
    > {
        self.vcs
            .owner_with(path, Capability::History)
            .ok_or_else(|| "no repository here offers history".to_owned())
    }

    /// Open a history view: of the repository at `repo_root` when `path`
    /// is that root, otherwise of a file or folder in it.
    pub fn vcs_open_history(&mut self, path: &Path, is_dir: bool) -> Result<u64, String> {
        self.vcs_activate();
        let known_root = self
            .vcs
            .registry
            .repositories()
            .iter()
            .any(|r| r.root == path);
        if self.owner_root(path).is_none() && !known_root {
            return Err(format!("{} is not in an open folder", path.display()));
        }
        let (repo, _) = self.history_owner(path)?;
        let scope = if path == repo.root {
            HistoryScope::Repository
        } else {
            HistoryScope::Path {
                path: path.to_path_buf(),
                is_dir,
            }
        };
        Ok(self.open_history_view(repo, scope))
    }

    /// Open a history view of lines `start..=end` (one-based) of a file,
    /// named `name` (P4-032: a symbol's history), if its provider offers
    /// line-range history.
    pub fn vcs_open_line_history(
        &mut self,
        path: &Path,
        start: u32,
        end: u32,
        name: &str,
    ) -> Result<u64, String> {
        self.vcs_activate();
        if self.owner_root(path).is_none() {
            return Err(format!("{} is not in an open folder", path.display()));
        }
        if start == 0 || end < start || end - start >= ide_vcs::history::MAX_HISTORY_LINES {
            return Err("the line range is not valid".into());
        }
        let (repo, provider) = self.history_owner(path)?;
        if !provider.offer().has(Capability::LineHistory) {
            return Err(format!(
                "{} offers no history of lines; Show History lists the whole file",
                repo.provider
            ));
        }
        let scope = HistoryScope::Lines {
            path: path.to_path_buf(),
            start,
            end,
            name: ide_hosting::cut(name, 200),
        };
        Ok(self.open_history_view(repo, scope))
    }

    fn open_history_view(&mut self, repo: ide_vcs::Repository, scope: HistoryScope) -> u64 {
        let h = &mut self.vcs.history;
        while h.views.len() >= MAX_HISTORY_VIEWS {
            let oldest = *h.views.keys().next().expect("not empty");
            if let Some(v) = h.views.remove(&oldest)
                && let Some(c) = v.cancel
            {
                c.cancel();
            }
        }
        let id = h.next_id;
        h.next_id += 1;
        h.views.insert(
            id,
            ViewEntry {
                view: HistoryView {
                    id,
                    generation: 0,
                    provider: repo.provider.clone(),
                    repo_root: repo.root.clone(),
                    scope,
                    filter: HistoryFilter::default(),
                    revisions: Vec::new(),
                    graph: None,
                    loading: false,
                    more: true,
                    capped: false,
                    error: None,
                },
                key: (repo.provider.clone(), repo.root.clone()),
                cursor: None,
                request: 0,
                cancel: None,
            },
        );
        self.vcs_history_more(id);
        id
    }

    pub fn vcs_history(&self, id: u64) -> Option<&HistoryView> {
        self.vcs.history.views.get(&id).map(|v| &v.view)
    }

    pub fn vcs_close_history(&mut self, id: u64) {
        if let Some(v) = self.vcs.history.views.remove(&id)
            && let Some(c) = v.cancel
        {
            c.cancel();
        }
    }

    /// Filter a view again from the newest revision.
    pub fn vcs_history_filter(&mut self, id: u64, filter: HistoryFilter) -> Result<(), String> {
        filter.check().map_err(|e| e.to_string())?;
        let Some(v) = self.vcs.history.views.get_mut(&id) else {
            return Err("the history view is closed".into());
        };
        if let Some(c) = v.cancel.take() {
            c.cancel();
        }
        v.request += 1;
        v.view.generation += 1;
        v.cursor = None;
        v.view.filter = filter;
        v.view.revisions.clear();
        v.view.graph = None;
        v.view.more = true;
        v.view.capped = false;
        v.view.error = None;
        v.view.loading = false;
        self.vcs.history.changed_views.push(id);
        self.vcs_history_more(id);
        Ok(())
    }

    /// Read the next page of a view, unless one is being read, there is
    /// none, or the view holds [`MAX_LOADED`] revisions.
    pub fn vcs_history_more(&mut self, id: u64) {
        let Some(v) = self.vcs.history.views.get(&id) else {
            return;
        };
        if v.view.loading || !v.view.more || v.view.capped {
            return;
        }
        let owner = self
            .vcs
            .registry
            .repository(&v.key.0, &v.key.1)
            .cloned()
            .and_then(|repo| {
                let p = self.vcs.registry.provider(&repo.provider)?.clone();
                p.offer().has(Capability::History).then_some((repo, p))
            });
        let workspace = self.vcs_workspace_of(&v.key.1);
        let v = self.vcs.history.views.get_mut(&id).expect("exists");
        let Some((repo, provider)) = owner else {
            v.view.error = Some("the repository is no longer open".into());
            v.view.more = false;
            self.vcs.history.changed_views.push(id);
            return;
        };
        let cancel = Cancel::new();
        v.cancel = Some(cancel.clone());
        v.view.loading = true;
        let query = HistoryQuery {
            scope: v.view.scope.clone(),
            filter: v.view.filter.clone(),
            cursor: v.cursor.clone(),
            limit: PAGE.min(MAX_PAGE).min(MAX_LOADED - v.view.revisions.len()),
        };
        let request = v.request;
        let ctx = self.vcs.context(workspace, cancel);
        let tx = self.vcs.history.tx.clone();
        let waker = self.vcs.waker.clone();
        self.vcs.history.changed_views.push(id);
        let spawned = self.vcs.pool.spawn(crate::pool::Lane::VcsRead, move || {
            let result = provider.history(&repo, &query, &ctx);
            let _ = tx.send(Message::Page {
                view: id,
                request,
                result,
            });
            waker();
        });
        if let Err(e) = spawned {
            let v = self.vcs.history.views.get_mut(&id).expect("exists");
            v.cancel = None;
            v.view.loading = false;
            v.view.error = Some(e.to_string());
        }
    }

    /// Ask for a revision's details; they arrive through
    /// [`Ide::vcs_revision_detail`].
    pub fn vcs_request_revision(&mut self, repo_root: &Path, revision: &str) -> Result<(), String> {
        let (repo, provider) = self.history_owner(repo_root)?;
        if repo.root != repo_root {
            return Err("not a repository root".into());
        }
        let key = (repo.root.clone(), revision.to_owned());
        let h = &mut self.vcs.history;
        if matches!(
            h.details.get(&key),
            Some(DetailState::Ready(_) | DetailState::Loading)
        ) {
            h.detail_order.retain(|k| k != &key);
            h.detail_order.push_back(key);
            return Ok(());
        }
        while h.detail_order.len() >= MAX_DETAILS {
            if let Some(old) = h.detail_order.pop_front() {
                h.details.remove(&old);
            }
        }
        h.details.insert(key.clone(), DetailState::Loading);
        h.detail_order.push_back(key.clone());
        let ctx = self
            .vcs
            .context(self.vcs_workspace_of(&repo.root), Cancel::new());
        let tx = self.vcs.history.tx.clone();
        let waker = self.vcs.waker.clone();
        self.vcs
            .pool
            .spawn(crate::pool::Lane::VcsRead, move || {
                let result = provider.revision(&repo, &key.1, &ctx).map(Box::new);
                let _ = tx.send(Message::Detail { key, result });
                waker();
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn vcs_revision_detail(&self, repo_root: &Path, revision: &str) -> Option<&DetailState> {
        self.vcs
            .history
            .details
            .get(&(repo_root.to_path_buf(), revision.to_owned()))
    }

    /// Compare the `index`th changed file of a revision (whose details
    /// were read) with the revision it was compared with, in the shared
    /// diff view.
    pub fn vcs_compare_revision_change(
        &mut self,
        repo_root: &Path,
        revision: &str,
        index: usize,
    ) -> Result<u64, String> {
        let Some(DetailState::Ready(detail)) = self.vcs_revision_detail(repo_root, revision) else {
            return Err("read the revision first".into());
        };
        let change: RevisionChange = detail
            .changes
            .get(index)
            .cloned()
            .ok_or_else(|| "no such change".to_owned())?;
        let (right, left) = (detail.info.id.clone(), detail.compared_with.clone());
        self.vcs_compare_named(
            &change.path,
            change.old_path,
            crate::vcs::diff::DiffSide::Revision(left),
            crate::vcs::diff::DiffSide::Revision(right),
        )
    }

    /// Compare a file at a revision with the editor's text (or the file
    /// on disk when it is not open).
    pub fn vcs_compare_with_current(&mut self, path: &Path, revision: &str) -> Result<u64, String> {
        let right = if self.document_for_path_exists(path) {
            crate::vcs::diff::DiffSide::Buffer
        } else {
            crate::vcs::diff::DiffSide::Disk
        };
        self.vcs_compare(
            path,
            crate::vcs::diff::DiffSide::Revision(revision.to_owned()),
            right,
        )
    }

    fn document_for_path_exists(&self, path: &Path) -> bool {
        self.documents
            .values()
            .any(|d| !d.untitled && d.path == path)
    }

    /// Annotate an open document (or stop). Results arrive through
    /// [`Ide::vcs_document_annotation`].
    pub fn vcs_set_annotate(&mut self, doc: DocumentId, on: bool) -> Result<(), String> {
        self.vcs_activate();
        let h = &mut self.vcs.history;
        if !on {
            match h.annotations.get_mut(&doc) {
                Some(a) if a.lens => a.column = false,
                _ => h.drop_annotation(doc),
            }
            h.changed_annotations.push(doc);
            return Ok(());
        }
        let Some(document) = self.documents.get(&doc) else {
            return Err("the document is closed".into());
        };
        if document.untitled {
            return Err("save the file first".into());
        }
        if let Some(a) = h.annotations.get_mut(&doc) {
            a.column = true;
            h.changed_annotations.push(doc);
        } else {
            let at_once = Instant::now() - ANNOTATE_DEBOUNCE;
            h.add_annotation(doc, annotation_entry(true, at_once));
        }
        (self.vcs.waker)();
        Ok(())
    }

    /// The annotation shown beside `doc`, if it was asked for.
    pub fn vcs_document_annotation(&self, doc: DocumentId) -> Option<&AnnotationState> {
        let a = self.vcs.history.annotations.get(&doc)?;
        a.state.as_ref().filter(|_| a.column)
    }

    /// As a frontend that shows `doc` with the focus: learn who changed its
    /// lines last, once it has stayed there for a moment. Does nothing while
    /// no extension shows it ([`LineProvider::reads_changes`]).
    ///
    /// [`LineProvider::reads_changes`]: ide_contracts::decorations::LineProvider::reads_changes
    pub fn follow_last_change(&mut self, doc: DocumentId) {
        if !self.decorations.reads_changes()
            || (self.vcs.history.followed == Some(doc)
                && self.vcs.history.annotations.contains_key(&doc))
            || self.documents.get(&doc).is_none_or(|d| d.untitled)
        {
            return;
        }
        self.vcs_activate();
        let h = &mut self.vcs.history;
        h.followed = Some(doc);
        match h.annotations.get_mut(&doc) {
            Some(a) => a.lens = true,
            None => h.add_annotation(doc, annotation_entry(false, Instant::now())),
        }
        (self.vcs.waker)();
    }

    /// What is known of the last change of each line of `doc`, for its
    /// column or for the caret's line. For the text of an earlier moment
    /// while `revision` is not the document's.
    pub fn last_changes(&self, doc: DocumentId) -> Option<&AnnotationState> {
        self.vcs.history.annotations.get(&doc)?.state.as_ref()
    }

    /// Who changed 0-based `line` of `doc` last, when that is known for its
    /// text as it is now.
    pub fn last_change(
        &self,
        doc: DocumentId,
        line: usize,
    ) -> Option<ide_contracts::decorations::LastChange<'_>> {
        use ide_contracts::decorations::LastChange;
        let Some(AnnotationState::Ready(known)) = self.last_changes(doc) else {
            return None;
        };
        if known.revision != self.documents.get(&doc)?.revision().0 {
            return None;
        }
        Some(match known.lines.get(line)? {
            LineOrigin::Revision(r) => {
                let r = known.revisions.get(*r as usize)?;
                LastChange::Revision {
                    id: &r.short_id,
                    author: &r.author,
                    time: r.time,
                    subject: &r.subject,
                    cut_off: r.cut_off,
                }
            }
            LineOrigin::Uncommitted => LastChange::Uncommitted,
            LineOrigin::Unsaved => LastChange::Unsaved,
        })
    }

    /// The reviews that `message` of a revision names, as (label, web
    /// address), when the repository's host is known. Nothing is fetched.
    pub fn vcs_named_reviews(&self, repo_root: &Path, message: &str) -> Vec<(String, String)> {
        self.hosting_review_linker(repo_root)
            .map(|(provider, repo)| provider.review_references(&repo, message))
            .unwrap_or_default()
    }

    /// Compare what `revision` did to its file with the one before.
    pub fn vcs_compare_last_change(&mut self, revision: &AnnotatedRevision) -> Result<u64, String> {
        let (before, old_path) = match &revision.previous {
            Some((id, path)) => (id.clone(), Some(path.clone())),
            None => (ide_vcs::history::EMPTY_REVISION.to_owned(), None),
        };
        self.vcs_compare_named(
            &revision.path,
            old_path.filter(|p| *p != revision.path),
            crate::vcs::diff::DiffSide::Revision(before),
            crate::vcs::diff::DiffSide::Revision(revision.id.clone()),
        )
    }

    /// Annotate `path` as it was in `revision` (with its text). Returns an
    /// id for [`Ide::vcs_revision_annotation`].
    pub fn vcs_annotate_revision(&mut self, path: &Path, revision: &str) -> Result<u64, String> {
        self.vcs_activate();
        let (repo, provider) = self
            .vcs
            .owner_with(path, Capability::Annotation)
            .ok_or_else(|| "no repository here offers annotations".to_owned())?;
        let content_offered = provider.offer().has(Capability::Content);
        let h = &mut self.vcs.history;
        while h.revision_annotations.len() >= MAX_REVISION_ANNOTATIONS {
            let oldest = *h.revision_annotations.keys().next().expect("not empty");
            if let Some((_, c)) = h.revision_annotations.remove(&oldest) {
                c.cancel();
            }
        }
        let id = h.next_id;
        h.next_id += 1;
        let cancel = Cancel::new();
        h.revision_annotations
            .insert(id, (RevisionAnnotationState::Loading, cancel.clone()));
        let ctx = self.vcs.context(self.vcs_workspace_of(&repo.root), cancel);
        let tx = self.vcs.history.tx.clone();
        let waker = self.vcs.waker.clone();
        let (path, revision) = (path.to_path_buf(), revision.to_owned());
        self.vcs
            .pool
            .spawn(crate::pool::Lane::VcsRead, move || {
                let result = (|| {
                    if !content_offered {
                        return Err(VcsError::Unsupported("content"));
                    }
                    let snapshot = provider.content(&repo, &path, &revision, &ctx)?;
                    let text = match snapshot.content {
                        Content::Text(t) => t,
                        Content::Missing => {
                            return Err(VcsError::Refused(format!(
                                "the file is not in {revision}"
                            )));
                        }
                        _ => return Err(VcsError::Refused("the file is not text".into())),
                    };
                    let annotation = provider.annotate(
                        &repo,
                        &path,
                        &AnnotateTarget::Revision(revision.clone()),
                        &ctx,
                    )?;
                    Ok(RevisionAnnotation {
                        path,
                        revision,
                        text,
                        annotation,
                    })
                })();
                let _ = tx.send(Message::RevisionAnnotated { id, result });
                waker();
            })
            .map_err(|e| e.to_string())?;
        Ok(id)
    }

    pub fn vcs_revision_annotation(&self, id: u64) -> Option<&RevisionAnnotationState> {
        self.vcs
            .history
            .revision_annotations
            .get(&id)
            .map(|(s, _)| s)
    }

    pub fn vcs_close_revision_annotation(&mut self, id: u64) {
        if let Some((_, c)) = self.vcs.history.revision_annotations.remove(&id) {
            c.cancel();
        }
    }

    /// Views, annotated documents and revision annotations changed since
    /// the last call, and whether any revision details arrived.
    pub fn vcs_take_history_changes(&mut self) -> (Vec<u64>, Vec<DocumentId>, Vec<u64>, bool) {
        let h = &mut self.vcs.history;
        let mut views = std::mem::take(&mut h.changed_views);
        views.sort_unstable();
        views.dedup();
        let mut docs = std::mem::take(&mut h.changed_annotations);
        docs.sort_unstable();
        docs.dedup();
        let mut revs = std::mem::take(&mut h.changed_revision_annotations);
        revs.sort_unstable();
        revs.dedup();
        (views, docs, revs, std::mem::take(&mut h.changed_details))
    }

    /// History requests running (tests and diagnostics).
    pub fn vcs_history_running(&self) -> usize {
        self.vcs.history.running()
    }

    pub(super) fn vcs_history_tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        while let Ok(message) = self.vcs.history.rx.try_recv() {
            changed |= self.vcs_history_message(message);
        }
        if self.vcs.discovering.is_none() {
            changed |= self.vcs_annotation_tick(now);
        }
        changed
    }

    fn vcs_history_message(&mut self, message: Message) -> bool {
        let h = &mut self.vcs.history;
        match message {
            Message::Page {
                view,
                request,
                result,
            } => {
                let Some(v) = h.views.get_mut(&view) else {
                    return false;
                };
                if v.request != request {
                    return false;
                }
                v.cancel = None;
                v.view.loading = false;
                match result {
                    Ok(page) => {
                        let first = v.view.revisions.is_empty();
                        let n = page.revisions.len();
                        v.view.graph = match (first, v.view.graph.take(), page.graph) {
                            (true, _, Some(rows)) => Some(rows),
                            (false, Some(mut rows), Some(more)) => {
                                rows.extend(more);
                                Some(rows)
                            }
                            _ => None,
                        };
                        v.view.revisions.extend(page.revisions);
                        if v.view
                            .graph
                            .as_ref()
                            .is_some_and(|g| g.len() != v.view.revisions.len())
                        {
                            v.view.graph = None;
                        }
                        v.view.more = page.next.is_some() && n > 0;
                        v.cursor = page.next;
                        v.view.capped = v.view.more && v.view.revisions.len() >= MAX_LOADED;
                    }
                    Err(VcsError::Cancelled) => return false,
                    Err(e) => {
                        v.view.error = Some(e.to_string());
                        v.view.more = false;
                    }
                }
                h.changed_views.push(view);
                true
            }
            Message::Detail { key, result } => {
                if !h.details.contains_key(&key) {
                    return false;
                }
                let state = match result {
                    Ok(d) => DetailState::Ready(d),
                    Err(e) => DetailState::Failed(e.to_string()),
                };
                h.details.insert(key, state);
                h.changed_details = true;
                true
            }
            Message::Annotated {
                doc,
                started,
                result,
            } => {
                let Some(a) = h.annotations.get_mut(&doc) else {
                    return false;
                };
                if a.started != Some(started) {
                    return false;
                }
                a.running = None;
                a.state = Some(match result {
                    Ok((ann, saved)) => {
                        a.saved = saved;
                        AnnotationState::Ready(Box::new(ann))
                    }
                    Err(VcsError::Cancelled) => return false,
                    Err(e) => AnnotationState::Failed(e.to_string()),
                });
                h.changed_annotations.push(doc);
                true
            }
            Message::RevisionAnnotated { id, result } => {
                let Some(entry) = h.revision_annotations.get_mut(&id) else {
                    return false;
                };
                entry.0 = match result {
                    Ok(r) => RevisionAnnotationState::Ready(Box::new(r)),
                    Err(VcsError::Cancelled) => return false,
                    Err(e) => RevisionAnnotationState::Failed(e.to_string()),
                };
                h.changed_revision_annotations.push(id);
                true
            }
        }
    }

    fn vcs_annotation_tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if self.vcs.history.annotations.is_empty() {
            return false;
        }
        if !self.decorations.reads_changes() {
            self.vcs.history.followed = None;
        }
        let lens_on = self.decorations.reads_changes();
        let docs: Vec<DocumentId> = self.vcs.history.annotations.keys().copied().collect();
        for doc in docs {
            let h = &mut self.vcs.history;
            let a = h.annotations.get_mut(&doc).expect("exists");
            a.lens &= lens_on;
            let (column, lens) = (a.column, a.lens);
            let Some(document) = self.documents.get(&doc).filter(|_| column || lens) else {
                h.drop_annotation(doc);
                changed = true;
                continue;
            };
            if !column && h.followed != Some(doc) {
                // Brought up to date when it has the focus again.
                h.annotations.get_mut(&doc).expect("exists").pending_since = None;
                continue;
            }
            let revision = document.text.revision().0;
            let path = document.path.clone();
            let owner = self.vcs.owner_with(&path, Capability::Annotation);
            let Some((repo, provider)) = owner else {
                let a = self.vcs.history.annotations.get_mut(&doc).expect("exists");
                let failed = Some(AnnotationState::Failed(
                    "no repository here offers annotations".into(),
                ));
                if a.state != failed {
                    a.state = failed;
                    self.vcs.history.changed_annotations.push(doc);
                    changed = true;
                }
                continue;
            };
            let key: RepoKey = (repo.provider.clone(), repo.root.clone());
            let epoch = self.vcs.diffs.epoch(&key);
            let a = self.vcs.history.annotations.get_mut(&doc).expect("exists");
            if a.started == Some((revision, epoch)) && a.key.as_ref() == Some(&key) {
                a.pending_since = None;
                continue;
            }
            let since = *a.pending_since.get_or_insert(now);
            if now < since + ANNOTATE_DEBOUNCE {
                continue;
            }
            if let Some(c) = a.running.take() {
                c.cancel();
            }
            a.pending_since = None;
            a.key = Some(key.clone());
            let saved = a.saved.clone();
            a.started = Some((revision, epoch));
            let cancel = Cancel::new();
            a.running = Some(cancel.clone());
            let buffer = document.text.text();
            let started = (revision, epoch);
            let ctx = self.vcs.context(self.vcs_workspace_of(&repo.root), cancel);
            let tx = self.vcs.history.tx.clone();
            let waker = self.vcs.waker.clone();
            changed = true;
            let spawned = self.vcs.pool.spawn(crate::pool::Lane::VcsRead, move || {
                let result = (|| {
                    if buffer.len() > diff::MAX_CONTENT_BYTES {
                        return Err(VcsError::Refused(
                            "the file is too large to annotate".into(),
                        ));
                    }
                    let disk = match diff::read_working(&path)?.content {
                        Content::Text(t) => Some(t),
                        Content::Missing => None,
                        _ => return Err(VcsError::Refused("the file is not text".into())),
                    };
                    let saved = match &disk {
                        None => None,
                        Some(disk) => {
                            let mut text = DefaultHasher::new();
                            disk.hash(&mut text);
                            let text = text.finish();
                            let same =
                                |s: &Saved| s.key == key && s.epoch == started.1 && s.text == text;
                            Some(match saved.filter(same) {
                                Some(saved) => saved,
                                None => Saved {
                                    annotation: Arc::new(provider.annotate(
                                        &repo,
                                        &path,
                                        &AnnotateTarget::Working(Some(disk.clone())),
                                        &ctx,
                                    )?),
                                    key,
                                    epoch: started.1,
                                    text,
                                },
                            })
                        }
                    };
                    let none = Annotation::default();
                    let annotation = saved.as_ref().map_or(&none, |s| &s.annotation);
                    let lines = origins(annotation, disk.as_deref(), &buffer, &ctx.cancel)?;
                    let shown = DocumentAnnotation {
                        revision,
                        provider: repo.provider.clone(),
                        repo_root: repo.root.clone(),
                        lines,
                        revisions: annotation.revisions.clone(),
                    };
                    Ok((shown, saved))
                })();
                let _ = tx.send(Message::Annotated {
                    doc,
                    started,
                    result,
                });
                waker();
            });
            if let Err(e) = spawned {
                let a = self.vcs.history.annotations.get_mut(&doc).expect("exists");
                a.running = None;
                a.state = Some(AnnotationState::Failed(e.to_string()));
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unattributed_lines_are_unsaved_or_uncommitted() {
        let annotation = Annotation {
            lines: vec![Some(0), None, None, Some(0)],
            revisions: Vec::new(),
        };
        // Disk has "a b x d": line 3 (x) is saved but not committed; the
        // buffer changed line 2 (b -> B), so it is unsaved.
        let lines = origins(
            &annotation,
            Some("a\nb\nx\nd\n"),
            "a\nB\nx\nd\n",
            &Cancel::new(),
        )
        .unwrap();
        assert_eq!(
            lines,
            [
                LineOrigin::Revision(0),
                LineOrigin::Unsaved,
                LineOrigin::Uncommitted,
                LineOrigin::Revision(0)
            ]
        );
        // Lines that moved keep their origin.
        let moved = origins(
            &annotation,
            Some("a\nb\nx\nd\n"),
            "new\na\nx\nd\nlast\n",
            &Cancel::new(),
        )
        .unwrap();
        assert_eq!(
            moved,
            [
                LineOrigin::Unsaved,
                LineOrigin::Revision(0),
                LineOrigin::Uncommitted,
                LineOrigin::Revision(0),
                LineOrigin::Unsaved,
            ]
        );
        // A file not on disk yet: everything is unsaved.
        let none = origins(&Annotation::default(), None, "a\n", &Cancel::new()).unwrap();
        assert_eq!(none, [LineOrigin::Unsaved]);
    }
}
