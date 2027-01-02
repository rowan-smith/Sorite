//! Compiled artifact inspection (Phase 3 021): the `artifacts` subsystem.
//!
//! An artifact (a JAR, a NuGet package, a wheel, an archive) is inspected
//! by the first registered [`ide_artifacts::ArtifactProvider`] whose
//! `sniff` accepts it. The subsystem owns the provider registry, the open
//! artifacts, their read-only virtual documents and a bounded cache.
//!
//! - **Untrusted input.** The host reads the file itself, inside an open
//!   folder, without following links and within
//!   [`Limits::max_input_bytes`]; providers get bytes and a file name,
//!   never a path. Nothing inspected is executed, loaded or imported.
//! - **Bounded work.** At most [`MAX_JOBS`] inspections run at once, each
//!   on its own thread with a cancel token and a deadline; a provider that
//!   overruns the deadline is cancelled and its result is dropped. A panic
//!   or a result outside the limits is a provider failure. At most
//!   [`MAX_ARTIFACTS`] artifacts are open and [`MAX_DOCUMENTS`] documents
//!   of each are kept.
//! - **Identity.** An inspection belongs to the bytes it read (length and
//!   content hash). The cache is keyed by provider and content, so the same
//!   bytes are not inspected twice. When the file's metadata changes the
//!   artifact is marked stale (`Invalidation::Artifacts`); a document
//!   opened later re-reads the file and refuses to show text from other
//!   bytes.
//! - **Read-only.** A [`VirtualDocument`] is shown, searched and navigated;
//!   no operation edits or saves it, and its [`Provenance`] says whether it
//!   is original, decompiled, disassembled or generated text.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

pub use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, ArtifactSymbol, Budget, Comparison,
    DocumentEntry, FontAxis, FontEntry, FontFeature, FontInstance, Hit, INSPECT_ACCESS, Inspection,
    Limits, Mapping, MappingTarget, MetaNode, Picture, PictureDifference, PictureEntry,
    PictureRequest, Probe, Provenance, Registration, Registry, SourceAnchor, ToolArg, ToolRequest,
    VirtualDocument,
};

pub use crate::artifact_listings::{
    BuildProfile, FunctionChange, ListingKindInfo, ListingProvider, ListingRequest,
};

use crate::Ide;
use crate::access::CancelToken;
use crate::artifact_listings::{Compile, ListingSource};
use crate::contracts::QualifiedId;
use crate::invalidations::Invalidation;
pub use crate::shared_ids::ArtifactId;
use crate::subsystem::{Cx, Subsystem};

/// Artifacts open at once.
pub const MAX_ARTIFACTS: usize = 16;
/// Inspections and document builds running at once.
pub const MAX_JOBS: usize = 2;
/// Requests waiting for a worker.
pub const MAX_QUEUED: usize = 16;
/// Virtual documents kept per artifact (the oldest goes first).
pub const MAX_DOCUMENTS: usize = 32;
/// Inspections kept by content.
pub const CACHE_ENTRIES: usize = 8;
/// Most search hits returned.
pub const MAX_HITS: usize = 500;
/// Most differences a comparison lists.
pub const MAX_DIFFERENCES: usize = 2_000;
/// Most pixels of one drawing (four bytes each). A larger picture is made
/// smaller.
pub const MAX_PICTURE_PIXELS: u64 = 8 * 1024 * 1024;
/// Longest context shared from one artifact.
const MAX_CONTEXT_BYTES: usize = 256 * 1024;
/// How long a worker may overrun its deadline before it is abandoned.
const GRACE: Duration = Duration::from_secs(2);
/// Time allowed to an external tool (for example a decompiler, which
/// starts a runtime first), when longer than the inspection limit.
const TOOL_TIME: Duration = Duration::from_secs(30);
/// Time allowed to a compiler writing a listing.
const COMPILE_TIME: Duration = Duration::from_secs(60);
/// How often open artifacts are checked for changes on disk.
const STALE_INTERVAL: Duration = Duration::from_secs(1);

/// The state of one inspection.
#[derive(Debug, Clone, PartialEq)]
pub enum ArtifactView {
    /// Waiting for a worker.
    Queued,
    Inspecting,
    Ready(Arc<Inspection>),
    Failed(String),
    Cancelled,
}

/// The state of one virtual document.
#[derive(Debug, Clone, PartialEq)]
pub enum DocumentView {
    Loading,
    Ready(Arc<VirtualDocument>),
    Failed(String),
}

/// The state of one picture of an artifact.
#[derive(Debug, Clone, PartialEq)]
pub enum PictureView {
    Loading,
    Ready(Arc<Picture>),
    Failed(String),
}

/// The state of the font file that a frontend draws with.
#[derive(Debug, Clone, PartialEq)]
pub enum FontView {
    Loading,
    /// A plain TrueType or OpenType file with one font.
    Ready(Arc<[u8]>),
    Failed(String),
}

/// How the picture of an artifact differs from that of another.
#[derive(Debug, Clone, PartialEq)]
pub enum DifferenceView {
    Working,
    /// `None`: the two have different sizes.
    Ready(Option<Arc<PictureDifference>>),
    Failed(String),
}

/// Where a line or a symbol of an artifact leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactTarget {
    /// Another virtual document of the same artifact (open it with
    /// [`Ide::open_artifact_document`]).
    Document { key: String, line: u32 },
    /// A source file in the workspace (1-based line).
    Source { path: PathBuf, line: u32 },
    /// No mapping, and why.
    Unmapped(String),
}

/// One open artifact.
#[derive(Debug, Clone)]
pub struct ArtifactEntry {
    pub id: ArtifactId,
    pub path: PathBuf,
    /// File name, for titles.
    pub name: String,
    pub view: ArtifactView,
    /// The provider that read it: qualified id and label.
    pub provider: Option<(String, String)>,
    /// The file changed after it was inspected: what is shown is from the
    /// earlier bytes.
    pub stale: bool,
    root: PathBuf,
    provider_id: Option<QualifiedId>,
    /// Length and content hash of the bytes inspected.
    content: Option<(u64, u64)>,
    /// Length and modification time seen after reading.
    metadata: Option<(u64, Option<SystemTime>)>,
    documents: VecDeque<(String, DocumentView)>,
    /// The one picture that is kept, by its index. Pixels are large: they
    /// are here only while someone looks ([`Ide::release_artifact_picture`]).
    picture: Option<(usize, PictureView)>,
    /// The other artifact, and how this one's picture differs from its.
    difference: Option<(ArtifactId, DifferenceView)>,
    /// The one font file that is kept, by its font, while someone looks.
    font: Option<(u32, FontView)>,
    /// A compiler listing of the source file `path` (Phase 3 024), not an
    /// inspected artifact.
    pub listing: Option<ListingRequest>,
}

impl ArtifactEntry {
    /// The module (extension) whose provider read it.
    fn module(&self) -> Option<&str> {
        self.provider
            .as_ref()
            .and_then(|(p, _)| p.split('/').next())
    }

    pub fn inspection(&self) -> Option<&Arc<Inspection>> {
        match &self.view {
            ArtifactView::Ready(inspection) => Some(inspection),
            _ => None,
        }
    }

    pub fn document(&self, key: &str) -> Option<&DocumentView> {
        self.documents
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, d)| d)
    }

    fn forget_pictures(&mut self) {
        self.picture = None;
        self.difference = None;
        self.font = None;
    }

    /// The file of font `index`, when it was asked for.
    pub fn font(&self, index: u32) -> Option<&FontView> {
        let (of, view) = self.font.as_ref()?;
        (*of == index).then_some(view)
    }

    /// The picture `index`, when it was asked for.
    pub fn picture(&self, index: usize) -> Option<&PictureView> {
        let (of, view) = self.picture.as_ref()?;
        (*of == index).then_some(view)
    }

    /// How its picture differs from that of `other`, when it was asked for.
    pub fn difference(&self, other: ArtifactId) -> Option<&DifferenceView> {
        let (of, view) = self.difference.as_ref()?;
        (*of == other).then_some(view)
    }

    /// Whether work for it is waiting or running.
    pub fn busy(&self) -> bool {
        matches!(self.view, ArtifactView::Queued | ArtifactView::Inspecting)
            || self
                .documents
                .iter()
                .any(|(_, d)| matches!(d, DocumentView::Loading))
    }
}

#[derive(Debug, Clone)]
enum Work {
    Inspect,
    Document {
        provider: QualifiedId,
        key: String,
        content: (u64, u64),
    },
    /// A compiler listing of the source file: the compiler runs on it.
    Compile(Compile),
    /// A document made by an external tool the host runs.
    Tool {
        provider: QualifiedId,
        key: String,
        content: (u64, u64),
        title: String,
        provenance: Provenance,
        request: ToolRequest,
        program: PathBuf,
        env: Vec<(String, String)>,
    },
    Picture {
        provider: QualifiedId,
        request: PictureRequest,
        content: (u64, u64),
    },
    Font {
        provider: QualifiedId,
        index: u32,
        content: (u64, u64),
    },
    /// Compare two pictures that are drawn already.
    Difference {
        other: ArtifactId,
        old: Arc<Picture>,
        new: Arc<Picture>,
    },
}

impl Work {
    fn document_key(&self) -> Option<&str> {
        match self {
            Work::Inspect
            | Work::Compile(_)
            | Work::Picture { .. }
            | Work::Font { .. }
            | Work::Difference { .. } => None,
            Work::Document { key, .. } | Work::Tool { key, .. } => Some(key),
        }
    }
}

#[derive(Debug)]
struct Request {
    artifact: ArtifactId,
    work: Work,
}

enum Done {
    Inspected {
        provider: QualifiedId,
        label: String,
        content: (u64, u64),
        metadata: Option<(u64, Option<SystemTime>)>,
        inspection: Arc<Inspection>,
    },
    Document(Arc<VirtualDocument>),
    Picture(Arc<Picture>),
    Font(Arc<[u8]>),
    Difference(Option<Arc<PictureDifference>>),
    /// A compiler listing and its one document.
    Compiled {
        metadata: Option<(u64, Option<SystemTime>)>,
        inspection: Arc<Inspection>,
        document: Arc<VirtualDocument>,
    },
    /// The bytes on disk are no longer the ones inspected.
    Changed,
}

