//! The logical project model and workspace graph (P4-007, ADR 0103).
//!
//! Projects, their groups, targets, source sets and references, kept apart
//! from the folder tree and shared by every consumer: language-server
//! routing, tasks, debugging, tests, coverage, search scopes, the AI
//! context and the project view all ask this model which project a file
//! belongs to and what a project is.
//!
//! The model is assembled only from what project providers contribute
//! ([`ide_languages::project_model::ProjectFacts`] on each discovered
//! [`ProjectDescriptor`]); it holds no ecosystem rule. Building it is
//! bounded bookkeeping on the owner thread: discovery itself runs on a
//! background worker, and nothing here reads a file, runs a program or
//! polls.
//!
//! **Membership.** A file belongs to every project with a source set that
//! contains it, minus projects that exclude it. A project without source
//! sets owns its root as main source, except folders of projects nested
//! inside it. A file in two projects (shared or linked source, overlapping
//! layouts) lists both; which one routes its work is the **active
//! context**: the person's explicit choice for that file when it is still
//! valid, else the deepest match (ties by discovery order).
//!
//! **Generations.** Every change of content advances the generation and
//! marks [`Invalidation::Projects`]. A query made against an older
//! generation answers [`Stale`] rather than mixing two models.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_languages::LanguageId;
use ide_languages::project_model::{
    FactOrigin, GroupKind, ProjectFacts, ProjectGroup, ReferenceKind, SourceSet, SourceSetKind,
    Variant,
};
use ide_languages::provider::{DiscoveryReport, ProjectDescriptor, ProviderId};

use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};
use crate::workspace::RootId;

#[path = "project_model/evaluation.rs"]
pub mod evaluation;
pub use evaluation::EvaluationStatus;

/// Projects kept in one model; more are dropped and the model says so.
pub const MAX_MODEL_PROJECTS: usize = 4096;
/// Edges kept in one model.
pub const MAX_MODEL_EDGES: usize = 65_536;
/// Explicit active-context choices kept; the oldest is forgotten first.
pub const MAX_CONTEXT_CHOICES: usize = 1024;
/// Most projects one dependency-closure query visits.
pub const MAX_CLOSURE: usize = MAX_MODEL_PROJECTS;
/// Most notes kept on a model.
const MAX_NOTES: usize = 64;

/// How current the model is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Freshness {
    /// No folder open, or discovery has not run.
    #[default]
    Unavailable,
    /// Discovery is running for the first time.
    Discovering,
    /// Built from the latest discovery.
    Ready,
    /// Project files changed; this is the previous model, kept for routing
    /// until discovery finishes again.
    Stale,
}

impl Freshness {
    pub fn label(self) -> &'static str {
        match self {
            Freshness::Unavailable => "unavailable",
            Freshness::Discovering => "discovering",
            Freshness::Ready => "ready",
            Freshness::Stale => "stale",
        }
    }
}

/// One group of projects (a solution, a Cargo workspace, a Gradle build).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelGroup {
    pub kind: GroupKind,
    pub name: String,
    pub file: PathBuf,
    /// Indexes into [`ProjectModel::projects`], in discovery order.
    pub projects: Vec<usize>,
}

/// One project in the model: the descriptor its provider discovered and
/// what the model derived from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelProject {
    pub descriptor: ProjectDescriptor,
    /// The open root folder that owns the project's root.
    pub root_id: Option<RootId>,
    /// Index into [`ProjectModel::groups`].
    pub group: Option<usize>,
    /// The source sets in force: the provider's, or the root as main
    /// source when it gave none.
    pub source_sets: Vec<SourceSet>,
    /// The provider gave no source sets: the root is main source and
    /// nested projects' folders are not this project's.
    pub default_layout: bool,
    /// Projects whose roots are inside this one's (indexes).
    pub nested: Vec<usize>,
}

impl ModelProject {
    pub fn id(&self) -> &str {
        &self.descriptor.id
    }
    pub fn root(&self) -> &Path {
        &self.descriptor.root
    }
    pub fn language(&self) -> &LanguageId {
        &self.descriptor.language
    }
    pub fn provider(&self) -> &ProviderId {
        &self.descriptor.provider
    }
    pub fn facts(&self) -> &ProjectFacts {
        &self.descriptor.model
    }
    pub fn origin(&self) -> &FactOrigin {
        &self.descriptor.model.origin
    }
    /// A short name: the last folder of the root, or the provider id's
    /// relative part.
    pub fn name(&self) -> String {
        if let Some(name) = self.descriptor.model.meta("name") {
            return name.to_owned();
        }
        self.descriptor
            .root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.descriptor.id.clone())
    }
}

