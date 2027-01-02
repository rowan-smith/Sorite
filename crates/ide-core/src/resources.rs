//! File and folder operations as checked, undoable transactions.
//!
//! A resource transaction is an ordered list of operations (create, create
//! folder, move/rename, copy/duplicate, delete) that is checked as a whole
//! before anything runs, the same way text proposals are:
//!
//! - every path is inside a workspace root (never a root itself), names
//!   are plain, links are never followed;
//! - nothing is overwritten: a target must not exist, counting what
//!   earlier operations of the same transaction create or remove;
//! - unsaved buffers are protected: deleting refuses while a document
//!   inside has unsaved changes unless the caller explicitly discards
//!   them, copying refuses while the source has unsaved changes (the copy
//!   would silently miss them), and nothing runs while a save is in flight;
//! - a reviewed transaction applies only if each source is still the
//!   version (size and modification time) the review showed.
//!
//! The operations then run in order on one background worker, which checks
//! each source again just before touching it and stops at the first
//! failure. Completed steps stay done and are reported with the failure,
//! so the user sees a partial result and can undo it. Undo reverses the
//! completed steps newest first, each only if what it created is unchanged
//! since. A deleted file comes back when it was part of a proposal and not
//! too large ([`MAX_KEPT_FILE`]); otherwise local history keeps a copy when
//! it is on for the folder.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use super::{Ide, IdeEvent, Notice, PendingJob};
use crate::background::{Busy, Job};
use crate::transaction::Conflict;

/// Operations in one transaction.
pub const MAX_RESOURCE_OPS: usize = 1_000;
/// Entries a folder copy may create.
pub const MAX_COPY_ENTRIES: usize = 10_000;
/// Bytes a copy may write, all files together.
pub const MAX_COPY_BYTES: u64 = 512 * 1024 * 1024;
/// The largest file whose content is kept when a proposal deletes it, and
/// all of those together. The oldest give way.
pub const MAX_KEPT_FILE: u64 = 16 * 1024 * 1024;
pub const MAX_KEPT: u64 = 64 * 1024 * 1024;
/// The largest text that [`ResourceOp::Write`] writes or replaces.
pub const MAX_WRITTEN: u64 = 16 * 1024 * 1024;
/// Resource transactions kept for undo.
const MAX_RECORDS: usize = 32;

/// One file or folder operation.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ResourceOp {
    /// An empty file.
    CreateFile {
        path: PathBuf,
    },
    CreateFolder {
        path: PathBuf,
    },
    /// The whole text of a file: a new one, or in place of a text file that
    /// is there. What it held is kept for undo.
    Write {
        path: PathBuf,
        text: String,
    },
    /// Rename or move a file or folder; open documents follow.
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    /// Copy (duplicate) a file or folder.
    Copy {
        from: PathBuf,
        to: PathBuf,
    },
    /// Delete for good (local history keeps a copy when on).
    Delete {
        path: PathBuf,
        /// Close documents inside even if they have unsaved changes.
        discard_unsaved: bool,
    },
}

impl ResourceOp {
    pub fn describe(&self) -> String {
        let name = |p: &Path| p.display().to_string();
        match self {
            ResourceOp::CreateFile { path } => format!("Create file {}", name(path)),
            ResourceOp::CreateFolder { path } => format!("Create folder {}", name(path)),
            ResourceOp::Write { path, .. } => format!("Write {}", name(path)),
            ResourceOp::Move { from, to } => format!("Move {} to {}", name(from), name(to)),
            ResourceOp::Copy { from, to } => format!("Copy {} to {}", name(from), name(to)),
            ResourceOp::Delete { path, .. } => format!("Delete {}", name(path)),
        }
    }
}

/// The version of an entry a check saw: kind, size and modification time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stamp {
    is_dir: bool,
    len: u64,
    modified: Option<SystemTime>,
}

pub(crate) fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::symlink_metadata(path).ok()?;
    Some(Stamp {
        is_dir: meta.is_dir(),
        len: if meta.is_dir() { 0 } else { meta.len() },
        modified: meta.modified().ok(),
    })
}

/// One operation after preflight, as shown for review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourcePreview {
    pub op: ResourceOp,
    pub description: String,
    /// The source as checked (moves, copies, deletes).
    pub basis: Option<Stamp>,
    /// Open documents the operation moves or closes.
    pub documents: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceTxnId(pub u64);

/// What a resource job does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Mode {
    Do,
    /// The user's undo of a finished transaction.
    Undo,
    /// A proposal's rollback: step index to operation index.
    Rollback(Vec<usize>),
}

/// What a completed step created, to check before undoing it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Done {
    Created {
        path: PathBuf,
        stamp: Option<Stamp>,
    },
    Moved {
        from: PathBuf,
        to: PathBuf,
    },
    /// Every entry the copy created, relative to `to`, with its stamp.
    Copied {
        to: PathBuf,
        entries: Vec<(PathBuf, Stamp)>,
    },
    /// A file that was written, with the text before (`None`: it was not
    /// there).
    Written {
        path: PathBuf,
        stamp: Option<Stamp>,
        before: Option<String>,
    },
    Deleted {
        path: PathBuf,
        /// What the file held, while this session can bring it back.
        #[serde(skip)]
        kept: Option<Kept>,
    },
}

/// A deleted file's content.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Kept {
    bytes: std::sync::Arc<[u8]>,
    permissions: fs::Permissions,
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Kept({} bytes)", self.bytes.len())
    }
}

impl Kept {
    /// A regular file that is small enough.
    fn of(path: &Path) -> Option<Self> {
        let permissions = fs::symlink_metadata(path).ok()?.permissions();
        let (bytes, _) = crate::fsio::read_bounded(path, MAX_KEPT_FILE as usize).ok()?;
        Some(Self {
            bytes: bytes.into(),
            permissions,
        })
    }

    fn put_back(&self, path: &Path) -> io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        io::Write::write_all(&mut file, &self.bytes)?;
        file.set_permissions(self.permissions.clone())?;
        file.sync_all()
    }
}

impl Done {
    /// A deletion that nothing can bring back.
    fn is_lost(&self) -> bool {
        matches!(self, Done::Deleted { kept: None, .. })
    }
}

