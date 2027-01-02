//! Framework facts (P4-020 and P4-021, proposed ADR 0109): the host of
//! [`ide_languages::frameworks`] modules.
//!
//! On request, for one project: the modules of every language provider
//! read the project's files as written (project files bounded) and say
//! whether the project uses their framework; the detected modules then
//! read the project's files, as Find in Files lists them, on a worker.
//! Links to types and members are resolved from the same files'
//! declarations (syntax): one match is resolved, several are ambiguous,
//! none is unresolved. Nothing runs until asked, nothing polls, and no
//! workspace code runs.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;

use ide_languages::GrammarId;
use ide_languages::components::ComponentReader;
pub use ide_languages::frameworks::{Basis, FactKind};
use ide_languages::frameworks::{
    Detected, FactLink, FileInput, FrameworkFact, FrameworkModule, FrameworkRun, FrameworkStart,
    ProjectInput,
};
use ide_languages::injection::{Counts, Wiring, settled};
use ide_languages::provider::TaskAction;
use ide_languages::relations::DeclaredName;

use crate::Ide;
use crate::components::Known;
use crate::components::joined::{Read, Settings, join};
use crate::injection::{Declared, Wire, Wired};
use crate::invalidations::Invalidation;
use crate::runconfig::{RunConfiguration, RunKind};
use crate::search_targets::SearchTarget;

/// Files a framework scan reads.
pub const MAX_FRAMEWORK_FILES: usize = 20_000;
/// Facts kept for a project.
pub const MAX_FRAMEWORK_FACTS: usize = 10_000;
/// Questions of classes that may turn out not to be registered, while the
/// scan runs: any class has constructors.
const MAX_UNSETTLED: usize = 200_000;
/// Declarations kept for resolving links.
pub const MAX_LINK_DECLARATIONS: usize = 200_000;
/// Largest project file read for detection.
pub const MAX_PROJECT_FILE: usize = 256 * 1024;
/// Largest source file read.
pub const MAX_SOURCE_FILE: usize = 1024 * 1024;
/// Places listed for an ambiguous link.
pub const MAX_AMBIGUOUS: usize = 20;

/// A framework found in the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedFramework {
    pub module: &'static str,
    pub name: &'static str,
    /// Versions the module supports (`8`, `9`, `10`).
    pub supported: &'static [&'static str],
    pub version: Option<String>,
    pub evidence: String,
    /// The project file that showed it.
    pub file: Option<PathBuf>,
}

impl DetectedFramework {
    /// Whether the detected version is one the module supports (`None`
    /// when the version is not known).
    pub fn version_supported(&self) -> Option<bool> {
        self.version
            .as_ref()
            .map(|v| self.supported.iter().any(|s| s == v))
    }
}

/// A place in the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub path: PathBuf,
    pub line: u32,
    pub character: u32,
    pub name: String,
}

/// Where a fact's link leads, as far as syntax can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Resolved(Place),
    /// Several declarations carry the name.
    Ambiguous(Vec<Place>),
    /// No declaration in the project carries it (a library type, a
    /// generated one, or a name written differently).
    Unresolved(String),
}

/// One fact with its file and resolved link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactItem {
    pub kind: FactKind,
    pub name: String,
    pub detail: String,
    pub basis: Basis,
    /// The framework's shown name.
    pub framework: &'static str,
    pub place: Place,
    pub link: Option<LinkTarget>,
    /// How to run it, when the module says it can be run. A configuration
    /// is made of it by [`Ide::framework_run_configuration`].
    pub run: Option<FrameworkRun>,
}

/// A problem across the project's facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingItem {
    pub rule: &'static str,
    pub message: String,
    /// Indexes into [`FrameworkReport::facts`].
    pub facts: Vec<usize>,
    pub basis: Basis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportState {
    Running,
    Done,
    Failed(String),
}

/// What the scan of one project found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameworkReport {
    pub project: String,
    pub state: ReportState,
    pub frameworks: Vec<DetectedFramework>,
    pub facts: Vec<FactItem>,
    pub findings: Vec<FindingItem>,
    pub files_read: usize,
    pub truncated: Option<String>,
    /// Who is registered and who asks, while the Dependency Injection
    /// Explorer is on and a framework of the project says it.
    pub injection: Option<Arc<Wired>>,
    /// The components of its user interfaces, while an extension that shows
    /// them is on and the project uses its framework.
    pub components: Option<Arc<Known>>,
}

impl FrameworkReport {
    /// Facts of one kind, in order.
    pub fn of_kind(&self, kind: FactKind) -> impl Iterator<Item = (usize, &FactItem)> {
        self.facts
            .iter()
            .enumerate()
            .filter(move |(_, f)| f.kind == kind)
    }
}

type Answer = Result<Scan, String>;

#[derive(Debug)]
struct Scan {
    frameworks: Vec<DetectedFramework>,
    facts: Vec<FactItem>,
    findings: Vec<FindingItem>,
    files_read: usize,
    truncated: Option<String>,
    injection: Option<Arc<Wired>>,
    components: Option<Arc<Known>>,
}

