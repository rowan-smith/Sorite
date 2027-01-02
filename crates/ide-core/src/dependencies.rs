//! Dependency graphs (Phase 3 028, proposed ADR 0085).
//!
//! For each project whose language has a dependencies provider, the
//! subsystem reads the graph its manifests and lockfiles say (on a worker,
//! when first asked, again when one of the files changes) and, only when
//! the user asks in a trusted folder, the graph the ecosystem's own tool
//! resolves. Facts stay labelled: [`Facts::Declared`], [`Facts::Locked`],
//! [`Facts::Resolved`]. A resolved graph is never re-run on its own; when
//! its files change it is marked stale.
//!
//! Shared analysis works on any graph: depth from the project's own
//! packages, duplicate versions, dependency cycles and the paths that
//! bring a package in. Every place a package or requirement is written is
//! turned into a document range (for navigation between manifests and
//! lockfiles) with the host's own readers of the formats.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use ide_contracts::wire::Invalidation;

use crate::tool_runs::{ToolError, ToolRun, run_tool};
use ide_languages::dependencies::{
    DependencyFile, DependencyGraph, DependencySource, FileRole, KeySegment, Location,
    MAX_DEPENDENCY_FILE, MAX_DEPENDENCY_FILES, MAX_RESOLVE_OUTPUT, Place, ResolvedOutput,
};
use ide_languages::provider::{
    CancelToken, LanguageProvider, ProjectDescriptor, ProviderRole, SnapshotLimits,
    WorkspaceSnapshot,
};
use ide_languages::structured::{self, Format};

use crate::session::Ide;
use crate::subsystem::{Cx, Subsystem};

pub use ide_languages::dependencies::{DependencyKind, Facts, Origin, PackageInfo};

/// How long a resolving tool may run (a first Maven or Gradle resolution
/// downloads plugins).
pub const RESOLVE_TIME: Duration = Duration::from_secs(300);
/// Most cycles listed per graph.
pub const MAX_CYCLES: usize = 64;
/// Most packages listed per cycle.
pub const MAX_CYCLE_LENGTH: usize = 64;
/// Most paths [`Ide::dependency_paths`] returns.
pub const MAX_PATHS: usize = 16;
/// The longest line whose requirement is found again while editing.
pub const MAX_WRITTEN_LINE: usize = 400;
/// Folder levels below a project root listed for its dependency files.
const SCAN_DEPTH: usize = 8;

/// What [`Ide::dependency_package`] knows about a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageDetails {
    pub info: PackageInfo,
    /// Present only when the files exist.
    pub files: Option<PackageFiles>,
}

/// Where a package's files are on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageFiles {
    pub path: PathBuf,
    /// A file (JAR, wheel, package archive) rather than a folder.
    pub archive: bool,
    /// Inside one of the open folders.
    pub inside: bool,
}

/// What [`Ide::inspect_dependency`] opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageInspection {
    /// An artifact inspection, as [`Ide::inspect_artifact`] starts it.
    Artifact(crate::shared_ids::ArtifactId),
    /// A folder for the frontend to show (its files open read-only when
    /// outside the open folders).
    Folder(PathBuf),
}

/// A range in one of a project's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    pub path: PathBuf,
    /// Chars, as the editor counts them.
    pub chars: Range<usize>,
    pub role: FileRole,
}

/// Where a project's graph stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadState {
    /// Not asked for yet.
    NotRead,
    Reading,
    Ready,
    Failed(String),
}

/// A resolution by the ecosystem's tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveState {
    None,
    Running,
    Done,
    Failed(String),
    Cancelled,
}

/// A project with a dependencies provider, for lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyProject {
    pub id: String,
    pub language: String,
    pub root: PathBuf,
    pub state: ReadState,
    pub resolve: ResolveState,
    /// Facts of the graph [`Ide::dependency_graph`] returns now.
    pub facts: Option<Facts>,
    pub packages: usize,
    pub edges: usize,
    /// A file changed since the graph was read or resolved.
    pub stale: bool,
}

/// Packages with the same name in more than one version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicate {
    pub name: String,
    pub packages: Vec<usize>,
}

/// What the shared analysis found in a graph.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GraphAnalysis {
    /// The project's own packages ([`Origin::Member`]).
    pub roots: Vec<usize>,
    /// Edges away from the nearest root; `None` when no root reaches it.
    pub depth: Vec<Option<u32>>,
    pub duplicates: Vec<Duplicate>,
    /// Packages that depend on each other in a circle, in edge order.
    pub cycles: Vec<Vec<usize>>,
    /// More cycles than [`MAX_CYCLES`], or a longer one.
    pub cycles_truncated: bool,
}

/// A graph with its analysis and document ranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyView {
    pub project: String,
    pub graph: DependencyGraph,
    pub analysis: GraphAnalysis,
    /// Where each package is written (its manifest, its lockfile entry).
    pub package_spots: Vec<Vec<Spot>>,
    /// Where each edge's requirement is written.
    pub edge_spots: Vec<Option<Spot>>,
    /// The files read, absolute.
    pub files: Vec<(PathBuf, FileRole)>,
    /// The requirements in each manifest, by the text of their line.
    pub written: BTreeMap<PathBuf, Vec<Written>>,
}

/// A requirement in a manifest, with the line it was read from, so that it
/// is found again while the file is edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// 0-based, when it was read.
    pub line: usize,
    /// The line without the spaces around it, at most
    /// [`MAX_WRITTEN_LINE`] bytes; a longer one is not kept here.
    pub text: String,
    /// Chars into `text` where the requirement starts.
    pub start: usize,
    /// Edges of the graph, and entries of its `missing`, written here.
    pub edges: Vec<usize>,
    pub missing: Vec<usize>,
}

impl DependencyView {
    /// Ids of the packages the project's own members depend on directly
    /// (for the workspace dependency graph, P4-007).
    pub fn direct_package_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = direct_of(&self.graph)
            .into_iter()
            .map(|i| self.graph.packages[i].id.clone())
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// Indexes of the packages `package` depends on, with the edge.
    pub fn dependencies_of(&self, package: usize) -> Vec<(usize, usize)> {
        self.graph
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.from == package)
            .map(|(i, e)| (i, e.to))
            .collect()
    }

    /// Indexes of the packages that depend on `package`, with the edge.
    pub fn dependents_of(&self, package: usize) -> Vec<(usize, usize)> {
        self.graph
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.to == package)
            .map(|(i, e)| (i, e.from))
            .collect()
    }
}

/// What is written at a place in a dependency file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyHit {
    pub project: String,
    pub package: usize,
    /// The requirement's edge, when the place is a requirement.
    pub edge: Option<usize>,
    pub spot: Spot,
}

/// One project's state.
struct ProjectDeps {
    descriptor: ProjectDescriptor,
    provider: Arc<dyn LanguageProvider>,
    state: ReadState,
    /// Asked for at least once: kept current from then on.
    wanted: bool,
    /// Asked for by nobody but a decoration of a manifest.
    lens: bool,
    read: Option<Arc<DependencyView>>,
    resolved: Option<Arc<DependencyView>>,
    /// Files of the last read or resolution.
    files: Vec<PathBuf>,
    read_stale: bool,
    resolved_stale: bool,
    resolve: ResolveState,
}

impl ProjectDeps {
    /// Its graphs, the resolved one first.
    fn graphs(&self) -> impl Iterator<Item = &Arc<DependencyView>> {
        self.resolved.iter().chain(&self.read)
    }
}

/// A read's files (watched even when the read failed) and its result.
type ReadResult = (Vec<PathBuf>, Result<DependencyView, String>);

enum Job {
    Read(Receiver<ReadResult>),
    Resolve {
        rx: Receiver<Result<DependencyView, String>>,
        cancel: CancelToken,
        _folder: tempfile::TempDir,
    },
}

struct Pending {
    project: String,
    job: Job,
}

/// The dependencies subsystem (ADR 0054).
pub(crate) struct DependencyState {
    projects: BTreeMap<String, ProjectDeps>,
    pending: Vec<Pending>,
    supervisor: ide_process::Supervisor,
    /// Package operations (Phase 3 029).
    ops: crate::package_ops::PackageOps,
    /// Each manifest that was read, and the project closest to it.
    manifests: HashMap<PathBuf, String>,
    /// The document last looked at for being a manifest.
    followed: Option<crate::documents::DocumentId>,
}

impl std::fmt::Debug for DependencyState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DependencyState")
            .field("projects", &self.projects.len())
            .field("pending", &self.pending.len())
            .finish()
    }
}

impl DependencyState {
    pub(crate) fn new(supervisor: ide_process::Supervisor) -> Self {
        DependencyState {
            projects: BTreeMap::new(),
            pending: Vec::new(),
            supervisor,
            ops: Default::default(),
            manifests: HashMap::new(),
            followed: None,
        }
    }

