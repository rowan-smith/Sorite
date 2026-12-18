//! Three-way merge of conflicted files for every provider
//! (`sorite.vcs.conflicts`).
//!
//! A merge session belongs to one conflicted file. The provider supplies
//! the labelled base, ours and theirs (read on a background thread); the
//! result is the file itself, edited as an ordinary document, so manual
//! edits, undo, recovery and unsaved-change protection are the editor's.
//! The session lists the conflict blocks in the current text, takes one
//! side, the other or both for a block as one undoable edit, and marks the
//! file resolved through the provider only when it is saved, unchanged on
//! disk and free of conflict markers, and the sides are still the ones
//! shown (otherwise the request is stale).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use ide_vcs::diff::{self, Content, DiffLimits};
use ide_vcs::merge::{self, MarkerLabels, Region, Role, Take};
use ide_vcs::{Cancel, Capability, ConflictInfo, Label, VcsError};

use super::super::{Ide, Notice};
use super::RepoKey;
use crate::documents::DocumentId;

/// Merge sessions open at once; the oldest is closed.
pub const MAX_MERGES: usize = 8;

/// One side as the merge editor shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeSide {
    pub role: Role,
    pub label: String,
    pub detail: Option<String>,
    /// `None` when the side has no file, or it is not text.
    pub text: Option<String>,
    /// Why there is no text ("Deleted on this side", "Binary").
    pub note: Option<String>,
}

/// Lines of each side that one automatic conflict covers (for showing
/// the sides next to a block).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideRanges {
    pub base: std::ops::Range<usize>,
    pub ours: std::ops::Range<usize>,
    pub theirs: std::ops::Range<usize>,
}

/// A conflict block in the current result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeBlock {
    /// 0-based lines, `<<<<<<<` to `>>>>>>>` inclusive.
    pub lines: std::ops::Range<usize>,
    pub ours_label: String,
    pub theirs_label: String,
    pub has_base: bool,
}

/// A loaded conflict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeView {
    pub path: PathBuf,
    pub provider: String,
    pub repo_root: PathBuf,
    pub operation: Label,
    pub kind: Label,
    pub sides: Vec<MergeSide>,
    /// Whether a line merge is meaningful (every side present is text).
    pub textual: bool,
    /// The conflicts of the automatic merge, by side lines.
    pub regions: Vec<SideRanges>,
    /// The result of the automatic merge (conflicts as marker blocks).
    pub automatic: Option<String>,
    /// The open document holding the result, if any.
    pub doc: Option<DocumentId>,
    /// The document revision `blocks` were read from.
    pub revision: u64,
    pub blocks: Vec<MergeBlock>,
    /// Lines that still look like conflict markers.
    pub unresolved: Vec<usize>,
    pub resolving: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeState {
    Loading,
    Failed(String),
    Ready(Box<MergeView>),
}

struct Session {
    key: RepoKey,
    state: MergeState,
    info: Option<ConflictInfo>,
    request: u64,
    /// Document revision last reported as changed.
    notified: Option<u64>,
    cancel: Option<Cancel>,
    opened: u64,
}

/// The provider's sides with the automatic merge and its conflicts.
type Loaded = Box<(ConflictInfo, Option<(String, Vec<SideRanges>)>)>;

enum Message {
    Loaded {
        path: PathBuf,
        request: u64,
        result: Result<Loaded, VcsError>,
    },
    Resolved {
        path: PathBuf,
        key: RepoKey,
        result: Result<(), VcsError>,
    },
}

pub(crate) struct MergeSessions {
    sessions: BTreeMap<PathBuf, Session>,
    next: u64,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    changed: BTreeSet<PathBuf>,
}

impl Default for MergeSessions {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            sessions: BTreeMap::new(),
            next: 1,
            tx,
            rx,
            changed: BTreeSet::new(),
        }
    }
}

impl MergeSessions {
    pub(super) fn clear(&mut self) {
        for s in self.sessions.values() {
            if let Some(c) = &s.cancel {
                c.cancel();
            }
        }
        self.changed.extend(self.sessions.keys().cloned());
        self.sessions.clear();
    }
}

