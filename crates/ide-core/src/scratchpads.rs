//! Scratchpads (`sorite.scratchpad`, P4E-044): texts the person keeps beside
//! a project without adding them to it.
//!
//! A scratch is an ordinary file below `<config>/scratchpads`: of the open
//! folder (`folders/<name>-<hash>`) or for every folder (`everywhere`).
//! It opens, recovers, saves and compares as any other file does, and as a
//! file outside the open folders it has no language server, is in no search,
//! index or version control, and is never shared with a model. What is added
//! here is that it saves itself while it is written.
//!
//! A deleted scratch goes to `deleted/<seconds>-<n>/…` and can be brought
//! back for [`DELETED_FOR`]. Nothing is read before the window is shown, and
//! then by a job. The files stay when the extension goes off.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ide_contracts::Origin;
use serde::{Deserialize, Serialize};

use super::{DiskState, DocumentId, Ide, PendingJob, SaveError};
use crate::background::{Job, Outcome};
use crate::commands::{CommandContext, CommandDescriptor, CommandSource, MenuLocation};
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};

pub const EXTENSION: &str = "sorite.scratchpad";
pub const VIEW: &str = "sorite.scratchpad.list";
pub const SHOW: &str = "sorite.scratchpad.show";
pub const NEW: &str = "sorite.scratchpad.new";
pub const FROM_SELECTION: &str = "sorite.scratchpad.fromSelection";
const COMMAND_OWNER: &str = "sorite.scratchpad";

const EVERYWHERE: &str = "everywhere";
const FOLDERS: &str = "folders";
const DELETED: &str = "deleted";
/// Names the folder whose scratches are beside it.
const FOLDER_NOTE: &str = ".folder.toml";
const PINNED: &str = "pinned.toml";

/// A scratch is saved this long after the last change,
const PAUSE: Duration = Duration::from_secs(1);
/// and no later than this after the first one that is not saved.
const LONGEST: Duration = Duration::from_secs(5);
/// Scratches that are listed.
pub const MAX_LISTED: usize = 2_000;
/// Bytes read of one scratch to find it by what it says, and of all.
const MAX_READ: usize = 64 * 1024;
const MAX_READ_ALL: usize = 16 * 1024 * 1024;
/// How long a deleted scratch can be brought back.
pub const DELETED_FOR: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// Where a new scratch goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Keep {
    /// With the first open folder.
    #[default]
    Folder,
    Everywhere,
    /// Nowhere: a text without a file, gone when it is closed.
    Not,
}

/// Where a scratch is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Folder(PathBuf),
    Everywhere,
    /// Since then, in seconds since 1970.
    Deleted(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scratch {
    pub path: PathBuf,
    pub name: String,
    pub place: Place,
    pub pinned: bool,
    pub changed: SystemTime,
    pub bytes: u64,
    /// The beginning of its text, to find it by. Empty for other files.
    pub text: Arc<str>,
}

/// A kind of text a scratch can hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kind {
    pub name: String,
    /// Without the dot.
    pub extension: String,
}