/// Write `text` as the whole of `path`. What is there must be a text file.
fn write_whole(path: &Path, text: &str) -> Result<Option<String>, String> {
    let there = match fs::symlink_metadata(path) {
        Ok(meta) => {
            let (bytes, _) =
                crate::fsio::read_bounded(path, MAX_WRITTEN as usize).map_err(|e| e.to_string())?;
            let before = String::from_utf8(bytes)
                .map_err(|_| format!("{} is not a text file", path.display()))?;
            Some((before, meta.permissions()))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(describe(&e)),
    };
    let Some((before, permissions)) = there else {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| describe(&e))?;
        io::Write::write_all(&mut file, text.as_bytes()).map_err(|e| describe(&e))?;
        file.sync_all().map_err(|e| describe(&e))?;
        return Ok(None);
    };
    crate::fsio::replace_file_as(path, text.as_bytes(), permissions).map_err(|e| describe(&e))?;
    Ok(Some(before))
}

/// A resource transaction and how it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceRecord {
    pub id: ResourceTxnId,
    pub title: String,
    pub ops: Vec<ResourceOp>,
    /// Steps completed (all of them on success).
    pub completed: usize,
    /// The step that failed, and why.
    pub failed: Option<(usize, String)>,
    pub running: bool,
    pub undone: bool,
    done: Vec<Done>,
    /// Set when the operations belong to a proposal (ADR 0058): a failure
    /// rolls back what was done, and every operation reports its outcome.
    pub(crate) proposal: Option<ProposalLink>,
    /// Per operation, for a proposal's operations (empty otherwise).
    pub outcomes: Vec<crate::proposals::OpOutcome>,
}

/// How a resource transaction belongs to a proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProposalLink {
    /// The text part, undone too when the operations roll back.
    pub(crate) text: Option<crate::transaction::TransactionId>,
    /// The journal entry in the recovery store.
    pub(crate) journal: Option<PathBuf>,
}

impl ResourceRecord {
    /// The change that these file operations belong to.
    pub(crate) fn of_text(&self) -> Option<crate::transaction::TransactionId> {
        self.proposal.as_ref()?.text
    }

    /// Whether undo can reverse something (a deletion on its own cannot).
    pub fn undoable(&self) -> bool {
        !self.running && !self.undone && self.done.iter().any(|d| !d.is_lost())
    }
}

#[derive(Debug, Default)]
pub(crate) struct ResourceState {
    records: Vec<ResourceRecord>,
    next: u64,
    /// Changes with every record change.
    version: u64,
}

/// A step for the worker.
#[derive(Debug)]
pub(crate) enum Step {
    Do {
        op: ResourceOp,
        /// The source must still be this version.
        basis: Option<Stamp>,
        /// Boxed: much larger than the other fields (on Windows it made
        /// every step several times the size of an undo step).
        history: Option<Box<super::history::DeleteCapture>>,
        /// Keep what a deleted file held.
        keep: bool,
    },
    Undo(Done),
}

pub(crate) struct ResourceJob {
    steps: Vec<Step>,
    /// Run every step whatever earlier ones did (a rollback); otherwise
    /// stop at the first failure.
    keep_going: bool,
    /// The proposal's journal entry: a progress marker is written after
    /// each step.
    journal: Option<crate::proposals::JournalWriter>,
    /// Test fault injection: called before each step; an error fails it.
    hook: Option<crate::proposals::FaultHook>,
}

impl std::fmt::Debug for ResourceJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResourceJob")
            .field("steps", &self.steps)
            .field("keep_going", &self.keep_going)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(crate) struct ResourceOutcome {
    pub(crate) done: Vec<Done>,
    pub(crate) failed: Option<(usize, String)>,
    /// Every step's result, in order (all of them for `keep_going`).
    pub(crate) results: Vec<Result<(), String>>,
    /// The job stopped without finishing (test: a simulated crash).
    pub(crate) abandoned: bool,
}

fn describe(err: &io::Error) -> String {
    crate::fsio::describe(err)
}

impl ResourceJob {
    pub(crate) fn run(self) -> ResourceOutcome {
        let mut done = Vec::new();
        let mut failed = None;
        let mut results = Vec::new();
        let mut journal = self.journal;
        for (index, step) in self.steps.into_iter().enumerate() {
            let injected = match &self.hook {
                Some(hook) => match hook(index, self.keep_going) {
                    crate::proposals::Fault::None => None,
                    crate::proposals::Fault::Fail(message) => Some(message),
                    crate::proposals::Fault::Crash => {
                        // The process "dies" here: no marker, no report.
                        return ResourceOutcome {
                            done,
                            failed: None,
                            results,
                            abandoned: true,
                        };
                    }
                },
                None => None,
            };
            let result = match injected {
                Some(message) => Err(message),
                None => run_step(step),
            };
            if let Some(journal) = journal.as_mut() {
                journal.step(index, &result);
            }
            match result {
                Ok(d) => {
                    done.push(d);
                    results.push(Ok(()));
                }
                Err(message) => {
                    results.push(Err(message.clone()));
                    if failed.is_none() {
                        failed = Some((index, message));
                    }
                    if !self.keep_going {
                        break;
                    }
                }
            }
        }
        ResourceOutcome {
            done,
            failed,
            results,
            abandoned: false,
        }
    }
}

fn run_step(step: Step) -> Result<Done, String> {
    match step {
        Step::Do {
            op,
            basis,
            history,
            keep,
        } => {
            if let (Some(basis), Some(source)) = (basis, source_of(&op))
                && stamp(source) != Some(basis)
            {
                return Err(format!("{} changed since it was checked", source.display()));
            }
            match op {
                ResourceOp::CreateFile { path } => {
                    fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&path)
                        .map_err(|e| describe(&e))?;
                    Ok(Done::Created {
                        stamp: stamp(&path),
                        path,
                    })
                }
                ResourceOp::CreateFolder { path } => {
                    fs::create_dir(&path).map_err(|e| describe(&e))?;
                    Ok(Done::Created {
                        stamp: stamp(&path),
                        path,
                    })
                }
                ResourceOp::Move { from, to } => {
                    super::fileops::rename_no_replace(&from, &to).map_err(|e| describe(&e))?;
                    Ok(Done::Moved { from, to })
                }
                ResourceOp::Copy { from, to } => {
                    let entries = copy_tree(&from, &to)?;
                    Ok(Done::Copied { to, entries })
                }
                ResourceOp::Write { path, text } => {
                    let before = write_whole(&path, &text)?;
                    Ok(Done::Written {
                        stamp: stamp(&path),
                        path,
                        before,
                    })
                }
                ResourceOp::Delete { path, .. } => {
                    let kept = if keep { Kept::of(&path) } else { None };
                    if let Some(capture) = history {
                        capture.run(&path);
                    }
                    super::fileops::FileOp::Delete(path.clone()).run()?;
                    Ok(Done::Deleted { path, kept })
                }
            }
        }
        Step::Undo(done) => undo_step(&done).map(|()| done),
    }
}

