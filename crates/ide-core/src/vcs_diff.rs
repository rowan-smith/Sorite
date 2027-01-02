//! Diffs for every provider: comparisons for the diff view, VCS change markers
//! for open documents (the gutter), and provider change actions (Git
//! staging).
//!
//! A provider only supplies content at its revisions; the core reads the
//! file on disk or the editor buffer itself and computes every diff with
//! [`ide_vcs::diff`], on a background thread with a cancellation flag.
//! Three kinds of content are kept apart and labelled: the editor buffer
//! (possibly unsaved), the file on disk, and the provider's revisions.
//! Change actions only ever use the file on disk, and are refused while
//! the editor holds unsaved changes to it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ide_vcs::diff::{self, Content, DiffLimits, LineDiff, Selection, Snapshot};
use ide_vcs::{
    Cancel, Capability, ChangeAction, ChangeRequest, Comparison, PartialChange, Repository, Side,
    StatusContext, VcsError, VcsProvider,
};

use super::super::{Ide, Notice};
use super::{RepoKey, VcsState};
use crate::documents::DocumentId;

/// Comparisons kept open at once; the oldest is dropped.
pub const MAX_COMPARISONS: usize = 8;
/// Diff and content reads running at once for the gutter.
const MAX_GUTTER_JOBS: usize = 2;
/// Quiet time after an edit before the gutter is diffed again.
const GUTTER_DEBOUNCE: Duration = Duration::from_millis(150);

/// One side of a comparison, as the core reads it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DiffSide {
    /// The editor's text for the file (may hold unsaved changes).
    Buffer,
    /// The file on disk.
    Disk,
    /// A provider revision (`:index`, `HEAD`, a commit).
    Revision(String),
    /// A local history copy of the file, by the id
    /// [`crate::history::HistoryEntry::id`] gives. Needs no repository and
    /// offers no actions.
    LocalCopy(String),
    /// The text a refactoring preview proposes for the file (P4-013),
    /// shown before anything is applied. Offers no actions.
    Proposed(std::sync::Arc<str>),
    /// Text from the clipboard, as it was when the comparison was asked
    /// for (P4-023). Offers no actions.
    Clipboard(std::sync::Arc<str>),
}

impl DiffSide {
    fn matches(&self, side: &Side) -> bool {
        match (self, side) {
            (DiffSide::Disk, Side::Working) => true,
            (DiffSide::Revision(a), Side::Revision(b)) => a == b,
            _ => false,
        }
    }

    fn from_side(side: &Side) -> Self {
        match side {
            Side::Working => DiffSide::Disk,
            Side::Revision(r) => DiffSide::Revision(r.clone()),
        }
    }
}

/// One side as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideView {
    pub side: DiffSide,
    pub label: String,
    pub content: Content,
    pub token: String,
}

/// A finished comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComparisonView {
    pub id: u64,
    pub path: PathBuf,
    pub old_path: Option<PathBuf>,
    /// The VCS provider; empty for an editor-against-disk comparison of
    /// a file in no repository (NF-R27).
    pub provider: String,
    /// The repository's root, or the open folder when there is none.
    pub repo_root: PathBuf,
    pub left: SideView,
    pub right: SideView,
    /// `None` when a side is not text (binary or too large).
    pub diff: Option<LineDiff>,
    /// Provider actions for exactly these two sides.
    pub actions: Vec<ChangeAction>,
    /// The editor holds unsaved changes to the file.
    pub unsaved: bool,
    /// Lines that differ only in whitespace were taken as equal; no
    /// provider actions are offered then (they would not apply the
    /// whitespace changes).
    pub ignore_whitespace: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComparisonState {
    Loading,
    Ready(Box<ComparisonView>),
    Failed(String),
}

/// What a document's gutter shows: its changes against the provider's
/// base for the working copy (Git: the index).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentChanges {
    /// The buffer revision these hunks are for.
    pub revision: u64,
    pub hunks: Vec<diff::Hunk>,
    pub exact: bool,
    /// The base's label (`Index (staged)`).
    pub base_label: String,
    /// The base lines of each hunk, for inline preview, in hunk order.
    pub base_lines: Vec<Vec<String>>,
}

/// Per-file view of what can be compared and done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VcsFileOffer {
    pub provider: String,
    pub repo_root: PathBuf,
    pub comparisons: Vec<Comparison>,
    pub actions: Vec<ChangeAction>,
    pub old_path: Option<PathBuf>,
}

struct ComparisonEntry {
    path: PathBuf,
    /// The file's name on the left side, when the caller knows it (a
    /// revision that renamed it); otherwise the working tree's rename.
    old_path: Option<PathBuf>,
    left: DiffSide,
    right: DiffSide,
    state: ComparisonState,
    started: bool,
    ignore_whitespace: bool,
    /// Bumped per read; late results of an earlier read are dropped.
    request: u64,
    cancel: Option<Cancel>,
}