/// What a job found.
#[derive(Debug, Default)]
pub(crate) struct Found {
    list: Vec<Scratch>,
    /// More than are listed, or folders that could not be read.
    problem: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Scratchpads {
    on: bool,
    /// The folder of all scratches, as the paths of documents name it.
    base: PathBuf,
    list: Vec<Scratch>,
    problem: Option<String>,
    generation: u64,
    /// The list is shown: changes are looked up.
    shown: bool,
    asked: Option<crate::background::JobId>,
    again: bool,
    /// The extension of the scratch made last.
    last: Option<String>,
    /// Unsaved scratches: the revision last seen, when it was, and when
    /// the first change was.
    typed: HashMap<DocumentId, (u64, Instant, Instant)>,
    /// The revision a save was tried for; one that failed waits for the
    /// next change.
    tried: HashMap<DocumentId, u64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct FolderNote {
    root: PathBuf,
}

/// Pinned scratches, relative to the folder of all.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Pinned {
    #[serde(default)]
    pinned: Vec<PathBuf>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Scratchpads".into(),
        icon: Some("edit".into()),
        default_dock: Dock::Bottom,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

fn commands() -> [CommandDescriptor; 3] {
    let command = |id: &str, title: &str, when: &[CommandContext]| {
        CommandDescriptor::frontend(COMMAND_OWNER, id, title, "Scratchpads", when)
    };
    let mut from = command(
        FROM_SELECTION,
        "New Scratch from Selection",
        &[CommandContext::Editor],
    );
    from.meta.menus.push(MenuLocation::EditorContext);
    [
        command(SHOW, "Show Scratchpads", &[]),
        command(NEW, "New Scratch…", &[]).with_default_shortcut("Ctrl+Alt+Shift+N"),
        from,
    ]
}

fn said(e: &io::Error) -> String {
    crate::fsio::describe(e)
}

/// Folders only the person may look into, where the system has such a mode.
fn private_folder(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

pub(super) fn new_private_file(path: &Path, text: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    io::Write::write_all(&mut file, text)?;
    file.sync_all()
}

/// A name that every system takes for a file.
fn file_name(name: &str) -> Result<&str, String> {
    let stem = name.split('.').next().unwrap_or_default().trim();
    let taken = ["con", "prn", "aux", "nul"];
    let numbered = |s: &str| {
        let s = s.to_ascii_lowercase();
        ["com", "lpt"].iter().any(|d| {
            let rest = s.strip_prefix(d);
            rest.is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        })
    };
    let odd = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    if name.trim().is_empty() {
        Err("A scratch needs a name.".into())
    } else if name.starts_with('.') || name.ends_with('.') || name.trim() != name {
        Err("A name does not start or end with a dot or a blank.".into())
    } else if name.contains(odd) {
        Err("A name has none of / \\ : * ? \" < > |.".into())
    } else if name.len() > 200 {
        Err("The name is too long.".into())
    } else if taken.contains(&stem.to_ascii_lowercase().as_str()) || numbered(stem) {
        Err(format!("Windows keeps the name {stem} for itself."))
    } else {
        Ok(name)
    }
}

/// `name`, or `name 2` and so on when there is one.
fn free_name(folder: &Path, name: &str) -> PathBuf {
    let path = Path::new(name);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let end = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()));
    let end = end.unwrap_or_default();
    let mut at = folder.join(name);
    let mut n = 2;
    while fs::symlink_metadata(&at).is_ok() {
        at = folder.join(format!("{stem} {n}{end}"));
        n += 1;
    }
    at
}

/// Move a file to a free name in `folder`, without writing over another.
fn move_to(from: &Path, folder: &Path, name: &str) -> io::Result<PathBuf> {
    for _ in 0..100 {
        let to = free_name(folder, name);
        match super::fileops::rename_no_replace(from, &to) {
            Ok(()) => return Ok(to),
            // Made by another window meanwhile.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs())
}

/// When a folder below `deleted` was made, from its name.
fn deleted_at(name: &OsStr) -> Option<u64> {
    name.to_str()?.split_once('-')?.0.parse().ok()
}

fn read_pinned(base: &Path) -> Pinned {
    let text = crate::breakpoints::read_small(&base.join(PINNED));
    let text = text.ok().flatten().unwrap_or_default();
    toml::from_str(&text).unwrap_or_default()
}

/// Work of a job: list the scratches below `base`, and remove for good what
/// was deleted longer ago than [`DELETED_FOR`].
pub(crate) fn look(base: &Path, now: u64) -> Found {
    let mut found = Found::default();
    let mut left = MAX_READ_ALL;
    let pinned: HashSet<PathBuf> = read_pinned(base).pinned.into_iter().collect();
    let mut places = vec![(base.join(EVERYWHERE), None, Some(Place::Everywhere))];
    let folders = |found: &mut Found, path: &Path| -> Vec<PathBuf> {
        let read = match fs::read_dir(path) {
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(e) => {
                found.problem = Some(format!("{}: {}.", path.display(), said(&e)));
                return Vec::new();
            }
        };
        let of = |e: fs::DirEntry| e.file_type().ok()?.is_dir().then(|| e.path());
        let mut all: Vec<_> = read.flatten().filter_map(of).take(MAX_LISTED).collect();
        all.sort();
        all
    };
    for folder in folders(&mut found, &base.join(FOLDERS)) {
        places.push((folder, None, None));
    }
    for gone in folders(&mut found, &base.join(DELETED)) {
        let Some(at) = gone.file_name().and_then(deleted_at) else {
            continue;
        };
        if now.saturating_sub(at) > DELETED_FOR.as_secs() {
            if let Err(e) = fs::remove_dir_all(&gone) {
                log::warn!("scratchpads: {}: {e}", gone.display());
            }
            continue;
        }
        places.push((gone.join(EVERYWHERE), Some(at), None));
        for folder in folders(&mut found, &gone.join(FOLDERS)) {
            places.push((folder, Some(at), None));
        }
    }
    for (folder, deleted, place) in places {
        let place = match (deleted, place) {
            (Some(at), _) => Place::Deleted(at),
            (None, Some(place)) => place,
            (None, None) => {
                let note = crate::breakpoints::read_small(&folder.join(FOLDER_NOTE));
                let note = note.ok().flatten().unwrap_or_default();
                // Without its note it is still listed, under its own name.
                let root = toml::from_str::<FolderNote>(&note).map(|n| n.root);
                Place::Folder(root.unwrap_or_else(|_| folder.clone()))
            }
        };
        let Ok(read) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let meta = entry.metadata().ok().filter(fs::Metadata::is_file);
            let Some(meta) = meta.filter(|_| !name.starts_with('.')) else {
                continue;
            };
            if found.list.len() == MAX_LISTED {
                found.problem = Some(format!("Only {MAX_LISTED} scratches are listed."));
                return found;
            }
            let path = entry.path();
            let text = crate::fsio::read_prefix(&path, MAX_READ.min(left))
                .ok()
                .map(|(bytes, _)| bytes)
                .filter(|bytes| !bytes.contains(&0))
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default();
            left = left.saturating_sub(text.len());
            let relative = path.strip_prefix(base).unwrap_or(&path);
            found.list.push(Scratch {
                pinned: pinned.contains(relative),
                name,
                place: place.clone(),
                changed: meta.modified().unwrap_or(UNIX_EPOCH),
                bytes: meta.len(),
                text: text.into(),
                path,
            });
        }
    }
    found
}

impl Ide {
    /// Register the view and the commands while the extension is on. What is
    /// open is saved when it goes, and stays open.
    pub(crate) fn scratchpads_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.scratchpads.on {
            return;
        }
        if want {
            for err in self.register_commands(commands()) {
                debug_assert!(false, "Scratchpad command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Scratchpads view: {err}");
            }
            self.scratchpads.on = true;
            self.scratchpads_find_base();
        } else {
            for (_, why) in self.settle_scratches() {
                self.notices.push(crate::Notice::Warning(why.to_string()));
            }
            self.unregister_first_party_presentation(VIEW);
            for command in commands() {
                let owner = CommandSource::Frontend(COMMAND_OWNER.into());
                self.unregister_command(&command.id, &owner);
            }
            let generation = self.scratchpads.generation + 1;
            self.scratchpads = Scratchpads {
                generation,
                ..Scratchpads::default()
            };
        }
    }

    /// Documents name their files by the path without links.
    fn scratchpads_find_base(&mut self) {
        let base = self.paths.scratchpads();
        let real = crate::workspace::canonicalize(&base).ok().or_else(|| {
            let above = crate::workspace::canonicalize(base.parent()?).ok()?;
            Some(above.join(base.file_name()?))
        });
        self.scratchpads.base = real.unwrap_or(base);
    }

    /// Whether a document is a scratch that saves itself.
    pub fn is_scratch(&self, doc: DocumentId) -> bool {
        let d = self.documents.get(&doc);
        d.is_some_and(|d| !d.untitled && self.is_scratch_path(&d.path))
    }

    /// Whether `path` is where scratches are kept, and not a deleted one.
    pub fn is_scratch_path(&self, path: &Path) -> bool {
        let s = &self.scratchpads;
        let below = path.strip_prefix(&s.base);
        s.on && below.is_ok_and(|p| !p.starts_with(DELETED))
    }

    /// The kinds of text to choose from: what was chosen last, plain text,
    /// and then what Sorite knows, by name.
    pub fn scratch_kinds(&self) -> Vec<Kind> {
        let of = |name: &str, extension: &str| Kind {
            name: name.to_owned(),
            extension: extension.to_owned(),
        };
        let mut all = vec![of("Plain Text", "txt"), of("HTTP Requests", "http")];
        for language in self.languages.iter() {
            if let Some(extension) = language.extensions.first()
                && !all.iter().any(|k| k.extension == *extension)
            {
                all.push(of(&language.name, extension));
            }
        }
        let last = self.scratchpads.last.as_deref();
        all.sort_by_key(|k| {
            let first = last != Some(&*k.extension);
            (first, k.extension != "txt", k.name.to_lowercase())
        });
        all
    }

    /// What is selected in a document, and the extension that gives a
    /// scratch its language.
    pub fn scratch_source(&self, doc: DocumentId) -> Option<(String, String)> {
        let d = self.documents.get(&doc)?;
        let range = d.selection.range();
        let text = d.text.slice_to_string(range);
        let extension = d.path.extension().map(|e| e.to_string_lossy().into_owned());
        let extension = extension.or_else(|| {
            let language = self.languages.get(&d.language)?;
            language.extensions.first().cloned()
        });
        (!text.is_empty()).then(|| (text, extension.unwrap_or_else(|| "txt".into())))
    }

    /// The folder scratches of the open folder are in. Made when missing.
    fn scratch_folder(&mut self, keep: Keep) -> Result<PathBuf, String> {
        let base = self.scratchpads.base.clone();
        let (folder, root) = match keep {
            Keep::Folder => {
                let root = self.roots().first().map(|r| r.root().to_path_buf());
                let root = root.ok_or("Open a folder first, or keep the scratch everywhere.")?;
                let name = root.file_name().map(OsStr::to_string_lossy);
                let name: String = name
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| c.is_alphanumeric() || "-_".contains(*c))
                    .take(40)
                    .collect();
                let hash = crate::fsio::content_hash(root.as_os_str().as_encoded_bytes());
                (
                    base.join(FOLDERS).join(format!("{name}-{hash:016x}")),
                    Some(root),
                )
            }
            _ => (base.join(EVERYWHERE), None),
        };
        let failed = |e: io::Error| format!("{}: {}.", folder.display(), said(&e));
        private_folder(&folder).map_err(failed)?;
        if let Some(root) = root {
            let note = folder.join(FOLDER_NOTE);
            if !note.exists() {
                let text = toml::to_string(&FolderNote { root }).map_err(|e| e.to_string())?;
                crate::fsio::replace_owned_file(&note, text.as_bytes()).map_err(failed)?;
            }
        }
        self.scratchpads_find_base();
        Ok(folder)
    }