    /// Whether these are exactly `projects`, described as they are now.
    fn has(&self, projects: &[(&ProjectDescriptor, Arc<dyn LanguageProvider>)]) -> bool {
        self.projects.len() == projects.len()
            && projects.iter().all(|(p, with)| {
                (self.projects.get(&p.id))
                    .is_some_and(|d| d.descriptor == **p && Arc::ptr_eq(&d.provider, with))
            })
    }

    /// The projects whose dependencies somebody asked for.
    fn wanted(&self) -> Vec<String> {
        let wanted = self.projects.iter().filter(|(_, p)| p.wanted);
        wanted.map(|(id, _)| id.clone()).collect()
    }

    /// Projects were discovered again: keep the state of those that
    /// remain, re-read the ones that were read.
    fn projects_changed(
        &mut self,
        cx: &mut Cx<'_>,
        projects: Vec<(ProjectDescriptor, Arc<dyn LanguageProvider>)>,
    ) -> Vec<String> {
        let mut old = std::mem::take(&mut self.projects);
        let mut reread = Vec::new();
        for (descriptor, provider) in projects {
            let id = descriptor.id.clone();
            let entry = match old.remove(&id) {
                Some(mut kept) => {
                    if kept.wanted {
                        reread.push(id.clone());
                    }
                    kept.descriptor = descriptor;
                    kept.provider = provider;
                    kept
                }
                None => ProjectDeps {
                    descriptor,
                    provider,
                    state: ReadState::NotRead,
                    wanted: false,
                    lens: false,
                    read: None,
                    resolved: None,
                    files: Vec::new(),
                    read_stale: false,
                    resolved_stale: false,
                    resolve: ResolveState::None,
                },
            };
            self.projects.insert(id, entry);
        }
        self.followed = None;
        self.index_manifests();
        let kept = &self.projects;
        self.ops.keep_projects(|id| kept.contains_key(id));
        // Work for projects that went away stops.
        self.pending.retain(|p| {
            let keep = self.projects.contains_key(&p.project);
            if !keep && let Job::Resolve { cancel, .. } = &p.job {
                cancel.cancel();
            }
            keep
        });
        cx.mark(Invalidation::Dependencies);
        reread
    }

    fn start_read(
        &mut self,
        cx: &mut Cx<'_>,
        project: &str,
        limits: SnapshotLimits,
        formats: Formats,
    ) {
        let Some(p) = self.projects.get_mut(project) else {
            return;
        };
        p.wanted = true;
        self.pending
            .retain(|q| !(q.project == project && matches!(q.job, Job::Read(_))));
        p.state = ReadState::Reading;
        let descriptor = p.descriptor.clone();
        let provider = Arc::clone(&p.provider);
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(cx.waker);
        let spawned = std::thread::Builder::new()
            .name("dependency-read".into())
            .spawn(move || {
                let result = read_project(&descriptor, provider.as_ref(), &limits, &formats);
                let _ = tx.send(result);
                waker();
            });
        match spawned {
            Ok(_) => self.pending.push(Pending {
                project: project.to_owned(),
                job: Job::Read(rx),
            }),
            Err(e) => p.state = ReadState::Failed(format!("could not start reading: {e}")),
        }
        cx.mark(Invalidation::Dependencies);
    }

    /// Which project each manifest that was read belongs to.
    fn index_manifests(&mut self) {
        let mut found: HashMap<PathBuf, (usize, String)> = HashMap::new();
        for (id, p) in &self.projects {
            let depth = p.descriptor.root.components().count();
            for path in p.graphs().flat_map(|v| v.written.keys()) {
                if found.get(path).is_none_or(|(other, _)| *other < depth) {
                    found.insert(path.clone(), (depth, id.clone()));
                }
            }
        }
        self.manifests = found.into_iter().map(|(p, (_, id))| (p, id)).collect();
    }

    /// The graph with the requirements of the manifest `path`, when it was
    /// read.
    pub(crate) fn of_manifest(&self, path: &Path) -> Option<Arc<DependencyView>> {
        let p = self.projects.get(self.manifests.get(path)?)?;
        // A tool's resolution may not say where a requirement is written.
        let places = |v: &&Arc<DependencyView>| v.written.get(path).is_some_and(|w| !w.is_empty());
        p.graphs().find(places).cloned()
    }

    /// No extension shows requirements any more: what was read for that
    /// alone goes.
    pub(crate) fn drop_lens(&mut self) {
        self.followed = None;
        for (id, p) in &mut self.projects {
            if std::mem::take(&mut p.lens) {
                p.wanted = false;
                p.read = None;
                p.files.clear();
                p.state = ReadState::NotRead;
                (self.pending).retain(|w| w.project != *id || !matches!(w.job, Job::Read(_)));
            }
        }
        self.index_manifests();
    }

    fn take_results(&mut self, cx: &mut Cx<'_>) {
        let mut done = Vec::new();
        for (i, p) in self.pending.iter().enumerate() {
            let received = match &p.job {
                Job::Read(rx) => match rx.try_recv() {
                    Ok((files, result)) => Some((files, result)),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => {
                        Some((Vec::new(), Err("the worker stopped".into())))
                    }
                },
                Job::Resolve { rx, .. } => match rx.try_recv() {
                    Ok(result) => Some((Vec::new(), result)),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => {
                        Some((Vec::new(), Err("the worker stopped".into())))
                    }
                },
            };
            if let Some(r) = received {
                done.push((i, r));
            }
        }
        let any = !done.is_empty();
        for (i, (files, result)) in done.into_iter().rev() {
            let pending = self.pending.remove(i);
            let Some(p) = self.projects.get_mut(&pending.project) else {
                continue;
            };
            match (&pending.job, result) {
                (Job::Read(_), Ok(view)) => {
                    p.files = files;
                    p.read = Some(Arc::new(view));
                    p.read_stale = false;
                    p.state = ReadState::Ready;
                }
                (Job::Read(_), Err(reason)) => {
                    // Watch the files anyway: fixing one reads again.
                    p.files = files;
                    p.read = None;
                    p.state = ReadState::Failed(reason);
                }
                (Job::Resolve { cancel, .. }, result) => {
                    if cancel.is_cancelled() {
                        p.resolve = ResolveState::Cancelled;
                    } else {
                        match result {
                            Ok(view) => {
                                for (f, _) in &view.files {
                                    if !p.files.contains(f) {
                                        p.files.push(f.clone());
                                    }
                                }
                                p.resolved = Some(Arc::new(view));
                                p.resolved_stale = false;
                                p.resolve = ResolveState::Done;
                            }
                            Err(reason) => p.resolve = ResolveState::Failed(reason),
                        }
                    }
                }
            }
            cx.mark(Invalidation::Dependencies);
        }
        if any {
            self.index_manifests();
        }
    }

    /// `path` changed: graphs read from it are stale. Returns the projects
    /// to read again (when the change is on disk).
    fn file_changed(&mut self, cx: &mut Cx<'_>, path: &Path, on_disk: bool) -> Vec<String> {
        let mut reread = Vec::new();
        for (id, p) in &mut self.projects {
            if !p.files.iter().any(|f| f == path) {
                continue;
            }
            if p.wanted {
                p.read_stale = p.read.is_some();
                if on_disk {
                    reread.push(id.clone());
                }
            }
            if p.resolved.is_some() {
                p.resolved_stale = true;
            }
            cx.mark(Invalidation::Dependencies);
        }
        reread
    }

    /// What reads `project`'s manifests and lockfiles.
    pub(crate) fn provider_of(&self, project: &str) -> Option<Arc<dyn LanguageProvider>> {
        self.projects.get(project).map(|p| Arc::clone(&p.provider))
    }

    /// The last answers of the package manager about `project`.
    pub(crate) fn answers(&self, project: &str) -> Option<&crate::package_ops::Answers> {
        self.ops.answers(project)
    }

    fn view(&self, project: &str) -> Option<Arc<DependencyView>> {
        let p = self.projects.get(project)?;
        p.resolved.clone().or_else(|| p.read.clone())
    }
}