#[derive(Default)]
struct GutterEntry {
    key: Option<RepoKey>,
    base: Option<Snapshot>,
    base_label: String,
    /// Repository epoch the base was read at.
    base_epoch: Option<u64>,
    base_running: Option<Cancel>,
    diff_running: Option<(u64, Cancel)>,
    /// Buffer revision first seen differing from the last diff.
    pending_since: Option<(u64, Instant)>,
    /// The base changed: diff again now.
    force: bool,
    result: Option<DocumentChanges>,
}

enum Message {
    Compared {
        id: u64,
        request: u64,
        result: Result<Box<ComparisonView>, VcsError>,
    },
    Base {
        doc: DocumentId,
        epoch: u64,
        result: Result<Snapshot, VcsError>,
    },
    Gutter {
        doc: DocumentId,
        revision: u64,
        result: Result<(LineDiff, Vec<Vec<String>>), VcsError>,
    },
    Applied {
        key: RepoKey,
        comparison: Option<u64>,
        label: String,
        result: Result<(), VcsError>,
    },
}

pub(crate) struct DiffState {
    next_id: u64,
    comparisons: BTreeMap<u64, ComparisonEntry>,
    gutters: HashMap<DocumentId, GutterEntry>,
    /// Bumped when a repository's status was read again or an action
    /// changed it: bases read before are stale.
    epochs: HashMap<RepoKey, u64>,
    applying: usize,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    changed_comparisons: BTreeSet<u64>,
    changed_documents: BTreeSet<DocumentId>,
}

impl Default for DiffState {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            next_id: 1,
            comparisons: BTreeMap::new(),
            gutters: HashMap::new(),
            epochs: HashMap::new(),
            applying: 0,
            tx,
            rx,
            changed_comparisons: BTreeSet::new(),
            changed_documents: BTreeSet::new(),
        }
    }
}

impl DiffState {
    pub(super) fn epoch(&self, key: &RepoKey) -> u64 {
        self.epochs.get(key).copied().unwrap_or(0)
    }

    pub(super) fn bump_epoch(&mut self, key: &RepoKey) {
        *self.epochs.entry(key.clone()).or_default() += 1;
    }

    pub(super) fn clear(&mut self) {
        for entry in self.comparisons.values() {
            if let Some(c) = &entry.cancel {
                c.cancel();
            }
        }
        self.comparisons.clear();
        for g in self.gutters.values() {
            cancel_gutter(g);
        }
        self.gutters.clear();
        self.epochs.clear();
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        self.gutters
            .values()
            .filter_map(|g| g.pending_since.map(|(_, at)| at + GUTTER_DEBOUNCE))
            .min()
    }

    fn running_gutter_jobs(&self) -> usize {
        self.gutters
            .values()
            .map(|g| usize::from(g.base_running.is_some()) + usize::from(g.diff_running.is_some()))
            .sum()
    }
}

fn cancel_gutter(g: &GutterEntry) {
    if let Some(c) = &g.base_running {
        c.cancel();
    }
    if let Some((_, c)) = &g.diff_running {
        c.cancel();
    }
}

impl VcsState {
    pub(super) fn owner_with(
        &self,
        path: &Path,
        capability: Capability,
    ) -> Option<(Repository, Arc<dyn VcsProvider>)> {
        let repo = self.registry.owner(path)?.clone();
        let provider = self.registry.provider(&repo.provider)?.clone();
        provider.offer().has(capability).then_some((repo, provider))
    }

    pub(super) fn context(&self, workspace: PathBuf, cancel: Cancel) -> StatusContext {
        StatusContext {
            supervisor: self.supervisor.clone(),
            workspace,
            max_files: self.limits.max_files,
            cancel,
        }
    }
}

impl Ide {
    pub(super) fn vcs_workspace_of(&self, path: &Path) -> PathBuf {
        self.owner_root(path)
            .map(|w| w.root().to_path_buf())
            .or_else(|| {
                self.roots
                    .iter()
                    .find(|r| r.root().starts_with(path))
                    .map(|r| r.root().to_path_buf())
            })
            .unwrap_or_else(|| path.to_path_buf())
    }

    fn document_for_path(&self, path: &Path) -> Option<&crate::documents::OpenDocument> {
        self.documents
            .values()
            .find(|d| !d.untitled && d.path == path)
    }

    fn old_path_of(&self, path: &Path) -> Option<PathBuf> {
        match self.vcs.files.get(path).map(|s| &s.change) {
            Some(ide_vcs::Change::Renamed { from }) | Some(ide_vcs::Change::Copied { from }) => {
                Some(from.clone())
            }
            _ => None,
        }
    }

