//! Change impact (P4-030): what a change is likely to affect, before it is
//! committed or a refactoring is applied.
//!
//! For the working changes, one revision, or the open refactoring preview,
//! the analysis compares each changed file before and after and reports:
//!
//! - **Changed symbols**: declarations added, removed or edited, from the
//!   syntax declaration queries (P4-006) of both sides. An edit belongs to
//!   the nearest declaration above it, so a change between two items can be
//!   given to the wrong one ([`Confidence::Syntax`]).
//! - **API changes**: the public ones among them. A removed public
//!   declaration may break callers; a public declaration whose own line
//!   changed may have changed its signature; an added one is an addition.
//!   This is a declaration-level comparison, labelled approximate: no
//!   ecosystem tool (semver or API-compatibility checker) is run.
//! - **Dependent projects**: projects that depend on a changed file's
//!   project, transitively, from the project model ([`Confidence::Structural`]).
//! - **Dependent files**: files of the changed project and of its
//!   dependents that name a removed symbol, or one whose declaration line
//!   changed, as a whole word: names are matched, not resolved. Files that
//!   also use the module the name is declared in ([`Confidence::ModuleMatch`])
//!   or name something few files name ([`Confidence::RareName`]) come first;
//!   the others ([`Confidence::NameMatch`]) are mostly chance.
//! - **Affected tests**: the affected-tests answer of P4-024 for the same
//!   files, asked for at the same time.
//!
//! The answer is never complete, and says what it left out. Nothing runs
//! until a person asks; the work is on a worker thread, cancellable and
//! bounded by the limits below; the owner thread only gathers inputs and
//! takes the answer. Reads files and repository contents only: nothing the
//! workspace controls runs, so it needs no trust.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use ide_languages::GrammarId;
use ide_languages::declarations::{
    Declaration, DeclarationLimits, Visibility, declarations, unmarked_is_private,
};
use ide_languages::support::read_small_file;

use crate::Ide;
use crate::invalidations::Invalidation;

/// Changed files one analysis compares; past it the answer is cut.
pub const MAX_IMPACT_FILES: usize = 300;
/// Largest file compared (each side).
pub const MAX_IMPACT_FILE: usize = 1024 * 1024;
/// Changed symbols kept.
pub const MAX_IMPACT_SYMBOLS: usize = 2_000;
/// Names searched for in dependent files.
pub const MAX_SEARCHED_NAMES: usize = 500;
/// Files read while looking for dependents.
pub const MAX_SEARCHED_FILES: usize = 20_000;
/// Largest file read while looking for dependents.
pub const MAX_SEARCHED_FILE: u64 = 512 * 1024;
/// A name in no more files than this is unlikely to be there by chance.
pub const RARE_NAME_FILES: usize = 10;
/// Dependent files kept.
pub const MAX_DEPENDENT_FILES: usize = 2_000;
/// Projects followed from a changed one, itself included.
const MAX_DEPENDENT_PROJECTS: usize = 512;
/// Names too common to tell anything by a whole-word match.
const COMMON: &[&str] = &[
    "new",
    "main",
    "test",
    "tests",
    "init",
    "self",
    "this",
    "default",
    "get",
    "set",
    "run",
    "value",
    "data",
    "name",
    "type",
    "from",
    "into",
    "list",
    "item",
    "error",
    "result",
    "option",
    "string",
    "len",
    "size",
    "str",
    "int",
    "bool",
    "none",
    "args",
    "config",
    "setup",
    "update",
    "mod",
    "lib",
    "index",
    "id",
    "key",
    "add",
    "remove",
    "clear",
    "is_empty",
    "to_string",
    "fmt",
    "clone",
    "eq",
    "hash",
    "drop",
    "next",
    "count",
    "Debug",
    "Display",
    "Default",
    "Clone",
];

/// How far an item can be trusted, most trusted first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Confidence {
    /// From the project model's references between projects.
    Structural,
    /// From comparing the syntax declarations of both sides.
    Syntax,
    /// A whole-word match of a name in a file that also imports the module
    /// declaring it, or writes the name behind that module's name.
    ModuleMatch,
    /// A whole-word match of a name that at most [`RARE_NAME_FILES`] files
    /// have, and that is not private to the file declaring it.
    RareName,
    /// A whole-word match of a name, not resolved to the declaration.
    NameMatch,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Confidence::Structural => "project graph",
            Confidence::Syntax => "declarations compared (approximate)",
            Confidence::ModuleMatch => "name and module match (approximate)",
            Confidence::RareName => "name few files have (approximate)",
            Confidence::NameMatch => "name match (approximate)",
        }
    }

    /// Whether more than the name speaks for it.
    pub fn is_likely(self) -> bool {
        self != Confidence::NameMatch
    }
}

/// What happened to a declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SymbolChange {
    Added,
    Removed,
    /// Its own line changed (its signature, perhaps).
    Signature,
    /// Lines below it, before the next declaration, changed.
    Body,
}

impl SymbolChange {
    pub fn label(self) -> &'static str {
        match self {
            SymbolChange::Added => "added",
            SymbolChange::Removed => "removed",
            SymbolChange::Signature => "declaration line changed",
            SymbolChange::Body => "body changed",
        }
    }
}

/// What a change to a public declaration means for its users.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ApiChange {
    /// Users may break: a public declaration was removed (or renamed).
    Breaking,
    /// Its declaration line changed: the signature may differ.
    MaybeBreaking,
    /// A new public declaration.
    Addition,
}

impl ApiChange {
    pub fn label(self) -> &'static str {
        match self {
            ApiChange::Breaking => "may break users",
            ApiChange::MaybeBreaking => "signature may have changed",
            ApiChange::Addition => "addition",
        }
    }
}

/// One changed declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedSymbol {
    pub path: PathBuf,
    pub project: Option<String>,
    pub name: String,
    pub kind: &'static str,
    pub container: Option<String>,
    /// Where the declaration says so.
    pub visibility: Option<Visibility>,
    /// Zero-based line, after the change (before it, for a removal).
    pub line: u32,
    pub change: SymbolChange,
    /// Set for public declarations only.
    pub api: Option<ApiChange>,
    pub confidence: Confidence,
}

