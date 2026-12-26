//! Agent definitions, skills and instructions of the open folders
//! (P4-035A, ADR 0115): found, read and explained, never run.
//!
//! The catalogue exists only while something looks at it
//! ([`Ide::open_guidance`]); closing it, switching AI off or closing the
//! folders stops the worker and frees everything. One worker thread walks
//! the folders through [`WorkspaceFs`] (no links, bounded, cancellable) and
//! reads only the first [`formats::MAX_METADATA_BYTES`] of each file; a
//! whole file is read when it is previewed.
//!
//! What a file says is data. Its declared tools, model, permissions, hooks
//! and servers are listed and change nothing. A file reaches a model only
//! after the person chose the text they previewed: the choice holds the
//! digest of that text, the host refuses the file once it differs
//! ([`ide_ai::host::ContextRequest::Guidance`]), and each request still
//! passes sharing, exclusion and budget checks and shows the file in its
//! preview.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use ide_ai::context::ignored_reason;
use ide_ai::host::{ContextItem, ContextRequest, HostError};

use crate::config::GuidanceChoice;
use crate::exclusions::{Consumer, Exclusions};
use crate::invalidations::Invalidation;
use crate::workspace_fs::{
    AccessError, EntryKind, RelPath, Visit, WalkBudget, WalkStop, WorkspaceFs,
};

use super::Ide;

mod for_runs;
mod formats;

pub use for_runs::{RUN_FILES_AVAILABLE, ReviewedFile, RunReview};

pub use formats::{
    Field, FieldUse, Finding, FindingLevel, GuidanceFormat, GuidanceKind, MAX_METADATA_BYTES,
};

/// Most files listed of one folder, and of all together.
pub const MAX_PER_FOLDER: usize = 512;
pub const MAX_ENTRIES: usize = 2_048;
/// Largest file that can be previewed or chosen.
pub const MAX_BODY_BYTES: usize = 128 * 1024;
/// Most bytes of text the catalogue keeps, and most read in one scan.
const MAX_KEPT_BYTES: usize = 8 * 1024 * 1024;
const MAX_READ_BYTES: usize = 32 * 1024 * 1024;
/// Most files chosen for one workspace, and most workspaces with choices.
pub const MAX_CHOSEN: usize = 32;
const MAX_CHOICE_WORKSPACES: usize = 256;
/// Most personal folders looked in.
pub const MAX_USER_FOLDERS: usize = 8;
/// Most folders watched for changes while the catalogue is open.
const MAX_WATCHED: usize = 512;
/// Bounds of the walk of one folder.
const WALK: WalkBudget = WalkBudget {
    max_entries: 200_000,
    max_depth: 32,
    max_dir_entries: 4_096,
};
/// Longest one scan may take.
const SCAN_TIME: Duration = Duration::from_secs(20);

/// Numbers scans over all openings.
static SCANS: AtomicU64 = AtomicU64::new(1);

/// Where a file was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuidanceOrigin {
    /// An open folder, by its path.
    Project(PathBuf),
    /// A personal folder named in `[ai.guidance] user_folders`.
    Personal(PathBuf),
}

impl GuidanceOrigin {
    pub fn folder(&self) -> &Path {
        match self {
            Self::Project(p) | Self::Personal(p) => p,
        }
    }
}

/// Whether a file is what it claims to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Validity {
    Valid,
    /// Usable, with something missing or out of format.
    Incomplete,
    Invalid,
}

impl Validity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Valid => "Valid",
            Self::Incomplete => "Incomplete",
            Self::Invalid => "Invalid",
        }
    }
}

/// How a skill an agent definition names was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillLink {
    /// The id of the one skill with that name.
    Found(String),
    Missing,
    /// Several skills have the name; none is preferred.
    Ambiguous(usize),
}

/// One file of the catalogue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuidanceEntry {
    /// Stable while the file stays where it is.
    pub id: String,
    pub format: GuidanceFormat,
    pub origin: GuidanceOrigin,
    pub path: PathBuf,
    /// The path inside its folder, with `/`.
    pub relative: String,
    /// The folder it applies to, inside its folder; empty for all of it.
    pub scope: String,
    /// The declared name, else the folder's or file's own.
    pub name: String,
    pub description: String,
    pub fields: Vec<Field>,
    /// Tools the file names, as written. Nothing is granted by them.
    pub tools: Vec<String>,
    pub skills: Vec<(String, SkillLink)>,
    /// The model the file asks for; Sorite does not switch to it.
    pub model: Option<String>,
    pub findings: Vec<Finding>,
}

impl GuidanceEntry {
    pub fn kind(&self) -> GuidanceKind {
        self.format.kind()
    }

    pub fn validity(&self) -> Validity {
        match self.findings.iter().map(|f| f.level).max() {
            Some(FindingLevel::Error) => Validity::Invalid,
            Some(FindingLevel::Warning) => Validity::Incomplete,
            _ => Validity::Valid,
        }
    }