    /// What can be compared and done for `path` (activates version
    /// control). Empty until discovery has found its repository.
    pub fn vcs_file_offer(&mut self, path: &Path) -> Option<VcsFileOffer> {
        self.vcs_activate();
        let (repo, provider) = self.vcs.owner_with(path, Capability::Content)?;
        Some(VcsFileOffer {
            provider: repo.provider.clone(),
            repo_root: repo.root.clone(),
            comparisons: provider.comparisons(&repo),
            actions: provider.change_actions(&repo),
            old_path: self.old_path_of(path),
        })
    }

    /// Compare two sides of `path`. Returns an id; the result arrives
    /// through [`Ide::vcs_comparison`] once read.
    pub fn vcs_compare(
        &mut self,
        path: &Path,
        left: DiffSide,
        right: DiffSide,
    ) -> Result<u64, String> {
        self.vcs_compare_named(path, None, left, right)
    }

    /// [`Ide::vcs_compare`] where the left side names the file
    /// `old_path` (a revision before a rename).
    pub fn vcs_compare_named(
        &mut self,
        path: &Path,
        old_path: Option<PathBuf>,
        left: DiffSide,
        right: DiffSide,
    ) -> Result<u64, String> {
        self.vcs_activate();
        if self.owner_root(path).is_none() {
            return Err(format!("{} is not in an open folder", path.display()));
        }
        if left == right {
            return Err("both sides are the same".into());
        }
        let diffs = &mut self.vcs.diffs;
        let id = diffs.next_id;
        diffs.next_id += 1;
        while diffs.comparisons.len() >= MAX_COMPARISONS {
            let oldest = *diffs.comparisons.keys().next().expect("not empty");
            if let Some(entry) = diffs.comparisons.remove(&oldest)
                && let Some(c) = entry.cancel
            {
                c.cancel();
            }
        }
        diffs.comparisons.insert(
            id,
            ComparisonEntry {
                path: path.to_path_buf(),
                old_path,
                left,
                right,
                state: ComparisonState::Loading,
                started: false,
                ignore_whitespace: false,
                request: 0,
                cancel: None,
            },
        );
        self.vcs.version += 1;
        self.mark(crate::invalidations::Invalidation::Vcs);
        (self.vcs.waker)();
        Ok(id)
    }

    pub fn vcs_comparison(&self, id: u64) -> Option<&ComparisonState> {
        self.vcs.diffs.comparisons.get(&id).map(|e| &e.state)
    }

    /// Close a comparison and cancel its read.
    pub fn vcs_close_comparison(&mut self, id: u64) {
        if let Some(entry) = self.vcs.diffs.comparisons.remove(&id)
            && let Some(c) = entry.cancel
        {
            c.cancel();
        }
    }

    /// Compare with or without whitespace (P4-023): lines that differ only
    /// in spaces and tabs count as equal while `ignore` is set, and the
    /// comparison offers no actions. Reads it again.
    pub fn vcs_set_comparison_whitespace(&mut self, id: u64, ignore: bool) {
        if let Some(entry) = self.vcs.diffs.comparisons.get_mut(&id)
            && entry.ignore_whitespace != ignore
        {
            entry.ignore_whitespace = ignore;
            self.vcs_reread_comparison(id);
        }
    }

    /// Read a comparison again (after the person asked, or an action).
    pub fn vcs_reread_comparison(&mut self, id: u64) {
        if let Some(entry) = self.vcs.diffs.comparisons.get_mut(&id) {
            if let Some(c) = entry.cancel.take() {
                c.cancel();
            }
            entry.started = false;
            entry.state = ComparisonState::Loading;
        }
    }

    /// The VCS change markers of an open document, against its provider's
    /// base. Provider-neutral: [`ide_vcs::diff::Hunk::marker`] says added,
    /// modified or deleted; the baseline is the provider's.
    /// Asking registers interest: they are kept up to date until the
    /// document closes or [`Ide::vcs_forget_document_changes`].
    pub fn vcs_document_changes(&mut self, doc: DocumentId) -> Option<DocumentChanges> {
        self.vcs_activate();
        let entry = self.vcs.diffs.gutters.entry(doc).or_default();
        entry.result.clone()
    }

    /// An open document's changes, only when they are for its current
    /// text (for AI context; asks for nothing).
    pub(crate) fn current_document_changes(&self, doc: DocumentId) -> Option<&DocumentChanges> {
        let revision = self.document(doc)?.text.revision().0;
        self.vcs
            .diffs
            .gutters
            .get(&doc)?
            .result
            .as_ref()
            .filter(|r| r.revision == revision)
    }

    pub fn vcs_forget_document_changes(&mut self, doc: DocumentId) {
        if let Some(g) = self.vcs.diffs.gutters.remove(&doc) {
            cancel_gutter(&g);
        }
    }