#[derive(Debug, Default)]
pub(crate) struct FrameworkState {
    report: Option<FrameworkReport>,
    job: Option<(Receiver<Answer>, Arc<AtomicBool>)>,
}

impl Ide {
    /// Every framework module of the language providers.
    pub fn framework_modules(&self) -> Vec<Arc<dyn FrameworkModule>> {
        let mut out: Vec<Arc<dyn FrameworkModule>> = Vec::new();
        for p in self.providers().iter() {
            for m in p.framework_modules() {
                if !out.iter().any(|o| o.spec().id == m.spec().id) {
                    out.push(m);
                }
            }
        }
        out
    }

    /// The projects whose language has a framework module that fits: id and
    /// name.
    pub fn framework_projects(
        &self,
        fits: &dyn Fn(&dyn FrameworkModule) -> bool,
    ) -> Vec<(String, String)> {
        let Some(report) = self.current_or_stale_projects() else {
            return Vec::new();
        };
        let with = |provider: &ide_languages::provider::ProviderId| {
            self.providers().iter().any(|p| {
                p.id() == provider && p.framework_modules().iter().any(|m| fits(m.as_ref()))
            })
        };
        let projects = report.projects.iter().filter(|p| with(&p.provider));
        let name = |root: &Path| {
            let folder = self.owner_root(root).map_or(root, |w| {
                root.strip_prefix(w.root())
                    .ok()
                    .filter(|r| !r.as_os_str().is_empty())
                    .unwrap_or(w.root())
            });
            match folder.is_absolute() {
                true => folder
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                false => folder.display().to_string(),
            }
        };
        projects
            .map(|p| {
                (
                    p.id.clone(),
                    format!("{} ({})", name(&p.root), p.language.as_str()),
                )
            })
            .collect()
    }

    /// The project of `path` for framework facts.
    pub fn framework_project_of(&self, path: &Path) -> Option<String> {
        self.project_context_for(path).map(|p| p.id.clone())
    }

