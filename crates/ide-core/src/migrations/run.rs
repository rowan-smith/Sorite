//! What the framework's own tool does, after a person read what will run.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use ide_languages::migrations::{Answer, Operation, Plan, Printed, Target};
use ide_languages::provider::CancelToken;

use super::found::{Set, Unit, closure, up_to};
use super::{EXTENSION, Ide, label, root_of};
use crate::package_ops::{compare, copy_project, proposal};
use crate::tool_runs::{ToolError, ToolRun, run_tool};
use crate::transaction::EditProposal;

/// How long one step may take. A first build of large projects is slow.
const STEP_TIME: Duration = Duration::from_secs(900);
/// What is read of a tool's answer. Scripts are long.
const MAX_OUTPUT: usize = 16 * 1024 * 1024;
/// Lines that are kept of what was printed.
pub const MAX_LINES: usize = 400;
/// Largest file beside the projects that a copy gets.
const MAX_OUTER: u64 = 4 * 1024 * 1024;

const MADE_IN_A_COPY: &str = "The framework's tool made this in a temporary copy of the projects. Nothing in the folder has changed yet.";
/// Said before the tool runs.
pub const COPY: &str = "The tool works in a temporary copy of the projects, and you see what it wrote before it is kept. The copy is not a sandbox: code that runs there can still reach other files and the network.";
pub const IN_PLACE: &str =
    "The projects are built where they are, as with any build. No source is changed.";

/// What will run, for the person to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanView {
    pub id: u64,
    pub operation: Operation,
    pub label: String,
    pub context: String,
    /// The project with the migrations, and the one that is started.
    pub project: String,
    pub program: String,
    pub environment: Option<String>,
    /// As they are run, without secrets.
    pub commands: Vec<String>,
    /// Whose code runs.
    pub runs: String,
    pub network: bool,
    pub reads_database: bool,
    pub notes: Vec<String>,
}

pub(crate) struct Stored {
    view: PlanView,
    plan: Plan,
    set: Set,
    /// The open folder that holds the projects.
    root: PathBuf,
    /// Folders of the projects that take part.
    folders: Vec<PathBuf>,
    /// The folder with the project of the migrations.
    home: PathBuf,
    /// A folder that has to be on the path.
    tool: Option<PathBuf>,
}

/// How an operation ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Ended {
    /// Source to review ([`crate::transaction`]).
    Proposed(Box<EditProposal>),
    /// The tool left the source as it was.
    Unchanged,
    Answered(Answer),
    Failed(String),
    Cancelled,
}

/// An operation that was run.
#[derive(Debug, Clone, PartialEq)]
pub struct Ran {
    pub view: PlanView,
    pub ended: Ended,
    /// What was printed, without secrets.
    pub output: Vec<String>,
    pub took: Duration,
}

pub(crate) struct Running {
    view: PlanView,
    rx: Receiver<(Ended, Vec<String>)>,
    cancel: CancelToken,
    step: Arc<AtomicUsize>,
    begun: Instant,
}

/// The run that is going on.
#[derive(Debug, Clone, Copy)]
pub struct Progress<'a> {
    pub view: &'a PlanView,
    /// Counted from 1, of [`PlanView::commands`].
    pub step: usize,
    pub since: Duration,
}

struct Work {
    id: u64,
    stored: Stored,
    /// Where the copy goes, for an operation that writes source.
    copy: Option<tempfile::TempDir>,
    path: Vec<PathBuf>,
    homes: Vec<(String, PathBuf)>,
    supervisor: ide_process::Supervisor,
    cancel: CancelToken,
    step: Arc<AtomicUsize>,
}

/// The folder that holds all of `folders`.
fn common(folders: &[PathBuf]) -> PathBuf {
    let mut out = folders.first().cloned().unwrap_or_default();
    while !folders.iter().all(|f| f.starts_with(&out)) && out.pop() {}
    out
}

impl Work {
    fn run(&self) -> (Ended, Vec<String>) {
        let mut output = Vec::new();
        let ended = match self.work(&mut output) {
            Ok(ended) => ended,
            Err(_) if self.cancel.is_cancelled() => Ended::Cancelled,
            Err(why) => Ended::Failed(ide_process::redact(&why)),
        };
        let more = output.len().saturating_sub(MAX_LINES);
        output.drain(..more);
        (ended, output)
    }

