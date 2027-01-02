//! Search scopes beyond the whole workspace (P4-018): one file, a
//! selection, a project, a project and the workspace projects it depends
//! on, the open editors, the changed files, and dependency sources.
//!
//! A target resolves to a [`WalkPlan`] on the owner thread from state the
//! core already holds (the project model, open documents, version-control
//! status), plus a handful of bounded metadata checks for dependency
//! folders. The plan names the folders to walk, so a project search never
//! walks another project's folders, and files searched as named. The walk
//! itself runs on the background pool like every Find in Files search.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::Ide;
use crate::search::{MAX_SCOPE_PATTERNS, SearchScope};

/// Dependency folders searched by one dependency search.
pub const MAX_DEPENDENCY_FOLDERS: usize = 64;
/// Files a named-file plan (open editors, changed files) holds.
pub const MAX_NAMED_FILES: usize = 10_000;
/// Folders above a dependency file looked at for its package's manifest.
const PACKAGE_ROOT_DEPTH: usize = 8;
/// Vendored dependency folders looked for in a project's root.
const VENDORED: [&str; 4] = ["node_modules", ".venv", "venv", "vendor"];
/// Files that mark a package's own folder.
const PACKAGE_MANIFESTS: [&str; 8] = [
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "setup.py",
    "pom.xml",
    "build.gradle",
    "CMakeLists.txt",
    "METADATA",
];

/// Which files a search covers.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SearchTarget {
    /// Every open folder (the ignore rules apply).
    #[default]
    Workspace,
    /// One file, searched as edited when it is open.
    File { path: PathBuf },
    /// Part of one file: zero-based (line, column in characters) from
    /// `start` to `end`; only matches wholly inside count.
    Selection {
        path: PathBuf,
        start: (usize, usize),
        end: (usize, usize),
    },
    /// A project's source folders, minus its exclusions.
    Project { id: String },
    /// A project and the workspace projects it references, transitively.
    ProjectWithDependencies { id: String },
    /// The files open in editors.
    OpenEditors,
    /// Files version control reports as changed (untracked included).
    ChangedFiles,
    /// A project's dependency sources: vendored dependency folders in its
    /// root and the packages of dependency files open in editors
    /// (read-only caches included). Only on request; bounded.
    DependencySources { id: String },
}

impl SearchTarget {
    /// How lists and history name the target.
    pub fn label(&self) -> String {
        let name = |p: &Path| {
            p.file_name()
                .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into())
        };
        match self {
            SearchTarget::Workspace => "Workspace".into(),
            SearchTarget::File { path } => format!("File {}", name(path)),
            SearchTarget::Selection { path, .. } => format!("Selection in {}", name(path)),
            SearchTarget::Project { id } => format!("Project {}", short(id)),
            SearchTarget::ProjectWithDependencies { id } => {
                format!("Project {} and its dependencies", short(id))
            }
            SearchTarget::OpenEditors => "Open editors".into(),
            SearchTarget::ChangedFiles => "Changed files".into(),
            SearchTarget::DependencySources { id } => {
                format!("Dependency sources of {}", short(id))
            }
        }
    }
}

/// The last part of a provider's project id (`cargo:/x/app` -> `app`).
fn short(id: &str) -> &str {
    id.rsplit(['/', '\\', ':'])
        .find(|s| !s.is_empty())
        .unwrap_or(id)
}

/// A file and the (line, column) start and end of a selection in it.
pub(crate) type SelectionIn = (PathBuf, (usize, usize), (usize, usize));

/// What a search walks and reads.
#[derive(Debug, Clone, Default)]
pub(crate) struct WalkPlan {
    /// Folders inside the open roots to walk; `None` walks every root.
    pub(crate) starts: Option<Vec<PathBuf>>,
    /// Files searched as named (open editors, changed files, one file).
    pub(crate) files: Vec<PathBuf>,
    /// Dependency folders (canonical), walked without the ignore rules.
    pub(crate) dependencies: Vec<PathBuf>,
    /// Only matches inside this range of this file count.
    pub(crate) selection: Option<SelectionIn>,
    /// A refresh: only these files are read again, each only if the
    /// original search covered it.
    pub(crate) refresh: Option<Vec<PathBuf>>,
}

