//! The pictures that a document names or writes (P4E-032): which SVG file a
//! path in the text means, and what it, or an `<svg>` in the text, shows.
//!
//! - A frontend asks with [`Ide::picture`] while it paints, for what the
//!   providers of decorations found on the lines in view. The answer is at
//!   once; files are looked for by the background workers, and drawn by the
//!   thread that draws the icons of packs ([`crate::icon_images`]), behind
//!   the same checks and bounds.
//! - A path means a file beside the document, in an installed package
//!   (`node_modules`), in the folder a web project serves, or from the
//!   workspace folder. Nothing outside the workspace folder is read, no
//!   link out of it is followed and nothing is fetched.
//! - What was found is looked at again when the watcher reports a change.
//!   Nothing polls. With no provider of pictures, nothing is kept.

use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ide_contracts::decorations::PictureSource;
pub use ide_svg::Described;
use ide_text::Revision;
use sha2::{Digest as _, Sha256};

use super::{DocumentId, Ide, PendingJob};
use crate::background::{Job, Outcome};
use crate::icon_images::{IconImage, Raster};

/// Pictures remembered, and the most bytes of their text.
pub const MAX_PICTURES: usize = 256;
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
/// Folders watched for the files shown.
pub const MAX_FOLDERS: usize = 32;
/// Folders above a document in which a path is looked for.
const MAX_ABOVE: usize = 32;
/// Most text of an `<svg>` element: what the renderer reads at most.
const MAX_ELEMENT: usize = ide_svg::MAX_BYTES;

type Digest = [u8; 32];

/// What the text names or writes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    /// A path as written, in a document of this folder.
    File { folder: PathBuf, text: String },
    /// The text of an element, by its digest.
    Markup(Digest),
}

/// The checked text of a picture.
#[derive(Debug, Clone)]
pub(crate) struct Checked {
    bytes: Arc<[u8]>,
    digest: Digest,
    about: Described,
}

/// What a look at the disk, or at the text, found.
#[derive(Debug, Clone)]
pub(crate) enum Found {
    Nothing,
    Picture {
        path: Option<PathBuf>,
        result: Result<Checked, String>,
    },
}

#[derive(Debug)]
struct Entry {
    /// The first look has not ended yet.
    found: Option<Found>,
    /// To be looked at, once more or for the first time; the text of an
    /// element comes along.
    wanted: bool,
    text: Option<String>,
    asked: bool,
    used: u64,
}

#[derive(Debug, Default)]
struct State {
    entries: HashMap<Key, Entry>,
    /// The elements of the texts as they are: revision, and digest by place.
    elements: HashMap<DocumentId, Elements>,
    frame: u64,
    /// Something is wanted that the next turn orders.
    waiting: bool,
}

type Elements = (Option<Revision>, HashMap<usize, Option<Digest>>);

/// Kept behind a lock because painting asks with the core only borrowed.
pub(crate) struct Pictures {
    state: Mutex<State>,
    /// Asks for the turn that orders what is wanted.
    waker: Arc<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for Pictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pictures").finish_non_exhaustive()
    }
}

/// The answer for one place in a text.
#[derive(Debug, Clone)]
pub enum Picture {
    /// Not known yet; a turn follows when it is.
    Pending,
    /// There is no such file.
    Nothing,
    Ready(Arc<Raster>),
    /// It is there and cannot be shown.
    Refused,
}

/// What a popup says of a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureFacts {
    /// The file; `None` for an element in the text.
    pub path: Option<PathBuf>,
    /// Its box and colours, or why it cannot be shown.
    pub about: Result<Described, String>,
}

/// Look for a file, or check an element.
#[derive(Debug)]
pub(crate) struct PictureJob {
    key: Key,
    text: Option<String>,
    root: PathBuf,
}

#[derive(Debug)]
pub(crate) struct PictureOutcome {
    key: Key,
    found: Found,
}

impl PictureJob {
    pub(crate) fn run(self) -> PictureOutcome {
        let found = match (&self.key, self.text) {
            (Key::File { folder, text }, _) => find(folder, &self.root, text),
            (Key::Markup(_), Some(text)) => Found::Picture {
                path: None,
                result: ide_svg::element(&text)
                    .map_err(|e| e.to_string())
                    .and_then(|(text, _)| checked(text.into_bytes())),
            },
            (Key::Markup(_), None) => Found::Nothing,
        };
        PictureOutcome {
            key: self.key,
            found,
        }
    }
}