    /// Make a scratch that says `text`, in the language of `.extension`.
    ///
    /// # Errors
    ///
    /// Without an open folder for [`Keep::Folder`], and when the file cannot
    /// be written.
    pub fn new_scratch(
        &mut self,
        keep: Keep,
        extension: &str,
        text: &str,
    ) -> Result<DocumentId, String> {
        if !self.scratchpads.on {
            return Err("Scratchpad is off.".into());
        }
        self.scratchpads.last = Some(extension.to_owned());
        if keep == Keep::Not {
            return Ok(self.new_untitled_as(text, extension));
        }
        let folder = self.scratch_folder(keep)?;
        for n in 1.. {
            let name = format!("Scratch {n}.{extension}");
            let path = folder.join(file_name(&name)?);
            match new_private_file(&path, text.as_bytes()) {
                Ok(()) => {
                    self.scratches_changed();
                    return self.open_file(&path).map_err(|e| e.to_string());
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("{}: {}.", path.display(), said(&e))),
            }
        }
        unreachable!("every number is taken")
    }

    /// The scratches as they were last looked up, in no order.
    pub fn scratches(&self) -> &[Scratch] {
        &self.scratchpads.list
    }

    /// Changes with every change of [`Ide::scratches`].
    pub fn scratches_generation(&self) -> u64 {
        self.scratchpads.generation
    }