/// A file that names changed symbols.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependentFile {
    pub path: PathBuf,
    pub project: Option<String>,
    /// The changed names it mentions.
    pub names: Vec<String>,
    /// First mention: zero-based line and its text (trimmed, cut).
    pub line: u32,
    pub preview: String,
    pub confidence: Confidence,
}

/// A project that depends on a changed project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependentProject {
    pub project: String,
    /// The changed project it depends on (directly or through others).
    pub on: String,
    pub confidence: Confidence,
}

/// What an analysis looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImpactSource {
    /// Staged, unstaged and untracked changes against `HEAD`.
    WorkingChanges,
    /// One revision of the repository at `repo`, against its parent; only
    /// the files in `paths` when it is not empty (the impact of one file
    /// of a commit on the rest).
    Revision {
        repo: PathBuf,
        revision: String,
        paths: Vec<PathBuf>,
    },
    /// The accepted edits of the open refactoring preview.
    Refactoring,
    /// Moving `package` of `project` to a newer version.
    Upgrade { project: String, package: String },
}

impl ImpactSource {
    pub fn label(&self) -> String {
        match self {
            ImpactSource::WorkingChanges => "Working changes".into(),
            ImpactSource::Revision { revision, .. } => {
                format!("Revision {}", revision.chars().take(12).collect::<String>())
            }
            ImpactSource::Refactoring => "Refactoring preview".into(),
            ImpactSource::Upgrade { package, .. } => format!("Upgrade {package}"),
        }
    }
}

/// One analysis' answer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImpactReport {
    pub files: Vec<PathBuf>,
    pub symbols: Vec<ChangedSymbol>,
    pub projects: Vec<DependentProject>,
    pub dependents: Vec<DependentFile>,
    /// Changed files not compared, with the reason (binary, too large, no
    /// grammar).
    pub skipped: Vec<(PathBuf, String)>,
    /// What bounds cut, in words.
    pub truncated: Vec<String>,
    /// For an upgrade: what is known about it.
    pub upgrade: Option<UpgradePreview>,
}

/// What moving a dependency to a newer version may do: from the package
/// operations already answered (Outdated, Audit), links to its registry
/// page and advisories, and where the workspace uses it. Nothing is
/// fetched: the person opens the links.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UpgradePreview {
    pub package: String,
    pub project: String,
    /// From the latest Outdated answer for the project, if any.
    pub current: Option<String>,
    pub wanted: Option<String>,
    pub latest: Option<String>,
    /// From the latest Audit answer for the project.
    pub advisories: Vec<ide_languages::packages::Advisory>,
    /// (label, URL): its registry page, versions or changelog, advisories.
    pub links: Vec<(String, String)>,
    /// Files naming the package as an import (approximate).
    pub usages: Vec<DependentFile>,
    /// What is not known, in words (no Outdated answer, no audit, no API
    /// comparison tool).
    pub unknown: Vec<String>,
}