fn checked(bytes: Vec<u8>) -> Result<Checked, String> {
    let about = ide_svg::describe(&bytes).map_err(|e| e.to_string())?;
    Ok(Checked {
        digest: Sha256::digest(&bytes).into(),
        bytes: bytes.into(),
        about,
    })
}

/// The file that `text` in a document of `folder` means, read and checked.
fn find(folder: &Path, root: &Path, text: &str) -> Found {
    let Ok(real_root) = crate::workspace::canonicalize(root) else {
        return Found::Nothing;
    };
    for candidate in candidates(folder, root, text) {
        // The real place, so that neither `..` nor a link leads out.
        let Ok(real) = crate::workspace::canonicalize(&candidate) else {
            continue;
        };
        if !real.starts_with(&real_root) || !real.is_file() {
            continue;
        }
        let result = crate::fsio::read_bounded(&real, ide_svg::MAX_BYTES)
            .map_err(|e| e.to_string())
            .and_then(|(bytes, _)| checked(bytes));
        return Found::Picture {
            path: Some(real),
            result,
        };
    }
    Found::Nothing
}

/// Where a path as written can lead, the likeliest first.
fn candidates(folder: &Path, root: &Path, text: &str) -> Vec<PathBuf> {
    let text = text.replace('\\', "/");
    let above = || {
        folder
            .ancestors()
            .take_while(|a| a.starts_with(root))
            .take(MAX_ABOVE)
    };
    if Path::new(&text).is_absolute() && Path::new(&text).starts_with(root) {
        return vec![PathBuf::from(text)];
    }
    if let Some(served) = text.strip_prefix('/') {
        // `/logo.svg` is in the folder that the web project serves.
        return above()
            .flat_map(|a| [a.join("public"), a.join("static"), a.to_owned()])
            .map(|a| a.join(served))
            .collect();
    }
    let mut out = vec![folder.join(&text)];
    let named = Path::new(&text)
        .components()
        .all(|c| matches!(c, Component::Normal(_)));
    if named {
        // `bootstrap-icons/icons/house.svg`, from the packages installed.
        if text.contains('/') {
            out.extend(above().map(|a| a.join("node_modules").join(&text)));
        }
        out.push(root.join(&text));
    }
    out
}

impl Pictures {
    pub(crate) fn new(waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            state: Mutex::default(),
            waker,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Once per painted frame that shows pictures.
    fn begin_frame(&self) {
        self.state().frame += 1;
    }

    /// Forget everything: nothing shows pictures any more.
    pub(crate) fn clear(&self) {
        *self.state() = State::default();
    }

    pub(crate) fn closed(&self, doc: DocumentId) {
        self.state().elements.remove(&doc);
    }

    /// The folders of the files found, the last shown first.
    pub(crate) fn folders(&self) -> BTreeSet<PathBuf> {
        let state = self.state();
        let mut shown: Vec<(u64, &Path)> = state
            .entries
            .values()
            .filter_map(|e| match &e.found {
                Some(Found::Picture { path: Some(p), .. }) => Some((e.used, p.parent()?)),
                _ => None,
            })
            .collect();
        shown.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
        let mut out = BTreeSet::new();
        for (_, folder) in shown {
            if out.len() == MAX_FOLDERS {
                break;
            }
            out.insert(folder.to_owned());
        }
        out
    }

    /// Look again at what these changes can concern.
    pub(crate) fn changed(&self, paths: &[PathBuf], rescan: bool) {
        let mut state = self.state();
        let mut any = false;
        for (key, entry) in &mut state.entries {
            if !matches!(key, Key::File { .. }) {
                continue;
            }
            let concerned = match &entry.found {
                // It can appear anywhere that is looked at.
                Some(Found::Nothing) | None => true,
                Some(Found::Picture { path, .. }) => path
                    .as_deref()
                    .is_some_and(|f| paths.iter().any(|p| p == f || Some(&**p) == f.parent())),
            };
            if (rescan || concerned) && !entry.asked {
                entry.wanted = true;
                any = true;
            }
        }
        state.waiting |= any;
    }
}

impl State {
    /// What is known for `key`; asks for it when it is new.
    fn known(&mut self, key: Key, text: impl FnOnce() -> Option<String>) -> Option<Found> {
        let frame = self.frame;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.used = frame;
            return entry.found.clone();
        }
        self.entries.insert(
            key,
            Entry {
                found: None,
                wanted: true,
                text: text(),
                asked: false,
                used: frame,
            },
        );
        self.waiting = true;
        None
    }