/// What kind of edge joins two projects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EdgeKind {
    /// The provider named the other project as a reference.
    Reference(ReferenceKind),
    /// The two projects list the same source folder (shared or linked
    /// source). Recorded once, from the lower index to the higher.
    SharedSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModelEdge {
    pub from: usize,
    pub to: usize,
    pub kind: EdgeKind,
}

/// Which project a file belongs to and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Membership {
    /// Index into [`ProjectModel::projects`].
    pub project: usize,
    pub kind: SourceSetKind,
    /// Components of the matching source-set path (deeper is closer).
    pub depth: usize,
}

/// The answer to a query made against a model that has since changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stale {
    pub asked: u64,
    pub current: u64,
}

impl std::fmt::Display for Stale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the project model changed (generation {} is now {}); ask again",
            self.asked, self.current
        )
    }
}

/// The workspace's logical project model. Immutable once built; consumers
/// hold an `Arc` and compare [`ProjectModel::generation`].
///
/// A model that is only labelled anew, stale while discovery runs again,
/// shares its contents with the one before it.
#[derive(Debug, Clone, Default)]
pub struct ProjectModel {
    pub generation: u64,
    pub freshness: Freshness,
    contents: Arc<ModelContents>,
}

impl std::ops::Deref for ProjectModel {
    type Target = ModelContents;

    fn deref(&self) -> &ModelContents {
        &self.contents
    }
}

/// What a [`ProjectModel`] says about the workspace.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ModelContents {
    pub groups: Vec<ModelGroup>,
    pub projects: Vec<ModelProject>,
    pub edges: Vec<ModelEdge>,
    /// References that matched no discovered project, kept rather than
    /// guessed: `(project, referenced path)`.
    pub unresolved_references: Vec<(usize, PathBuf)>,
    /// Limits hit and provider contributions trimmed.
    pub notes: Vec<String>,
    /// The discovery or the model hit a limit: projects may be missing.
    pub truncated: bool,
    /// Source-set folder -> `(project, kind)`.
    by_folder: HashMap<PathBuf, Vec<(usize, SourceSetKind)>>,
    /// Excluded folder -> projects that exclude it.
    excluded: HashMap<PathBuf, Vec<usize>>,
    by_id: HashMap<String, usize>,
}

/// Two models are the same when they say the same, whatever their label.
impl PartialEq for ProjectModel {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.contents, &other.contents) || self.contents == other.contents
    }
}

impl ProjectModel {
    /// Build a model from a discovery report and the open roots
    /// (`(id, canonical path)`). Pure and bounded.
    pub fn build(report: &DiscoveryReport, roots: &[(RootId, PathBuf)]) -> ProjectModel {
        Self::build_with(report, roots, &|_| None)
    }

    /// [`ProjectModel::build`], with `overlay` replacing a project's facts
    /// (evaluated models, P4-008).
    pub(crate) fn build_with(
        report: &DiscoveryReport,
        roots: &[(RootId, PathBuf)],
        overlay: &dyn Fn(&ProjectDescriptor) -> Option<ProjectFacts>,
    ) -> ProjectModel {
        ProjectModel {
            generation: 0,
            freshness: Freshness::Ready,
            contents: Arc::new(ModelContents::build(report, roots, overlay)),
        }
    }
}