    /// Detect the frameworks of project `id` and collect their facts on a
    /// worker. Replaces a running scan.
    pub fn request_framework_facts(&mut self, id: &str) -> Result<(), String> {
        let project = self
            .project(id)
            .cloned()
            .ok_or_else(|| format!("No project {id}"))?;
        // The modules of the provider that discovered the project: a
        // folder that is both a Python and a JavaScript project (a uv and
        // a Bun workspace at one root) reports Node in its JavaScript
        // project only.
        let modules: Vec<Arc<dyn FrameworkModule>> = self
            .providers()
            .iter()
            .filter(|p| *p.id() == project.provider)
            .flat_map(|p| p.framework_modules())
            .collect();
        if modules.is_empty() {
            return Err(format!(
                "No framework support for {} projects yet",
                project.language.as_str()
            ));
        }
        self.cancel_framework_facts();
        let cancel = Arc::new(AtomicBool::new(false));
        let components = self.component_modules();
        let limits = crate::search::SearchLimits {
            max_files: MAX_FRAMEWORK_FILES,
            ..crate::search::SearchLimits::default()
        };
        // Components also live beside the source folders (`stories`).
        let whole = modules.iter().any(|m| components.contains(&m.spec().id));
        let listing = if whole {
            self.plan_whole_project_job(id, limits, Arc::clone(&cancel))?
        } else {
            let target = SearchTarget::Project { id: id.to_owned() };
            self.plan_listing_job(&target, limits, Arc::clone(&cancel))?
        };
        let sources: Option<Vec<PathBuf>> = whole.then(|| {
            let sets = self.project_model.model().project(id);
            let sets = sets.into_iter().flat_map(|p| &p.source_sets);
            sets.map(|s| s.path.clone()).collect()
        });
        let open: HashMap<PathBuf, String> = self
            .documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| (d.path.clone(), d.text.text()))
            .collect();
        let grammars: HashMap<String, GrammarId> =
            crate::indexing::declarations::grammar_extensions(self.languages())
                .into_iter()
                .collect();
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let stop = Arc::clone(&cancel);
        let injection = self.injection_on();
        std::thread::Builder::new()
            .name("framework-facts".into())
            .spawn(move || {
                let detected = detect(&project, &modules);
                let units = units_of(&project, &modules);
                let answer = if detected.is_empty() {
                    Ok(Scan {
                        frameworks: Vec::new(),
                        facts: Vec::new(),
                        findings: Vec::new(),
                        files_read: 0,
                        truncated: None,
                        injection: None,
                        components: None,
                    })
                } else {
                    match listing.run() {
                        crate::search::SearchOutput::Files(files, truncated, _) => Ok(scan(
                            Layout {
                                root: &project.root,
                                units: &units,
                                with_injection: injection,
                                components_of: &components,
                                sources: sources.as_deref(),
                            },
                            detected,
                            &files,
                            &grammars,
                            &open,
                            truncated,
                            &stop,
                        )),
                        crate::search::SearchOutput::Text(_) => Err("the listing failed".into()),
                    }
                };
                let _ = tx.send(answer);
                waker();
            })
            .map_err(|e| format!("could not start the scan: {e}"))?;
        self.semantic.frameworks.job = Some((rx, cancel));
        self.semantic.frameworks.report = Some(FrameworkReport {
            project: id.to_owned(),
            state: ReportState::Running,
            frameworks: Vec::new(),
            facts: Vec::new(),
            findings: Vec::new(),
            files_read: 0,
            truncated: None,
            injection: None,
            components: None,
        });
        self.injection_scan_begins();
        self.component_scan_begins();
        self.mark(Invalidation::Search);
        Ok(())
    }

    pub fn cancel_framework_facts(&mut self) {
        if let Some((_, cancel)) = self.semantic.frameworks.job.take() {
            cancel.store(true, Ordering::Relaxed);
            self.semantic.frameworks.report = None;
            self.mark(Invalidation::Search);
        }
    }

    pub fn framework_report(&self) -> Option<&FrameworkReport> {
        self.semantic.frameworks.report.as_ref()
    }

    /// Open a fact's or link's place in the editor.
    pub fn open_framework_place(&mut self, place: &Place) -> Vec<crate::IdeEvent> {
        let mut events = Vec::new();
        let position = ide_text::Utf16Position {
            line: place.line,
            character: place.character,
        };
        self.go_to_path(&place.path, position, &mut events);
        events
    }

    /// The run configuration fact `index` of the report offers, for the
    /// person to change and save. It names a module, a launch profile or
    /// a task the project already has; making it runs nothing and saves
    /// nothing.
    pub fn framework_run_configuration(&self, index: usize) -> Result<RunConfiguration, String> {
        let report = self
            .framework_report()
            .ok_or("the frameworks were not read yet")?;
        let fact = report.facts.get(index).ok_or("no such fact")?;
        let run = fact
            .run
            .as_ref()
            .ok_or_else(|| format!("{} cannot be run", fact.name))?;
        let project = self
            .project(&report.project)
            .ok_or("the project is no longer open; scan again")?;
        let mut config = RunConfiguration::new("", &run.name, RunKind::Launch);
        config.project = Some(project.id.clone());
        config.cwd.clone_from(&run.folder);
        match &run.start {
            FrameworkStart::Module { module, args } => {
                config.module = Some(module.clone());
                config.args.clone_from(args);
            }
            FrameworkStart::LaunchProfile { profile } => {
                config.target =
                    Some(profile_target(project, &fact.place.path).ok_or_else(|| {
                        format!("no runnable project beside {}", fact.place.path.display())
                    })?);
                config.launch_profile = Some(profile.clone());
            }
            FrameworkStart::Task { id } => {
                let task = self
                    .current_or_stale_projects()
                    .and_then(|r| {
                        r.tasks
                            .iter()
                            .find(|t| t.project == project.id && t.id == *id)
                    })
                    .ok_or_else(|| format!("the project no longer offers {}", run.name))?;
                config.kind = match task.action {
                    TaskAction::Run => RunKind::Launch,
                    TaskAction::Test => RunKind::Test,
                    TaskAction::Build => RunKind::Build,
                    other => {
                        return Err(format!(
                            "{} is a {} task; run it from Tasks",
                            run.name,
                            other.label().to_lowercase()
                        ));
                    }
                };
                config.provider = Some(task.provider.to_string());
                config.target = Some(id.clone());
            }
        }
        config.id = self.free_run_id(&run.name);
        Ok(config)
    }

    /// Forget what is known of injection only.
    pub(crate) fn clear_injection(&mut self) {
        if let Some(report) = &mut self.semantic.frameworks.report {
            report.injection = None;
        }
    }

    /// Forget what is known of components only.
    pub(crate) fn clear_components(&mut self) {
        if let Some(report) = &mut self.semantic.frameworks.report {
            report.components = None;
        }
    }

    pub fn clear_framework_report(&mut self) {
        self.cancel_framework_facts();
        self.semantic.frameworks.report = None;
    }

    /// Collect a finished scan (from [`Ide::poll`]).
    pub(crate) fn framework_tick(&mut self) -> bool {
        let Some((rx, _)) = &self.semantic.frameworks.job else {
            return false;
        };
        let Ok(answer) = rx.try_recv() else {
            return false;
        };
        self.semantic.frameworks.job = None;
        if let Some(report) = &mut self.semantic.frameworks.report {
            match answer {
                Ok(scan) => {
                    report.frameworks = scan.frameworks;
                    report.facts = scan.facts;
                    report.findings = scan.findings;
                    report.files_read = scan.files_read;
                    report.truncated = scan.truncated;
                    report.injection = scan.injection;
                    report.components = scan.components;
                    report.state = ReportState::Done;
                }
                Err(e) => report.state = ReportState::Failed(e),
            }
        }
        self.api_code_tick();
        self.mark(Invalidation::Search);
        true
    }
}