    /// Keep to the bounds, at the cost of what was shown longest ago.
    fn trim(&mut self) {
        let size = |e: &Entry| match &e.found {
            Some(Found::Picture { result: Ok(c), .. }) => c.bytes.len(),
            _ => e.text.as_ref().map_or(0, String::len),
        };
        let mut bytes: usize = self.entries.values().map(size).sum();
        while self.entries.len() > MAX_PICTURES || bytes > MAX_BYTES {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(gone) = self.entries.remove(&oldest) {
                bytes -= size(&gone);
            }
        }
    }
}

impl Ide {
    /// Once per painted frame, before the first [`Self::picture`].
    pub fn begin_pictures(&self) {
        self.pictures.begin_frame();
        self.icon_images().begin_frame();
    }

    /// The picture at the characters `range` of `doc`, `side` pixels wide
    /// and high. Never waits.
    pub fn picture(
        &self,
        doc: DocumentId,
        range: std::ops::Range<usize>,
        source: PictureSource,
        side: u32,
    ) -> Picture {
        match self.picture_found(doc, range, source) {
            None => Picture::Pending,
            Some(Found::Nothing) => Picture::Nothing,
            Some(Found::Picture { result: Err(_), .. }) => Picture::Refused,
            Some(Found::Picture { result: Ok(c), .. }) => {
                match self.icon_images().get_text(c.digest, &c.bytes, side) {
                    IconImage::Ready(raster) => Picture::Ready(raster),
                    IconImage::Pending => Picture::Pending,
                    IconImage::Failed => Picture::Refused,
                }
            }
        }
    }

    /// What is known of the picture there, once it is.
    pub fn picture_facts(
        &self,
        doc: DocumentId,
        range: std::ops::Range<usize>,
        source: PictureSource,
    ) -> Option<PictureFacts> {
        let Found::Picture { path, result } = self.picture_found(doc, range, source)? else {
            return None;
        };
        let about = result.and_then(|c| match self.icon_images().refused(&c.digest) {
            Some(why) => Err(why),
            None => Ok(c.about),
        });
        Some(PictureFacts { path, about })
    }

    fn picture_found(
        &self,
        doc: DocumentId,
        range: std::ops::Range<usize>,
        source: PictureSource,
    ) -> Option<Found> {
        let found = self.picture_known(doc, range, source);
        if found.is_none() && self.pictures.state().waiting {
            (self.pictures.waker)();
        }
        found
    }

    fn picture_known(
        &self,
        doc: DocumentId,
        range: std::ops::Range<usize>,
        source: PictureSource,
    ) -> Option<Found> {
        let document = self.document(doc)?;
        let rope = document.text.rope();
        if range.end > rope.len_chars() {
            return Some(Found::Nothing);
        }
        let mut state = self.pictures.state();
        match source {
            PictureSource::File => {
                let key = Key::File {
                    folder: document.path.parent()?.to_owned(),
                    text: rope.slice(range).to_string(),
                };
                state.known(key, || None)
            }
            PictureSource::Markup => {
                let revision = document.text.revision();
                let (of, places) = state.elements.entry(doc).or_default();
                if *of != Some(revision) {
                    *of = Some(revision);
                    places.clear();
                }
                if let Some(known) = places.get(&range.start) {
                    let key = Key::Markup((*known)?);
                    return state.known(key, || element(rope.slice(range.start..).chunks()));
                }
                let text = element(rope.slice(range.start..).chunks());
                let digest = text.as_ref().map(|t| Sha256::digest(t).into());
                places.insert(range.start, digest);
                let (key, text) = (Key::Markup(digest?), text?);
                state.known(key, || Some(text))
            }
        }
    }