    /// Why the list is not whole.
    pub fn scratches_problem(&self) -> Option<&str> {
        self.scratchpads.problem.as_deref()
    }

    /// The list is shown, or no longer: only then is it read and kept.
    pub fn show_scratches(&mut self, shown: bool) {
        if self.scratchpads.shown == shown {
            return;
        }
        self.scratchpads.shown = shown;
        if shown {
            self.look_for_scratches();
        } else {
            self.scratchpads.list = Vec::new();
            self.scratchpads.generation += 1;
        }
    }

    /// Look for scratches again, such as those of another window.
    pub fn look_for_scratches(&mut self) {
        if !self.scratchpads.on {
            return;
        }
        if self.scratchpads.asked.is_some() {
            self.scratchpads.again = true;
            return;
        }
        let base = self.scratchpads.base.clone();
        match self.background.submit(Job::Scratches(base, now())) {
            Ok(job) => {
                self.scratchpads.asked = Some(job);
                self.jobs.insert(job, PendingJob::Scratches);
            }
            Err(_) => self.scratchpads.again = true,
        }
    }

    fn scratches_changed(&mut self) {
        if self.scratchpads.shown {
            self.look_for_scratches();
        }
    }

    pub(super) fn finish_scratches(&mut self, job: crate::background::JobId, outcome: Outcome) {
        let s = &mut self.scratchpads;
        if s.asked != Some(job) {
            return;
        }
        s.asked = None;
        if !s.shown {
            return;
        }
        s.generation += 1;
        match outcome {
            Outcome::Scratches(found) => (s.list, s.problem) = (found.list, found.problem),
            _ => s.problem = Some("The scratches could not be listed.".into()),
        }
    }