    /// Bytes of text it keeps.
    fn kept(&self) -> usize {
        let fields: usize = self
            .fields
            .iter()
            .map(|f| f.name.len() + f.value.len())
            .sum();
        let findings: usize = self.findings.iter().map(|f| f.text.len()).sum();
        let tools: usize = self.tools.iter().map(String::len).sum();
        size_of::<Self>()
            + self.id.len()
            + self.path.as_os_str().len()
            + self.relative.len()
            + self.description.len()
            + fields
            + findings
            + tools
    }
}

/// What the last scan found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuidanceCatalogue {
    /// Which scan it is from: a later one has a higher number.
    pub scan: u64,
    /// By kind, then folder, then path.
    pub entries: Vec<GuidanceEntry>,
    /// Folders not read completely, and why.
    pub notices: Vec<String>,
    /// The digest of each chosen file as it is on disk (`None` when it
    /// cannot be read).
    chosen: BTreeMap<PathBuf, Option<String>>,
    /// The folders these files are in, for the file watcher: it watches
    /// folders someone looks at, not trees.
    folders: BTreeSet<PathBuf>,
}

impl GuidanceCatalogue {
    pub fn get(&self, id: &str) -> Option<&GuidanceEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// The instructions that apply to `path`, from the widest folder to
    /// the nearest. Where they disagree, the nearest is the one Sorite
    /// recommends following; other clients have their own rules.
    pub fn instructions_for(&self, path: &Path) -> Vec<&GuidanceEntry> {
        let mut found: Vec<(usize, &GuidanceEntry)> = self
            .entries
            .iter()
            .filter(|e| e.kind() == GuidanceKind::Instructions)
            .filter_map(|e| {
                let GuidanceOrigin::Project(root) = &e.origin else {
                    return None;
                };
                let scope = root.join(&e.scope);
                path.starts_with(&scope)
                    .then(|| (scope.components().count(), e))
            })
            .collect();
        found.sort_by_key(|(depth, e)| (*depth, e.format));
        found.into_iter().map(|(_, e)| e).collect()
    }
}

/// The text of one file, as the person reviews it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuidancePreview {
    pub id: String,
    pub text: Arc<str>,
    /// SHA-256 of `text`: what a choice is tied to.
    pub digest: String,
    /// What another client would act on in it, and Sorite does not.
    pub findings: Vec<Finding>,
    /// The text is an open document's, with its unsaved edits.
    pub from_editor: bool,
}

/// Whether a chosen file can still be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChoiceState {
    /// The text is the one that was reviewed.
    Current,
    /// It changed; it is left out until it is reviewed again.
    Changed,
    /// It cannot be read or shared, and why.
    Unavailable(String),
}

/// What the manager shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuidanceView {
    /// Nothing asked for the catalogue.
    Closed,
    /// The first scan is running.
    Reading,
    Ready {
        catalogue: Arc<GuidanceCatalogue>,
        /// A newer scan is running.
        updating: bool,
    },
}

type Scanned = (u64, GuidanceCatalogue);
type Previewed = (String, Result<GuidancePreview, String>);

/// The open catalogue; dropping it stops its worker.
#[derive(Debug, Default)]
pub(crate) struct Guidance {
    catalogue: Option<Arc<GuidanceCatalogue>>,
    stale: bool,
    generation: u64,
    scan: Option<Receiver<Scanned>>,
    cancel: Arc<AtomicBool>,
    preview: Option<Result<GuidancePreview, (String, String)>>,
    preview_job: Option<(String, Receiver<Previewed>)>,
}

impl Drop for Guidance {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// SHA-256 of `text`, in hexadecimal. A byte order mark and the kind of
/// line ending do not count: the editor and a checkout may change them
/// without changing a word.
pub(crate) fn digest(text: &str) -> String {
    use std::fmt::Write as _;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = text.replace("\r\n", "\n");
    crate::icon_packs::sha256(text.as_bytes()).iter().fold(
        String::with_capacity(64),
        |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        },
    )
}

/// The person's own guidance folders, as the settings spell them and as
/// they really are. Nothing in them leaves this computer.
#[derive(Debug, Clone, Default)]
pub(crate) struct PersonalFolders(Vec<PathBuf>);

impl PersonalFolders {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether `path`, as spelled, is in one of them. A caller that may
    /// have come through a link asks for the real path too.
    pub(crate) fn hold(&self, path: &Path) -> bool {
        self.0.iter().any(|folder| path.starts_with(folder))
    }
}

impl Ide {
    /// Start showing the catalogue: the first scan starts now. Refused
    /// while AI is off, whose extension owns this.
    pub fn open_guidance(&mut self) -> Result<(), String> {
        if !self.ai_enabled() {
            return Err("AI is turned off".into());
        }
        if self.guidance.is_none() {
            self.guidance = Some(Box::default());
            self.start_guidance_scan();
        }
        Ok(())
    }