fn source_of(op: &ResourceOp) -> Option<&Path> {
    match op {
        ResourceOp::Move { from, .. } | ResourceOp::Copy { from, .. } => Some(from),
        ResourceOp::Delete { path, .. } | ResourceOp::Write { path, .. } => Some(path),
        _ => None,
    }
}

/// Copy a file or folder without following links and without replacing
/// anything; returns what was created. On failure, what this copy created
/// so far is removed again.
fn copy_tree(from: &Path, to: &Path) -> Result<Vec<(PathBuf, Stamp)>, String> {
    let mut created: Vec<(PathBuf, Stamp)> = Vec::new();
    let mut bytes = 0u64;
    let result = (|| -> Result<(), String> {
        let mut stack = vec![PathBuf::new()];
        while let Some(rel) = stack.pop() {
            let source = if rel.as_os_str().is_empty() {
                from.to_path_buf()
            } else {
                from.join(&rel)
            };
            let target = if rel.as_os_str().is_empty() {
                to.to_path_buf()
            } else {
                to.join(&rel)
            };
            let meta = fs::symlink_metadata(&source).map_err(|e| describe(&e))?;
            if created.len() >= MAX_COPY_ENTRIES {
                return Err(format!("more than {MAX_COPY_ENTRIES} entries to copy"));
            }
            if meta.is_dir() {
                fs::create_dir(&target).map_err(|e| describe(&e))?;
                created.push((rel.clone(), stamp(&target).ok_or("copy vanished")?));
                let mut children: Vec<_> = fs::read_dir(&source)
                    .map_err(|e| describe(&e))?
                    .flatten()
                    .map(|e| rel.join(e.file_name()))
                    .collect();
                children.sort();
                stack.extend(children.into_iter().rev());
            } else if meta.is_file() {
                bytes += meta.len();
                if bytes > MAX_COPY_BYTES {
                    return Err("the copy is larger than 512 MiB".into());
                }
                let mut input = crate::fsio::open_no_follow_file(&source)
                    .map_err(|e| format!("{}: {e}", source.display()))?;
                let mut output = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)
                    .map_err(|e| describe(&e))?;
                created.push((
                    rel.clone(),
                    Stamp {
                        is_dir: false,
                        len: 0,
                        modified: None,
                    },
                ));
                io::copy(&mut input, &mut output).map_err(|e| describe(&e))?;
                output.sync_all().map_err(|e| describe(&e))?;
                drop(output);
                let last = created.last_mut().expect("pushed");
                last.1 = stamp(&target).ok_or("copy vanished")?;
            }
            // Links and special files are not copied (never followed).
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(created),
        Err(message) => {
            // Remove the partial copy, newest first, only what it created.
            for (rel, _) in created.iter().rev() {
                let path = if rel.as_os_str().is_empty() {
                    to.to_path_buf()
                } else {
                    to.join(rel)
                };
                let _ = fs::remove_file(&path).or_else(|_| fs::remove_dir(&path));
            }
            Err(message)
        }
    }
}

pub(crate) fn undo_step(done: &Done) -> Result<(), String> {
    let changed = |p: &Path| format!("{} changed since; it was left as it is", p.display());
    match done {
        Done::Created { path, stamp: s } => {
            let is_dir = s.is_some_and(|s| s.is_dir);
            let now = stamp(path);
            // A folder's time changes as its entries come and go; it is
            // removed only once empty.
            let same = if is_dir {
                now.is_some_and(|n| n.is_dir)
            } else {
                now == *s
            };
            if !same {
                return Err(changed(path));
            }
            if is_dir {
                fs::remove_dir(path)
                    .map_err(|_| format!("{} is not empty; it was left as it is", path.display()))
            } else {
                fs::remove_file(path).map_err(|e| describe(&e))
            }
        }
        Done::Moved { from, to } => {
            super::fileops::rename_no_replace(to, from).map_err(|e| describe(&e))
        }
        Done::Copied { to, entries } => {
            for (rel, s) in entries {
                let path = if rel.as_os_str().is_empty() {
                    to.clone()
                } else {
                    to.join(rel)
                };
                // Folders change when their files go; check files only.
                if !s.is_dir && stamp(&path) != Some(*s) {
                    return Err(changed(&path));
                }
            }
            if entries.len() < count_entries(to) {
                return Err(format!(
                    "{} has new entries since the copy; it was left as it is",
                    to.display()
                ));
            }
            for (rel, s) in entries.iter().rev() {
                let path = if rel.as_os_str().is_empty() {
                    to.clone()
                } else {
                    to.join(rel)
                };
                if s.is_dir {
                    fs::remove_dir(&path).map_err(|e| describe(&e))?;
                } else {
                    fs::remove_file(&path).map_err(|e| describe(&e))?;
                }
            }
            Ok(())
        }
        Done::Written {
            path,
            stamp: s,
            before,
        } => {
            if stamp(path) != *s {
                return Err(changed(path));
            }
            match before {
                Some(text) => write_whole(path, text).map(|_| ()),
                None => fs::remove_file(path).map_err(|e| describe(&e)),
            }
        }
        Done::Deleted {
            path,
            kept: Some(kept),
        } => kept.put_back(path).map_err(|e| describe(&e)),
        Done::Deleted { path, kept: None } => Err(format!(
            "{} was deleted; recover it from local history",
            path.display()
        )),
    }
}

fn count_entries(path: &Path) -> usize {
    let mut n = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        n += 1;
        if n > MAX_COPY_ENTRIES + 1 {
            break;
        }
        if fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir())
            && let Ok(read) = fs::read_dir(&p)
        {
            stack.extend(read.flatten().map(|e| e.path()));
        }
    }
    n
}

/// Let go of the oldest kept content above [`MAX_KEPT`].
fn bound_kept(records: &mut [ResourceRecord]) {
    let mut all = 0;
    for done in records.iter_mut().rev().flat_map(|r| r.done.iter_mut()) {
        if let Done::Deleted { kept, .. } = done
            && let Some(content) = kept
        {
            all += content.bytes.len() as u64;
            if all > MAX_KEPT {
                *kept = None;
            }
        }
    }
}

fn plain_name(name: &std::ffi::OsStr) -> bool {
    let text = name.to_string_lossy();
    !text.is_empty() && text.trim() == text && !text.contains(['/', '\\'])
}

/// The paths a simulated sequence has created or removed so far.
#[derive(Default)]
struct Simulated {
    /// Entries created on their own (new files and folders).
    created: Vec<PathBuf>,
    /// Trees placed by a move or copy: (destination, source).
    trees: Vec<(PathBuf, PathBuf)>,
    removed: Vec<PathBuf>,
}