impl Subsystem for DependencyState {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        self.take_results(cx);
        if self.ops.poll() {
            cx.mark(Invalidation::Dependencies);
        }
    }

    fn permission_changed(&mut self, cx: &mut Cx<'_>) {
        // A resolution runs workspace code: it stops when trust is taken
        // away.
        let mut stopped = false;
        for pending in &self.pending {
            if let Job::Resolve { cancel, .. } = &pending.job
                && let Some(p) = self.projects.get(&pending.project)
                && !cx.may_execute_in(&p.descriptor.root)
            {
                cancel.cancel();
                stopped = true;
            }
        }
        // So do package operations.
        let projects = &self.projects;
        stopped |= self.ops.cancel_all(|project| {
            projects
                .get(project)
                .is_none_or(|p| !cx.may_execute_in(&p.descriptor.root))
        });
        if stopped {
            cx.mark(Invalidation::Dependencies);
        }
    }

    fn shutdown(&mut self) {
        for pending in &self.pending {
            if let Job::Resolve { cancel, .. } = &pending.job {
                cancel.cancel();
            }
        }
        self.pending.clear();
        self.ops.cancel_all(|_| true);
        self.supervisor.shutdown(Duration::from_millis(500));
    }
}

/// The structured format of each file name the host reads, decided on the
/// owner thread (language associations live there).
#[derive(Debug, Clone, Default)]
struct Formats(HashMap<PathBuf, Format>);

/// List, read and parse a project's dependency files. Runs on a worker.
fn read_project(
    project: &ProjectDescriptor,
    provider: &dyn LanguageProvider,
    limits: &SnapshotLimits,
    formats: &Formats,
) -> ReadResult {
    let files = match list_files(project, provider, limits) {
        Ok(files) => files,
        Err(e) => return (Vec::new(), Err(e)),
    };
    let paths = files.iter().map(|f| project.root.join(&f.path)).collect();
    (paths, read_listed(project, provider, formats, &files))
}

fn read_listed(
    project: &ProjectDescriptor,
    provider: &dyn LanguageProvider,
    formats: &Formats,
    files: &[DependencyFile],
) -> Result<DependencyView, String> {
    let texts = read_files(&project.root, files)?;
    let sources: Vec<DependencySource<'_>> = texts
        .iter()
        .map(|(f, text)| DependencySource {
            path: &f.path,
            role: f.role,
            text,
        })
        .collect();
    let graph = guarded(|| provider.read_dependencies(project, &sources))?;
    Ok(view_of(project, graph, &texts, formats))
}

fn list_files(
    project: &ProjectDescriptor,
    provider: &dyn LanguageProvider,
    limits: &SnapshotLimits,
) -> Result<Vec<DependencyFile>, String> {
    let mut limits = limits.clone();
    limits.max_depth = limits.max_depth.max(SCAN_DEPTH);
    let snapshot = WorkspaceSnapshot::scan(&project.root, &limits, &CancelToken::new())
        .map_err(|e| e.to_string())?;
    let mut files = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        provider.dependency_files(project, &snapshot)
    }))
    .map_err(|_| "the dependencies provider panicked".to_string())?;
    files.retain(|f| inside_relative(&f.path));
    files.truncate(MAX_DEPENDENCY_FILES);
    if files.is_empty() {
        return Err("no manifest or lockfile found".into());
    }
    Ok(files)
}

/// A relative path that stays below its base.
fn inside_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && path
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..")
}

/// The graph `project`'s manifests and lockfiles say, without places in
/// them, and the files read. For a worker that only needs the packages.
pub(crate) fn declared_graph(
    project: &ProjectDescriptor,
    provider: &dyn LanguageProvider,
    limits: &SnapshotLimits,
) -> Result<(DependencyGraph, Vec<PathBuf>), String> {
    let files = list_files(project, provider, limits)?;
    let paths = files.iter().map(|f| project.root.join(&f.path)).collect();
    let texts = read_files(&project.root, &files)?;
    let sources: Vec<DependencySource<'_>> = texts
        .iter()
        .map(|(f, text)| DependencySource {
            path: &f.path,
            role: f.role,
            text,
        })
        .collect();
    let graph = guarded(|| provider.read_dependencies(project, &sources))?;
    Ok((graph, paths))
}

/// The project's dependency files with their text (none when listing
/// fails).
pub(crate) fn project_sources(
    project: &ProjectDescriptor,
    provider: &dyn LanguageProvider,
    limits: &SnapshotLimits,
) -> Vec<(DependencyFile, String)> {
    list_files(project, provider, limits)
        .and_then(|files| read_files(&project.root, &files))
        .unwrap_or_default()
}

fn read_files(
    root: &Path,
    files: &[DependencyFile],
) -> Result<Vec<(DependencyFile, String)>, String> {
    let mut out = Vec::new();
    for f in files {
        let path = root.join(&f.path);
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() as usize > MAX_DEPENDENCY_FILE {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        out.push((f.clone(), text));
    }
    if out.is_empty() {
        return Err("none of the dependency files could be read".into());
    }
    Ok(out)
}

pub(crate) fn guarded(
    call: impl FnOnce() -> Result<DependencyGraph, ide_languages::provider::ProviderError>,
) -> Result<DependencyGraph, String> {
    let graph = std::panic::catch_unwind(std::panic::AssertUnwindSafe(call))
        .map_err(|_| "the dependencies provider panicked".to_string())?
        .map_err(|e| e.to_string())?;
    graph.check()?;
    Ok(graph)
}

/// The graph with its analysis and the ranges of every location.
fn view_of(
    project: &ProjectDescriptor,
    graph: DependencyGraph,
    texts: &[(DependencyFile, String)],
    formats: &Formats,
) -> DependencyView {
    let analysis = analyze(&graph);
    let mut places = Places::new(&project.root, texts, formats);
    let mut package_spots: Vec<Vec<Spot>> = graph
        .packages
        .iter()
        .map(|p| p.locations.iter().filter_map(|l| places.spot(l)).collect())
        .collect();
    let edge_spots: Vec<Option<Spot>> = graph
        .edges
        .iter()
        .map(|e| e.location.as_ref().and_then(|l| places.spot(l)))
        .collect();
    let missing: Vec<Option<Spot>> = graph
        .missing
        .iter()
        .map(|m| m.location.as_ref().and_then(|l| places.spot(l)))
        .collect();
    let written = written(&project.root, texts, &edge_spots, &missing);
    // Lockfile entries, by the host's own lockfile readers, for packages
    // the provider did not place in a lockfile.
    for (i, p) in graph.packages.iter().enumerate() {
        if package_spots[i]
            .iter()
            .any(|s| s.role == FileRole::Lockfile)
        {
            continue;
        }
        if let Some(spot) = places.locked(&p.name, p.version.as_deref()) {
            package_spots[i].push(spot);
        }
    }
    DependencyView {
        project: project.id.clone(),
        graph,
        analysis,
        package_spots,
        edge_spots,
        files: texts
            .iter()
            .map(|(f, _)| (project.root.join(&f.path), f.role))
            .collect(),
        written,
    }
}

/// The requirements that stand in manifests, by file and place.
fn written(
    root: &Path,
    texts: &[(DependencyFile, String)],
    edges: &[Option<Spot>],
    missing: &[Option<Spot>],
) -> BTreeMap<PathBuf, Vec<Written>> {
    // Places by file: several edges may share one.
    type At = BTreeMap<usize, (Vec<usize>, Vec<usize>)>;
    let mut by_file: BTreeMap<&Path, At> = BTreeMap::new();
    for (of_edges, spots) in [(true, edges), (false, missing)] {
        for (i, spot) in spots.iter().enumerate() {
            let Some(s) = spot.as_ref().filter(|s| s.role == FileRole::Manifest) else {
                continue;
            };
            let at = by_file.entry(&s.path).or_default();
            let at = at.entry(s.chars.start).or_default();
            if of_edges { &mut at.0 } else { &mut at.1 }.push(i);
        }
    }
    let mut all = BTreeMap::new();
    for (file, text) in texts {
        let mut out = Vec::new();
        let path = root.join(&file.path);
        let Some(mut places) = by_file.remove(path.as_path()) else {
            continue;
        };
        let mut start = 0;
        for (n, line) in text.split('\n').enumerate() {
            let end = start + line.chars().count();
            let rest = places.split_off(&(end + 1));
            let here = std::mem::replace(&mut places, rest);
            let trimmed = line.trim();
            let indent = line.chars().take_while(|c| c.is_whitespace()).count();
            if trimmed.len() <= MAX_WRITTEN_LINE {
                out.extend(here.into_iter().map(|(at, (edges, missing))| Written {
                    line: n,
                    text: trimmed.to_owned(),
                    start: (at - start).saturating_sub(indent),
                    edges,
                    missing,
                }));
            }
            if places.is_empty() {
                break;
            }
            start = end + 1;
        }
        // Found again by its text, for every line on the screen.
        out.sort_by(|a: &Written, b| a.text.cmp(&b.text).then(a.line.cmp(&b.line)));
        all.insert(path, out);
    }
    all
}

/// Lockfile entries by package name: (file, version, chars).
type LockedEntries = HashMap<String, Vec<(String, Option<String>, Range<usize>)>>;

/// Turns locations into document ranges, parsing each file once.
struct Places<'a> {
    root: &'a Path,
    texts: HashMap<&'a str, (&'a DependencyFile, &'a str)>,
    formats: &'a Formats,
    parsed: HashMap<String, Option<Arc<structured::Analysis>>>,
    locked: Option<LockedEntries>,
}