    /// Nothing shows the catalogue any more: stop reading and forget it.
    /// Choices are settings and stay.
    pub fn close_guidance(&mut self) {
        if self.guidance.take().is_some() {
            self.mark(Invalidation::Ai);
        }
    }

    pub fn guidance(&self) -> GuidanceView {
        match self.guidance.as_deref() {
            None => GuidanceView::Closed,
            Some(g) => match &g.catalogue {
                None => GuidanceView::Reading,
                Some(c) => GuidanceView::Ready {
                    catalogue: Arc::clone(c),
                    updating: g.scan.is_some() || g.stale,
                },
            },
        }
    }

    /// Read the folders again (personal folders are not watched).
    pub fn refresh_guidance(&mut self) {
        if let Some(g) = self.guidance.as_deref_mut() {
            g.stale = true;
            self.guidance_tick();
        }
    }

    fn start_guidance_scan(&mut self) {
        let projects: Vec<PathBuf> = self.roots.iter().map(|r| r.root().to_path_buf()).collect();
        let settings = self.settings.ai.as_ref().map(|ai| &ai.guidance);
        let personal: Vec<PathBuf> = settings
            .map(|g| {
                g.user_folders
                    .iter()
                    .take(MAX_USER_FOLDERS)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let chosen: Vec<PathBuf> = self
            .guidance_choices()
            .into_iter()
            .map(|c| c.path)
            .collect();
        let exclusions = self.exclusions.clone();
        let waker = Arc::clone(&self.waker);
        let Some(g) = self.guidance.as_deref_mut() else {
            return;
        };
        g.stale = false;
        // Never the number of an earlier opening's scan.
        g.generation = SCANS.fetch_add(1, Ordering::Relaxed);
        g.cancel.store(true, Ordering::Relaxed);
        g.cancel = Arc::new(AtomicBool::new(false));
        let (generation, cancel) = (g.generation, Arc::clone(&g.cancel));
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("guidance".into())
            .spawn(move || {
                let mut found = scan(&projects, &personal, &chosen, &exclusions, &cancel);
                found.scan = generation;
                if !cancel.load(Ordering::Relaxed) {
                    let _ = tx.send((generation, found));
                    waker();
                }
            });
        match spawned {
            Ok(_) => g.scan = Some(rx),
            Err(e) => {
                g.scan = None;
                g.catalogue = Some(Arc::new(GuidanceCatalogue {
                    notices: vec![format!("the folders could not be read: {e}")],
                    ..GuidanceCatalogue::default()
                }));
            }
        }
        self.mark(Invalidation::Ai);
    }

    /// Take finished work and start a scan that changes asked for. Nothing
    /// happens while the catalogue is closed.
    pub(crate) fn guidance_tick(&mut self) {
        let Some(g) = self.guidance.as_deref_mut() else {
            return;
        };
        let mut changed = false;
        if let Some(rx) = &g.scan {
            match rx.try_recv() {
                Ok((generation, found)) => {
                    g.scan = None;
                    if generation == g.generation {
                        g.catalogue = Some(Arc::new(found));
                        changed = true;
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    // The worker panicked: say so instead of waiting.
                    g.scan = None;
                    g.catalogue.get_or_insert_with(|| {
                        Arc::new(GuidanceCatalogue {
                            notices: vec![
                                "reading the folders failed; refresh to try again".into(),
                            ],
                            ..GuidanceCatalogue::default()
                        })
                    });
                    changed = true;
                }
            }
        }
        if let Some((id, rx)) = &g.preview_job {
            let done = match rx.try_recv() {
                Ok((id, result)) => Some(result.map_err(|e| (id, e))),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err((id.clone(), "reading the file failed".into())))
                }
            };
            if let Some(done) = done {
                g.preview = Some(done);
                g.preview_job = None;
                changed = true;
            }
        }
        // One scan at a time: changes during it are read by the next.
        let start = g.stale && g.scan.is_none();
        if changed {
            self.mark(Invalidation::Ai);
        }
        if start {
            self.start_guidance_scan();
        }
    }

    pub(crate) fn guidance_paths_changed(&mut self, changed: &[PathBuf], rescan: bool) {
        if let Some(g) = self.guidance.as_deref_mut()
            && (rescan || changed.iter().any(|p| formats::may_be_guidance(p)))
        {
            g.stale = true;
        }
    }

    /// The folders to watch while the catalogue is open; none otherwise.
    pub(crate) fn guidance_watch_folders(&self) -> impl Iterator<Item = &PathBuf> {
        self.guidance
            .as_deref()
            .and_then(|g| g.catalogue.as_deref())
            .into_iter()
            .flat_map(|c| &c.folders)
    }

    /// Which scan's folders those are: cheap to compare on every turn.
    pub(crate) fn guidance_scan_shown(&self) -> Option<u64> {
        let catalogue = self.guidance.as_deref()?.catalogue.as_deref()?;
        Some(catalogue.scan)
    }

    /// The watcher now covers `added`: one of the catalogue's folders may
    /// have changed between the scan and that, so it is read once more.
    pub(crate) fn guidance_watched(&mut self, added: &BTreeSet<PathBuf>) {
        let ours = self.guidance_watch_folders().any(|f| added.contains(f));
        if ours && let Some(g) = self.guidance.as_deref_mut() {
            g.stale = true;
        }
    }

    /// Another set of folders: what was found belongs to the old one.
    pub(crate) fn guidance_roots_changed(&mut self) {
        self.forget_mcp_files();
        if self.guidance.is_some() {
            self.guidance = Some(Box::default());
            self.start_guidance_scan();
        }
    }

    /// Read `id`'s whole text for review, on a worker; an open document's
    /// text is taken as edited. The answer is [`Ide::guidance_preview`].
    pub fn request_guidance_preview(&mut self, id: &str) -> Result<(), String> {
        let entry = self
            .guidance_entry(id)
            .ok_or("the file is no longer listed")?;
        let (folder, path, format) = (
            entry.origin.folder().to_path_buf(),
            entry.path.clone(),
            entry.format,
        );
        let id = id.to_owned();
        let open = self
            .editor_documents()
            .find(|d| d.path == path)
            .map(|d| (d.text.len_bytes() <= MAX_BODY_BYTES).then(|| d.text.text()));
        if let Some(text) = open {
            let done = text
                .map(|t| preview_of(&id, format, t, true))
                .ok_or((id, too_large()));
            if let Some(g) = self.guidance.as_deref_mut() {
                g.preview = Some(done);
                g.preview_job = None;
            }
            self.mark(Invalidation::Ai);
            return Ok(());
        }
        let waker = Arc::clone(&self.waker);
        let Some(g) = self.guidance.as_deref_mut() else {
            return Err("the manager is closed".into());
        };
        let cancel = Arc::clone(&g.cancel);
        let (tx, rx) = std::sync::mpsc::channel();
        let wanted = id.clone();
        std::thread::Builder::new()
            .name("guidance-preview".into())
            .spawn(move || {
                let read = read_whole(&folder, &path, &|| cancel.load(Ordering::Relaxed))
                    .map(|text| preview_of(&id, format, text, false));
                let _ = tx.send((id, read));
                waker();
            })
            .map_err(|e| format!("the file cannot be read now: {e}"))?;
        g.preview_job = Some((wanted, rx));
        Ok(())
    }

    /// The last preview asked for: its text, or the file's id and why it
    /// cannot be shown.
    pub fn guidance_preview(&self) -> Option<&Result<GuidancePreview, (String, String)>> {
        self.guidance.as_deref()?.preview.as_ref()
    }

    pub fn guidance_entry(&self, id: &str) -> Option<&GuidanceEntry> {
        self.guidance.as_deref()?.catalogue.as_ref()?.get(id)
    }

    /// The files chosen for this workspace's conversations.
    pub fn guidance_choices(&self) -> Vec<GuidanceChoice> {
        let key = self.extension_workspace_key();
        self.settings
            .ai
            .as_ref()
            .and_then(|ai| ai.guidance.chosen.get(&key))
            .map(|c| c.iter().take(MAX_CHOSEN).cloned().collect())
            .unwrap_or_default()
    }

    /// Whether a chosen file can be used now, from the last scan and the
    /// open documents (nothing is read here); `None` before the first scan.
    pub fn guidance_choice_state(&self, choice: &GuidanceChoice) -> Option<ChoiceState> {
        if let Err(e) = self.share_path(&choice.path) {
            return Some(ChoiceState::Unavailable(e.to_string()));
        }
        let current = match self.editor_documents().find(|d| d.path == choice.path) {
            Some(d) if d.text.len_bytes() <= MAX_BODY_BYTES => Some(digest(&d.text.text())),
            Some(_) => None,
            None => self
                .guidance
                .as_deref()?
                .catalogue
                .as_ref()?
                .chosen
                .get(&choice.path)?
                .clone(),
        };
        Some(match current {
            Some(d) if d == choice.digest => ChoiceState::Current,
            Some(_) => ChoiceState::Changed,
            None => ChoiceState::Unavailable("the file cannot be read".into()),
        })
    }

    /// Check that `id`, with the text the person reviewed (`reviewed`, its
    /// preview's digest), can go into a request: the request to attach.
    pub fn guidance_request(&self, id: &str, reviewed: &str) -> Result<ContextRequest, String> {
        let entry = self
            .guidance_entry(id)
            .ok_or("the file is no longer listed")?;
        if matches!(entry.origin, GuidanceOrigin::Personal(_)) {
            return Err(
                "files of personal folders are only shown: requests take files of the open folders"
                    .into(),
            );
        }
        let request = ContextRequest::Guidance {
            path: entry.path.clone(),
            digest: reviewed.to_owned(),
        };
        self.guidance_source(&request).map_err(|e| e.to_string())?;
        Ok(request)
    }

    /// Use `id` in every conversation of this workspace, as reviewed.
    pub fn choose_guidance(&mut self, id: &str, reviewed: &str) -> Result<(), String> {
        let ContextRequest::Guidance { path, digest } = self.guidance_request(id, reviewed)? else {
            return Err("not a guidance file".into());
        };
        let key = self.extension_workspace_key();
        let Some(ai) = self.settings.ai.as_mut() else {
            return Err("AI is not set up".into());
        };
        let map = &mut ai.guidance.chosen;
        if !map.contains_key(&key) && map.len() >= MAX_CHOICE_WORKSPACES {
            return Err(format!(
                "files are chosen in at most {MAX_CHOICE_WORKSPACES} workspaces; clear one in the settings first"
            ));
        }
        let list = map.entry(key).or_default();
        list.retain(|c| c.path != path);
        if list.len() >= MAX_CHOSEN {
            return Err(format!("at most {MAX_CHOSEN} files can be chosen"));
        }
        list.push(GuidanceChoice {
            path: path.clone(),
            digest: digest.clone(),
        });
        self.guidance_settings_changed();
        if let Some(c) = self
            .guidance
            .as_deref_mut()
            .and_then(|g| g.catalogue.as_mut())
        {
            Arc::make_mut(c).chosen.insert(path, Some(digest));
        }
        self.mark(Invalidation::Ai);
        Ok(())
    }

    fn guidance_settings_changed(&mut self) {
        self.persist_settings();
        self.mark(Invalidation::Settings {
            keys: vec!["ai".into()],
        });
    }

    /// Stop using a chosen file.
    pub fn drop_guidance_choice(&mut self, path: &Path) {
        let key = self.extension_workspace_key();
        let Some(ai) = self.settings.ai.as_mut() else {
            return;
        };
        let Some(list) = ai.guidance.chosen.get_mut(&key) else {
            return;
        };
        let before = list.len();
        list.retain(|c| c.path != path);
        if list.len() == before {
            return;
        }
        if list.is_empty() {
            ai.guidance.chosen.remove(&key);
        }
        self.guidance_settings_changed();
        self.mark(Invalidation::Ai);
    }

    /// Look in a personal folder too, because the person picked it.
    pub fn add_guidance_folder(&mut self, folder: &Path) -> Result<(), String> {
        let folder = crate::workspace::canonicalize(folder)
            .map_err(|e| format!("the folder cannot be read: {e}"))?;
        if !folder.is_dir() {
            return Err("that is not a folder".into());
        }
        let Some(ai) = self.settings.ai.as_mut() else {
            return Err("AI is not set up".into());
        };
        let folders = &mut ai.guidance.user_folders;
        if folders.contains(&folder) {
            return Ok(());
        }
        if folders.len() >= MAX_USER_FOLDERS {
            return Err(format!(
                "at most {MAX_USER_FOLDERS} personal folders are read"
            ));
        }
        folders.push(folder);
        self.guidance_settings_changed();
        self.refresh_guidance();
        Ok(())
    }

    pub fn remove_guidance_folder(&mut self, folder: &Path) {
        if let Some(ai) = self.settings.ai.as_mut() {
            ai.guidance.user_folders.retain(|f| f != folder);
        }
        self.guidance_settings_changed();
        self.refresh_guidance();
    }

    pub fn guidance_folders(&self) -> &[PathBuf] {
        self.settings
            .ai
            .as_ref()
            .map_or(&[], |ai| ai.guidance.user_folders.as_slice())
    }

    /// The personal folders, for work that leaves the owner thread.
    pub(crate) fn personal_folders(&self) -> PersonalFolders {
        let mut all = self.guidance_folders().to_vec();
        let real: Vec<PathBuf> = all
            .iter()
            .filter_map(|folder| crate::workspace::canonicalize(folder).ok())
            .collect();
        all.extend(real);
        PersonalFolders(all)
    }

    /// Refuse a path in one of the personal folders, however either is
    /// spelled: a folder in the settings can lead here through a link.
    pub(crate) fn not_personal(&self, path: &Path) -> Result<(), HostError> {
        let folders = self.personal_folders();
        if folders.is_empty() {
            return Ok(());
        }
        if folders.hold(path)
            || crate::workspace::canonicalize(path).is_ok_and(|real| folders.hold(&real))
        {
            return Err(HostError::Unavailable(
                "a file of a personal folder stays on this computer".into(),
            ));
        }
        Ok(())
    }

    /// Context source `sorite.context.guidance`: a file the person chose,
    /// only while its text is the one they reviewed.
    pub(crate) fn guidance_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::Guidance {
            path,
            digest: reviewed,
        } = request
        else {
            return Err(HostError::Unavailable("not a guidance request".into()));
        };
        let relative = self
            .relative_in_root(path)
            .ok_or_else(|| HostError::Unavailable("outside the workspace".into()))?;
        let parts: Vec<&str> = relative.split('/').collect();
        if formats::recognise(&parts).is_none() {
            return Err(HostError::Unavailable("not a guidance file".into()));
        }
        self.not_personal(path)?;
        let mut item = self.file_context(path)?;
        if item.text.len() > MAX_BODY_BYTES {
            return Err(HostError::Unavailable(too_large()));
        }
        if digest(&item.text) != *reviewed {
            return Err(HostError::Unavailable(
                "it changed since you reviewed it; review it again in Agents & Skills".into(),
            ));
        }
        item.language = "markdown".into();
        Ok(item)
    }
}

