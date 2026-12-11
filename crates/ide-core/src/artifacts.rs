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
    DocumentEntry, Hit, INSPECT_ACCESS, Inspection, Limits, Mapping, MappingTarget, MetaNode,
    Probe, Provenance, Registration, Registry, VirtualDocument,
};

use crate::Ide;
use crate::access::CancelToken;
use crate::contracts::QualifiedId;
use crate::invalidations::Invalidation;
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
/// Longest context shared from one artifact.
const MAX_CONTEXT_BYTES: usize = 256 * 1024;
/// How long a worker may overrun its deadline before it is abandoned.
const GRACE: Duration = Duration::from_secs(2);
/// How often open artifacts are checked for changes on disk.
const STALE_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ArtifactId(pub u64);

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
}

impl ArtifactEntry {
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
    pub(crate) fn new() -> Self {
        Self {
            registry: Registry::new(vec![Registration::built_in(Arc::new(
                ide_artifacts::ArchiveProvider::new(),
            ))]),
            limits: Limits::default(),
            entries: Vec::new(),
            queue: VecDeque::new(),
            running: Vec::new(),
            cache: Arc::new(Mutex::new(VecDeque::new())),
            live: Arc::new(AtomicUsize::new(0)),
            next: 0,
            last_stale_check: None,
            calls: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn entry_mut(&mut self, id: ArtifactId) -> Option<&mut ArtifactEntry> {
        self.entries.iter_mut().find(|e| e.id == id)
    }

    fn entry(&self, id: ArtifactId) -> Option<&ArtifactEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Open (or re-inspect) `path`, already checked by the caller.
    fn open(
        &mut self,
        cx: &mut Cx<'_>,
        root: PathBuf,
        path: PathBuf,
    ) -> Result<ArtifactId, String> {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.path == path) {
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
        });
        self.queue.push_back(Request {
            artifact: id,
            work: Work::Inspect,
        });
        cx.mark(Invalidation::Artifacts);
        self.start(cx);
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
        if entry.busy() {
            return Ok(());
        }
        entry.view = ArtifactView::Queued;
        entry.stale = false;
        entry.documents.clear();
        self.queue.push_back(Request {
            artifact: id,
            work: Work::Inspect,
        });
        cx.mark(Invalidation::Artifacts);
        self.start(cx);
        Ok(())
    }

