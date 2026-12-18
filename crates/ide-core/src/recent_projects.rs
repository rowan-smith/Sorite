//! Recent projects (Phase 3 035).
//!
//! Folders and saved workspace files opened before, with a name, an
//! optional label, pin, the languages seen, when each was last opened and
//! the editor tabs to restore. Kept in `<config>/recent-projects.toml`,
//! owner-only.
//!
//! - **Identity.** An entry is keyed by its canonical path (symbolic
//!   links resolved; letter case folded on Windows and macOS, whose usual
//!   file systems ignore it), so one folder reached two ways is one entry.
//! - **Never more than history.** Removing, clearing or relocating an
//!   entry changes only this list; no project file is touched. Listing
//!   checks only whether each path still exists: nothing is scanned,
//!   indexed, run or shared.
//! - **Several windows.** Every change re-reads the file under a short
//!   lock, applies itself, and writes the result atomically, so two
//!   windows' changes are merged rather than one overwriting the other.
//!   A holder releases only its own lock and checks it again before
//!   writing, so a stale-lock takeover never makes it lose a change.
//! - **Validated migration.** The file carries a version. The old
//!   `recent` list of `workbench.toml` is imported once; a file from a
//!   newer Sorite is read but never rewritten; a damaged file is set aside
//!   (renamed) and the list starts again, with a notice.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::Ide;
use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};

/// Entries kept; the oldest unpinned ones go first.
pub const MAX_RECENT: usize = 50;
/// Longest label, in characters.
pub const MAX_LABEL: usize = 64;
/// Languages remembered per entry.
pub const MAX_LANGUAGES: usize = 16;
/// Editor tabs remembered per entry.
pub const MAX_TABS: usize = 64;
/// The file is never read past this.
pub const MAX_FILE_BYTES: usize = 512 * 1024;
/// The format this build writes.
pub const FILE_VERSION: u32 = 1;
/// How long a writer waits for another window's lock before giving up.
const LOCK_WAIT: Duration = Duration::from_secs(2);
/// A lock older than this was left by a window that died.
const STALE_LOCK: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecentKind {
    Folder,
    /// A saved multi-root workspace file.
    Workspace,
}

/// One entry as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentEntry {
    /// The canonical key (see the module docs).
    pub id: String,
    pub kind: RecentKind,
    /// The path as last opened.
    pub path: PathBuf,
    /// The folder or file name.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Language ids seen in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// Seconds since the Unix epoch.
    pub opened: u64,
    /// Editor tabs to restore (files inside it), in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tab: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Available,
    /// Nothing is at the path (moved, deleted, an unmounted drive).
    Missing,
    /// Something is there, but not what was opened (a file where a folder
    /// was), or it cannot be read.
    Unusable,
}

/// An entry as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentProject {
    pub entry: RecentEntry,
    pub availability: Availability,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct RecentFile {
    version: u32,
    #[serde(default)]
    entries: Vec<RecentEntry>,
}

/// The canonical key of `path`.
pub fn project_id(path: &Path) -> String {
    let resolved = dunce_canonical(path);
    let text = resolved.to_string_lossy().into_owned();
    let text = text.trim_end_matches(['/', '\\']).to_owned();
    if cfg!(any(windows, target_os = "macos")) {
        text.to_lowercase()
    } else {
        text
    }
}

fn dunce_canonical(path: &Path) -> PathBuf {
    crate::workspace::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn availability(entry: &RecentEntry) -> Availability {
    match std::fs::metadata(&entry.path) {
        Ok(meta) => match entry.kind {
            RecentKind::Folder if meta.is_dir() => Availability::Available,
            RecentKind::Workspace if meta.is_file() => Availability::Available,
            _ => Availability::Unusable,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Availability::Missing,
        Err(_) => Availability::Unusable,
    }
}

/// Pinned first, then most recently opened.
fn order(entries: &mut [RecentEntry]) {
    entries.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.opened.cmp(&a.opened)));
}

/// Keep at most [`MAX_RECENT`], dropping the oldest unpinned ones.
fn bound(entries: &mut Vec<RecentEntry>) {
    order(entries);
    while entries.len() > MAX_RECENT {
        match entries.iter().rposition(|e| !e.pinned) {
            Some(i) => {
                entries.remove(i);
            }
            None => {
                entries.truncate(MAX_RECENT);
            }
        }
    }
}