impl<'a> Places<'a> {
    fn new(root: &'a Path, texts: &'a [(DependencyFile, String)], formats: &'a Formats) -> Self {
        Places {
            root,
            texts: texts
                .iter()
                .map(|(f, t)| (f.path.as_str(), (f, t.as_str())))
                .collect(),
            formats,
            parsed: HashMap::new(),
            locked: None,
        }
    }

    fn analysis(&mut self, file: &str) -> Option<Arc<structured::Analysis>> {
        if let Some(a) = self.parsed.get(file) {
            return a.clone();
        }
        let (_, text) = self.texts.get(file)?;
        let analysis = self.formats.0.get(&self.root.join(file)).map(|format| {
            Arc::new(structured::analyze(
                *format,
                text,
                structured::Limits::default(),
            ))
        });
        self.parsed.insert(file.to_owned(), analysis.clone());
        analysis
    }

    fn spot(&mut self, location: &Location) -> Option<Spot> {
        let (f, text) = *self.texts.get(location.file.as_str())?;
        let chars = match &location.place {
            Place::Bytes(range) => {
                if range.start > range.end
                    || range.end > text.len()
                    || !text.is_char_boundary(range.start)
                    || !text.is_char_boundary(range.end)
                {
                    return None;
                }
                let index = structured::CharIndex::new(text);
                index.char(range.start)..index.char(range.end)
            }
            Place::Key(keys) => {
                let analysis = self.analysis(&location.file)?;
                key_range(&analysis, keys)?
            }
        };
        Some(Spot {
            path: self.root.join(&f.path),
            chars,
            role: f.role,
        })
    }

    fn locked(&mut self, name: &str, version: Option<&str>) -> Option<Spot> {
        if self.locked.is_none() {
            let mut all: LockedEntries = HashMap::new();
            let lockfiles: Vec<String> = self
                .texts
                .values()
                .filter(|(f, _)| f.role == FileRole::Lockfile)
                .map(|(f, _)| f.path.clone())
                .collect();
            for file in lockfiles {
                let Some(analysis) = self.analysis(&file) else {
                    continue;
                };
                let base = file.rsplit('/').next().unwrap_or(&file);
                let Some(summary) = structured::lockfile::summarize(base, &analysis) else {
                    continue;
                };
                for p in summary.packages {
                    all.entry(p.name.clone())
                        .or_default()
                        .push((file.clone(), p.version, p.range));
                }
            }
            self.locked = Some(all);
        }
        let entries = self.locked.as_ref()?.get(name)?;
        let found = match version {
            Some(v) => entries.iter().find(|(_, ev, _)| ev.as_deref() == Some(v)),
            None if entries.len() == 1 => entries.first(),
            None => None,
        }?;
        Some(Spot {
            path: self.root.join(&found.0),
            chars: found.2.clone(),
            role: FileRole::Lockfile,
        })
    }
}

/// The range of the value (or the key naming it) at `keys`.
fn key_range(analysis: &structured::Analysis, keys: &[KeySegment]) -> Option<Range<usize>> {
    let mut node = *analysis.documents.first()?;
    for key in keys {
        node = match key {
            KeySegment::Name(name) => analysis.member(analysis.resolve(node), name)?,
            KeySegment::Index(i) => *analysis.nodes[analysis.resolve(node)].children.get(*i)?,
        };
    }
    let n = &analysis.nodes[node];
    Some(match (&n.key, keys.last()) {
        (Some(key), Some(KeySegment::Name(_))) => key.range.start..n.range.end.max(key.range.end),
        _ => n.range.clone(),
    })
}

/// The packages the project's own members depend on directly.
pub(crate) fn direct_of(graph: &DependencyGraph) -> std::collections::BTreeSet<usize> {
    let member = |i: usize| graph.packages[i].origin == Origin::Member;
    graph
        .edges
        .iter()
        .filter(|e| !e.indirect && member(e.from) && !member(e.to))
        .map(|e| e.to)
        .collect()
}

/// Depth, duplicates and cycles of `graph`.
pub fn analyze(graph: &DependencyGraph) -> GraphAnalysis {
    let n = graph.packages.len();
    let mut out = vec![Vec::new(); n];
    for e in &graph.edges {
        out[e.from].push(e.to);
    }
    let roots: Vec<usize> = (0..n)
        .filter(|&i| graph.packages[i].origin == Origin::Member)
        .collect();
    let mut depth = vec![None; n];
    let mut queue: VecDeque<usize> = roots.iter().copied().collect();
    for &r in &roots {
        depth[r] = Some(0);
    }
    while let Some(i) = queue.pop_front() {
        let d = depth[i].unwrap_or(0);
        for &j in &out[i] {
            if depth[j].is_none() {
                depth[j] = Some(d + 1);
                queue.push_back(j);
            }
        }
    }
    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, p) in graph.packages.iter().enumerate() {
        if p.origin != Origin::Member {
            by_name.entry(p.name.as_str()).or_default().push(i);
        }
    }
    let duplicates = by_name
        .into_iter()
        .filter(|(_, ps)| {
            let mut versions: Vec<&Option<String>> =
                ps.iter().map(|&i| &graph.packages[i].version).collect();
            versions.sort();
            versions.dedup();
            versions.len() > 1
        })
        .map(|(name, packages)| Duplicate {
            name: name.to_owned(),
            packages,
        })
        .collect();
    let (cycles, cycles_truncated) = cycles(&out);
    GraphAnalysis {
        roots,
        depth,
        duplicates,
        cycles,
        cycles_truncated,
    }
}