impl ModelContents {
    fn build(
        report: &DiscoveryReport,
        roots: &[(RootId, PathBuf)],
        overlay: &dyn Fn(&ProjectDescriptor) -> Option<ProjectFacts>,
    ) -> ModelContents {
        let mut model = ModelContents {
            truncated: report.truncated,
            ..ModelContents::default()
        };
        let mut descriptors: Vec<&ProjectDescriptor> = report.projects.iter().collect();
        if descriptors.len() > MAX_MODEL_PROJECTS {
            model.note(format!(
                "{} projects beyond {MAX_MODEL_PROJECTS} were left out",
                descriptors.len() - MAX_MODEL_PROJECTS
            ));
            model.truncated = true;
            descriptors.truncate(MAX_MODEL_PROJECTS);
        }
        // Projects, with bounded facts.
        let mut groups: BTreeMap<(PathBuf, GroupKind), usize> = BTreeMap::new();
        for descriptor in descriptors {
            if model.by_id.contains_key(&descriptor.id) {
                model.note(format!("project {} was discovered twice", descriptor.id));
                continue;
            }
            let mut descriptor = descriptor.clone();
            let facts =
                overlay(&descriptor).unwrap_or_else(|| std::mem::take(&mut descriptor.model));
            let (facts, notes) = facts.bounded();
            for n in notes {
                model.note(format!("{}: {n}", descriptor.id));
            }
            descriptor.model = facts;
            let root_id = roots
                .iter()
                .filter(|(_, path)| descriptor.root.starts_with(path))
                .max_by_key(|(_, path)| path.components().count())
                .map(|(id, _)| *id);
            let default_layout = descriptor.model.source_sets.is_empty();
            let source_sets = if default_layout {
                vec![SourceSet {
                    kind: SourceSetKind::Main,
                    path: descriptor.root.clone(),
                    target: None,
                }]
            } else {
                descriptor.model.source_sets.clone()
            };
            let index = model.projects.len();
            let group = descriptor.model.group.as_ref().map(|g: &ProjectGroup| {
                let next = model.groups.len();
                let at = *groups.entry((g.file.clone(), g.kind)).or_insert(next);
                if at == next {
                    model.groups.push(ModelGroup {
                        kind: g.kind,
                        name: g.name.clone(),
                        file: g.file.clone(),
                        projects: Vec::new(),
                    });
                }
                model.groups[at].projects.push(index);
                at
            });
            model.by_id.insert(descriptor.id.clone(), index);
            model.projects.push(ModelProject {
                descriptor,
                root_id,
                group,
                source_sets,
                default_layout,
                nested: Vec::new(),
            });
        }
        // Nesting (roots inside roots).
        let roots_by_path: HashMap<PathBuf, Vec<usize>> = {
            let mut map: HashMap<PathBuf, Vec<usize>> = HashMap::new();
            for (i, p) in model.projects.iter().enumerate() {
                map.entry(p.root().to_path_buf()).or_default().push(i);
            }
            map
        };
        for i in 0..model.projects.len() {
            let root = model.projects[i].root().to_path_buf();
            let mut ancestor = root.parent();
            while let Some(dir) = ancestor {
                if let Some(outer) = roots_by_path.get(dir) {
                    for &o in outer {
                        model.projects[o].nested.push(i);
                    }
                    break;
                }
                ancestor = dir.parent();
            }
        }
        // Folder indexes.
        for (i, p) in model.projects.iter().enumerate() {
            for set in &p.source_sets {
                model
                    .by_folder
                    .entry(set.path.clone())
                    .or_default()
                    .push((i, set.kind));
            }
            for ex in &p.descriptor.model.exclusions {
                model.excluded.entry(ex.clone()).or_default().push(i);
            }
        }
        // Edges: references, then shared source.
        let mut edges: BTreeSet<ModelEdge> = BTreeSet::new();
        let mut unresolved = Vec::new();
        for (i, p) in model.projects.iter().enumerate() {
            for reference in &p.descriptor.model.references {
                match model.resolve_reference(&reference.path, &roots_by_path) {
                    Some(to) if to != i => {
                        edges.insert(ModelEdge {
                            from: i,
                            to,
                            kind: EdgeKind::Reference(reference.kind),
                        });
                    }
                    Some(_) => {}
                    None => unresolved.push((i, reference.path.clone())),
                }
            }
        }
        // Shared source: a source set at or inside another project's
        // explicit source set (default layouts overlap by nesting, which
        // membership resolves, so they never count). A folder that every
        // project lists makes an edge for each pair: past the bound, none
        // is added, and the references stay.
        let mut left_out = false;
        'shared: for (i, p) in model.projects.iter().enumerate() {
            if p.default_layout {
                continue;
            }
            for set in &p.source_sets {
                let mut dir = Some(set.path.as_path());
                while let Some(d) = dir {
                    for &(j, _) in model.by_folder.get(d).into_iter().flatten() {
                        if j == i || model.projects[j].default_layout {
                            continue;
                        }
                        let edge = ModelEdge {
                            from: i.min(j),
                            to: i.max(j),
                            kind: EdgeKind::SharedSource,
                        };
                        if edges.contains(&edge) {
                            continue;
                        }
                        if edges.len() >= MAX_MODEL_EDGES {
                            left_out = true;
                            break 'shared;
                        }
                        edges.insert(edge);
                    }
                    dir = d.parent();
                }
            }
        }
        if left_out || edges.len() > MAX_MODEL_EDGES {
            model.note(format!("edges beyond {MAX_MODEL_EDGES} were left out"));
            model.truncated = true;
        }
        model.edges = edges.into_iter().take(MAX_MODEL_EDGES).collect();
        unresolved.truncate(MAX_MODEL_EDGES);
        model.unresolved_references = unresolved;
        model
    }

    fn note(&mut self, note: String) {
        if self.notes.len() < MAX_NOTES {
            self.notes.push(note);
        }
    }

    /// The project a reference path names: a project whose root is the
    /// path, or whose root holds the path as its project file.
    fn resolve_reference(
        &self,
        path: &Path,
        roots: &HashMap<PathBuf, Vec<usize>>,
    ) -> Option<usize> {
        // A folder: the first project rooted there.
        if let Some(found) = roots.get(path) {
            return found.first().copied();
        }
        let parent = path.parent()?;
        let found = roots.get(parent)?;
        let file = path.file_name()?.to_string_lossy();
        found
            .iter()
            .copied()
            .find(|&i| {
                self.projects[i].descriptor.targets.iter().any(|t| {
                    t.package
                        .as_deref()
                        .is_some_and(|p| Path::new(p).file_name() == Some(file.as_ref().as_ref()))
                })
            })
            .or_else(|| (found.len() == 1).then(|| found[0]))
    }

    pub fn project(&self, id: &str) -> Option<&ModelProject> {
        self.by_id.get(id).map(|&i| &self.projects[i])
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// Every project `path` belongs to, closest first. Walks the path's
    /// folders once: O(depth), whatever the number of projects.
    pub fn membership(&self, path: &Path) -> Vec<Membership> {
        let mut found: Vec<Membership> = Vec::new();
        let mut excluded: BTreeMap<usize, usize> = BTreeMap::new();
        let mut dir = Some(path);
        while let Some(d) = dir {
            let depth = d.components().count();
            if let Some(ex) = self.excluded.get(d) {
                for &p in ex {
                    excluded.entry(p).or_insert(depth);
                }
            }
            if let Some(owners) = self.by_folder.get(d) {
                for &(project, kind) in owners {
                    if found.iter().any(|m| m.project == project) {
                        continue;
                    }
                    // Excluded below the source-set folder.
                    if excluded.get(&project).is_some_and(|&at| at > depth) {
                        continue;
                    }
                    found.push(Membership {
                        project,
                        kind,
                        depth,
                    });
                }
            }
            dir = d.parent();
        }
        // A default layout does not claim files of a project nested in it.
        let claimed: Vec<usize> = found.iter().map(|m| m.project).collect();
        found.retain(|m| {
            let p = &self.projects[m.project];
            // `nested` is in ascending order.
            let nested = |c: &usize| p.nested.binary_search(c).is_ok();
            !(p.default_layout && claimed.iter().any(nested))
        });
        found.sort_by(|a, b| b.depth.cmp(&a.depth).then(a.project.cmp(&b.project)));
        found
    }

    /// `start` and every project it reaches through reference edges, in
    /// breadth-first order; cycles are visited once.
    pub fn dependency_closure(&self, start: usize) -> Vec<usize> {
        let n = self.projects.len();
        let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); n];
        for e in &self.edges {
            if matches!(e.kind, EdgeKind::Reference(_)) {
                adjacency[e.from].push(e.to);
            }
        }
        let mut seen = vec![false; n];
        let mut order = Vec::new();
        let mut queue = VecDeque::from([start]);
        while let Some(p) = queue.pop_front() {
            if p >= n || seen[p] || order.len() >= MAX_CLOSURE {
                continue;
            }
            seen[p] = true;
            order.push(p);
            queue.extend(adjacency[p].iter().copied().filter(|&t| !seen[t]));
        }
        order
    }

    /// Projects that reference `project`, directly.
    pub fn dependents(&self, project: usize) -> Vec<usize> {
        self.edges
            .iter()
            .filter(|e| e.to == project && matches!(e.kind, EdgeKind::Reference(_)))
            .map(|e| e.from)
            .collect()
    }

    /// Whether the reference edges contain a cycle (reported, never an
    /// error: ecosystems allow some).
    pub fn has_reference_cycle(&self) -> bool {
        let n = self.projects.len();
        let mut state = vec![0u8; n];
        let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); n];
        for e in &self.edges {
            if matches!(e.kind, EdgeKind::Reference(_)) {
                adjacency[e.from].push(e.to);
            }
        }
        for s in 0..n {
            if state[s] != 0 {
                continue;
            }
            let mut stack = vec![(s, 0usize)];
            state[s] = 1;
            while let Some((node, next)) = stack.pop() {
                if let Some(&to) = adjacency[node].get(next) {
                    stack.push((node, next + 1));
                    match state[to] {
                        0 => {
                            state[to] = 1;
                            stack.push((to, 0));
                        }
                        1 => return true,
                        _ => {}
                    }
                } else {
                    state[node] = 2;
                }
            }
        }
        false
    }

    /// The classification keys of a project (ADR 0065): `project.<language>`,
    /// `build-system.<provider local name>` and `project.group.<kind>`.
    pub fn classification(&self, project: usize) -> Vec<String> {
        let Some(p) = self.projects.get(project) else {
            return Vec::new();
        };
        let mut keys = vec![format!("project.{}", p.language().as_str())];
        if let Some(system) = p.facts().meta("build-system") {
            keys.push(format!("build-system.{system}"));
        }
        if let Some(g) = p.group {
            keys.push(format!("project.group.{}", self.groups[g].kind.key()));
        }
        keys
    }

    /// The classification keys of a file: `role.test` or `role.generated`
    /// from the active membership.
    pub fn file_classification(&self, path: &Path) -> Option<&'static str> {
        match self.membership(path).first()?.kind {
            SourceSetKind::Test => Some("role.test"),
            SourceSetKind::Generated => Some("role.generated"),
            _ => None,
        }
    }
}

