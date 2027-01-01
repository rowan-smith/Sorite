//! Local history: private snapshots of files, independent of Git.
//!
//! Off until the user turns it on for a workspace folder. Then a copy of a
//! file is kept when it is opened, saved, reloaded over, changed by a
//! reviewed multi-file change, restored, or deleted through the IDE. Copies
//! live in `<config>/history/` (private permissions, never uploaded); a
//! copy equal to the newest one of the same file is not written again.
//! Files that typically hold secrets, generated and dependency folders, and
//! the user's `[history] exclude` patterns are never copied.
//!
//! Bounds: entries per file, age, size per copy and the store's total
//! size. Writes run on the background pool; listing is lazy (the first
//! request scans the store, headers only) and prunes what is over a bound.
//!
//! Restoring never writes the file: it becomes a reviewed edit proposal
//! (or a new unsaved file, for a deleted one) that the user applies and
//! saves like any other change, with multi-file undo.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ide_text::TextSnapshot;
use serde::{Deserialize, Serialize};

use super::{Ide, IdeEvent, PendingJob};
use crate::background::Job;
use crate::documents::DocumentId;
use crate::transaction::{ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange};

const MAGIC: &[u8] = b"sorite-history 1\n";
/// Keys (files) looked at when scanning the store.
const MAX_SCAN_KEYS: usize = 20_000;
/// Entries listed per file when scanning.
const MAX_SCAN_ENTRIES: usize = 1_000;
/// Labels are one short line.
const MAX_LABEL: usize = 200;
/// Files copied when a folder is deleted.
const MAX_FOLDER_FILES: usize = 500;
/// Entry texts kept in memory for comparison and restore.
const MAX_LOADED_TEXTS: usize = 4;

/// `[history]` settings. Turning history on is per workspace folder, not
/// here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HistorySettings {
    /// Copies older than this are removed.
    pub max_age_days: u32,
    /// Copies kept per file; the oldest go first.
    pub max_entries_per_file: usize,
    /// Larger files are not copied.
    pub max_file_kib: u64,
    /// Size of the whole store; the oldest copies go first.
    pub max_total_mib: u64,
    /// Workspace paths never copied, in addition to the built-in secret,
    /// generated and dependency rules (same syntax as `[ai] exclude`).
    pub exclude: Vec<String>,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            max_age_days: 30,
            max_entries_per_file: 50,
            max_file_kib: 2 * 1024,
            max_total_mib: 256,
            exclude: Vec::new(),
        }
    }
}

