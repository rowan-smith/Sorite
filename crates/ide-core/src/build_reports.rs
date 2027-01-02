//! Build Detective (`sorite.build-detective`, P4E-054): the host's side.
//! `ide_build_reports` reads what Cargo and MSBuild write about a build. Here
//! is which report is opened, and how a build is asked to write one: as an
//! ordinary task, with the permission that each task needs, and never by
//! itself.
//!
//! Reports stay in memory, a few of them, until the extension goes off or a
//! person closes them. Sorite keeps no copy on the disk.

use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use ide_build_reports::{Report, cargo, msbuild};
use ide_contracts::Origin;
use ide_languages::provider::{OutputStream, TaskAction};

use super::Ide;
use crate::background::{Job, JobId, Outcome};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::tasks::{RunId, RunState, TaskCommand, TaskConfig, TaskId};
use crate::workspace_fs::WorkspaceFs;

/// What the window shows.
pub use ide_build_reports as tools;

pub const EXTENSION: &str = "sorite.build-detective";
const COMMAND_OWNER: &str = EXTENSION;
/// The tool window.
pub const VIEW: &str = "sorite.build-detective.report";
/// Asks for a report file and shows it.
pub const OPEN: &str = "sorite.build-detective.open";
/// Builds with a report, and shows it.
pub const BUILD: &str = "sorite.build-detective.build";
const COMMANDS: [(&str, &str, &str); 2] = [
    (OPEN, "Open a Build Report", "View"),
    (BUILD, "Build and Show What Took Long", "Run"),
];
/// The most reports that are kept, and the most steps in all of them.
pub const MAX_REPORTS: usize = 8;
const MAX_KEPT_STEPS: usize = 1_000_000;
/// The largest page of Cargo and the largest log of MSBuild that are read.
const MAX_PAGE: u64 = 64 << 20;
const MAX_LOG: u64 = 1 << 30;

/// Where a report came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum From {
    /// A file that a person opened.
    File(PathBuf),
    /// A build that was started here: the name of its task.
    Build(String),
}

/// A report that was read.
#[derive(Debug)]
pub struct Kept {
    pub id: u64,
    pub from: From,
    /// When the file was written, or the build ended.
    pub at: Option<SystemTime>,
    /// The revision of the project when the build began.
    pub revision: Option<String>,
    /// The folders that paths of the report can be relative to.
    bases: Vec<PathBuf>,
    pub report: Report,
}

/// What is read on the background lane.
pub(crate) struct Work {
    source: Source,
    stop: Arc<AtomicBool>,
}

enum Source {
    Opened {
        root: PathBuf,
        path: PathBuf,
    },
    /// Written by a build of ours.
    Made {
        path: PathBuf,
        /// Deleted with what is in it when it was read.
        folder: Option<tempfile::TempDir>,
        /// What the build printed, when that holds the reasons.
        printed: Option<(String, bool)>,
        /// How the build ended, which Cargo's page does not say.
        ok: bool,
    },
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Work(build report)")
    }
}

pub(crate) struct Done {
    stop: Arc<AtomicBool>,
    result: Result<(Report, Option<SystemTime>), msbuild::Failure>,
}