/// Entries that make sense: absolute paths, bounded fields, one per id.
fn validated(entries: Vec<RecentEntry>) -> Vec<RecentEntry> {
    let mut out: Vec<RecentEntry> = Vec::new();
    for mut e in entries {
        if !e.path.is_absolute() || e.name.is_empty() {
            continue;
        }
        e.id = project_id(&e.path);
        e.label = e
            .label
            .map(|l| {
                l.chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_LABEL)
                    .collect()
            })
            .filter(|l: &String| !l.trim().is_empty());
        e.languages.truncate(MAX_LANGUAGES);
        e.tabs.retain(|t| t.is_absolute());
        e.tabs.truncate(MAX_TABS);
        match out.iter_mut().find(|o| o.id == e.id) {
            // Aliases of one project: keep the newest, and a pin or
            // label either had.
            Some(o) => {
                if e.opened > o.opened {
                    let pinned = o.pinned || e.pinned;
                    let label = e.label.take().or_else(|| o.label.take());
                    *o = e;
                    o.pinned = pinned;
                    o.label = label;
                } else {
                    o.pinned |= e.pinned;
                    if o.label.is_none() {
                        o.label = e.label;
                    }
                }
            }
            None => out.push(e),
        }
    }
    bound(&mut out);
    out
}

/// What reading the file gave.
struct Loaded {
    entries: Vec<RecentEntry>,
    /// Written by a newer Sorite: never rewritten.
    read_only: bool,
    problem: Option<String>,
}

/// The store on disk.
pub(crate) struct RecentStore {
    path: PathBuf,
    /// `workbench.toml`, whose old `recent` list is imported once.
    legacy: PathBuf,
}

/// Held while a window changes the file. The lock file holds this
/// holder's token, so a holder can tell whether the lock is still its own.
struct Lock {
    path: PathBuf,
    token: String,
}

impl Lock {
    /// The lock file still holds this holder's token.
    fn held(&self) -> bool {
        std::fs::read_to_string(&self.path).is_ok_and(|t| t == self.token)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // Never remove a lock another window holds now.
        if self.held() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// A token no other holder (in this or another process) has.
fn lock_token() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "{} {nanos} {}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

/// Remove a lock left by a window that died, without ever removing a
/// fresh one: the stale lock is moved aside under a name only this caller
/// uses, and checked there. If another window's fresh lock was moved by
/// mistake (it replaced the stale one in between), it is put back with a
/// hard link, which never replaces a file. `true` when the caller may try
/// to lock again at once.
fn take_over_stale(path: &Path, token: &str) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        // Gone in the meantime: try again.
        return true;
    };
    let stale = meta
        .modified()
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age > STALE_LOCK);
    if !stale {
        return false;
    }
    let Ok(seen) = std::fs::read_to_string(path) else {
        return true;
    };
    let aside = path.with_extension(format!(
        "lock-stale-{}",
        token.replace(|c: char| !c.is_ascii_alphanumeric(), "-")
    ));
    if std::fs::rename(path, &aside).is_err() {
        return true;
    }
    let moved = std::fs::read_to_string(&aside).ok();
    let moved_age = std::fs::metadata(&aside)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok());
    let still_stale =
        moved.as_deref() == Some(seen.as_str()) && moved_age.is_some_and(|age| age > STALE_LOCK);
    if !still_stale && std::fs::hard_link(&aside, path).is_err() && !path.exists() {
        // No hard links on this file system: put it back by renaming.
        let _ = std::fs::rename(&aside, path);
    }
    let _ = std::fs::remove_file(&aside);
    true
}