fn too_large() -> String {
    format!("larger than {} KiB", MAX_BODY_BYTES / 1024)
}

fn preview_of(
    id: &str,
    format: GuidanceFormat,
    text: String,
    from_editor: bool,
) -> GuidancePreview {
    GuidancePreview {
        id: id.to_owned(),
        digest: digest(&text),
        findings: formats::read_body(format, &text),
        text: text.into(),
        from_editor,
    }
}

fn read_whole(folder: &Path, path: &Path, cancel: &dyn Fn() -> bool) -> Result<String, String> {
    let read = || {
        let files = WorkspaceFs::open(folder)?;
        let rel = files.relative(path)?;
        files.read(&rel, MAX_BODY_BYTES, cancel)
    };
    let bytes = read().map_err(|e| match e {
        AccessError::TooLarge { .. } => too_large(),
        other => other.to_string(),
    })?;
    String::from_utf8(bytes).map_err(|_| "not UTF-8 text".to_owned())
}

/// One scan's shared counters.
struct Scan<'a> {
    exclusions: &'a Exclusions,
    cancel: &'a AtomicBool,
    deadline: Instant,
    read: usize,
    kept: usize,
    out: GuidanceCatalogue,
}

impl Scan<'_> {
    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed) || Instant::now() >= self.deadline
    }
}