struct Job {
    request: Request,
    cancel: CancelToken,
    deadline: Instant,
    results: mpsc::Receiver<Result<Done, ArtifactError>>,
}

type Cache = VecDeque<((QualifiedId, (u64, u64)), Arc<Inspection>)>;

pub(crate) struct ArtifactState {
    registry: Registry,
    limits: Limits,
    entries: Vec<ArtifactEntry>,
    queue: VecDeque<Request>,
    running: Vec<Job>,
    cache: Arc<Mutex<Cache>>,
    /// Worker threads still running, including abandoned ones.
    live: Arc<AtomicUsize>,
    next: u64,
    last_stale_check: Option<Instant>,
    /// Provider calls made (for tests: a cached result makes none).
    calls: Arc<AtomicUsize>,
    /// External tools (decompilers) run here.
    supervisor: ide_process::Supervisor,
    /// Sorite's cache folder, where they get a folder of their own.
    cache_folder: PathBuf,
    /// Listing providers, asked in order.
    listings: Vec<ListingSource>,
    /// Modules (extensions) that are disabled: their inspectors and
    /// listing providers are not registered and their late results are
    /// dropped (EM-008).
    disabled: std::collections::BTreeSet<String>,
    /// Providers registered after start-up, kept across rebuilds.
    registered: Vec<Registration>,
}

impl std::fmt::Debug for ArtifactState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArtifactState")
            .field("entries", &self.entries.len())
            .field("running", &self.running.len())
            .finish()
    }
}

impl ArtifactState {
    pub(crate) fn new(cache_folder: PathBuf, supervisor: ide_process::Supervisor) -> Self {
        let (registry, listings) = Self::registrations(&Default::default());
        Self {
            registry,
            limits: Limits::default(),
            entries: Vec::new(),
            queue: VecDeque::new(),
            running: Vec::new(),
            cache: Arc::new(Mutex::new(VecDeque::new())),
            live: Arc::new(AtomicUsize::new(0)),
            next: 0,
            last_stale_check: None,
            calls: Arc::new(AtomicUsize::new(0)),
            supervisor,
            cache_folder,
            listings,
            disabled: Default::default(),
            registered: Vec::new(),
        }
    }

    /// The modules whose extensions are disabled changed (EM-008): drop
    /// their inspectors and listing providers, and make what they showed
    /// inert with the reason. Re-enabling registers them again.
    pub(crate) fn set_disabled_modules(&mut self, disabled: std::collections::BTreeSet<String>) {
        if disabled == self.disabled {
            return;
        }
        let (mut registry, listings) = Self::registrations(&disabled);
        for registration in &self.registered {
            let owner = match &registration.origin {
                crate::contracts::Origin::Extension { id } => Some(id.as_str().to_owned()),
                _ => None,
            };
            if !owner.is_some_and(|o| disabled.contains(&o)) {
                registry.register(registration.clone());
            }
        }
        self.registry = registry;
        self.listings = listings;
        for entry in &mut self.entries {
            if let Some(module) = entry.module().filter(|m| disabled.contains(*m)) {
                entry.view = ArtifactView::Failed(format!("{module} is disabled"));
                entry.documents.clear();
                entry.forget_pictures();
                entry.provider_id = None;
            }
        }
        lock(&self.cache).retain(|((id, _), _)| {
            !disabled.contains(id.as_ref().split('/').next().unwrap_or_default())
        });
        self.disabled = disabled;
    }

    fn registrations(
        disabled: &std::collections::BTreeSet<String>,
    ) -> (Registry, Vec<ListingSource>) {
        // Inspectors of the bundled language modules first, registered
        // under the module that contributes them: a JAR goes to the Java
        // inspector, which shows its members too. The generic archive
        // inspector takes every other archive.
        let mut registrations = Vec::new();
        for (module, provider) in ide_languages::provider::bundled_artifact_providers()
            .into_iter()
            .filter(|(module, _)| !disabled.contains(*module))
        {
            match crate::contracts::ExtensionId::parse(module) {
                Ok(id) => registrations.push(Registration {
                    provider,
                    origin: crate::contracts::Origin::Extension { id },
                }),
                Err(e) => log::warn!("artifact inspector of {module}: {e}"),
            }
        }
        if !disabled.contains(crate::image_files::EXTENSION) {
            registrations.extend(crate::image_files::inspectors());
        }
        if !disabled.contains(crate::font_files::EXTENSION) {
            registrations.extend(crate::font_files::inspector());
        }
        registrations.push(Registration::built_in(Arc::new(
            ide_artifacts::ArchiveProvider::new(),
        )));
        registrations.push(Registration::built_in(Arc::new(
            ide_artifacts_native::NativeProvider::new(),
        )));
        // Listing providers: the bundled language modules', then the
        // built-in compiler one (Rust, C, C++).
        let mut listings: Vec<ListingSource> = ide_languages::provider::bundled_listing_providers()
            .into_iter()
            .filter(|(module, _)| !disabled.contains(*module))
            .map(|(module, provider)| ListingSource {
                module: module.to_owned(),
                provider,
            })
            .collect();
        listings.push(ListingSource {
            module: "sorite.artifacts".into(),
            provider: Arc::new(ide_artifacts_native::NativeListings::new()),
        });
        // After the compiler's: it is asked for by its kind only, and a
        // file's listings in the menu stay the same.
        if !disabled.contains(crate::generated_code::EXTENSION) {
            listings.push(ListingSource {
                module: crate::generated_code::EXTENSION.into(),
                provider: Arc::new(ide_generated_code::Preprocessor),
            });
        }
        (Registry::new(registrations), listings)
    }

    fn entry_mut(&mut self, id: ArtifactId) -> Option<&mut ArtifactEntry> {
        self.entries.iter_mut().find(|e| e.id == id)
    }