impl Simulated {
    fn exists(&self, path: &Path) -> bool {
        if self.created.iter().any(|c| c == path) {
            return true;
        }
        for (to, from) in self.trees.iter().rev() {
            if let Ok(rel) = path.strip_prefix(to) {
                return rel.as_os_str().is_empty() || fs::symlink_metadata(from.join(rel)).is_ok();
            }
        }
        if self.removed.iter().any(|r| path.starts_with(r)) {
            return false;
        }
        fs::symlink_metadata(path).is_ok()
    }

    /// Whether a folder exists only in the simulation so far.
    fn is_planned(&self, path: &Path) -> bool {
        self.created.iter().any(|c| c == path)
            || self.trees.iter().any(|(to, _)| path.starts_with(to))
    }

    /// Whether a path was removed by an earlier step.
    fn is_gone(&self, path: &Path) -> bool {
        !self.is_planned(path) && self.removed.iter().any(|r| path.starts_with(r))
    }

    fn remove(&mut self, path: &Path) {
        self.removed.push(path.to_path_buf());
        self.created.retain(|c| !c.starts_with(path));
        self.trees.retain(|(to, _)| !to.starts_with(path));
    }
}

impl Ide {
    /// A path for a new entry: its parent is an existing (or earlier
    /// created) folder inside a root, its name is plain.
    fn resource_target(&self, path: &Path, sim: &Simulated) -> Result<PathBuf, Conflict> {
        let label = path.display().to_string();
        let name = match path.components().next_back() {
            Some(Component::Normal(name)) if plain_name(name) => name.to_owned(),
            _ => {
                return Err(Conflict::NotRegular {
                    target: label,
                    kind: "not a valid name".into(),
                });
            }
        };
        let parent = path
            .parent()
            .ok_or_else(|| Conflict::OutsideWorkspace(label.clone()))?;
        if sim.is_gone(parent) {
            return Err(Conflict::OutsideWorkspace(label));
        }
        let parent = if sim.is_planned(parent) {
            parent.to_path_buf()
        } else {
            crate::workspace::canonicalize(parent)
                .map_err(|_| Conflict::OutsideWorkspace(label.clone()))?
        };
        let target = parent.join(name);
        if self.owner_root(&target).is_none() || self.roots.iter().any(|r| r.root() == target) {
            return Err(Conflict::OutsideWorkspace(label));
        }
        if sim.exists(&target) {
            return Err(Conflict::Exists(label));
        }
        Ok(target)
    }

    /// An existing entry inside a root (not a root), not followed if a
    /// link.
    fn resource_source(&self, path: &Path, sim: &Simulated) -> Result<PathBuf, Conflict> {
        let label = path.display().to_string();
        let name = match path.components().next_back() {
            Some(Component::Normal(name)) => name.to_owned(),
            _ => return Err(Conflict::OutsideWorkspace(label)),
        };
        let parent = path
            .parent()
            .ok_or_else(|| Conflict::OutsideWorkspace(label.clone()))?;
        let parent = if sim.is_planned(parent) {
            parent.to_path_buf()
        } else {
            crate::workspace::canonicalize(parent)
                .map_err(|_| Conflict::OutsideWorkspace(label.clone()))?
        };
        let source = parent.join(name);
        if self.roots.iter().any(|r| r.root() == source) {
            return Err(Conflict::NotRegular {
                target: label,
                kind: "a workspace folder; remove it from the workspace instead".into(),
            });
        }
        if self.owner_root(&source).is_none() {
            return Err(Conflict::OutsideWorkspace(label));
        }
        if !sim.exists(&source) {
            return Err(Conflict::Unreadable {
                target: label,
                message: "it does not exist".into(),
            });
        }
        Ok(source)
    }

    /// Check a sequence of operations without changing anything.
    pub fn preview_resources(
        &self,
        ops: &[ResourceOp],
    ) -> Result<Vec<ResourcePreview>, Vec<Conflict>> {
        if self.roots.is_empty() {
            return Err(vec![Conflict::NoWorkspace("file operations".into())]);
        }
        if ops.is_empty() || ops.len() > MAX_RESOURCE_OPS {
            return Err(vec![Conflict::TooLarge(format!(
                "a file operation needs 1 to {MAX_RESOURCE_OPS} steps"
            ))]);
        }
        let mut sim = Simulated::default();
        let mut previews = Vec::new();
        let mut conflicts = Vec::new();
        let docs_under = |p: &Path| -> Vec<&super::OpenDocument> {
            self.documents
                .values()
                .filter(|d| d.path.starts_with(p))
                .collect()
        };
        for op in ops {
            let checked = (|| -> Result<ResourcePreview, Conflict> {
                let mut documents = 0;
                let (op, basis) = match op {
                    ResourceOp::CreateFile { path } | ResourceOp::CreateFolder { path } => {
                        let path = self.resource_target(path, &sim)?;
                        sim.created.push(path.clone());
                        let op = match op {
                            ResourceOp::CreateFile { .. } => ResourceOp::CreateFile { path },
                            _ => ResourceOp::CreateFolder { path },
                        };
                        (op, None)
                    }
                    ResourceOp::Move { from, to } | ResourceOp::Copy { from, to } => {
                        let from = self.resource_source(from, &sim)?;
                        let to = self.resource_target(to, &sim)?;
                        if to.starts_with(&from) {
                            return Err(Conflict::NotRegular {
                                target: to.display().to_string(),
                                kind: "inside what it would copy or move".into(),
                            });
                        }
                        let is_copy = matches!(op, ResourceOp::Copy { .. });
                        for doc in docs_under(&from) {
                            if self.is_saving(doc.id) {
                                return Err(Conflict::Unsaved(format!(
                                    "{} (a save is in flight)",
                                    doc.file_name()
                                )));
                            }
                            if is_copy && doc.is_dirty() {
                                // The copy would silently miss the edits.
                                return Err(Conflict::Unsaved(doc.file_name()));
                            }
                            documents += 1;
                        }
                        let basis = stamp(&from);
                        if !is_copy {
                            sim.remove(&from);
                        }
                        sim.trees.push((to.clone(), from.clone()));
                        let op = if is_copy {
                            ResourceOp::Copy { from, to }
                        } else {
                            ResourceOp::Move { from, to }
                        };
                        (op, basis)
                    }
                    ResourceOp::Write { path, text } => {
                        if text.len() as u64 > MAX_WRITTEN {
                            return Err(Conflict::TooLarge(path.display().to_string()));
                        }
                        let path = if sim.exists(path) {
                            self.resource_source(path, &sim)?
                        } else {
                            self.resource_target(path, &sim)?
                        };
                        let basis = if sim.is_planned(&path) {
                            None
                        } else {
                            stamp(&path)
                        };
                        if let Ok(meta) = fs::symlink_metadata(&path)
                            && !meta.is_file()
                        {
                            return Err(Conflict::NotRegular {
                                target: path.display().to_string(),
                                kind: "not a regular file".into(),
                            });
                        }
                        for doc in docs_under(&path) {
                            if doc.is_dirty() || self.is_saving(doc.id) {
                                return Err(Conflict::Unsaved(doc.file_name()));
                            }
                            documents += 1;
                        }
                        sim.created.push(path.clone());
                        let text = text.clone();
                        (ResourceOp::Write { path, text }, basis)
                    }
                    ResourceOp::Delete {
                        path,
                        discard_unsaved,
                    } => {
                        let path = self.resource_source(path, &sim)?;
                        for doc in docs_under(&path) {
                            if self.is_saving(doc.id) {
                                return Err(Conflict::Unsaved(format!(
                                    "{} (a save is in flight)",
                                    doc.file_name()
                                )));
                            }
                            if doc.is_dirty() && !discard_unsaved {
                                return Err(Conflict::Unsaved(doc.file_name()));
                            }
                            documents += 1;
                        }
                        let basis = stamp(&path);
                        sim.remove(&path);
                        (
                            ResourceOp::Delete {
                                path,
                                discard_unsaved: *discard_unsaved,
                            },
                            basis,
                        )
                    }
                };
                Ok(ResourcePreview {
                    description: op.describe(),
                    op,
                    basis,
                    documents,
                })
            })();
            match checked {
                Ok(p) => previews.push(p),
                Err(c) => conflicts.push(c),
            }
        }
        if conflicts.is_empty() {
            Ok(previews)
        } else {
            Err(conflicts)
        }
    }