fn cannot(path: &Path, why: &dyn std::fmt::Display) -> msbuild::Failure {
    msbuild::Failure::Cannot(format!("{} cannot be read: {why}.", name_of(path)))
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

impl Work {
    pub(crate) fn run(self) -> Done {
        let stop = Arc::clone(&self.stop);
        // What a file says is not trusted.
        let read = std::panic::AssertUnwindSafe(|| self.read());
        let result = std::panic::catch_unwind(read).unwrap_or_else(|_| {
            let why = "This report cannot be read: it is damaged.";
            Err(msbuild::Failure::Cannot(why.into()))
        });
        Done { stop, result }
    }

    fn read(self) -> Result<(Report, Option<SystemTime>), msbuild::Failure> {
        let stop = || self.stop.load(Ordering::Relaxed);
        match self.source {
            Source::Opened { root, path } => {
                let files = WorkspaceFs::open(&root).map_err(|e| cannot(&path, &e))?;
                let rel = files.relative(&path).map_err(|e| cannot(&path, &e))?;
                let file = files.open_regular(&rel).map_err(|e| cannot(&path, &e))?;
                report(file, &path, &stop)
            }
            Source::Made {
                path,
                folder,
                printed,
                ok,
            } => {
                let meta = std::fs::symlink_metadata(&path).map_err(|e| cannot(&path, &e))?;
                if !meta.is_file() {
                    return Err(cannot(&path, &"it is not a file"));
                }
                let file = std::fs::File::open(&path).map_err(|e| cannot(&path, &e))?;
                let read = report(file, &path, &stop);
                drop(folder);
                let (mut report, at) = read?;
                report.ok.get_or_insert(ok);
                if let Some((text, whole)) = printed {
                    report.reasons = Some(cargo::reasons(&text));
                    if !whole {
                        report.notes.push(
                            "Cargo printed more than Sorite keeps, so some reasons are missing."
                                .into(),
                        );
                    }
                }
                Ok((report, at))
            }
        }
    }
}

fn report(
    mut file: std::fs::File,
    path: &Path,
    stop: &dyn Fn() -> bool,
) -> Result<(Report, Option<SystemTime>), msbuild::Failure> {
    let meta = file.metadata().map_err(|e| cannot(path, &e))?;
    let at = meta.modified().ok();
    let mut start = [0; 2];
    let packed = file.read_exact(&mut start).is_ok() && msbuild::is_report(&start);
    let limit = if packed { MAX_LOG } else { MAX_PAGE };
    if meta.len() > limit {
        let why = format!("it is larger than {} MiB", limit >> 20);
        return Err(cannot(path, &why));
    }
    if packed {
        let all = std::io::Cursor::new(start).chain(file);
        return msbuild::read(all, stop).map(|r| (r, at));
    }
    let mut bytes = start.to_vec();
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|e| cannot(path, &e))?;
    let text = String::from_utf8_lossy(&bytes);
    if !cargo::is_report(&text) {
        return Err(msbuild::Failure::Cannot(format!(
            "{} is no build report that Sorite knows. It reads the page that `cargo build \
             --timings` makes, and the binary log that `dotnet build -bl` makes.",
            name_of(path)
        )));
    }
    cargo::read(&text)
        .map(|r| (r, at))
        .map_err(msbuild::Failure::Cannot)
}

/// A build with a report that has not ended.
struct Building {
    run: RunId,
    label: String,
    revision: Option<String>,
    bases: Vec<PathBuf>,
    kind: Kind,
}

enum Kind {
    Cargo,
    /// The private folder that the log is written to.
    MsBuild(tempfile::TempDir),
}

struct Reading {
    job: JobId,
    stop: Arc<AtomicBool>,
    from: From,
    revision: Option<String>,
    bases: Vec<PathBuf>,
}

/// Empty while the extension is off.
#[derive(Default)]
pub(crate) struct Detective {
    on: bool,
    kept: Vec<Arc<Kept>>,
    next: u64,
    building: Option<Building>,
    reading: Option<Reading>,
    failed: Option<String>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Build Detective".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

/// The tools whose builds can write a report, by a project's language.
fn writes_cargo(language: &str) -> Option<bool> {
    match language {
        "rust" => Some(true),
        "csharp" => Some(false),
        _ => None,
    }
}

impl Ide {
    pub fn build_detective_on(&self) -> bool {
        self.build_reports.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was read when it goes.
    pub(crate) fn build_detective_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.build_reports.on {
            return;
        }
        self.cancel_build_report();
        self.build_reports = Detective {
            on: want,
            ..Detective::default()
        };
        if want {
            let all = COMMANDS.map(|(id, title, group)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, group, &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Build Detective command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Build Detective view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, ..) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
        }
    }

    /// Read a report file of an open folder.
    ///
    /// # Errors
    ///
    /// Why it is not read.
    pub fn open_build_report(&mut self, path: &Path) -> Result<(), String> {
        let (root, path) = self.build_report_path(path)?;
        let from = From::File(path.clone());
        let bases = (path.ancestors().skip(1))
            .take_while(|p| p.starts_with(&root))
            .map(Path::to_path_buf)
            .collect();
        self.read_build_report(Source::Opened { root, path }, from, None, bases)
    }

    fn build_report_path(&self, path: &Path) -> Result<(PathBuf, PathBuf), String> {
        if !self.build_reports.on {
            return Err("Build Detective is off.".into());
        }
        if path.components().any(|c| c == Component::ParentDir) {
            return Err("The path must not contain `..`.".into());
        }
        let (root, path) = self
            .owner_root_respelled(path)
            .map(|(w, p)| (w.root().to_path_buf(), p))
            .ok_or("The file is outside the open folders.")?;
        let request = crate::access::Request::new(crate::artifacts::INSPECT_ACCESS).at(&path);
        self.check(&crate::access::user(), request)
            .map_err(|e| crate::access::reason(&e))?;
        Ok((root, path))
    }