    fn work(&self, output: &mut Vec<String>) -> Result<Ended, String> {
        let root = &self.stored.root;
        let skipped = self.stored.set.provider.skipped_folders();
        let copied = match &self.copy {
            Some(folder) => Some((folder.path().join("files"), self.copied(folder, skipped)?)),
            None => None,
        };
        let base = copied.as_ref().map_or(root.as_path(), |(to, _)| to);
        let mut last = None;
        for (at, step) in self.stored.plan.steps.iter().enumerate() {
            self.step.store(at + 1, Ordering::Relaxed);
            let is_last = at + 1 == self.stored.plan.steps.len();
            let report = run_tool(&ToolRun {
                invocation: step,
                root,
                cwd_base: base,
                path: &self.path,
                homes: &self.homes,
                supervisor: &self.supervisor,
                cancel: &self.cancel,
                owner: format!("migrations:{EXTENSION}"),
                operation: self.id,
                holder: ide_process::Holder::Person,
                deadline: STEP_TIME,
                limit: MAX_OUTPUT,
                stderr_lines: 200,
            })
            .map_err(|e| match e {
                ToolError::Cancelled => "cancelled".to_owned(),
                ToolError::Refused(why) | ToolError::Missing(why) | ToolError::Failed(why) => why,
            })?;
            let out = String::from_utf8_lossy(&report.stdout).into_owned();
            let asks = matches!(self.stored.view.operation, Operation::Script { .. });
            let kept = (out.lines()).filter(|l| !(is_last && asks && l.starts_with("data:")));
            output.extend(kept.map(ide_process::redact));
            output.extend(report.stderr_tail.iter().cloned());
            if report.stdout_truncated {
                return Err("The tool printed more than can be read.".into());
            }
            let printed = Printed {
                out: &out,
                err: &report.stderr_tail,
                success: report.success,
            };
            let provider = &self.stored.set.provider;
            if is_last || !report.success {
                // A step before the last one has nothing to say but why it
                // stopped.
                last = Some(provider.answer(&self.stored.view.operation, &printed)?);
            }
            if !report.success && !is_last {
                return Err(format!("{} stopped.", step.program.display()));
            }
        }
        let Some((to, copied)) = copied else {
            return Ok(Ended::Answered(last.unwrap_or(Answer::Done)));
        };
        let home = self.stored.home.strip_prefix(root).unwrap_or(Path::new(""));
        let ending = self.stored.set.provider.extension();
        let wanted = |path: &Path| {
            path.starts_with(home)
                && (path.extension()).is_some_and(|e| e.eq_ignore_ascii_case(ending))
        };
        let changes = compare(root, &to, &copied, skipped, &wanted)?;
        if changes.is_empty() {
            return Ok(Ended::Unchanged);
        }
        let view = &self.stored.view;
        Ok(Ended::Proposed(Box::new(proposal(
            &view.label,
            MADE_IN_A_COPY,
            &view.commands,
            changes,
        ))))
    }

    /// Copy the projects, and the files above them that change how they
    /// are built. Paths stay what they are below the open folder.
    fn copied(
        &self,
        folder: &tempfile::TempDir,
        skipped: &[&str],
    ) -> Result<BTreeSet<PathBuf>, String> {
        let root = &self.stored.root;
        let to = folder.path().join("files");
        let from = common(&self.stored.folders);
        let within = from.strip_prefix(root).unwrap_or(Path::new(""));
        let copied = copy_project(&from, &to.join(within), skipped, &self.cancel)?;
        for above in up_to(&from, root).into_iter().skip(1) {
            for name in self.stored.set.provider.outer_files() {
                let file = above.join(name);
                let small = std::fs::symlink_metadata(&file)
                    .is_ok_and(|m| m.is_file() && m.len() <= MAX_OUTER);
                let Some(rel) = file.strip_prefix(root).ok().filter(|_| small) else {
                    continue;
                };
                let goal = to.join(rel);
                if let Some(parent) = goal.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                std::fs::copy(&file, &goal)
                    .map_err(|e| format!("could not copy {}: {e}", rel.display()))?;
            }
        }
        Ok(copied.into_iter().map(|p| within.join(p)).collect())
    }
}

