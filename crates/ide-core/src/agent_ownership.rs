//! Scoped writer ownership of agent runs (AW-012, owner decision
//! 2026-12-24): a run that may change the workspace owns the folders it
//! was authorised for, not every open folder. Two writers may work at once
//! only when their folders are shown to be independent:
//!
//! - **Paths.** Canonical folders (symlink aliases resolved) that are the
//!   same or nested overlap.
//! - **Repositories.** Folders in one repository (or linked working trees
//!   sharing its storage) share its index, refs and locks: they overlap.
//!   Found through the version control providers' file-only probes.
//! - **Projects.** A project that spans both, a reference or shared source
//!   between a project in each, or a reference from one into the other
//!   that matched no project: builds and tests of one touch the other.
//! - **Unknown.** Without a complete project model (not discovered yet,
//!   failed or truncated), or with a project in either folder whose
//!   provider left facts unresolved (a reference out of its folder is
//!   reported as such a note), independence cannot be established and the
//!   folders overlap, as before this change.
//!
//! Stateless: ownership is computed from the run records the AI host
//! keeps and checked and recorded in one call on the owner thread, so two
//! starts cannot both pass. Different folders are never assumed isolated:
//! anything the checks cannot tell apart is conservative.

use std::path::{Path, PathBuf};

use super::{Ide, ProjectsState};

/// Most ancestors looked at for an enclosing repository.
const MAX_REPOSITORY_ANCESTORS: usize = 64;

/// Most folders one run may own.
pub const MAX_OWNED_FOLDERS: usize = 32;

/// One folder a run owns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedFolder {
    /// Canonical path, inside an open folder.
    pub path: PathBuf,
    /// The open folder that holds it, and its permission epoch when the
    /// ownership was taken: a change (closed, trust revoked) releases it.
    pub root: PathBuf,
    pub epoch: u64,
    /// The common storage of the repository holding it, if any.
    pub storage: Option<PathBuf>,
}

/// What a writer run owns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ownership {
    pub folders: Vec<OwnedFolder>,
}

impl Ownership {
    pub fn paths(&self) -> Vec<PathBuf> {
        self.folders.iter().map(|f| f.path.clone()).collect()
    }

    /// Whether `path` (canonical) is inside an owned folder.
    pub fn covers(&self, path: &Path) -> bool {
        self.folders.iter().any(|f| path.starts_with(&f.path))
    }
}

/// Why two ownerships cannot be held at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlap {
    /// The same folder, or one inside the other.
    Folders { held: PathBuf, wanted: PathBuf },
    /// Both are in one repository.
    Repository { storage: PathBuf },
    /// A project spans both, or projects in each reference each other.
    Project { project: String },
    /// Independence cannot be established.
    Unknown(String),
}

impl std::fmt::Display for Overlap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Overlap::Folders { held, wanted } if held == wanted => {
                write!(f, "it already changes files in {}", held.display())
            }
            Overlap::Folders { held, wanted } => write!(
                f,
                "it changes files in {}, which overlaps {}",
                held.display(),
                wanted.display()
            ),
            Overlap::Repository { storage } => write!(
                f,
                "both folders are in one repository ({})",
                storage.display()
            ),
            Overlap::Project { project } => {
                write!(f, "the project {project} links both folders")
            }
            Overlap::Unknown(why) => write!(
                f,
                "Sorite cannot tell whether the folders are independent: {why}"
            ),
        }
    }
}

/// `path` with symlinks resolved: the deepest existing ancestor
/// canonicalised, the rest appended (for files not created yet). `None`
/// when nothing of it exists or it climbs with `..`.
pub fn resolve(path: &Path) -> Option<PathBuf> {
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let mut rest = Vec::new();
    let mut probe = path;
    loop {
        if let Ok(found) = crate::workspace::canonicalize(probe) {
            let mut out = found;
            for part in rest.iter().rev() {
                out.push(part);
            }
            return Some(out);
        }
        rest.push(probe.file_name()?.to_owned());
        probe = probe.parent()?;
    }
}

