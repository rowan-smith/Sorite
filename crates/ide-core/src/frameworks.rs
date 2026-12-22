//! Framework facts (P4-020, proposed ADR 0109): the host of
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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;

use ide_languages::GrammarId;
pub use ide_languages::frameworks::{Basis, FactKind};
use ide_languages::frameworks::{
    Detected, FactLink, FileInput, FrameworkFact, FrameworkModule, ProjectInput,
};
use ide_languages::relations::DeclaredName;

use crate::Ide;
use crate::invalidations::Invalidation;
use crate::search_targets::SearchTarget;

/// Files a framework scan reads.
pub const MAX_FRAMEWORK_FILES: usize = 20_000;
/// Facts kept for a project.
pub const MAX_FRAMEWORK_FACTS: usize = 10_000;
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
        let modules = self.framework_modules();
        if modules.is_empty() {
            return Err("No language module contributes framework support".into());
        }
        self.cancel_framework_facts();
        let cancel = Arc::new(AtomicBool::new(false));
        let listing = self.plan_listing_job(
            &SearchTarget::Project { id: id.to_owned() },
            crate::search::SearchLimits {
                max_files: MAX_FRAMEWORK_FILES,
                ..crate::search::SearchLimits::default()
            },
            Arc::clone(&cancel),
        )?;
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
        std::thread::Builder::new()
            .name("framework-facts".into())
            .spawn(move || {
                let detected = detect(&project, &modules);
                let units = units_of(&project);
                let answer = if detected.is_empty() {
                    Ok(Scan {
                        frameworks: Vec::new(),
                        facts: Vec::new(),
                        findings: Vec::new(),
                        files_read: 0,
                        truncated: None,
                    })
                } else {
                    match listing.run() {
                        crate::search::SearchOutput::Files(files, truncated, _) => Ok(scan(
                            Layout {
                                root: &project.root,
                                units: &units,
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
        });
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
                    report.state = ReportState::Done;
                }
                Err(e) => report.state = ReportState::Failed(e),
            }
        }
        self.mark(Invalidation::Search);
        true
    }
}

struct Active {
    module: Arc<dyn FrameworkModule>,
    detected: DetectedFramework,
    needs_facts: bool,
}

/// The folders of the project's project files (its targets' packages),
/// deepest first: a file belongs to the first that contains it. A
/// workspace-level project (a solution with many project files) is so
/// split into the units the compiler builds separately.
fn units_of(project: &ide_languages::provider::ProjectDescriptor) -> Vec<PathBuf> {
    let mut units: Vec<PathBuf> = project
        .targets
        .iter()
        .filter_map(|t| t.package.as_ref())
        .filter_map(|p| project.root.join(p).parent().map(Path::to_path_buf))
        .collect();
    units.sort_by_key(|u| std::cmp::Reverse(u.components().count()));
    units.dedup();
    units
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
    let mut files: Vec<(Option<PathBuf>, Option<String>, Vec<String>)> = Vec::new();
    for target in &project.targets {
        let Some(package) = &target.package else {
            continue;
        };
        let path = project.root.join(package);
        if files.iter().any(|(p, _, _)| p.as_ref() == Some(&path)) {
            continue;
        }
        let text = crate::fsio::read_bounded(&path, MAX_PROJECT_FILE)
            .ok()
            .and_then(|(b, _)| String::from_utf8(b).ok());
        files.push((Some(path), text, target.frameworks.clone()));
    }
    if files.is_empty() {
        files.push((None, None, Vec::new()));
    }
    let mut out: Vec<Active> = Vec::new();
    for module in modules {
        for (path, text, frameworks) in &files {
            let name = path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let input = ProjectInput {
                file: text.as_deref().map(|t| (name.as_str(), t)),
                target_frameworks: frameworks,
                facts: &project.model,
            };
            let Some(Detected {
                version,
                evidence,
                needs_facts,
            }) = module.detect(&input)
            else {
                continue;
            };
            let spec = module.spec();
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
            });
            break;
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

/// The worker's part: read the files the detected modules read, collect
/// facts and declarations, resolve links, inspect.
/// Where the project is: its root and its units ([`units_of`]).
struct Layout<'a> {
    root: &'a Path,
    units: &'a [PathBuf],
}

fn scan(
    layout: Layout<'_>,
    active: Vec<Active>,
    files: &[PathBuf],
    grammars: &HashMap<String, GrammarId>,
    open: &HashMap<PathBuf, String>,
    listing_truncated: Option<String>,
    stop: &AtomicBool,
) -> Scan {
    let Layout { root, units } = layout;
    let mut raw: Vec<(usize, PathBuf, FrameworkFact)> = Vec::new();
    let mut decls: Vec<Decl> = Vec::new();
    let mut truncated = listing_truncated;
    let mut files_read = 0;
    let limits = ide_languages::declarations::DeclarationLimits {
        max_bytes: MAX_SOURCE_FILE,
        max_declarations: 10_000,
        ..Default::default()
    };
    for path in files {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let rel = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let readers: Vec<usize> = active
            .iter()
            .enumerate()
            .filter(|(_, a)| a.module.spec().reads(&rel))
            .map(|(i, _)| i)
            .collect();
        if readers.is_empty() {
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
        let ext = rel
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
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
            raw.extend(out.into_iter().map(|f| (i, path.clone(), f)));
        }
        if raw.len() >= MAX_FRAMEWORK_FACTS {
            raw.truncate(MAX_FRAMEWORK_FACTS);
            truncated = Some(format!("stopped at {MAX_FRAMEWORK_FACTS} facts"));
            break;
        }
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
    }
}