struct Active {
    module: Arc<dyn FrameworkModule>,
    detected: DetectedFramework,
    needs_facts: bool,
    /// The units (package folders) it was detected in: it reads only
    /// their files, so a Vue module does not read an Angular package of
    /// the same workspace.
    units: Vec<PathBuf>,
}

/// The frameworks `project`'s files as written show, without reading its
/// sources, and whether only a scan of them could confirm it. Runs on a
/// worker (P4-035).
pub(crate) fn detected_in(
    project: &ide_languages::provider::ProjectDescriptor,
    modules: &[Arc<dyn FrameworkModule>],
) -> Vec<(DetectedFramework, bool)> {
    let mut out: Vec<(DetectedFramework, bool)> = Vec::new();
    for active in detect(project, modules) {
        match out
            .iter_mut()
            .find(|(d, _)| d.module == active.detected.module)
        {
            Some((_, needs_facts)) => *needs_facts &= active.needs_facts,
            None => out.push((active.detected, active.needs_facts)),
        }
    }
    out
}

/// The runnable target of the project file whose folder holds `file`
/// (`Shop/Properties/launchSettings.json` is `Shop/Shop.csproj`'s); the
/// deepest such folder wins.
fn profile_target(
    project: &ide_languages::provider::ProjectDescriptor,
    file: &Path,
) -> Option<String> {
    project
        .targets
        .iter()
        .filter(|t| t.kind == ide_languages::provider::TargetKind::Binary)
        .filter_map(|t| {
            let package = project.root.join(t.package.as_ref()?);
            let folder = package.parent()?;
            file.starts_with(folder)
                .then(|| (folder.components().count(), t.name.clone()))
        })
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, name)| name)
}

/// The folders of the project's project files (its targets' packages),
/// deepest first: a file belongs to the first that contains it. A
/// workspace-level project (a solution with many project files) is so
/// split into the units the compiler builds separately.
fn units_of(
    project: &ide_languages::provider::ProjectDescriptor,
    modules: &[Arc<dyn FrameworkModule>],
) -> Vec<PathBuf> {
    let wanted = build_file_names(modules);
    let mut units: Vec<PathBuf> = project
        .targets
        .iter()
        .filter_map(|t| t.package.as_ref())
        .filter_map(|p| {
            let path = package_path(project, p);
            // A target names its project file (.NET) or its folder. A
            // folder is a unit of its own only with a build file there
            // (a JavaScript package); a Python import package is part of
            // the distribution around it.
            if path.is_dir() {
                (path == project.root || wanted.iter().any(|n| path.join(n).is_file()))
                    .then_some(path)
            } else {
                path.parent().map(Path::to_path_buf)
            }
        })
        .collect();
    units.sort_by(|a, b| {
        (std::cmp::Reverse(a.components().count()), a)
            .cmp(&(std::cmp::Reverse(b.components().count()), b))
    });
    units.dedup();
    units
}

/// The build files any module reads, sorted.
fn build_file_names(modules: &[Arc<dyn FrameworkModule>]) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = modules
        .iter()
        .flat_map(|m| m.spec().project_files.iter().copied())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// Where a target's package is: its path under the root, or the root when
/// the package is a name rather than a path (a Cargo package).
fn package_path(project: &ide_languages::provider::ProjectDescriptor, package: &str) -> PathBuf {
    let path = project.root.join(package);
    if path.exists() {
        path
    } else {
        project.root.clone()
    }
}

/// The unit `path` belongs to (an index into `units`), if any.
fn unit_of(units: &[PathBuf], path: &Path) -> Option<usize> {
    units.iter().position(|u| path.starts_with(u))
}