/// One folder walk: the root it belongs to (`None` for a dependency
/// folder), the root, and the folder the walk starts at.
pub(crate) struct WalkUnit {
    pub(crate) root_index: Option<usize>,
    pub(crate) root: PathBuf,
    pub(crate) start: PathBuf,
}

impl WalkPlan {
    pub(crate) fn units(&self, roots: &[PathBuf]) -> Vec<WalkUnit> {
        let mut units = Vec::new();
        match &self.starts {
            None => {
                for (i, root) in roots.iter().enumerate() {
                    units.push(WalkUnit {
                        root_index: Some(i),
                        root: root.clone(),
                        start: root.clone(),
                    });
                }
            }
            Some(starts) => {
                // A folder inside another one is walked with it.
                let starts: BTreeSet<&PathBuf> = starts.iter().collect();
                for start in &starts {
                    if starts.iter().any(|o| o != start && start.starts_with(o)) {
                        continue;
                    }
                    let owner = roots
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| start.starts_with(r))
                        .max_by_key(|(_, r)| r.components().count());
                    if let Some((i, root)) = owner {
                        units.push(WalkUnit {
                            root_index: Some(i),
                            root: root.clone(),
                            start: (*start).clone(),
                        });
                    }
                }
            }
        }
        for dir in &self.dependencies {
            units.push(WalkUnit {
                root_index: None,
                root: dir.clone(),
                start: dir.clone(),
            });
        }
        units
    }

    /// Whether the folder walk covers `path` (inside the open roots).
    pub(crate) fn walks(&self, path: &Path) -> bool {
        match &self.starts {
            None => true,
            Some(starts) => starts.iter().any(|s| path.starts_with(s)),
        }
    }

    pub(crate) fn in_dependencies(&self, path: &Path) -> bool {
        self.dependencies.iter().any(|d| path.starts_with(d))
    }

    pub(crate) fn selection_of(&self, path: &Path) -> Option<((usize, usize), (usize, usize))> {
        self.selection
            .as_ref()
            .filter(|(p, _, _)| p == path)
            .map(|(_, a, b)| (*a, *b))
    }
}

impl Ide {
    /// The plan for `target`, adding the project's exclusions to `scope`.
    pub(crate) fn search_plan(
        &mut self,
        target: &SearchTarget,
        scope: &mut SearchScope,
    ) -> Result<WalkPlan, String> {
        let mut plan = WalkPlan::default();
        match target {
            SearchTarget::Workspace => {}
            SearchTarget::File { path } => {
                plan.starts = Some(Vec::new());
                plan.files.push(path.clone());
            }
            SearchTarget::Selection { path, start, end } => {
                if end < start {
                    return Err("the selection is empty".into());
                }
                plan.starts = Some(Vec::new());
                plan.files.push(path.clone());
                plan.selection = Some((path.clone(), *start, *end));
            }
            SearchTarget::Project { id } => {
                self.project_plan(&[id.as_str()], &mut plan, scope)?;
            }
            SearchTarget::ProjectWithDependencies { id } => {
                let ids = self.project_and_references(id)?;
                let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
                self.project_plan(&ids, &mut plan, scope)?;
            }
            SearchTarget::OpenEditors => {
                let mut files: Vec<PathBuf> =
                    self.editor_documents().map(|d| d.path.clone()).collect();
                files.sort();
                files.dedup();
                files.truncate(MAX_NAMED_FILES);
                if files.is_empty() {
                    return Err("No editors are open".into());
                }
                plan.starts = Some(Vec::new());
                plan.files = files;
            }
            SearchTarget::ChangedFiles => self.changed_files_plan(&mut plan)?,
            SearchTarget::DependencySources { id } => self.dependency_plan(id, &mut plan)?,
        }
        Ok(plan)
    }

