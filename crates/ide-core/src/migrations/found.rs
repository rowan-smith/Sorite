//! What the source says about migrations, read on a background lane.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ide_languages::frameworks::{FrameworkModule, ProjectInput};
use ide_languages::migrations::{FileRead, MigrationProvider, Model, Step, Tool};
use ide_languages::provider::{ProjectDescriptor, TargetKind};

use super::root_of;
use crate::search::{SearchJob, SearchOutput};

/// Files of a project that are read.
pub const MAX_FILES: usize = 50_000;
/// Snapshots of large models are long.
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_PROJECT_FILE: u64 = 1024 * 1024;

/// A project file (`App.csproj`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub file: PathBuf,
    pub name: String,
    /// It builds a program that can be started.
    pub program: bool,
    pub frameworks: Vec<String>,
    /// Units that it uses directly.
    pub uses: Vec<usize>,
}

impl Unit {
    pub fn folder(&self) -> &Path {
        self.file.parent().unwrap_or(&self.file)
    }
}

/// A migration with all its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Migration {
    pub id: String,
    /// The file with its steps, or else the one with its id.
    pub path: PathBuf,
    /// Zero-based.
    pub line: u32,
    /// `None` when no file says them.
    pub steps: Option<Vec<Step>>,
}

/// A context with its migrations in one project. A context can have
/// migrations in several projects, one for each kind of database.
#[derive(Clone)]
pub struct Set {
    pub(super) provider: Arc<dyn MigrationProvider>,
    /// Who runs its tools.
    pub(super) descriptor: Arc<ProjectDescriptor>,
    /// Its simple name.
    pub context: String,
    /// With the namespace, when its declaration was found.
    pub full_name: Option<String>,
    /// Where it is declared.
    pub place: Option<(PathBuf, u32)>,
    /// The project with the migrations, in [`Found::units`].
    pub unit: usize,
    /// Projects that can start with it, the most likely one first.
    pub programs: Vec<usize>,
    /// There is a type that makes the context for the tool.
    pub factory: bool,
    /// The oldest first.
    pub migrations: Vec<Migration>,
    /// The model that was written with the last migration, and its file.
    pub model: Option<(PathBuf, Arc<Model>)>,
    /// The version of the framework, as the project says it or else the
    /// last migration.
    pub version: Option<String>,
    /// The framework's tool, for the first of [`Self::programs`].
    pub tool: Option<Tool>,
}

impl Set {
    pub fn framework(&self) -> &'static str {
        self.provider.name()
    }

    /// How a person gets the tool.
    pub fn install(&self) -> &'static str {
        self.provider.install()
    }

    /// Whether a migration can have this name.
    ///
    /// # Errors
    ///
    /// Why not.
    pub fn check_name(&self, name: &str) -> Result<(), String> {
        self.provider.check_name(name)?;
        let taken =
            (self.migrations.iter()).any(|m| m.id.split_once('_').is_some_and(|(_, n)| n == name));
        match taken {
            true => Err("There is a migration with this name.".into()),
            false => Ok(()),
        }
    }
}

impl std::fmt::Debug for Set {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (f.debug_struct("Set"))
            .field("context", &self.context)
            .field("unit", &self.unit)
            .field("migrations", &self.migrations.len())
            .finish_non_exhaustive()
    }
}

/// Everything that was read.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub roots: Vec<PathBuf>,
    pub units: Vec<Unit>,
    /// By project and name.
    pub sets: Vec<Set>,
    /// Source files that were looked at.
    pub files: usize,
    /// Files that could not be read.
    pub unread: usize,
    /// Migrations without an id. The tool does not see them either.
    pub nameless: usize,
    /// There are more files than are read.
    pub more: bool,
}

pub(super) struct Project {
    pub descriptor: ProjectDescriptor,
    pub provider: Arc<dyn MigrationProvider>,
    /// Says which version a project uses.
    pub detector: Option<Arc<dyn FrameworkModule>>,
}