    fn read_build_report(
        &mut self,
        source: Source,
        from: From,
        revision: Option<String>,
        bases: Vec<PathBuf>,
    ) -> Result<(), String> {
        if let Some(reading) = self.build_reports.reading.take() {
            reading.stop.store(true, Ordering::Relaxed);
            self.background.cancel(reading.job);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let work = Work {
            source,
            stop: Arc::clone(&stop),
        };
        let job = (self.background.submit(Job::BuildReport(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::BuildReport);
        self.build_reports.reading = Some(Reading {
            job,
            stop,
            from,
            revision,
            bases,
        });
        self.build_reports.failed = None;
        Ok(())
    }

    /// The build tasks that can write a report, with their names: those of
    /// Rust and .NET projects.
    pub fn builds_with_report(&self) -> Vec<(TaskId, String)> {
        let tasks = self.task_configs().iter();
        tasks
            .filter(|t| t.action == TaskAction::Build && !t.terminal)
            .filter(|t| self.build_report_kind(t).is_some())
            .map(|t| (t.id.clone(), t.label.clone()))
            .collect()
    }

    fn build_report_kind(&self, task: &TaskConfig) -> Option<bool> {
        let TaskCommand::Provider { project, .. } = &task.command else {
            return None;
        };
        writes_cargo(self.project(project)?.language.as_str())
    }

    /// Run a build task, asked to write a report. It is the same task with
    /// one argument more, and needs the same permission. What is built, and
    /// what is built again, is decided by the tool as in each build.
    ///
    /// # Errors
    ///
    /// Why it does not run.
    pub fn build_with_report(&mut self, task: &TaskId) -> Result<RunId, String> {
        if !self.build_reports.on {
            return Err("Build Detective is off.".into());
        }
        if self.build_reports.building.is_some() {
            return Err("A build with a report is running.".into());
        }
        let mut config = (self.task_config(task).cloned()).ok_or("This task is not there.")?;
        let cargo = (self.build_report_kind(&config))
            .ok_or("This build cannot write a report that Sorite reads.")?;
        // Nothing is made on the disk for a build that may not run.
        self.authorize(crate::trust::Permission::WorkspaceExecution)?;
        let kind = if cargo {
            for argument in ["--timings", "--verbose"] {
                if !config.extra_args.iter().any(|a| a == argument) {
                    config.extra_args.push(argument.into());
                }
            }
            Kind::Cargo
        } else {
            let cache = self.config_paths().cache_base();
            let folder = crate::tool_runs::private_folder(&cache, "sorite-build-")
                .map_err(|e| format!("There is no folder for the report: {e}"))?;
            // Without the files of the projects, which the log would hold.
            let log = folder.path().join("build.binlog");
            let log = log.to_str().ok_or("The cache folder has an odd name.")?;
            (config.extra_args).push(format!("-bl:{log};ProjectImports=None"));
            Kind::MsBuild(folder)
        };
        let project = config.project.clone().unwrap_or_default();
        let folder = self.project(&project).map(|p| p.root.clone());
        let bases = folder.map_or_else(Vec::new, |folder| {
            let top = self.owner_root(&folder).map(|w| w.root().to_path_buf());
            let inside = |p: &&Path| top.as_ref().is_some_and(|t| p.starts_with(t));
            let above = folder.ancestors().take_while(inside);
            above.map(Path::to_path_buf).collect()
        });
        let revision = self.revision_of(&project);
        let label = config.label.clone();
        let run = self.run_task_config(config)?;
        self.build_reports.failed = None;
        self.build_reports.building = Some(Building {
            run,
            label,
            revision,
            bases,
            kind,
        });
        Ok(run)
    }

    /// Owner turn: read the report of a build that ended.
    pub(crate) fn build_reports_tick(&mut self) {
        let Some(building) = &self.build_reports.building else {
            return;
        };
        let state = self
            .task_run(building.run)
            .map(|r| (r.state, r.stderr_dropped));
        let ended = match &state {
            Some((state, _)) => state.is_finished(),
            None => true,
        };
        if !ended {
            return;
        }
        let Some(building) = self.build_reports.building.take() else {
            return;
        };
        let (ok, dropped) = match state {
            // A build that failed has a report too.
            Some((RunState::Exited { success, .. }, dropped)) => (success, dropped),
            Some((RunState::Failed(why), _)) => {
                self.build_reports.failed = Some(format!("The build did not run: {why}."));
                return;
            }
            _ => return,
        };
        let source = match building.kind {
            Kind::MsBuild(folder) => Source::Made {
                path: folder.path().join("build.binlog"),
                folder: Some(folder),
                printed: None,
                ok,
            },
            Kind::Cargo => {
                let text = self.task_output(building.run, OutputStream::Stderr);
                let text = text.unwrap_or_default();
                let page = cargo::saved_to(&text).map(PathBuf::from);
                let named = |p: &PathBuf| p.is_absolute() && name_of(p).starts_with("cargo-timing");
                let Some(path) = page.filter(named) else {
                    self.build_reports.failed = Some("Cargo wrote no report.".into());
                    return;
                };
                Source::Made {
                    path,
                    folder: None,
                    printed: Some((text, dropped == 0)),
                    ok,
                }
            }
        };
        let from = From::Build(building.label);
        let read = self.read_build_report(source, from, building.revision, building.bases);
        if let Err(why) = read {
            self.build_reports.failed = Some(why);
        }
    }

    pub(super) fn finish_build_report(&mut self, outcome: Outcome) {
        let Outcome::BuildReport(done) = outcome else {
            // Stopped before it began.
            return;
        };
        let state = &mut self.build_reports;
        let ours = |r: &mut Reading| Arc::ptr_eq(&r.stop, &done.stop);
        // Given up, or another one was asked for since.
        let Some(reading) = state.reading.take_if(ours) else {
            return;
        };
        match done.result {
            Ok((report, at)) => {
                // One file once: as it is now.
                state.kept.retain(|k| {
                    !matches!((&k.from, &reading.from), (From::File(a), From::File(b)) if a == b)
                });
                state.next += 1;
                let kept = Kept {
                    id: state.next,
                    from: reading.from,
                    at,
                    revision: reading.revision,
                    bases: reading.bases,
                    report,
                };
                state.kept.insert(0, Arc::new(kept));
                state.kept.truncate(MAX_REPORTS);
                let mut steps = 0;
                let mut first = true;
                state.kept.retain(|k| {
                    steps += k.report.steps.len();
                    std::mem::take(&mut first) || steps <= MAX_KEPT_STEPS
                });
            }
            Err(msbuild::Failure::Stopped) => {}
            Err(msbuild::Failure::Cannot(why)) => state.failed = Some(why),
        }
    }

    /// The reports that were read, the last one first.
    pub fn build_reports(&self) -> &[Arc<Kept>] {
        &self.build_reports.kept
    }

    /// The build that runs to get a report.
    pub fn build_report_run(&self) -> Option<RunId> {
        self.build_reports.building.as_ref().map(|b| b.run)
    }

    pub fn reading_build_report(&self) -> bool {
        self.build_reports.reading.is_some()
    }

    /// Why there is no report of the last build or file.
    pub fn build_report_failure(&self) -> Option<&str> {
        self.build_reports.failed.as_deref()
    }

    /// Stop the build that was started here, or the reading.
    pub fn cancel_build_report(&mut self) {
        if let Some(building) = self.build_reports.building.take() {
            self.cancel_task(building.run);
        }
        if let Some(reading) = self.build_reports.reading.take() {
            reading.stop.store(true, Ordering::Relaxed);
            self.background.cancel(reading.job);
        }
    }

    pub fn close_build_report(&mut self, id: u64) {
        self.build_reports.kept.retain(|k| k.id != id);
    }

    /// The file of an open folder that a report means with `file`, if it is
    /// there. `near` is the file whose folder it may be relative to.
    pub fn build_report_file(&self, of: &Kept, file: &str, near: Option<&str>) -> Option<PathBuf> {
        let file = Path::new(file);
        let near = near.map(Path::new).and_then(Path::parent);
        let mut all: Vec<PathBuf> = Vec::new();
        if file.is_absolute() {
            all.push(file.to_path_buf());
        } else {
            all.extend(near.map(|n| n.join(file)));
            all.extend(of.bases.iter().map(|b| b.join(file)));
        }
        all.into_iter().find_map(|path| {
            if path.components().any(|c| c == Component::ParentDir) {
                return None;
            }
            let (root, path) = self.owner_root_respelled(&path)?;
            let files = WorkspaceFs::open(root.root()).ok()?;
            let rel = files.relative(&path).ok()?;
            files.open_regular(&rel).is_ok().then_some(path)
        })
    }

    /// Folders were closed or trust went: forget what came from files that
    /// may no longer be read.
    pub(crate) fn recheck_build_reports(&mut self) {
        let gone: Vec<u64> = (self.build_reports.kept.iter())
            .filter(|k| match &k.from {
                From::File(path) => self.build_report_path(path).is_err(),
                From::Build(_) => !k.bases.iter().any(|b| self.owner_root(b).is_some()),
            })
            .map(|k| k.id)
            .collect();
        for id in gone {
            self.close_build_report(id);
        }
    }
}