    /// `id` and the workspace projects it references, transitively.
    fn project_and_references(&self, id: &str) -> Result<Vec<String>, String> {
        let model = self.project_model.model();
        let first = model
            .projects
            .iter()
            .position(|p| p.id() == id)
            .ok_or_else(|| format!("No project {id}"))?;
        let mut seen = BTreeSet::from([first]);
        let mut queue = vec![first];
        while let Some(at) = queue.pop() {
            for edge in &model.edges {
                if edge.from == at
                    && matches!(edge.kind, crate::project_model::EdgeKind::Reference(_))
                    && seen.insert(edge.to)
                {
                    queue.push(edge.to);
                }
            }
        }
        Ok(seen
            .into_iter()
            .map(|i| model.projects[i].id().to_owned())
            .collect())
    }

    /// Walk the projects' source folders; exclude their exclusions and
    /// (default layouts) nested projects that are not searched too.
    fn project_plan(
        &self,
        ids: &[&str],
        plan: &mut WalkPlan,
        scope: &mut SearchScope,
    ) -> Result<(), String> {
        let model = self.project_model.model();
        let mut starts = Vec::new();
        let mut excluded: Vec<PathBuf> = Vec::new();
        let mut roots: Vec<&Path> = Vec::new();
        for id in ids {
            let project = model
                .project(id)
                .ok_or_else(|| format!("No project {id}"))?;
            roots.push(project.root());
            for set in &project.source_sets {
                if self.owner_root(&set.path).is_some() {
                    starts.push(set.path.clone());
                }
            }
            excluded.extend(project.facts().exclusions.iter().cloned());
            if project.default_layout {
                excluded.extend(
                    project
                        .nested
                        .iter()
                        .map(|&n| model.projects[n].root().to_path_buf()),
                );
            }
        }
        if starts.is_empty() {
            return Err("The project has no source folders in the open folders".into());
        }
        // A folder excluded by one project but searched as another's root
        // stays searched.
        excluded.retain(|e| !roots.iter().any(|r| r.starts_with(e)));
        for path in excluded {
            if let Some(pattern) = self.search_pattern(&path).filter(|p| !p.is_empty())
                && !scope.exclude.contains(&pattern)
            {
                scope.exclude.push(pattern);
            }
        }
        if scope.exclude.len() > MAX_SCOPE_PATTERNS {
            return Err(format!(
                "The project scope needs more than {MAX_SCOPE_PATTERNS} exclusions; search the workspace instead"
            ));
        }
        plan.starts = Some(starts);
        Ok(())
    }

    /// The project's whole folder with its source folders, without what it
    /// excludes and without other projects in it.
    pub(crate) fn whole_project_plan(
        &self,
        id: &str,
        scope: &mut SearchScope,
    ) -> Result<WalkPlan, String> {
        let mut plan = WalkPlan::default();
        self.project_plan(&[id], &mut plan, scope)?;
        let model = self.project_model.model();
        let Some(project) = model.project(id) else {
            return Ok(plan);
        };
        let root = project.root();
        if self.owner_root(root).is_none() {
            return Ok(plan);
        }
        let others = project.nested.iter().map(|&n| model.projects[n].root());
        // A member that this project speaks for has its sources here.
        let own = |other: &Path| {
            let mut sets = project.source_sets.iter();
            other == root || sets.any(|s| s.path.starts_with(other))
        };
        for other in others.filter(|o| !own(o)) {
            if let Some(pattern) = self.search_pattern(other).filter(|p| !p.is_empty())
                && !scope.exclude.contains(&pattern)
            {
                scope.exclude.push(pattern);
            }
        }
        // Too many to tell apart: the source folders are what is sure.
        if scope.exclude.len() > MAX_SCOPE_PATTERNS {
            scope.exclude.clear();
            return Ok({
                let mut plan = WalkPlan::default();
                self.project_plan(&[id], &mut plan, scope)?;
                plan
            });
        }
        plan.starts.get_or_insert_default().push(root.to_path_buf());
        Ok(plan)
    }