    pub(crate) fn entry(&self, id: ArtifactId) -> Option<&ArtifactEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Open (or re-inspect) `path`, already checked by the caller.
    fn open(
        &mut self,
        cx: &mut Cx<'_>,
        root: PathBuf,
        path: PathBuf,
    ) -> Result<ArtifactId, String> {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| e.path == path && e.listing.is_none())
        {
            let id = entry.id;
            if !entry.busy() && (entry.stale || !matches!(entry.view, ArtifactView::Ready(_))) {
                self.reinspect(cx, id)?;
            }
            return Ok(id);
        }
        if self.entries.len() >= MAX_ARTIFACTS {
            // Close the oldest idle one to make room.
            let Some(pos) = self.entries.iter().position(|e| !e.busy()) else {
                return Err(format!("at most {MAX_ARTIFACTS} artifacts can be open"));
            };
            let closed = self.entries.remove(pos);
            self.queue.retain(|r| r.artifact != closed.id);
        }
        self.admit()?;
        self.next += 1;
        let id = ArtifactId(self.next);
        let name = path
            .file_name()
            .map_or_else(|| "artifact".into(), |n| n.to_string_lossy().into_owned());
        self.entries.push(ArtifactEntry {
            id,
            path,
            name,
            view: ArtifactView::Queued,
            provider: None,
            stale: false,
            root,
            provider_id: None,
            content: None,
            metadata: None,
            documents: VecDeque::new(),
            picture: None,
            difference: None,
            font: None,
            listing: None,
        });
        self.queue.push_back(Request {
            artifact: id,
            work: Work::Inspect,
        });
        cx.mark(Invalidation::Artifacts);
        self.start(cx);
        Ok(id)
    }

    /// Compile a listing of the source `path` (already checked by the
    /// caller): again when one of the same kind is open and idle.
    pub(crate) fn listing_sources(&self) -> &[ListingSource] {
        &self.listings
    }

    pub(crate) fn open_listing(
        &mut self,
        cx: &mut Cx<'_>,
        root: PathBuf,
        path: PathBuf,
        compile: Compile,
    ) -> Result<ArtifactId, String> {
        let request = compile.request.clone();
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| e.path == path && e.listing.as_ref() == Some(&request))
        {
            let id = entry.id;
            if entry.busy() {
                return Ok(id);
            }
            if self.queue.len() >= MAX_QUEUED {
                return Err("too many inspections are waiting; try again shortly".into());
            }
            let entry = self.entry_mut(id).expect("found");
            entry.view = ArtifactView::Queued;
            entry.stale = false;
            entry.documents.clear();
            self.queue.push_back(Request {
                artifact: id,
                work: Work::Compile(compile),
            });
            cx.mark(Invalidation::Artifacts);
            self.start(cx);
            return Ok(id);
        }
        if self.entries.len() >= MAX_ARTIFACTS {
            let Some(pos) = self.entries.iter().position(|e| !e.busy()) else {
                return Err(format!("at most {MAX_ARTIFACTS} artifacts can be open"));
            };
            let closed = self.entries.remove(pos);
            self.queue.retain(|r| r.artifact != closed.id);
        }
        self.admit()?;
        self.next += 1;
        let id = ArtifactId(self.next);
        self.entries.push(ArtifactEntry {
            id,
            path,
            name: compile.title.clone(),
            view: ArtifactView::Queued,
            provider: None,
            stale: false,
            root,
            provider_id: None,
            content: None,
            metadata: None,
            documents: VecDeque::new(),
            picture: None,
            difference: None,
            font: None,
            listing: Some(request),
        });
        self.queue.push_back(Request {
            artifact: id,
            work: Work::Compile(compile),
        });
        cx.mark(Invalidation::Artifacts);
        self.start(cx);
        Ok(id)
    }

    /// Show what was made without a run of a tool here: a macro's expansion
    /// from a language server (P4E-057). One with the same title for the
    /// same source takes its place.
    pub(crate) fn open_made(
        &mut self,
        cx: &mut Cx<'_>,
        root: PathBuf,
        path: PathBuf,
        by: &str,
        (title, request, inspection, document): (
            String,
            ListingRequest,
            Inspection,
            VirtualDocument,
        ),
    ) -> Result<ArtifactId, String> {
        let same = |e: &ArtifactEntry| {
            e.path == path && e.name == title && e.listing.as_ref() == Some(&request)
        };
        let old = self.entries.iter().position(same);
        let old = old.map(|i| self.entries.remove(i).id);
        if self.entries.len() >= MAX_ARTIFACTS {
            let Some(pos) = self.entries.iter().position(|e| !e.busy()) else {
                return Err(format!("at most {MAX_ARTIFACTS} artifacts can be open"));
            };
            let closed = self.entries.remove(pos);
            self.queue.retain(|r| r.artifact != closed.id);
        }
        let id = old.unwrap_or_else(|| {
            self.next += 1;
            ArtifactId(self.next)
        });
        let metadata = (std::fs::metadata(&path).ok()).map(|m| (m.len(), m.modified().ok()));
        let shown = (
            document.key.clone(),
            DocumentView::Ready(Arc::new(document)),
        );
        self.entries.push(ArtifactEntry {
            id,
            path,
            name: title,
            view: ArtifactView::Ready(Arc::new(inspection)),
            provider: Some((format!("{by}/made"), "Language server".into())),
            stale: false,
            root,
            provider_id: None,
            content: None,
            metadata,
            documents: VecDeque::from([shown]),
            picture: None,
            difference: None,
            font: None,
            listing: Some(request),
        });
        cx.mark(Invalidation::Artifacts);
        Ok(id)
    }

    fn admit(&self) -> Result<(), String> {
        if self.queue.len() >= MAX_QUEUED {
            return Err("too many inspections are waiting; try again shortly".into());
        }
        Ok(())
    }

    fn reinspect(&mut self, cx: &mut Cx<'_>, id: ArtifactId) -> Result<(), String> {
        self.admit()?;
        let entry = self.entry_mut(id).ok_or("no such artifact")?;
        if entry.listing.is_some() {
            return Err("a listing is made by compiling its source again".into());
        }
        if entry.busy() {
            return Ok(());
        }
        entry.view = ArtifactView::Queued;
        entry.stale = false;
        entry.documents.clear();
        entry.forget_pictures();
        self.queue.push_back(Request {
            artifact: id,
            work: Work::Inspect,
        });
        cx.mark(Invalidation::Artifacts);
        self.start(cx);
        Ok(())
    }

    fn open_document(
        &mut self,
        cx: &mut Cx<'_>,
        id: ArtifactId,
        key: &str,
        tool: Option<(PathBuf, Vec<(String, String)>)>,
    ) -> Result<(), String> {
        let entry = self.entry(id).ok_or("no such artifact")?;
        let ArtifactView::Ready(inspection) = &entry.view else {
            return Err("the artifact has not been inspected".into());
        };
        let Some(listed) = inspection.documents.iter().find(|d| d.key == key).cloned() else {
            return Err("the artifact has no such document".into());
        };
        if matches!(
            entry.document(key),
            Some(DocumentView::Loading | DocumentView::Ready(_))
        ) {
            return Ok(());
        }
        let (Some(provider), Some(content)) = (entry.provider_id.clone(), entry.content) else {
            return Err("the artifact has not been inspected".into());
        };
        let work = match (listed.tool, tool) {
            (Some(request), Some((program, env))) => Work::Tool {
                provider,
                key: key.to_owned(),
                content,
                title: listed.title,
                provenance: listed.provenance,
                request,
                program,
                env,
            },
            (Some(_), None) => {
                return Err("the tool that makes this document is not resolved".into());
            }
            (None, _) => Work::Document {
                provider,
                key: key.to_owned(),
                content,
            },
        };
        self.admit()?;
        let entry = self.entry_mut(id).expect("checked");
        entry.documents.retain(|(k, _)| k != key);
        while entry.documents.len() >= MAX_DOCUMENTS {
            // The oldest finished document goes first.
            match entry
                .documents
                .iter()
                .position(|(_, d)| !matches!(d, DocumentView::Loading))
            {
                Some(pos) => {
                    entry.documents.remove(pos);
                }
                None => return Err("too many documents are loading".into()),
            }
        }
        entry
            .documents
            .push_back((key.to_owned(), DocumentView::Loading));
        self.queue.push_back(Request { artifact: id, work });
        cx.mark(Invalidation::Artifacts);
        self.start(cx);
        Ok(())
    }

    fn open_picture(
        &mut self,
        cx: &mut Cx<'_>,
        id: ArtifactId,
        index: usize,
        max_side: u32,
    ) -> Result<(), String> {
        let entry = self.entry(id).ok_or("no such artifact")?;
        let listed = entry.inspection().and_then(|i| i.pictures.get(index));
        let Some(listed) = listed else {
            return Err("the artifact has no such picture".into());
        };
        if let Some(why) = &listed.undrawn {
            return Err(why.clone());
        }
        if matches!(
            entry.picture(index),
            Some(PictureView::Loading | PictureView::Ready(_))
        ) {
            return Ok(());
        }
        let (Some(provider), Some(content)) = (entry.provider_id.clone(), entry.content) else {
            return Err("the artifact has not been inspected".into());
        };
        self.release_picture(id);
        self.admit()?;
        let entry = self.entry_mut(id).expect("checked");
        entry.picture = Some((index, PictureView::Loading));
        self.queue.push_back(Request {
            artifact: id,
            work: Work::Picture {
                provider,
                request: PictureRequest {
                    index,
                    max_side,
                    max_pixels: MAX_PICTURE_PIXELS,
                },
                content,
            },
        });
        cx.mark(Invalidation::Artifacts);
        self.start(cx);
        Ok(())
    }

    fn open_font(&mut self, cx: &mut Cx<'_>, id: ArtifactId, index: u32) -> Result<(), String> {
        let entry = self.entry(id).ok_or("no such artifact")?;
        let listed = entry
            .inspection()
            .and_then(|i| i.fonts.iter().find(|f| f.index == index))
            .ok_or("the artifact has no such font")?;
        if let Some(why) = &listed.undrawn {
            return Err(why.clone());
        }
        if matches!(
            entry.font(index),
            Some(FontView::Loading | FontView::Ready(_))
        ) {
            return Ok(());
        }
        let (Some(provider), Some(content)) = (entry.provider_id.clone(), entry.content) else {
            return Err("the artifact has not been inspected".into());
        };
        self.release_picture(id);
        self.admit()?;
        self.entry_mut(id).expect("checked").font = Some((index, FontView::Loading));
        self.queue.push_back(Request {
            artifact: id,
            work: Work::Font {
                provider,
                index,
                content,
            },
        });
        cx.mark(Invalidation::Artifacts);
        self.start(cx);
        Ok(())
    }

    /// Let go of its picture, or its font, and of the work on them.
    fn release_picture(&mut self, id: ArtifactId) {
        let ours = |r: &Request| {
            r.artifact == id
                && matches!(
                    r.work,
                    Work::Picture { .. } | Work::Difference { .. } | Work::Font { .. }
                )
        };
        self.queue.retain(|r| !ours(r));
        for job in self.running.iter().filter(|j| ours(&j.request)) {
            job.cancel.cancel();
        }
        if let Some(entry) = self.entry_mut(id) {
            entry.forget_pictures();
        }
    }

    fn compare_pictures(
        &mut self,
        cx: &mut Cx<'_>,
        old: ArtifactId,
        new: ArtifactId,
    ) -> Result<(), String> {
        let drawn = |id| match self.entry(id).and_then(|e| e.picture.as_ref()) {
            Some((_, PictureView::Ready(picture))) => Ok(Arc::clone(picture)),
            _ => Err("both pictures must be drawn first"),
        };
        let (before, after) = (drawn(old)?, drawn(new)?);
        self.admit()?;
        let entry = self.entry_mut(new).expect("its picture is there");
        entry.difference = Some((old, DifferenceView::Working));
        self.queue.push_back(Request {
            artifact: new,
            work: Work::Difference {
                other: old,
                old: before,
                new: after,
            },
        });
        cx.mark(Invalidation::Artifacts);
        self.start(cx);
        Ok(())
    }

    /// The tool that makes document `key`, when an external one does.
    fn listed_tool(&self, id: ArtifactId, key: &str) -> Option<ToolRequest> {
        let entry = self.entry(id)?;
        let ArtifactView::Ready(inspection) = &entry.view else {
            return None;
        };
        inspection
            .documents
            .iter()
            .find(|d| d.key == key)
            .and_then(|d| d.tool.clone())
    }

    /// Show why document `key` cannot be made (for example a missing tool).
    fn fail_document(&mut self, cx: &mut Cx<'_>, id: ArtifactId, key: &str, why: String) {
        if let Some(entry) = self.entry_mut(id) {
            entry.documents.retain(|(k, _)| k != key);
            entry
                .documents
                .push_back((key.to_owned(), DocumentView::Failed(why)));
            while entry.documents.len() > MAX_DOCUMENTS {
                entry.documents.pop_front();
            }
            cx.mark(Invalidation::Artifacts);
        }
    }

    fn cancel(&mut self, cx: &mut Cx<'_>, id: ArtifactId) -> bool {
        let mut any = false;
        self.queue.retain(|r| {
            let ours = r.artifact == id;
            any |= ours;
            !ours
        });
        for job in self.running.iter().filter(|j| j.request.artifact == id) {
            job.cancel.cancel();
            any = true;
        }
        if let Some(entry) = self.entry_mut(id) {
            if matches!(entry.view, ArtifactView::Queued | ArtifactView::Inspecting) {
                entry.view = ArtifactView::Cancelled;
            }
            entry
                .documents
                .retain(|(_, d)| !matches!(d, DocumentView::Loading));
            entry
                .picture
                .take_if(|(_, p)| matches!(p, PictureView::Loading));
            entry
                .difference
                .take_if(|(_, d)| matches!(d, DifferenceView::Working));
            entry.font.take_if(|(_, f)| matches!(f, FontView::Loading));
        }
        if any {
            cx.mark(Invalidation::Artifacts);
        }
        any
    }

    fn close(&mut self, cx: &mut Cx<'_>, id: ArtifactId) -> bool {
        self.cancel(cx, id);
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        let closed = self.entries.len() != before;
        if closed {
            cx.mark(Invalidation::Artifacts);
        }
        closed
    }

    /// Start queued work while workers are free.
    fn start(&mut self, cx: &mut Cx<'_>) {
        while self.live.load(Ordering::Acquire) < MAX_JOBS {
            let Some(request) = self.queue.pop_front() else {
                return;
            };
            let Some(entry) = self.entries.iter_mut().find(|e| e.id == request.artifact) else {
                continue;
            };
            if matches!(request.work, Work::Inspect | Work::Compile(_)) {
                entry.view = ArtifactView::Inspecting;
            }
            let cancel = CancelToken::new();
            let (sender, results) = mpsc::sync_channel(1);
            // An external tool starts a runtime before it reads anything.
            let mut limits = self.limits;
            if matches!(request.work, Work::Tool { .. }) {
                limits.time = limits.time.max(TOOL_TIME);
            }
            if matches!(request.work, Work::Compile(_)) {
                limits.time = limits.time.max(COMPILE_TIME);
            }
            let spec = Spec {
                root: entry.root.clone(),
                path: entry.path.clone(),
                name: entry.name.clone(),
                registry: self.registry.clone(),
                limits,
                cancel: cancel.clone(),
                work: request.work.clone(),
                cache: Arc::clone(&self.cache),
                calls: Arc::clone(&self.calls),
                supervisor: self.supervisor.clone(),
                cache_folder: self.cache_folder.clone(),
            };
            let waker = Arc::clone(cx.waker);
            let live = Arc::clone(&self.live);
            live.fetch_add(1, Ordering::AcqRel);
            let spawned = std::thread::Builder::new()
                .name("artifact".into())
                .spawn(move || {
                    let _live = LiveGuard(live);
                    let _ = sender.send(work(spec));
                    waker();
                });
            match spawned {
                Ok(_) => self.running.push(Job {
                    request,
                    cancel,
                    deadline: cx.now + limits.time + GRACE,
                    results,
                }),
                Err(err) => {
                    self.live.fetch_sub(1, Ordering::AcqRel);
                    self.finish(
                        request,
                        Err(ArtifactError::Provider(format!("could not start: {err}"))),
                    );
                    cx.mark(Invalidation::Artifacts);
                }
            }
        }
    }

    /// Record the outcome of one request.
    fn finish(&mut self, request: Request, outcome: Result<Done, ArtifactError>) {
        let disabled = &self.disabled;
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == request.artifact) else {
            return;
        };
        // A result from a module disabled meanwhile is dropped (EM-008).
        let from = match &outcome {
            Ok(Done::Inspected { provider, .. }) => Some(provider.to_string()),
            _ => entry.provider.as_ref().map(|(p, _)| p.clone()),
        };
        if let Some(module) = from
            .as_deref()
            .and_then(|p| p.split('/').next())
            .filter(|m| disabled.contains(*m))
        {
            entry.view = ArtifactView::Failed(format!("{module} is disabled"));
            entry.provider_id = None;
            return;
        }
        match (request.work, outcome) {
            // Released, or another one asked for, meanwhile: dropped.
            (Work::Picture { request, .. }, outcome) => {
                if matches!(outcome, Err(ArtifactError::Cancelled)) {
                    entry.picture.take_if(|(i, _)| *i == request.index);
                }
                if matches!(outcome, Ok(Done::Changed)) {
                    entry.stale = true;
                }
                if let Some((index, view)) = &mut entry.picture
                    && *index == request.index
                {
                    *view = match outcome {
                        Ok(Done::Picture(picture)) => PictureView::Ready(picture),
                        Ok(Done::Changed) => PictureView::Failed(
                            "the file changed after it was inspected; inspect it again".into(),
                        ),
                        Ok(_) => {
                            PictureView::Failed("the inspector answered something else".into())
                        }
                        Err(err) => PictureView::Failed(err.to_string()),
                    };
                }
            }
            (Work::Font { index, .. }, outcome) => {
                if matches!(outcome, Err(ArtifactError::Cancelled)) {
                    entry.font.take_if(|(i, _)| *i == index);
                }
                if matches!(outcome, Ok(Done::Changed)) {
                    entry.stale = true;
                }
                if let Some((of, view)) = &mut entry.font
                    && *of == index
                {
                    *view = match outcome {
                        Ok(Done::Font(file)) => FontView::Ready(file),
                        Ok(Done::Changed) => FontView::Failed(
                            "the file changed after it was inspected; inspect it again".into(),
                        ),
                        Ok(_) => FontView::Failed("the inspector answered something else".into()),
                        Err(err) => FontView::Failed(err.to_string()),
                    };
                }
            }
            (Work::Difference { other, .. }, outcome) => {
                if let Some((of, view)) = &mut entry.difference
                    && *of == other
                {
                    *view = match outcome {
                        Ok(Done::Difference(found)) => DifferenceView::Ready(found),
                        Ok(_) => DifferenceView::Failed("something else was answered".into()),
                        Err(err) => DifferenceView::Failed(err.to_string()),
                    };
                }
            }
            (
                Work::Inspect,
                Ok(Done::Inspected {
                    provider,
                    label,
                    content,
                    metadata,
                    inspection,
                }),
            ) => {
                entry.provider = Some((provider.to_string(), label));
                entry.provider_id = Some(provider);
                entry.content = Some(content);
                entry.metadata = metadata;
                entry.stale = false;
                entry.documents.clear();
                entry.forget_pictures();
                entry.view = ArtifactView::Ready(inspection);
            }
            (
                Work::Compile(compile),
                Ok(Done::Compiled {
                    metadata,
                    inspection,
                    document,
                }),
            ) => {
                entry.provider = Some((
                    compile.source.qualified(),
                    compile.source.provider.label().to_owned(),
                ));
                entry.provider_id = None;
                entry.content = None;
                entry.metadata = metadata;
                entry.stale = false;
                entry.documents.clear();
                entry.forget_pictures();
                entry
                    .documents
                    .push_back((document.key.clone(), DocumentView::Ready(document)));
                entry.view = ArtifactView::Ready(inspection);
            }
            (Work::Inspect | Work::Compile(_), Err(ArtifactError::Cancelled)) => {
                entry.view = ArtifactView::Cancelled;
            }
            (Work::Inspect | Work::Compile(_), Err(err)) => {
                entry.view = ArtifactView::Failed(err.to_string());
            }
            (Work::Inspect | Work::Compile(_), Ok(_)) => {
                entry.view = ArtifactView::Failed("the inspector answered something else".into());
            }
            (work, outcome) => {
                let key = work.document_key().unwrap_or_default().to_owned();
                let view = match outcome {
                    Ok(Done::Document(document)) => DocumentView::Ready(document),
                    Ok(Done::Changed) => {
                        entry.stale = true;
                        DocumentView::Failed(
                            "the artifact changed after it was inspected; inspect it again".into(),
                        )
                    }
                    Ok(_) => DocumentView::Failed("the inspector answered something else".into()),
                    Err(ArtifactError::Cancelled) => {
                        entry.documents.retain(|(k, _)| *k != key);
                        return;
                    }
                    Err(err) => DocumentView::Failed(err.to_string()),
                };
                if let Some((_, slot)) = entry.documents.iter_mut().find(|(k, _)| *k == key) {
                    *slot = view;
                }
            }
        }
    }

    /// Test hook: the number of provider calls made so far.
    #[cfg(any(test, feature = "testing"))]
    fn calls(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }

    /// Drop artifacts the caller may no longer read.
    fn retain_allowed(&mut self, cx: &mut Cx<'_>) {
        let denied: Vec<ArtifactId> = self
            .entries
            .iter()
            .filter(|e| !readable(cx, &e.path))
            .map(|e| e.id)
            .collect();
        for id in denied {
            self.close(cx, id);
        }
    }
}