/// A node of the workspace dependency graph.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum GraphNode {
    /// Index into the model's projects.
    Project(usize),
    /// A package, by the id its dependency graph gave.
    Package(String),
}

/// The workspace dependency graph: project references and package
/// dependencies in one query (P4-007). Package edges exist only for
/// projects whose dependency graph was read (Phase 3 028); the others are
/// listed in `packages_unread`, never assumed empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceGraph {
    pub generation: u64,
    pub edges: Vec<(GraphNode, GraphNode)>,
    pub packages_unread: Vec<usize>,
}

/// The subsystem: the current model and the person's active-context
/// choices.
#[derive(Debug, Default)]
pub(crate) struct ProjectModelState {
    model: Arc<ProjectModel>,
    next_generation: u64,
    /// File -> chosen project id, oldest first.
    contexts: VecDeque<(PathBuf, String)>,
    /// Project id -> chosen configuration and variant (layered over the
    /// workspace and user defaults; see [`crate::Ide::project_setting`]).
    project_settings: BTreeMap<String, BTreeMap<String, String>>,
    /// Evaluated models the person asked for (P4-008).
    evaluations: evaluation::Evaluations,
}

impl ProjectModelState {
    pub(crate) fn model(&self) -> &Arc<ProjectModel> {
        &self.model
    }