impl Ide {
    /// The ownership of `folders` (each inside an open folder), resolved
    /// and annotated with its repository. Refused for a folder outside
    /// the open ones and past [`MAX_OWNED_FOLDERS`].
    pub fn agent_ownership(&self, folders: &[PathBuf]) -> Result<Ownership, String> {
        if folders.len() > MAX_OWNED_FOLDERS {
            return Err(format!(
                "an agent run may own at most {MAX_OWNED_FOLDERS} folders"
            ));
        }
        let mut out = Ownership::default();
        for folder in folders {
            let path = resolve(folder)
                .filter(|p| p.is_dir())
                .ok_or_else(|| format!("{} is not a folder", folder.display()))?;
            let root = self
                .roots()
                .iter()
                .filter(|r| path.starts_with(r.root()))
                .max_by_key(|r| r.root().components().count())
                .ok_or_else(|| format!("{} is not inside an open folder", path.display()))?;
            if out.folders.iter().any(|f| f.path == path) {
                continue;
            }
            out.folders.push(OwnedFolder {
                storage: self.agent_repository_storage(&path),
                root: root.root().to_path_buf(),
                epoch: root.epoch(),
                path,
            });
        }
        Ok(out)
    }

    /// Every open folder (the scope of a run that names none).
    pub fn agent_ownership_of_all(&self) -> Ownership {
        let all: Vec<PathBuf> = self
            .roots()
            .iter()
            .map(|r| r.root().to_path_buf())
            .collect();
        self.agent_ownership(&all).unwrap_or_default()
    }

    /// Whether `held` still holds: every folder's open folder is open at
    /// the epoch it was taken at. A closed folder or a permission change
    /// releases the ownership.
    pub fn agent_ownership_current(&self, held: &Ownership) -> bool {
        held.folders.iter().all(|f| {
            self.roots()
                .iter()
                .any(|r| r.root() == f.root.as_path() && r.epoch() == f.epoch)
        })
    }

    /// Why `wanted` cannot be held beside `held`, or `None` when they are
    /// independent.
    pub fn agent_overlap(&self, held: &Ownership, wanted: &Ownership) -> Option<Overlap> {
        for a in &held.folders {
            for b in &wanted.folders {
                if a.path.starts_with(&b.path) || b.path.starts_with(&a.path) {
                    return Some(Overlap::Folders {
                        held: a.path.clone(),
                        wanted: b.path.clone(),
                    });
                }
                if let (Some(x), Some(y)) = (&a.storage, &b.storage)
                    && x == y
                {
                    return Some(Overlap::Repository { storage: x.clone() });
                }
            }
        }
        self.agent_project_overlap(held, wanted)
    }

    /// The project model's verdict: a project spanning both, an edge or
    /// an unresolved reference between them; unknown without a complete
    /// model.
    fn agent_project_overlap(&self, a: &Ownership, b: &Ownership) -> Option<Overlap> {
        match self.projects() {
            ProjectsState::Ready(_) => {}
            ProjectsState::NotRequested | ProjectsState::Discovering => {
                return Some(Overlap::Unknown(
                    "projects have not been discovered yet".into(),
                ));
            }
            ProjectsState::Failed(why) => {
                return Some(Overlap::Unknown(format!(
                    "project discovery failed ({why})"
                )));
            }
        }
        let model = self.project_model();
        if model.truncated {
            return Some(Overlap::Unknown(
                "project discovery stopped at a limit".into(),
            ));
        }
        let side = |p: &Path| -> Option<u8> {
            if a.covers(p) {
                Some(0)
            } else if b.covers(p) {
                Some(1)
            } else {
                None
            }
        };
        for project in &model.projects {
            let root = project.root();
            // A project whose root holds folders of both (a workspace
            // around them): its build reaches both.
            let spans = |o: &Ownership| o.folders.iter().any(|f| f.path.starts_with(root));
            if spans(a) && spans(b) {
                return Some(Overlap::Project {
                    project: project.name(),
                });
            }
        }
        // Providers report references they could not resolve (one that
        // leaves its folder, a property in a path) as notes, not paths:
        // such a project may reach the other folder, so independence is
        // not established.
        for project in &model.projects {
            if side(project.root()).is_some()
                && let Some(note) = project.facts().unresolved.first()
            {
                return Some(Overlap::Unknown(format!(
                    "the project {} has facts Sorite could not resolve ({note})",
                    project.name()
                )));
            }
        }
        for edge in &model.edges {
            let (Some(from), Some(to)) =
                (model.projects.get(edge.from), model.projects.get(edge.to))
            else {
                continue;
            };
            if let (Some(x), Some(y)) = (side(from.root()), side(to.root()))
                && x != y
            {
                return Some(Overlap::Project {
                    project: from.name(),
                });
            }
        }
        for (project, path) in &model.unresolved_references {
            let Some(from) = model.projects.get(*project) else {
                continue;
            };
            let target = resolve(path).unwrap_or_else(|| path.clone());
            if let (Some(x), Some(y)) = (side(from.root()), side(&target))
                && x != y
            {
                return Some(Overlap::Project {
                    project: from.name(),
                });
            }
        }
        None
    }