    /// A scratch that is below the folder of all, and a file.
    fn scratch_at(&self, path: &Path) -> Result<PathBuf, String> {
        let base = &self.scratchpads.base;
        let plain = |c| matches!(c, std::path::Component::Normal(_));
        let inside = path.strip_prefix(base).is_ok_and(|p| {
            p.components().all(plain)
                && [EVERYWHERE, FOLDERS, DELETED]
                    .iter()
                    .any(|f| p.starts_with(f))
        });
        let file = fs::symlink_metadata(path).is_ok_and(|m| m.is_file());
        if self.scratchpads.on && inside && file {
            Ok(path.to_path_buf())
        } else {
            Err("The scratch is no longer there.".into())
        }
    }

    fn scratch_document(&self, path: &Path) -> Result<Option<DocumentId>, String> {
        let doc = self.documents.values().find(|d| d.path == path);
        match doc.map(|d| d.id) {
            Some(id) if self.is_saving(id) => Err("It is being saved. Try again.".into()),
            doc => Ok(doc),
        }
    }

    /// Give a scratch another name, and with another extension another
    /// language. A name without one keeps the old. Returns the new path.
    ///
    /// # Errors
    ///
    /// For a name that is taken or that a file cannot have.
    pub fn rename_scratch(&mut self, path: &Path, name: &str) -> Result<PathBuf, String> {
        let from = self.scratch_at(path)?;
        let doc = self.scratch_document(&from)?;
        let mut name = name.trim().to_owned();
        if Path::new(&name).extension().is_none()
            && let Some(end) = from.extension()
        {
            name = format!("{name}.{}", end.to_string_lossy());
        }
        let to = from.with_file_name(file_name(&name)?);
        if to == from {
            return Ok(from);
        }
        super::fileops::rename_no_replace(&from, &to).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => format!("There is a scratch named {name} already."),
            _ => format!("{}: {}.", from.display(), said(&e)),
        })?;
        self.repin(&from, Some(&to));
        self.bookmarks_moved(&from, &to);
        if let Some(doc) = doc {
            self.relocate_document(doc, to.clone());
        }
        self.scratches_changed();
        Ok(to)
    }

    /// Put a scratch among the deleted ones. One that is open is saved
    /// first, and then closed.
    ///
    /// # Errors
    ///
    /// When its text cannot be saved, or the file cannot be moved.
    pub fn delete_scratch(&mut self, path: &Path) -> Result<(), String> {
        let from = self.scratch_at(path)?;
        let base = self.scratchpads.base.clone();
        let below = from.strip_prefix(&base).unwrap_or(&from).to_path_buf();
        if below.starts_with(DELETED) {
            return Err("It is deleted already.".into());
        }
        if let Some(doc) = self.scratch_document(&from)? {
            self.settle_scratch(doc).map_err(|e| e.to_string())?;
            self.close_document(doc, false).map_err(|e| e.to_string())?;
        }
        let failed = |e: io::Error| format!("{}: {}.", from.display(), said(&e));
        let at = now();
        let gone = (0..)
            .map(|n| base.join(DELETED).join(format!("{at}-{n}")))
            .find(|p| fs::symlink_metadata(p).is_err())
            .expect("some number is free");
        let folder = gone.join(below.parent().unwrap_or(Path::new(EVERYWHERE)));
        private_folder(&folder).map_err(failed)?;
        let name = from.file_name().unwrap_or_default().to_string_lossy();
        move_to(&from, &folder, &name).map_err(failed)?;
        self.repin(&from, None);
        self.scratches_changed();
        Ok(())
    }

    /// Put a deleted scratch back where it was. Returns its path, with a
    /// number when its name was taken meanwhile.
    ///
    /// # Errors
    ///
    /// When it is gone or cannot be moved.
    pub fn restore_scratch(&mut self, path: &Path) -> Result<PathBuf, String> {
        let (from, gone, below) = self.deleted_scratch(path)?;
        let base = self.scratchpads.base.clone();
        let folder = base.join(below.parent().unwrap_or(Path::new(EVERYWHERE)));
        let failed = |e: io::Error| format!("{}: {}.", from.display(), said(&e));
        private_folder(&folder).map_err(failed)?;
        let name = from.file_name().unwrap_or_default().to_string_lossy();
        let to = move_to(&from, &folder, &name).map_err(failed)?;
        remove_empty(&gone, &from);
        self.scratches_changed();
        Ok(to)
    }

    /// Remove a deleted scratch for good.
    ///
    /// # Errors
    ///
    /// When it is gone or cannot be removed.
    pub fn forget_scratch(&mut self, path: &Path) -> Result<(), String> {
        let (from, gone, _) = self.deleted_scratch(path)?;
        fs::remove_file(&from).map_err(|e| format!("{}: {}.", from.display(), said(&e)))?;
        remove_empty(&gone, &from);
        self.scratches_changed();
        Ok(())
    }

    /// A deleted scratch: its file, the folder made when it was deleted, and
    /// where it was below the folder of all.
    fn deleted_scratch(&self, path: &Path) -> Result<(PathBuf, PathBuf, PathBuf), String> {
        let from = self.scratch_at(path)?;
        let all = self.scratchpads.base.join(DELETED);
        let below = from.strip_prefix(&all).ok().and_then(|p| {
            let gone = all.join(p.components().next()?);
            Some((gone.clone(), from.strip_prefix(&gone).ok()?.to_path_buf()))
        });
        let (gone, below) = below.ok_or("It is not deleted.")?;
        Ok((from, gone, below))
    }

    /// Keep a scratch at the top, or no longer.
    ///
    /// # Errors
    ///
    /// When that cannot be written down.
    pub fn pin_scratch(&mut self, path: &Path, pinned: bool) -> Result<(), String> {
        let path = self.scratch_at(path)?;
        let base = &self.scratchpads.base;
        let below = path.strip_prefix(base).unwrap_or(&path).to_path_buf();
        let mut all = read_pinned(base);
        all.pinned.retain(|p| *p != below);
        if pinned {
            all.pinned.push(below);
        }
        write_pinned(base, &all)?;
        self.scratches_changed();
        Ok(())
    }

    /// A scratch was renamed or deleted: its pin follows, or goes.
    fn repin(&self, from: &Path, to: Option<&Path>) {
        let base = &self.scratchpads.base;
        let below = |p: &Path| p.strip_prefix(base).unwrap_or(p).to_path_buf();
        let mut all = read_pinned(base);
        let Some(at) = all.pinned.iter().position(|p| *p == below(from)) else {
            return;
        };
        match to {
            Some(to) => all.pinned[at] = below(to),
            None => {
                all.pinned.remove(at);
            }
        }
        if let Err(e) = write_pinned(base, &all) {
            log::warn!("scratchpads: {e}");
        }
    }

    /// Save a scratch now if it has changes that are not saved.
    ///
    /// # Errors
    ///
    /// Like [`Ide::save`].
    pub fn settle_scratch(&mut self, doc: DocumentId) -> Result<(), SaveError> {
        let dirty = self.documents.get(&doc).is_some_and(|d| d.is_dirty());
        if dirty && self.is_scratch(doc) {
            return self.save_as_it_is(doc);
        }
        Ok(())
    }

    /// Save every scratch now, such as before Sorite closes. Returns those
    /// that could not be: they stay unsaved.
    pub fn settle_scratches(&mut self) -> Vec<(DocumentId, SaveError)> {
        let all: Vec<_> = self.documents.keys().copied().collect();
        all.into_iter()
            .filter_map(|doc| Some((doc, self.settle_scratch(doc).err()?)))
            .collect()
    }

    /// Save scratches that were not written in for a moment.
    pub(crate) fn scratchpads_tick(&mut self, now: Instant) {
        if !self.scratchpads.on {
            return;
        }
        if self.scratchpads.again && self.scratchpads.asked.is_none() {
            self.scratchpads.again = false;
            self.scratches_changed();
        }
        let mut typed = std::mem::take(&mut self.scratchpads.typed);
        typed.retain(|doc, _| self.documents.get(doc).is_some_and(|d| d.is_dirty()));
        let known = &self.documents;
        let tried = &mut self.scratchpads.tried;
        tried.retain(|doc, _| known.contains_key(doc));
        let mut due = Vec::new();
        for (id, d) in &self.documents {
            // A file changed by someone else is the person's to settle.
            if !d.is_dirty() || d.disk_state != DiskState::InSync || !self.is_scratch(*id) {
                continue;
            }
            let revision = d.revision().0;
            let at = typed.entry(*id).or_insert((revision, now, now));
            if at.0 != revision {
                (at.0, at.1) = (revision, now);
            }
            if self.scratchpads.tried.get(id) != Some(&revision)
                && (now >= at.1 + PAUSE || now >= at.2 + LONGEST)
                && !self.is_saving(*id)
            {
                due.push((*id, revision));
            }
        }
        self.scratchpads.typed = typed;
        for (id, revision) in due {
            if self.save_as_it_is_async(id).is_ok() {
                self.scratchpads.tried.insert(id, revision);
                // What is written from now on waits anew.
                self.scratchpads.typed.remove(&id);
            }
        }
    }

    /// When the next scratch is to be saved.
    pub(super) fn scratchpads_deadline(&self) -> Option<Instant> {
        let s = &self.scratchpads;
        let waiting = s
            .typed
            .iter()
            .filter(|(id, at)| s.tried.get(id) != Some(&at.0));
        waiting
            .map(|(_, at)| (at.1 + PAUSE).min(at.2 + LONGEST))
            .min()
    }
}

fn write_pinned(base: &Path, all: &Pinned) -> Result<(), String> {
    let path = base.join(PINNED);
    let text = toml::to_string(all).map_err(|e| e.to_string())?;
    crate::fsio::replace_owned_file(&path, text.as_bytes())
        .map_err(|e| format!("{}: {}.", path.display(), said(&e)))
}

/// Remove the folders a deleted scratch was in, as far as they are empty.
fn remove_empty(gone: &Path, file: &Path) {
    for folder in file.ancestors().skip(1) {
        if !folder.starts_with(gone) || fs::remove_dir(folder).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_that_every_system_takes() {
        for good in ["Scratch 1.sql", "Grüße.txt", "a.b.json", "console.log"] {
            assert_eq!(file_name(good), Ok(good));
        }
        for bad in [
            "", " ", "a/b", "a\\b", "..", ".hidden", "a.", "a ", "nul.txt", "COM1", "a:b", "a\nb",
        ] {
            assert!(file_name(bad).is_err(), "{bad:?}");
        }
    }
}