    /// Comparisons and documents whose views changed since last asked.
    pub fn vcs_take_diff_changes(&mut self) -> (Vec<u64>, Vec<DocumentId>) {
        let d = &mut self.vcs.diffs;
        (
            std::mem::take(&mut d.changed_comparisons)
                .into_iter()
                .collect(),
            std::mem::take(&mut d.changed_documents)
                .into_iter()
                .collect(),
        )
    }

    /// Run a provider change action (Git: stage, unstage) on `path`: the
    /// whole file, or with `comparison` and `selection`, the chosen lines
    /// of that comparison as it was shown. Runs in the background; the
    /// outcome is a notice and status is read again.
    pub fn vcs_apply_change(
        &mut self,
        path: &Path,
        action: &str,
        comparison: Option<u64>,
        selection: Option<Selection>,
    ) -> Result<(), String> {
        if self.owner_root(path).is_none() {
            return Err(format!("{} is not in an open folder", path.display()));
        }
        let (repo, provider) = self
            .vcs
            .owner_with(path, Capability::Content)
            .ok_or("no repository offers changes for this file")?;
        let action = provider
            .change_actions(&repo)
            .into_iter()
            .find(|a| a.id == action)
            .ok_or_else(|| format!("{} has no action `{action}`", provider.label()))?;
        let touches_disk = action.left == Side::Working || action.right == Side::Working;
        if touches_disk && self.document_for_path(path).is_some_and(|d| d.is_dirty()) {
            return Err(format!(
                "Save {} first: {} uses the file on disk, not unsaved changes",
                path.file_name().unwrap_or_default().to_string_lossy(),
                action.label
            ));
        }
        let old_path = self.old_path_of(path);
        let partial = match (comparison, selection) {
            (None, None) => None,
            (Some(id), Some(selection)) => {
                let Some(ComparisonState::Ready(view)) = self.vcs_comparison(id) else {
                    return Err("the comparison is not ready".into());
                };
                if view.path != path
                    || !view.left.side.matches(&action.left)
                    || !view.right.side.matches(&action.right)
                {
                    return Err(format!(
                        "{} does not apply to this comparison",
                        action.label
                    ));
                }
                if !action.partial {
                    return Err(format!("{} applies to whole files only", action.label));
                }
                let Some(d) = view.diff.as_ref().filter(|d| d.exact) else {
                    return Err("this comparison cannot be applied in part".into());
                };
                Some(PartialChange {
                    left_token: view.left.token.clone(),
                    right_token: view.right.token.clone(),
                    hunks: d.hunks.clone(),
                    selection,
                })
            }
            _ => return Err("a selection needs its comparison".into()),
        };
        if self.vcs_operation_running_in(&repo.root) {
            return Err(
                "an operation is running in this repository; try again when it ends".into(),
            );
        }
        let request = ChangeRequest {
            action: action.id.clone(),
            path: path.to_path_buf(),
            old_path,
            partial,
        };
        let ctx = self
            .vcs
            .context(self.vcs_workspace_of(&repo.root), Cancel::new());
        let tx = self.vcs.diffs.tx.clone();
        let waker = self.vcs.waker.clone();
        let key = (repo.provider.clone(), repo.root.clone());
        let label = format!(
            "{} {}",
            action.label,
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        self.vcs.diffs.applying += 1;
        let root = repo.root.clone();
        let lock = self.vcs.writes.begin(&root);
        self.vcs
            .pool
            .spawn(crate::pool::Lane::VcsWrite, move || {
                // One index write at a time per repository: two quick
                // stage clicks queue instead of racing for `index.lock`.
                let result = {
                    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
                    provider.apply_change(&repo, &request, &ctx)
                };
                let _ = tx.send(Message::Applied {
                    key,
                    comparison,
                    label,
                    result,
                });
                waker();
            })
            .map_err(|e| {
                self.vcs.diffs.applying -= 1;
                self.vcs.writes.end(&root);
                e.to_string()
            })?;
        Ok(())
    }

    /// Read every open comparison again (an operation changed the
    /// repository).
    pub(super) fn vcs_reread_all_comparisons(&mut self) {
        let ids: Vec<u64> = self.vcs.diffs.comparisons.keys().copied().collect();
        for id in ids {
            self.vcs_reread_comparison(id);
        }
    }

    /// Changes run in the background (tests).
    pub fn vcs_applying(&self) -> usize {
        self.vcs.diffs.applying
    }

    /// From [`Ide::vcs_tick`].
    pub(super) fn vcs_diff_tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        while let Ok(message) = self.vcs.diffs.rx.try_recv() {
            changed |= self.vcs_diff_message(message);
        }
        if self.vcs.discovering.is_none() {
            let due: Vec<u64> = self
                .vcs
                .diffs
                .comparisons
                .iter()
                .filter(|(_, e)| !e.started)
                .map(|(id, _)| *id)
                .collect();
            for id in due {
                self.vcs_start_comparison(id);
                changed = true;
            }
            changed |= self.vcs_gutter_tick(now);
        }
        changed
    }