impl RecentStore {
    fn lock(&self) -> Result<Lock, String> {
        let path = self.path.with_extension("lock");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let token = lock_token();
        let start = Instant::now();
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut file) => {
                    use std::io::Write;
                    let lock = Lock { path, token };
                    file.write_all(lock.token.as_bytes())
                        .map_err(|e| format!("could not lock the recent projects: {e}"))?;
                    return Ok(lock);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if take_over_stale(&path, &token) {
                        continue;
                    }
                    if start.elapsed() > LOCK_WAIT {
                        return Err(
                            "another Sorite window is changing the recent projects; try again"
                                .into(),
                        );
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => return Err(format!("could not lock the recent projects: {e}")),
            }
        }
    }

    fn load(&self) -> Loaded {
        let bytes = match crate::fsio::read_bounded(&self.path, MAX_FILE_BYTES) {
            Ok((bytes, _)) => bytes,
            Err(crate::fsio::ReadError::NotFound) => {
                return Loaded {
                    entries: self.legacy_entries(),
                    read_only: false,
                    problem: None,
                };
            }
            Err(e) => {
                return Loaded {
                    entries: Vec::new(),
                    read_only: true,
                    problem: Some(format!("the recent projects could not be read ({e})")),
                };
            }
        };
        let parsed = std::str::from_utf8(&bytes)
            .map_err(|_| "it is not UTF-8 text".to_owned())
            .and_then(|t| toml::from_str::<RecentFile>(t).map_err(|e| e.message().to_owned()));
        match parsed {
            Ok(file) if file.version > FILE_VERSION => Loaded {
                entries: validated(file.entries),
                read_only: true,
                problem: Some(format!(
                    "the recent projects were saved by a newer Sorite (format {}); they are shown but not changed",
                    file.version
                )),
            },
            Ok(file) => Loaded {
                entries: validated(file.entries),
                read_only: false,
                problem: None,
            },
            Err(why) => {
                // Keep the damaged file for the person; start again.
                let aside = self.path.with_extension("toml.damaged");
                let _ = std::fs::rename(&self.path, &aside);
                Loaded {
                    entries: Vec::new(),
                    read_only: false,
                    problem: Some(format!(
                        "the recent projects file was damaged and was set aside as {} ({why})",
                        aside.display()
                    )),
                }
            }
        }
    }

    /// The folders of the old `workbench.toml` list, oldest last.
    fn legacy_entries(&self) -> Vec<RecentEntry> {
        let state = crate::config::WorkbenchState::load(&self.legacy);
        let now = now_secs();
        let entries = state
            .recent
            .iter()
            .enumerate()
            .map(|(i, path)| new_entry(path, now.saturating_sub(i as u64 + 1)))
            .collect();
        validated(entries)
    }

    fn save(&self, entries: &[RecentEntry]) -> Result<(), String> {
        let file = RecentFile {
            version: FILE_VERSION,
            entries: entries.to_vec(),
        };
        let text = toml::to_string_pretty(&file).map_err(|e| e.to_string())?;
        crate::fsio::replace_owned_file(&self.path, text.as_bytes())
            .map_err(|e| format!("could not save the recent projects: {e}"))
    }

    /// Re-read, change and write under the lock; the result is the list
    /// as written.
    fn change(
        &self,
        apply: impl FnOnce(&mut Vec<RecentEntry>) -> Result<(), String>,
    ) -> Result<Vec<RecentEntry>, String> {
        let lock = self.lock()?;
        let loaded = self.load();
        if loaded.read_only {
            return Err(loaded
                .problem
                .unwrap_or_else(|| "the recent projects cannot be changed".into()));
        }
        let mut entries = loaded.entries;
        apply(&mut entries)?;
        let entries = validated(entries);
        // A holder paused past the stale age may have been taken over:
        // then it writes nothing, so the other window's change stands.
        if !lock.held() {
            return Err("another Sorite window took over the recent projects; try again".into());
        }
        self.save(&entries)?;
        Ok(entries)
    }
}

fn new_entry(path: &Path, opened: u64) -> RecentEntry {
    let kind = if path.is_file() {
        RecentKind::Workspace
    } else {
        RecentKind::Folder
    };
    RecentEntry {
        id: project_id(path),
        kind,
        path: path.to_path_buf(),
        name: path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
        label: None,
        pinned: false,
        languages: Vec::new(),
        opened,
        tabs: Vec::new(),
        active_tab: None,
    }
}