struct LiveGuard(Arc<AtomicUsize>);

impl Drop for LiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Whether the person may read `path`: inside an open folder and allowed
/// by its access decision.
fn readable(cx: &Cx<'_>, path: &Path) -> bool {
    cx.access.roots.iter().any(|r| path.starts_with(r.root()))
        && cx
            .access
            .check(
                &crate::access::user(),
                crate::access::Request::new(INSPECT_ACCESS).at(path),
            )
            .is_ok()
}

impl Subsystem for ArtifactState {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        let mut changed = false;
        let mut finished = Vec::new();
        let mut index = 0;
        while index < self.running.len() {
            let job = &self.running[index];
            let outcome = match job.results.try_recv() {
                Ok(outcome) => Some(outcome),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(ArtifactError::Provider(
                    "the inspector stopped without an answer".into(),
                ))),
                Err(mpsc::TryRecvError::Empty) if cx.now >= job.deadline => {
                    // Overran its deadline: cancel it and drop its answer.
                    // The thread ends when the provider next checks its
                    // budget; until then it counts against MAX_JOBS.
                    job.cancel.cancel();
                    Some(Err(ArtifactError::TimedOut))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            match outcome {
                Some(outcome) => {
                    let job = self.running.swap_remove(index);
                    let outcome = if job.cancel.is_cancelled() && outcome.is_ok() {
                        Err(ArtifactError::Cancelled)
                    } else {
                        outcome
                    };
                    finished.push((job.request, outcome));
                }
                None => index += 1,
            }
        }
        for (request, outcome) in finished {
            self.finish(request, outcome);
            changed = true;
        }
        // Changes on disk make what is shown stale.
        if self
            .last_stale_check
            .is_none_or(|t| cx.now.saturating_duration_since(t) >= STALE_INTERVAL)
        {
            self.last_stale_check = Some(cx.now);
            for entry in &mut self.entries {
                let (Some((len, modified)), false) = (entry.metadata, entry.stale) else {
                    continue;
                };
                let now = std::fs::symlink_metadata(&entry.path)
                    .ok()
                    .filter(std::fs::Metadata::is_file)
                    .map(|m| (m.len(), m.modified().ok()));
                if now != Some((len, modified)) {
                    entry.stale = true;
                    changed = true;
                }
            }
        }
        if changed {
            cx.mark(Invalidation::Artifacts);
        }
        self.start(cx);
    }