    /// Run a sequence of operations in the background, after checking it
    /// again. With `reviewed`, every step and source must be exactly what
    /// the review showed. Results arrive through [`Ide::poll`]; the record
    /// is in [`Ide::resource_transactions`].
    pub fn apply_resources(
        &mut self,
        title: &str,
        ops: &[ResourceOp],
        reviewed: Option<&[ResourcePreview]>,
    ) -> Result<ResourceTxnId, Vec<Conflict>> {
        let previews = self.preview_resources(ops)?;
        if let Some(reviewed) = reviewed
            && reviewed != previews.as_slice()
        {
            let stale: Vec<Conflict> = previews
                .iter()
                .zip(reviewed.iter().map(Some).chain(std::iter::repeat(None)))
                .filter(|(now, then)| Some(*now) != *then)
                .map(|(now, _)| Conflict::Stale(now.description.clone()))
                .collect();
            return Err(if stale.is_empty() {
                vec![Conflict::Stale(title.to_owned())]
            } else {
                stale
            });
        }
        self.start_resources(title, previews, None, None)
    }

    /// Start the checked steps of `previews` as a new record.
    fn start_resources(
        &mut self,
        title: &str,
        previews: Vec<ResourcePreview>,
        proposal: Option<ProposalLink>,
        text: Option<String>,
    ) -> Result<ResourceTxnId, Vec<Conflict>> {
        let steps: Vec<Step> = previews
            .iter()
            .map(|p| Step::Do {
                history: match &p.op {
                    ResourceOp::Delete { path, .. } => self.history_delete_plan(path).map(Box::new),
                    _ => None,
                },
                op: p.op.clone(),
                basis: p.basis,
                keep: proposal.is_some(),
            })
            .collect();
        self.resources.next += 1;
        let id = ResourceTxnId(self.resources.next);
        let mut proposal = proposal;
        let journal = match proposal.as_mut() {
            Some(link) => {
                let kept: Vec<bool> = steps
                    .iter()
                    .map(|s| {
                        matches!(
                            s,
                            Step::Do {
                                history: Some(_),
                                ..
                            }
                        )
                    })
                    .collect();
                let writer = self
                    .create_journal(id, title, &previews, &kept, text)
                    .map_err(|e| {
                        vec![Conflict::Unreadable {
                            target: title.to_owned(),
                            message: e,
                        }]
                    })?;
                link.journal = Some(writer.path().to_path_buf());
                Some(writer)
            }
            None => None,
        };
        let hook = proposal.as_ref().and_then(|_| self.fault_hook());
        let journal_path = proposal.as_ref().and_then(|l| l.journal.clone());
        if let Err(e) = self.submit_job(id, steps, Mode::Do, journal, hook) {
            if let Some(path) = journal_path {
                self.remove_journal(&path, true);
            }
            return Err(vec![Conflict::TooLarge(e.to_string())]);
        }
        if self.resources.records.len() >= MAX_RECORDS {
            self.resources.records.remove(0);
        }
        self.resources.version += 1;
        self.mark(crate::invalidations::Invalidation::History);
        let count = previews.len();
        self.resources.records.push(ResourceRecord {
            id,
            title: title.to_owned(),
            ops: previews.into_iter().map(|p| p.op).collect(),
            completed: 0,
            failed: None,
            running: true,
            undone: false,
            done: Vec::new(),
            outcomes: if proposal.is_some() {
                vec![crate::proposals::OpOutcome::Pending; count]
            } else {
                Vec::new()
            },
            proposal,
        });
        let mut spec = crate::notifications::NotificationSpec::new(
            crate::notifications::NotificationLevel::Info,
            crate::notifications::NotificationSource::Subsystem("files"),
            title,
            "Running",
        );
        spec.progress = Some(crate::notifications::NotificationProgress {
            fraction: Some(0.0),
            cancellable: false,
            steps: Vec::new(),
        });
        self.notify_operation(spec, Some(crate::notifications::Operation::Files(id)));
        Ok(id)
    }

    /// A proposal's operations (ADR 0058), checked by the caller against
    /// the review: journalled, and rolled back on failure.
    pub(crate) fn start_linked_resources(
        &mut self,
        title: &str,
        ops: &[ResourceOp],
        reviewed: &[ResourcePreview],
        text: crate::transaction::TransactionId,
        text_summary: Option<String>,
    ) -> Result<ResourceTxnId, Vec<Conflict>> {
        let previews = self.preview_resources(ops)?;
        // The text edits may have opened documents under these paths since
        // the review; the operations and their sources must be the same.
        let same = previews.len() == reviewed.len()
            && previews
                .iter()
                .zip(reviewed)
                .all(|(a, b)| a.op == b.op && a.basis == b.basis);
        if !same {
            return Err(vec![Conflict::Stale(title.to_owned())]);
        }
        self.start_resources(
            title,
            previews,
            Some(ProposalLink {
                text: Some(text),
                journal: None,
            }),
            text_summary,
        )
    }