fn side_of(info: &ConflictInfo, role: Role) -> MergeSide {
    let Some(side) = info.side(role) else {
        return MergeSide {
            role,
            label: role.id().into(),
            detail: None,
            text: None,
            note: Some("Not available".into()),
        };
    };
    let (text, note) = match &side.content.content {
        Content::Text(t) => (Some(t.clone()), None),
        Content::Missing => (None, Some("No file on this side".into())),
        Content::Binary { size } => (None, Some(format!("Binary ({size} bytes)"))),
        Content::TooLarge { size } => (None, Some(format!("Too large to show ({size} bytes)"))),
    };
    MergeSide {
        role,
        label: side.label.clone(),
        detail: side.detail.clone(),
        text,
        note,
    }
}

/// The automatic merge of a textual conflict (on the worker).
fn automatic(info: &ConflictInfo, cancel: &Cancel) -> Option<(String, Vec<SideRanges>)> {
    if !info.textual() {
        return None;
    }
    let text = |r: Role| {
        info.side(r)
            .and_then(|s| s.content.content.text())
            .unwrap_or("")
            .to_owned()
    };
    let (base, ours, theirs) = (text(Role::Base), text(Role::Ours), text(Role::Theirs));
    let m = merge::merge(&base, &ours, &theirs, DiffLimits::default(), cancel).ok()?;
    let label = |r: Role| info.side(r).map(|s| s.label.clone()).unwrap_or_default();
    let rendered = merge::render(
        &base,
        &ours,
        &theirs,
        &m,
        &MarkerLabels {
            ours: label(Role::Ours),
            base: label(Role::Base),
            theirs: label(Role::Theirs),
        },
    );
    let regions = m
        .regions
        .iter()
        .filter_map(|r| match r {
            Region::Conflict { base, ours, theirs } => Some(SideRanges {
                base: base.clone(),
                ours: ours.clone(),
                theirs: theirs.clone(),
            }),
            _ => None,
        })
        .collect();
    Some((rendered, regions))
}

fn char_offset(text: &str, byte: usize) -> usize {
    text[..byte].chars().count()
}

impl Ide {
    fn document_id_for(&self, path: &Path) -> Option<DocumentId> {
        self.documents
            .iter()
            .find(|(_, d)| !d.untitled && d.path == path)
            .map(|(id, _)| *id)
    }

    /// Open the merge editor for a conflicted file (activates version
    /// control). The sides load in the background.
    pub fn vcs_open_merge(&mut self, path: &Path) -> Result<(), String> {
        self.vcs_activate();
        if self.owner_root(path).is_none() {
            return Err(format!("{} is not in an open folder", path.display()));
        }
        let (repo, _) = self
            .vcs
            .owner_with(path, Capability::Conflicts)
            .ok_or("no repository offers conflict resolution for this file")?;
        let merges = &mut self.vcs.merges;
        if !merges.sessions.contains_key(path) && merges.sessions.len() >= MAX_MERGES {
            let oldest = merges
                .sessions
                .iter()
                .min_by_key(|(_, s)| s.opened)
                .map(|(p, _)| p.clone());
            if let Some(p) = oldest {
                self.vcs_close_merge(&p);
            }
        }
        let merges = &mut self.vcs.merges;
        let opened = merges.next;
        merges.next += 1;
        merges.sessions.insert(
            path.to_path_buf(),
            Session {
                key: (repo.provider.clone(), repo.root.clone()),
                state: MergeState::Loading,
                info: None,
                request: 0,
                notified: None,
                cancel: None,
                opened,
            },
        );
        self.vcs_load_merge(path);
        Ok(())
    }