/// Walk every folder and read each file's beginning.
fn scan(
    projects: &[PathBuf],
    personal: &[PathBuf],
    chosen: &[PathBuf],
    exclusions: &Exclusions,
    cancel: &AtomicBool,
) -> GuidanceCatalogue {
    let mut scan = Scan {
        exclusions,
        cancel,
        deadline: Instant::now() + SCAN_TIME,
        read: 0,
        kept: 0,
        out: GuidanceCatalogue::default(),
    };
    for root in projects {
        // A folder open inside another is listed once, as itself.
        let inner: Vec<&PathBuf> = projects
            .iter()
            .filter(|p| *p != root && p.starts_with(root))
            .collect();
        let starts = [RelPath::default()];
        scan_folder(
            &mut scan,
            GuidanceOrigin::Project(root.clone()),
            &starts,
            &inner,
        );
    }
    for folder in personal {
        scan_personal(&mut scan, folder);
    }
    for path in chosen {
        let folder = projects
            .iter()
            .filter(|p| path.starts_with(p))
            .max_by_key(|p| p.components().count());
        let now = folder
            .and_then(|f| read_whole(f, path, &|| cancel.load(Ordering::Relaxed)).ok())
            .map(|text| digest(&text));
        scan.out.chosen.insert(path.clone(), now);
    }
    relate(&mut scan.out.entries);
    scan.out
}

