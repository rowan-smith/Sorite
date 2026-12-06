//! Recovery of unsaved changes after a crash.
//!
//! While a document has unsaved changes, a copy is written (debounced, on
//! the background pool) to `<config>/recovery/`, with private permissions.
//! The copy is removed when the document is saved, its changes are undone,
//! or it is closed without saving. It is **not** removed when the process
//! dies, so the next session can offer it.
//!
//! Recovering never touches the file on disk. If the disk still has the
//! version the changes were based on, the file opens with the recovered
//! text as unsaved changes. Otherwise the text opens as an untitled buffer
//! that must be saved with Save As.

use std::collections::HashMap;
use std::fs;
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ide_text::{Revision, TextSnapshot};
use serde::{Deserialize, Serialize};

use super::{Ide, Notice, PendingJob};
use crate::background::Job;
use crate::documents::{DocumentId, read_document};

/// Bounds of the recovery store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryLimits {
    /// Snapshots kept; the oldest are removed first.
    pub max_entries: usize,
    /// Larger documents are not snapshotted.
    pub max_entry_bytes: usize,
    /// Older snapshots are removed at startup.
    pub max_age: Duration,
    /// Minimum time between snapshots of one document.
    pub debounce: Duration,
}

impl Default for RecoveryLimits {
    fn default() -> Self {
        Self {
            max_entries: 64,
            max_entry_bytes: 16 * 1024 * 1024,
            max_age: Duration::from_secs(14 * 24 * 60 * 60),
            debounce: Duration::from_secs(2),
        }
    }
}

const FORMAT: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Meta {
    version: u32,
    workspace: Option<PathBuf>,
    path: PathBuf,
    untitled: bool,
    /// Length and content hash of the disk version the changes are based on.
    base: Option<(u64, String)>,
    saved_at: u64,
}

/// A snapshot from an earlier session that can be recovered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveredBuffer {
    pub key: String,
    pub path: PathBuf,
    pub untitled: bool,
    pub saved_at: SystemTime,
}

#[derive(Debug)]
pub enum RecoveryJob {
    Write {
        dir: PathBuf,
        key: String,
        meta: String,
        text: TextSnapshot,
    },
    Remove {
        dir: PathBuf,
        key: String,
    },
}

impl RecoveryJob {
    pub(crate) fn run(&self) -> Result<(), String> {
        match self {
            RecoveryJob::Write {
                dir,
                key,
                meta,
                text,
            } => {
                create_private_dir(dir).map_err(|e| crate::fsio::describe(&e))?;
                // Text first: a meta file always has its text.
                crate::fsio::replace_owned_file(&dir.join(format!("{key}.txt")), &text.to_bytes())
                    .and_then(|()| {
                        crate::fsio::replace_owned_file(
                            &dir.join(format!("{key}.toml")),
                            meta.as_bytes(),
                        )
                    })
                    .map_err(|e| crate::fsio::describe(&e))
            }
            RecoveryJob::Remove { dir, key } => {
                remove_entry(dir, key);
                Ok(())
            }
        }
    }
}