/// The subsystem: the list as last read or written, and any problem.
pub(crate) struct RecentProjectsState {
    store: RecentStore,
    entries: Vec<RecentEntry>,
    problem: Option<String>,
    /// File-manager openers still running ([`Ide::reveal_in_os`]).
    openers: Vec<ide_process::ProcessHandle>,
    supervisor: ide_process::Supervisor,
}

/// File-manager openers that may run at once.
const MAX_OPENERS: usize = 4;

impl RecentProjectsState {
    pub(crate) fn new(config: &crate::config::ConfigPaths) -> Self {
        let store = RecentStore {
            path: config.recent_projects(),
            legacy: config.workbench_state(),
        };
        let loaded = store.load();
        Self {
            store,
            entries: loaded.entries,
            problem: loaded.problem,
            openers: Vec::new(),
            supervisor: ide_process::Supervisor::new(),
        }
    }
}

impl Subsystem for RecentProjectsState {
    fn poll(&mut self, _cx: &mut Cx<'_>) {}
}

/// The program and arguments that show `path` in the system file manager.
fn reveal_command(path: &Path) -> Result<(PathBuf, Vec<std::ffi::OsString>), String> {
    #[cfg(target_os = "macos")]
    {
        Ok((
            PathBuf::from("/usr/bin/open"),
            vec!["-R".into(), path.as_os_str().to_owned()],
        ))
    }
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let mut select = std::ffi::OsString::from("/select,");
        select.push(path.as_os_str());
        Ok((PathBuf::from(root).join("explorer.exe"), vec![select]))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        // Desktop utilities, not toolchains: only their system locations
        // are used, never a folder from PATH.
        let find = |name: &str| {
            ["/usr/bin", "/bin", "/usr/local/bin"]
                .iter()
                .map(|d| Path::new(d).join(name))
                .find(|p| p.is_file())
        };
        // The file manager interface selects the item; the file manager
        // starts by bus activation, not as our child.
        if let Some(send) = find("dbus-send") {
            use std::os::unix::ffi::OsStrExt as _;
            let mut uri = String::from("file://");
            for &b in path.as_os_str().as_bytes() {
                if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
                    uri.push(char::from(b));
                } else {
                    uri.push_str(&format!("%{b:02X}"));
                }
            }
            return Ok((
                send,
                vec![
                    "--session".into(),
                    "--dest=org.freedesktop.FileManager1".into(),
                    "--type=method_call".into(),
                    "/org/freedesktop/FileManager1".into(),
                    "org.freedesktop.FileManager1.ShowItems".into(),
                    format!("array:string:{uri}").into(),
                    "string:".into(),
                ],
            ));
        }
        let open = find("xdg-open")
            .ok_or("no file manager opener (dbus-send or xdg-open) is installed")?;
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        Ok((open, vec![folder.as_os_str().to_owned()]))
    }
}

impl Ide {
    /// Show a file or folder in the system file manager (macOS Finder,
    /// Windows Explorer, the desktop's file manager on Linux). The opener
    /// runs supervised, without a shell or console window, with a short
    /// deadline; nothing in the item is opened or run.
    pub fn reveal_in_os(&mut self, path: &Path) -> Result<(), String> {
        let path =
            crate::workspace::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let state = &mut self.recent;
        state.openers.retain(|h| !h.is_finished());
        if state.openers.len() >= MAX_OPENERS {
            return Err("the file manager is not answering; try again shortly".into());
        }
        let (program, args) = reveal_command(&path)?;
        let cwd = path.parent().unwrap_or(&path).to_path_buf();
        let mut spec = ide_process::ProcessSpec::new(
            program,
            cwd,
            ide_process::Owner {
                workspace: PathBuf::new(),
                provider: "recent:reveal".into(),
                operation: 0,
            },
        );
        spec.args = args;
        // What a desktop opener needs to reach the session (some of these
        // names look like secrets to the minimal policy, so they are set
        // explicitly; none carries one).
        for name in [
            "DBUS_SESSION_BUS_ADDRESS",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XDG_RUNTIME_DIR",
            "XDG_CURRENT_DESKTOP",
            "XDG_DATA_DIRS",
            "XDG_CONFIG_DIRS",
        ] {
            if let Some(value) = std::env::var_os(name) {
                spec.env.push((name.into(), value));
            }
        }
        spec.deadline = Some(Duration::from_secs(10));
        let handle = state
            .supervisor
            .spawn(spec, None)
            .map_err(|e| format!("could not open the file manager: {e}"))?;
        state.openers.push(handle);
        Ok(())
    }