    /// The common storage of the repository holding `path`, through the
    /// version control providers' file-only probes (no process).
    fn agent_repository_storage(&self, path: &Path) -> Option<PathBuf> {
        let providers = self.vcs_admitted_providers();
        let mut dir = Some(path);
        for _ in 0..MAX_REPOSITORY_ANCESTORS {
            let here = dir?;
            for provider in &providers {
                if let Some(repo) = provider.probe(here).into_iter().next() {
                    return Some(resolve(&repo.common_storage).unwrap_or(repo.common_storage));
                }
            }
            dir = here.parent();
        }
        None
    }

    /// Widen writer run `run`'s folders by `folders` (AW-012). Only the
    /// person may (an agent can never widen its own scope), and only when
    /// the wider ownership overlaps no other live writer; checked and
    /// recorded in one call. A read-only run stays read-only.
    pub fn agent_widen_scope(
        &mut self,
        approver: &crate::access::CallContext,
        run: ide_ai::run::RunId,
        folders: &[PathBuf],
    ) -> Result<(), String> {
        if !matches!(approver.origin(), crate::access::Caller::User)
            || !approver.delegates().is_empty()
        {
            return Err("only the person can widen an agent run's folders".into());
        }
        let slot = self
            .ai()
            .agent_slot(run)
            .ok_or_else(|| format!("no agent run {}", run.0))?;
        if !slot.live() {
            return Err(format!("agent run {} has ended", run.0));
        }
        if !slot.writes {
            return Err(format!("agent run {} is read-only", run.0));
        }
        let held = slot.ownership.clone();
        if !held.folders.is_empty() && !self.agent_ownership_current(&held) {
            return Err("a folder of this run closed or its permissions changed".into());
        }
        let mut all = held.paths();
        all.extend(folders.iter().cloned());
        let wanted = self.agent_ownership(&all)?;
        if wanted == held {
            return Ok(());
        }
        if let Some((other, overlap)) = self.ai().agent_writer_overlap(self, &wanted, Some(run)) {
            return Err(format!(
                "agent run {} already changes files here ({overlap}): end it, wait for it, or take over",
                other.0
            ));
        }
        let paths = wanted.paths();
        if let Some(slot) = self.ai_mut().agent_slot_mut(run) {
            slot.ownership = wanted;
            slot.agent.tools.set_write_scope(Some(paths));
        }
        self.mark(crate::invalidations::Invalidation::Ai);
        Ok(())
    }

    /// The folder a task affects: its project's root (a provider task) or
    /// the primary open folder (a custom task), with its working folder.
    pub(crate) fn task_affected_folder(&self, task: &crate::tasks::TaskId) -> Option<PathBuf> {
        let config = self.task_config(task)?;
        let base = match &config.project {
            Some(id) => self.fresh_project(id).map(|p| p.root.clone())?,
            None => self.workspace()?.root().to_path_buf(),
        };
        let home = match &config.cwd {
            Some(cwd) if cwd.is_absolute() => cwd.clone(),
            Some(cwd) => base.join(cwd),
            None => base,
        };
        resolve(&home)
    }
}