/// What the lane needs.
pub(crate) struct Work {
    pub(super) listing: SearchJob,
    pub(super) projects: Vec<Project>,
    pub(super) roots: Vec<PathBuf>,
    /// Unsaved documents, read instead of their files.
    pub(super) open: HashMap<PathBuf, String>,
    pub(super) home: Option<PathBuf>,
    pub(super) stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(crate) struct Done {
    pub(super) stop: Arc<AtomicBool>,
    pub(super) found: Result<Found, String>,
}

/// The project files of a project, each once.
fn units_of(project: &ProjectDescriptor, out: &mut Vec<Unit>) -> Vec<usize> {
    let mut ours: Vec<usize> = Vec::new();
    let mut names: HashMap<&str, usize> = HashMap::new();
    for target in &project.targets {
        let Some(package) = target
            .package
            .as_ref()
            .filter(|_| target.kind != TargetKind::Solution)
        else {
            continue;
        };
        let file = ide_languages::project_model::normalize(&project.root.join(package));
        let program = target.kind == TargetKind::Binary;
        let at = match out.iter().position(|u| u.file == file) {
            Some(at) => {
                out[at].program |= program;
                at
            }
            None => {
                out.push(Unit {
                    name: (file.file_stem().unwrap_or_default())
                        .to_string_lossy()
                        .into_owned(),
                    file,
                    program,
                    frameworks: target.frameworks.clone(),
                    uses: Vec::new(),
                });
                out.len() - 1
            }
        };
        names.insert(&target.name, at);
        if !ours.contains(&at) {
            ours.push(at);
        }
    }
    for target in &project.targets {
        let Some(&from) = names.get(target.name.as_str()) else {
            continue;
        };
        for to in target
            .references
            .iter()
            .filter_map(|r| names.get(r.as_str()))
        {
            if !out[from].uses.contains(to) && *to != from {
                out[from].uses.push(*to);
            }
        }
    }
    ours
}

/// `from` and everything that it uses.
pub(super) fn closure(units: &[Unit], from: usize) -> Vec<usize> {
    let mut seen = HashSet::from([from]);
    let mut out = vec![from];
    let mut next = 0;
    while let Some(&at) = out.get(next) {
        next += 1;
        for &to in &units[at].uses {
            if seen.insert(to) {
                out.push(to);
            }
        }
    }
    out
}

/// The folders from `folder` up to `root`.
pub(super) fn up_to(folder: &Path, root: &Path) -> Vec<PathBuf> {
    (folder.ancestors())
        .take_while(|f| f.starts_with(root))
        .map(Path::to_path_buf)
        .collect()
}

impl Work {
    pub(crate) fn run(self) -> Done {
        Done {
            found: self.find(),
            stop: self.stop,
        }
    }

    fn text(&self, path: &Path, max: u64) -> Option<String> {
        match self.open.get(path) {
            Some(text) => Some(text.clone()),
            None => ide_languages::support::read_small_file(path, max),
        }
    }