    fn open_document(&mut self, cx: &mut Cx<'_>, id: ArtifactId, key: &str) -> Result<(), String> {
        let entry = self.entry(id).ok_or("no such artifact")?;
        let ArtifactView::Ready(inspection) = &entry.view else {
            return Err("the artifact has not been inspected".into());
        };
        if !inspection.documents.iter().any(|d| d.key == key) {
            return Err("the artifact has no such document".into());
        }
        if matches!(
            entry.document(key),
            Some(DocumentView::Loading | DocumentView::Ready(_))
        ) {
            return Ok(());
        }
        let (Some(provider), Some(content)) = (entry.provider_id.clone(), entry.content) else {
            return Err("the artifact has not been inspected".into());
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
        self.queue.push_back(Request {
            artifact: id,
            work: Work::Document {
                provider,
                key: key.to_owned(),
                content,
            },
        });
        cx.mark(Invalidation::Artifacts);
        self.start(cx);
        Ok(())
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
            if matches!(request.work, Work::Inspect) {
                entry.view = ArtifactView::Inspecting;
            }
            let cancel = CancelToken::new();
            let (sender, results) = mpsc::sync_channel(1);
            let spec = Spec {
                root: entry.root.clone(),
                path: entry.path.clone(),
                name: entry.name.clone(),
                registry: self.registry.clone(),
                limits: self.limits,
                cancel: cancel.clone(),
                work: request.work.clone(),
                cache: Arc::clone(&self.cache),
                calls: Arc::clone(&self.calls),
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
                    deadline: cx.now + self.limits.time + GRACE,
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
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == request.artifact) else {
            return;
        };
        match (request.work, outcome) {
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
                entry.view = ArtifactView::Ready(inspection);
            }
            (Work::Inspect, Err(ArtifactError::Cancelled)) => entry.view = ArtifactView::Cancelled,
            (Work::Inspect, Err(err)) => entry.view = ArtifactView::Failed(err.to_string()),
            (Work::Inspect, Ok(_)) => {
                entry.view = ArtifactView::Failed("the inspector answered something else".into());
            }
            (Work::Document { key, .. }, outcome) => {
                let view = match outcome {
                    Ok(Done::Document(document)) => DocumentView::Ready(document),
                    Ok(Done::Changed) => {
                        entry.stale = true;
                        DocumentView::Failed(
                            "the artifact changed after it was inspected; inspect it again".into(),
                        )
                    }
                    Ok(Done::Inspected { .. }) => {
                        DocumentView::Failed("the inspector answered something else".into())
                    }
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
}

/// Read the artifact and run the provider. Runs on a worker thread.
fn work(spec: Spec) -> Result<Done, ArtifactError> {
    let started = Instant::now();
    let budget = Budget::new(spec.limits, spec.cancel.clone(), started);
    let (bytes, metadata) = read(&spec)?;
    budget.check()?;
    let content = (
        bytes.len() as u64,
        crate::debug::content_hash(bytes.as_ref()),
    );
    let input = ArtifactInput {
        name: spec.name.clone(),
        bytes,
    };
    match spec.work {
        Work::Inspect => {
            let head = &input.bytes[..input.bytes.len().min(Probe::HEAD)];
            let probe = Probe {
                name: &input.name,
                head,
            };
            let picked = guarded("choosing an inspector", || {
                Ok(spec
                    .registry
                    .pick(&probe)
                    .map(|(h, p)| (h.id.clone(), Arc::clone(p))))
            })?;
            let Some((id, provider)) = picked else {
                return Err(ArtifactError::Unsupported(
                    "no installed inspector reads this kind of file".into(),
                ));
            };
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
                    cache.push_back((key, Arc::clone(&inspection)));
                    while cache.len() > CACHE_ENTRIES {
                        cache.pop_front();
                    }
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
            provider,
            key,
            content: expected,
        } => {
            if content != expected {
                return Ok(Done::Changed);
            }
            let Some(provider) = spec.registry.get(&provider).cloned() else {
                return Err(ArtifactError::Unsupported(
                    "the inspector that read this artifact is no longer installed".into(),
                ));
            };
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
    }
}

/// Read the file inside its folder: no link is followed anywhere on the
/// path, special files are refused, the size is bounded.
#[allow(clippy::type_complexity)]
fn read(spec: &Spec) -> Result<(Arc<[u8]>, Option<(u64, Option<SystemTime>)>), ArtifactError> {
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
    let rel = files.relative(&spec.path).map_err(failed)?;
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
        let id = artifacts.open(&mut cx, root, path)?;
        if artifacts.entry(id).is_some_and(ArtifactEntry::busy) {
            self.notify_artifact(id);
        }
        Ok(id)
    }

    fn notify_artifact(&mut self, id: ArtifactId) {
        let Some(entry) = self.artifacts.entry(id) else {
            return;
        };
        let mut spec = crate::notifications::NotificationSpec::new(
            crate::notifications::NotificationLevel::Info,
            crate::notifications::NotificationSource::Subsystem("artifacts"),
            format!("Inspecting {}", entry.name),
            "Running",
        );
        spec.progress = Some(crate::notifications::NotificationProgress {
            fraction: None,
            cancellable: true,
        });
        spec.awaited = true;
        spec.key = Some(format!("artifact:{}", id.0));
        self.notify_operation(spec, Some(crate::notifications::Operation::Artifact(id)));
    }

    /// Inspect an open artifact again (after it changed or failed).
    pub fn refresh_artifact(&mut self, id: ArtifactId) -> Result<(), String> {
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
        let parts = self.parts(Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        artifacts.open_document(&mut cx, id, key)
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
            Some(mapping) => self.resolve_mapping(&mapping.target),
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
    /// following links, or unmapped.
    fn resolve_mapping(&self, target: &MappingTarget) -> ArtifactTarget {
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
            let candidates: Vec<PathBuf> = if path.is_absolute() {
                vec![path.to_path_buf()]
            } else {
                SOURCE_FOLDERS
                    .iter()
                    .map(|folder| Path::new(folder).join(path))
                    .collect()
            };
            for candidate in candidates {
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
        let added = self.artifacts.registry.register(registration);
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