    fn recent_change(
        &mut self,
        apply: impl FnOnce(&mut Vec<RecentEntry>) -> Result<(), String>,
    ) -> Result<(), String> {
        let result = self.recent.store.change(apply);
        match result {
            Ok(entries) => {
                self.recent.entries = entries;
                self.recent.problem = None;
                self.mark(Invalidation::RecentProjects);
                Ok(())
            }
            Err(e) => {
                if self.recent.problem.as_deref() != Some(e.as_str()) {
                    self.recent.problem = Some(e.clone());
                    self.mark(Invalidation::RecentProjects);
                }
                Err(e)
            }
        }
    }

    /// Recent projects: pinned first, then most recently opened, each with
    /// whether its path is still there (one metadata read each; nothing
    /// is scanned).
    pub fn recent_projects(&self) -> Vec<RecentProject> {
        self.recent
            .entries
            .iter()
            .map(|e| RecentProject {
                availability: availability(e),
                entry: e.clone(),
            })
            .collect()
    }

    /// Recent projects whose name, label or path contains `query` (any
    /// letter case).
    pub fn search_recent_projects(&self, query: &str) -> Vec<RecentProject> {
        let q = query.to_lowercase();
        self.recent_projects()
            .into_iter()
            .filter(|p| {
                q.is_empty()
                    || p.entry.name.to_lowercase().contains(&q)
                    || p.entry
                        .label
                        .as_deref()
                        .is_some_and(|l| l.to_lowercase().contains(&q))
                    || p.entry.path.to_string_lossy().to_lowercase().contains(&q)
            })
            .collect()
    }

    /// Why the list could not be read or changed, if it could not.
    pub fn recent_projects_problem(&self) -> Option<&str> {
        self.recent.problem.as_deref()
    }

    /// Re-read the list (another window changed it).
    pub fn reload_recent_projects(&mut self) {
        let loaded = self.recent.store.load();
        if loaded.entries != self.recent.entries || loaded.problem != self.recent.problem {
            self.recent.entries = loaded.entries;
            self.recent.problem = loaded.problem;
            self.mark(Invalidation::RecentProjects);
        }
    }

    /// Put `path` first (it was just opened), keeping its pin, label and
    /// tabs. Called when a folder or workspace file opens.
    pub fn remember_recent_project(&mut self, path: &Path) -> Result<(), String> {
        let id = project_id(path);
        let path = path.to_path_buf();
        self.recent_change(move |entries| {
            // Strictly newer than every entry, even within one second.
            let newest = entries.iter().map(|e| e.opened).max().unwrap_or(0);
            let now = now_secs().max(newest + 1);
            match entries.iter_mut().find(|e| e.id == id) {
                Some(e) => {
                    e.opened = now;
                    e.path = path;
                }
                None => entries.push(new_entry(&path, now)),
            }
            Ok(())
        })
    }

    /// Record the languages seen in the open project.
    pub fn set_recent_project_languages(
        &mut self,
        id: &str,
        mut languages: Vec<String>,
    ) -> Result<(), String> {
        languages.sort();
        languages.dedup();
        languages.truncate(MAX_LANGUAGES);
        let id = id.to_owned();
        self.recent_change(move |entries| {
            let e = entries
                .iter_mut()
                .find(|e| e.id == id)
                .ok_or("no such recent project")?;
            e.languages = languages;
            Ok(())
        })
    }

    pub fn pin_recent_project(&mut self, id: &str, pinned: bool) -> Result<(), String> {
        let id = id.to_owned();
        self.recent_change(move |entries| {
            entries
                .iter_mut()
                .find(|e| e.id == id)
                .ok_or("no such recent project")?
                .pinned = pinned;
            Ok(())
        })
    }