    /// Roll back the `applied` steps (operation index, what it did) of an
    /// interrupted change, newest first, marking the journal at `journal`.
    pub(crate) fn start_rollback(
        &mut self,
        title: &str,
        ops: Vec<ResourceOp>,
        applied: Vec<(usize, Done)>,
        journal: &Path,
    ) -> Result<ResourceTxnId, String> {
        let mut map = Vec::new();
        let mut steps = Vec::new();
        let mut outcomes =
            vec![crate::proposals::OpOutcome::NotApplied("not run".into()); ops.len()];
        for (index, done) in applied.iter().rev() {
            outcomes[*index] = crate::proposals::OpOutcome::Applied;
            if done.is_lost() {
                outcomes[*index] = crate::proposals::OpOutcome::NotRolledBack(
                    "deleted; recover it from local history".into(),
                );
                continue;
            }
            map.push(*index);
            steps.push(Step::Undo(done.clone()));
        }
        self.resources.next += 1;
        let id = ResourceTxnId(self.resources.next);
        let writer = self.rollback_journal(journal, map.clone());
        let hook = self.fault_hook();
        self.submit_job(id, steps, Mode::Rollback(map), writer, hook)
            .map_err(|e| e.to_string())?;
        if self.resources.records.len() >= MAX_RECORDS {
            self.resources.records.remove(0);
        }
        self.resources.version += 1;
        self.mark(crate::invalidations::Invalidation::History);
        self.resources.records.push(ResourceRecord {
            id,
            title: title.to_owned(),
            ops,
            completed: 0,
            failed: None,
            running: true,
            undone: false,
            done: applied.into_iter().map(|(_, d)| d).collect(),
            outcomes,
            proposal: Some(ProposalLink {
                text: None,
                journal: Some(journal.to_path_buf()),
            }),
        });
        Ok(id)
    }

    fn submit_job(
        &mut self,
        id: ResourceTxnId,
        steps: Vec<Step>,
        mode: Mode,
        journal: Option<crate::proposals::JournalWriter>,
        hook: Option<crate::proposals::FaultHook>,
    ) -> Result<(), Busy> {
        let keep_going = matches!(mode, Mode::Rollback(_));
        let job = self.background.submit(Job::Resources(ResourceJob {
            steps,
            keep_going,
            journal,
            hook,
        }))?;
        self.jobs.insert(
            job,
            PendingJob::Resources {
                id,
                mode,
                epoch: self.workspace_epoch,
            },
        );
        Ok(())
    }

    /// Whether files of an applied proposal are still being put in place.
    /// What an agent runs now could miss them.
    pub(crate) fn proposal_in_progress(&self) -> bool {
        let records = &self.resources.records;
        records.iter().any(|r| r.running && r.proposal.is_some())
    }

    /// Resource transactions of this session, newest last.
    pub fn resource_transactions(&self) -> &[ResourceRecord] {
        &self.resources.records
    }

    /// Changes whenever a resource transaction starts, finishes or is
    /// undone.
    pub fn resources_version(&self) -> u64 {
        self.resources.version
    }

    /// Undo a change as the person made it: its text, and the folders and
    /// files that were made, moved or renamed with it. What
    /// [`Ide::undo_transaction`] does when there are none.
    ///
    /// # Errors
    ///
    /// Why it cannot be undone. Then nothing was.
    pub fn undo_change(
        &mut self,
        id: crate::transaction::TransactionId,
    ) -> Result<(), Vec<Conflict>> {
        let linked = self.resources.records.iter().find(|r| {
            (r.running || r.undoable()) && r.proposal.as_ref().is_some_and(|l| l.text == Some(id))
        });
        match linked.map(|r| r.id) {
            Some(files) => self.undo_resources(files),
            None => self.undo_transaction(id),
        }
    }

    /// Reverse the completed steps of a resource transaction, newest
    /// first. Each step is undone only if what it created is unchanged;
    /// a deletion that was not kept is skipped (recover it from local
    /// history). Refuses if
    /// nothing can be undone or a document under a moved path has a save
    /// in flight.
    pub fn undo_resources(&mut self, id: ResourceTxnId) -> Result<(), Vec<Conflict>> {
        let Some(record) = self.resources.records.iter().find(|r| r.id == id) else {
            return Err(vec![Conflict::Stale(format!("file operation {}", id.0))]);
        };
        if !record.undoable() {
            return Err(vec![Conflict::Stale(record.title.clone())]);
        }
        // New files of its own text that were not touched since: undoing the
        // text closes them, so they are no edits to lose.
        let own: Vec<(super::DocumentId, ide_text::Revision)> = record
            .proposal
            .as_ref()
            .and_then(|l| l.text)
            .and_then(|text| self.transactions().iter().find(|t| t.id == text))
            .map(|t| {
                let opened = t.documents.iter().filter(|(d, _)| t.opened.contains(d));
                opened.copied().collect()
            })
            .unwrap_or_default();
        let mut steps = Vec::new();
        // Where each open document will be once the newer steps are undone.
        let mut places: Vec<(PathBuf, &super::OpenDocument)> = self
            .documents
            .values()
            .map(|d| (d.path.clone(), d))
            .collect();
        for done in record.done.iter().rev() {
            if let Done::Created { path, .. }
            | Done::Copied { to: path, .. }
            | Done::Written { path, .. } = done
                && let Some((_, doc)) = places.iter().find(|(p, d)| {
                    p.starts_with(path) && d.is_dirty() && !own.contains(&(d.id, d.revision()))
                })
            {
                // Undoing would remove the file under unsaved edits.
                return Err(vec![Conflict::Unsaved(doc.file_name())]);
            }
            if let Done::Moved { to, .. } = done
                && let Some(doc) = self
                    .documents
                    .values()
                    .find(|d| d.path.starts_with(to) && self.is_saving(d.id))
            {
                return Err(vec![Conflict::Unsaved(format!(
                    "{} (a save is in flight)",
                    doc.file_name()
                ))]);
            }
            if let Done::Moved { from, to, .. } = done {
                for (place, _) in places.iter_mut() {
                    if let Ok(rel) = place.strip_prefix(to) {
                        *place = if rel.as_os_str().is_empty() {
                            from.clone()
                        } else {
                            from.join(rel)
                        };
                    }
                }
            }
            if !done.is_lost() {
                steps.push(Step::Undo(done.clone()));
            }
        }
        // A committed proposal is undone as one step: its text with its
        // file operations (ADR 0058). The text goes first; if it cannot be
        // undone, nothing is.
        let text = self
            .resources
            .records
            .iter()
            .find(|r| r.id == id)
            .and_then(|r| r.proposal.as_ref())
            .and_then(|l| l.text);
        if let Some(text) = text
            && self.transactions().iter().any(|t| t.id == text)
        {
            self.undo_transaction(text)?;
            // File operations cannot be redone, and the text without them
            // would be half a change.
            self.forget_undone(text);
        }
        self.submit_job(id, steps, Mode::Undo, None, None)
            .map_err(|e| vec![Conflict::TooLarge(e.to_string())])?;
        if let Some(record) = self.resources.records.iter_mut().find(|r| r.id == id) {
            record.running = true;
        }
        self.resources.version += 1;
        self.mark(crate::invalidations::Invalidation::History);
        Ok(())
    }