    /// Install a newly built model; advances the generation only when the
    /// content changed.
    pub(crate) fn install(&mut self, cx: &mut Cx<'_>, mut model: ProjectModel) {
        if *self.model == model && self.model.freshness == model.freshness {
            return;
        }
        let content_changed = *self.model != model;
        if content_changed {
            self.next_generation += 1;
        }
        model.generation = self.next_generation;
        self.model = Arc::new(model);
        cx.mark(Invalidation::Projects);
    }

    /// Discovery restarted: keep the model for routing, labelled.
    pub(crate) fn set_freshness(&mut self, cx: &mut Cx<'_>, freshness: Freshness) {
        if self.model.freshness == freshness {
            return;
        }
        let mut model = (*self.model).clone();
        model.freshness = freshness;
        self.model = Arc::new(model);
        cx.mark(Invalidation::Projects);
    }

    pub(crate) fn clear(&mut self, cx: &mut Cx<'_>) {
        if self.model.projects.is_empty() && self.model.freshness == Freshness::Unavailable {
            return;
        }
        self.next_generation += 1;
        self.model = Arc::new(ProjectModel {
            generation: self.next_generation,
            ..ProjectModel::default()
        });
        cx.mark(Invalidation::Projects);
    }

    pub(crate) fn context_choice(&self, path: &Path) -> Option<&str> {
        self.contexts
            .iter()
            .rev()
            .find(|(p, _)| p == path)
            .map(|(_, id)| id.as_str())
    }

    pub(crate) fn choose_context(&mut self, cx: &mut Cx<'_>, path: PathBuf, project: String) {
        self.contexts.retain(|(p, _)| *p != path);
        if self.contexts.len() >= MAX_CONTEXT_CHOICES {
            self.contexts.pop_front();
        }
        self.contexts.push_back((path, project));
        cx.mark(Invalidation::Projects);
    }

    pub(crate) fn contexts(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.contexts
            .iter()
            .map(|(p, id)| (p.as_path(), id.as_str()))
    }