    fn permission_changed(&mut self, cx: &mut Cx<'_>) {
        self.retain_allowed(cx);
    }

    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        self.retain_allowed(cx);
    }

    fn shutdown(&mut self) {
        self.queue.clear();
        for job in &self.running {
            job.cancel.cancel();
        }
        self.running.clear();
        self.supervisor.shutdown(Duration::from_millis(500));
    }
}

/// What a worker needs; everything is owned.
struct Spec {
    root: PathBuf,
    path: PathBuf,
    name: String,
    registry: Registry,
    limits: Limits,
    cancel: CancelToken,
    work: Work,
    cache: Arc<Mutex<Cache>>,
    calls: Arc<AtomicUsize>,
    supervisor: ide_process::Supervisor,
    cache_folder: PathBuf,
}

/// Read the artifact and run the provider. Runs on a worker thread.
fn work(spec: Spec) -> Result<Done, ArtifactError> {
    let started = Instant::now();
    let budget = Budget::new(spec.limits, spec.cancel.clone(), started);
    if let Work::Compile(compile) = &spec.work {
        return compile_listing(&spec, compile, &budget);
    }
    if let Work::Difference { old, new, .. } = &spec.work {
        let found = ide_artifacts::picture_difference(old, new, &budget)?;
        return Ok(Done::Difference(found.map(Arc::new)));
    }
    let (bytes, metadata) = read(&spec, &spec.path)?;
    budget.check()?;
    // Which provider: chosen by the start of the file, or the one that
    // inspected it.
    let (id, provider) = match &spec.work {
        Work::Inspect => {
            let head = &bytes[..bytes.len().min(Probe::HEAD)];
            let probe = Probe {
                name: &spec.name,
                head,
            };
            let picked = guarded("choosing an inspector", || {
                Ok(spec
                    .registry
                    .pick(&probe)
                    .map(|(h, p)| (h.id.clone(), Arc::clone(p))))
            })?;
            picked.ok_or_else(|| {
                ArtifactError::Unsupported("no installed inspector reads this kind of file".into())
            })?
        }
        Work::Compile(_) | Work::Difference { .. } => unreachable!("done above"),
        Work::Document { provider, .. }
        | Work::Tool { provider, .. }
        | Work::Picture { provider, .. }
        | Work::Font { provider, .. } => {
            let found = spec.registry.get(provider).cloned().ok_or_else(|| {
                ArtifactError::Unsupported(
                    "the inspector that read this artifact is no longer installed".into(),
                )
            })?;
            (provider.clone(), found)
        }
    };
    let companions = companions(&spec, provider.as_ref(), &budget)?;
    // The content is the artifact and its companions together: a rebuilt
    // `.pdb` beside the same `.dll` is new content.
    let content = {
        let mut size = bytes.len() as u64;
        let mut hash = crate::debug_requests::content_hash(bytes.as_ref());
        for (name, companion) in &companions {
            size += companion.len() as u64;
            hash = hash.rotate_left(17).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ crate::debug_requests::content_hash(name.as_bytes())
                ^ crate::debug_requests::content_hash(companion.as_ref()).rotate_left(29);
        }
        (size, hash)
    };
    let mut input = ArtifactInput::new(spec.name.clone(), bytes);
    input.companions = companions;
    match spec.work {
        Work::Compile(_) | Work::Difference { .. } => unreachable!("done above"),
        Work::Picture {
            request,
            content: expected,
            ..
        } => {
            if content != expected {
                return Ok(Done::Changed);
            }
            spec.calls.fetch_add(1, Ordering::AcqRel);
            let picture = guarded(provider.label(), || {
                provider.picture(&input, &request, &budget)
            })?;
            budget.check()?;
            picture
                .check(&request)
                .map_err(|e| provider_error(provider.label(), e))?;
            Ok(Done::Picture(Arc::new(picture)))
        }
        Work::Font {
            index,
            content: expected,
            ..
        } => {
            if content != expected {
                return Ok(Done::Changed);
            }
            spec.calls.fetch_add(1, Ordering::AcqRel);
            let file = guarded(provider.label(), || {
                provider.font_file(&input, index, &budget)
            })?;
            budget.check()?;
            if file.len() as u64 > budget.limits.max_input_bytes {
                let why = ArtifactError::Limit("the font file is too large".into());
                return Err(provider_error(provider.label(), why));
            }
            Ok(Done::Font(file))
        }
        Work::Inspect => {
            let key = (id.clone(), content);
            let cached = lock(&spec.cache)
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| Arc::clone(v));
            let inspection = match cached {
                Some(inspection) => inspection,
                None => {
                    spec.calls.fetch_add(1, Ordering::AcqRel);
                    let inspection =
                        guarded(provider.label(), || provider.inspect(&input, &budget))?;
                    budget.check()?;
                    inspection
                        .check(&spec.limits)
                        .map_err(|e| provider_error(provider.label(), e))?;
                    let inspection = Arc::new(inspection);
                    let mut cache = lock(&spec.cache);
                    cache.retain(|(k, _)| *k != key);
                    let kept = (key, Arc::clone(&inspection));
                    crate::bounded::push(&mut cache, CACHE_ENTRIES, kept);
                    inspection
                }
            };
            Ok(Done::Inspected {
                provider: id,
                label: provider.label().to_owned(),
                content,
                metadata,
                inspection,
            })
        }
        Work::Document {
            key,
            content: expected,
            ..
        } => {
            if content != expected {
                return Ok(Done::Changed);
            }
            spec.calls.fetch_add(1, Ordering::AcqRel);
            let document = guarded(provider.label(), || {
                provider.document(&input, &key, &budget)
            })?;
            budget.check()?;
            if document.key != key {
                return Err(ArtifactError::Provider(format!(
                    "{} answered another document",
                    provider.label()
                )));
            }
            document
                .check(&spec.limits)
                .map_err(|e| provider_error(provider.label(), e))?;
            Ok(Done::Document(Arc::new(document)))
        }
        Work::Tool {
            key,
            content: expected,
            title,
            provenance,
            request,
            program,
            env,
            ..
        } => {
            if content != expected {
                return Ok(Done::Changed);
            }
            let tool = ToolRun {
                cache_folder: &spec.cache_folder,
                supervisor: &spec.supervisor,
                root: &spec.root,
                limits: &spec.limits,
                budget: &budget,
                cancel: &spec.cancel,
                holder: ide_process::Holder::Person,
            };
            let (text, truncated) = tool.run(&input, &request, &program, &env)?;
            let document = VirtualDocument {
                key,
                title,
                language: request.language.clone(),
                text,
                provenance,
                mappings: Vec::new(),
                unmapped: Some(format!(
                    "{} does not say which source line each line came from",
                    request.tool
                )),
                truncated,
                addresses: Vec::new(),
            };
            document
                .check(&spec.limits)
                .map_err(|e| provider_error(&request.tool, e))?;
            Ok(Done::Document(Arc::new(document)))
        }
    }
}

/// Compile the listing on a worker thread: the compiler reads the
/// source where it is and writes the listing to its standard output, in
/// a private working folder.
fn compile_listing(spec: &Spec, compile: &Compile, budget: &Budget) -> Result<Done, ArtifactError> {
    let metadata = std::fs::symlink_metadata(&spec.path)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .map(|m| (m.len(), m.modified().ok()))
        .ok_or_else(|| ArtifactError::NotFound(spec.path.display().to_string()))?;
    let dir = crate::tool_runs::private_folder(&spec.cache_folder, "sorite-listing-")
        .map_err(|e| ArtifactError::Provider(format!("could not make a temporary folder: {e}")))?;
    let tool = ToolRun {
        cache_folder: &spec.cache_folder,
        supervisor: &spec.supervisor,
        root: &spec.root,
        limits: &spec.limits,
        budget,
        cancel: &spec.cancel,
        holder: compile.holder,
    };
    let (text, truncated) = tool.capture(
        &compile.tool,
        &compile.program,
        compile.args.clone(),
        dir.path(),
        &compile.env,
        &compile.prefixes,
    )?;
    budget.check()?;
    let provider = &compile.source.provider;
    let (inspection, document) = guarded(provider.label(), || {
        provider.read(
            &compile.request,
            ide_artifacts::ListingOutput {
                text,
                truncated,
                title: compile.title.clone(),
                facts: compile.facts.clone(),
            },
            &spec.limits,
        )
    })?;
    if document.key != ide_artifacts::LISTING_KEY {
        return Err(ArtifactError::Provider(format!(
            "{} answered another document",
            provider.label()
        )));
    }
    inspection
        .check(&spec.limits)
        .map_err(|e| provider_error(&compile.tool, e))?;
    document
        .check(&spec.limits)
        .map_err(|e| provider_error(&compile.tool, e))?;
    Ok(Done::Compiled {
        metadata: Some(metadata),
        inspection: Arc::new(inspection),
        document: Arc::new(document),
    })
}

/// A line of an artifact's virtual document made from a source line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactLine {
    pub artifact: ArtifactId,
    pub document: String,
    pub line: u32,
    /// False when it is the nearest earlier source line instead.
    pub exact: bool,
}

/// At most this many trailing parts of a recorded path are tried.
const MAX_SUFFIX_PARTS: usize = 8;