/// Detection from each project file of the project (its targets'
/// packages), or from the facts alone when it names none.
fn detect(
    project: &ide_languages::provider::ProjectDescriptor,
    modules: &[Arc<dyn FrameworkModule>],
) -> Vec<Active> {
    // Each target's project file (as named) or, for a target naming a
    // folder, the build files any module reads there.
    let wanted = build_file_names(modules);
    let mut packages: Vec<(PathBuf, Vec<String>)> = Vec::new();
    for target in &project.targets {
        let Some(package) = &target.package else {
            continue;
        };
        let path = package_path(project, package);
        match packages.iter_mut().find(|(p, _)| *p == path) {
            // Several targets of one package: keep their frameworks.
            Some((_, frameworks)) => {
                for f in &target.frameworks {
                    if !frameworks.contains(f) {
                        frameworks.push(f.clone());
                    }
                }
            }
            None => packages.push((path, target.frameworks.clone())),
        }
    }
    if packages.is_empty() {
        packages.push((project.root.clone(), Vec::new()));
    }
    // (package, files read there as (path, text), target frameworks)
    type Files = Vec<(PathBuf, Option<String>)>;
    let read = |path: &Path| {
        crate::fsio::read_bounded(path, MAX_PROJECT_FILE)
            .ok()
            .and_then(|(b, _)| String::from_utf8(b).ok())
    };
    let mut files: Vec<(Files, Vec<String>, PathBuf)> = Vec::new();
    for (path, frameworks) in packages {
        let unit = if path.is_dir() {
            path.clone()
        } else {
            path.parent().map(Path::to_path_buf).unwrap_or_default()
        };
        let found: Files = if path.is_dir() {
            wanted
                .iter()
                .map(|n| path.join(n))
                .filter(|p| p.is_file())
                .map(|p| {
                    let text = read(&p);
                    (p, text)
                })
                .collect()
        } else {
            let text = read(&path);
            vec![(path, text)]
        };
        files.push((found, frameworks, unit));
    }
    let mut out: Vec<Active> = Vec::new();
    for module in modules {
        let own = module.spec().project_files;
        for (found, frameworks, unit) in &files {
            // The module's build files in the order it names them (the
            // first that detects it wins), or the target's own project
            // file when it names none.
            let mut picks: Vec<&(PathBuf, Option<String>)> = found
                .iter()
                .filter(|(p, _)| {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy())
                        .unwrap_or_default();
                    if own.is_empty() {
                        !wanted.iter().any(|w| w.eq_ignore_ascii_case(&name))
                    } else {
                        own.iter().any(|w| w.eq_ignore_ascii_case(&name))
                    }
                })
                .collect();
            picks.sort_by_key(|(p, _)| {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default();
                own.iter().position(|w| w.eq_ignore_ascii_case(&name))
            });
            // With no build file, detection still sees the project facts.
            let mut inputs: Vec<(Option<PathBuf>, Option<&str>)> = picks
                .iter()
                .map(|(p, t)| (Some(p.clone()), t.as_deref()))
                .collect();
            if inputs.is_empty() {
                inputs.push((None, None));
            }
            let detected = inputs.into_iter().find_map(|(path, text)| {
                let name = path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let input = ProjectInput {
                    file: text.map(|t| (name.as_str(), t)),
                    target_frameworks: frameworks,
                    facts: &project.model,
                };
                module.detect(&input).map(|d| (path.clone(), d))
            });
            let Some((
                path,
                Detected {
                    version,
                    evidence,
                    needs_facts,
                },
            )) = detected
            else {
                continue;
            };
            let spec = module.spec();
            // Detected in another unit already: add this one, and take
            // its version when the first unit stated none.
            if let Some(existing) = out.iter_mut().find(|a| a.detected.module == spec.id) {
                existing.units.push(unit.clone());
                existing.needs_facts &= needs_facts;
                if existing.detected.version.is_none() && version.is_some() {
                    existing.detected.version = version;
                    existing.detected.evidence = evidence;
                    existing.detected.file = path.clone();
                }
                continue;
            }
            out.push(Active {
                module: Arc::clone(module),
                detected: DetectedFramework {
                    module: spec.id,
                    name: spec.name,
                    supported: spec.versions,
                    version,
                    evidence,
                    file: path.clone(),
                },
                needs_facts,
                units: vec![unit.clone()],
            });
        }
    }
    out
}

#[derive(Debug, Clone)]
struct Decl {
    path: PathBuf,
    line: u32,
    character: u32,
    name: String,
    is_type: bool,
    callable: bool,
    container: Option<String>,
}