    fn vcs_diff_message(&mut self, message: Message) -> bool {
        match message {
            Message::Compared {
                id,
                request,
                result,
            } => {
                let Some(entry) = self.vcs.diffs.comparisons.get_mut(&id) else {
                    return false;
                };
                if entry.request != request {
                    return false;
                }
                entry.cancel = None;
                entry.state = match result {
                    Ok(mut view) => {
                        view.unsaved = self
                            .documents
                            .values()
                            .any(|d| !d.untitled && d.path == view.path && d.is_dirty());
                        ComparisonState::Ready(view)
                    }
                    Err(VcsError::Cancelled) => return false,
                    Err(e) => ComparisonState::Failed(e.to_string()),
                };
                self.vcs.diffs.changed_comparisons.insert(id);
                true
            }
            Message::Base { doc, epoch, result } => {
                let Some(g) = self.vcs.diffs.gutters.get_mut(&doc) else {
                    return false;
                };
                g.base_running = None;
                match result {
                    Ok(base) => {
                        g.base = Some(base);
                        g.base_epoch = Some(epoch);
                        // Diff again against the new base.
                        g.force = true;
                    }
                    Err(VcsError::Cancelled) => {}
                    Err(e) => {
                        log::debug!("no VCS change markers for a document: {e}");
                        g.base = None;
                        g.base_epoch = Some(epoch);
                        if g.result.take().is_some() {
                            self.vcs.diffs.changed_documents.insert(doc);
                            return true;
                        }
                    }
                }
                false
            }
            Message::Gutter {
                doc,
                revision,
                result,
            } => {
                let Some(g) = self.vcs.diffs.gutters.get_mut(&doc) else {
                    return false;
                };
                if g.diff_running.as_ref().is_some_and(|(r, _)| *r == revision) {
                    g.diff_running = None;
                } else {
                    return false;
                }
                let Ok((d, base_lines)) = result else {
                    return false;
                };
                g.result = Some(DocumentChanges {
                    revision,
                    hunks: d.hunks,
                    exact: d.exact,
                    base_label: g.base_label.clone(),
                    base_lines,
                });
                self.vcs.diffs.changed_documents.insert(doc);
                true
            }
            Message::Applied {
                key,
                comparison,
                label,
                result,
            } => {
                self.vcs.diffs.applying -= 1;
                self.vcs.writes.end(&key.1);
                match result {
                    Ok(()) => self.notices.push(Notice::Info(format!("{label}: done"))),
                    Err(e) => self.notices.push(Notice::Error(format!("{label}: {e}"))),
                }
                self.vcs.diffs.bump_epoch(&key);
                self.vcs.dirty.insert(key);
                self.vcs.refresh_at = Some(Instant::now());
                if let Some(id) = comparison {
                    self.vcs_reread_comparison(id);
                }
                // Other open comparisons of the repository may show the
                // index too: read them again.
                let ids: Vec<u64> = self.vcs.diffs.comparisons.keys().copied().collect();
                for id in ids {
                    self.vcs_reread_comparison(id);
                }
                true
            }
        }
    }