/// Where a recorded source path may be inside an open folder, best first:
/// the path itself when absolute, then its trailing parts (longest first,
/// so `src/Lib.cs` beats `Lib.cs`) under each conventional source folder.
/// Build machines record their own absolute paths (`/src/app/Lib.cs`,
/// `C:\\build\\app\\Lib.cs`), which only a suffix can match.
fn source_candidates(path: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if path.is_absolute() {
        out.push(path.to_path_buf());
    }
    let text = path.to_string_lossy();
    let parts: Vec<&str> = text
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != "." && !p.ends_with(':'))
        .collect();
    if parts.contains(&"..") {
        return out;
    }
    let longest = parts.len().min(MAX_SUFFIX_PARTS);
    for take in (1..=longest).rev() {
        let suffix: PathBuf = parts[parts.len() - take..].iter().collect();
        for folder in SOURCE_FOLDERS {
            let candidate = Path::new(folder).join(&suffix);
            if !out.contains(&candidate) {
                out.push(candidate);
            }
        }
    }
    out
}

/// `path` with `.` and `..` resolved as text (`..` at the top is dropped).
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// At most this many companion files are read beside an artifact.
const MAX_COMPANIONS: usize = 4;

/// Read the files beside the artifact that the provider asks for, when
/// they exist, under the same rules and limits as the artifact itself.
#[allow(clippy::type_complexity)]
fn companions(
    spec: &Spec,
    provider: &dyn ArtifactProvider,
    budget: &Budget,
) -> Result<Vec<(String, Arc<[u8]>)>, ArtifactError> {
    let names = guarded(provider.label(), || Ok(provider.companions(&spec.name)))?;
    let Some(folder) = spec.path.parent() else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for name in names.into_iter().take(MAX_COMPANIONS) {
        // A bare file name beside the artifact, nothing else.
        if name.is_empty()
            || name.contains(['/', '\\'])
            || name == "."
            || name == ".."
            || name.eq_ignore_ascii_case(&spec.name)
        {
            continue;
        }
        budget.check()?;
        match read(spec, &folder.join(&name)) {
            Ok((bytes, _)) => found.push((name, bytes)),
            Err(ArtifactError::NotFound(_)) => {}
            Err(ArtifactError::Cancelled) => return Err(ArtifactError::Cancelled),
            // A companion that cannot be read is treated as missing; the
            // provider says what that costs (for example no source lines).
            Err(_) => {}
        }
    }
    Ok(found)
}

/// An external tool run on a private copy of the artifact.
struct ToolRun<'a> {
    cache_folder: &'a Path,
    supervisor: &'a ide_process::Supervisor,
    root: &'a Path,
    limits: &'a Limits,
    budget: &'a Budget,
    cancel: &'a CancelToken,
    holder: ide_process::Holder,
}

impl ToolRun<'_> {
    fn run(
        &self,
        input: &ArtifactInput,
        request: &ToolRequest,
        program: &Path,
        env: &[(String, String)],
    ) -> Result<(String, bool), ArtifactError> {
        let failed = |what: &str, e: std::io::Error| {
            ArtifactError::Provider(format!("{}: {what}: {e}", request.tool))
        };
        // The tool sees a copy in a private folder, never the workspace.
        let dir = crate::tool_runs::private_folder(self.cache_folder, "sorite-artifact-")
            .map_err(|e| failed("could not make a temporary folder", e))?;
        let name = safe_file_name(&input.name);
        let copy = dir.path().join(&name);
        std::fs::write(&copy, &input.bytes)
            .map_err(|e| failed("could not copy the artifact", e))?;
        for (companion, bytes) in &input.companions {
            let path = dir.path().join(safe_file_name(companion));
            std::fs::write(&path, bytes).map_err(|e| failed("could not copy a companion", e))?;
        }
        let args = request
            .args
            .iter()
            .map(|a| match a {
                ToolArg::Text(t) => std::ffi::OsString::from(t),
                ToolArg::Input => copy.clone().into_os_string(),
            })
            .collect();
        self.capture(
            &request.tool,
            program,
            args,
            dir.path(),
            env,
            &["DOTNET_".to_owned(), "JAVA_".to_owned()],
        )
    }

    /// Run `program` in `cwd` and capture its standard output, bounded by
    /// the document limit, the budget's time and the cancel token.
    fn capture(
        &self,
        tool: &str,
        program: &Path,
        args: Vec<std::ffi::OsString>,
        cwd: &Path,
        env: &[(String, String)],
        prefixes: &[String],
    ) -> Result<(String, bool), ArtifactError> {
        let mut process = ide_process::ProcessSpec::new(
            program,
            cwd,
            ide_process::Owner {
                workspace: self.root.to_path_buf(),
                provider: format!("artifacts.{tool}"),
                operation: 0,
            },
        )
        .args(args)
        .held_by(self.holder);
        process.env_policy = ide_process::EnvPolicy::Minimal;
        process.inherit_prefixes = prefixes.to_vec();
        process.env = env.iter().map(|(k, v)| (k.into(), v.into())).collect();
        let limit = self.limits.max_document_bytes;
        process.stdout = ide_process::OutputMode::Capture { limit };
        process.stderr_lines = 12;
        let left = self.budget.remaining();
        process.deadline = Some(left);
        let handle = self
            .supervisor
            .spawn(process, None)
            .map_err(|e| ArtifactError::Provider(format!("could not run {tool}: {e}")))?;
        let report = loop {
            if let Some(report) = handle.wait_timeout(Duration::from_millis(50)) {
                break report;
            }
            if self.cancel.is_cancelled() {
                handle.kill();
                return Err(ArtifactError::Cancelled);
            }
        };
        match report.reason {
            ide_process::ExitReason::DeadlineExceeded => return Err(ArtifactError::TimedOut),
            ide_process::ExitReason::Killed => return Err(ArtifactError::Cancelled),
            ide_process::ExitReason::LimitExceeded => {
                return Err(ArtifactError::Limit(report.status.clone()));
            }
            ide_process::ExitReason::Exited => {}
        }
        if !report.success {
            let detail = report
                .stderr_tail
                .iter()
                .map(|l| l.trim())
                .find(|l| !l.is_empty())
                .unwrap_or(&report.status)
                .to_owned();
            return Err(ArtifactError::Provider(format!(
                "{tool} failed ({}): {detail}",
                report.status
            )));
        }
        let mut text = String::from_utf8_lossy(&report.stdout).into_owned();
        let mut truncated = report.stdout_truncated;
        if text.len() > limit {
            let mut cut = limit;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            truncated = true;
        }
        if truncated {
            // Never end inside a line.
            if let Some(end) = text.rfind('\n') {
                text.truncate(end + 1);
            }
        }
        Ok((text, truncated))
    }
}

/// A file name safe to create in a private folder (no separators, no
/// leading dot tricks), keeping the extension the tool may look at.
fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim_start_matches('.');
    if cleaned.is_empty() {
        "artifact".into()
    } else {
        cleaned.chars().take(128).collect()
    }
}

/// Read the file inside its folder: no link is followed anywhere on the
/// path, special files are refused, the size is bounded.
#[allow(clippy::type_complexity)]
fn read(
    spec: &Spec,
    path: &Path,
) -> Result<(Arc<[u8]>, Option<(u64, Option<SystemTime>)>), ArtifactError> {
    use crate::workspace_fs::{AccessError, WorkspaceFs};
    let limit = usize::try_from(spec.limits.max_input_bytes).unwrap_or(usize::MAX);
    let failed = |e: AccessError| match e {
        AccessError::TooLarge { .. } => ArtifactError::Limit(format!(
            "the file is larger than {} MiB",
            spec.limits.max_input_bytes / (1024 * 1024)
        )),
        AccessError::Cancelled => ArtifactError::Cancelled,
        AccessError::NotFound => ArtifactError::NotFound("the file no longer exists".into()),
        other => ArtifactError::Unsupported(format!("the file cannot be read: {other}")),
    };
    let files = WorkspaceFs::open(&spec.root).map_err(failed)?;
    let rel = files.relative(path).map_err(failed)?;
    let cancel = spec.cancel.clone();
    let bytes = files
        .read(&rel, limit, &move || cancel.is_cancelled())
        .map_err(failed)?;
    let metadata = std::fs::symlink_metadata(files.join(&rel))
        .ok()
        .map(|m| (m.len(), m.modified().ok()));
    Ok((Arc::from(bytes), metadata))
}

/// `text` cut at a char boundary within `max` bytes, marked when cut.
fn bounded(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n[cut at the size limit]\n");
    }
    text
}

fn lock(cache: &Mutex<Cache>) -> std::sync::MutexGuard<'_, Cache> {
    cache.lock().unwrap_or_else(|p| p.into_inner())
}

/// Run provider code; a panic is the provider's failure, never the host's.
fn guarded<T>(
    label: &str,
    f: impl FnOnce() -> Result<T, ArtifactError>,
) -> Result<T, ArtifactError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_| {
        ArtifactError::Provider(format!("{label} failed unexpectedly (it panicked)"))
    })?
}

fn provider_error(label: &str, error: ArtifactError) -> ArtifactError {
    match error {
        ArtifactError::Provider(reason) => {
            ArtifactError::Provider(format!("{label} answered out of bounds: {reason}"))
        }
        other => other,
    }
}

/// Folders searched for a source path an artifact records relatively.
const SOURCE_FOLDERS: &[&str] = &[
    "",
    "src/main/java",
    "src/main/kotlin",
    "src/main/scala",
    "src",
];

impl Ide {
    /// Live processes this subsystem started, with their owners (read by
    /// the resource monitor).
    pub(crate) fn artifact_supervisor(&self) -> ide_process::Supervisor {
        self.artifacts.supervisor.clone()
    }

