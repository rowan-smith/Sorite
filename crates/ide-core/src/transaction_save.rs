//! Writing a transaction's documents to disk as one recoverable change
//! (P4-013, ADR 0105).
//!
//! True atomicity across files is impossible on common file systems. What
//! this gives instead: after any failure, cancellation or crash the
//! workspace is either fully changed or brought back to its prior state by
//! one action, and no unsaved change is lost.
//!
//! 1. **Prepare** (background worker): every file is read and must still
//!    be the version its document last saw; a copy of the old and the new
//!    content goes into the change journal directory (in the private
//!    recovery store), then the journal entry is written and flushed.
//!    Nothing in the workspace has changed yet; a conflict or a
//!    cancellation here stops with nothing written.
//! 2. **Write**: each file is replaced atomically (the checked save of
//!    ADR 0010) only if it is still the version prepared, and the journal
//!    marks it written.
//! 3. **Roll back** on the first failure or on cancellation: the written
//!    files are put back, newest first, each only if it still holds what
//!    was written (a file someone changed since is left and reported).
//! 4. The entry and its copies are removed when the job ends.
//!
//! A crash leaves the entry. At the next start it is listed with the
//! interrupted changes, and the person chooses **Roll back** (every file
//! that holds the new content gets the old one back), **Complete** (every
//! file that still holds the old content gets the new one) or **Keep**.
//! Each file is touched only if it is exactly one of the two journalled
//! versions. Buffers are never changed by any of this: a failed or
//! cancelled save leaves every document dirty with its text.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use ide_text::{SaveMarker, TextSnapshot};
use serde::{Deserialize, Serialize};

use crate::documents::{DocumentId, ExternalVersion, Fingerprint};
use crate::fsio::{self, ReadError, WriteError};
use crate::proposals::{Fault, FaultHook, OpOutcome, write_flushed};
use crate::save_notes::SaveNotes;
use crate::transaction::{Conflict, TransactionId};
use crate::{Ide, IdeEvent, Notice};

/// Reports kept, newest last.
const MAX_REPORTS: usize = 16;
/// Journalled saves running at once.
const MAX_RUNNING: usize = 4;
/// Bytes one journalled save copies into the journal (old and new
/// content together). Larger changes are refused: save files one by one.
pub const MAX_SAVE_JOURNAL_BYTES: u64 = 256 * 1024 * 1024;

/// A version of a file, by content: what the journal compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub(crate) enum Version {
    Missing,
    Content { len: u64, hash: u64 },
}

impl Version {
    fn of(bytes: &[u8]) -> Self {
        Version::Content {
            len: bytes.len() as u64,
            hash: fsio::content_hash(bytes),
        }
    }

    fn of_external(v: &ExternalVersion) -> Self {
        match v {
            ExternalVersion::Missing => Version::Missing,
            ExternalVersion::Present(fp) => {
                let (len, hash) = fp.content_id();
                Version::Content { len, hash }
            }
        }
    }
}

/// How a journalled save ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    /// Every file was written.
    Saved,
    /// Nothing was written: a file changed on disk, could not be read, or
    /// the journal could not be written.
    Refused(String),
    /// A write failed; the files already written were put back.
    RolledBack(String),
    /// Cancelled; anything already written was put back.
    Cancelled,
    /// Some files could not be put back (see the per-file states).
    Incomplete(String),
}

/// The result of a journalled save or of resolving an interrupted one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveReport {
    pub title: String,
    /// Every file and what happened to it.
    pub files: Vec<(PathBuf, OpOutcome)>,
    pub outcome: SaveOutcome,
}

impl SaveReport {
    fn sentence(&self) -> String {
        let n = self.files.len();
        match &self.outcome {
            SaveOutcome::Saved => format!("Saved “{}” ({n} file(s)) as one change", self.title),
            SaveOutcome::Refused(why) => {
                format!("“{}” was not saved, nothing was written: {why}", self.title)
            }
            SaveOutcome::RolledBack(why) => format!(
                "“{}” was not saved: {why}. The files already written were put back; the editors keep the changes",
                self.title
            ),
            SaveOutcome::Cancelled => format!(
                "Saving “{}” was cancelled; files already written were put back",
                self.title
            ),
            SaveOutcome::Incomplete(why) => format!(
                "“{}” was only partly saved: {why}. Review the files listed as not rolled back",
                self.title
            ),
        }
    }
}