    fn vcs_start_comparison(&mut self, id: u64) {
        let Some(entry) = self.vcs.diffs.comparisons.get(&id) else {
            return;
        };
        let path = entry.path.clone();
        let (left, right) = (entry.left.clone(), entry.right.clone());
        let ignore_whitespace = entry.ignore_whitespace;
        let owner = self.vcs.owner_with(&path, Capability::Content);
        let folder = self.owner_root(&path).map(|w| w.root().to_path_buf());
        let buffer = self
            .document_for_path(&path)
            .map(|d| (d.text.text(), d.text.revision().0, d.is_dirty()));
        let old_path = entry.old_path.clone().or_else(|| self.old_path_of(&path));
        // Local history copies are looked up here, read on the pool.
        let copy_of = |side: &DiffSide| match side {
            DiffSide::LocalCopy(copy) => Some(self.history_copy_of(&path, copy)),
            _ => None,
        };
        let copies = [copy_of(&left), copy_of(&right)];
        let entry = self.vcs.diffs.comparisons.get_mut(&id).expect("exists");
        entry.started = true;
        entry.request += 1;
        let request = entry.request;
        let needs_provider =
            matches!(left, DiffSide::Revision(_)) || matches!(right, DiffSide::Revision(_));
        // Editor against disk needs no provider (NF-R27): such a comparison
        // runs outside a repository too, with its own cancel and the same
        // limits, and offers no provider actions.
        if owner.is_none() && needs_provider {
            entry.state = ComparisonState::Failed(
                "no version control repository offers content for this file".into(),
            );
            self.vcs.diffs.changed_comparisons.insert(id);
            return;
        }
        if let Some(Err(e)) = copies.iter().flatten().find(|c| c.is_err()) {
            entry.state = ComparisonState::Failed(e.clone());
            self.vcs.diffs.changed_comparisons.insert(id);
            return;
        }
        let copies: Vec<(PathBuf, String, u64)> = copies.into_iter().flatten().flatten().collect();
        if (left == DiffSide::Buffer || right == DiffSide::Buffer) && buffer.is_none() {
            entry.state = ComparisonState::Failed("the file is not open in an editor".into());
            self.vcs.diffs.changed_comparisons.insert(id);
            return;
        }
        let cancel = Cancel::new();
        entry.cancel = Some(cancel.clone());
        let provided = owner.map(|(repo, provider)| {
            let ctx = self
                .vcs
                .context(self.vcs_workspace_of(&repo.root), cancel.clone());
            (repo, provider, ctx)
        });
        let tx = self.vcs.diffs.tx.clone();
        let waker = self.vcs.waker.clone();
        let spawned = self.vcs.pool.spawn(crate::pool::Lane::VcsRead, move || {
            let read = |side: &DiffSide| -> Result<SideView, VcsError> {
                let (snapshot, label) = match side {
                    DiffSide::Buffer => {
                        let (text, revision, dirty) = buffer.clone().expect("checked");
                        let label = if dirty { "Editor (unsaved)" } else { "Editor" };
                        let snapshot = if text.len() > diff::MAX_CONTENT_BYTES {
                            Snapshot {
                                content: Content::TooLarge {
                                    size: text.len() as u64,
                                },
                                token: format!("buffer:{revision}"),
                            }
                        } else {
                            Snapshot {
                                content: Content::Text(text),
                                token: format!("buffer:{revision}"),
                            }
                        };
                        (snapshot, label.to_owned())
                    }
                    DiffSide::Disk => (diff::read_working(&path)?, "On disk".to_owned()),
                    DiffSide::Clipboard(text) => {
                        let content = if text.len() > diff::MAX_CONTENT_BYTES {
                            Content::TooLarge {
                                size: text.len() as u64,
                            }
                        } else {
                            Content::Text(text.to_string())
                        };
                        (
                            Snapshot {
                                content,
                                token: format!(
                                    "clipboard:{}",
                                    crate::fsio::content_hash(text.as_bytes())
                                ),
                            },
                            "Clipboard".to_owned(),
                        )
                    }
                    DiffSide::Proposed(text) => {
                        let content = if text.len() > diff::MAX_CONTENT_BYTES {
                            Content::TooLarge {
                                size: text.len() as u64,
                            }
                        } else {
                            Content::Text(text.to_string())
                        };
                        (
                            Snapshot {
                                content,
                                token: format!(
                                    "proposed:{}",
                                    crate::fsio::content_hash(text.as_bytes())
                                ),
                            },
                            "Proposed (not applied)".to_owned(),
                        )
                    }
                    DiffSide::LocalCopy(copy) => {
                        let at =
                            usize::from(matches!(left, DiffSide::LocalCopy(_)) && side == &right);
                        let (file, label, limit) = &copies[at];
                        let text =
                            crate::history::read_entry(file, *limit).map_err(VcsError::Failed)?;
                        let content = if text.len() > diff::MAX_CONTENT_BYTES {
                            Content::TooLarge {
                                size: text.len() as u64,
                            }
                        } else {
                            Content::Text(text)
                        };
                        (
                            Snapshot {
                                content,
                                token: format!("history:{copy}"),
                            },
                            format!("Copy from {label}"),
                        )
                    }
                    DiffSide::Revision(rev) if rev == ide_vcs::history::EMPTY_REVISION => (
                        Snapshot::missing(),
                        "Nothing (before the first revision)".to_owned(),
                    ),
                    DiffSide::Revision(rev) => {
                        let (repo, provider, ctx) = provided.as_ref().expect("checked");
                        let mut snapshot = provider.content(repo, &path, rev, ctx)?;
                        if snapshot.content == Content::Missing
                            && let Some(old) = &old_path
                        {
                            snapshot = provider.content(repo, old, rev, ctx)?;
                        }
                        (snapshot, provider.revision_label(rev))
                    }
                };
                Ok(SideView {
                    side: side.clone(),
                    label,
                    content: snapshot.content,
                    token: snapshot.token,
                })
            };
            let result = (|| {
                let l = read(&left)?;
                let r = read(&right)?;
                fn text(c: &Content) -> Option<&str> {
                    match c {
                        Content::Text(t) => Some(t.as_str()),
                        Content::Missing => Some(""),
                        _ => None,
                    }
                }
                let d = match (text(&l.content), text(&r.content)) {
                    (Some(a), Some(b)) if ignore_whitespace => Some(
                        diff::diff_texts_ignoring_whitespace(a, b, DiffLimits::default(), &cancel)?,
                    ),
                    (Some(a), Some(b)) => {
                        Some(diff::diff_texts(a, b, DiffLimits::default(), &cancel)?)
                    }
                    _ => None,
                };
                let actions = provided
                    .as_ref()
                    .filter(|_| !ignore_whitespace)
                    .map_or_else(Vec::new, |(repo, provider, _)| {
                        provider
                            .change_actions(repo)
                            .into_iter()
                            .filter(|a| l.side.matches(&a.left) && r.side.matches(&a.right))
                            .collect()
                    });
                let (provider_id, repo_root) = match &provided {
                    Some((repo, _, _)) => (repo.provider.clone(), repo.root.clone()),
                    None => (String::new(), folder.clone().unwrap_or_default()),
                };
                Ok(Box::new(ComparisonView {
                    id,
                    path: path.clone(),
                    old_path: old_path.clone(),
                    provider: provider_id,
                    repo_root,
                    left: l,
                    right: r,
                    diff: d,
                    actions,
                    unsaved: false,
                    ignore_whitespace,
                }))
            })();
            let _ = tx.send(Message::Compared {
                id,
                request,
                result,
            });
            waker();
        });
        if let Err(err) = spawned {
            let entry = self.vcs.diffs.comparisons.get_mut(&id).expect("exists");
            entry.state = ComparisonState::Failed(err.to_string());
        }
    }

