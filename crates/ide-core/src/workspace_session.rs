//! Workspace session restore (P4-010): what a folder looked like when it
//! was last closed, kept per set of workspace roots in the configuration
//! folder (`sessions/<key>.json`, private convenience state, never in the
//! workspace).
//!
//! A session holds the frontend's editor arrangement ([`EditorSession`]:
//! groups, tabs in order, the pinned count, the active tab, each file's
//! cursor and first visible line, and contributed tabs as `(type, token)`),
//! the project contexts and per-project choices of the project model
//! (P4-007), and the stamps of the project manifests when it was written,
//! so a manifest changed while Sorite was closed is reported.
//!
//! Restoring opens nothing: [`crate::Ide::restore_session`] returns the
//! arrangement, and the frontend opens only the tabs it shows. A damaged,
//! unreadable or newer file gives an empty session and a notice; it is
//! replaced at the next write.
//!
//! Writing is off the owner thread: [`crate::Ide::store_session`] hands the
//! session to one writer thread (started on first use) through a one-slot
//! mailbox, so a burst of changes writes only the latest. Stamping the
//! manifests happens on that thread too. Shutdown flushes the slot and
//! waits for the writer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::subsystem::{Cx, Subsystem};

/// The format written; a newer one is not read.
pub const SESSION_VERSION: u32 = 1;
/// A session file is never read past this.
pub const MAX_SESSION_BYTES: usize = 256 * 1024;
/// Tabs kept over all groups; later ones are dropped.
pub const MAX_SESSION_TABS: usize = 256;
/// Editor groups kept.
pub const MAX_SESSION_GROUPS: usize = 8;
/// Longest restore token of a contributed tab, in bytes (ADR 0080).
pub const MAX_RESTORE_TOKEN: usize = 512;
/// Manifests stamped per session.
pub const MAX_MANIFEST_STAMPS: usize = 512;
/// Places kept in the navigation history (P4-011); older ones are dropped.
pub const MAX_HISTORY: usize = 100;
/// Project context choices and per-project choices kept.
const MAX_CHOICES: usize = 1024;

/// A frontend's editor arrangement.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSession {
    pub groups: Vec<GroupSession>,
    pub active_group: usize,
    /// Back and forward through the places navigated to (P4-011).
    pub history: HistorySession,
}

/// The navigation history: places oldest first and the current one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HistorySession {
    pub places: Vec<PlaceSession>,
    /// Index into `places` of where the person is.
    pub at: usize,
}

/// One place: a file position or a contributed (virtual) tab, in a group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceSession {
    pub group: usize,
    pub tab: TabSession,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupSession {
    /// In display order.
    pub tabs: Vec<TabSession>,
    /// The first `pinned` tabs are pinned.
    pub pinned: usize,
    /// Index into `tabs`.
    pub active: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TabSession {
    /// A file: where the cursor was (zero-based line and column in
    /// characters) and the first visible line.
    File {
        path: PathBuf,
        #[serde(default)]
        cursor: Option<(u32, u32)>,
        #[serde(default)]
        top_line: u32,
    },
    /// A contributed tab (ADR 0080): restored as an inert placeholder.
    Contributed { tab_type: String, token: String },
}

/// What [`crate::Ide::restore_session`] found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RestoredSession {
    pub editors: EditorSession,
    /// Why nothing (or less) was restored, for a notice.
    pub notice: Option<String>,
    /// Manifests that changed, appeared or went away while the folder was
    /// closed (their projects were read afresh at discovery).
    pub changed_while_closed: Vec<PathBuf>,
    /// Files of restored tabs that no longer exist (moved or deleted);
    /// their tabs were dropped.
    pub missing: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    path: PathBuf,
    len: Option<u64>,
    modified_ns: Option<u128>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    version: u32,
    roots: Vec<PathBuf>,
    editors: EditorSession,
    contexts: Vec<(PathBuf, String)>,
    project_settings: BTreeMap<String, BTreeMap<String, String>>,
    manifests: Vec<Stamp>,
}

/// One write the writer thread carries out.
#[derive(Debug)]
struct Job {
    path: PathBuf,
    stored: Stored,
    /// Folders whose manifests are stamped, with the manifest names.
    manifest_dirs: Vec<PathBuf>,
    markers: Vec<ide_languages::provider::RootMarker>,
}

#[derive(Debug, Default)]
struct Mailbox {
    job: Option<Job>,
    closing: bool,
    /// Jobs taken and not finished (for flushing).
    busy: bool,
    /// Writes carried out and the last error, for tests and notices.
    written: u64,
    error: Option<String>,
}

#[derive(Debug, Default)]
struct Shared {
    mailbox: Mutex<Mailbox>,
    wake: Condvar,
}