/// Strongly connected components with more than one package (or a
/// package that depends on itself), each as one cycle through it in edge
/// order. Iterative Tarjan; bounded.
fn cycles(out: &[Vec<usize>]) -> (Vec<Vec<usize>>, bool) {
    let n = out.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut stack = Vec::new();
    let mut next = 0usize;
    let mut found = Vec::new();
    let mut truncated = false;
    for start in 0..n {
        if index[start] != usize::MAX {
            continue;
        }
        let mut call: Vec<(usize, usize)> = vec![(start, 0)];
        index[start] = next;
        low[start] = next;
        next += 1;
        stack.push(start);
        on_stack[start] = true;
        while let Some(&mut (v, ref mut child)) = call.last_mut() {
            if *child < out[v].len() {
                let w = out[v][*child];
                *child += 1;
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    call.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            call.pop();
            if let Some(&(parent, _)) = call.last() {
                low[parent] = low[parent].min(low[v]);
            }
            if low[v] == index[v] {
                let mut component = Vec::new();
                while let Some(w) = stack.pop() {
                    on_stack[w] = false;
                    component.push(w);
                    if w == v {
                        break;
                    }
                }
                let looped = component.len() > 1 || out[v].contains(&v);
                if looped {
                    if found.len() >= MAX_CYCLES {
                        truncated = true;
                    } else {
                        let (cycle, cut) = cycle_through(out, &component);
                        truncated |= cut;
                        found.push(cycle);
                    }
                }
            }
        }
    }
    (found, truncated)
}

/// One cycle inside `component`, starting at its smallest index.
fn cycle_through(out: &[Vec<usize>], component: &[usize]) -> (Vec<usize>, bool) {
    let start = *component.iter().min().unwrap_or(&0);
    if out[start].contains(&start) {
        return (vec![start], false);
    }
    let inside: std::collections::HashSet<usize> = component.iter().copied().collect();
    // Shortest way back to `start` within the component.
    let mut parent: HashMap<usize, usize> = HashMap::new();
    let mut queue = VecDeque::from([start]);
    while let Some(v) = queue.pop_front() {
        for &w in &out[v] {
            if w == start {
                let mut cycle = vec![v];
                let mut at = v;
                while at != start {
                    at = parent[&at];
                    cycle.push(at);
                }
                cycle.reverse();
                let cut = cycle.len() > MAX_CYCLE_LENGTH;
                cycle.truncate(MAX_CYCLE_LENGTH);
                return (cycle, cut);
            }
            if inside.contains(&w) && w != start && !parent.contains_key(&w) {
                parent.insert(w, v);
                queue.push_back(w);
            }
        }
    }
    (vec![start], false)
}

/// Up to [`MAX_PATHS`] shortest paths from a root of `view` to `package`:
/// one through each package that depends on it directly.
pub fn paths_to(view: &DependencyView, package: usize) -> Vec<Vec<usize>> {
    let n = view.graph.packages.len();
    if package >= n {
        return Vec::new();
    }
    let mut out = vec![Vec::new(); n];
    for e in &view.graph.edges {
        out[e.from].push(e.to);
    }
    let mut parent: Vec<Option<usize>> = vec![None; n];
    let mut seen = vec![false; n];
    let mut queue = VecDeque::new();
    for &r in &view.analysis.roots {
        seen[r] = true;
        queue.push_back(r);
    }
    while let Some(v) = queue.pop_front() {
        for &w in &out[v] {
            if !seen[w] {
                seen[w] = true;
                parent[w] = Some(v);
                queue.push_back(w);
            }
        }
    }
    let path_to = |mut at: usize| -> Vec<usize> {
        let mut path = vec![at];
        while let Some(p) = parent[at] {
            at = p;
            path.push(at);
            if path.len() > n {
                break;
            }
        }
        path.reverse();
        path
    };
    if view.analysis.roots.contains(&package) {
        return vec![vec![package]];
    }
    let mut paths = Vec::new();
    for (_, from) in view.dependents_of(package) {
        if !seen[from] || paths.len() >= MAX_PATHS {
            continue;
        }
        let mut path = path_to(from);
        if path.contains(&package) {
            continue;
        }
        path.push(package);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths.sort_by_key(Vec::len);
    paths
}

// ---- the core's interface ------------------------------------------------------

impl Ide {
    /// The dependencies provider of `project`'s language, if it has the role.
    fn dependencies_provider_of(
        &self,
        project: &ProjectDescriptor,
    ) -> Option<Arc<dyn LanguageProvider>> {
        self.languages
            .get(&project.language)
            .and_then(|l| l.providers.get(ProviderRole::Dependencies))
            .and_then(|id| self.providers.get(id))
            .filter(|p| p.roles().contains(&ProviderRole::Dependencies))
            .cloned()
    }

    /// Projects were discovered again.
    pub(crate) fn dependencies_projects_changed(&mut self) {
        let crate::ProjectsState::Ready(report) = self.projects() else {
            return;
        };
        let projects: Vec<(&ProjectDescriptor, Arc<dyn LanguageProvider>)> = report
            .projects
            .iter()
            .filter_map(|p| Some((p, self.dependencies_provider_of(p)?)))
            .collect();
        // The same projects as before: only what was read is read again,
        // since a manifest may say something else now.
        if self.dependencies.has(&projects) {
            for project in self.dependencies.wanted() {
                self.read_dependencies(&project);
            }
            return;
        }
        let projects = projects.into_iter().map(|(p, with)| (p.clone(), with));
        let projects = projects.collect();
        let crate::session::Parts {
            mut cx,
            dependencies,
            ..
        } = self.parts(std::time::Instant::now());
        let reread = dependencies.projects_changed(&mut cx, projects);
        for project in reread {
            self.read_dependencies(&project);
        }
    }

    /// The formats of `files` (the structured reader each one uses).
    fn dependency_formats(&self, root: &Path, files: &[PathBuf]) -> Formats {
        let mut formats = Formats::default();
        for f in files {
            let path = root.join(f);
            let language = self.detect_language(&path, None);
            if let Some(format) = Format::for_language(language.id.as_str()) {
                formats.0.insert(path, format);
            }
        }
        formats
    }

    /// The formats of every file `project`'s provider lists (names only,
    /// on the owner thread: language associations live here).
    fn project_formats(&self, project: &str) -> Formats {
        let Some(p) = self.dependencies.projects.get(project) else {
            return Formats::default();
        };
        let root = p.descriptor.root.clone();
        let mut names: Vec<PathBuf> = p
            .files
            .iter()
            .filter_map(|f| f.strip_prefix(&root).ok().map(Path::to_path_buf))
            .collect();
        let mut limits = self.snapshot_limits.clone();
        limits.max_depth = limits.max_depth.max(SCAN_DEPTH);
        if let Ok(snapshot) = WorkspaceSnapshot::scan(&root, &limits, &CancelToken::new()) {
            let provider = Arc::clone(&p.provider);
            let descriptor = p.descriptor.clone();
            let listed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                provider.dependency_files(&descriptor, &snapshot)
            }))
            .unwrap_or_default();
            names.extend(listed.into_iter().map(|f| PathBuf::from(f.path)));
        }
        names.sort();
        names.dedup();
        self.dependency_formats(&root, &names)
    }

    fn read_dependencies(&mut self, project: &str) {
        if !self.dependencies.projects.contains_key(project) {
            return;
        }
        let formats = self.project_formats(project);
        let limits = self.snapshot_limits.clone();
        let crate::session::Parts {
            mut cx,
            dependencies,
            ..
        } = self.parts(std::time::Instant::now());
        dependencies.start_read(&mut cx, project, limits, formats);
    }

    /// As a frontend that shows `doc` with the focus: when it is a manifest,
    /// read the dependencies of its project, as the Dependencies window
    /// does. Does nothing while no extension shows them
    /// ([`LineProvider::reads_requirements`]), and starts no program.
    ///
    /// [`LineProvider::reads_requirements`]: ide_contracts::decorations::LineProvider::reads_requirements
    pub fn follow_requirements(&mut self, doc: crate::documents::DocumentId) {
        if !self.decorations.reads_requirements()
            || self.dependencies.projects.is_empty()
            || self.dependencies.followed == Some(doc)
        {
            return;
        }
        self.dependencies.followed = Some(doc);
        let Some(project) = self.manifest_project(doc) else {
            return;
        };
        let asked = self.dependencies.projects.get_mut(&project);
        if let Some(p) = asked.filter(|p| !p.wanted) {
            p.lens = true;
            self.read_dependencies(&project);
        }
    }

    /// The project that `doc` is a manifest of, by its name alone.
    pub fn manifest_project(&self, doc: crate::documents::DocumentId) -> Option<String> {
        let d = self.documents.get(&doc).filter(|d| !d.untitled)?;
        let project = self.dependency_project_of(&d.path)?;
        let p = self.dependencies.projects.get(&project)?;
        let root = &p.descriptor.root;
        let relative = d.path.strip_prefix(root).ok()?;
        let parts: Option<Vec<&str>> = relative.iter().map(|part| part.to_str()).collect();
        let snapshot = WorkspaceSnapshot::from_paths(root, &[&parts?.join("/")]);
        let listed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            p.provider.dependency_files(&p.descriptor, &snapshot)
        }));
        let manifest = |f: &DependencyFile| f.role == FileRole::Manifest;
        listed.ok()?.iter().any(manifest).then_some(project)
    }

    /// Whether a project has a dependencies provider (asked for each
    /// picture).
    pub fn has_dependency_projects(&self) -> bool {
        !self.dependencies.projects.is_empty()
    }

    /// Projects with a dependencies provider.
    pub fn dependency_projects(&self) -> Vec<DependencyProject> {
        self.dependencies
            .projects
            .values()
            .map(|p| {
                let view = p.resolved.as_ref().or(p.read.as_ref());
                DependencyProject {
                    id: p.descriptor.id.clone(),
                    language: p.descriptor.language.as_str().to_owned(),
                    root: p.descriptor.root.clone(),
                    state: p.state.clone(),
                    resolve: p.resolve.clone(),
                    facts: view.map(|v| v.graph.facts),
                    packages: view.map_or(0, |v| v.graph.packages.len()),
                    edges: view.map_or(0, |v| v.graph.edges.len()),
                    stale: if p.resolved.is_some() {
                        p.resolved_stale
                    } else {
                        p.read_stale
                    },
                }
            })
            .collect()
    }

    /// Read `project`'s graph from its files (no process runs). From then
    /// on it is read again whenever one of its files changes. Nothing
    /// happens until a frontend or command asks.
    pub fn request_dependencies(&mut self, project: &str) -> Result<(), String> {
        if !self.dependencies.projects.contains_key(project) {
            return Err(format!("{project} has no dependencies provider"));
        }
        if let Some(p) = self.dependencies.projects.get_mut(project) {
            p.lens = false;
        }
        self.read_dependencies(project);
        Ok(())
    }

    /// The newest graph of `project`: the resolved one when the user asked
    /// for it, else the one read from the files.
    pub fn dependency_graph(&self, project: &str) -> Option<Arc<DependencyView>> {
        self.dependencies.view(project)
    }

    /// The graph read from `project`'s files, even after a resolution.
    pub fn declared_dependency_graph(&self, project: &str) -> Option<Arc<DependencyView>> {
        self.dependencies.projects.get(project)?.read.clone()
    }

    /// Ask the ecosystem's tool for the graph it resolves. Runs workspace
    /// code (and may use the network): only in a trusted folder, and only
    /// when asked.
    pub fn resolve_dependencies(&mut self, project: &str) -> Result<(), String> {
        let (descriptor, provider) = {
            let p = self
                .dependencies
                .projects
                .get(project)
                .ok_or_else(|| format!("{project} has no dependencies provider"))?;
            if matches!(p.resolve, ResolveState::Running) {
                return Ok(());
            }
            (p.descriptor.clone(), Arc::clone(&p.provider))
        };
        let root = descriptor.root.clone();
        {
            let cx = self.parts(std::time::Instant::now()).cx;
            if !cx.may_execute_in(&root) {
                return Err(
                    "resolving dependencies runs the project's build tool: trust the folder first"
                        .into(),
                );
            }
        }
        self.launch_toolchain(&descriptor)?;
        let folder = crate::tool_runs::private_folder(
            &self.config_paths().cache_base(),
            "sorite-dependencies-",
        )
        .map_err(|e| format!("could not make a temporary folder: {e}"))?;
        let command = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            provider.resolve_dependencies(&descriptor, folder.path())
        }))
        .map_err(|_| "the dependencies provider panicked".to_string())?
        .map_err(|e| e.to_string())?;
        let environment = self.task_environment(Some(&descriptor));
        let formats = self.project_formats(project);
        let limits = self.snapshot_limits.clone();
        let cancel = CancelToken::new();
        let job = ResolveJob {
            descriptor,
            provider,
            command,
            folder: folder.path().to_path_buf(),
            path: environment.path,
            homes: environment.homes,
            limits,
            formats,
            cancel: cancel.clone(),
            supervisor: self.dependencies.supervisor.clone(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        std::thread::Builder::new()
            .name("dependency-resolve".into())
            .spawn(move || {
                let _ = tx.send(job.run());
                waker();
            })
            .map_err(|e| format!("could not start resolving: {e}"))?;
        let crate::session::Parts {
            mut cx,
            dependencies,
            ..
        } = self.parts(std::time::Instant::now());
        if let Some(p) = dependencies.projects.get_mut(project) {
            p.resolve = ResolveState::Running;
            p.wanted = true;
        }
        dependencies.pending.push(Pending {
            project: project.to_owned(),
            job: Job::Resolve {
                rx,
                cancel,
                _folder: folder,
            },
        });
        cx.mark(Invalidation::Dependencies);
        Ok(())
    }

    /// Stop a running resolution.
    pub fn cancel_dependency_resolution(&mut self, project: &str) {
        for p in &self.dependencies.pending {
            if p.project == project
                && let Job::Resolve { cancel, .. } = &p.job
            {
                cancel.cancel();
            }
        }
    }

    /// Forget a resolved graph: the graph read from the files shows again.
    pub fn clear_resolved_dependencies(&mut self, project: &str) {
        let crate::session::Parts {
            mut cx,
            dependencies,
            ..
        } = self.parts(std::time::Instant::now());
        if let Some(p) = dependencies.projects.get_mut(project)
            && p.resolved.take().is_some()
        {
            p.resolve = ResolveState::None;
            p.resolved_stale = false;
            cx.mark(Invalidation::Dependencies);
        }
    }

    /// `project`'s descriptor and dependencies provider.
    pub(crate) fn dependency_provider(
        &self,
        project: &str,
    ) -> Result<(ProjectDescriptor, Arc<dyn LanguageProvider>), String> {
        let p = self
            .dependencies
            .projects
            .get(project)
            .ok_or_else(|| format!("{project} has no dependencies provider"))?;
        Ok((p.descriptor.clone(), Arc::clone(&p.provider)))
    }

    /// `project` has another toolchain: a resolved graph came from the old
    /// one, and a previewed package change names it.
    pub(crate) fn dependencies_toolchain_changed(&mut self, project: &str) {
        if let Some(p) = self.dependencies.projects.get_mut(project)
            && p.resolved.is_some()
        {
            p.resolved_stale = true;
        }
        self.package_ops().toolchain_changed(project);
        self.mark(Invalidation::Dependencies);
    }

    pub(crate) fn package_ops(&mut self) -> &mut crate::package_ops::PackageOps {
        &mut self.dependencies.ops
    }

    /// Each project's newest unused-dependency report, without polling
    /// (P4-017).
    pub fn unused_dependency_reports(&self) -> Vec<crate::package_ops::UnusedDependencies> {
        self.dependencies.ops.unused_reports()
    }

    /// Plan removing a reported dependency: the provider's removal, kept
    /// for review in the package plans like any other (P4-017).
    pub fn plan_dependency_removal(
        &mut self,
        project: &str,
        finding: &ide_languages::packages::DependencyFinding,
    ) -> Result<crate::package_ops::PackagePlanView, String> {
        if finding.issue != ide_languages::packages::DependencyIssue::Unused {
            return Err(format!(
                "{} is an {}: only an unused dependency is removed",
                finding.name,
                finding.issue.label()
            ));
        }
        self.plan_package_operation(
            project,
            ide_languages::packages::PackageRequest::Remove {
                name: finding.name.clone(),
                member: finding.member.clone(),
            },
        )
    }

    /// The latest finished audit of `project`, without polling.
    pub(crate) fn latest_audit(&self, project: &str) -> Option<crate::package_ops::PackageRun> {
        self.dependencies.ops.latest_audit(project)
    }

    pub(crate) fn dependency_supervisor(&self) -> ide_process::Supervisor {
        self.dependencies.supervisor.clone()
    }

    pub(crate) fn mark_dependencies(&mut self) {
        let mut cx = self.parts(std::time::Instant::now()).cx;
        cx.mark(Invalidation::Dependencies);
    }

    /// The paths that bring `package` into `project`'s graph.
    pub fn dependency_paths(&self, project: &str, package: usize) -> Vec<Vec<usize>> {
        self.dependency_graph(project)
            .map(|v| paths_to(&v, package))
            .unwrap_or_default()
    }

    /// Every place `package` is written: its requirements in manifests,
    /// its own manifest, its lockfile entries.
    pub fn dependency_locations(&self, project: &str, package: usize) -> Vec<Spot> {
        let Some(view) = self.dependency_graph(project) else {
            return Vec::new();
        };
        let mut spots: Vec<Spot> = view.package_spots.get(package).cloned().unwrap_or_default();
        for (edge, _) in view.dependents_of(package) {
            if let Some(Some(spot)) = view.edge_spots.get(edge)
                && !spots.contains(spot)
            {
                spots.push(spot.clone());
            }
        }
        spots
    }

    /// What is known about `package` in `project`'s newest graph, and where
    /// its files are when they exist on this machine.
    pub fn dependency_package(&self, project: &str, package: usize) -> Option<PackageDetails> {
        let view = self.dependency_graph(project)?;
        let p = view.graph.packages.get(package)?;
        let root = &self.dependencies.projects.get(project)?.descriptor.root;
        let files = p.info.files.as_deref().and_then(|f| {
            let path = root.join(f);
            let meta = std::fs::metadata(&path).ok()?;
            Some(PackageFiles {
                inside: self.owner_root_respelled(&path).is_some(),
                archive: meta.is_file(),
                path,
            })
        });
        Some(PackageDetails {
            info: p.info.clone(),
            files,
        })
    }

    /// Opens `package`'s files for inspection: an archive inside the open
    /// folders goes to the artifact inspectors (read-only, bounded); a
    /// folder is returned for the frontend to show. Archives outside the
    /// open folders (package caches) are refused with the reason.
    pub fn inspect_dependency(
        &mut self,
        project: &str,
        package: usize,
    ) -> Result<PackageInspection, String> {
        let details = self
            .dependency_package(project, package)
            .ok_or("the package is not in the graph")?;
        let files = details.files.ok_or(
            "where this package's files are is not known, or they are not on this machine: resolve the graph after installing or restoring",
        )?;
        if !files.archive {
            return Ok(PackageInspection::Folder(files.path));
        }
        if !files.inside {
            return Err(format!(
                "{} is outside the open folders; artifacts are inspected only inside them (open its folder to inspect it)",
                files.path.display()
            ));
        }
        self.inspect_artifact(&files.path)
            .map(PackageInspection::Artifact)
    }

    /// What is written at char `offset` of `path`: a requirement or a
    /// package entry, in the newest graph of the project that read it.
    pub fn dependency_at_path(&self, path: &Path, offset: usize) -> Option<DependencyHit> {
        let mut best: Option<DependencyHit> = None;
        let mut consider = |hit: DependencyHit| {
            if best
                .as_ref()
                .is_none_or(|b| hit.spot.chars.len() < b.spot.chars.len())
            {
                best = Some(hit);
            }
        };
        for (id, p) in &self.dependencies.projects {
            let Some(view) = p.resolved.as_ref().or(p.read.as_ref()) else {
                continue;
            };
            let contains =
                |s: &Spot| s.path == path && s.chars.start <= offset && offset <= s.chars.end;
            for (i, spots) in view.package_spots.iter().enumerate() {
                for s in spots.iter().filter(|s| contains(s)) {
                    consider(DependencyHit {
                        project: id.clone(),
                        package: i,
                        edge: None,
                        spot: s.clone(),
                    });
                }
            }
            for (e, s) in view.edge_spots.iter().enumerate() {
                if let Some(s) = s.as_ref().filter(|s| contains(s)) {
                    consider(DependencyHit {
                        project: id.clone(),
                        package: view.graph.edges[e].to,
                        edge: Some(e),
                        spot: s.clone(),
                    });
                }
            }
        }
        best
    }

    /// [`Ide::dependency_at_path`] for an open document.
    pub fn dependency_at(
        &self,
        doc: crate::documents::DocumentId,
        offset: usize,
    ) -> Option<DependencyHit> {
        let path = self.documents.get(&doc)?.path.clone();
        self.dependency_at_path(&path, offset)
    }

    /// Where the package at `offset` of `doc` is written in a file of the
    /// other kind: from a manifest requirement to its lockfile entry, and
    /// from a lockfile entry to the requirements and manifest that bring it
    /// in. Navigation both ways.
    pub fn dependency_counterparts(
        &self,
        doc: crate::documents::DocumentId,
        offset: usize,
    ) -> Vec<Spot> {
        let Some(hit) = self.dependency_at(doc, offset) else {
            return Vec::new();
        };
        let want = match hit.spot.role {
            FileRole::Manifest => FileRole::Lockfile,
            FileRole::Lockfile => FileRole::Manifest,
        };
        self.dependency_locations(&hit.project, hit.package)
            .into_iter()
            .filter(|s| s.role == want)
            .collect()
    }

    /// Go from the dependency at the caret of `doc` to where it is written
    /// in a file of the other kind (manifest to lockfile, lockfile to
    /// manifest). One place navigates; several are offered as a list.
    pub fn go_to_dependency_counterpart(
        &mut self,
        doc: crate::documents::DocumentId,
    ) -> Result<(), String> {
        let head = self
            .documents
            .get(&doc)
            .ok_or("open a document first")?
            .selection
            .head;
        let spots = self.dependency_counterparts(doc, head);
        if spots.is_empty() {
            return Err("no dependency with a lockfile entry or manifest requirement here".into());
        }
        let name = self
            .dependency_at(doc, head)
            .and_then(|h| {
                self.dependency_graph(&h.project)
                    .map(|v| v.graph.packages[h.package].name.clone())
            })
            .unwrap_or_default();
        let items: Vec<crate::semantics::LocationItem> =
            spots.iter().filter_map(|s| self.location_item(s)).collect();
        match items.as_slice() {
            [] => Err("the dependency's file could not be read".into()),
            [one] => {
                let mut events = Vec::new();
                self.go_to_path(&one.path, one.position, &mut events);
                self.pending_events.extend(events);
                (self.waker)();
                Ok(())
            }
            _ => {
                self.show_locations(crate::semantics::LocationList {
                    title: format!("Dependency {name}"),
                    references: false,
                    items,
                    ..Default::default()
                });
                Ok(())
            }
        }
    }

    /// A spot as a location: from the open document, else from the file.
    pub(crate) fn location_item(&self, spot: &Spot) -> Option<crate::semantics::LocationItem> {
        if let Some(doc) = self.documents.values().find(|d| d.path == spot.path) {
            let at = spot.chars.start.min(doc.text.len_chars());
            let position = doc.text.char_to_utf16(at);
            let line = doc.text.char_to_line(at);
            return Some(crate::semantics::LocationItem {
                path: spot.path.clone(),
                position,
                preview: doc
                    .text
                    .line(line)
                    .map(|l| l.to_string().trim_end().to_owned()),
                ..Default::default()
            });
        }
        let meta = std::fs::metadata(&spot.path).ok()?;
        if meta.len() as usize > MAX_DEPENDENCY_FILE {
            return None;
        }
        let text = std::fs::read_to_string(&spot.path).ok()?;
        let (mut line, mut character, mut line_start) = (0u32, 0u32, 0usize);
        for (i, (byte, c)) in text.char_indices().enumerate() {
            if i >= spot.chars.start {
                break;
            }
            if c == '\n' {
                line += 1;
                character = 0;
                line_start = byte + 1;
            } else {
                character += c.len_utf16() as u32;
            }
        }
        let preview = text[line_start..]
            .lines()
            .next()
            .unwrap_or("")
            .trim_end()
            .to_owned();
        Some(crate::semantics::LocationItem {
            path: spot.path.clone(),
            position: ide_text::Utf16Position { line, character },
            preview: Some(preview),
            ..Default::default()
        })
    }

    /// What the package manager of `project` calls `package` of its newest
    /// graph, for changes to it.
    pub fn managed_package_name(&self, project: &str, package: usize) -> Option<String> {
        let view = self.dependency_graph(project)?;
        let provider = self.dependencies.provider_of(project)?;
        Some(provider.managed_name(view.graph.packages.get(package)?))
    }

    /// Versions of the package `name` in `project`'s newest graph (the
    /// completion hook for manifests: offer what is already locked or
    /// resolved).
    pub fn dependency_versions(&self, project: &str, name: &str) -> Vec<String> {
        let Some(view) = self.dependency_graph(project) else {
            return Vec::new();
        };
        let mut versions: Vec<String> = view
            .graph
            .packages
            .iter()
            .filter(|p| p.name == name && p.origin != Origin::Member)
            .filter_map(|p| p.version.clone())
            .collect();
        versions.sort();
        versions.dedup();
        versions
    }

    /// A file changed on disk (`on_disk`: read the graph again) or in the
    /// editor (its ranges no longer match: stale until saved).
    pub(crate) fn dependency_file_changed(&mut self, path: &Path, on_disk: bool) {
        let crate::session::Parts {
            mut cx,
            dependencies,
            ..
        } = self.parts(std::time::Instant::now());
        let reread = dependencies.file_changed(&mut cx, path, on_disk);
        for project in reread {
            self.read_dependencies(&project);
        }
    }

    /// The project whose root holds `path` most closely (for commands at the
    /// cursor).
    pub fn dependency_project_of(&self, path: &Path) -> Option<String> {
        self.dependencies
            .projects
            .values()
            .filter(|p| path.starts_with(&p.descriptor.root))
            .max_by_key(|p| p.descriptor.root.components().count())
            .map(|p| p.descriptor.id.clone())
    }
}