    pub(crate) fn set_project_setting(
        &mut self,
        cx: &mut Cx<'_>,
        project: &str,
        key: &str,
        value: Option<String>,
    ) {
        let entry = self.project_settings.entry(project.to_owned()).or_default();
        let changed = match value {
            Some(v) => entry.insert(key.to_owned(), v.clone()).as_ref() != Some(&v),
            None => entry.remove(key).is_some(),
        };
        if entry.is_empty() {
            self.project_settings.remove(project);
        }
        if changed {
            cx.mark(Invalidation::Projects);
        }
    }

    pub(crate) fn project_setting(&self, project: &str, key: &str) -> Option<&str> {
        self.project_settings
            .get(project)?
            .get(key)
            .map(String::as_str)
    }

    pub(crate) fn project_settings(&self) -> &BTreeMap<String, BTreeMap<String, String>> {
        &self.project_settings
    }
}

impl Subsystem for ProjectModelState {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        self.evaluations.poll(cx);
    }

    fn permission_changed(&mut self, cx: &mut Cx<'_>) {
        // An evaluation runs workspace code: it stops when trust goes.
        if self
            .evaluations
            .cancel_where(|_, root| !cx.may_execute_in(root))
        {
            cx.mark(Invalidation::Projects);
        }
    }

    fn shutdown(&mut self) {
        self.evaluations.shutdown();
    }

    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        let roots = cx.root_paths();
        if roots.is_empty() {
            self.contexts.clear();
            self.project_settings.clear();
            self.evaluations.clear();
            self.clear(cx);
        } else {
            self.contexts
                .retain(|(p, _)| roots.iter().any(|r| p.starts_with(r)));
            self.evaluations
                .cancel_where(|_, root| !roots.iter().any(|r| root.starts_with(r)));
        }
    }
}

/// Settings a project may override (layered over the workspace and the
/// user's). Only model-owned keys in this slice.
pub const PROJECT_SETTING_KEYS: &[&str] = &["project.configuration", "project.variant"];

/// Where a layered setting's value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingLayer {
    Project,
    Workspace,
    User,
}

/// The variants that are a choice: those of a target built in several ways
/// (two target frameworks, two feature sets). A module or package that is
/// its target's only variant describes a part of the project, and nothing
/// can be asked to follow it.
fn alternatives(variants: &[Variant]) -> Vec<String> {
    let several = |v: &Variant| variants.iter().filter(|o| o.target == v.target).count() > 1;
    let choices = variants.iter().filter(|v| several(v));
    choices.map(|v| v.name.clone()).collect()
}

impl crate::Ide {
    /// The logical project model (an immutable snapshot).
    pub fn project_model(&self) -> Arc<ProjectModel> {
        Arc::clone(self.project_model.model())
    }

    /// The model, if it is still the generation the caller built on.
    pub fn project_model_at(&self, generation: u64) -> Result<Arc<ProjectModel>, Stale> {
        let model = self.project_model.model();
        if model.generation == generation {
            Ok(Arc::clone(model))
        } else {
            Err(Stale {
                asked: generation,
                current: model.generation,
            })
        }
    }

    /// The descriptor of project `id` from the shared model.
    pub fn project(&self, id: &str) -> Option<&ProjectDescriptor> {
        self.project_model
            .model()
            .project(id)
            .map(|p| &p.descriptor)
    }

    /// Project `id`, only when the model is built from the latest
    /// discovery (callers that must not act on a stale model).
    pub fn fresh_project(&self, id: &str) -> Option<&ProjectDescriptor> {
        let model = self.project_model.model();
        if model.freshness != Freshness::Ready {
            return None;
        }
        model.project(id).map(|p| &p.descriptor)
    }

    /// Every project `path` belongs to (ids), closest first.
    pub fn projects_of(&self, path: &Path) -> Vec<String> {
        let model = self.project_model.model();
        model
            .membership(path)
            .into_iter()
            .map(|m| model.projects[m.project].id().to_owned())
            .collect()
    }

    /// The project that routes work for `path`: the person's explicit
    /// choice while it still contains the file, else the closest match.
    pub fn project_context_for(&self, path: &Path) -> Option<&ProjectDescriptor> {
        let model = self.project_model.model();
        let members = model.membership(path);
        let chosen = self.project_model.context_choice(path).and_then(|id| {
            members
                .iter()
                .find(|m| model.projects[m.project].id() == id)
        });
        let m = chosen.or(members.first())?;
        Some(&model.projects[m.project].descriptor)
    }