/// A path below `root`.
fn below(root: &Path, unit: &Unit) -> Result<PathBuf, String> {
    (unit.file.strip_prefix(root).map(Path::to_path_buf))
        .map_err(|_| format!("{} is not in the folder {}.", unit.name, root.display()))
}

impl Ide {
    /// Say what `operation` would run for the context `set` of what was
    /// read last, with `program` started. Nothing runs yet.
    ///
    /// # Errors
    ///
    /// Why it cannot be done.
    pub fn plan_migration(
        &mut self,
        set: usize,
        program: usize,
        framework: Option<&str>,
        operation: Operation,
    ) -> Result<PlanView, String> {
        const AGAIN: &str = "Read the migrations again.";
        let found = self.migrations.found.clone().ok_or(AGAIN)?;
        let set = found.sets.get(set).ok_or(AGAIN)?.clone();
        let units = &found.units;
        let (unit, start) = (&units[set.unit], units.get(program).ok_or(AGAIN)?);
        if let Operation::Add { name } = &operation {
            set.check_name(name)?;
        }
        if operation == Operation::Remove && set.migrations.is_empty() {
            return Err("There is no migration to remove.".into());
        }
        let root = root_of(&found.roots, &unit.file).ok_or(AGAIN)?.clone();
        let tool = (set.provider)
            .tool(
                &up_to(start.folder(), &root),
                self.migrations.home.as_deref(),
            )
            .ok_or_else(|| {
                format!(
                    "The tool of {} is not installed. This installs it: {}",
                    set.framework(),
                    set.install()
                )
            })?;
        let mut parts = closure(units, set.unit);
        parts.extend(closure(units, program));
        let mut folders: Vec<PathBuf> = Vec::new();
        for part in parts {
            below(&root, &units[part])?;
            let folder = units[part].folder().to_path_buf();
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        // The tool reads files, so it would not see what is not saved.
        let unsaved = (self.documents.values())
            .filter(|d| d.is_dirty() && folders.iter().any(|f| d.path.starts_with(f)))
            .find_map(|d| Some(d.path.file_name()?.to_string_lossy().into_owned()));
        if let Some(name) = unsaved {
            return Err(format!("Save {name} first. The tool reads the files."));
        }
        // With several target frameworks it has to be one of them.
        let framework = match (framework, start.frameworks.as_slice()) {
            (Some(one), _) => Some(one.to_owned()),
            (None, [first, _, ..]) => Some(first.clone()),
            _ => None,
        };
        let target = Target {
            project: below(&root, unit)?,
            startup: below(&root, start)?,
            context: (set.full_name.clone()).unwrap_or_else(|| set.context.clone()),
            framework,
            environment: self.migration_environment(),
            version: set.version.clone(),
            tool: tool.clone(),
        };
        let plan = set.provider.plan(&target, &operation)?;
        let mut notes = vec![match operation.changes_source() {
            true => COPY.to_owned(),
            false => IN_PLACE.to_owned(),
        }];
        notes.extend(plan.notes.iter().cloned());
        self.migrations.next += 1;
        let view = PlanView {
            id: self.migrations.next,
            label: label(&operation),
            operation,
            context: set.context.clone(),
            project: unit.name.clone(),
            program: start.name.clone(),
            environment: target.environment,
            commands: (plan.steps.iter())
                .map(|s| {
                    let program = s.program.display().to_string();
                    let words = std::iter::once(program).chain(s.args.iter().cloned());
                    ide_process::redact(&words.collect::<Vec<_>>().join(" "))
                })
                .collect(),
            runs: plan.runs.clone(),
            network: plan.network,
            reads_database: plan.reads_database,
            notes,
        };
        self.migrations.plan = Some(Stored {
            view: view.clone(),
            home: unit.folder().to_path_buf(),
            plan,
            set,
            root,
            folders,
            tool: tool.folder,
        });
        self.migrations.times += 1;
        Ok(view)
    }

    /// What waits for the person.
    pub fn migration_plan(&self) -> Option<&PlanView> {
        self.migrations.plan.as_ref().map(|p| &p.view)
    }

    pub fn discard_migration_plan(&mut self) {
        if self.migrations.plan.take().is_some() {
            self.migrations.times += 1;
        }
    }

    /// Run the plan `id` that the person read and allowed.
    ///
    /// # Errors
    ///
    /// Why it does not run: the folder may not run code, or another
    /// operation does.
    pub fn run_migration_plan(&mut self, id: u64) -> Result<(), String> {
        let stored = (self.migrations.plan.as_ref())
            .filter(|p| p.view.id == id)
            .ok_or("Look at what will run again.")?;
        if self.migrations.running.is_some() {
            return Err("Another operation is running.".into());
        }
        let (root, label) = (stored.root.clone(), stored.view.label.clone());
        let descriptor = Arc::clone(&stored.set.descriptor);
        let copies = stored.view.operation.changes_source();
        let cx = self.parts(Instant::now()).cx;
        if !cx.may_execute_in(&root) {
            return Err(format!(
                "{label}: this builds and starts code of the folder. Trust the folder first."
            ));
        }
        self.launch_toolchain(&descriptor)?;
        let environment = self.task_environment(Some(&descriptor));
        let supervisor = self.dependency_supervisor();
        let copy = match copies {
            true => Some(
                crate::tool_runs::private_folder(
                    &self.config_paths().cache_base(),
                    "sorite-migrations-",
                )
                .map_err(|e| format!("could not make a temporary folder: {e}"))?,
            ),
            false => None,
        };
        let Some(stored) = self.migrations.plan.take() else {
            return Ok(());
        };
        let view = stored.view.clone();
        let mut path = environment.path;
        path.extend(stored.tool.clone());
        let (cancel, step) = (CancelToken::new(), Arc::new(AtomicUsize::new(0)));
        let work = Work {
            id,
            stored,
            copy,
            path,
            homes: environment.homes,
            supervisor,
            cancel: cancel.clone(),
            step: Arc::clone(&step),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        std::thread::Builder::new()
            .name("migrations".into())
            .spawn(move || {
                let done = work.run();
                // The copy goes before anybody hears of it.
                drop(work);
                let _ = tx.send(done);
                waker();
            })
            .map_err(|e| format!("could not start: {e}"))?;
        self.migrations.running = Some(Running {
            view,
            rx,
            cancel,
            step,
            begun: Instant::now(),
        });
        self.migrations.times += 1;
        Ok(())
    }

    pub fn migration_running(&self) -> Option<Progress<'_>> {
        let running = self.migrations.running.as_ref()?;
        Some(Progress {
            view: &running.view,
            step: running.step.load(Ordering::Relaxed),
            since: running.begun.elapsed(),
        })
    }

    /// Stop the operation that runs. What a build had written stays, and no
    /// source changed.
    pub fn cancel_migration_run(&mut self) {
        if let Some(running) = &self.migrations.running {
            running.cancel.cancel();
        }
    }

    /// From [`Ide::poll`].
    pub(crate) fn migrations_tick(&mut self) {
        self.start_migration_reading();
        let Some(running) = &self.migrations.running else {
            return;
        };
        let (ended, output) = match running.rx.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => (Ended::Failed("It broke.".into()), Vec::new()),
        };
        let Some(running) = self.migrations.running.take() else {
            return;
        };
        self.migrations.last = Some(Arc::new(Ran {
            view: running.view,
            ended,
            output,
            took: running.begun.elapsed(),
        }));
        self.migrations.times += 1;
    }

    /// The operation that ended last.
    pub fn migration_ran(&self) -> Option<&Arc<Ran>> {
        self.migrations.last.as_ref()
    }

    /// Where a program with the migrations of `set` goes: to what its
    /// project builds.
    pub fn migration_bundle_path(&self, set: usize) -> Option<PathBuf> {
        let found = self.migrations.found.as_ref()?;
        let unit = &found.units[found.sets.get(set)?.unit];
        let name = format!("efbundle{}", std::env::consts::EXE_SUFFIX);
        Some(unit.folder().join("bin").join(name))
    }
}