/// A resolution, on its worker thread.
struct ResolveJob {
    descriptor: ProjectDescriptor,
    provider: Arc<dyn LanguageProvider>,
    command: ide_languages::dependencies::ResolveCommand,
    folder: PathBuf,
    path: Vec<PathBuf>,
    homes: Vec<(String, PathBuf)>,
    limits: SnapshotLimits,
    formats: Formats,
    cancel: CancelToken,
    supervisor: ide_process::Supervisor,
}

impl ResolveJob {
    fn run(self) -> Result<DependencyView, String> {
        let failed = |e: String| format!("{e}. Resolving needs {}", self.command.requires);
        let root = &self.descriptor.root;
        let report = run_tool(&ToolRun {
            invocation: &self.command.invocation,
            root,
            cwd_base: root,
            path: &self.path,
            homes: &self.homes,
            supervisor: &self.supervisor,
            cancel: &self.cancel,
            owner: format!("dependencies:{}", self.provider.id()),
            operation: 0,
            holder: ide_process::Holder::Person,
            deadline: RESOLVE_TIME,
            limit: MAX_RESOLVE_OUTPUT,
            stderr_lines: 12,
        })
        .map_err(|e| match e {
            ToolError::Cancelled => "cancelled".to_owned(),
            ToolError::Refused(why) => why,
            ToolError::Missing(why) | ToolError::Failed(why) => failed(why),
        })?;
        if report.stdout_truncated {
            return Err(format!(
                "the tool printed more than {} MiB; the graph is not read",
                MAX_RESOLVE_OUTPUT / (1024 * 1024)
            ));
        }
        let text = match &self.command.output_file {
            Some(name) => {
                if !inside_relative(name) {
                    return Err("the resolving tool's output file is outside its folder".into());
                }
                let path = self.folder.join(name);
                let meta = std::fs::metadata(&path).map_err(|_| {
                    failed(format!(
                        "the tool wrote no graph ({}): {}",
                        report.status,
                        reason(&report.stderr_tail, &report.stdout)
                    ))
                })?;
                if meta.len() as usize > MAX_RESOLVE_OUTPUT {
                    return Err("the tool's graph is larger than its bound".into());
                }
                std::fs::read_to_string(&path).map_err(|e| e.to_string())?
            }
            None => {
                if !report.success && report.stdout.is_empty() {
                    return Err(failed(format!(
                        "the tool failed ({}): {}",
                        report.status,
                        first_line(&report.stderr_tail)
                    )));
                }
                String::from_utf8_lossy(&report.stdout).into_owned()
            }
        };
        // The files, for locations (the static read's list).
        let files =
            list_files(&self.descriptor, self.provider.as_ref(), &self.limits).unwrap_or_default();
        let texts = read_files(root, &files).unwrap_or_default();
        let sources: Vec<DependencySource<'_>> = texts
            .iter()
            .map(|(f, t)| DependencySource {
                path: &f.path,
                role: f.role,
                text: t,
            })
            .collect();
        let output = ResolvedOutput {
            text: &text,
            files: &sources,
            folder: &self.folder,
        };
        let graph =
            guarded(|| self.provider.read_resolved(&self.descriptor, &output)).map_err(|e| {
                if report.success {
                    e
                } else {
                    format!(
                        "{e} (the tool ended with {}: {})",
                        report.status,
                        first_line(&report.stderr_tail)
                    )
                }
            })?;
        if graph.facts != Facts::Resolved {
            return Err("the provider labelled the tool's graph as not resolved".into());
        }
        Ok(view_of(&self.descriptor, graph, &texts, &self.formats))
    }
}