    /// Choose the project that routes work for `path` (a file in several
    /// projects). Refused when the file is not in that project.
    pub fn set_project_context(&mut self, path: &Path, project: &str) -> Result<(), String> {
        if !self.projects_of(path).iter().any(|p| p == project) {
            return Err(format!("{} is not in project {project}", path.display()));
        }
        let crate::session::Parts {
            mut cx,
            project_model,
            ..
        } = self.parts(std::time::Instant::now());
        project_model.choose_context(&mut cx, path.to_path_buf(), project.to_owned());
        Ok(())
    }

    /// A search scope covering project `id`'s source sets, minus its
    /// exclusions and the folders of projects nested in a default layout
    /// (the "Project" search scope). `None` for an unknown project or one
    /// outside the open folders.
    pub fn project_search_scope(&self, id: &str) -> Option<crate::search::SearchScope> {
        let model = self.project_model.model();
        let project = model.project(id)?;
        let pattern = |path: &Path| self.search_pattern(path);
        let mut scope = crate::search::SearchScope::default();
        for set in &project.source_sets {
            let p = pattern(&set.path)?;
            if p.is_empty() {
                // The whole single root: no include filter.
                scope.include.clear();
                break;
            }
            scope.include.push(p);
        }
        let mut excluded: Vec<&Path> = project
            .facts()
            .exclusions
            .iter()
            .map(PathBuf::as_path)
            .collect();
        if project.default_layout {
            excluded.extend(project.nested.iter().map(|&n| model.projects[n].root()));
        }
        scope.exclude = excluded
            .into_iter()
            .filter_map(&pattern)
            .filter(|p| !p.is_empty())
            .collect();
        scope.include.truncate(crate::search::MAX_SCOPE_PATTERNS);
        scope.exclude.truncate(crate::search::MAX_SCOPE_PATTERNS);
        Some(scope)
    }

    /// A folder as a search scope pattern: relative to the root that owns
    /// it, after the root's label when several are open (empty for a
    /// whole single root). `None` outside the open folders.
    pub(crate) fn search_pattern(&self, path: &Path) -> Option<String> {
        let labelled = self.roots.len() > 1;
        let root = self.owner_root(path)?;
        let rel = path.strip_prefix(root.root()).ok()?;
        let rel = rel.to_string_lossy().replace('\\', "/");
        Some(match (labelled, rel.is_empty()) {
            (true, true) => root.label().to_owned(),
            (true, false) => format!("{}/{rel}", root.label()),
            (false, true) => String::new(),
            (false, false) => rel,
        })
    }

    /// Explicit active-context choices, for session persistence.
    pub fn project_context_choices(&self) -> Vec<(PathBuf, String)> {
        self.project_model
            .contexts()
            .map(|(p, id)| (p.to_path_buf(), id.to_owned()))
            .collect()
    }

    /// A project setting, layered: the project's own value, else the
    /// workspace's, else the user's. Today only [`PROJECT_SETTING_KEYS`]
    /// have a project layer and neither workspace nor user layer sets
    /// them, so the answer is the project's value or `None`.
    pub fn project_setting(&self, project: &str, key: &str) -> Option<(String, SettingLayer)> {
        self.project_model
            .project_setting(project, key)
            .map(|v| (v.to_owned(), SettingLayer::Project))
    }