/// Where the project is: its root and its units ([`units_of`]).
struct Layout<'a> {
    root: &'a Path,
    units: &'a [PathBuf],
    /// Whether who is registered and who asks is brought together.
    with_injection: bool,
    /// The modules whose components are read.
    components_of: &'a [&'static str],
    /// The folders whose files give facts, where the listing has more.
    sources: Option<&'a [PathBuf]>,
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// The worker's part: read the files the detected modules read, collect
/// facts and declarations, resolve links, inspect.
fn scan(
    layout: Layout<'_>,
    active: Vec<Active>,
    files: &[PathBuf],
    grammars: &HashMap<String, GrammarId>,
    open: &HashMap<PathBuf, String>,
    listing_truncated: Option<String>,
    stop: &AtomicBool,
) -> Scan {
    let Layout {
        root,
        units,
        with_injection,
        components_of,
        sources,
    } = layout;
    // One reader: what it knows of a project is one whole.
    let reader = (active.iter().enumerate())
        .filter(|(_, a)| components_of.contains(&a.module.spec().id))
        .find_map(|(i, a)| Some((i, a.module.components()?)));
    let mut read: Vec<Read> = Vec::new();
    let mut raw: Vec<(usize, PathBuf, FrameworkFact)> = Vec::new();
    let mut decls: Vec<Decl> = Vec::new();
    let mut truncated = listing_truncated;
    let mut files_read = 0;
    let mut unsettled = 0;
    let limits = ide_languages::declarations::DeclarationLimits {
        max_bytes: MAX_SOURCE_FILE,
        max_declarations: 10_000,
        ..Default::default()
    };
    for path in files {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let rel = relative(root, path);
        // Files any detected module reads give declarations for links
        // (a class library's types); only the modules detected in the
        // file's unit read its facts.
        let source = sources.is_none_or(|all| all.iter().any(|s| path.starts_with(s)));
        let wanted: Vec<usize> = active
            .iter()
            .enumerate()
            .filter(|(_, a)| source && a.module.spec().reads(&rel))
            .map(|(i, _)| i)
            .collect();
        let own_unit = unit_of(units, path).map(|u| &units[u]);
        let readers: Vec<usize> = wanted
            .iter()
            .copied()
            .filter(|i| {
                active[*i].module.reads_whole_project()
                    || own_unit.is_none_or(|u| active[*i].units.contains(u))
            })
            .collect();
        let ext = rel
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        let shown = reader.filter(|(i, r)| {
            r.extensions().contains(&ext.as_str())
                && own_unit.is_none_or(|u| active[*i].units.contains(u))
        });
        if wanted.is_empty() && shown.is_none() {
            continue;
        }
        let text = match open.get(path) {
            Some(t) => t.clone(),
            None => match crate::fsio::read_bounded(path, MAX_SOURCE_FILE) {
                Ok((b, _)) => match String::from_utf8(b) {
                    Ok(t) => t,
                    Err(_) => continue,
                },
                Err(_) => continue,
            },
        };
        files_read += 1;
        if let Some((_, reader)) = shown {
            let declarations = &Vec::new;
            let says = reader.read(&FileInput {
                rel: &rel,
                text: &text,
                declarations,
            });
            read.push(Read {
                rel: rel.clone(),
                says,
            });
        }
        if wanted.is_empty() {
            continue;
        }
        let found = grammars
            .get(&ext)
            .and_then(|g| ide_languages::declarations::declarations(*g, &text, &limits).ok())
            .map(|d| d.items)
            .unwrap_or_default();
        if decls.len() < MAX_LINK_DECLARATIONS {
            decls.extend(found.iter().map(|d| Decl {
                path: path.clone(),
                line: d.line,
                character: d.character,
                name: d.name.clone(),
                is_type: d.kind.is_type(),
                callable: matches!(
                    d.kind,
                    ide_languages::declarations::DeclarationKind::Method
                        | ide_languages::declarations::DeclarationKind::Function
                ),
                container: d.container.clone(),
            }));
        }
        let declared = || {
            found
                .iter()
                .map(|d| DeclaredName {
                    name: d.name.clone(),
                    is_type: d.kind.is_type(),
                    line: d.line,
                    character: d.character,
                })
                .collect()
        };
        let input = FileInput {
            rel: &rel,
            text: &text,
            declarations: &declared,
        };
        for i in readers {
            let mut out = Vec::new();
            active[i].module.facts(&input, &mut out);
            out.truncate(ide_languages::frameworks::MAX_FACTS_PER_FILE);
            unsettled += out.iter().filter(|f| is_unsettled(f)).count();
            raw.extend(out.into_iter().map(|f| (i, path.clone(), f)));
        }
        if raw.len() - unsettled >= MAX_FRAMEWORK_FACTS || unsettled >= MAX_UNSETTLED {
            truncated = Some(format!("stopped at {MAX_FRAMEWORK_FACTS} facts"));
            break;
        }
    }
    settle(&active, &mut raw);
    if raw.len() > MAX_FRAMEWORK_FACTS {
        raw.truncate(MAX_FRAMEWORK_FACTS);
        truncated = Some(format!("stopped at {MAX_FRAMEWORK_FACTS} facts"));
    }
    // Listing order depends on the walk: show facts by place.
    raw.sort_by(|a, b| {
        (&a.1, a.2.line, a.2.character, a.0).cmp(&(&b.1, b.2.line, b.2.character, b.0))
    });
    let mut by_name: HashMap<&str, Vec<&Decl>> = HashMap::new();
    for d in &decls {
        by_name.entry(d.name.as_str()).or_default().push(d);
    }
    let place = |d: &Decl| Place {
        path: d.path.clone(),
        line: d.line,
        character: d.character,
        name: d.name.clone(),
    };
    // Candidates in the fact's own unit win over those of other units
    // (two services of a solution may declare the same type name).
    let resolve = |matches: Vec<&&Decl>, what: &str, from: &Path| -> LinkTarget {
        let own = unit_of(units, from);
        let local: Vec<&&Decl> = match own {
            Some(u) => matches
                .iter()
                .copied()
                .filter(|d| unit_of(units, &d.path) == Some(u))
                .collect(),
            None => Vec::new(),
        };
        let matches = if local.is_empty() { matches } else { local };
        match matches.len() {
            0 => LinkTarget::Unresolved(format!("{what} is not declared in the project")),
            1 => LinkTarget::Resolved(place(matches[0])),
            _ => LinkTarget::Ambiguous(
                matches
                    .iter()
                    .take(MAX_AMBIGUOUS)
                    .map(|d| place(d))
                    .collect(),
            ),
        }
    };
    let facts: Vec<FactItem> = raw
        .iter()
        .map(|(i, path, f)| {
            let link = f.link.as_ref().map(|l| match l {
                FactLink::Here {
                    name,
                    line,
                    character,
                } => LinkTarget::Resolved(Place {
                    path: path.clone(),
                    line: *line,
                    character: *character,
                    name: name.clone(),
                }),
                FactLink::Type { name } => resolve(
                    by_name
                        .get(name.as_str())
                        .map(|v| v.iter().filter(|d| d.is_type).collect())
                        .unwrap_or_default(),
                    name,
                    path,
                ),
                FactLink::Symbol { name } => {
                    let all: Vec<&&Decl> = by_name
                        .get(name.as_str())
                        .map(|v| v.iter().collect())
                        .unwrap_or_default();
                    let preferred: Vec<&&Decl> = all
                        .iter()
                        .copied()
                        .filter(|d| d.is_type || d.callable)
                        .collect();
                    let preferred = if preferred.is_empty() { all } else { preferred };
                    // A bare name a file uses is normally the one it
                    // declares: examples and tests of one package each
                    // declare their own `handler`.
                    let same_file: Vec<&&Decl> = preferred
                        .iter()
                        .copied()
                        .filter(|d| d.path == *path)
                        .collect();
                    resolve(
                        if same_file.is_empty() {
                            preferred
                        } else {
                            same_file
                        },
                        name,
                        path,
                    )
                }
                FactLink::File { path: rel } => {
                    // Only inside the project: no parent steps, no roots.
                    let inside = Path::new(rel).components().all(|c| {
                        matches!(
                            c,
                            std::path::Component::Normal(_) | std::path::Component::CurDir
                        )
                    });
                    // A module specifier (`import('./orders.component')`)
                    // names that file, else a file the module reads with
                    // an extension added, else a folder's index.
                    let exts = active[*i].module.spec().extensions;
                    let candidates = std::iter::once(root.join(rel))
                        .chain(exts.iter().map(|e| root.join(format!("{rel}.{e}"))))
                        .chain(exts.iter().map(|e| root.join(format!("{rel}/index.{e}"))));
                    let found = candidates.into_iter().find(|c| c.is_file());
                    if inside && let Some(target) = found {
                        let name = target
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        LinkTarget::Resolved(Place {
                            path: target,
                            line: 0,
                            character: 0,
                            name,
                        })
                    } else {
                        LinkTarget::Unresolved(format!("{rel} is not a file of the project"))
                    }
                }
                FactLink::Member { owner, name } => {
                    let all: Vec<&&Decl> = by_name
                        .get(name.as_str())
                        .map(|v| v.iter().filter(|d| d.callable).collect())
                        .unwrap_or_default();
                    let narrowed: Vec<&&Decl> = match owner {
                        Some(o) => all
                            .iter()
                            .copied()
                            .filter(|d| d.container.as_deref() == Some(o.as_str()))
                            .collect(),
                        // A bare handler name: a method of the same
                        // file (the class mapping it) first.
                        None => all.iter().copied().filter(|d| d.path == *path).collect(),
                    };
                    let label = match owner {
                        Some(o) => format!("{o}.{name}"),
                        None => name.clone(),
                    };
                    resolve(
                        if narrowed.is_empty() { all } else { narrowed },
                        &label,
                        path,
                    )
                }
            });
            FactItem {
                kind: f.kind,
                name: f.name.clone(),
                detail: f.detail.clone(),
                basis: f.basis,
                framework: active[*i].detected.name,
                place: Place {
                    path: path.clone(),
                    line: f.line,
                    character: f.character,
                    name: f.name.clone(),
                },
                link,
                run: active[*i].module.run(&relative(root, path), f),
            }
        })
        .collect();
    let mut findings = Vec::new();
    // Each module inspects the facts of one unit at a time: routes of
    // two separately deployed services never conflict.
    for (i, a) in active.iter().enumerate() {
        let mut by_unit: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
        for (n, (m, path, _)) in raw.iter().enumerate() {
            if *m == i {
                by_unit.entry(unit_of(units, path)).or_default().push(n);
            }
        }
        let mut groups: Vec<Vec<usize>> = by_unit.into_values().collect();
        groups.sort();
        for own in groups {
            let module_facts: Vec<FrameworkFact> = own.iter().map(|n| raw[*n].2.clone()).collect();
            for finding in a.module.inspect(&module_facts) {
                findings.push(FindingItem {
                    rule: finding.rule,
                    message: finding.message,
                    facts: finding
                        .facts
                        .iter()
                        .filter_map(|j| own.get(*j).copied())
                        .collect(),
                    basis: finding.basis,
                });
            }
        }
    }
    let injection = with_injection.then(|| {
        // What `name` in this file means: the only one of the unit or the
        // project, else the one of the file. The parts of one class are in
        // one folder; functions of the same name are not the same.
        let home = |d: &Decl| {
            let at = match d.is_type {
                true => d.path.parent().unwrap_or(&d.path),
                false => &d.path,
            };
            (at.to_path_buf(), d.container.clone())
        };
        let only = |all: &[&Decl]| {
            let (first, rest) = all.split_first()?;
            let of = home(first);
            rest.iter().all(|d| home(d) == of).then(|| Declared {
                home: format!("{}|{}", of.0.display(), of.1.unwrap_or_default()),
                place: place(first),
            })
        };
        let declared = |name: &str, from: &Path| {
            let all = by_name.get(name.split('<').next().unwrap_or(name))?;
            let of = |types: bool| -> Vec<&Decl> {
                let fits = |d: &&Decl| if types { d.is_type } else { d.callable };
                all.iter().copied().filter(fits).collect()
            };
            let types = of(true);
            let all = if types.is_empty() { of(false) } else { types };
            let unit = unit_of(units, from);
            let near = |keep: &dyn Fn(&Decl) -> bool| -> Vec<&Decl> {
                all.iter().copied().filter(|d| keep(d)).collect()
            };
            let own = near(&|d| unit.is_some() && unit_of(units, &d.path) == unit);
            only(if own.is_empty() { &all } else { &own })
                .or_else(|| only(&near(&|d| d.path == *from)))
        };
        let facts: Vec<Wire<'_>> = (raw.iter())
            .filter_map(|(i, path, f)| {
                Some(Wire {
                    rules: active[*i].module.injection()?,
                    wiring: f.wiring.as_deref()?,
                    unit: unit_of(units, path),
                    place: Place {
                        path: path.clone(),
                        line: f.line,
                        character: f.character,
                        name: f.name.clone(),
                    },
                })
            })
            .collect();
        let cut = (truncated.as_ref()).map(|why| format!("Not all files were read: {why}."));
        Wired::new(&facts, &declared, cut)
    });
    let injection = injection.flatten().map(Arc::new);
    let components = reader.map(|(_, r)| {
        read.sort_by(|a, b| a.rel.cmp(&b.rel));
        let settings = settings_of(root, r, &read, open);
        let mut all = join(&read, &settings, r.extensions(), r.hooks_title());
        if let Some(why) = &truncated {
            all.gaps.push(format!("Not all files were read: {why}."));
        }
        Arc::new(Known {
            all,
            root: root.to_path_buf(),
        })
    });
    let frameworks = active
        .iter()
        .enumerate()
        .filter(|(i, a)| !a.needs_facts || raw.iter().any(|(m, _, _)| m == i))
        .map(|(_, a)| a.detected.clone())
        .collect();
    Scan {
        frameworks,
        facts,
        findings,
        files_read,
        truncated,
        injection,
        components,
    }
}