    pub(crate) fn finish_resources(
        &mut self,
        id: ResourceTxnId,
        mode: Mode,
        epoch: u64,
        outcome: ResourceOutcome,
        events: &mut Vec<IdeEvent>,
    ) {
        let linked = self
            .resources
            .records
            .iter()
            .find(|r| r.id == id)
            .and_then(|r| r.proposal.clone());
        match (mode, linked) {
            (Mode::Undo, _) => self.finish_plain(id, true, epoch, outcome, events),
            (Mode::Do, None) => self.finish_plain(id, false, epoch, outcome, events),
            (Mode::Do, Some(link)) => self.finish_linked(id, link, epoch, outcome, events),
            (Mode::Rollback(map), link) => {
                self.finish_rollback(id, map, link, epoch, outcome, events);
            }
        }
    }

    /// A proposal's operations finished: done, failed (then roll back
    /// what was done, the text too), or abandoned (a simulated crash:
    /// the journal stays for the next start).
    fn finish_linked(
        &mut self,
        id: ResourceTxnId,
        link: ProposalLink,
        epoch: u64,
        outcome: ResourceOutcome,
        events: &mut Vec<IdeEvent>,
    ) {
        use crate::proposals::OpOutcome;
        for done in &outcome.done {
            self.follow_done(done, false);
        }
        self.resources.version += 1;
        self.mark(crate::invalidations::Invalidation::History);
        if outcome.abandoned {
            if let Some(record) = self.resources.records.iter_mut().find(|r| r.id == id) {
                record.running = false;
                record.completed = outcome.done.len();
                record.done = outcome.done;
                record.failed = Some((record.completed, "interrupted".into()));
            }
            return;
        }
        let Some(record) = self.resources.records.iter_mut().find(|r| r.id == id) else {
            return;
        };
        record.completed = outcome.done.len();
        record.done = outcome.done.clone();
        record.failed = outcome.failed.clone();
        bound_kept(&mut self.resources.records);
        let Some(record) = self.resources.records.iter_mut().find(|r| r.id == id) else {
            return;
        };
        let total = record.ops.len();
        let title = record.title.clone();
        let Some((failed_at, message)) = outcome.failed else {
            record.running = false;
            record.outcomes = vec![OpOutcome::Applied; total];
            if let Some(path) = &link.journal {
                self.remove_journal(path, true);
            }
            self.refresh_after_resources(epoch);
            events.push(IdeEvent::Changed);
            return;
        };
        record.outcomes = (0..total)
            .map(|i| match i.cmp(&failed_at) {
                std::cmp::Ordering::Less => OpOutcome::Applied,
                std::cmp::Ordering::Equal => OpOutcome::NotApplied(message.clone()),
                std::cmp::Ordering::Greater => {
                    OpOutcome::NotApplied("not run: an earlier step failed".into())
                }
            })
            .collect();
        // Roll back, newest first: the operations on the worker, the text
        // here (it was applied before them).
        let mut map = Vec::new();
        let mut steps = Vec::new();
        for (index, done) in outcome.done.iter().enumerate().rev() {
            if done.is_lost() {
                record.outcomes[index] =
                    OpOutcome::NotRolledBack("deleted; recover it from local history".into());
                continue;
            }
            map.push(index);
            steps.push(Step::Undo(done.clone()));
        }
        let text_note = match link.text {
            Some(text) => match self.undo_transaction(text) {
                Ok(()) => " The text edits were undone.".to_owned(),
                Err(conflicts) => format!(
                    " The text edits were not undone: {}.",
                    conflicts
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("; ")
                ),
            },
            None => String::new(),
        };
        events.push(IdeEvent::Notice(Notice::Error(format!(
            "{title}: step {} of {total} failed: {message}. Rolling back what was done.{text_note}",
            failed_at + 1
        ))));
        let writer = link
            .journal
            .as_deref()
            .and_then(|p| self.rollback_journal(p, map.clone()));
        let hook = self.fault_hook();
        if steps.is_empty() {
            if let Some(record) = self.resources.records.iter_mut().find(|r| r.id == id) {
                record.running = false;
            }
            if let Some(path) = &link.journal {
                self.remove_journal(path, true);
            }
            self.refresh_after_resources(epoch);
            events.push(IdeEvent::Changed);
            return;
        }
        if let Err(err) = self.submit_job(id, steps, Mode::Rollback(map), writer, hook) {
            // The journal stays: the next start offers the rollback.
            events.push(IdeEvent::Notice(Notice::Error(format!(
                "{title}: could not start the rollback ({err}); it will be offered at the next start"
            ))));
            if let Some(record) = self.resources.records.iter_mut().find(|r| r.id == id) {
                record.running = false;
            }
        }
        self.refresh_after_resources(epoch);
        events.push(IdeEvent::Changed);
    }