/// What the session keeps about journalled saves.
#[derive(Debug, Default)]
pub(crate) struct Saves {
    running: HashMap<TransactionId, Arc<AtomicBool>>,
    reports: Vec<(TransactionId, SaveReport)>,
    /// Resolved interrupted saves, newest last.
    recovered: Vec<SaveReport>,
    next: u64,
}

/// One file of a job.
pub(crate) struct SaveFile {
    path: PathBuf,
    content: Content,
    /// The versions on disk the file may be replaced from.
    allowed: Vec<Version>,
}

enum Content {
    /// A document's text, serialised on the worker.
    Snapshot(TextSnapshot),
    /// Recovery: the journalled bytes (`None`: the file must not exist).
    Journalled(Option<Vec<u8>>),
}

/// What a job does.
pub(crate) enum Mode {
    Save,
    /// Resolve an interrupted save: put every file in its target version
    /// (the content of each [`SaveFile`]); no rollback.
    Recover,
}

pub(crate) struct SaveSetJob {
    title: String,
    mode: Mode,
    files: Vec<SaveFile>,
    /// The journal entry path; its copies live in `<path>.d/`.
    journal: PathBuf,
    session: String,
    cancel: Arc<AtomicBool>,
    hook: Option<FaultHook>,
    limit: usize,
    notes: SaveNotes,
}

impl std::fmt::Debug for SaveSetJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SaveSetJob")
            .field("title", &self.title)
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(crate) struct SaveSetOutcome {
    /// Per file: its state and, when written, the new disk version.
    pub(crate) files: Vec<(OpOutcome, Option<Fingerprint>)>,
    pub(crate) outcome: SaveOutcome,
    /// Stopped as if the process died (tests).
    pub(crate) abandoned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SavePhase {
    Writing,
    RollingBack,
    Recovering,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SaveEntryFile {
    pub(crate) path: PathBuf,
    pub(crate) before: Version,
    pub(crate) after: Version,
    pub(crate) state: OpOutcome,
}

/// The journal entry of a save (`kind: "save"`), next to the resource
/// entries of `proposals.rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SaveEntry {
    pub(crate) format: u32,
    pub(crate) kind: String,
    pub(crate) session: String,
    pub(crate) title: String,
    pub(crate) created: u64,
    pub(crate) phase: SavePhase,
    pub(crate) files: Vec<SaveEntryFile>,
}

pub(crate) const SAVE_KIND: &str = "save";

/// Read a save journal entry (`None` for anything else).
pub(crate) fn read_save_entry(path: &Path) -> Option<SaveEntry> {
    let bytes = fsio::read_bounded(path, 4 * 1024 * 1024).ok()?.0;
    let entry: SaveEntry = serde_json::from_slice(&bytes).ok()?;
    (entry.kind == SAVE_KIND && entry.format == 1).then_some(entry)
}

/// The folder of an entry's copies.
pub(crate) fn copies_dir(journal: &Path) -> PathBuf {
    let mut name = journal.file_name().unwrap_or_default().to_os_string();
    name.push(".d");
    journal.with_file_name(name)
}

fn copy_path(journal: &Path, index: usize, side: &str) -> PathBuf {
    copies_dir(journal).join(format!("{index}.{side}"))
}

/// Remove an entry and its copies.
pub(crate) fn remove_entry(journal: &Path) {
    let _ = fs::remove_dir_all(copies_dir(journal));
    if let Err(err) = fs::remove_file(journal)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("removing save journal {}: {err}", journal.display());
    }
}

fn save_entry(journal: &Path, entry: &SaveEntry) {
    match serde_json::to_vec_pretty(entry) {
        Ok(bytes) => {
            if let Err(err) = write_flushed(journal, &bytes) {
                log::warn!("save journal {}: {err}", journal.display());
            }
        }
        Err(err) => log::warn!("save journal: {err}"),
    }
}