/// The files that say how modules are named, in the folders of what was read
/// and those above them. They are no sources, so no listing has them.
fn settings_of(
    root: &Path,
    reader: &dyn ComponentReader,
    read: &[Read],
    open: &HashMap<PathBuf, String>,
) -> Vec<Settings> {
    let mut folders = BTreeSet::from([""]);
    for file in read {
        let mut at = file.rel.as_str();
        while let Some((folder, _)) = at.rsplit_once('/') {
            if !folders.insert(folder) {
                break;
            }
            at = folder;
        }
    }
    let text = |path: &Path| match open.get(path) {
        Some(text) => Some(text.clone()),
        None => crate::fsio::read_bounded(path, MAX_PROJECT_FILE)
            .ok()
            .and_then(|(bytes, _)| String::from_utf8(bytes).ok()),
    };
    let mut out = Vec::new();
    for folder in folders {
        for name in reader.settings_files() {
            let rel = match folder.is_empty() {
                true => (*name).to_owned(),
                false => format!("{folder}/{name}"),
            };
            if let Some(text) = text(&root.join(&rel)) {
                out.push(Settings {
                    names: reader.module_names(name, &text),
                    rel,
                });
            }
        }
    }
    out
}

/// Whether only the other files tell if the fact is one.
fn is_unsettled(fact: &FrameworkFact) -> bool {
    matches!(
        fact.wiring.as_deref(),
        Some(Wiring::Asks(a)) if a.counts != Counts::Always
    )
}

/// Drop the questions that turned out to be none for the framework.
fn settle(active: &[Active], raw: &mut Vec<(usize, PathBuf, FrameworkFact)>) {
    let mut drop = vec![false; raw.len()];
    let mut done: Vec<&str> = Vec::new();
    for rules in active.iter().filter_map(|a| a.module.injection()) {
        if done.contains(&rules.id) {
            continue;
        }
        done.push(rules.id);
        let of = |i: usize| active[i].module.injection().map(|r| r.id) == Some(rules.id);
        let all: Vec<(usize, &Wiring)> = (raw.iter().enumerate())
            .filter(|(_, (i, _, _))| of(*i))
            .filter_map(|(n, (_, _, f))| Some((n, f.wiring.as_deref()?)))
            .collect();
        let counts = settled(all.iter().map(|(_, w)| *w));
        for ((n, _), counts) in all.iter().zip(counts) {
            drop[*n] = !counts;
        }
    }
    let mut drop = drop.into_iter();
    raw.retain(|_| !drop.next().unwrap_or(false));
}