/// The subsystem: the loaded session of the current workspace and the
/// writer.
#[derive(Debug, Default)]
pub(crate) struct WorkspaceSession {
    /// The session file of the current roots, once known.
    path: Option<PathBuf>,
    roots: Vec<PathBuf>,
    /// The file as read, for [`crate::Ide::restore_session`].
    loaded: Option<(Stored, Option<String>)>,
    shared: Arc<Shared>,
    writer: Option<std::thread::JoinHandle<()>>,
}

fn stamp(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file());
    Stamp {
        path: path.to_path_buf(),
        len: meta.as_ref().map(std::fs::Metadata::len),
        modified_ns: meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos()),
    }
}

fn manifests(dirs: &[PathBuf], markers: &[ide_languages::provider::RootMarker]) -> Vec<Stamp> {
    let mut out = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut found: Vec<PathBuf> = entries
            .take(512)
            .filter_map(Result::ok)
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                markers.iter().any(|m| m.matches(&name))
            })
            .map(|e| e.path())
            .collect();
        found.sort();
        for path in found {
            if out.len() >= MAX_MANIFEST_STAMPS {
                return out;
            }
            out.push(stamp(&path));
        }
    }
    out
}

fn write_loop(shared: Arc<Shared>) {
    let mut last: Option<Vec<u8>> = None;
    loop {
        let job = {
            let mut mailbox = shared.mailbox.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(job) = mailbox.job.take() {
                    mailbox.busy = true;
                    break Some(job);
                }
                if mailbox.closing {
                    break None;
                }
                mailbox = shared.wake.wait(mailbox).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some(mut job) = job else {
            return;
        };
        job.stored.manifests = manifests(&job.manifest_dirs, &job.markers);
        let result = serde_json::to_vec_pretty(&job.stored)
            .map_err(|e| e.to_string())
            .and_then(|bytes| {
                if last.as_ref() == Some(&bytes) {
                    return Ok(false);
                }
                crate::fsio::replace_owned_file(&job.path, &bytes)
                    .map_err(|e| crate::fsio::describe(&e))?;
                last = Some(bytes);
                Ok(true)
            });
        let mut mailbox = shared.mailbox.lock().unwrap_or_else(|e| e.into_inner());
        mailbox.busy = false;
        match result {
            Ok(true) => {
                mailbox.written += 1;
                mailbox.error = None;
            }
            Ok(false) => {}
            Err(e) => mailbox.error = Some(e),
        }
        shared.wake.notify_all();
    }
}

/// The file name for a set of roots: a stable hash of their paths.
fn file_for(dir: &Path, roots: &[PathBuf]) -> PathBuf {
    // FNV-1a: stable across runs and platforms (unlike `DefaultHasher`).
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for root in roots {
        for b in root.to_string_lossy().bytes().chain([0]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    dir.join(format!("{h:016x}.json"))
}

fn read(path: &Path, roots: &[PathBuf]) -> (Stored, Option<String>) {
    let bytes = match crate::fsio::read_bounded(path, MAX_SESSION_BYTES) {
        Ok((bytes, _)) => bytes,
        Err(crate::fsio::ReadError::NotFound) => return (Stored::default(), None),
        Err(e) => {
            return (
                Stored::default(),
                Some(format!(
                    "The saved session could not be read ({e}); no editors were restored."
                )),
            );
        }
    };
    match serde_json::from_slice::<Stored>(&bytes) {
        Ok(s) if s.version > SESSION_VERSION => (
            Stored::default(),
            Some(
                "The saved session was written by a newer Sorite; no editors were restored.".into(),
            ),
        ),
        Ok(s) if s.roots != roots => (Stored::default(), None),
        Ok(s) => (bounded(s), None),
        Err(e) => (
            Stored::default(),
            Some(format!(
                "The saved session is damaged ({e}); no editors were restored."
            )),
        ),
    }
}

/// Drop what is over the bounds or not well formed.
fn bounded(mut s: Stored) -> Stored {
    s.editors = bounded_editors(s.editors);
    s.contexts.truncate(MAX_CHOICES);
    while s.project_settings.len() > MAX_CHOICES {
        let last = s
            .project_settings
            .keys()
            .next_back()
            .cloned()
            .unwrap_or_default();
        s.project_settings.remove(&last);
    }
    s.manifests.truncate(MAX_MANIFEST_STAMPS);
    s
}

/// A tab entry that may be kept: an absolute file, or a contributed tab
/// with a bounded type and restore token.
fn valid_tab(t: &TabSession) -> bool {
    match t {
        TabSession::File { path, .. } => path.is_absolute(),
        TabSession::Contributed { tab_type, token } => {
            !tab_type.is_empty()
                && tab_type.len() <= 96
                && token.len() <= MAX_RESTORE_TOKEN
                && !token.chars().any(char::is_control)
        }
    }
}

/// The history within its bound (the newest places), with valid entries
/// only and `at` pointing at one of them.
pub fn bounded_history(mut h: HistorySession) -> HistorySession {
    let mut at = h.at.min(h.places.len().saturating_sub(1));
    let mut kept = Vec::with_capacity(h.places.len().min(MAX_HISTORY));
    for (i, place) in h.places.drain(..).enumerate() {
        if valid_tab(&place.tab) && place.group < MAX_SESSION_GROUPS {
            kept.push(place);
        } else if i < at {
            at -= 1;
        }
    }
    if kept.len() > MAX_HISTORY {
        let cut = kept.len() - MAX_HISTORY;
        kept.drain(..cut);
        at = at.saturating_sub(cut);
    }
    HistorySession {
        at: at.min(kept.len().saturating_sub(1)),
        places: kept,
    }
}

fn bounded_editors(mut e: EditorSession) -> EditorSession {
    e.groups.truncate(MAX_SESSION_GROUPS);
    e.history = bounded_history(std::mem::take(&mut e.history));
    let mut budget = MAX_SESSION_TABS;
    for g in &mut e.groups {
        g.tabs.retain(valid_tab);
        g.tabs.truncate(budget);
        budget -= g.tabs.len();
        g.pinned = g.pinned.min(g.tabs.len());
        if g.active.is_some_and(|a| a >= g.tabs.len()) {
            g.active = (!g.tabs.is_empty()).then_some(0);
        }
    }
    e.groups.retain(|g| !g.tabs.is_empty());
    if e.active_group >= e.groups.len() {
        e.active_group = 0;
    }
    e
}

impl WorkspaceSession {
    fn ensure_writer(&mut self) {
        if self.writer.is_none() {
            let shared = Arc::clone(&self.shared);
            self.writer = std::thread::Builder::new()
                .name("sorite-session-writer".into())
                .spawn(move || write_loop(shared))
                .ok();
        }
    }

    fn post(&mut self, job: Job) {
        self.ensure_writer();
        let mut mailbox = self
            .shared
            .mailbox
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        mailbox.job = Some(job);
        self.shared.wake.notify_all();
    }

    /// Wait until the writer has nothing left (bounded by the write).
    fn flush(&self) {
        if self.writer.is_none() {
            return;
        }
        let mut mailbox = self
            .shared
            .mailbox
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        while mailbox.job.is_some() || mailbox.busy {
            mailbox = self
                .shared
                .wake
                .wait(mailbox)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    fn status(&self) -> (u64, Option<String>) {
        let mailbox = self
            .shared
            .mailbox
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        (mailbox.written, mailbox.error.clone())
    }
}

impl Subsystem for WorkspaceSession {
    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        let roots = cx.root_paths();
        if roots != self.roots {
            // The previous workspace's last write finishes first.
            self.flush();
            self.roots = roots;
            self.path = None;
            self.loaded = None;
        }
    }

    fn shutdown(&mut self) {
        self.flush();
        {
            let mut mailbox = self
                .shared
                .mailbox
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            mailbox.closing = true;
            self.shared.wake.notify_all();
        }
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

impl crate::Ide {
    fn session_file(&mut self) -> Option<PathBuf> {
        let roots: Vec<PathBuf> = self
            .roots()
            .iter()
            .map(|r| r.root().to_path_buf())
            .collect();
        if roots.is_empty() {
            return None;
        }
        if self.workspace_session.roots != roots {
            self.workspace_session.roots = roots.clone();
            self.workspace_session.path = None;
            self.workspace_session.loaded = None;
        }
        let dir = self.config_paths().sessions();
        let path = self
            .workspace_session
            .path
            .get_or_insert_with(|| file_for(&dir, &roots))
            .clone();
        Some(path)
    }

    /// The session saved for the open roots: the editor arrangement for
    /// the frontend to restore lazily, with project contexts and choices
    /// applied to the project model. Reads one bounded file and stamps the
    /// saved manifests; opens no document and starts nothing.
    pub fn restore_session(&mut self) -> RestoredSession {
        let Some(path) = self.session_file() else {
            return RestoredSession::default();
        };
        let roots = self.workspace_session.roots.clone();
        let (stored, notice) = self
            .workspace_session
            .loaded
            .get_or_insert_with(|| read(&path, &roots))
            .clone();
        let changed_while_closed = stored
            .manifests
            .iter()
            .filter(|s| stamp(&s.path) != **s)
            .map(|s| s.path.clone())
            .collect();
        {
            let crate::session::Parts {
                mut cx,
                project_model,
                ..
            } = self.parts(std::time::Instant::now());
            for (file, project) in &stored.contexts {
                project_model.choose_context(&mut cx, file.clone(), project.clone());
            }
            for (project, values) in &stored.project_settings {
                for (key, value) in values {
                    if crate::project_model::PROJECT_SETTING_KEYS.contains(&key.as_str()) {
                        project_model.set_project_setting(
                            &mut cx,
                            project,
                            key,
                            Some(value.clone()),
                        );
                    }
                }
            }
        }
        // Tabs of files that went away are dropped (one metadata call per
        // file tab, at most MAX_SESSION_TABS); a changed file is simply
        // read when its tab is first shown.
        let mut editors = stored.editors;
        let mut missing = Vec::new();
        for group in &mut editors.groups {
            let active = group.active.and_then(|a| group.tabs.get(a).cloned());
            let mut kept = Vec::with_capacity(group.tabs.len());
            let mut pinned = 0;
            for (i, tab) in group.tabs.drain(..).enumerate() {
                if let TabSession::File { path, .. } = &tab
                    && !path.is_file()
                {
                    missing.push(path.clone());
                    continue;
                }
                if i < group.pinned {
                    pinned += 1;
                }
                kept.push(tab);
            }
            group.pinned = pinned;
            group.active = active
                .and_then(|a| kept.iter().position(|t| *t == a))
                .or((!kept.is_empty()).then_some(0));
            group.tabs = kept;
        }
        let editors = bounded_editors(editors);
        RestoredSession {
            editors,
            notice,
            changed_while_closed,
            missing,
        }
    }

    /// Keep `editors` (with the project model's contexts and choices) as
    /// the session of the open roots. Written on the session writer
    /// thread; only the latest of a burst is written.
    pub fn store_session(&mut self, editors: EditorSession) {
        let Some(path) = self.session_file() else {
            return;
        };
        let manifest_dirs: Vec<PathBuf> = {
            let model = self.project_model();
            let mut dirs: Vec<PathBuf> = model
                .projects
                .iter()
                .map(|p| p.root().to_path_buf())
                .collect();
            dirs.sort();
            dirs.dedup();
            dirs
        };
        let markers = self.manifest_markers();
        let contexts: Vec<(PathBuf, String)> = self
            .project_model
            .contexts()
            .map(|(p, id)| (p.to_path_buf(), id.to_owned()))
            .collect();
        let stored = Stored {
            version: SESSION_VERSION,
            roots: self.workspace_session.roots.clone(),
            editors: bounded_editors(editors),
            contexts,
            project_settings: self.project_model.project_settings().clone(),
            manifests: Vec::new(),
        };
        // A later restore in this run sees what was stored.
        self.workspace_session.loaded = Some((stored.clone(), None));
        self.workspace_session.post(Job {
            path,
            stored,
            manifest_dirs,
            markers,
        });
    }

    /// Whether opening a folder restores its editors (`startup.mode =
    /// "restoreSession"`); project choices are restored either way.
    pub fn restores_editor_session(&self) -> bool {
        self.settings.startup.mode == crate::recent_projects::StartupMode::RestoreSession
    }

    /// Wait for the session writer to finish what it was given (closing a
    /// window, tests).
    pub fn flush_session(&self) {
        self.workspace_session.flush();
    }

    /// Session files written in this run, and the last write error.
    pub fn session_write_status(&self) -> (u64, Option<String>) {
        self.workspace_session.status()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_drop_bad_tabs_and_fix_indexes() {
        let long = "x".repeat(MAX_RESTORE_TOKEN + 1);
        let e = EditorSession {
            groups: vec![
                GroupSession {
                    tabs: vec![
                        TabSession::File {
                            path: PathBuf::from("relative.rs"),
                            cursor: None,
                            top_line: 0,
                        },
                        TabSession::Contributed {
                            tab_type: "sorite.ai.conversation".into(),
                            token: long,
                        },
                        TabSession::Contributed {
                            tab_type: "sorite.ai.conversation".into(),
                            token: "c1".into(),
                        },
                    ],
                    pinned: 5,
                    active: Some(9),
                },
                GroupSession::default(),
            ],
            active_group: 4,
            ..Default::default()
        };
        let e = bounded_editors(e);
        assert_eq!(e.groups.len(), 1);
        assert_eq!(e.groups[0].tabs.len(), 1);
        assert_eq!(e.groups[0].pinned, 1);
        assert_eq!(e.groups[0].active, Some(0));
        assert_eq!(e.active_group, 0);
    }

    #[test]
    fn file_names_are_stable_per_root_set() {
        let dir = Path::new("/c");
        let a = file_for(dir, &[PathBuf::from("/w/a")]);
        assert_eq!(a, file_for(dir, &[PathBuf::from("/w/a")]));
        assert_ne!(a, file_for(dir, &[PathBuf::from("/w/b")]));
        assert_ne!(
            a,
            file_for(dir, &[PathBuf::from("/w/a"), PathBuf::from("/w/b")])
        );
    }
}