impl HistorySettings {
    fn limits(&self) -> Limits {
        Limits {
            max_age: Duration::from_secs(u64::from(self.max_age_days.clamp(1, 3650)) * 86_400),
            per_file: self.max_entries_per_file.clamp(1, 1_000),
            file_bytes: self.max_file_kib.clamp(1, 64 * 1024) * 1024,
            total_bytes: self.max_total_mib.clamp(1, 64 * 1024) * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    max_age: Duration,
    per_file: usize,
    file_bytes: u64,
    total_bytes: u64,
}

/// One kept copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    /// Stable id: `<key>/<file name>`.
    pub id: String,
    pub time: SystemTime,
    pub label: String,
    pub bytes: u64,
}

/// What history knows about one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileHistory {
    /// History is off for the folder that owns the file.
    Off,
    /// The file is never copied; the reason is shown.
    Excluded(&'static str),
    /// The store is being read.
    Loading,
    /// Oldest first.
    Ready(Vec<HistoryEntry>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct KeyEntries {
    path: PathBuf,
    deleted: bool,
    entries: Vec<HistoryEntry>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Index {
    keys: BTreeMap<String, KeyEntries>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Meta {
    path: PathBuf,
    #[serde(default)]
    deleted: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Enabled {
    #[serde(default)]
    roots: BTreeSet<PathBuf>,
}

/// What to copy.
#[derive(Debug)]
pub(crate) enum Source {
    /// A buffer's text (bytes as a save would write them).
    Text(TextSnapshot),
    /// The file on disk, read bounded on the worker.
    Disk,
}

/// A copy to take, checked by the owner.
#[derive(Debug)]
pub(crate) struct Capture {
    pub(crate) key: String,
    pub(crate) path: PathBuf,
    pub(crate) label: String,
    pub(crate) source: Source,
    pub(crate) deleted: bool,
}

/// Copies to take just before a delete, on the delete's worker.
#[derive(Debug)]
pub(crate) struct DeleteCapture {
    dir: PathBuf,
    root: PathBuf,
    exclude: Vec<String>,
    limits: Limits,
    /// Open documents under the target: their text, and whether unsaved.
    open: Vec<(PathBuf, TextSnapshot, bool)>,
    /// Store keys already used by files under the target (renamed files).
    keys: Vec<(PathBuf, String)>,
}

impl DeleteCapture {
    /// Copy the files of `target` (a file, or a folder's files, bounded)
    /// that history covers. Failures are logged; the delete goes on.
    pub(crate) fn run(self, target: &Path) {
        let mut paths = Vec::new();
        match fs::symlink_metadata(target) {
            Ok(m) if m.is_file() => paths.push(target.to_path_buf()),
            Ok(m) if m.is_dir() => {
                let mut stack = vec![target.to_path_buf()];
                while let Some(dir) = stack.pop() {
                    let Ok(read) = fs::read_dir(&dir) else {
                        continue;
                    };
                    for entry in read.flatten() {
                        if paths.len() >= MAX_FOLDER_FILES {
                            break;
                        }
                        let Ok(kind) = entry.file_type() else {
                            continue;
                        };
                        if kind.is_dir() {
                            stack.push(entry.path());
                        } else if kind.is_file() {
                            paths.push(entry.path());
                        }
                    }
                }
            }
            _ => {}
        }
        let mut open = self.open;
        for path in paths {
            let relative = path
                .strip_prefix(&self.root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if ide_ai::context::ignored_reason(&relative).is_some()
                || ide_ai::context::excluded_by(&self.exclude, &relative).is_some()
            {
                continue;
            }
            let (source, label) = match open.iter().position(|(p, _, _)| *p == path) {
                Some(i) => {
                    let (_, text, dirty) = open.swap_remove(i);
                    let label = if dirty {
                        "Deleted (with unsaved changes)"
                    } else {
                        "Deleted"
                    };
                    (Source::Text(text), label)
                }
                None => (Source::Disk, "Deleted"),
            };
            let key = self
                .keys
                .iter()
                .find(|(p, _)| *p == path)
                .map_or_else(|| key_of(&path), |(_, k)| k.clone());
            let capture = Capture {
                key,
                path,
                label: label.into(),
                source,
                deleted: true,
            };
            if let Err(err) = write_capture(&self.dir, capture, self.limits) {
                log::warn!("local history before delete: {err}");
            }
        }
    }
}

#[derive(Debug)]
pub(crate) enum HistoryJob {
    Write {
        dir: PathBuf,
        capture: Capture,
        limits: Limits,
    },
    Scan {
        dir: PathBuf,
        limits: Limits,
    },
    Read {
        file: PathBuf,
        limit: u64,
    },
    /// Files under `from` are now under `to` (a rename).
    Move {
        dir: PathBuf,
        from: PathBuf,
        to: PathBuf,
    },
    Clear {
        dir: PathBuf,
        /// Copies of the files under this folder; `None`: everything.
        root: Option<PathBuf>,
        limits: Limits,
    },
}

/// A copy written: its key, path, entry and the entries pruned.
pub(crate) type Written = (String, PathBuf, HistoryEntry, Vec<String>);

#[derive(Debug)]
pub(crate) enum HistoryOutcome {
    Written(Option<Written>),
    Scanned(Index),
    Read(Result<String, String>),
    Cleared(Result<(), String>),
    Done(Result<(), String>),
}

impl HistoryJob {
    pub(crate) fn run(self) -> HistoryOutcome {
        match self {
            HistoryJob::Write {
                dir,
                capture,
                limits,
            } => HistoryOutcome::Written(write_capture(&dir, capture, limits).unwrap_or_else(
                |err| {
                    log::warn!("local history: {err}");
                    None
                },
            )),
            HistoryJob::Scan { dir, limits } => HistoryOutcome::Scanned(scan(&dir, limits)),
            HistoryJob::Read { file, limit } => HistoryOutcome::Read(read_entry(&file, limit)),
            HistoryJob::Move { dir, from, to } => {
                HistoryOutcome::Done(move_paths(&dir, &from, &to))
            }
            // What is stored decides, not what the session has read so far.
            HistoryJob::Clear { dir, root, limits } => HistoryOutcome::Cleared(match root {
                None => remove_dir_if_exists(&dir.join("files")),
                Some(root) => scan(&dir, limits)
                    .keys
                    .iter()
                    .filter(|(_, k)| k.path.starts_with(&root))
                    .try_for_each(|(k, _)| remove_dir_if_exists(&dir.join("files").join(k))),
            }),
        }
    }

    /// Bytes the job holds until it runs.
    pub(crate) fn write_bytes(&self) -> usize {
        match self {
            HistoryJob::Write {
                capture:
                    Capture {
                        source: Source::Text(text),
                        ..
                    },
                ..
            } => text.rope.len_bytes(),
            _ => 0,
        }
    }
}

fn describe(err: &std::io::Error) -> String {
    crate::fsio::describe(err)
}

fn remove_dir_if_exists(dir: &Path) -> Result<(), String> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(describe(&err)),
    }
}

fn hash(bytes: &[u8]) -> u64 {
    #[allow(deprecated)]
    let mut hasher = std::hash::SipHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

/// The store key of a path: stable across sessions.
pub(crate) fn key_of(path: &Path) -> String {
    format!("{:016x}", hash(path.as_os_str().as_encoded_bytes()))
}

fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn write_meta(key_dir: &Path, path: &Path, deleted: bool) -> Result<(), String> {
    let meta = toml::to_string(&Meta {
        path: path.to_path_buf(),
        deleted,
    })
    .map_err(|e| e.to_string())?;
    crate::fsio::replace_owned_file(&key_dir.join("meta.toml"), meta.as_bytes())
        .map_err(|e| describe(&e))
}

/// Entry file names of a key folder, oldest first: `<millis>-<hash>.snap`.
fn entry_files(key_dir: &Path) -> Vec<(u64, u64, String)> {
    let Ok(read) = fs::read_dir(key_dir) else {
        return Vec::new();
    };
    let mut out: Vec<(u64, u64, String)> = read
        .flatten()
        .take(MAX_SCAN_ENTRIES * 2)
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let stem = name.strip_suffix(".snap")?;
            let (time, digest) = stem.split_once('-')?;
            Some((
                time.parse().ok()?,
                u64::from_str_radix(digest, 16).ok()?,
                name,
            ))
        })
        .collect();
    out.sort();
    out
}

fn read_label(file: &Path) -> Option<String> {
    let (head, _) = crate::fsio::read_prefix(file, MAGIC.len() + MAX_LABEL * 4 + 1).ok()?;
    let rest = head.strip_prefix(MAGIC)?;
    let end = rest.iter().position(|b| *b == b'\n')?;
    Some(String::from_utf8_lossy(&rest[..end]).into_owned())
}

fn entry_of(key: &str, key_dir: &Path, time: u64, name: &str) -> Option<HistoryEntry> {
    let file = key_dir.join(name);
    let bytes = fs::symlink_metadata(&file).ok()?.len();
    Some(HistoryEntry {
        id: format!("{key}/{name}"),
        time: UNIX_EPOCH + Duration::from_millis(time),
        label: read_label(&file)?,
        bytes,
    })
}

fn write_capture(dir: &Path, capture: Capture, limits: Limits) -> Result<Option<Written>, String> {
    let bytes = match capture.source {
        Source::Text(text) => text.to_bytes(),
        Source::Disk => {
            match crate::fsio::read_bounded(&capture.path, limits.file_bytes as usize) {
                Ok((bytes, _)) => bytes,
                // Nothing to keep (gone, a folder, too large, unreadable).
                Err(_) => return Ok(None),
            }
        }
    };
    if bytes.len() as u64 > limits.file_bytes || bytes.contains(&0) {
        return Ok(None); // too large, or binary
    }
    let files = dir.join("files");
    super::recovery::create_private_dir(dir).map_err(|e| describe(&e))?;
    super::recovery::create_private_dir(&files).map_err(|e| describe(&e))?;
    let key_dir = files.join(&capture.key);
    super::recovery::create_private_dir(&key_dir).map_err(|e| describe(&e))?;
    write_meta(&key_dir, &capture.path, capture.deleted)?;
    let digest = hash(&bytes);
    let existing = entry_files(&key_dir);
    if existing.last().is_some_and(|(_, h, _)| *h == digest) {
        return Ok(None); // same as the newest copy
    }
    let now = SystemTime::now();
    // Never two entries with one name: move the time forward if needed.
    let mut time = millis(now);
    if let Some((last, _, _)) = existing.last() {
        time = time.max(last + 1);
    }
    let label: String = capture
        .label
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_LABEL)
        .collect();
    let name = format!("{time:013}-{digest:016x}.snap");
    let mut record = Vec::with_capacity(MAGIC.len() + label.len() + 1 + bytes.len());
    record.extend_from_slice(MAGIC);
    record.extend_from_slice(label.as_bytes());
    record.push(b'\n');
    record.extend_from_slice(&bytes);
    crate::fsio::replace_owned_file(&key_dir.join(&name), &record).map_err(|e| describe(&e))?;
    // Prune this file's copies over the count or age bound.
    let mut pruned = Vec::new();
    let cutoff = millis(now).saturating_sub(limits.max_age.as_millis() as u64);
    let keep_from = (existing.len() + 1).saturating_sub(limits.per_file);
    for (i, (t, _, old)) in existing.iter().enumerate() {
        if i < keep_from || *t < cutoff {
            let _ = fs::remove_file(key_dir.join(old));
            pruned.push(format!("{}/{old}", capture.key));
        }
    }
    let entry = HistoryEntry {
        id: format!("{}/{name}", capture.key),
        time: UNIX_EPOCH + Duration::from_millis(time),
        label,
        bytes: record.len() as u64,
    };
    Ok(Some((capture.key, capture.path, entry, pruned)))
}

fn moved(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() {
        to.to_path_buf()
    } else {
        to.join(rest)
    })
}

/// Rewrite the recorded path of every file under `from`.
fn move_paths(files: &Path, from: &Path, to: &Path) -> Result<(), String> {
    let Ok(read) = fs::read_dir(files) else {
        return Ok(()); // nothing kept yet
    };
    for entry in read.flatten().take(MAX_SCAN_KEYS) {
        let key_dir = entry.path();
        let Some(meta) = crate::fsio::read_bounded(&key_dir.join("meta.toml"), 64 * 1024)
            .ok()
            .and_then(|(b, _)| String::from_utf8(b).ok())
            .and_then(|t| toml::from_str::<Meta>(&t).ok())
        else {
            continue;
        };
        if let Some(path) = moved(&meta.path, from, to) {
            write_meta(&key_dir, &path, meta.deleted)?;
        }
    }
    Ok(())
}

/// Read the store's headers, removing what is over a bound.
fn scan(dir: &Path, limits: Limits) -> Index {
    let files = dir.join("files");
    let mut index = Index::default();
    let Ok(read) = fs::read_dir(&files) else {
        return index;
    };
    let cutoff = millis(SystemTime::now()).saturating_sub(limits.max_age.as_millis() as u64);
    for entry in read.flatten().take(MAX_SCAN_KEYS) {
        let Ok(key) = entry.file_name().into_string() else {
            continue;
        };
        let key_dir = files.join(&key);
        if !fs::symlink_metadata(&key_dir).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        let meta = crate::fsio::read_bounded(&key_dir.join("meta.toml"), 64 * 1024)
            .ok()
            .and_then(|(b, _)| String::from_utf8(b).ok())
            .and_then(|t| toml::from_str::<Meta>(&t).ok());
        let Some(meta) = meta else {
            let _ = fs::remove_dir_all(&key_dir); // damaged
            continue;
        };
        let names = entry_files(&key_dir);
        let keep_from = names.len().saturating_sub(limits.per_file);
        let mut entries = Vec::new();
        for (i, (time, _, name)) in names.iter().enumerate() {
            if i < keep_from || *time < cutoff {
                let _ = fs::remove_file(key_dir.join(name));
            } else if let Some(e) = entry_of(&key, &key_dir, *time, name) {
                entries.push(e);
            }
        }
        if entries.is_empty() {
            let _ = fs::remove_dir_all(&key_dir);
            continue;
        }
        let deleted = meta.deleted || fs::symlink_metadata(&meta.path).is_err();
        index.keys.insert(
            key,
            KeyEntries {
                path: meta.path,
                deleted,
                entries,
            },
        );
    }
    // Total size: drop the oldest copies of all files first.
    let mut all: Vec<(SystemTime, String, u64)> = index
        .keys
        .iter()
        .flat_map(|(k, v)| v.entries.iter().map(move |e| (e.time, k.clone(), e.bytes)))
        .collect();
    let mut total: u64 = all.iter().map(|e| e.2).sum();
    all.sort();
    for (time, key, bytes) in all {
        if total <= limits.total_bytes {
            break;
        }
        if let Some(k) = index.keys.get_mut(&key)
            && let Some(pos) = k.entries.iter().position(|e| e.time == time)
        {
            let e = k.entries.remove(pos);
            let name = e.id.rsplit('/').next().unwrap_or_default().to_owned();
            let _ = fs::remove_file(files.join(&key).join(name));
            total -= bytes;
        }
    }
    index.keys.retain(|_, v| !v.entries.is_empty());
    index
}

pub(crate) fn read_entry(file: &Path, limit: u64) -> Result<String, String> {
    let (bytes, _) = crate::fsio::read_bounded(file, limit as usize + 1024)
        .map_err(|_| "the copy could not be read".to_owned())?;
    let rest = bytes.strip_prefix(MAGIC).ok_or("the copy is damaged")?;
    let start = rest
        .iter()
        .position(|b| *b == b'\n')
        .ok_or("the copy is damaged")?
        + 1;
    let doc = ide_text::Document::from_bytes(&rest[start..]).map_err(|e| e.to_string())?;
    Ok(doc.text())
}

/// History state owned by the session.
#[derive(Debug, Default)]
pub(crate) struct HistoryState {
    enabled: BTreeSet<PathBuf>,
    loaded_enabled: bool,
    index: Option<Index>,
    /// A scan waits for its turn or runs.
    scanning: bool,
    /// The store changed since that scan was asked for: what it read may be
    /// old, so the next question reads again.
    scan_outdated: bool,
    texts: Vec<(String, Result<String, String>)>,
    reading: BTreeSet<String>,
    /// Writes, moves, clears and scans run one at a time, in order.
    queue: std::collections::VecDeque<HistoryJob>,
    store_busy: bool,
    /// Changes whenever what history shows may have changed.
    version: u64,
}

/// Store jobs waiting their turn; more are dropped (history is best
/// effort; nothing else depends on it).
const MAX_QUEUED: usize = 256;

impl Ide {
    fn history_dir(&self) -> PathBuf {
        self.paths.dir.join("history")
    }

    fn history_settings(&self) -> &HistorySettings {
        &self.settings.history
    }

    fn load_history_enabled(&mut self) {
        if self.history.loaded_enabled {
            return;
        }
        self.history.loaded_enabled = true;
        let file = self.history_dir().join("enabled.toml");
        if let Ok((bytes, _)) = crate::fsio::read_bounded(&file, 256 * 1024)
            && let Ok(enabled) = toml::from_str::<Enabled>(&String::from_utf8_lossy(&bytes))
        {
            self.history.enabled = enabled.roots;
        }
    }

    /// Whether local history is on for the folder at `root`.
    pub fn history_enabled(&mut self, root: &Path) -> bool {
        self.load_history_enabled();
        self.history.enabled.contains(root)
    }

    /// Turn local history on or off for an open root folder. Turning it
    /// off keeps existing copies (clear them separately).
    pub fn set_history_enabled(&mut self, root: &Path, on: bool) -> Result<(), String> {
        if !self.roots.iter().any(|r| r.root() == root) {
            return Err("not a folder of this workspace".into());
        }
        self.load_history_enabled();
        let mut next = self.history.enabled.clone();
        if on {
            next.insert(root.to_path_buf());
        } else {
            next.remove(root);
        }
        let dir = self.history_dir();
        super::recovery::create_private_dir(&dir).map_err(|e| describe(&e))?;
        let text = toml::to_string(&Enabled {
            roots: next.clone(),
        })
        .map_err(|e| e.to_string())?;
        crate::fsio::replace_owned_file(&dir.join("enabled.toml"), text.as_bytes())
            .map_err(|e| describe(&e))?;
        self.history.enabled = next;
        self.history.version += 1;
        self.mark(crate::invalidations::Invalidation::History);
        Ok(())
    }

    /// Changes whenever local history (settings, copies, loaded texts)
    /// may have changed.
    pub fn history_version(&self) -> u64 {
        self.history.version
    }

    /// Why `path` is not copied, if it is not (history off, secret,
    /// generated, user exclusion).
    fn history_exclusion(&mut self, path: &Path) -> Option<FileHistory> {
        let Some(root) = self.owner_root(path).map(|r| r.root().to_path_buf()) else {
            return Some(FileHistory::Off);
        };
        if !self.history_enabled(&root) {
            return Some(FileHistory::Off);
        }
        let relative = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        if let Some(reason) = ide_ai::context::ignored_reason(&relative) {
            return Some(FileHistory::Excluded(reason));
        }
        if ide_ai::context::excluded_by(&self.history_settings().exclude, &relative).is_some() {
            return Some(FileHistory::Excluded("excluded by your history settings"));
        }
        None
    }

    /// Keep a copy of `path` (from `source`) if history covers it.
    pub(crate) fn history_capture(&mut self, path: &Path, label: &str, source: Source) {
        if self.history_exclusion(path).is_some() {
            return;
        }
        let capture = Capture {
            key: self.history_key(path),
            path: path.to_path_buf(),
            label: label.to_owned(),
            source,
            deleted: false,
        };
        self.submit_history(HistoryJob::Write {
            dir: self.history_dir(),
            capture,
            limits: self.history_settings().limits(),
        });
    }

    /// Copy an open document's current text.
    pub(crate) fn history_capture_document(&mut self, id: DocumentId, label: &str) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        if doc.untitled {
            return;
        }
        let (path, text) = (doc.path.clone(), doc.text.snapshot());
        self.history_capture(&path, label, Source::Text(text));
    }

    /// What to keep before `target` is deleted, if history covers its
    /// folder: decided here, copied by the delete job just before it
    /// deletes (so the copy is of what is deleted).
    pub(crate) fn history_delete_plan(&mut self, target: &Path) -> Option<DeleteCapture> {
        let root = self.owner_root(target)?.root().to_path_buf();
        if !self.history_enabled(&root) {
            return None;
        }
        let open = self
            .documents
            .values()
            .filter(|d| d.path.starts_with(target) && !d.untitled)
            .map(|d| (d.path.clone(), d.text.snapshot(), d.is_dirty()))
            .collect();
        Some(DeleteCapture {
            dir: self.history_dir(),
            root,
            exclude: self.history_settings().exclude.clone(),
            limits: self.history_settings().limits(),
            open,
            keys: self
                .history
                .index
                .as_ref()
                .map(|i| {
                    i.keys
                        .iter()
                        .filter(|(_, k)| k.path.starts_with(target))
                        .map(|(key, k)| (k.path.clone(), key.clone()))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    /// History followed a rename of `from` to `to`.
    pub(crate) fn history_moved(&mut self, from: &Path, to: &Path) {
        self.history.version += 1;
        self.mark(crate::invalidations::Invalidation::History);
        if let Some(index) = &mut self.history.index {
            for entries in index.keys.values_mut() {
                if let Some(path) = moved(&entries.path, from, to) {
                    entries.path = path;
                }
            }
        }
        self.history.scan_outdated |= self.history.scanning;
        let dir = self.history_dir().join("files");
        if fs::symlink_metadata(&dir).is_ok() {
            self.submit_history(HistoryJob::Move {
                dir,
                from: from.to_path_buf(),
                to: to.to_path_buf(),
            });
        }
    }

    /// The store key of `path`: an existing one (the file was renamed to
    /// here) or one derived from the path.
    fn history_key(&self, path: &Path) -> String {
        self.history
            .index
            .as_ref()
            .and_then(|i| i.keys.iter().find(|(_, k)| k.path == path))
            .map_or_else(|| key_of(path), |(key, _)| key.clone())
    }

    /// Every copy of `path`, oldest first (a renamed file can have copies
    /// under two keys).
    fn entries_of(&self, path: &Path) -> Option<Vec<HistoryEntry>> {
        let index = self.history.index.as_ref()?;
        let mut entries: Vec<HistoryEntry> = index
            .keys
            .values()
            .filter(|k| k.path == path)
            .flat_map(|k| k.entries.iter().cloned())
            .collect();
        entries.sort_by(|a, b| (a.time, &a.id).cmp(&(b.time, &b.id)));
        Some(entries)
    }

    fn submit_history(&mut self, job: HistoryJob) {
        if matches!(job, HistoryJob::Read { .. }) {
            return self.start_history(job);
        }
        if self.history.store_busy {
            if self.history.queue.len() < MAX_QUEUED {
                self.history.scanning |= matches!(job, HistoryJob::Scan { .. });
                self.history.queue.push_back(job);
            } else {
                log::warn!("local history is behind; a copy was skipped");
            }
            return;
        }
        self.start_history(job);
    }

    fn start_history(&mut self, job: HistoryJob) {
        let store = !matches!(job, HistoryJob::Read { .. });
        let scan = matches!(job, HistoryJob::Scan { .. });
        let read = match &job {
            HistoryJob::Read { file, .. } => Some(file.clone()),
            _ => None,
        };
        match self.background.submit(Job::History(job)) {
            Ok(id) => {
                self.jobs.insert(
                    id,
                    PendingJob::History {
                        read: read.and_then(|f| self.entry_id_of(&f)),
                    },
                );
                self.history.scanning |= scan;
                self.history.store_busy |= store;
            }
            // Busy: a copy is skipped (history is best effort), a request
            // is asked again by the view.
            Err(err) => {
                log::debug!("local history job skipped: {err}");
                if scan {
                    self.history.scanning = false;
                }
            }
        }
    }

    fn entry_id_of(&self, file: &Path) -> Option<String> {
        let name = file.file_name()?.to_str()?;
        let key = file.parent()?.file_name()?.to_str()?;
        Some(format!("{key}/{name}"))
    }

    fn ensure_history_index(&mut self) {
        if self.history.index.is_none() && !self.history.scanning {
            self.submit_history(HistoryJob::Scan {
                dir: self.history_dir(),
                limits: self.history_settings().limits(),
            });
        }
    }

    /// The copies kept of `path`, oldest first; starts reading the store
    /// the first time.
    pub fn file_history(&mut self, path: &Path) -> FileHistory {
        if let Some(off) = self.history_exclusion(path) {
            // Copies taken before history was turned off stay listed.
            if !matches!(off, FileHistory::Off) {
                return off;
            }
            if let Some(entries) = self.entries_of(path)
                && !entries.is_empty()
            {
                return FileHistory::Ready(entries);
            }
            return off;
        }
        self.ensure_history_index();
        match self.entries_of(path) {
            None => FileHistory::Loading,
            Some(entries) => FileHistory::Ready(entries),
        }
    }

    /// Files with history that are gone (deleted through the IDE or
    /// outside it) under the open roots, or `None` while loading.
    pub fn deleted_with_history(&mut self) -> Option<Vec<(PathBuf, HistoryEntry)>> {
        self.ensure_history_index();
        let index = self.history.index.as_ref()?;
        let roots: Vec<PathBuf> = self.roots.iter().map(|r| r.root().to_path_buf()).collect();
        // The newest copy per path (a renamed file has several keys).
        let mut newest: BTreeMap<PathBuf, HistoryEntry> = BTreeMap::new();
        for k in index.keys.values() {
            if !k.deleted
                || !roots.iter().any(|r| k.path.starts_with(r))
                || self.documents.values().any(|d| d.path == k.path)
            {
                continue;
            }
            if let Some(last) = k.entries.last()
                && newest.get(&k.path).is_none_or(|e| e.time < last.time)
            {
                newest.insert(k.path.clone(), last.clone());
            }
        }
        Some(newest.into_iter().collect())
    }

    fn entry_file(&self, id: &str) -> Option<PathBuf> {
        let (key, name) = id.split_once('/')?;
        let valid = key.len() == 16
            && key.bytes().all(|b| b.is_ascii_hexdigit())
            && name.ends_with(".snap")
            && !name.contains(['/', '\\'])
            && !name.starts_with('.');
        valid.then(|| self.history_dir().join("files").join(key).join(name))
    }

    /// The stored file, label and size limit of copy `id`, only if it is a
    /// copy of `path` (for comparisons; the caller reads it off the owner
    /// thread with [`read_entry`]).
    pub(crate) fn history_copy_of(
        &self,
        path: &Path,
        id: &str,
    ) -> Result<(PathBuf, String, u64), String> {
        let entries = self
            .entries_of(path)
            .ok_or("local history is still being read")?;
        let entry = entries
            .iter()
            .find(|e| e.id == id)
            .ok_or("no such local history copy of this file")?;
        let file = self.entry_file(id).ok_or("no such local history copy")?;
        Ok((
            file,
            entry.label.clone(),
            self.history_settings().limits().file_bytes,
        ))
    }

    /// Read a copy's text in the background; [`Ide::history_text`] has it
    /// after the next [`IdeEvent::Changed`].
    pub fn request_history_text(&mut self, id: &str) -> Result<(), String> {
        let file = self.entry_file(id).ok_or("no such history entry")?;
        if self.history_text(id).is_some() || self.history.reading.contains(id) {
            return Ok(());
        }
        self.history.reading.insert(id.to_owned());
        let limit = self.history_settings().limits().file_bytes;
        self.submit_history(HistoryJob::Read { file, limit });
        Ok(())
    }

    pub fn history_text(&self, id: &str) -> Option<&Result<String, String>> {
        self.history
            .texts
            .iter()
            .find(|(k, _)| k == id)
            .map(|(_, t)| t)
    }

    /// A reviewable proposal that restores `path` to the copy `id` (read
    /// first with [`Ide::request_history_text`]). An open document is
    /// replaced as one change at its current revision; a file that is gone
    /// becomes a new unsaved file. Nothing is written until the user saves.
    pub fn propose_history_restore(
        &mut self,
        path: &Path,
        id: &str,
    ) -> Result<EditProposal, String> {
        let text = match self.history_text(id) {
            Some(Ok(text)) => text.clone(),
            Some(Err(err)) => return Err(err.clone()),
            None => return Err("the copy is not loaded yet".into()),
        };
        if self.owner_root(path).is_none() {
            return Err("the file is outside the workspace".into());
        }
        let when = self
            .entries_of(path)
            .unwrap_or_default()
            .into_iter()
            .find(|e| e.id == id)
            .map(|e| e.label)
            .unwrap_or_default();
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let target_and_edit = if let Some(doc) = self.documents.values().find(|d| d.path == path) {
            Some((
                ChangeTarget::Document {
                    id: doc.id,
                    revision: doc.revision(),
                },
                TextChange::chars(0..doc.text.len_chars(), text.clone()),
            ))
        } else if fs::symlink_metadata(path).is_ok() {
            None
        } else {
            Some((
                ChangeTarget::NewFile {
                    path: path.to_path_buf(),
                },
                TextChange::chars(0..0, text.clone()),
            ))
        };
        let (target, edit) = match target_and_edit {
            Some(t) => t,
            None => {
                // A closed file on disk: replace its whole content as read
                // now; the review checks it is still the same.
                let (doc, fingerprint) =
                    crate::documents::read_document(path, self.max_document_bytes)
                        .map_err(|e| e.to_string())?;
                (
                    ChangeTarget::File {
                        path: path.to_path_buf(),
                        version: Some(fingerprint),
                    },
                    TextChange::chars(0..doc.len_chars(), text.clone()),
                )
            }
        };
        Ok(EditProposal {
            kind: Default::default(),
            title: format!("Restore {name} from local history"),
            source: ProposalSource::User,
            explanation: format!("Replace the file with the copy kept as \u{201c}{when}\u{201d}."),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: vec![FileChange {
                target,
                edits: vec![edit],
            }],
        })
    }

    /// Remove kept copies: of one root folder's files, or all.
    pub fn clear_history(&mut self, root: Option<&Path>) {
        self.history.version += 1;
        self.mark(crate::invalidations::Invalidation::History);
        match (&mut self.history.index, root) {
            (Some(index), Some(root)) => index.keys.retain(|_, k| !k.path.starts_with(root)),
            (index, None) => *index = Some(Index::default()),
            (None, Some(_)) => {}
        }
        self.history.scan_outdated |= self.history.scanning;
        self.history.texts.clear();
        self.submit_history(HistoryJob::Clear {
            dir: self.history_dir(),
            root: root.map(Path::to_path_buf),
            limits: self.history_settings().limits(),
        });
    }

    pub(crate) fn finish_history(
        &mut self,
        read: Option<String>,
        outcome: HistoryOutcome,
        events: &mut Vec<IdeEvent>,
    ) {
        self.history.version += 1;
        self.mark(crate::invalidations::Invalidation::History);
        let mut outdated = false;
        if matches!(outcome, HistoryOutcome::Scanned(_)) {
            self.history.scanning = false;
            outdated = std::mem::take(&mut self.history.scan_outdated);
        }
        if !matches!(outcome, HistoryOutcome::Read(_)) {
            self.history.store_busy = false;
            while !self.history.store_busy
                && let Some(next) = self.history.queue.pop_front()
            {
                self.start_history(next);
            }
        }
        match outcome {
            HistoryOutcome::Written(Some((key, path, entry, pruned))) => {
                if let Some(index) = &mut self.history.index {
                    let k = index.keys.entry(key).or_insert_with(|| KeyEntries {
                        path: path.clone(),
                        ..KeyEntries::default()
                    });
                    k.path = path;
                    k.deleted = entry.label.starts_with("Deleted");
                    k.entries.retain(|e| !pruned.contains(&e.id));
                    k.entries.push(entry);
                }
                events.push(IdeEvent::Changed);
            }
            HistoryOutcome::Written(None) => {}
            HistoryOutcome::Scanned(index) => {
                self.history.index = (!outdated).then_some(index);
                events.push(IdeEvent::Changed);
            }
            HistoryOutcome::Read(result) => {
                if let Some(id) = read {
                    self.history.reading.remove(&id);
                    self.history.texts.retain(|(k, _)| *k != id);
                    if self.history.texts.len() >= MAX_LOADED_TEXTS {
                        let _ = self.history.texts.remove(0);
                    }
                    self.history.texts.push((id, result));
                }
                events.push(IdeEvent::Changed);
            }
            HistoryOutcome::Cleared(result) => {
                if let Err(err) = result {
                    log::warn!("local history: {err}");
                }
                // A copy written just before is gone as well: read again.
                self.history.index = None;
                events.push(IdeEvent::Changed);
            }
            HistoryOutcome::Done(Err(err)) => log::warn!("local history: {err}"),
            HistoryOutcome::Done(Ok(())) => {}
        }
    }

    /// Files were deleted through the IDE with copies taken by the delete
    /// job: read the store again when next asked.
    pub(crate) fn history_deleted(&mut self) {
        self.history.version += 1;
        self.mark(crate::invalidations::Invalidation::History);
        self.history.index = None;
        self.history.scan_outdated |= self.history.scanning;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{IdeOptions, config::ConfigPaths};

    /// A scan that read the store before a delete ends after it: what it
    /// read must not hide the deleted file (seen in CI run 53101269656).
    #[test]
    fn a_scan_from_before_a_delete_does_not_hide_the_deleted_file() {
        let dir = tempfile::tempdir().unwrap();
        let base = crate::workspace::canonicalize(dir.path()).unwrap();
        let root = base.join("project");
        fs::create_dir_all(&root).unwrap();
        let file = root.join("a.txt");
        fs::write(&file, "a\n").unwrap();
        let mut ide = crate::Ide::new(IdeOptions::new(ConfigPaths::at(&base.join("config"))));
        ide.open_workspace(&root).unwrap();
        ide.set_history_enabled(&root, true).unwrap();
        let limits = ide.history_settings().limits();

        ide.history.scanning = true;
        let before = scan(&ide.history_dir(), limits);
        let capture = Capture {
            key: key_of(&file),
            path: file.clone(),
            label: "Deleted".into(),
            source: Source::Disk,
            deleted: true,
        };
        write_capture(&ide.history_dir(), capture, limits).unwrap();
        fs::remove_file(&file).unwrap();
        ide.history_deleted();
        ide.finish_history(None, HistoryOutcome::Scanned(before), &mut Vec::new());

        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let listed = loop {
            if let Some(files) = ide.deleted_with_history() {
                break files;
            }
            assert!(std::time::Instant::now() < deadline, "never read again");
            ide.wait_for_background(Duration::from_millis(20));
            ide.poll(std::time::Instant::now());
        };
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].0, file);
    }

    /// Questions asked while the store is busy wait for one scan.
    #[test]
    fn many_questions_queue_one_scan() {
        let dir = tempfile::tempdir().unwrap();
        let mut ide = crate::Ide::new(IdeOptions::new(ConfigPaths::at(dir.path())));
        ide.history.store_busy = true;
        for _ in 0..20 {
            assert!(ide.deleted_with_history().is_none());
        }
        assert_eq!(ide.history.queue.len(), 1);
    }
}