    fn vcs_load_merge(&mut self, path: &Path) {
        let Some((repo, provider)) = self.vcs.owner_with(path, Capability::Conflicts) else {
            if let Some(s) = self.vcs.merges.sessions.get_mut(path) {
                s.state = MergeState::Failed("no repository owns this file any more".into());
                self.vcs.merges.changed.insert(path.to_path_buf());
            }
            return;
        };
        let key = (repo.provider.clone(), repo.root.clone());
        let workspace = self.vcs_workspace_of(&repo.root);
        let merges = &mut self.vcs.merges;
        let request = merges.next;
        merges.next += 1;
        let Some(session) = merges.sessions.get_mut(path) else {
            return;
        };
        if let Some(c) = session.cancel.take() {
            c.cancel();
        }
        let cancel = Cancel::new();
        session.cancel = Some(cancel.clone());
        session.request = request;
        session.key = key;
        let ctx = self.vcs.context(workspace, cancel.clone());
        let tx = self.vcs.merges.tx.clone();
        let waker = self.vcs.waker.clone();
        let path = path.to_path_buf();
        let spawned = self.vcs.pool.spawn(crate::pool::Lane::VcsRead, move || {
            let result = provider.conflict(&repo, &path, &ctx).map(|info| {
                let auto = automatic(&info, &cancel);
                Box::new((info, auto))
            });
            let _ = tx.send(Message::Loaded {
                path,
                request,
                result,
            });
            waker();
        });
        if let Err(e) = spawned {
            log::warn!("merge thread: {e}");
        }
    }

    /// The merge editor's view of a file, with the conflict blocks of
    /// its current text.
    pub fn vcs_merge(&mut self, path: &Path) -> Option<MergeState> {
        let doc = self.document_id_for(path);
        let current = doc.and_then(|id| {
            let d = self.document(id)?;
            Some((id, d.revision().0, d.text.text()))
        });
        let session = self.vcs.merges.sessions.get_mut(path)?;
        if let MergeState::Ready(view) = &mut session.state {
            match current {
                Some((id, revision, text)) => {
                    if view.doc != Some(id) || view.revision != revision {
                        view.doc = Some(id);
                        view.revision = revision;
                        view.blocks = merge::blocks(&text)
                            .into_iter()
                            .map(|b| MergeBlock {
                                lines: b.lines,
                                ours_label: b.ours_label,
                                theirs_label: b.theirs_label,
                                has_base: b.base.is_some(),
                            })
                            .collect();
                        view.unresolved = merge::unresolved_lines(&text);
                    }
                }
                None => {
                    view.doc = None;
                    view.blocks.clear();
                    view.unresolved.clear();
                }
            }
        }
        Some(session.state.clone())
    }

    /// Paths with an open merge session.
    pub fn vcs_merges(&self) -> Vec<PathBuf> {
        self.vcs.merges.sessions.keys().cloned().collect()
    }

    pub fn vcs_close_merge(&mut self, path: &Path) {
        if let Some(s) = self.vcs.merges.sessions.remove(path) {
            if let Some(c) = s.cancel {
                c.cancel();
            }
            self.vcs.merges.changed.insert(path.to_path_buf());
        }
    }

    /// Keep one side, the other or both for conflict block `block` of the
    /// open result, as one undoable edit. `revision` is the document
    /// revision the person saw: refused when the text moved on.
    pub fn vcs_merge_take(
        &mut self,
        path: &Path,
        block: usize,
        take: Take,
        revision: u64,
    ) -> Result<(), String> {
        let doc = self
            .document_id_for(path)
            .ok_or("open the file to edit the result")?;
        let d = self.document(doc).ok_or("the document is closed")?;
        if d.revision().0 != revision {
            return Err("the result changed since it was shown; look again".into());
        }
        if !self.vcs.merges.sessions.contains_key(path) {
            return Err("no merge is open for this file".into());
        }
        let text = d.text.text();
        let blocks = merge::blocks(&text);
        let b = blocks
            .get(block)
            .ok_or("that conflict is not there any more")?;
        let with = merge::take(&text, b, take).map_err(|e| e.to_string())?;
        let range = char_offset(&text, b.bytes.start)..char_offset(&text, b.bytes.end);
        let title = match take {
            Take::Ours => format!("Accept {}", b.ours_label),
            Take::Theirs => format!("Accept {}", b.theirs_label),
            Take::Both => "Accept both".into(),
            Take::Base => "Accept base".into(),
        };
        self.replace_ranges(doc, vec![(range, with)], &title)?;
        self.vcs.merges.changed.insert(path.to_path_buf());
        Ok(())
    }