    /// Order what is wanted. Nothing wanted costs a look at one flag.
    pub(super) fn pictures_tick(&mut self) {
        let wanted: Vec<(Key, Option<String>)> = {
            let mut state = self.pictures.state();
            if !std::mem::take(&mut state.waiting) {
                return;
            }
            state.trim();
            state
                .entries
                .iter()
                .filter(|(_, e)| e.wanted && !e.asked)
                .map(|(k, e)| (k.clone(), e.text.clone()))
                .collect()
        };
        for (key, text) in wanted {
            let root = match &key {
                Key::File { folder, .. } => self
                    .roots
                    .iter()
                    .map(|r| r.root())
                    .filter(|r| folder.starts_with(r))
                    .max_by_key(|r| r.as_os_str().len())
                    .unwrap_or(folder)
                    .to_owned(),
                Key::Markup(_) => PathBuf::new(),
            };
            let job = PictureJob {
                key: key.clone(),
                text,
                root,
            };
            let submitted = self.background.submit(Job::Picture(job));
            let mut state = self.pictures.state();
            match submitted {
                Ok(ticket) => {
                    if let Some(entry) = state.entries.get_mut(&key) {
                        entry.asked = true;
                        entry.wanted = false;
                        entry.text = None;
                    }
                    drop(state);
                    self.jobs.insert(ticket, PendingJob::Picture);
                }
                Err(_) => {
                    // The queue is full: again when something of it ended.
                    state.waiting = true;
                    break;
                }
            }
        }
    }

    pub(super) fn finish_picture(&mut self, outcome: Outcome) {
        let Outcome::Picture(PictureOutcome { key, found }) = outcome else {
            return;
        };
        let mut state = self.pictures.state();
        if let Some(entry) = state.entries.get_mut(&key) {
            entry.found = Some(found);
            entry.asked = false;
        }
    }
}

/// The text of the element that `chunks` begin with, to its `</svg>`.
fn element<'a>(chunks: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut out = String::new();
    for chunk in chunks {
        // An end tag can begin in one chunk and end in the next.
        let from = out.len().saturating_sub("</svg>".len());
        out.push_str(chunk);
        let from = (0..=from).rev().find(|i| out.is_char_boundary(*i))?;
        if let Some(end) = out[from..].find("</svg>") {
            out.truncate(from + end + "</svg>".len());
            return (out.len() <= MAX_ELEMENT).then_some(out);
        }
        if out.len() > MAX_ELEMENT {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_leads_to_the_places_it_can_mean() {
        let root = Path::new("/w");
        let of = |text: &str| -> Vec<String> {
            candidates(Path::new("/w/web/src"), root, text)
                .iter()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .collect()
        };
        assert_eq!(of("./a.svg"), ["/w/web/src/./a.svg"]);
        assert_eq!(of("..\\a.svg"), ["/w/web/src/../a.svg"]);
        assert_eq!(of("a.svg"), ["/w/web/src/a.svg", "/w/a.svg"]);
        assert_eq!(
            of("icons/a.svg"),
            [
                "/w/web/src/icons/a.svg",
                "/w/web/src/node_modules/icons/a.svg",
                "/w/web/node_modules/icons/a.svg",
                "/w/node_modules/icons/a.svg",
                "/w/icons/a.svg",
            ]
        );
        assert_eq!(
            of("/a.svg")[3..5],
            ["/w/web/public/a.svg", "/w/web/static/a.svg"]
        );
    }

    #[test]
    fn an_element_ends_with_its_end_tag() {
        let of = |text: &str| {
            let chars: Vec<char> = text.chars().collect();
            let chunks: Vec<String> = chars.chunks(7).map(String::from_iter).collect();
            element(chunks.iter().map(String::as_str))
        };
        assert_eq!(of("<svg>é</svg> x").as_deref(), Some("<svg>é</svg>"));
        assert_eq!(of("<svg>"), None);
        // Over many chunks, in each of which the end tag can be cut.
        for n in 0..1100 {
            let text = format!("<svg>{}</svg></svg>", "é".repeat(n));
            assert_eq!(of(&text).unwrap().len(), 11 + 2 * n);
        }
        assert_eq!(of(&format!("<svg>{}</svg>", "x".repeat(MAX_ELEMENT))), None);
    }
}