    /// Files version control reports as changed; an untracked folder is
    /// walked. Refused (and status started) while status is unknown.
    fn changed_files_plan(&mut self, plan: &mut WalkPlan) -> Result<(), String> {
        if !self.vcs_active() {
            self.vcs_activate();
        }
        if self.vcs_discovering() {
            return Err(
                "Version control is still reading the repositories; search again in a moment"
                    .into(),
            );
        }
        let repos = self.vcs_repositories();
        if repos.is_empty() {
            return Err("No repository: there are no changed files to search".into());
        }
        let mut files = Vec::new();
        let mut starts = Vec::new();
        for repo in repos {
            for (path, status) in self.vcs_changes(&repo.provider, &repo.root) {
                match status.change {
                    ide_vcs::Change::Deleted | ide_vcs::Change::Ignored => {}
                    _ if status.inherited => {}
                    _ => {
                        // An untracked folder is summarised as one entry.
                        if path.is_dir() {
                            starts.push(path);
                        } else {
                            files.push(path);
                        }
                    }
                }
                if files.len() + starts.len() >= MAX_NAMED_FILES {
                    break;
                }
            }
        }
        if files.is_empty() && starts.is_empty() {
            return Err("No changed files".into());
        }
        files.sort();
        files.dedup();
        plan.starts = Some(starts);
        plan.files = files;
        Ok(())
    }

    /// Vendored dependency folders in the project's root and the package
    /// folders of open dependency files.
    fn dependency_plan(&self, id: &str, plan: &mut WalkPlan) -> Result<(), String> {
        let model = self.project_model.model();
        let project = model
            .project(id)
            .ok_or_else(|| format!("No project {id}"))?;
        let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
        for name in VENDORED {
            let dir = project.root().join(name);
            if dir.is_dir() {
                dirs.insert(dir);
            }
        }
        for doc in self.documents() {
            if !matches!(
                self.source_origin(&doc.path),
                crate::semantics::SourceOrigin::Dependency { .. }
            ) {
                continue;
            }
            if let Some(dir) = package_root(&doc.path) {
                dirs.insert(dir);
            }
            if dirs.len() >= MAX_DEPENDENCY_FOLDERS {
                break;
            }
        }
        let mut canonical = Vec::new();
        for dir in dirs.into_iter().take(MAX_DEPENDENCY_FOLDERS) {
            if let Ok(dir) = crate::workspace::canonicalize(&dir) {
                canonical.push(dir);
            }
        }
        // A folder inside another one is walked with it.
        canonical.sort();
        let mut kept: Vec<PathBuf> = Vec::new();
        for dir in canonical {
            if !kept.iter().any(|k| dir.starts_with(k)) {
                kept.push(dir);
            }
        }
        if kept.is_empty() {
            return Err(
                "No dependency sources found: install the project's packages, or open a dependency's file (Go to Definition) first"
                    .into(),
            );
        }
        plan.starts = Some(Vec::new());
        plan.dependencies = kept;
        Ok(())
    }
}

/// The folder of the package a dependency file belongs to: the nearest
/// folder above it with a package manifest.
fn package_root(file: &Path) -> Option<PathBuf> {
    let mut dir = file.parent();
    for _ in 0..PACKAGE_ROOT_DEPTH {
        let d = dir?;
        if PACKAGE_MANIFESTS.iter().any(|m| d.join(m).is_file())
            || d.extension().is_some_and(|e| e == "dist-info")
        {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_starts_are_walked_once_and_need_a_root() {
        let plan = WalkPlan {
            starts: Some(vec![
                PathBuf::from("/w/app/src"),
                PathBuf::from("/w/app/src/inner"),
                PathBuf::from("/elsewhere/x"),
                PathBuf::from("/w/lib"),
            ]),
            ..WalkPlan::default()
        };
        let units = plan.units(&[PathBuf::from("/w")]);
        let starts: Vec<_> = units.iter().map(|u| u.start.clone()).collect();
        assert_eq!(
            starts,
            [PathBuf::from("/w/app/src"), PathBuf::from("/w/lib")]
        );
        assert!(plan.walks(Path::new("/w/app/src/inner/a.rs")));
        assert!(!plan.walks(Path::new("/w/other/a.rs")));
    }

    #[test]
    fn labels_name_the_target() {
        assert_eq!(
            SearchTarget::Project {
                id: "cargo:/w/app".into()
            }
            .label(),
            "Project app"
        );
        assert_eq!(SearchTarget::OpenEditors.label(), "Open editors");
    }
}