/// A personal folder: only `AGENTS.md`, `CLAUDE.md`, `skills/*/SKILL.md`
/// and `agents/**/*.md` in it. Nothing else there is looked at.
fn scan_personal(scan: &mut Scan<'_>, folder: &Path) {
    let origin = GuidanceOrigin::Personal(folder.to_path_buf());
    let files = match WorkspaceFs::open(folder) {
        Ok(f) => f,
        Err(e) => {
            scan.out
                .notices
                .push(format!("{} was not read: {e}", folder.display()));
            return;
        }
    };
    let starts: Vec<RelPath> = ["AGENTS.md", "CLAUDE.md", "skills", "agents"]
        .iter()
        .filter_map(|p| files.relative(Path::new(p)).ok())
        .collect();
    scan_folder(scan, origin, &starts, &[]);
}

/// The format and scope of `rel` in a folder of this origin.
fn recognise_in(origin: &GuidanceOrigin, rel: &str) -> Option<(GuidanceFormat, usize)> {
    let parts: Vec<&str> = rel.split('/').collect();
    match origin {
        GuidanceOrigin::Project(_) => formats::recognise(&parts),
        // `~/.claude/skills/x` is `.claude/skills/x` seen from outside.
        GuidanceOrigin::Personal(folder) => {
            let claude = folder.file_name().is_some_and(|n| n == ".claude");
            let format = match parts.as_slice() {
                ["AGENTS.md"] => GuidanceFormat::AgentsMd,
                ["CLAUDE.md"] => GuidanceFormat::ClaudeMd,
                ["skills", _, "SKILL.md"] if claude => GuidanceFormat::ClaudeSkill,
                ["skills", _, "SKILL.md"] => GuidanceFormat::RepositorySkill,
                ["agents", .., name] if name.ends_with(".md") => GuidanceFormat::ClaudeAgent,
                _ => return None,
            };
            Some((format, 0))
        }
    }
}