    /// Replace the open result with the automatic merge (resolved parts
    /// taken, conflicts as marker blocks), as one undoable edit.
    pub fn vcs_merge_reset(&mut self, path: &Path) -> Result<(), String> {
        let doc = self
            .document_id_for(path)
            .ok_or("open the file to edit the result")?;
        let Some(Session {
            state: MergeState::Ready(view),
            ..
        }) = self.vcs.merges.sessions.get(path)
        else {
            return Err("the merge is not loaded".into());
        };
        let auto = view
            .automatic
            .clone()
            .ok_or("these sides cannot be merged line by line")?;
        let d = self.document(doc).ok_or("the document is closed")?;
        let len = d.text.text().chars().count();
        self.replace_ranges(doc, vec![(0..len, auto)], "Merge automatically")?;
        self.vcs.merges.changed.insert(path.to_path_buf());
        Ok(())
    }

    /// Mark the file resolved with the saved result. Refused while it has
    /// unsaved changes or conflict markers, or when the sides changed since
    /// they were shown. Runs in the background; status is read again.
    pub fn vcs_merge_resolve(&mut self, path: &Path) -> Result<(), String> {
        let expected: Option<String> = match self.document_id_for(path) {
            Some(id) => {
                let d = self.document(id).ok_or("the document is closed")?;
                if d.is_dirty() {
                    return Err("Save the result first".into());
                }
                let text = d.text.text();
                let left = merge::unresolved_lines(&text);
                if let Some(first) = left.first() {
                    return Err(format!(
                        "{} conflict marker line(s) are left (first on line {})",
                        left.len(),
                        first + 1
                    ));
                }
                // What the save wrote (line endings and BOM as on disk),
                // not the editor's LF text.
                Some(diff::bytes_token(&d.text.to_bytes()))
            }
            None => None,
        };
        let session = self
            .vcs
            .merges
            .sessions
            .get(path)
            .ok_or("no merge is open for this file")?;
        let (MergeState::Ready(_), Some(info)) = (&session.state, &session.info) else {
            return Err("the merge is not loaded".into());
        };
        let token = info.token.clone();
        let (repo, provider) = self
            .vcs
            .owner_with(path, Capability::Conflicts)
            .ok_or("no repository owns this file any more")?;
        let key = session.key.clone();
        if self.vcs_operation_running_in(&repo.root) {
            return Err(
                "an operation is running in this repository; try again when it ends".into(),
            );
        }
        if let Some(Session {
            state: MergeState::Ready(view),
            ..
        }) = self.vcs.merges.sessions.get_mut(path)
        {
            if view.resolving {
                return Err("already marking it resolved".into());
            }
            view.resolving = true;
        }
        self.vcs.merges.changed.insert(path.to_path_buf());
        let ctx = self
            .vcs
            .context(self.vcs_workspace_of(&repo.root), Cancel::new());
        let tx = self.vcs.merges.tx.clone();
        let waker = self.vcs.waker.clone();
        let path = path.to_path_buf();
        let root = repo.root.clone();
        let lock = self.vcs.writes.begin(&root);
        self.vcs
            .pool
            .spawn(crate::pool::Lane::VcsWrite, move || {
                let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
                let result = (|| {
                    // The file on disk is what gets recorded: it must be
                    // the text that was checked.
                    let disk = diff::read_working(&path)?;
                    if let Some(expected) = &expected
                        && disk.token != *expected
                    {
                        return Err(VcsError::Stale("the file on disk".into()));
                    }
                    if let Content::Text(t) = &disk.content
                        && !merge::unresolved_lines(t).is_empty()
                    {
                        return Err(VcsError::Refused(
                            "the file still has conflict markers".into(),
                        ));
                    }
                    provider.resolve_conflict(&repo, &path, &token, &ctx)
                })();
                let _ = tx.send(Message::Resolved { path, key, result });
                waker();
            })
            .map_err(|e| {
                self.vcs.writes.end(&root);
                e.to_string()
            })?;
        Ok(())
    }