/// Longest reason taken from a tool's output, in characters.
const MAX_REASON: usize = 500;

fn first_line(lines: &[String]) -> String {
    // Gradle says that it failed first, and why below its own heading: what
    // could not be done, then the causes, each behind a `>`.
    let gradle = lines.iter().position(|l| l.trim() == "* What went wrong:");
    let mut lines = lines[gradle.map_or(0, |i| i + 1)..]
        .iter()
        .map(|l| l.trim())
        .skip_while(|l| l.is_empty());
    let Some(first) = lines.next() else {
        return "no message".into();
    };
    let cause = lines
        // Up to `* Try:`. Lines without text may have been left out.
        .take_while(|l| gradle.is_some() && !l.starts_with("* "))
        .filter_map(|l| l.strip_prefix("> "))
        .last();
    match cause {
        Some(cause) => format!("{} ({})", first.trim_end_matches('.'), cause.trim()),
        None => first.to_owned(),
    }
}

/// Why a tool that answers with a file wrote none. Some, Maven among
/// them, say it on standard output between other lines.
fn reason(errors: &[String], output: &[u8]) -> String {
    if errors.iter().any(|l| !l.trim().is_empty()) {
        return first_line(errors);
    }
    let output = String::from_utf8_lossy(output);
    output
        .lines()
        .map(str::trim)
        .find(|l| {
            let bare = l.trim_start_matches('[');
            // That it failed is known; the line that says why comes later.
            bare.get(..5)
                .is_some_and(|w| w.eq_ignore_ascii_case("error"))
                && bare[5..].contains(char::is_alphanumeric)
                && !bare.ends_with("BUILD FAILURE")
        })
        .map_or_else(
            || first_line(&[]),
            |l| {
                let line = ide_process::redaction::redact_log_line(l);
                line.chars().take(MAX_REASON).collect()
            },
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_languages::dependencies::GraphBuilder;

    fn graph(
        edges: &[(usize, usize)],
        members: &[usize],
        names: &[(&str, &str)],
    ) -> DependencyGraph {
        let mut b = GraphBuilder::new(Facts::Locked);
        for (i, (name, version)) in names.iter().enumerate() {
            let origin = if members.contains(&i) {
                Origin::Member
            } else {
                Origin::Registry(None)
            };
            b.package(&format!("{name} {version}"), name, Some(version), origin);
        }
        for &(a, c) in edges {
            b.edge(a, c, DependencyKind::Normal, None, None);
        }
        b.finish()
    }

    #[test]
    fn a_reason_on_standard_output_is_not_lost() {
        let maven = b"[INFO] Scanning for projects...\n[ERROR] BUILD FAILURE\n[ERROR] ------\n[ERROR] Failed to execute goal: status code: 429\n[ERROR] \n";
        assert_eq!(
            reason(&[], maven),
            "[ERROR] Failed to execute goal: status code: 429"
        );
        assert_eq!(reason(&["".into(), "bad".into()], maven), "bad");
        let gradle = "\nFAILURE: Build failed with an exception.\n\n* What went wrong:\nDirectory '/w' does not contain a Gradle build.\n\n* Try:\n> Run gradle init";
        let gradle: Vec<String> = gradle.lines().map(String::from).collect();
        assert_eq!(
            first_line(&gradle),
            "Directory '/w' does not contain a Gradle build."
        );
        let nested = "* What went wrong:\nGradle could not start your build.\n> Cannot create service A.\n   > Access is denied\n\n* Try:\n> Run with --info\n> Get more help at https://help.gradle.org.";
        let nested = nested.lines().filter(|l| !l.is_empty());
        let nested: Vec<String> = nested.map(String::from).collect();
        assert_eq!(
            first_line(&nested),
            "Gradle could not start your build (Access is denied)"
        );
        assert_eq!(reason(&[], b"[INFO] nothing wrong\n"), "no message");
        let long = format!("Error: {}", "x".repeat(5000));
        assert_eq!(reason(&[], long.as_bytes()).chars().count(), MAX_REASON);
    }

    #[test]
    fn depth_duplicates_and_cycles() {
        // app -> a -> b -> a (cycle), app -> c 1, b -> c 2 (duplicate), d unreachable
        let g = graph(
            &[(0, 1), (1, 2), (2, 1), (0, 3), (2, 4), (5, 5)],
            &[0],
            &[
                ("app", "0"),
                ("a", "1"),
                ("b", "1"),
                ("c", "1"),
                ("c", "2"),
                ("d", "1"),
            ],
        );
        let a = analyze(&g);
        assert_eq!(a.roots, [0]);
        assert_eq!(a.depth, [Some(0), Some(1), Some(2), Some(1), Some(3), None]);
        assert_eq!(
            a.duplicates,
            [Duplicate {
                name: "c".into(),
                packages: vec![3, 4]
            }]
        );
        let mut cycles = a.cycles.clone();
        cycles.sort();
        assert_eq!(cycles, [vec![1, 2], vec![5]]);
        assert!(!a.cycles_truncated);
    }

    #[test]
    fn paths_go_through_each_direct_dependent() {
        // app -> a -> x, app -> b -> x
        let g = graph(
            &[(0, 1), (0, 2), (1, 3), (2, 3)],
            &[0],
            &[("app", "0"), ("a", "1"), ("b", "1"), ("x", "1")],
        );
        let view = DependencyView {
            written: Default::default(),
            project: "p".into(),
            analysis: analyze(&g),
            package_spots: vec![Vec::new(); 4],
            edge_spots: vec![None; 4],
            files: Vec::new(),
            graph: g,
        };
        assert_eq!(paths_to(&view, 3), [vec![0, 1, 3], vec![0, 2, 3]]);
        assert_eq!(paths_to(&view, 0), [vec![0]]);
        assert!(paths_to(&view, 9).is_empty());
    }

    #[test]
    fn a_long_chain_and_a_large_cycle_stay_bounded() {
        let n = 20_000;
        let edges: Vec<(usize, usize)> = (0..n).map(|i| (i, (i + 1) % n)).collect();
        let names: Vec<(String, String)> =
            (0..n).map(|i| (format!("p{i}"), "1".to_owned())).collect();
        let names: Vec<(&str, &str)> = names
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let g = graph(&edges, &[0], &names);
        let a = analyze(&g);
        assert_eq!(a.cycles.len(), 1);
        assert_eq!(a.cycles[0].len(), MAX_CYCLE_LENGTH);
        assert!(a.cycles_truncated);
        assert_eq!(a.depth[n - 1], Some((n - 1) as u32));
    }

    #[test]
    fn key_paths_find_their_ranges() {
        let text = "{\n  \"dependencies\": {\n    \"left-pad\": \"^1.3.0\"\n  }\n}\n";
        let analysis = structured::analyze(Format::Json, text, structured::Limits::default());
        let r = key_range(
            &analysis,
            &[
                KeySegment::Name("dependencies".into()),
                KeySegment::Name("left-pad".into()),
            ],
        )
        .unwrap();
        let picked: String = text.chars().skip(r.start).take(r.len()).collect();
        assert_eq!(picked, "\"left-pad\": \"^1.3.0\"");
        assert!(key_range(&analysis, &[KeySegment::Name("devDependencies".into())]).is_none());
        assert!(inside_relative("a/b.toml"));
        assert!(
            !inside_relative("../b.toml") && !inside_relative("/etc/x") && !inside_relative("a//b")
        );
    }
}