fn scan_folder(
    scan: &mut Scan<'_>,
    origin: GuidanceOrigin,
    starts: &[RelPath],
    inner_roots: &[&PathBuf],
) {
    let folder = origin.folder().to_path_buf();
    let project = matches!(origin, GuidanceOrigin::Project(_));
    let files = match WorkspaceFs::open(&folder) {
        Ok(f) => f,
        Err(e) => {
            scan.out
                .notices
                .push(format!("{} was not read: {e}", folder.display()));
            return;
        }
    };
    let mut found: Vec<(RelPath, GuidanceFormat, usize)> = Vec::new();
    let mut stop = None;
    let mut full = false;
    // Taken out while the walk borrows the scan.
    let mut folders = std::mem::take(&mut scan.out.folders);
    for start in starts {
        if !start.is_root() && files.check_file(start) == Ok(true) {
            if let Some((format, scope)) = recognise_in(&origin, &start.display()) {
                found.push((start.clone(), format, scope));
            }
            continue;
        }
        let exclusions = scan.exclusions;
        let folders = &mut folders;
        let walked = files.walk(start, &WALK, &|| scan.stopped(), &mut |rel, kind| {
            let shown = rel.display();
            if kind == EntryKind::Dir {
                if project {
                    let path = files.join(rel);
                    // `ignored_reason` judges the folders above a file.
                    let skip = ignored_reason(&format!("{shown}/x")).is_some()
                        || inner_roots.iter().any(|r| **r == path)
                        || !exclusions.visits(Consumer::Scan, &path, true);
                    if skip {
                        return Visit::Skip;
                    }
                    let parts: Vec<&str> = shown.split('/').collect();
                    if formats::holds_guidance(&parts) && folders.len() < MAX_WATCHED {
                        folders.insert(path);
                    }
                }
                return Visit::Continue;
            }
            let Some((format, scope)) = recognise_in(&origin, &shown) else {
                return Visit::Continue;
            };
            if project && !exclusions.visits(Consumer::Scan, &files.join(rel), false) {
                return Visit::Continue;
            }
            if found.len() == MAX_PER_FOLDER {
                full = true;
                return Visit::Stop;
            }
            if project
                && folders.len() < MAX_WATCHED
                && let Some(parent) = files.join(rel).parent()
            {
                folders.insert(parent.to_path_buf());
            }
            found.push((rel.clone(), format, scope));
            Visit::Continue
        });
        match walked {
            // A personal folder need not have every one of them.
            Err(AccessError::NotFound) if !project => {}
            Err(e) => scan
                .out
                .notices
                .push(format!("{} was not read: {e}", folder.display())),
            Ok(reason) => stop = stop.or(reason),
        }
    }
    scan.out.folders = folders;
    if scan.cancel.load(Ordering::Relaxed) {
        return;
    }
    let why = match stop {
        _ if full => Some(format!("it has more than {MAX_PER_FOLDER} of these files")),
        None | Some(WalkStop::Visitor) => None,
        Some(WalkStop::Cancelled) => Some(format!(
            "reading it took longer than {} seconds",
            SCAN_TIME.as_secs()
        )),
        Some(WalkStop::Entries) => Some(format!("it has more than {} entries", WALK.max_entries)),
        Some(WalkStop::Depth) => Some(format!(
            "folders deeper than {} levels are left out",
            WALK.max_depth
        )),
        Some(WalkStop::DirEntries) => Some(format!(
            "a folder has more than {} entries",
            WALK.max_dir_entries
        )),
    };
    if let Some(why) = why {
        scan.out.notices.push(format!(
            "{} is not listed completely: {why}",
            folder.display()
        ));
    }
    for (rel, format, scope) in found {
        if scan.stopped() {
            break;
        }
        if scan.out.entries.len() >= MAX_ENTRIES
            || scan.kept >= MAX_KEPT_BYTES
            || scan.read >= MAX_READ_BYTES
        {
            scan.out.notices.push(format!(
                "only the first {} files are listed",
                scan.out.entries.len()
            ));
            break;
        }
        let entry = read_entry(&files, &origin, &rel, format, scope, scan);
        scan.kept += entry.kept();
        scan.out.entries.push(entry);
    }
}