    /// Inspect the artifact at `path` (a file inside an open folder). The
    /// inspection runs in the background; read its state with
    /// [`Ide::artifact`]. Opening a path already open returns its id and
    /// inspects it again only when it is stale or did not succeed.
    pub fn inspect_artifact(&mut self, path: &Path) -> Result<ArtifactId, String> {
        if path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err("the path must not contain `..`".into());
        }
        let (root, path) = self
            .owner_root_respelled(path)
            .map(|(w, p)| (w.root().to_path_buf(), p))
            .ok_or("the file is outside the open folders")?;
        self.check(
            &crate::access::user(),
            crate::access::Request::new(INSPECT_ACCESS).at(&path),
        )
        .map_err(|e| crate::access::reason(&e))?;
        let parts = self.parts(Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        let shown = path.clone();
        let id = artifacts.open(&mut cx, root, path)?;
        // An image opens at once, like a text.
        let quiet = self.opens_as_picture(&shown) || self.opens_as_font(&shown);
        if !quiet && self.artifacts.entry(id).is_some_and(ArtifactEntry::busy) {
            self.notify_artifact(id);
        }
        Ok(id)
    }

    pub(crate) fn notify_artifact(&mut self, id: ArtifactId) {
        let Some(entry) = self.artifacts.entry(id) else {
            return;
        };
        let mut spec = crate::notifications::NotificationSpec::new(
            crate::notifications::NotificationLevel::Info,
            crate::notifications::NotificationSource::Subsystem("artifacts"),
            if entry.listing.is_some() {
                format!("Compiling {}", entry.name)
            } else {
                format!("Inspecting {}", entry.name)
            },
            "Running",
        );
        spec.progress = Some(crate::notifications::NotificationProgress {
            fraction: None,
            cancellable: true,
            steps: Vec::new(),
        });
        spec.awaited = true;
        spec.key = Some(format!("artifact:{}", id.0));
        self.notify_operation(spec, Some(crate::notifications::Operation::Artifact(id)));
    }