    /// Paths whose merge view changed since the last call.
    pub fn vcs_take_merge_changes(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.vcs.merges.changed)
            .into_iter()
            .collect()
    }

    /// From [`Ide::vcs_tick`].
    pub(super) fn vcs_merge_tick(&mut self) -> bool {
        let mut changed = false;
        while let Ok(message) = self.vcs.merges.rx.try_recv() {
            changed = true;
            match message {
                Message::Loaded {
                    path,
                    request,
                    result,
                } => {
                    let Some(s) = self.vcs.merges.sessions.get_mut(&path) else {
                        continue;
                    };
                    if s.request != request {
                        continue;
                    }
                    s.cancel = None;
                    match result {
                        Ok(loaded) => {
                            let (info, auto) = *loaded;
                            let (automatic, regions) = match auto {
                                Some((text, regions)) => (Some(text), regions),
                                None => (None, Vec::new()),
                            };
                            s.state = MergeState::Ready(Box::new(MergeView {
                                path: path.clone(),
                                provider: s.key.0.clone(),
                                repo_root: s.key.1.clone(),
                                operation: info.operation.clone(),
                                kind: info.kind.clone(),
                                sides: [Role::Base, Role::Ours, Role::Theirs]
                                    .iter()
                                    .map(|r| side_of(&info, *r))
                                    .collect(),
                                textual: info.textual(),
                                regions,
                                automatic,
                                doc: None,
                                revision: u64::MAX,
                                blocks: Vec::new(),
                                unresolved: Vec::new(),
                                resolving: false,
                            }));
                            s.info = Some(info);
                        }
                        Err(e) => {
                            s.state = MergeState::Failed(e.to_string());
                            s.info = None;
                        }
                    }
                    self.vcs.merges.changed.insert(path);
                }
                Message::Resolved { path, key, result } => {
                    self.vcs.writes.end(&key.1);
                    let name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    match result {
                        Ok(()) => {
                            self.notices
                                .push(Notice::Info(format!("{name}: marked resolved")));
                            self.vcs_close_merge(&path);
                        }
                        Err(e) => {
                            self.notices
                                .push(Notice::Error(format!("Resolve {name}: {e}")));
                            if let Some(Session {
                                state: MergeState::Ready(view),
                                ..
                            }) = self.vcs.merges.sessions.get_mut(&path)
                            {
                                view.resolving = false;
                            }
                            if matches!(e, VcsError::Stale(_)) {
                                self.vcs_load_merge(&path);
                            }
                            self.vcs.merges.changed.insert(path);
                        }
                    }
                    self.vcs.diffs.bump_epoch(&key);
                    self.vcs.dirty.insert(key);
                    self.vcs.refresh_at = Some(std::time::Instant::now());
                }
            }
        }
        // Documents edited since: their blocks changed.
        let revisions: Vec<(PathBuf, Option<u64>)> = self
            .vcs
            .merges
            .sessions
            .keys()
            .map(|p| {
                let rev = self
                    .document_id_for(p)
                    .and_then(|id| self.document(id))
                    .map(|d| d.revision().0);
                (p.clone(), rev)
            })
            .collect();
        for (p, rev) in revisions {
            let s = self.vcs.merges.sessions.get_mut(&p).expect("listed");
            if s.notified != rev {
                s.notified = rev;
                self.vcs.merges.changed.insert(p);
                changed = true;
            }
        }
        changed
    }

    /// Whether any merge is loading, reloading or resolving (tests).
    pub fn vcs_merge_busy(&self) -> bool {
        self.vcs.merges.sessions.values().any(|s| {
            s.cancel.is_some()
                || match &s.state {
                    MergeState::Loading => true,
                    MergeState::Ready(v) => v.resolving,
                    MergeState::Failed(_) => false,
                }
        })
    }
}