    fn vcs_gutter_tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        let docs: Vec<DocumentId> = self.vcs.diffs.gutters.keys().copied().collect();
        for doc in docs {
            let Some(document) = self.documents.get(&doc) else {
                self.vcs_forget_document_changes(doc);
                continue;
            };
            let path = document.path.clone();
            let revision = document.text.revision().0;
            let owner = if document.untitled {
                None
            } else {
                self.vcs.owner_with(&path, Capability::Content)
            };
            let base_revision = owner
                .as_ref()
                .and_then(|(repo, provider)| provider.base_revision(repo));
            let (Some((repo, provider)), Some(base_rev)) = (owner, base_revision) else {
                let g = self.vcs.diffs.gutters.get_mut(&doc).expect("exists");
                if g.result.take().is_some() {
                    self.vcs.diffs.changed_documents.insert(doc);
                    changed = true;
                }
                continue;
            };
            let key: RepoKey = (repo.provider.clone(), repo.root.clone());
            let epoch = self.vcs.diffs.epochs.get(&key).copied().unwrap_or(0);
            let jobs = self.vcs.diffs.running_gutter_jobs();
            let workspace = self.vcs_workspace_of(&repo.root);
            let g = self.vcs.diffs.gutters.get_mut(&doc).expect("exists");
            if g.key.as_ref() != Some(&key) {
                cancel_gutter(g);
                *g = GutterEntry {
                    key: Some(key.clone()),
                    result: g.result.take(),
                    ..GutterEntry::default()
                };
            }
            if g.base_epoch != Some(epoch) && g.base_running.is_none() {
                if jobs >= MAX_GUTTER_JOBS {
                    continue;
                }
                let cancel = Cancel::new();
                g.base_running = Some(cancel.clone());
                g.base_label = provider.revision_label(&base_rev);
                let ctx = self.vcs.context(workspace, cancel);
                let tx = self.vcs.diffs.tx.clone();
                let waker = self.vcs.waker.clone();
                let spawned = self.vcs.pool.spawn(crate::pool::Lane::VcsRead, move || {
                    let result = provider.content(&repo, &path, &base_rev, &ctx);
                    let _ = tx.send(Message::Base { doc, epoch, result });
                    waker();
                });
                if spawned.is_err() {
                    let g = self.vcs.diffs.gutters.get_mut(&doc).expect("exists");
                    g.base_running = None;
                }
                continue;
            }
            let Some(base) = g.base.as_ref() else {
                continue;
            };
            let done = g.result.as_ref().map(|r| r.revision);
            if g.diff_running.is_some() {
                continue;
            }
            if !g.force && done == Some(revision) {
                g.pending_since = None;
                continue;
            }
            let quiet = matches!(g.pending_since, Some((r, at)) if r == revision && now >= at + GUTTER_DEBOUNCE);
            if !(g.force || done.is_none() || quiet) {
                if g.pending_since.map(|(r, _)| r) != Some(revision) {
                    g.pending_since = Some((revision, now));
                }
                continue;
            }
            if jobs >= MAX_GUTTER_JOBS {
                continue;
            }
            let base_text = match &base.content {
                Content::Text(t) => t.clone(),
                Content::Missing => String::new(),
                _ => {
                    g.pending_since = None;
                    g.force = false;
                    if g.result.take().is_some() {
                        self.vcs.diffs.changed_documents.insert(doc);
                        changed = true;
                    }
                    continue;
                }
            };
            let text = document.text.text();
            if text.len() > diff::MAX_CONTENT_BYTES {
                g.pending_since = None;
                g.force = false;
                continue;
            }
            g.pending_since = None;
            g.force = false;
            let cancel = Cancel::new();
            g.diff_running = Some((revision, cancel.clone()));
            let tx = self.vcs.diffs.tx.clone();
            let waker = self.vcs.waker.clone();
            let _ = self.vcs.pool.spawn(crate::pool::Lane::VcsRead, move || {
                let result = diff::diff_texts(&base_text, &text, DiffLimits::default(), &cancel)
                    .map(|d| {
                        let lines = diff::split_lines(&base_text);
                        let base_lines = d
                            .hunks
                            .iter()
                            .map(|h| {
                                lines[h.old_start..h.old_end()]
                                    .iter()
                                    .take(200)
                                    .map(|l| l.text.to_owned())
                                    .collect()
                            })
                            .collect();
                        (d, base_lines)
                    });
                let _ = tx.send(Message::Gutter {
                    doc,
                    revision,
                    result,
                });
                waker();
            });
        }
        changed
    }
}