fn read_entry(
    files: &WorkspaceFs,
    origin: &GuidanceOrigin,
    rel: &RelPath,
    format: GuidanceFormat,
    scope: usize,
    scan: &mut Scan<'_>,
) -> GuidanceEntry {
    let relative = rel.display();
    let parts: Vec<&str> = relative.split('/').collect();
    let own_name = match format.kind() {
        GuidanceKind::Skill => parts[parts.len() - 2].to_owned(),
        GuidanceKind::Agent => parts[parts.len() - 1].trim_end_matches(".md").to_owned(),
        GuidanceKind::Instructions => parts[parts.len() - 1].to_owned(),
    };
    let cancel = scan.cancel;
    let head = files.read_head(rel, MAX_METADATA_BYTES, &|| cancel.load(Ordering::Relaxed));
    let meta = match head {
        Ok((bytes, size)) => {
            scan.read += bytes.len();
            let whole = bytes.len() as u64 >= size;
            let mut meta = match utf8_head(&bytes, whole) {
                Some(text) => formats::read_metadata(format, text, whole, &own_name),
                None => formats::Metadata {
                    findings: vec![Finding::error("it is not UTF-8 text")],
                    ..formats::Metadata::default()
                },
            };
            if size > MAX_BODY_BYTES as u64 {
                meta.findings.push(Finding::warning(format!(
                    "it is {}, so it cannot be used in a request",
                    too_large()
                )));
            }
            if size == 0 {
                meta.findings = vec![Finding::warning("the file is empty")];
            }
            meta
        }
        Err(e) => formats::Metadata {
            findings: vec![Finding::error(format!("it cannot be read: {e}"))],
            ..formats::Metadata::default()
        },
    };
    GuidanceEntry {
        id: format!(
            "{}:{}:{relative}",
            format.id_prefix(),
            origin.folder().display()
        ),
        format,
        origin: origin.clone(),
        path: files.join(rel),
        scope: parts[..scope].join("/"),
        relative,
        name: meta.name.unwrap_or(own_name),
        description: meta.description,
        fields: meta.fields,
        tools: meta.tools,
        skills: meta
            .skills
            .into_iter()
            .map(|s| (s, SkillLink::Missing))
            .collect(),
        model: meta.model,
        findings: meta.findings,
    }
}

/// `bytes` as text; a character cut by the head's end is left out.
fn utf8_head(bytes: &[u8], whole: bool) -> Option<&str> {
    match std::str::from_utf8(bytes) {
        Ok(t) => Some(t),
        Err(e) if !whole && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()
        }
        Err(_) => None,
    }
}

/// Order the entries, name duplicates and find the skills agents list.
fn relate(entries: &mut [GuidanceEntry]) {
    entries.sort_by(|a, b| {
        (a.kind(), a.origin.folder(), &a.relative).cmp(&(b.kind(), b.origin.folder(), &b.relative))
    });
    type Key = (GuidanceFormat, PathBuf, String, String);
    let key = |e: &GuidanceEntry| -> Key {
        (
            e.format,
            e.origin.folder().to_path_buf(),
            e.scope.clone(),
            e.name.clone(),
        )
    };
    let mut same: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
    let mut skills: BTreeMap<(PathBuf, String), Vec<String>> = BTreeMap::new();
    for (i, e) in entries.iter().enumerate() {
        if e.kind() != GuidanceKind::Instructions {
            same.entry(key(e)).or_default().push(i);
        }
        if e.format == GuidanceFormat::ClaudeSkill {
            skills
                .entry((e.origin.folder().to_path_buf(), e.name.clone()))
                .or_default()
                .push(e.id.clone());
        }
    }
    for group in same.values().filter(|g| g.len() > 1) {
        for &i in group {
            let other = group
                .iter()
                .find(|&&o| o != i)
                .map(|&o| entries[o].relative.clone());
            entries[i].findings.push(Finding::warning(format!(
                "{} files here use the name `{}` ({}); Sorite prefers none of them",
                group.len(),
                entries[i].name,
                other.unwrap_or_default()
            )));
        }
    }
    for e in entries.iter_mut() {
        let folder = e.origin.folder().to_path_buf();
        for (name, link) in &mut e.skills {
            *link = match skills
                .get(&(folder.clone(), name.clone()))
                .map(Vec::as_slice)
            {
                None | Some([]) => SkillLink::Missing,
                Some([one]) => SkillLink::Found(one.clone()),
                Some(many) => SkillLink::Ambiguous(many.len()),
            };
        }
    }
}