    fn find(&self) -> Result<Found, String> {
        let SearchOutput::Files(listed, more, _) = self.listing.run() else {
            return Err("The files could not be listed.".into());
        };
        let mut out = Found {
            roots: self.roots.clone(),
            more: more.is_some(),
            ..Found::default()
        };
        let mut seen: HashSet<(usize, &'static str)> = HashSet::new();
        for project in &self.projects {
            // The same project can be in two solutions.
            let units = units_of(&project.descriptor, &mut out.units);
            let framework = project.provider.framework();
            let units: Vec<usize> = (units.into_iter())
                .filter(|u| seen.insert((*u, framework)))
                .collect();
            if !units.is_empty() {
                self.project(project, &units, &listed, &mut out)?;
            }
        }
        out.sets.sort_by(|a, b| {
            let name = |s: &Set| (out.units[s.unit].name.clone(), s.context.clone());
            name(a).cmp(&name(b))
        });
        Ok(out)
    }

    fn project(
        &self,
        project: &Project,
        units: &[usize],
        listed: &[PathBuf],
        out: &mut Found,
    ) -> Result<(), String> {
        let provider = &project.provider;
        // The deepest folder first, so the first that holds a file has it.
        let mut by_depth = units.to_vec();
        by_depth.sort_by_key(|u| std::cmp::Reverse(out.units[*u].folder().components().count()));
        let mut read: Vec<(PathBuf, usize, FileRead)> = Vec::new();
        for path in listed {
            if self.stop.load(Ordering::Relaxed) {
                return Err("Stopped.".into());
            }
            let ours =
                (path.extension()).is_some_and(|e| e.eq_ignore_ascii_case(provider.extension()));
            let holds = |u: &&usize| path.starts_with(out.units[**u].folder());
            let Some(&unit) = by_depth.iter().find(holds).filter(|_| ours) else {
                continue;
            };
            if out.files == MAX_FILES {
                out.more = true;
                break;
            }
            out.files += 1;
            let Some(text) = self.text(path, MAX_BYTES) else {
                out.unread += 1;
                continue;
            };
            if !provider.can_say(&text) {
                continue;
            }
            let said = provider.read(&text);
            if !said.is_empty() {
                read.push((path.clone(), unit, said));
            }
        }
        self.sets(project, units, read, out);
        Ok(())
    }

    /// Put together what belongs to one context in one project.
    fn sets(
        &self,
        project: &Project,
        units: &[usize],
        read: Vec<(PathBuf, usize, FileRead)>,
        out: &mut Found,
    ) {
        #[derive(Default)]
        struct Parts {
            migrations: Vec<Migration>,
            model: Option<(PathBuf, Arc<Model>)>,
        }
        let mut contexts = Vec::new();
        let mut factories = HashSet::new();
        let mut parts: BTreeMap<(usize, String), Parts> = BTreeMap::new();
        // A migration in two files: the same type in the same folder.
        let mut halves: BTreeMap<(usize, PathBuf, String), Vec<(PathBuf, _)>> = BTreeMap::new();
        for (path, unit, said) in read {
            contexts.extend(said.contexts.into_iter().map(|c| (c, path.clone(), unit)));
            factories.extend(said.factories);
            for model in said.models {
                let own = parts.entry((unit, model.context.clone())).or_default();
                own.model = Some((path.clone(), Arc::new(model)));
            }
            for half in said.migrations {
                let folder = path.parent().unwrap_or(&path).to_path_buf();
                let key = (unit, folder, half.type_name.clone());
                halves.entry(key).or_default().push((path.clone(), half));
            }
        }
        for ((unit, ..), all) in halves {
            let id = all.iter().find_map(|(_, h)| h.id.clone());
            let context = all.iter().find_map(|(_, h)| h.context.clone());
            let (Some(id), Some(context)) = (id, context) else {
                out.nameless += 1;
                continue;
            };
            let best = (all.iter().position(|(_, h)| h.steps.is_some())).unwrap_or(0);
            let Some((path, half)) = all.into_iter().nth(best) else {
                continue;
            };
            let own = parts.entry((unit, context)).or_default();
            own.migrations.push(Migration {
                id,
                path,
                line: half.line,
                steps: half.steps,
            });
        }
        // Contexts that have none yet.
        for (context, _, unit) in &contexts {
            let elsewhere = (parts.keys()).any(|(u, c)| {
                *c == context.name && (*u == *unit || closure(&out.units, *u).contains(unit))
            });
            if !elsewhere {
                parts.entry((*unit, context.name.clone())).or_default();
            }
        }
        let versions: HashMap<usize, String> = (units.iter())
            .filter_map(|u| Some((*u, self.version(project, &out.units[*u])?)))
            .collect();
        let descriptor = Arc::new(project.descriptor.clone());
        for ((unit, name), mut own) in parts {
            own.migrations.sort_by(|a, b| a.id.cmp(&b.id));
            let used = closure(&out.units, unit);
            let named = || contexts.iter().filter(|(c, ..)| c.name == name);
            // The one in the project, or in one that it uses; else the only
            // one of that name.
            let declared = (used.iter())
                .find_map(|u| named().find(|(_, _, at)| at == u))
                .or_else(|| named().next().filter(|_| named().count() == 1));
            let mut programs: Vec<usize> = (units.iter().copied())
                .filter(|u| out.units[*u].program && closure(&out.units, *u).contains(&unit))
                .collect();
            programs.sort_by_key(|u| (*u != unit, out.units[*u].name.clone()));
            if programs.is_empty() {
                programs.push(unit);
            }
            let version = (used.iter().chain(&closure(&out.units, programs[0])))
                .find_map(|u| versions.get(u).cloned())
                .or_else(|| own.model.as_ref()?.1.written_by.clone());
            let tool = self.tool(project.provider.as_ref(), &out.units[programs[0]]);
            out.sets.push(Set {
                provider: Arc::clone(&project.provider),
                descriptor: Arc::clone(&descriptor),
                full_name: declared.map(|(c, ..)| c.full_name.clone()),
                place: declared.map(|(c, path, _)| (path.clone(), c.line)),
                factory: factories.contains(&name),
                context: name,
                unit,
                programs,
                migrations: own.migrations,
                model: own.model,
                version,
                tool,
            });
        }
    }

    fn version(&self, project: &Project, unit: &Unit) -> Option<String> {
        let text = self.text(&unit.file, MAX_PROJECT_FILE)?;
        let name = unit.file.file_name()?.to_string_lossy();
        let input = ProjectInput {
            file: Some((&name, &text)),
            target_frameworks: &unit.frameworks,
            facts: &Default::default(),
        };
        project.detector.as_ref()?.detect(&input)?.version
    }

    fn tool(&self, provider: &dyn MigrationProvider, program: &Unit) -> Option<Tool> {
        let root = root_of(&self.roots, &program.file)?;
        provider.tool(&up_to(program.folder(), root), self.home.as_deref())
    }
}