/// Side of a provider comparison as the core reads it.
pub fn side_of(side: &Side) -> DiffSide {
    DiffSide::from_side(side)
}

/// See [`RevisionReader::changes`].
pub(crate) type RevisionFiles = (String, Vec<(PathBuf, Option<PathBuf>)>, bool);

/// Reads files at revisions of one repository on a worker thread (change
/// impact, P4-030). Read-only: runs nothing the repository controls.
pub(crate) struct RevisionReader {
    repo: Repository,
    provider: Arc<dyn VcsProvider>,
    ctx: StatusContext,
}

impl RevisionReader {
    /// The text of `path` at `revision`; `None` when it does not exist
    /// there, is binary or too large, or cannot be read.
    pub(crate) fn read(&self, path: &Path, revision: &str) -> Option<String> {
        match self
            .provider
            .content(&self.repo, path, revision, &self.ctx)
            .ok()?
            .content
        {
            Content::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The revision `revision` is compared with, the files it changed
    /// (path, path before a rename), and whether that list was cut.
    pub(crate) fn changes(&self, revision: &str) -> Result<RevisionFiles, String> {
        let detail = self
            .provider
            .revision(&self.repo, revision, &self.ctx)
            .map_err(|e| e.to_string())?;
        Ok((
            detail.compared_with,
            detail
                .changes
                .into_iter()
                .map(|c| (c.path, c.old_path))
                .collect(),
            detail.changes_truncated,
        ))
    }

    pub(crate) fn root(&self) -> &Path {
        &self.repo.root
    }

    /// One page of history (P4-032).
    pub(crate) fn history(
        &self,
        query: &ide_vcs::HistoryQuery,
    ) -> Result<ide_vcs::HistoryPage, String> {
        self.provider
            .history(&self.repo, query, &self.ctx)
            .map_err(|e| e.to_string())
    }

    /// How often files changed (P4E-004).
    pub(crate) fn change_counts(
        &self,
        query: &ide_vcs::ChangeCountQuery,
    ) -> Result<ide_vcs::ChangeCounts, String> {
        self.provider
            .change_counts(&self.repo, query, &self.ctx)
            .map_err(|e| e.to_string())
    }

    /// Which revision last changed each line (P4E-008).
    pub(crate) fn annotate(
        &self,
        path: &Path,
        target: &ide_vcs::AnnotateTarget,
    ) -> Result<ide_vcs::Annotation, String> {
        self.provider
            .annotate(&self.repo, path, target, &self.ctx)
            .map_err(|e| e.to_string())
    }

    pub(crate) fn provider_id(&self) -> &str {
        &self.repo.provider
    }

    /// Whether the provider offers `capability`.
    pub(crate) fn offers(&self, capability: Capability) -> bool {
        self.provider.offer().has(capability)
    }
}

impl Ide {
    /// A reader of revisions of the repository owning `path`, if its
    /// provider offers content (and history, when `history`).
    /// A reader of the history of the repository owning `path`, if its
    /// provider offers history (content is not needed).
    pub(crate) fn vcs_history_reader(&self, path: &Path, cancel: Cancel) -> Option<RevisionReader> {
        let (repo, provider) = self.vcs.owner_with(path, Capability::History)?;
        let ctx = self.vcs.context(self.vcs_workspace_of(&repo.root), cancel);
        Some(RevisionReader {
            repo,
            provider,
            ctx,
        })
    }

    pub(crate) fn vcs_revision_reader(
        &self,
        path: &Path,
        history: bool,
        cancel: Cancel,
    ) -> Option<RevisionReader> {
        let (repo, provider) = self.vcs.owner_with(path, Capability::Content)?;
        if history && !provider.offer().has(Capability::History) {
            return None;
        }
        let ctx = self.vcs.context(self.vcs_workspace_of(&repo.root), cancel);
        Some(RevisionReader {
            repo,
            provider,
            ctx,
        })
    }
}