fn remove_entry(dir: &Path, key: &str) {
    // Meta first: text without meta is ignored and pruned.
    for ext in ["toml", "txt"] {
        let path = dir.join(format!("{key}.{ext}"));
        if let Err(err) = fs::remove_file(&path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("could not remove {}: {err}", path.display());
        }
    }
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn hash_hex(parts: &[&[u8]]) -> String {
    #[allow(deprecated)]
    let mut hasher = std::hash::SipHasher::new();
    for part in parts {
        hasher.write(part);
        hasher.write_u8(0);
    }
    format!("{:016x}", hasher.finish())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[derive(Debug)]
struct Tracked {
    key: String,
    revision: Revision,
    last_write: Instant,
}

#[derive(Debug)]
pub(crate) struct RecoveryState {
    dir: PathBuf,
    limits: RecoveryLimits,
    /// Distinguishes untitled buffers of this session from earlier ones.
    session: String,
    tracked: HashMap<DocumentId, Tracked>,
    available: Vec<RecoveredBuffer>,
}

impl RecoveryState {
    pub(crate) fn new(dir: PathBuf, limits: RecoveryLimits) -> Self {
        let session = hash_hex(&[
            &std::process::id().to_le_bytes(),
            &SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
                .to_le_bytes(),
        ]);
        let state = Self {
            dir,
            limits,
            session,
            tracked: HashMap::new(),
            available: Vec::new(),
        };
        state.prune();
        state
    }

    fn entries(&self) -> Vec<(String, Meta)> {
        let Ok(read) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        read.filter_map(Result::ok)
            .filter_map(|e| {
                let path = e.path();
                if path.extension()? != "toml" {
                    return None;
                }
                let key = path.file_stem()?.to_str()?.to_owned();
                let text = fs::read_to_string(&path).ok()?;
                let meta: Meta = toml::from_str(&text).ok()?;
                (meta.version == FORMAT).then_some((key, meta))
            })
            .collect()
    }

    /// Remove expired entries, entries beyond the count limit and text
    /// files without metadata.
    fn prune(&self) {
        let mut entries = self.entries();
        let cutoff = now_secs().saturating_sub(self.limits.max_age.as_secs());
        entries.sort_by_key(|(_, m)| std::cmp::Reverse(m.saved_at));
        for (index, (key, meta)) in entries.iter().enumerate() {
            if meta.saved_at < cutoff || index >= self.limits.max_entries {
                remove_entry(&self.dir, key);
            }
        }
        if let Ok(read) = fs::read_dir(&self.dir) {
            for entry in read.filter_map(Result::ok) {
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "txt")
                    && !path.with_extension("toml").exists()
                {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }
}

impl Ide {
    /// Snapshots from earlier sessions for the open folder (and untitled
    /// buffers), newest first.
    pub fn recoverable(&self) -> &[RecoveredBuffer] {
        &self.recovery.available
    }

    /// Re-read the store for the current folder.
    pub(super) fn scan_recovery(&mut self) {
        let root = self.workspace.as_ref().map(|w| w.root().to_path_buf());
        let own: Vec<&str> = self
            .recovery
            .tracked
            .values()
            .map(|t| t.key.as_str())
            .collect();
        let mut available: Vec<RecoveredBuffer> = self
            .recovery
            .entries()
            .into_iter()
            .filter(|(key, meta)| {
                !own.contains(&key.as_str())
                    && (meta.untitled || (root.is_some() && meta.workspace == root))
            })
            .map(|(key, meta)| RecoveredBuffer {
                key,
                path: meta.path,
                untitled: meta.untitled,
                saved_at: UNIX_EPOCH + Duration::from_secs(meta.saved_at),
            })
            .collect();
        available.sort_by_key(|b| std::cmp::Reverse(b.saved_at));
        self.recovery.available = available;
    }

    /// Open a recovered snapshot as unsaved changes. Never writes the file.
    pub fn recover(&mut self, key: &str) -> Result<DocumentId, String> {
        let entry = self
            .recovery
            .available
            .iter()
            .find(|b| b.key == key)
            .cloned()
            .ok_or("that snapshot is no longer available")?;
        let dir = self.recovery.dir.clone();
        let meta: Meta = fs::read_to_string(dir.join(format!("{key}.toml")))
            .map_err(|e| crate::fsio::describe(&e))
            .and_then(|t| toml::from_str(&t).map_err(|e| e.to_string()))?;
        let bytes =
            fs::read(dir.join(format!("{key}.txt"))).map_err(|e| crate::fsio::describe(&e))?;
        let recovered = ide_text::Document::from_bytes(&bytes).map_err(|e| e.to_string())?;
        let text = recovered.text();
        if !entry.untitled && self.documents.values().any(|d| d.path == entry.path) {
            return Err(format!(
                "{} is open; close it before recovering",
                entry.path.display()
            ));
        }
        // Only on top of the exact version the changes were based on.
        let on_disk = (!entry.untitled)
            .then(|| read_document(&entry.path, self.max_document_bytes).ok())
            .flatten()
            .filter(|(_, fp)| {
                let (len, hash) = fp.content_id();
                meta.base.as_ref() == Some(&(len, format!("{hash:016x}")))
            });
        let id = match on_disk {
            Some((document, fingerprint)) => {
                let id = self.insert_document(entry.path.clone(), document, Some(fingerprint));
                self.replace_all_text(id, text);
                id
            }
            None => {
                let id = self.new_untitled();
                self.replace_all_text(id, text);
                if !entry.untitled {
                    self.notices.push(Notice::Warning(format!(
                        "{} changed on disk since; the recovered text opened as a new buffer. Use Save As.",
                        entry.path.display()
                    )));
                }
                id
            }
        };
        self.discard_recovery(key);
        Ok(id)
    }

    /// Delete a snapshot from an earlier session.
    pub fn discard_recovery(&mut self, key: &str) {
        self.recovery.available.retain(|b| b.key != key);
        remove_entry(&self.recovery.dir, key);
    }

    fn replace_all_text(&mut self, id: DocumentId, text: String) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let len = doc.text.len_chars();
        let selection = doc.selection;
        if let Ok(changes) = doc.text.apply(
            vec![ide_text::Edit::replace(0..len, text)],
            selection,
            ide_text::Selection::caret(0),
            ide_text::EditGroupHint::Standalone,
        ) {
            doc.selection = ide_text::Selection::caret(0);
            self.after_changes(id, &changes);
        }
    }

    /// Snapshot changed unsaved documents; drop snapshots of documents that
    /// are clean again. Called from [`Ide::poll`].
    pub(super) fn recovery_tick(&mut self, now: Instant) {
        let limits = self.recovery.limits;
        let root = self.workspace.as_ref().map(|w| w.root().to_path_buf());
        let mut writes = Vec::new();
        let mut removes = Vec::new();
        for doc in self.documents.values() {
            let tracked = self.recovery.tracked.get(&doc.id);
            if !doc.is_dirty() || doc.text.len_bytes() > limits.max_entry_bytes {
                if tracked.is_some() {
                    removes.push(doc.id);
                }
                continue;
            }
            let due = tracked.is_none_or(|t| {
                t.revision != doc.revision() && now.duration_since(t.last_write) >= limits.debounce
            });
            if due {
                writes.push(doc.id);
            }
        }
        for id in removes {
            self.recovery_remove(id);
        }
        for id in writes {
            let doc = &self.documents[&id];
            let key = match self.recovery.tracked.get(&id) {
                Some(t) => t.key.clone(),
                None if doc.untitled => format!("untitled-{}-{}", self.recovery.session, id.0),
                None => hash_hex(&[
                    root.as_deref()
                        .unwrap_or(Path::new(""))
                        .as_os_str()
                        .as_encoded_bytes(),
                    doc.path.as_os_str().as_encoded_bytes(),
                ]),
            };
            let meta = Meta {
                version: FORMAT,
                workspace: root.clone(),
                path: doc.path.clone(),
                untitled: doc.untitled,
                base: doc.fingerprint.map(|fp| {
                    let (len, hash) = fp.content_id();
                    (len, format!("{hash:016x}"))
                }),
                saved_at: now_secs(),
            };
            let Ok(meta) = toml::to_string(&meta) else {
                continue;
            };
            let job = Job::Recovery(RecoveryJob::Write {
                dir: self.recovery.dir.clone(),
                key: key.clone(),
                meta,
                text: doc.text.snapshot(),
            });
            let revision = doc.revision();
            match self.background.submit(job) {
                Ok(job_id) => {
                    self.jobs.insert(job_id, PendingJob::Recovery);
                    self.recovery.tracked.insert(
                        id,
                        Tracked {
                            key,
                            revision,
                            last_write: now,
                        },
                    );
                }
                // Busy: try again on a later poll.
                Err(_) => break,
            }
        }
    }

    /// The document was saved, closed or discarded: drop its snapshot.
    pub(super) fn recovery_remove(&mut self, id: DocumentId) {
        if let Some(tracked) = self.recovery.tracked.remove(&id) {
            let job = Job::Recovery(RecoveryJob::Remove {
                dir: self.recovery.dir.clone(),
                key: tracked.key.clone(),
            });
            match self.background.submit(job) {
                Ok(job_id) => {
                    self.jobs.insert(job_id, PendingJob::Recovery);
                }
                // Never leave a snapshot of discarded text behind.
                Err(_) => remove_entry(&self.recovery.dir, &tracked.key),
            }
        }
    }

    /// The document moved: its snapshot is rewritten under the new key.
    pub(super) fn recovery_relocated(&mut self, id: DocumentId) {
        self.recovery_remove(id);
    }
}