impl ImpactReport {
    /// The public declarations among the changed ones.
    pub fn api_changes(&self) -> impl Iterator<Item = &ChangedSymbol> {
        self.symbols.iter().filter(|s| s.api.is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImpactState {
    Computing,
    Ready(Arc<ImpactReport>),
    Failed(String),
    Cancelled,
}

/// The latest analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpactView {
    pub source: ImpactSource,
    pub state: ImpactState,
}

type Answer = Result<ImpactReport, String>;

/// The subsystem's state: at most one analysis.
#[derive(Debug, Default)]
pub(crate) struct ImpactStore {
    view: Option<ImpactView>,
    job: Option<(Receiver<Answer>, Arc<AtomicBool>)>,
}

/// The text of a changed file, never through a link. Of a file over
/// [`MAX_IMPACT_FILE`] only as much as shows that it is.
fn read_changed(path: &Path) -> Option<String> {
    let (bytes, size) = crate::fsio::read_prefix(path, MAX_IMPACT_FILE + 1).ok()?;
    if size > MAX_IMPACT_FILE as u64 {
        return Some(String::from_utf8_lossy(&bytes).into_owned());
    }
    String::from_utf8(bytes).ok()
}

/// One changed file as compared: its text before and after (`None`: did
/// not exist on that side).
#[derive(Debug, Clone)]
pub(crate) struct FilePair {
    pub path: PathBuf,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// A unit of the project model: a project, or a package its targets name
/// (a Cargo workspace member, say).
struct ImpactUnit {
    id: String,
    root: PathBuf,
    /// Its project, as an index into the model.
    project: usize,
    /// Packages of the same project that it references.
    references: Vec<String>,
}

/// The units of the project model and who depends on them.
struct ImpactUnits {
    units: Vec<ImpactUnit>,
    /// The projects that reference each project, directly.
    referenced_by: Vec<Vec<usize>>,
}

/// How the worker gets the two sides of each changed file.
pub(crate) enum Sides {
    /// Already read (a refactoring preview).
    Ready(Vec<FilePair>),
    /// `before` at `HEAD`, `after` from unsaved text or the disk.
    Working {
        reader: Option<crate::vcs::diff::RevisionReader>,
        paths: Vec<PathBuf>,
        unsaved: HashMap<PathBuf, String>,
    },
    /// No files change: where the workspace uses a package.
    Upgrade(Box<UpgradePreview>, Vec<String>, Vec<PathBuf>),
    /// Both sides from the repository.
    Revision {
        reader: crate::vcs::diff::RevisionReader,
        revision: String,
        only: Vec<PathBuf>,
    },
}

/// Everything the worker needs.
pub(crate) struct ImpactJob {
    pub sides: Sides,
    pub model: Arc<crate::project_model::ProjectModel>,
    pub grammars: HashMap<String, GrammarId>,
    pub listing: Option<crate::search::SearchJob>,
}

impl Ide {
    /// Analyse what `source` is likely to affect, on a worker; the answer
    /// arrives in [`Self::change_impact`]. A running analysis is replaced.
    /// The affected tests of the same files are asked for too
    /// ([`Self::affected_tests`]) when there are tests.
    pub fn request_change_impact(&mut self, source: ImpactSource) -> Result<(), String> {
        if !self.change_impact_enabled() {
            return Err(
                "Change impact analysis is an experiment: turn it on in Settings, Version Control"
                    .into(),
            );
        }
        if self.roots().is_empty() {
            return Err("Open a folder first".into());
        }
        self.cancel_change_impact();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut changed_paths: Vec<PathBuf> = Vec::new();
        let sides = match &source {
            ImpactSource::WorkingChanges => {
                let mut paths = Vec::new();
                for repo in self.vcs_repositories() {
                    for (path, _) in self.vcs_changes(&repo.provider, &repo.root) {
                        if paths.len() < MAX_IMPACT_FILES + 1 && !path.is_dir() {
                            paths.push(path);
                        }
                    }
                }
                if paths.is_empty() {
                    return Err("version control lists no changed files".into());
                }
                let reader = paths
                    .first()
                    .and_then(|p| self.vcs_revision_reader(p, false, ide_vcs::Cancel::new()));
                let unsaved = self
                    .documents
                    .values()
                    .filter(|d| d.is_dirty() && paths.contains(&d.path))
                    .map(|d| (d.path.clone(), d.text.text()))
                    .collect();
                changed_paths.clone_from(&paths);
                Sides::Working {
                    reader,
                    paths,
                    unsaved,
                }
            }
            ImpactSource::Revision {
                repo,
                revision,
                paths,
            } => {
                let reader = self
                    .vcs_revision_reader(repo, true, ide_vcs::Cancel::new())
                    .ok_or("no repository here offers history and file contents")?;
                Sides::Revision {
                    reader,
                    revision: revision.clone(),
                    only: paths.clone(),
                }
            }
            ImpactSource::Upgrade { project, package } => {
                let (preview, patterns, scope) = self.upgrade_preview(project, package)?;
                Sides::Upgrade(Box::new(preview), patterns, scope)
            }
            ImpactSource::Refactoring => {
                let session = self.refactoring().ok_or("no refactoring preview is open")?;
                let proposal = session.proposal.clone();
                let accepted = |c: usize, e: usize| session.is_included(c, e);
                let mut pairs = Vec::new();
                for text in self
                    .proposed_texts(&proposal, &accepted)
                    .unwrap_or_default()
                {
                    if !session.file_included(text.change) {
                        continue;
                    }
                    changed_paths.push(text.path.clone());
                    pairs.push(FilePair {
                        path: text.path,
                        before: text.before,
                        after: Some(text.after),
                    });
                }
                if pairs.is_empty() {
                    return Err("the refactoring preview changes no file".into());
                }
                Sides::Ready(pairs)
            }
        };
        let grammars = crate::indexing::declarations::grammar_extensions(self.languages())
            .into_iter()
            .collect();
        let listing = self
            .file_listing_job(
                crate::search::SearchLimits {
                    max_files: MAX_SEARCHED_FILES,
                    max_file_bytes: MAX_SEARCHED_FILE,
                    ..crate::search::SearchLimits::default()
                },
                Arc::clone(&cancel),
            )
            .ok();
        let job = ImpactJob {
            sides,
            model: self.project_model(),
            grammars,
            listing,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let stop = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("change-impact".into())
            .spawn(move || {
                let answer = job.run(&stop);
                let _ = tx.send(answer);
                waker();
            })
            .map_err(|e| format!("could not start the analysis: {e}"))?;
        self.semantic.impact.view = Some(ImpactView {
            source,
            state: ImpactState::Computing,
        });
        self.semantic.impact.job = Some((rx, cancel));
        // The tests of the same files, where the paths are known now (a
        // revision's are known on the worker; its tests are not asked).
        if !changed_paths.is_empty() {
            let _ = self.request_affected_tests(changed_paths);
        }
        self.mark(Invalidation::Diagnostics { doc: None });
        Ok(())
    }

    /// Whether the experiment is on (`experiments.change_impact`).
    pub fn change_impact_enabled(&self) -> bool {
        self.settings().experiments.change_impact
    }

    /// The latest analysis, if one was asked for.
    pub fn change_impact(&self) -> Option<&ImpactView> {
        self.semantic.impact.view.as_ref()
    }

    /// Stop a running analysis.
    pub fn cancel_change_impact(&mut self) {
        if let Some((_, cancel)) = self.semantic.impact.job.take() {
            cancel.store(true, Ordering::Relaxed);
            if let Some(view) = &mut self.semantic.impact.view {
                view.state = ImpactState::Cancelled;
            }
            self.mark(Invalidation::Diagnostics { doc: None });
        }
    }

    /// Forget the latest analysis.
    pub fn clear_change_impact(&mut self) {
        self.cancel_change_impact();
        if self.semantic.impact.view.take().is_some() {
            self.mark(Invalidation::Diagnostics { doc: None });
        }
    }

    /// From [`Ide::poll`]: take a finished analysis' answer.
    pub(crate) fn change_impact_tick(&mut self) {
        let Some((rx, _)) = &self.semantic.impact.job else {
            return;
        };
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the analysis stopped".into()),
        };
        self.semantic.impact.job = None;
        if let Some(view) = &mut self.semantic.impact.view {
            view.state = match answer {
                Ok(report) => ImpactState::Ready(Arc::new(report)),
                Err(e) => ImpactState::Failed(e),
            };
        }
        self.mark(Invalidation::Diagnostics { doc: None });
    }
}

impl ImpactUnits {
    fn of(model: &crate::project_model::ProjectModel) -> Self {
        use ide_languages::provider::TargetKind;
        let mut units = Vec::new();
        for (index, project) in model.projects.iter().enumerate() {
            units.push(ImpactUnit {
                id: project.id().to_owned(),
                root: project.root().to_path_buf(),
                project: index,
                references: Vec::new(),
            });
            let targets = project.descriptor.targets.iter();
            for target in targets.filter(|t| t.kind == TargetKind::Package) {
                let root = project
                    .source_sets
                    .iter()
                    .find(|s| s.target.as_deref() == Some(target.name.as_str()))
                    .and_then(|s| s.path.parent())
                    .filter(|r| r.starts_with(project.root()) && *r != project.root());
                if let Some(root) = root {
                    units.push(ImpactUnit {
                        id: target.name.clone(),
                        root: root.to_path_buf(),
                        project: index,
                        references: target.references.clone(),
                    });
                }
            }
        }
        let mut referenced_by = vec![Vec::new(); model.projects.len()];
        for e in &model.edges {
            if matches!(e.kind, crate::project_model::EdgeKind::Reference(_)) {
                referenced_by[e.to].push(e.from);
            }
        }
        Self {
            units,
            referenced_by,
        }
    }

    /// The unit whose folder holds `path` most closely.
    fn holding(&self, path: &Path) -> Option<&ImpactUnit> {
        self.units
            .iter()
            .filter(|p| path.starts_with(&p.root))
            .max_by_key(|p| p.root.components().count())
    }

    fn named(&self, id: &str) -> Option<&ImpactUnit> {
        self.units.iter().find(|p| p.id == id)
    }

    /// What depends on `unit`, transitively: the packages of its project,
    /// then the projects that reference that project, with their packages.
    fn dependents(&self, unit: &ImpactUnit) -> Vec<&str> {
        let mut out = Vec::new();
        let packages: Vec<&ImpactUnit> = (self.units.iter())
            .filter(|u| u.project == unit.project)
            .skip(1)
            .collect();
        let mut queue = std::collections::VecDeque::from([unit.id.as_str()]);
        let mut seen = BTreeSet::from([unit.id.as_str()]);
        while let Some(name) = queue.pop_front() {
            for other in &packages {
                if other.references.iter().any(|r| r == name) && seen.insert(&other.id) {
                    out.push(other.id.as_str());
                    queue.push_back(&other.id);
                }
            }
        }
        let mut queue = std::collections::VecDeque::from([unit.project]);
        let mut seen = BTreeSet::from([unit.project]);
        while let Some(p) = queue.pop_front() {
            for &d in &self.referenced_by[p] {
                if seen.len() < MAX_DEPENDENT_PROJECTS && seen.insert(d) {
                    queue.push_back(d);
                }
            }
        }
        seen.remove(&unit.project);
        let others = self.units.iter().filter(|u| seen.contains(&u.project));
        out.extend(others.map(|u| u.id.as_str()));
        out
    }
}

impl Ide {
    /// What the package operations already answered about `package`, the
    /// links to read before upgrading, and how to find its imports: the
    /// patterns and the folders to look in.
    fn upgrade_preview(
        &mut self,
        project: &str,
        package: &str,
    ) -> Result<(UpgradePreview, Vec<String>, Vec<PathBuf>), String> {
        use ide_languages::packages::PackageAnswer;
        let model = self.project_model();
        let found = model
            .projects
            .iter()
            .find(|p| p.id() == project)
            .ok_or_else(|| format!("no project {project}"))?;
        let language = found.language().as_str().to_owned();
        let root = found.root().to_path_buf();
        let mut preview = UpgradePreview {
            package: package.to_owned(),
            project: project.to_owned(),
            ..UpgradePreview::default()
        };
        let mut outdated = false;
        let mut audited = false;
        // Newest answers last.
        for run in self
            .package_runs()
            .into_iter()
            .filter(|r| r.project == project)
        {
            let crate::package_ops::PackageRunState::Answered(answer) = &run.state else {
                continue;
            };
            match answer {
                PackageAnswer::Outdated(list) => {
                    outdated = true;
                    if let Some(o) = list.iter().find(|o| o.name == package) {
                        preview.current.clone_from(&o.current);
                        preview.wanted.clone_from(&o.wanted);
                        preview.latest.clone_from(&o.latest);
                    }
                }
                PackageAnswer::Audit(report) => {
                    audited = true;
                    preview.advisories = report
                        .findings
                        .iter()
                        .filter(|a| a.package == package)
                        .cloned()
                        .collect();
                }
                _ => {}
            }
        }
        if !outdated {
            preview
                .unknown
                .push("versions: run Check for Outdated Packages first".into());
        }
        if !audited {
            preview
                .unknown
                .push("advisories: run Audit Packages first".into());
        }
        preview
            .unknown
            .push("API differences: no tool here compares two versions of a package".into());
        preview.links = registry_links(&language, package);
        for advisory in &preview.advisories {
            if let Some(url) = &advisory.url {
                preview.links.push((advisory.id.clone(), url.clone()));
            }
        }
        Ok((preview, import_patterns(&language, package), vec![root]))
    }
}

/// Registry pages of a package (opened by the person; nothing is fetched).
fn registry_links(language: &str, package: &str) -> Vec<(String, String)> {
    let encode = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric() || "-_.@/:".contains(*c))
            .collect()
    };
    let name = encode(package);
    match language {
        "rust" => vec![
            (
                "crates.io".into(),
                format!("https://crates.io/crates/{name}"),
            ),
            (
                "Versions".into(),
                format!("https://crates.io/crates/{name}/versions"),
            ),
            ("Documentation".into(), format!("https://docs.rs/{name}")),
        ],
        "javascript" | "typescript" => vec![
            (
                "npm".into(),
                format!("https://www.npmjs.com/package/{name}"),
            ),
            (
                "Versions".into(),
                format!("https://www.npmjs.com/package/{name}?activeTab=versions"),
            ),
        ],
        "python" => vec![
            ("PyPI".into(), format!("https://pypi.org/project/{name}/")),
            (
                "Release history".into(),
                format!("https://pypi.org/project/{name}/#history"),
            ),
        ],
        "csharp" | "fsharp" | "vb" => vec![(
            "NuGet".into(),
            format!("https://www.nuget.org/packages/{name}"),
        )],
        "java" | "kotlin" => match name.split_once(':') {
            Some((group, artifact)) => vec![(
                "Maven Central".into(),
                format!("https://central.sonatype.com/artifact/{group}/{artifact}"),
            )],
            None => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// What an import of `package` looks like, by language (approximate):
/// each pattern is a literal looked for in a line.
fn import_patterns(language: &str, package: &str) -> Vec<String> {
    match language {
        "rust" => {
            let ident = package.replace('-', "_");
            vec![
                format!("use {ident}::"),
                format!("use {ident};"),
                format!("{ident}::"),
            ]
        }
        "javascript" | "typescript" => vec![
            format!("'{package}'"),
            format!("\"{package}\""),
            format!("'{package}/"),
            format!("\"{package}/"),
        ],
        "python" => {
            let module = package.to_ascii_lowercase().replace('-', "_");
            vec![
                format!("import {module}"),
                format!("from {module} "),
                format!("from {module}."),
            ]
        }
        "java" | "kotlin" => {
            // A group id is the usual package prefix.
            let group = package.split(':').next().unwrap_or(package);
            vec![format!("import {group}.")]
        }
        "csharp" | "fsharp" | "vb" => vec![format!("using {package}")],
        _ => vec![package.to_owned()],
    }
}

/// The first line of `text` holding one of `patterns`, as a whole token
/// (the character before it is not part of a name).
fn imports(text: &str, patterns: &[String]) -> Option<(u32, String)> {
    for (n, line) in text.lines().enumerate() {
        for pattern in patterns {
            let mut from = 0;
            while let Some(at) = line[from..].find(pattern.as_str()) {
                let start = from + at;
                let before = line[..start].chars().next_back();
                if !before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    return Some((n as u32, line.trim().chars().take(160).collect()));
                }
                from = start + pattern.len();
            }
        }
    }
    None
}

impl ImpactJob {
    fn run(self, stop: &AtomicBool) -> Answer {
        if let Sides::Upgrade(preview, patterns, scope) = &self.sides {
            return self.run_upgrade(preview, patterns, scope, stop);
        }
        let mut report = ImpactReport::default();
        let pairs = self.read_sides(&mut report, stop)?;
        let projects = ImpactUnits::of(&self.model);
        // Changed symbols.
        let limits = DeclarationLimits::default();
        for pair in &pairs {
            if stop.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            report.files.push(pair.path.clone());
            let ext = extension(&pair.path).unwrap_or_default();
            let Some(&grammar) = self.grammars.get(&ext) else {
                report
                    .skipped
                    .push((pair.path.clone(), "no declaration grammar".into()));
                continue;
            };
            let decls = |text: &Option<String>| -> Vec<Declaration> {
                text.as_deref()
                    .and_then(|t| declarations(grammar, t, &limits).ok())
                    .map(|d| d.items)
                    .unwrap_or_default()
            };
            let project = projects.holding(&pair.path).map(|p| p.id.clone());
            for mut symbol in compare(&decls(&pair.before), &decls(&pair.after), pair) {
                if report.symbols.len() >= MAX_IMPACT_SYMBOLS {
                    report.truncated.push(format!(
                        "only the first {MAX_IMPACT_SYMBOLS} changed symbols"
                    ));
                    break;
                }
                symbol.project.clone_from(&project);
                report.symbols.push(symbol);
            }
        }
        report.truncated.dedup();
        // Dependent projects.
        // The units whose declarations changed (a changed file with no
        // declarations, such as a binary at a workspace root, does not
        // widen the search to the whole workspace).
        let mut changed_projects: BTreeSet<String> = BTreeSet::new();
        for symbol in &report.symbols {
            if let Some(p) = projects.holding(&symbol.path) {
                changed_projects.insert(p.id.clone());
            }
        }
        let mut listed: BTreeSet<String> = BTreeSet::new();
        for id in &changed_projects {
            if let Some(p) = projects.named(id) {
                for d in projects.dependents(p) {
                    if !changed_projects.contains(d) && listed.insert(d.to_owned()) {
                        report.projects.push(DependentProject {
                            project: d.to_owned(),
                            on: id.clone(),
                            confidence: Confidence::Structural,
                        });
                    }
                }
            }
        }
        // Dependent files: whole-word mentions of removed names or names whose declaration line changed
        // in the changed projects and their dependents (everywhere when no
        // project model covers the change).
        let mut names: Names = BTreeMap::new();
        // Names that a file elsewhere can use at all.
        let mut visible: BTreeSet<String> = BTreeSet::new();
        for s in &report.symbols {
            // Users of a removed declaration or of one whose declaration
            // line changed may break; a body change keeps its users' code
            // valid (its behaviour is what the affected tests cover).
            if matches!(s.change, SymbolChange::Removed | SymbolChange::Signature)
                && is_searchable(&s.name)
            {
                names
                    .entry(s.name.clone())
                    .or_default()
                    .extend(module_of(&s.path));
                let grammar = extension(&s.path).and_then(|e| self.grammars.get(&e).copied());
                let private = match s.visibility {
                    Some(v) => v == Visibility::Private,
                    None => s.container.is_none() && grammar.is_some_and(unmarked_is_private),
                };
                if !private {
                    visible.insert(s.name.clone());
                }
            }
        }
        if names.len() > MAX_SEARCHED_NAMES {
            report
                .truncated
                .push(format!("only {MAX_SEARCHED_NAMES} names were searched for"));
            names = names.into_iter().take(MAX_SEARCHED_NAMES).collect();
        }
        if names.is_empty() {
            return Ok(report);
        }
        let mut scope: Vec<&Path> = Vec::new();
        for id in changed_projects.iter().chain(listed.iter()) {
            if let Some(p) = projects.named(id) {
                scope.push(&p.root);
            }
        }
        let everywhere = changed_projects.is_empty();
        let files = match self.listing.map(|l| l.run()) {
            Some(crate::search::SearchOutput::Files(files, truncated, _)) => {
                if truncated.is_some() {
                    report.truncated.push(format!(
                        "only the first {MAX_SEARCHED_FILES} files were searched for uses"
                    ));
                }
                files
            }
            _ => {
                report
                    .truncated
                    .push("the workspace's files could not be listed".into());
                Vec::new()
            }
        };
        let changed: BTreeSet<&PathBuf> = report.files.iter().collect();
        let mut dependents: Vec<DependentFile> = Vec::new();
        let mut files_with: HashMap<String, usize> = HashMap::new();
        let mut complete = true;
        for path in files {
            if stop.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            if changed.contains(&path) || !(everywhere || scope.iter().any(|r| path.starts_with(r)))
            {
                continue;
            }
            let Some(text) = read_small_file(&path, MAX_SEARCHED_FILE) else {
                continue;
            };
            if let Some(found) = mentions(&text, &names) {
                if dependents.len() >= MAX_DEPENDENT_FILES {
                    report.truncated.push(format!(
                        "only the first {MAX_DEPENDENT_FILES} dependent files"
                    ));
                    complete = false;
                    break;
                }
                let project = projects.holding(&path).map(|p| p.id.clone());
                for name in &found.names {
                    *files_with.entry(name.clone()).or_default() += 1;
                }
                dependents.push(DependentFile {
                    path,
                    project,
                    names: found.names,
                    line: found.line,
                    preview: found.preview,
                    confidence: if found.module {
                        Confidence::ModuleMatch
                    } else {
                        Confidence::NameMatch
                    },
                });
            }
        }
        for d in &mut dependents {
            // Text that is no source code depends on nothing.
            let source = extension(&d.path).is_some_and(|e| self.grammars.contains_key(&e));
            if !source {
                d.confidence = Confidence::NameMatch;
            } else if complete
                && d.confidence == Confidence::NameMatch
                && d.names.iter().any(|n| {
                    visible.contains(n) && files_with.get(n).is_some_and(|c| *c <= RARE_NAME_FILES)
                })
            {
                d.confidence = Confidence::RareName;
            }
        }
        dependents.sort_by_key(|d| !d.confidence.is_likely());
        report.dependents = dependents;
        Ok(report)
    }

    /// Where the workspace imports the package.
    fn run_upgrade(
        &self,
        preview: &UpgradePreview,
        patterns: &[String],
        scope: &[PathBuf],
        stop: &AtomicBool,
    ) -> Answer {
        let projects = ImpactUnits::of(&self.model);
        let mut report = ImpactReport::default();
        let mut preview = preview.clone();
        let files = match self.listing.as_ref().map(|l| l.run()) {
            Some(crate::search::SearchOutput::Files(files, truncated, _)) => {
                if truncated.is_some() {
                    report.truncated.push(format!(
                        "only the first {MAX_SEARCHED_FILES} files were searched for uses"
                    ));
                }
                files
            }
            _ => Vec::new(),
        };
        for path in files {
            if stop.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            if !scope.iter().any(|r| path.starts_with(r)) {
                continue;
            }
            let Some(text) = read_small_file(&path, MAX_SEARCHED_FILE) else {
                continue;
            };
            let Some((line, preview_text)) = imports(&text, patterns) else {
                continue;
            };
            if preview.usages.len() >= MAX_DEPENDENT_FILES {
                report.truncated.push(format!(
                    "only the first {MAX_DEPENDENT_FILES} files using it"
                ));
                break;
            }
            let project = projects.holding(&path).map(|p| p.id.clone());
            preview.usages.push(DependentFile {
                path,
                project,
                names: vec![preview.package.clone()],
                line,
                preview: preview_text,
                confidence: Confidence::NameMatch,
            });
        }
        report.upgrade = Some(preview);
        Ok(report)
    }

    /// Both sides of each changed file.
    fn read_sides(
        &self,
        report: &mut ImpactReport,
        stop: &AtomicBool,
    ) -> Result<Vec<FilePair>, String> {
        let bounded = |text: Option<String>, path: &Path, report: &mut ImpactReport| match text {
            Some(t) if t.len() > MAX_IMPACT_FILE => {
                report
                    .skipped
                    .push((path.to_path_buf(), "over 1 MiB".into()));
                None
            }
            other => other,
        };
        let mut pairs = Vec::new();
        match &self.sides {
            Sides::Ready(ready) => pairs.clone_from(ready),
            Sides::Upgrade(..) => {}
            Sides::Working {
                reader,
                paths,
                unsaved,
            } => {
                if paths.len() > MAX_IMPACT_FILES {
                    report
                        .truncated
                        .push(format!("only the first {MAX_IMPACT_FILES} changed files"));
                }
                for path in paths.iter().take(MAX_IMPACT_FILES) {
                    if stop.load(Ordering::Relaxed) {
                        return Err("cancelled".into());
                    }
                    let before = reader
                        .as_ref()
                        .filter(|r| path.starts_with(r.root()))
                        .and_then(|r| r.read(path, "HEAD"));
                    let after = unsaved.get(path).cloned().or_else(|| read_changed(path));
                    pairs.push(FilePair {
                        path: path.clone(),
                        before,
                        after,
                    });
                }
            }
            Sides::Revision {
                reader,
                revision,
                only,
            } => {
                let (parent, mut changes, cut) = reader.changes(revision)?;
                if !only.is_empty() {
                    changes.retain(|(path, _)| only.contains(path));
                }
                if cut || changes.len() > MAX_IMPACT_FILES {
                    report
                        .truncated
                        .push(format!("only the first {MAX_IMPACT_FILES} changed files"));
                }
                for (path, old) in changes.into_iter().take(MAX_IMPACT_FILES) {
                    if stop.load(Ordering::Relaxed) {
                        return Err("cancelled".into());
                    }
                    let before = reader.read(old.as_deref().unwrap_or(&path), &parent);
                    let after = reader.read(&path, revision);
                    pairs.push(FilePair {
                        path,
                        before,
                        after,
                    });
                }
            }
        }
        for pair in &mut pairs {
            pair.before = bounded(pair.before.take(), &pair.path, report);
            pair.after = bounded(pair.after.take(), &pair.path, report);
        }
        Ok(pairs)
    }
}

/// Whether a name tells anything when matched as a whole word.
fn is_searchable(name: &str) -> bool {
    name.chars().count() >= 3 && !COMMON.contains(&name)
}

/// The key a declaration is matched on between the two sides.
fn key(d: &Declaration) -> (String, Option<String>, &'static str) {
    (d.name.clone(), d.container.clone(), d.kind.label())
}

/// The changed declarations of one file.
pub(crate) fn compare(
    before: &[Declaration],
    after: &[Declaration],
    pair: &FilePair,
) -> Vec<ChangedSymbol> {
    let lines = |t: &Option<String>| -> Vec<String> {
        t.as_deref()
            .map(|t| t.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    };
    let (old_lines, new_lines) = (lines(&pair.before), lines(&pair.after));
    let changed_new = changed_lines(&old_lines, &new_lines);
    let old_keys: BTreeMap<_, &Declaration> = before.iter().map(|d| (key(d), d)).collect();
    let new_keys: BTreeMap<_, &Declaration> = after.iter().map(|d| (key(d), d)).collect();
    let public = |d: &Declaration| matches!(d.visibility, Some(Visibility::Public));
    let symbol = |d: &Declaration, change: SymbolChange| ChangedSymbol {
        path: pair.path.clone(),
        project: None,
        name: d.name.clone(),
        kind: d.kind.label(),
        container: d.container.clone(),
        visibility: d.visibility,
        line: d.line,
        change,
        api: match change {
            _ if !public(d) => None,
            SymbolChange::Added => Some(ApiChange::Addition),
            SymbolChange::Removed => Some(ApiChange::Breaking),
            SymbolChange::Signature => Some(ApiChange::MaybeBreaking),
            SymbolChange::Body => None,
        },
        confidence: Confidence::Syntax,
    };
    let mut out = Vec::new();
    for (k, d) in &old_keys {
        if !new_keys.contains_key(k) {
            out.push(symbol(d, SymbolChange::Removed));
        }
    }
    // Declarations of the after side by line, to give each changed line to
    // the nearest declaration above it.
    let mut by_line: Vec<&Declaration> = after.iter().collect();
    by_line.sort_by_key(|d| d.line);
    let mut touched: BTreeMap<usize, SymbolChange> = BTreeMap::new();
    for line in &changed_new {
        let line = *line as u32;
        let Some(i) = by_line.iter().rposition(|d| d.line <= line) else {
            continue;
        };
        let change = if by_line[i].line == line {
            SymbolChange::Signature
        } else {
            SymbolChange::Body
        };
        let entry = touched.entry(i).or_insert(change);
        if change == SymbolChange::Signature {
            *entry = SymbolChange::Signature;
        }
    }
    for (k, d) in &new_keys {
        if !old_keys.contains_key(k) {
            out.push(symbol(d, SymbolChange::Added));
        }
    }
    for (i, change) in touched {
        let d = by_line[i];
        if old_keys.contains_key(&key(d)) {
            out.push(symbol(d, change));
        }
    }
    out.sort_by(|a, b| (a.line, &a.name).cmp(&(b.line, &b.name)));
    out
}

/// Zero-based lines of `new` that are not in the longest common
/// subsequence with `old` (bounded: past 20,000 lines each side, every
/// line that differs at the same index).
fn changed_lines(old: &[String], new: &[String]) -> Vec<usize> {
    if old.len() > 20_000 || new.len() > 20_000 {
        return (0..new.len())
            .filter(|&i| old.get(i) != Some(&new[i]))
            .collect();
    }
    // Trim the common prefix and suffix, then an LCS table over the rest.
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &old[prefix..old.len() - suffix];
    let b = &new[prefix..new.len() - suffix];
    if a.is_empty() {
        return (prefix..prefix + b.len()).collect();
    }
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        return (prefix..prefix + b.len()).collect();
    }
    let mut table = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i][j] = if a[i] == b[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while j < b.len() {
        if i < a.len() && a[i] == b[j] {
            i += 1;
            j += 1;
        } else if i < a.len() && table[i + 1][j] >= table[i][j + 1] {
            i += 1;
        } else {
            out.push(prefix + j);
            j += 1;
        }
    }
    out
}

/// The names searched for, each with the modules that declare it.
type Names = BTreeMap<String, BTreeSet<String>>;

/// The extension of `path`, in lower case.
fn extension(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

/// The name other files import `path` by: its stem, or its folder's for a
/// file that stands for its folder.
fn module_of(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let name = if matches!(stem, "mod" | "lib" | "main" | "index" | "__init__") {
        let folder = path.parent()?;
        let folder = if folder.ends_with("src") {
            folder.parent()?
        } else {
            folder
        };
        folder.file_name()?.to_str()?
    } else {
        stem
    };
    Some(name.replace('-', "_"))
}

/// Whether a line imports something, in any of the languages whose
/// declarations are compared.
fn is_import(line: &str) -> bool {
    let line = line.trim_start();
    let line = line.strip_prefix("pub ").unwrap_or(line);
    ["use ", "mod ", "import ", "from ", "using ", "#include"]
        .iter()
        .any(|p| line.starts_with(p))
        || ["from \"", "from '", "require(", "import("]
            .iter()
            .any(|p| line.contains(p))
}

/// What one file says about the names.
#[derive(Debug, PartialEq, Eq)]
struct Mention {
    names: Vec<String>,
    /// The first one: zero-based line and its text (trimmed, cut).
    line: u32,
    preview: String,
    /// One of the names comes with a module that declares it.
    module: bool,
}

/// The names `text` has as whole words, if any.
fn mentions(text: &str, names: &Names) -> Option<Mention> {
    let modules: BTreeSet<&str> = names.values().flatten().map(String::as_str).collect();
    let mut found: BTreeSet<&str> = BTreeSet::new();
    let mut imported: BTreeSet<&str> = BTreeSet::new();
    let mut first: Option<(u32, String)> = None;
    let mut module = false;
    for (n, line) in text.lines().enumerate() {
        let import = is_import(line);
        let mut start = None;
        // The word before, and where it ends.
        let mut before: Option<(&str, usize)> = None;
        for (i, c) in line
            .char_indices()
            .chain(std::iter::once((line.len(), ' ')))
        {
            let word = c.is_alphanumeric() || c == '_';
            match (word, start) {
                (true, None) => start = Some(i),
                (false, Some(s)) => {
                    let text = &line[s..i];
                    if let Some((name, declared_in)) = names.get_key_value(text) {
                        found.insert(name);
                        module |= before.is_some_and(|(b, end)| {
                            // Behind a dot it may as well be a field of a
                            // value; a real module is imported there.
                            &line[end..s] == "::" && declared_in.contains(b)
                        });
                        if first.is_none() {
                            first = Some((n as u32, line.trim().chars().take(160).collect()));
                        }
                    }
                    if import && modules.contains(text) {
                        imported.insert(text);
                    }
                    before = Some((text, i));
                    start = None;
                }
                _ => {}
            }
        }
    }
    let (line, preview) = first?;
    module |= found
        .iter()
        .any(|n| names[*n].iter().any(|m| imported.contains(m.as_str())));
    Some(Mention {
        names: found.into_iter().map(str::to_owned).collect(),
        line,
        preview,
        module,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rust(text: &str) -> Vec<Declaration> {
        declarations(GrammarId::Rust, text, &DeclarationLimits::default())
            .unwrap()
            .items
    }

    fn pair(before: &str, after: &str) -> FilePair {
        FilePair {
            path: "lib.rs".into(),
            before: Some(before.into()),
            after: Some(after.into()),
        }
    }

    /// A chain of projects, each referencing the next: who depends on one
    /// is followed from it, and only so far.
    #[test]
    fn dependents_are_followed_within_a_bound() {
        use ide_languages::LanguageId;
        use ide_languages::project_model::{ProjectFacts, ReferenceKind};
        use ide_languages::provider::{DiscoveryReport, ProjectDescriptor, ProviderId};
        let root = std::env::temp_dir();
        let folder = |i: usize| root.join(format!("p{i}"));
        let projects = (0..3000)
            .map(|i| {
                let mut model = ProjectFacts::default();
                model.add_reference(ReferenceKind::Project, folder(i + 1));
                ProjectDescriptor {
                    id: format!("t#{i}"),
                    provider: ProviderId::parse("test.t/p").unwrap(),
                    root: folder(i),
                    language: LanguageId::new("t"),
                    targets: Vec::new(),
                    toolchain: None,
                    model,
                }
            })
            .collect();
        let report = DiscoveryReport {
            projects,
            ..DiscoveryReport::default()
        };
        let units = ImpactUnits::of(&crate::project_model::ProjectModel::build(&report, &[]));
        let of = |i: usize| units.dependents(units.holding(&folder(i).join("a.t")).unwrap());
        assert_eq!(of(0), [""; 0]);
        assert_eq!(of(3), ["t#0", "t#1", "t#2"]);
        assert_eq!(of(2999).len(), MAX_DEPENDENT_PROJECTS - 1);
    }

    #[test]
    fn a_changed_file_is_read_within_its_bound_and_never_through_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let (small, large) = (dir.path().join("a.rs"), dir.path().join("b.rs"));
        std::fs::write(&small, "fn a() {}").unwrap();
        // One byte more than the bound, however large the file is.
        std::fs::write(&large, "x".repeat(3 * MAX_IMPACT_FILE)).unwrap();
        assert_eq!(read_changed(&small).as_deref(), Some("fn a() {}"));
        assert_eq!(read_changed(&large).unwrap().len(), MAX_IMPACT_FILE + 1);
        assert_eq!(read_changed(&dir.path().join("gone.rs")), None);
        #[cfg(unix)]
        {
            let link = dir.path().join("link.rs");
            std::os::unix::fs::symlink(&small, &link).unwrap();
            assert_eq!(read_changed(&link), None);
        }
    }

    #[test]
    fn declarations_are_compared_and_public_ones_are_api_changes() {
        let before = "pub fn total(a: i32) -> i32 {\n    a * 2\n}\n\nfn helper() -> i32 {\n    1\n}\n\npub fn gone() {}\n";
        let after = "pub fn total(a: i64) -> i64 {\n    a * 2\n}\n\nfn helper() -> i32 {\n    2\n}\n\npub fn fresh() {}\n";
        let p = pair(before, after);
        let changes = compare(&rust(before), &rust(after), &p);
        let by = |name: &str| changes.iter().find(|c| c.name == name).unwrap();
        assert_eq!(by("total").change, SymbolChange::Signature);
        assert_eq!(by("total").api, Some(ApiChange::MaybeBreaking));
        assert_eq!(by("helper").change, SymbolChange::Body);
        assert_eq!(by("helper").api, None, "private");
        assert_eq!(by("gone").change, SymbolChange::Removed);
        assert_eq!(by("gone").api, Some(ApiChange::Breaking));
        assert_eq!(by("fresh").api, Some(ApiChange::Addition));
        assert_eq!(changes.len(), 4);
    }

    #[test]
    fn changed_lines_follow_the_longest_common_subsequence() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            changed_lines(&s(&["a", "b", "c"]), &s(&["a", "x", "b", "c"])),
            [1]
        );
        assert_eq!(
            changed_lines(&s(&["a", "b"]), &s(&["a", "b"])),
            Vec::<usize>::new()
        );
        assert_eq!(changed_lines(&s(&[]), &s(&["a"])), [0]);
        assert_eq!(
            changed_lines(&s(&["a", "b", "c"]), &s(&["a", "c"])),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn mentions_are_whole_words() {
        let names: Names = [("total".to_owned(), ["core".to_owned()].into())].into();
        assert!(mentions("let totals = 1;\nsubtotal();\n", &names).is_none());
        assert_eq!(
            mentions("x\n  core::total(3)\n", &names).unwrap(),
            Mention {
                names: vec!["total".to_owned()],
                line: 1,
                preview: "core::total(3)".to_owned(),
                module: true,
            }
        );
        assert!(!is_searchable("new") && !is_searchable("id") && is_searchable("total"));
    }

    #[test]
    fn a_name_counts_for_more_beside_the_module_that_declares_it() {
        let names: Names = [
            ("total".to_owned(), ["cart".to_owned()].into()),
            ("open".to_owned(), ["shop".to_owned()].into()),
        ]
        .into();
        let module = |text: &str| mentions(text, &names).unwrap().module;
        for imported in [
            "use crate::cart::total;\n",
            "from .cart import total\n",
            "import { total } from \"./cart\";\n",
            "import {\n  total,\n} from './cart';\n",
            "const { total } = require('./cart');\n",
            "#include \"cart.h\"\nint x = total();\n",
            "import cart\n\nx = cart.total()\n",
        ] {
            assert!(module(imported), "{imported}");
        }
        for chance in [
            "let total = 1;\n",
            "let cart = total;\n",
            "let x = self.cart.total;\n",
            "use crate::shop;\nlet total = 1;\n",
        ] {
            assert!(!module(chance), "{chance}");
        }
        let of = |p: &str| module_of(Path::new(p)).unwrap();
        assert_eq!(of("/w/app/cart.rs"), "cart");
        assert_eq!(of("/w/my-core/src/lib.rs"), "my_core");
        assert_eq!(of("/w/app/cart/__init__.py"), "cart");
    }
}