/// The version on disk now, with its fingerprint when present.
fn current(path: &Path, limit: usize) -> Result<(Version, Option<Fingerprint>), String> {
    match fsio::read_bounded(path, limit) {
        Ok((bytes, fp)) => Ok((Version::of(&bytes), Some(fp))),
        Err(ReadError::NotFound) => Ok((Version::Missing, None)),
        Err(err) => Err(err.to_string()),
    }
}

/// Put `target` at `path` if the file is exactly `expect` now. Returns
/// the new fingerprint (`None` after a removal).
fn put(
    path: &Path,
    target: Option<&[u8]>,
    expect: Version,
    limit: usize,
    notes: &SaveNotes,
) -> Result<Option<Fingerprint>, String> {
    let (now, fp) = current(path, limit)?;
    if now != expect {
        return Err("it changed on disk since; left as it is".into());
    }
    match target {
        Some(bytes) => {
            let allowed = match fp {
                Some(fp) => ExternalVersion::Present(fp),
                None => ExternalVersion::Missing,
            };
            fsio::save_checked(path, bytes, &[allowed], limit.max(bytes.len()), notes)
                .map(Some)
                .map_err(|err| match err {
                    WriteError::Conflict(_) => "it changed on disk while being written".into(),
                    WriteError::Unsafe(reason) => reason,
                    WriteError::Io(err) => fsio::describe(&err),
                })
        }
        None => match fs::remove_file(path) {
            Ok(()) => Ok(None),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(fsio::describe(&err)),
        },
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl SaveSetJob {
    fn injected(&self, index: usize, rollback: bool) -> Option<Fault> {
        self.hook.as_ref().map(|hook| hook(index, rollback))
    }

    pub(crate) fn run(self) -> SaveSetOutcome {
        match self.mode {
            Mode::Save => self.run_save(),
            Mode::Recover => self.run_recover(),
        }
    }

    fn refused(&self, why: String) -> SaveSetOutcome {
        remove_entry(&self.journal);
        SaveSetOutcome {
            files: self
                .files
                .iter()
                .map(|_| (OpOutcome::NotApplied("not written".into()), None))
                .collect(),
            outcome: if self.cancel.load(Ordering::Relaxed) {
                SaveOutcome::Cancelled
            } else {
                SaveOutcome::Refused(why)
            },
            abandoned: false,
        }
    }

    fn run_save(self) -> SaveSetOutcome {
        // 1. Prepare: check every file and copy both versions.
        let dir = copies_dir(&self.journal);
        if let Err(err) = crate::recovery::create_private_dir(&dir) {
            return self.refused(format!("cannot write the change journal: {err}"));
        }
        let mut entry = SaveEntry {
            format: 1,
            kind: SAVE_KIND.into(),
            session: self.session.clone(),
            title: self.title.clone(),
            created: now_secs(),
            phase: SavePhase::Writing,
            files: Vec::new(),
        };
        let mut afters: Vec<Vec<u8>> = Vec::new();
        let mut copied = 0u64;
        for (index, file) in self.files.iter().enumerate() {
            if self.cancel.load(Ordering::Relaxed) {
                return self.refused("cancelled".into());
            }
            let label = file.path.display().to_string();
            let bytes = match &file.content {
                Content::Snapshot(snapshot) => snapshot.to_bytes(),
                Content::Journalled(bytes) => bytes.clone().unwrap_or_default(),
            };
            let before = match fsio::read_bounded(&file.path, self.limit) {
                Ok((old, _)) => {
                    let version = Version::of(&old);
                    if file.allowed.contains(&version) {
                        copied += old.len() as u64;
                        if let Err(err) =
                            write_flushed(&copy_path(&self.journal, index, "before"), &old)
                        {
                            return self.refused(format!(
                                "cannot copy {label} into the change journal: {err}"
                            ));
                        }
                    }
                    version
                }
                Err(ReadError::NotFound) => Version::Missing,
                Err(err) => return self.refused(format!("{label}: {err}")),
            };
            if !file.allowed.contains(&before) {
                return self.refused(format!("{label} changed on disk since it was opened"));
            }
            copied += bytes.len() as u64;
            if copied > MAX_SAVE_JOURNAL_BYTES {
                return self.refused(format!(
                    "the change is larger than {} MiB; save its files one by one",
                    MAX_SAVE_JOURNAL_BYTES / (1024 * 1024)
                ));
            }
            if let Err(err) = write_flushed(&copy_path(&self.journal, index, "after"), &bytes) {
                return self.refused(format!(
                    "cannot copy {label} into the change journal: {err}"
                ));
            }
            entry.files.push(SaveEntryFile {
                path: file.path.clone(),
                before,
                after: Version::of(&bytes),
                state: OpOutcome::Pending,
            });
            afters.push(bytes);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&entry)
            && let Err(err) = write_flushed(&self.journal, &bytes)
        {
            return self.refused(format!("cannot write the change journal: {err}"));
        }
        // 2. Write each file.
        let mut results: Vec<(OpOutcome, Option<Fingerprint>)> = self
            .files
            .iter()
            .map(|_| (OpOutcome::NotApplied("not written".into()), None))
            .collect();
        let mut failure = None;
        for index in 0..self.files.len() {
            if self.cancel.load(Ordering::Relaxed) {
                failure = Some(None);
                break;
            }
            let result = match self.injected(index, false) {
                Some(Fault::Crash) => {
                    return SaveSetOutcome {
                        files: results,
                        outcome: SaveOutcome::Incomplete("stopped".into()),
                        abandoned: true,
                    };
                }
                Some(Fault::Fail(message)) => Err(message),
                _ => put(
                    &self.files[index].path,
                    Some(&afters[index]),
                    entry.files[index].before,
                    self.limit,
                    &self.notes,
                ),
            };
            match result {
                Ok(fp) => {
                    entry.files[index].state = OpOutcome::Applied;
                    results[index] = (OpOutcome::Applied, fp);
                    save_entry(&self.journal, &entry);
                }
                Err(message) => {
                    let label = self.files[index].path.display().to_string();
                    entry.files[index].state = OpOutcome::NotApplied(message.clone());
                    results[index] = (OpOutcome::NotApplied(message.clone()), None);
                    failure = Some(Some(format!("{label}: {message}")));
                    break;
                }
            }
        }
        let Some(why) = failure else {
            remove_entry(&self.journal);
            return SaveSetOutcome {
                files: results,
                outcome: SaveOutcome::Saved,
                abandoned: false,
            };
        };
        // 3. Roll back what was written, newest first.
        entry.phase = SavePhase::RollingBack;
        save_entry(&self.journal, &entry);
        let mut kept = Vec::new();
        for index in (0..self.files.len()).rev() {
            if results[index].0 != OpOutcome::Applied {
                continue;
            }
            let label = self.files[index].path.display().to_string();
            let result = match self.injected(index, true) {
                Some(Fault::Crash) => {
                    return SaveSetOutcome {
                        files: results,
                        outcome: SaveOutcome::Incomplete("stopped".into()),
                        abandoned: true,
                    };
                }
                Some(Fault::Fail(message)) => Err(message),
                _ => {
                    let old = match entry.files[index].before {
                        Version::Missing => Ok(None),
                        Version::Content { .. } => {
                            fs::read(copy_path(&self.journal, index, "before"))
                                .map(Some)
                                .map_err(|e| format!("the journalled copy is unreadable: {e}"))
                        }
                    };
                    old.and_then(|old| {
                        put(
                            &self.files[index].path,
                            old.as_deref(),
                            entry.files[index].after,
                            self.limit,
                            &self.notes,
                        )
                    })
                }
            };
            match result {
                Ok(_) => {
                    entry.files[index].state = OpOutcome::RolledBack;
                    results[index] = (OpOutcome::RolledBack, None);
                }
                Err(message) => {
                    kept.push(format!("{label}: {message}"));
                    entry.files[index].state = OpOutcome::NotRolledBack(message.clone());
                    results[index].0 = OpOutcome::NotRolledBack(message);
                }
            }
            save_entry(&self.journal, &entry);
        }
        remove_entry(&self.journal);
        let outcome = if !kept.is_empty() {
            SaveOutcome::Incomplete(kept.join("; "))
        } else if let Some(why) = why {
            SaveOutcome::RolledBack(why)
        } else {
            SaveOutcome::Cancelled
        };
        SaveSetOutcome {
            files: results,
            outcome,
            abandoned: false,
        }
    }

    fn run_recover(self) -> SaveSetOutcome {
        let Some(mut entry) = read_save_entry(&self.journal) else {
            return SaveSetOutcome {
                files: Vec::new(),
                outcome: SaveOutcome::Refused("the change journal is unreadable".into()),
                abandoned: false,
            };
        };
        entry.phase = SavePhase::Recovering;
        save_entry(&self.journal, &entry);
        let mut results = Vec::new();
        let mut left = Vec::new();
        for (index, file) in self.files.iter().enumerate() {
            let label = file.path.display().to_string();
            let Content::Journalled(target) = &file.content else {
                continue;
            };
            let goal = target.as_deref().map_or(Version::Missing, Version::of);
            let result = match self.injected(index, false) {
                Some(Fault::Crash) => {
                    return SaveSetOutcome {
                        files: results,
                        outcome: SaveOutcome::Incomplete("stopped".into()),
                        abandoned: true,
                    };
                }
                Some(Fault::Fail(message)) => Err(message),
                _ => match current(&file.path, self.limit) {
                    Err(e) => Err(e),
                    // Already where it should be.
                    Ok((now, fp)) if now == goal => Ok(fp),
                    Ok((now, _)) if file.allowed.contains(&now) => {
                        put(&file.path, target.as_deref(), now, self.limit, &self.notes)
                    }
                    Ok(_) => Err("it is neither the old nor the new version; left as it is".into()),
                },
            };
            let state = match result {
                Ok(fp) => {
                    results.push((OpOutcome::Applied, fp));
                    OpOutcome::Applied
                }
                Err(message) => {
                    left.push(format!("{label}: {message}"));
                    results.push((OpOutcome::NotApplied(message.clone()), None));
                    OpOutcome::NotApplied(message)
                }
            };
            if let Some(f) = entry.files.get_mut(index) {
                f.state = state;
            }
        }
        // Done either way: what is left was reported and is not touched
        // again without the person.
        remove_entry(&self.journal);
        SaveSetOutcome {
            files: results,
            outcome: if left.is_empty() {
                SaveOutcome::Saved
            } else {
                SaveOutcome::Incomplete(left.join("; "))
            },
            abandoned: false,
        }
    }
}

/// What the owner thread keeps for a running job.
#[derive(Debug, Clone)]
pub(crate) struct SavePending {
    txn: Option<TransactionId>,
    title: String,
    /// Each file's document (none in recovery) and save marker.
    docs: Vec<(Option<(DocumentId, SaveMarker)>, PathBuf)>,
}

impl SavePending {
    pub(crate) fn documents(&self) -> impl Iterator<Item = DocumentId> + '_ {
        self.docs.iter().filter_map(|(d, _)| d.map(|(id, _)| id))
    }
}

impl Ide {
    /// Write every document a transaction touched to disk as one
    /// journalled change (see the module documentation). Runs on a worker;
    /// [`Ide::transaction_save_report`] and a notification tell how it
    /// ended. Refused, with nothing written, when a document is read-only,
    /// still saving, has no location, or the transaction is unknown.
    pub fn save_transaction(&mut self, id: TransactionId) -> Result<(), Vec<Conflict>> {
        if self.journal.saves.running.contains_key(&id) {
            return Err(vec![Conflict::Stale(format!(
                "transaction {} is already being saved",
                id.0
            ))]);
        }
        if self.journal.saves.running.len() >= MAX_RUNNING {
            return Err(vec![Conflict::TooLarge(
                "too many changes are being saved; wait for one to finish".into(),
            )]);
        }
        let Some(record) = self.transactions().iter().find(|r| r.id == id).cloned() else {
            return Err(vec![Conflict::Stale(format!("transaction {}", id.0))]);
        };
        let mut conflicts = Vec::new();
        let docs: Vec<DocumentId> = record
            .documents
            .iter()
            .map(|(d, _)| *d)
            .filter(|d| self.documents.contains_key(d))
            .collect();
        for doc in &docs {
            let d = &self.documents[doc];
            let label = d.file_name();
            if d.untitled {
                conflicts.push(Conflict::NotRegular {
                    target: label,
                    kind: "no location yet".into(),
                });
            } else if self.is_saving(*doc) {
                conflicts.push(Conflict::Stale(format!("{label} is still being saved")));
            } else if self.source_origin(&d.path).read_only() {
                conflicts.push(Conflict::NotRegular {
                    target: label,
                    kind: "read-only dependency source".into(),
                });
            } else if let Err(error) = self.target_ready(&d.path) {
                conflicts.push(Conflict::Unreadable {
                    target: label,
                    message: error.to_string(),
                });
            }
        }
        if !conflicts.is_empty() {
            return Err(conflicts);
        }
        if docs.is_empty() {
            return Err(vec![Conflict::Stale(format!(
                "“{}” has no open documents to save",
                record.title
            ))]);
        }
        let mut files = Vec::new();
        let mut pending = Vec::new();
        for doc in docs {
            self.apply_editorconfig_before_save(doc);
            let d = self.documents.get_mut(&doc).expect("checked above");
            let mut allowed = vec![
                d.fingerprint
                    .map_or(ExternalVersion::Missing, ExternalVersion::Present),
                // Recreating a deleted file cannot lose anyone's data.
                ExternalVersion::Missing,
            ];
            allowed.extend(d.acknowledged);
            files.push(SaveFile {
                path: d.path.clone(),
                content: Content::Snapshot(d.text.snapshot()),
                allowed: allowed.iter().map(Version::of_external).collect(),
            });
            let marker = d.text.begin_save();
            pending.push((Some((doc, marker)), d.path.clone()));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let journal = self.save_journal_path();
        let job = SaveSetJob {
            title: record.title.clone(),
            mode: Mode::Save,
            files,
            journal,
            session: self.recovery_session().to_owned(),
            cancel: cancel.clone(),
            hook: self.fault_hook(),
            limit: self.max_document_bytes,
            notes: self.save_notes().journalled(),
        };
        let pending = SavePending {
            txn: Some(id),
            title: record.title,
            docs: pending,
        };
        self.submit_save_set(job, pending)
            .map_err(|e| vec![Conflict::TooLarge(e.to_string())])?;
        self.journal.saves.running.insert(id, cancel);
        Ok(())
    }

    fn save_journal_path(&mut self) -> PathBuf {
        self.journal.saves.next += 1;
        self.journal_dir().join(format!(
            "{}-save-{}.json",
            self.recovery_session(),
            self.journal.saves.next
        ))
    }

    fn submit_save_set(
        &mut self,
        job: SaveSetJob,
        pending: SavePending,
    ) -> Result<(), crate::background::Busy> {
        if let Err(err) = crate::recovery::create_private_dir(&self.journal_dir()) {
            log::warn!("change journal: {err}");
        }
        let job = self
            .background
            .submit(crate::background::Job::SaveSet(job))?;
        self.jobs
            .insert(job, crate::session::PendingJob::SaveSet(pending));
        Ok(())
    }

    /// Whether a transaction's journalled save is running.
    pub fn transaction_saving(&self, id: TransactionId) -> bool {
        self.journal.saves.running.contains_key(&id)
    }

    /// Cancel a running journalled save: it stops before the next file
    /// and puts back what it wrote. False when none runs.
    pub fn cancel_transaction_save(&mut self, id: TransactionId) -> bool {
        match self.journal.saves.running.get(&id) {
            Some(cancel) => {
                cancel.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    /// How the last journalled save of a transaction ended.
    pub fn transaction_save_report(&self, id: TransactionId) -> Option<&SaveReport> {
        self.journal
            .saves
            .reports
            .iter()
            .rev()
            .find(|(t, _)| *t == id)
            .map(|(_, r)| r)
    }

    /// Resolve an interrupted save: roll back (`complete` false) or
    /// complete it, file by file where the file is exactly one of the two
    /// journalled versions. Runs on a worker; the result is notified.
    pub(crate) fn resolve_interrupted_save(
        &mut self,
        path: &Path,
        complete: bool,
    ) -> Result<(), String> {
        let entry = read_save_entry(path).ok_or("the change journal is unreadable")?;
        let mut files = Vec::new();
        let mut docs = Vec::new();
        for (index, file) in entry.files.iter().enumerate() {
            let (side, from, to) = if complete {
                ("after", file.before, file.after)
            } else {
                ("before", file.after, file.before)
            };
            let target = match to {
                Version::Missing => None,
                Version::Content { .. } => Some(
                    fs::read(copy_path(path, index, side))
                        .map_err(|e| format!("the journalled copy is unreadable: {e}"))?,
                ),
            };
            files.push(SaveFile {
                path: file.path.clone(),
                content: Content::Journalled(target),
                allowed: vec![from],
            });
            docs.push((None, file.path.clone()));
        }
        let title = if complete {
            format!("Complete: {}", entry.title)
        } else {
            format!("Roll back: {}", entry.title)
        };
        let job = SaveSetJob {
            title: title.clone(),
            mode: Mode::Recover,
            files,
            journal: path.to_path_buf(),
            session: entry.session,
            cancel: Arc::new(AtomicBool::new(false)),
            hook: self.fault_hook(),
            limit: self.max_document_bytes,
            notes: self.save_notes().journalled(),
        };
        self.submit_save_set(
            job,
            SavePending {
                txn: None,
                title,
                docs,
            },
        )
        .map_err(|e| e.to_string())
    }

    /// A journalled save's job ended.
    pub(crate) fn finish_save_set(
        &mut self,
        pending: SavePending,
        outcome: SaveSetOutcome,
        events: &mut Vec<IdeEvent>,
    ) {
        if let Some(txn) = pending.txn {
            self.journal.saves.running.remove(&txn);
        }
        if outcome.abandoned {
            // The simulated crash: no report, the journal stays.
            return;
        }
        let mut written = Vec::new();
        let mut files = Vec::new();
        for (index, (doc, path)) in pending.docs.iter().enumerate() {
            let (state, fp) = outcome
                .files
                .get(index)
                .cloned()
                .unwrap_or((OpOutcome::NotApplied("not run".into()), None));
            if state == OpOutcome::Applied
                && let (Some((id, marker)), Some(fp)) = (doc, fp)
                && let Some(d) = self.documents.get_mut(id)
                && d.path == *path
            {
                d.fingerprint = Some(fp);
                d.disk_state = crate::documents::DiskState::InSync;
                d.external = None;
                d.acknowledged = None;
                d.text.finish_save(*marker);
                if let (Some(key), Some(uri)) = (&d.service, &d.uri) {
                    self.services.save_document(key, uri);
                }
                if !self.documents[id].is_dirty() {
                    self.history_capture_document(*id, "Saved");
                }
                events.push(IdeEvent::Saved(*id));
            }
            if matches!(state, OpOutcome::Applied | OpOutcome::NotRolledBack(_)) {
                written.push(path.clone());
            }
            files.push((path.clone(), state));
        }
        if !written.is_empty() {
            self.debug_document_touched();
            self.continuous_paths_changed(&written);
        }
        let report = SaveReport {
            title: pending.title,
            files,
            outcome: outcome.outcome,
        };
        let notice = match &report.outcome {
            SaveOutcome::Saved => Notice::Info(report.sentence()),
            _ => Notice::Warning(report.sentence()),
        };
        events.push(IdeEvent::Notice(notice));
        match pending.txn {
            Some(txn) => {
                self.journal.saves.reports.push((txn, report));
                if self.journal.saves.reports.len() > MAX_REPORTS {
                    self.journal.saves.reports.remove(0);
                }
            }
            None => {
                self.journal.saves.recovered.push(report);
                if self.journal.saves.recovered.len() > MAX_REPORTS {
                    self.journal.saves.recovered.remove(0);
                }
                self.scan_interrupted_changes();
            }
        }
        self.mark(crate::invalidations::Invalidation::History);
    }

    /// Reports of interrupted saves resolved in this session, newest last.
    pub fn recovered_saves(&self) -> &[SaveReport] {
        &self.journal.saves.recovered
    }
}