    /// Inspect an open artifact again (after it changed or failed).
    /// A listing is compiled again.
    pub fn refresh_artifact(&mut self, id: ArtifactId) -> Result<(), String> {
        let (path, listing) = self
            .artifacts
            .entry(id)
            .map(|e| (e.path.clone(), e.listing.clone()))
            .ok_or("no such artifact")?;
        if let Some(request) = listing {
            return self.generate_listing(&path, request).map(|_| ());
        }
        self.check(
            &crate::access::user(),
            crate::access::Request::new(INSPECT_ACCESS).at(&path),
        )
        .map_err(|e| crate::access::reason(&e))?;
        let parts = self.parts(Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        artifacts.reinspect(&mut cx, id)?;
        self.notify_artifact(id);
        Ok(())
    }

    /// Open artifacts, oldest first.
    pub fn artifacts(&self) -> &[ArtifactEntry] {
        &self.artifacts.entries
    }

    pub fn artifact(&self, id: ArtifactId) -> Option<&ArtifactEntry> {
        self.artifacts.entry(id)
    }

    /// Cancel waiting and running work for `id`.
    pub fn cancel_artifact(&mut self, id: ArtifactId) -> bool {
        let parts = self.parts(Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        artifacts.cancel(&mut cx, id)
    }

    /// Cancel the work of every artifact; whether there was any.
    pub fn cancel_artifacts(&mut self) -> bool {
        let ids: Vec<ArtifactId> = self
            .artifacts
            .entries
            .iter()
            .filter(|e| e.busy())
            .map(|e| e.id)
            .collect();
        let mut any = false;
        for id in ids {
            any |= self.cancel_artifact(id);
        }
        any
    }

    pub fn close_artifact(&mut self, id: ArtifactId) -> bool {
        let parts = self.parts(Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        artifacts.close(&mut cx, id)
    }

    /// Build the read-only virtual document `key` of an inspected
    /// artifact in the background; read it with
    /// [`ArtifactEntry::document`].
    pub fn open_artifact_document(&mut self, id: ArtifactId, key: &str) -> Result<(), String> {
        let path = self
            .artifacts
            .entry(id)
            .map(|e| e.path.clone())
            .ok_or("no such artifact")?;
        self.check(
            &crate::access::user(),
            crate::access::Request::new(INSPECT_ACCESS).at(&path),
        )
        .map_err(|e| crate::access::reason(&e))?;
        // A document made by an external tool: the tool runs only where
        // programs may run, and only once the toolchain service finds it.
        let request = self.artifacts.listed_tool(id, key);
        let tool = match request {
            None => None,
            Some(request) => match self.artifact_tool(&path, &request) {
                Ok(tool) => Some(tool),
                Err(why) => {
                    let parts = self.parts(Instant::now());
                    let (mut cx, artifacts) = (parts.cx, parts.artifacts);
                    artifacts.fail_document(&mut cx, id, key, why);
                    return Ok(());
                }
            },
        };
        let parts = self.parts(Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        artifacts.open_document(&mut cx, id, key, tool)
    }

    /// Draw picture `index` of an inspected artifact in the background, at
    /// most `max_side` pixels wide and high; read it with
    /// [`ArtifactEntry::picture`]. It takes the place of the one before.
    pub fn open_artifact_picture(
        &mut self,
        id: ArtifactId,
        index: usize,
        max_side: u32,
    ) -> Result<(), String> {
        let path = self
            .artifacts
            .entry(id)
            .map(|e| e.path.clone())
            .ok_or("no such artifact")?;
        self.check(
            &crate::access::user(),
            crate::access::Request::new(INSPECT_ACCESS).at(&path),
        )
        .map_err(|e| crate::access::reason(&e))?;
        let parts = self.parts(Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        artifacts.open_picture(&mut cx, id, index, max_side)
    }

    /// Make the plain file of font `index` in the background, for a text
    /// engine to draw with; read it with [`ArtifactEntry::font`].
    pub fn open_artifact_font(&mut self, id: ArtifactId, index: u32) -> Result<(), String> {
        let path = self
            .artifacts
            .entry(id)
            .map(|e| e.path.clone())
            .ok_or("no such artifact")?;
        self.check(
            &crate::access::user(),
            crate::access::Request::new(INSPECT_ACCESS).at(&path),
        )
        .map_err(|e| crate::access::reason(&e))?;
        let parts = self.parts(Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        artifacts.open_font(&mut cx, id, index)
    }

    /// Nobody looks at the picture or the font of `id` any more: free its
    /// bytes. The inspection stays.
    pub fn release_artifact_picture(&mut self, id: ArtifactId) {
        let parts = self.parts(Instant::now());
        parts.artifacts.release_picture(id);
    }

    /// Compare the pictures of two artifacts, both drawn, in the
    /// background; read the answer with [`ArtifactEntry::difference`] of
    /// `new`.
    pub fn compare_artifact_pictures(
        &mut self,
        old: ArtifactId,
        new: ArtifactId,
    ) -> Result<(), String> {
        let parts = self.parts(Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        artifacts.compare_pictures(&mut cx, old, new)
    }

    /// The program and environment for `request`, or why it cannot run.
    fn artifact_tool(
        &self,
        path: &Path,
        request: &ToolRequest,
    ) -> Result<(PathBuf, Vec<(String, String)>), String> {
        self.authorize_in(crate::trust::Permission::WorkspaceExecution, path)
            .map_err(|why| {
                format!(
                    "{} runs a program, which this workspace may not do yet: {why}",
                    request.tool
                )
            })?;
        let (installation, env) = self
            .resolve_service_tool(
                &request.tool,
                ide_toolchains::requirements::Constraint::Any,
                "artifact inspection",
            )
            .map_err(|why| format!("{}\n\n{why}", request.missing))?;
        Ok((installation.executable, env))
    }

    /// Where line `line` (1-based) of document `key` leads.
    pub fn artifact_target(
        &self,
        id: ArtifactId,
        key: &str,
        line: u32,
    ) -> Result<ArtifactTarget, String> {
        let entry = self.artifacts.entry(id).ok_or("no such artifact")?;
        let Some(DocumentView::Ready(document)) = entry.document(key) else {
            return Err("the document is not open".into());
        };
        Ok(match document.mapping(line) {
            Some(mapping) => self.resolve_mapping(&mapping.target, entry.path.parent()),
            None => ArtifactTarget::Unmapped(
                document
                    .unmapped
                    .clone()
                    .unwrap_or_else(|| "this line has no recorded source".into()),
            ),
        })
    }

    /// Where symbol `index` of the inspection leads.
    pub fn artifact_symbol_target(
        &self,
        id: ArtifactId,
        index: usize,
    ) -> Result<ArtifactTarget, String> {
        let inspection = self
            .artifacts
            .entry(id)
            .and_then(ArtifactEntry::inspection)
            .ok_or("the artifact has not been inspected")?;
        let symbol = inspection.symbols.get(index).ok_or("no such symbol")?;
        Ok(match &symbol.document {
            Some(key) => ArtifactTarget::Document {
                key: key.clone(),
                line: symbol.line.unwrap_or(1),
            },
            None => ArtifactTarget::Unmapped(
                symbol
                    .unmapped
                    .clone()
                    .unwrap_or_else(|| "no document shows this symbol".into()),
            ),
        })
    }

    /// A recorded source path, found inside the open folders without
    /// following links, or unmapped. A relative path is tried first from
    /// `base`, the artifact's folder (a source map's `../src/app.ts`).
    fn resolve_mapping(&self, target: &MappingTarget, base: Option<&Path>) -> ArtifactTarget {
        let (path, line) = match target {
            MappingTarget::Document { key, line } => {
                return ArtifactTarget::Document {
                    key: key.clone(),
                    line: *line,
                };
            }
            MappingTarget::Source { path, line } => (Path::new(path), *line),
        };
        for root in self.roots() {
            let Ok(files) = crate::workspace_fs::WorkspaceFs::open(root.root()) else {
                continue;
            };
            let beside = base
                .filter(|_| path.is_relative())
                .map(|b| lexical(&b.join(path)));
            for candidate in beside.into_iter().chain(source_candidates(path)) {
                let Ok(rel) = files.relative(&candidate) else {
                    continue;
                };
                if files.check_file(&rel) == Ok(true) {
                    let found = files.join(&rel);
                    if self
                        .check(
                            &crate::access::user(),
                            crate::access::Request::new(INSPECT_ACCESS).at(&found),
                        )
                        .is_ok()
                    {
                        return ArtifactTarget::Source { path: found, line };
                    }
                }
            }
        }
        ArtifactTarget::Unmapped(format!(
            "the source {} is not in the open folders",
            path.display()
        ))
    }

    /// The document and line that show machine-code `address` of
    /// artifact `id`: the debugger's current instruction (its address
    /// minus the module's load bias). The line is `None` until the
    /// document is open; open it and ask again. `None` when no range of
    /// the inspection holds the address.
    pub fn artifact_address(&self, id: ArtifactId, address: u64) -> Option<(String, Option<u32>)> {
        let entry = self.artifacts.entry(id)?;
        let inspection = entry.inspection()?;
        let range = inspection
            .ranges
            .iter()
            .find(|r| r.start <= address && address < r.end)?;
        let line = match entry.document(&range.document) {
            Some(DocumentView::Ready(document)) => {
                let i = document.addresses.partition_point(|(_, a)| *a <= address);
                i.checked_sub(1).map(|i| document.addresses[i].0)
            }
            _ => None,
        };
        Some((range.document.clone(), line))
    }

    /// Lines of open-able artifact documents made from line `line`
    /// (1-based) of the source file `source`: going from source to the
    /// compiled code. Exact lines first; otherwise the nearest earlier
    /// line of the same file. Bounded.
    pub fn artifact_lines_for_source(&self, source: &Path, line: u32) -> Vec<ArtifactLine> {
        let Some(file_name) = source.file_name().and_then(|n| n.to_str()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in &self.artifacts.entries {
            let Some(inspection) = entry.inspection() else {
                continue;
            };
            // Recorded paths are few (one per source file): resolve each
            // once, and only those with the same file name.
            let mut same: Vec<&str> = Vec::new();
            let mut other: Vec<&str> = Vec::new();
            let mut best: Vec<&SourceAnchor> = Vec::new();
            let mut nearest: Option<&SourceAnchor> = None;
            for anchor in &inspection.anchors {
                let recorded = anchor.path.as_str();
                let matches = if same.contains(&recorded) {
                    true
                } else if other.contains(&recorded) {
                    false
                } else {
                    let named = recorded
                        .rsplit(['/', '\\'])
                        .next()
                        .is_some_and(|n| n.eq_ignore_ascii_case(file_name));
                    let resolved = named
                        && matches!(
                            self.resolve_mapping(
                                &MappingTarget::Source {
                                    path: recorded.to_owned(),
                                    line: anchor.line,
                                },
                                entry.path.parent()
                            ),
                            ArtifactTarget::Source { ref path, .. } if path == source
                        );
                    if resolved {
                        same.push(recorded);
                    } else if other.len() < MAX_HITS {
                        other.push(recorded);
                    }
                    resolved
                };
                if !matches {
                    continue;
                }
                if anchor.line == line {
                    best.push(anchor);
                } else if anchor.line < line && nearest.is_none_or(|n| n.line < anchor.line) {
                    nearest = Some(anchor);
                }
            }
            if best.is_empty() {
                best.extend(nearest);
            }
            for anchor in best {
                if out.len() >= MAX_HITS {
                    return out;
                }
                out.push(ArtifactLine {
                    artifact: entry.id,
                    document: anchor.document.clone(),
                    line: anchor.document_line,
                    exact: anchor.line == line,
                });
            }
        }
        out
    }

    /// Symbols of every inspected artifact whose name is `name`, or ends
    /// with `.name` / `::name` / `/name` (go to a definition inside a
    /// compiled dependency). Bounded.
    pub fn find_artifact_symbol(&self, name: &str) -> Vec<(ArtifactId, usize)> {
        if name.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for entry in &self.artifacts.entries {
            let Some(inspection) = entry.inspection() else {
                continue;
            };
            for (index, symbol) in inspection.symbols.iter().enumerate() {
                let full = symbol.name.as_str();
                let hit = full == name
                    || full.strip_suffix(name).is_some_and(|head| {
                        head.ends_with('.') || head.ends_with("::") || head.ends_with('/')
                    });
                if hit {
                    out.push((entry.id, index));
                    if out.len() >= MAX_HITS {
                        return out;
                    }
                }
            }
        }
        out
    }

    /// Symbols, then tree nodes, whose name contains `query`.
    pub fn artifact_search(&self, id: ArtifactId, query: &str) -> Vec<Hit> {
        self.artifacts
            .entry(id)
            .and_then(ArtifactEntry::inspection)
            .map(|i| ide_artifacts::search(i, query, MAX_HITS))
            .unwrap_or_default()
    }

    /// Lines of an open virtual document that contain `query`.
    pub fn artifact_document_search(&self, id: ArtifactId, key: &str, query: &str) -> Vec<Hit> {
        match self.artifacts.entry(id).and_then(|e| e.document(key)) {
            Some(DocumentView::Ready(document)) => {
                ide_artifacts::search_document(document, query, MAX_HITS)
            }
            _ => Vec::new(),
        }
    }

    /// What differs between two inspected artifacts.
    pub fn compare_artifacts(
        &self,
        old: ArtifactId,
        new: ArtifactId,
    ) -> Result<Comparison, String> {
        let get = |id| {
            self.artifacts
                .entry(id)
                .and_then(ArtifactEntry::inspection)
                .ok_or("both artifacts must be inspected first")
        };
        Ok(ide_artifacts::compare(
            get(old)?,
            get(new)?,
            MAX_DIFFERENCES,
        ))
    }

    /// Register an artifact provider: the path built-in providers take.
    /// Refused (false) for another contract version or a duplicate id.
    pub fn register_artifact_provider(&mut self, registration: Registration) -> bool {
        let added = self.artifacts.registry.register(registration.clone());
        if added {
            self.artifacts.registered.push(registration);
        }
        if added {
            self.mark(Invalidation::Registry {
                registry: crate::contracts::RegistryKind::Providers,
            });
        }
        added
    }

    /// Registered artifact providers: qualified id and label, in the order
    /// they are asked.
    pub fn artifact_providers(&self) -> Vec<(String, String)> {
        self.artifacts
            .registry
            .headers()
            .filter_map(|h| {
                self.artifacts
                    .registry
                    .get(&h.id)
                    .map(|p| (h.id.to_string(), p.label().to_owned()))
            })
            .collect()
    }

    /// Replace the bounds of later inspections (tests use small ones).
    #[cfg(any(test, feature = "testing"))]
    pub fn set_artifact_limits(&mut self, limits: Limits) {
        self.artifacts.limits = limits;
    }

    /// Provider calls made so far (a cached inspection makes none).
    #[cfg(any(test, feature = "testing"))]
    pub fn artifact_provider_calls(&self) -> usize {
        self.artifacts.calls()
    }

    /// Context source `sorite.context.artifact`: an inspection's summary,
    /// or one virtual document labelled with how its text came to be.
    pub(crate) fn artifact_source(
        &self,
        request: &ide_ai::host::ContextRequest,
    ) -> Result<ide_ai::host::ContextItem, ide_ai::host::HostError> {
        use ide_ai::host::{ContextItem, ContextRequest, HostError};
        let ContextRequest::Artifact { artifact, document } = request else {
            return Err(HostError::Unavailable(
                "this context source does not answer that request".into(),
            ));
        };
        let entry = self
            .artifacts
            .entry(ArtifactId(*artifact))
            .ok_or_else(|| HostError::Unavailable("that artifact is not open".into()))?;
        self.share_path(&entry.path)?;
        let inspection = entry
            .inspection()
            .ok_or_else(|| HostError::Unavailable("the artifact has not been inspected".into()))?;
        let stale = if entry.stale {
            "Note: the file changed after this inspection.\n"
        } else {
            ""
        };
        let (title, language, text) = match document {
            None => {
                let mut text = format!("{stale}{} {}\n", inspection.kind, entry.name);
                for (name, value) in &inspection.summary {
                    text.push_str(&format!("{name}: {value}\n"));
                }
                for symbol in inspection.symbols.iter().take(200) {
                    text.push_str(&format!("{} {}\n", symbol.kind, symbol.name));
                }
                (entry.name.clone(), "artifact-summary".to_owned(), text)
            }
            Some(key) => {
                let Some(DocumentView::Ready(doc)) = entry.document(key) else {
                    return Err(HostError::Unavailable("that document is not open".into()));
                };
                let text = format!(
                    "{stale}[{} text from {}]\n{}",
                    doc.provenance.label(),
                    entry.name,
                    doc.text
                );
                (
                    doc.title.clone(),
                    doc.language.clone().unwrap_or_else(|| "text".into()),
                    text,
                )
            }
        };
        let text = bounded(text, MAX_CONTEXT_BYTES);
        Ok(ContextItem {
            file_name: Some(title),
            path: None,
            language,
            text,
            revision: entry.content.map_or(0, |(_, hash)| hash),
            lines: None,
        })
    }

    /// Bring an inspection's notification up to date.
    pub(crate) fn sync_artifact_notification(
        &mut self,
        id: crate::notifications::NotificationId,
        artifact: ArtifactId,
    ) {
        use crate::notifications::NotificationLevel;
        let Some(entry) = self.artifacts.entry(artifact) else {
            self.finish_notification(id, NotificationLevel::Info, "Closed");
            return;
        };
        let (level, text) = match &entry.view {
            ArtifactView::Queued | ArtifactView::Inspecting => return,
            ArtifactView::Ready(i) if i.truncated => (
                NotificationLevel::Warning,
                format!("{}: partly listed (a limit was reached)", i.kind),
            ),
            ArtifactView::Ready(i) => (NotificationLevel::Success, i.kind.clone()),
            ArtifactView::Failed(why) => (NotificationLevel::Error, why.clone()),
            ArtifactView::Cancelled => (NotificationLevel::Info, "Cancelled".into()),
        };
        self.finish_notification(id, level, &text);
    }
}