    /// Set or clear (`None` or blank) an entry's label.
    pub fn label_recent_project(&mut self, id: &str, label: Option<&str>) -> Result<(), String> {
        let id = id.to_owned();
        let label = label
            .map(|l| {
                l.chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_LABEL)
                    .collect::<String>()
            })
            .filter(|l| !l.trim().is_empty());
        self.recent_change(move |entries| {
            entries
                .iter_mut()
                .find(|e| e.id == id)
                .ok_or("no such recent project")?
                .label = label;
            Ok(())
        })
    }

    /// Forget one entry. The project itself is not touched.
    pub fn remove_recent_project(&mut self, id: &str) -> Result<(), String> {
        let id = id.to_owned();
        self.recent_change(move |entries| {
            let before = entries.len();
            entries.retain(|e| e.id != id);
            if entries.len() == before {
                return Err("no such recent project".into());
            }
            Ok(())
        })
    }

    /// Forget every unpinned entry. No project is touched.
    pub fn clear_recent_projects(&mut self) -> Result<(), String> {
        self.recent_change(|entries| {
            entries.retain(|e| e.pinned);
            Ok(())
        })
    }

    /// Point a missing entry at where the project is now. The new path
    /// must exist and be the same kind; if it is already listed, the two
    /// entries become one (pin and label kept).
    pub fn relocate_recent_project(&mut self, id: &str, to: &Path) -> Result<(), String> {
        let meta = std::fs::metadata(to).map_err(|e| format!("{}: {e}", to.display()))?;
        let id = id.to_owned();
        let to = to.to_path_buf();
        self.recent_change(move |entries| {
            let e = entries
                .iter_mut()
                .find(|e| e.id == id)
                .ok_or("no such recent project")?;
            let fits = match e.kind {
                RecentKind::Folder => meta.is_dir(),
                RecentKind::Workspace => meta.is_file(),
            };
            if !fits {
                return Err(format!(
                    "{} is not a {}",
                    to.display(),
                    match e.kind {
                        RecentKind::Folder => "folder",
                        RecentKind::Workspace => "workspace file",
                    }
                ));
            }
            // Tabs inside the old place move with it.
            let old = e.path.clone();
            e.tabs = e
                .tabs
                .iter()
                .filter_map(|t| t.strip_prefix(&old).ok().map(|rel| to.join(rel)))
                .collect();
            e.active_tab = e
                .active_tab
                .as_ref()
                .and_then(|t| t.strip_prefix(&old).ok().map(|rel| to.join(rel)));
            e.name = to.file_name().map_or_else(
                || to.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            e.path = to;
            // `validated` merges it with an existing entry for the place.
            Ok(())
        })
    }

    /// Remember the editor tabs of the open project, to restore them when
    /// it is reopened with `startup.mode = "restoreSession"`. Only files
    /// inside it; never terminals, tasks, debug sessions or agents.
    pub fn remember_recent_tabs(
        &mut self,
        id: &str,
        tabs: &[PathBuf],
        active: Option<&Path>,
    ) -> Result<(), String> {
        let id = id.to_owned();
        let tabs = tabs.to_vec();
        let active = active.map(Path::to_path_buf);
        self.recent_change(move |entries| {
            let e = entries
                .iter_mut()
                .find(|e| e.id == id)
                .ok_or("no such recent project")?;
            let base = match e.kind {
                RecentKind::Folder => e.path.clone(),
                RecentKind::Workspace => e.path.parent().map(Path::to_path_buf).unwrap_or_default(),
            };
            let inside = |p: &PathBuf| p.is_absolute() && p.starts_with(&base);
            e.tabs = tabs.into_iter().filter(inside).take(MAX_TABS).collect();
            e.active_tab = active.filter(|a| e.tabs.contains(a));
            Ok(())
        })
    }
}

/// What opens when Sorite starts without a folder named on the command
/// line (`startup.mode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartupMode {
    /// The welcome page.
    #[default]
    Welcome,
    /// The most recently opened project.
    ReopenLast,
    /// The most recently opened project and its editor tabs.
    RestoreSession,
}

/// `[startup]` settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StartupSettings {
    pub mode: StartupMode,
    /// Show the splash while starting (038); read before the session by
    /// [`crate::startup::splash_decision`].
    pub splash: bool,
}