    /// A rollback finished: each undone step is rolled back or not, with
    /// the reason. The journal entry goes (the rollback ran).
    fn finish_rollback(
        &mut self,
        id: ResourceTxnId,
        map: Vec<usize>,
        link: Option<ProposalLink>,
        epoch: u64,
        outcome: ResourceOutcome,
        events: &mut Vec<IdeEvent>,
    ) {
        use crate::proposals::OpOutcome;
        let Some(record) = self.resources.records.iter().find(|r| r.id == id) else {
            return;
        };
        let undone: Vec<Done> = map
            .iter()
            .zip(&outcome.results)
            .filter(|(_, r)| r.is_ok())
            .filter_map(|(i, _)| record.done.get(*i).cloned())
            .collect();
        for done in &undone {
            self.follow_done(done, true);
        }
        self.resources.version += 1;
        self.mark(crate::invalidations::Invalidation::History);
        if outcome.abandoned {
            if let Some(record) = self.resources.records.iter_mut().find(|r| r.id == id) {
                record.running = false;
            }
            return;
        }
        let Some(record) = self.resources.records.iter_mut().find(|r| r.id == id) else {
            return;
        };
        record.running = false;
        let mut failed = Vec::new();
        for (op, result) in map.iter().zip(&outcome.results) {
            if let Some(slot) = record.outcomes.get_mut(*op) {
                *slot = match result {
                    Ok(()) => OpOutcome::RolledBack,
                    Err(message) => {
                        failed.push(format!("{}: {message}", record.ops[*op].describe()));
                        OpOutcome::NotRolledBack(message.clone())
                    }
                };
            }
        }
        record.done = record
            .done
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                !map.iter()
                    .zip(&outcome.results)
                    .any(|(m, r)| m == i && r.is_ok())
            })
            .map(|(_, d)| d.clone())
            .collect();
        record.undone = failed.is_empty();
        let title = record.title.clone();
        let not_back = record
            .outcomes
            .iter()
            .filter(|o| matches!(o, OpOutcome::NotRolledBack(_)))
            .count();
        events.push(IdeEvent::Notice(if not_back == 0 {
            Notice::Warning(format!("{title}: rolled back; nothing was left changed"))
        } else {
            Notice::Error(format!(
                "{title}: {not_back} operation(s) could not be rolled back and were left as they are{}",
                if failed.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", failed.join("; "))
                }
            ))
        }));
        if let Some(path) = link.and_then(|l| l.journal) {
            // A rollback this session started counted its journal.
            let counted = !record_title_is_recovery(&title);
            self.remove_journal(&path, counted);
        }
        self.refresh_after_resources(epoch);
        events.push(IdeEvent::Changed);
    }

    fn refresh_after_resources(&mut self, epoch: u64) {
        if epoch == self.workspace_epoch {
            self.refresh_file_list();
            if let Err(err) = self.refresh_tree() {
                log::warn!("explorer refresh after a file operation: {err}");
            }
        }
    }

    fn finish_plain(
        &mut self,
        id: ResourceTxnId,
        undo: bool,
        epoch: u64,
        outcome: ResourceOutcome,
        events: &mut Vec<IdeEvent>,
    ) {
        // Follow what happened on disk whatever the workspace is now:
        // documents, explorer, history.
        for done in &outcome.done {
            self.follow_done(done, undo);
        }
        self.resources.version += 1;
        self.mark(crate::invalidations::Invalidation::History);
        let Some(record) = self.resources.records.iter_mut().find(|r| r.id == id) else {
            return;
        };
        record.running = false;
        let total = if undo {
            record.done.iter().filter(|d| !d.is_lost()).count()
        } else {
            record.ops.len()
        };
        if undo {
            record.undone = outcome.failed.is_none();
            // What was undone is no longer done.
            let undone = outcome.done.len();
            let mut remaining: Vec<Done> = record.done.clone();
            let mut removed = 0;
            while removed < undone {
                match remaining.iter().rposition(|d| !d.is_lost()) {
                    Some(i) => {
                        remaining.remove(i);
                        removed += 1;
                    }
                    None => break,
                }
            }
            record.done = remaining;
        } else {
            record.completed = outcome.done.len();
            record.done = outcome.done;
            record.failed = outcome.failed.clone();
        }
        let title = record.title.clone();
        if let Some((index, message)) = &outcome.failed {
            let what = if undo { "Undo of" } else { "" };
            events.push(IdeEvent::Notice(Notice::Error(
                format!(
                    "{what} {title}: step {} of {total} failed: {message}. {} step(s) done{}",
                    index + 1,
                    index,
                    if undo { "" } else { "; you can undo them" }
                )
                .trim()
                .to_owned(),
            )));
        }
        if epoch == self.workspace_epoch {
            self.refresh_file_list();
            if let Err(err) = self.refresh_tree() {
                log::warn!("explorer refresh after a file operation: {err}");
            }
        }
        events.push(IdeEvent::Changed);
    }

    /// Open documents and local history follow a completed step.
    fn follow_done(&mut self, done: &Done, undo: bool) {
        let relocate = |ide: &mut Ide, from: &Path, to: &Path| {
            let moved: Vec<_> = ide
                .documents
                .values()
                .filter(|d| d.path.starts_with(from))
                .map(|d| d.id)
                .collect();
            for id in moved {
                let old = ide.documents[&id].path.clone();
                let rest = old.strip_prefix(from).expect("filtered");
                let new = if rest.as_os_str().is_empty() {
                    to.to_path_buf()
                } else {
                    to.join(rest)
                };
                ide.relocate_document(id, new);
            }
            ide.history_moved(from, to);
            ide.bookmarks_moved(from, to);
        };
        match (done, undo) {
            (Done::Moved { from, to }, false) => relocate(self, from, to),
            (Done::Moved { from, to }, true) => relocate(self, to, from),
            (Done::Deleted { path, .. }, false) => {
                self.history_deleted();
                let gone: Vec<_> = self
                    .documents
                    .values()
                    .filter(|d| d.path.starts_with(path))
                    .map(|d| d.id)
                    .collect();
                for id in gone {
                    let _ = self.close_document(id, true);
                }
            }
            (
                Done::Created { path, .. }
                | Done::Copied { to: path, .. }
                | Done::Written {
                    path, before: None, ..
                },
                true,
            ) => {
                // Removed again: documents open on it were clean (or the
                // undo would have failed on a changed stamp).
                let gone: Vec<_> = self
                    .documents
                    .values()
                    .filter(|d| d.path.starts_with(path) && !d.is_dirty())
                    .map(|d| d.id)
                    .collect();
                for id in gone {
                    let _ = self.close_document(id, false);
                }
            }
            _ => {}
        }
    }
}

/// Rollbacks of interrupted changes are titled `Roll back: ...` and did
/// not count a journal of this session.
fn record_title_is_recovery(title: &str) -> bool {
    title.starts_with("Roll back: ")
}

/// A free name for a duplicate of `path` in the same folder:
/// `name copy.ext`, `name copy 2.ext`, ...
pub fn duplicate_name(path: &Path) -> Option<PathBuf> {
    let parent = path.parent()?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 && fs::symlink_metadata(path).is_ok_and(|m| !m.is_dir()) => {
            (name[..i].to_owned(), name[i..].to_owned())
        }
        _ => (name.clone(), String::new()),
    };
    (1..1000).find_map(|n| {
        let candidate = if n == 1 {
            parent.join(format!("{stem} copy{ext}"))
        } else {
            parent.join(format!("{stem} copy {n}{ext}"))
        };
        fs::symlink_metadata(&candidate)
            .is_err()
            .then_some(candidate)
    })
}