    /// The build configurations and variants the project routing `path`
    /// declares, for choosing which one its language server follows
    /// (P4-022): its id and the choices, each `(key, value, current)`,
    /// with a `(key, None, ..)` entry per key for the server's default.
    /// `None` when the file is in no project or there is nothing to choose.
    #[allow(clippy::type_complexity)]
    pub fn build_context_choices(
        &self,
        path: &Path,
    ) -> Option<(String, Vec<(&'static str, Option<String>, bool)>)> {
        let project = self.project_context_for(path)?;
        let mut choices = Vec::new();
        for key in PROJECT_SETTING_KEYS {
            let declared: Vec<String> = match *key {
                "project.configuration" => project.model.configurations.clone(),
                _ => alternatives(&project.model.variants),
            };
            let current = self.project_setting(&project.id, key).map(|(v, _)| v);
            // A choice made before stays visible, so it can be taken back.
            if declared.is_empty() && current.is_none() {
                continue;
            }
            choices.push((*key, None, current.is_none()));
            for value in declared {
                let selected = current.as_deref() == Some(value.as_str());
                choices.push((*key, Some(value), selected));
            }
        }
        (!choices.is_empty()).then(|| (project.id.clone(), choices))
    }

    /// Set (or clear) a project's value for one of [`PROJECT_SETTING_KEYS`].
    /// Configurations and variants must be ones the project declares.
    pub fn set_project_setting(
        &mut self,
        project: &str,
        key: &str,
        value: Option<&str>,
    ) -> Result<(), String> {
        if !PROJECT_SETTING_KEYS.contains(&key) {
            return Err(format!("{key} has no project layer"));
        }
        let descriptor = self
            .project(project)
            .ok_or_else(|| format!("{project} is not a discovered project"))?;
        if let Some(v) = value {
            let allowed: Vec<&str> = match key {
                "project.configuration" => descriptor
                    .model
                    .configurations
                    .iter()
                    .map(String::as_str)
                    .collect(),
                _ => descriptor
                    .model
                    .variants
                    .iter()
                    .map(|v| v.name.as_str())
                    .collect(),
            };
            if !allowed.contains(&v) {
                return Err(format!("{project} has no {key} named {v}"));
            }
        }
        let crate::session::Parts {
            mut cx,
            project_model,
            ..
        } = self.parts(std::time::Instant::now());
        project_model.set_project_setting(&mut cx, project, key, value.map(str::to_owned));
        // The project's language server follows the selection where it
        // can: only its own service restarts.
        self.selection_changed(project);
        Ok(())
    }

    /// All project-layer settings, for session persistence.
    pub fn project_settings_snapshot(&self) -> BTreeMap<String, BTreeMap<String, String>> {
        self.project_model.project_settings().clone()
    }

    /// The workspace dependency graph: project references from the model
    /// and package dependencies from the dependency graphs already read.
    pub fn workspace_dependency_graph(&self) -> WorkspaceGraph {
        let model = self.project_model.model();
        let mut graph = WorkspaceGraph {
            generation: model.generation,
            ..WorkspaceGraph::default()
        };
        for e in &model.edges {
            if matches!(e.kind, EdgeKind::Reference(_)) {
                graph
                    .edges
                    .push((GraphNode::Project(e.from), GraphNode::Project(e.to)));
            }
        }
        for (i, p) in model.projects.iter().enumerate() {
            match self.dependency_graph(p.id()) {
                Some(view) => {
                    for package in view.direct_package_ids() {
                        graph
                            .edges
                            .push((GraphNode::Project(i), GraphNode::Package(package)));
                    }
                }
                None => graph.packages_unread.push(i),
            }
        }
        graph.edges.truncate(MAX_MODEL_EDGES);
        graph
    }

    /// Label the model and leave it as it is: discovery runs again, or it
    /// ended with the report the model was built from.
    pub(crate) fn project_model_is(&mut self, freshness: Freshness) {
        let crate::session::Parts {
            mut cx,
            project_model,
            ..
        } = self.parts(std::time::Instant::now());
        project_model.set_freshness(&mut cx, freshness);
    }

    /// Rebuild the model from the current (or stale) discovery report.
    ///
    /// The cost grows with the number of projects, so what only labels the
    /// model anew calls [`Ide::project_model_is`].
    pub(crate) fn project_model_rebuild(&mut self) {
        let roots: Vec<(RootId, PathBuf)> = self
            .roots
            .iter()
            .map(|r| (r.id(), r.root().to_path_buf()))
            .collect();
        let evaluations = &mut self.project_model.evaluations;
        let report = match (&self.projects, &self.stale_projects) {
            (crate::ProjectsState::Ready(report), _) => Some((report, None)),
            (_, Some(report)) => Some((report, Some(Freshness::Stale))),
            _ => None,
        };
        if let Some((report, None)) = &report {
            let ids: BTreeSet<&str> = report.projects.iter().map(|p| p.id.as_str()).collect();
            evaluations.retain(&ids);
        }
        let evaluations = &self.project_model.evaluations;
        let state = report.map(|(report, freshness)| {
            (
                ProjectModel::build_with(report, &roots, &|d| evaluations.overlay(d)),
                freshness,
            )
        });
        let discovering = matches!(self.projects, crate::ProjectsState::Discovering);
        let crate::session::Parts {
            mut cx,
            project_model,
            ..
        } = self.parts(std::time::Instant::now());
        match state {
            Some((model, freshness)) => {
                project_model.install(&mut cx, model);
                if let Some(f) = freshness {
                    project_model.set_freshness(&mut cx, f);
                }
            }
            None if discovering => {
                project_model.clear(&mut cx);
                project_model.set_freshness(&mut cx, Freshness::Discovering);
            }
            None => project_model.clear(&mut cx),
        }
    }
}

#[cfg(test)]
#[path = "project_model/tests.rs"]
mod tests;