impl Default for StartupSettings {
    fn default() -> Self {
        Self {
            mode: StartupMode::default(),
            splash: true,
        }
    }
}

/// What a frontend opens at startup. Only places and editor tabs:
/// running tasks, debug sessions, terminals and agents are never
/// restored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupPlan {
    /// Show the welcome page; `note` says why a project was not reopened.
    Welcome { note: Option<String> },
    /// Open `path` (a folder, or a workspace file when `kind` says so),
    /// then the files in `tabs`, focusing `active`.
    Open {
        path: PathBuf,
        kind: RecentKind,
        tabs: Vec<PathBuf>,
        active: Option<PathBuf>,
    },
}

impl Ide {
    /// What to open at startup. A folder or workspace file named on the
    /// command line (`explicit`) always wins; otherwise `startup.mode`
    /// decides. A last project that is gone falls back to the welcome
    /// page with a note; restored tabs are only files that still exist.
    pub fn startup_plan(&self, explicit: Option<&Path>) -> StartupPlan {
        if let Some(path) = explicit {
            let kind = if path.is_file() {
                RecentKind::Workspace
            } else {
                RecentKind::Folder
            };
            return StartupPlan::Open {
                path: path.to_path_buf(),
                kind,
                tabs: Vec::new(),
                active: None,
            };
        }
        let mode = self.settings.startup.mode;
        if mode == StartupMode::Welcome {
            return StartupPlan::Welcome { note: None };
        }
        let Some(last) = self.recent.entries.iter().max_by_key(|e| e.opened) else {
            return StartupPlan::Welcome { note: None };
        };
        if availability(last) != Availability::Available {
            return StartupPlan::Welcome {
                note: Some(format!(
                    "{} was not reopened: {} is no longer there",
                    last.name,
                    last.path.display()
                )),
            };
        }
        let (tabs, active) = if mode == StartupMode::RestoreSession {
            let tabs: Vec<PathBuf> = last.tabs.iter().filter(|t| t.is_file()).cloned().collect();
            let active = last.active_tab.clone().filter(|a| tabs.contains(a));
            (tabs, active)
        } else {
            (Vec::new(), None)
        };
        StartupPlan::Open {
            path: last.path.clone(),
            kind: last.kind,
            tabs,
            active,
        }
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;

    fn store(dir: &Path) -> RecentStore {
        RecentStore {
            path: dir.join("recent-projects.toml"),
            legacy: dir.join("workbench.toml"),
        }
    }

    fn age(path: &Path, secs: u64) {
        let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(secs))
            .unwrap();
    }

    #[test]
    fn a_fresh_lock_is_never_taken_over_and_a_stale_one_is() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join("recent-projects.lock");
        std::fs::write(&lock, "other").unwrap();
        assert!(!take_over_stale(&lock, "me 1"));
        assert_eq!(std::fs::read_to_string(&lock).unwrap(), "other");
        age(&lock, 60);
        assert!(take_over_stale(&lock, "me 1"));
        assert!(!lock.exists());
        // Nothing is left aside.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_holder_that_lost_its_lock_writes_nothing_and_leaves_the_new_lock() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let mine = store.lock().unwrap();
        assert!(mine.held());
        // Paused past the stale age, then another window took over.
        age(&mine.path, 60);
        let lock_path = mine.path.clone();
        assert!(take_over_stale(&lock_path, "other 2"));
        std::fs::write(&lock_path, "other 2").unwrap();
        assert!(!mine.held());
        drop(mine);
        assert_eq!(std::fs::read_to_string(&lock_path).unwrap(), "other 2");

        // A change made while another window holds the lock fails
        // politely and writes nothing.
        let err = store
            .change(|entries| {
                entries.push(new_entry(dir.path(), 1));
                Ok(())
            })
            .unwrap_err();
        assert!(err.contains("another Sorite window"), "{err}");
        assert!(!store.path.exists());
        std::fs::remove_file(&lock_path).unwrap();
        store
            .change(|entries| {
                entries.push(new_entry(dir.path(), 1));
                Ok(())
            })
            .unwrap();
        assert!(store.path.exists());
        assert!(!lock_path.exists(), "released");
    }
}
