//! New projects from templates (Phase 3 035).
//!
//! Template providers are admitted through the project template contract
//! (`sorite.project.templates`, ADR 0051); each ecosystem crate registers
//! its own, and a generic "Empty project" is always there. Creating a
//! project is the person's own act, from the welcome page or the File
//! menu:
//!
//! - the person picks the parent folder and the name; the new folder must
//!   not exist yet, so nothing is ever overwritten or merged;
//! - the provider only describes files; the scaffold is checked (relative
//!   paths that stay inside, bounded counts and sizes) before anything is
//!   written;
//! - files go into a hidden temporary folder beside the target, which is
//!   renamed into place at the end, so a failure leaves nothing half made;
//! - nothing runs: no build tool, package manager or script. The new
//!   folder opens untrusted like any other.
//!
//! **Tool-based templates** (`cargo new`, `dotnet new`; owner decision at
//! the 035 checkpoint) run the ecosystem's own generator, only with the
//! person's explicit consent to a preview of the exact command, working
//! folder and destination ([`Ide::preview_project_generator`], then
//! [`Ide::run_project_generator`] with that preview). The provider gives a
//! data-only plan (a bare program, structured arguments, variables that
//! keep the tool offline); the core resolves the program on the PATH,
//! runs it supervised (bounded output, a deadline, cancellation) in a
//! hidden staging folder beside the destination, checks what it made
//! (a real folder, bounded, no symbolic links), and renames it into place
//! only if the destination still does not exist. Failure, cancellation or
//! a refused result leave nothing behind. Nothing is opened, trusted or
//! started: the new folder opens untrusted like any other. The flags stop
//! downloads, restores and update checks; this is not a sandbox, and the
//! person's own tool configuration applies (the preview says so).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ide_languages::blueprints::{Answers, Blueprint};
use ide_languages::project_templates::{
    ListedTemplate, Refusal, Registration, Registry, TemplateKind,
};

use crate::Ide;
use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};

/// The subsystem: the admitted template providers.
pub(crate) struct ProjectTemplatesState {
    pub(crate) registry: Registry,
    runs: VecDeque<GeneratorRun>,
    pending: Vec<(GeneratorRunId, Arc<Mutex<Option<Finished>>>)>,
    cancels: Vec<(GeneratorRunId, ide_languages::provider::CancelToken)>,
    next_run: u64,
    pub(crate) supervisor: ide_process::Supervisor,
}

/// Generator runs kept for the person to see (oldest finished go first).
const MAX_GENERATOR_RUNS: usize = 8;
/// A generator that runs longer is stopped.
const GENERATOR_DEADLINE: Duration = Duration::from_secs(120);
/// Standard output kept from a generator.
const GENERATOR_OUTPUT: usize = 16 * 1024;
/// Entries a generated project may have.
const MAX_GENERATED_ENTRIES: usize = 2_000;
/// Bytes a generated project may hold.
const MAX_GENERATED_BYTES: u64 = 64 * 1024 * 1024;

/// One generator run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GeneratorRunId(pub u64);

/// What a tool-based template will run, shown before it runs. The
/// person's consent is this preview, handed back unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratorPreview {
    /// `provider#template`.
    pub template: String,
    pub name: String,
    /// The program, resolved on the PATH.
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Variables set for the tool (on top of the launch environment,
    /// without secrets).
    pub env: Vec<(String, String)>,
    /// The hidden staging folder the tool runs in.
    pub working_folder: PathBuf,
    /// Where the project ends up; it must not exist.
    pub destination: PathBuf,
    /// What the tool does and does not do, from the provider.
    pub disclosure: Vec<String>,
    /// The file to show first, inside the destination.
    pub open: Option<PathBuf>,
}

/// Where a generator run is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeneratorState {
    Running,
    Created(CreatedProject),
    Failed(String),
    Cancelled,
}

/// A generator run, for the "New project" view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratorRun {
    pub id: GeneratorRunId,
    pub preview: GeneratorPreview,
    pub state: GeneratorState,
    /// The end of what the tool printed (bounded; error output redacted).
    pub output: String,
}

impl ProjectTemplatesState {
    pub(crate) fn new() -> Self {
        let mut registry = Registry::default();
        for registration in ide_languages::provider::bundled_template_providers() {
            registry.register(registration);
        }
        Self {
            registry,
            runs: VecDeque::new(),
            pending: Vec::new(),
            cancels: Vec::new(),
            next_run: 1,
            supervisor: ide_process::Supervisor::new(),
        }
    }
}

impl Subsystem for ProjectTemplatesState {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        let mut changed = false;
        self.pending.retain(|(id, slot)| {
            let Some(finished) = slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
            else {
                return true;
            };
            if let Some(run) = self.runs.iter_mut().find(|r| r.id == *id) {
                run.state = finished.state;
                run.output = finished.output;
            }
            changed = true;
            false
        });
        if changed {
            let pending: Vec<GeneratorRunId> = self.pending.iter().map(|(id, _)| *id).collect();
            self.cancels.retain(|(id, _)| pending.contains(id));
            cx.mark(Invalidation::ProjectGenerators);
        }
    }
}

/// A project that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedProject {
    /// The new folder.
    pub path: PathBuf,
    /// The file the template shows first.
    pub open: Option<PathBuf>,
}

/// Removes a temporary folder unless it was renamed into place.
struct Staging(Option<PathBuf>);

impl Drop for Staging {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl Ide {
    /// Every template, for the "New project" list.
    pub fn project_templates(&self) -> Vec<ListedTemplate> {
        self.scaffolds.registry.templates()
    }

    /// Template providers that were not admitted, and why.
    pub fn project_template_refusals(&self) -> &[Refusal] {
        self.scaffolds.registry.refused()
    }

    /// Admit a template provider (an extension's, or a test's).
    pub fn register_project_template_provider(&mut self, registration: Registration) -> bool {
        let added = self.scaffolds.registry.register(registration);
        if added {
            self.mark(Invalidation::Registry {
                registry: crate::contracts::RegistryKind::Providers,
            });
        }
        added
    }

    /// The questions of project template `id`, when it has any.
    pub fn project_blueprint(&self, id: &str) -> Option<Arc<Blueprint>> {
        self.scaffolds.registry.project_blueprint(id)
    }

    /// Make a new project `name` in `parent` from template `template`
    /// (`provider#template`). The folder `parent/name` must not exist.
    /// Nothing runs; open the result with [`Ide::open_workspace`].
    pub fn create_project(
        &mut self,
        template: &str,
        name: &str,
        parent: &Path,
    ) -> Result<CreatedProject, String> {
        self.create_project_with(template, name, parent, &Answers::new())
    }

    /// As [`Ide::create_project`], with answers to the template's questions.
    pub fn create_project_with(
        &mut self,
        template: &str,
        name: &str,
        parent: &Path,
        answers: &Answers,
    ) -> Result<CreatedProject, String> {
        let registry = &self.scaffolds.registry;
        let scaffold = registry.scaffold_with(template, name, answers)?;
        if !parent.is_absolute() {
            return Err("choose a folder to put the project in".into());
        }
        let parent = crate::workspace::canonicalize(parent)
            .map_err(|e| format!("{}: {e}", parent.display()))?;
        if !parent.is_dir() {
            return Err(format!("{} is not a folder", parent.display()));
        }
        let target = parent.join(name);
        match std::fs::symlink_metadata(&target) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Ok(_) => {
                return Err(format!(
                    "{} already exists; choose another name",
                    target.display()
                ));
            }
            Err(e) => return Err(format!("{}: {e}", target.display())),
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let staging_dir = parent.join(format!(".{name}.sorite-new-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&staging_dir)
            .map_err(|e| format!("could not create the project in {}: {e}", parent.display()))?;
        let mut staging = Staging(Some(staging_dir.clone()));
        for file in &scaffold.files {
            let path = file
                .path
                .split('/')
                .fold(staging_dir.clone(), |p, part| p.join(part));
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)
                    .map_err(|e| format!("could not create {}: {e}", file.path))?;
            }
            use std::io::Write;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .and_then(|mut f| f.write_all(file.text.as_bytes()))
                .map_err(|e| format!("could not write {}: {e}", file.path))?;
        }
        // Another program may have made the folder meanwhile: a rename
        // onto an existing folder fails (or would replace an empty one on
        // Unix), so look once more just before.
        if std::fs::symlink_metadata(&target).is_ok() {
            return Err(format!(
                "{} appeared meanwhile; choose another name",
                target.display()
            ));
        }
        std::fs::rename(&staging_dir, &target)
            .map_err(|e| format!("could not create {}: {e}", target.display()))?;
        staging.0 = None;
        log::info!("created project {} from {template}", target.display());
        Ok(CreatedProject {
            open: scaffold
                .open
                .as_ref()
                .map(|o| o.split('/').fold(target.clone(), |p, part| p.join(part))),
            path: target,
        })
    }
}

/// What a generator thread hands back: the end state and the output.
struct Finished {
    state: GeneratorState,
    output: String,
}

impl Ide {
    /// What tool template `template` would run to make `parent/name`:
    /// shown to the person, who consents by passing it back to
    /// [`Ide::run_project_generator`]. Nothing runs.
    pub fn preview_project_generator(
        &self,
        template: &str,
        name: &str,
        parent: &Path,
    ) -> Result<GeneratorPreview, String> {
        if self.scaffolds.registry.kind(template)? != TemplateKind::Tool {
            return Err("this template makes files only; nothing runs".into());
        }
        let plan = self.scaffolds.registry.generator(template, name)?;
        let parent = checked_parent(parent)?;
        let destination = parent.join(name);
        free(&destination)?;
        let environment = self.task_environment(None);
        let path_var = std::env::join_paths(&environment.path).ok();
        let program = crate::tool_runs::on_service_path(&plan.program, path_var.as_deref())
            .ok_or_else(|| format!("`{}` was not found on the PATH", plan.program))?;
        let working_folder = parent.join(format!(".{name}.sorite-new-{}", std::process::id()));
        Ok(GeneratorPreview {
            template: template.to_owned(),
            name: name.to_owned(),
            program,
            args: plan.args,
            env: plan.env,
            open: plan.open.as_ref().map(|o| {
                o.split('/')
                    .fold(destination.clone(), |p, part| p.join(part))
            }),
            working_folder,
            destination,
            disclosure: plan.disclosure,
        })
    }

    /// Run a tool template's generator, with the person's consent: the
    /// preview they were shown, unchanged. It is worked out again and must
    /// match, so nothing the person did not see runs. The result arrives
    /// through [`Ide::project_generator_runs`] and
    /// `Invalidation::ProjectGenerators`.
    pub fn run_project_generator(
        &mut self,
        consented: &GeneratorPreview,
    ) -> Result<GeneratorRunId, String> {
        let parent = consented
            .destination
            .parent()
            .ok_or("the destination has no parent folder")?;
        let preview =
            self.preview_project_generator(&consented.template, &consented.name, parent)?;
        if preview != *consented {
            return Err(
                "the command changed since it was shown; review it again before running".into(),
            );
        }
        if self.scaffolds.runs.iter().any(|r| {
            r.state == GeneratorState::Running && r.preview.destination == preview.destination
        }) {
            return Err("that project is already being made".into());
        }
        let busy = self
            .scaffolds
            .runs
            .iter()
            .filter(|r| r.state == GeneratorState::Running)
            .count();
        if busy >= MAX_GENERATOR_RUNS {
            return Err("too many projects are being made; wait for one to finish".into());
        }
        // The staging folder is new and owned by this run.
        std::fs::create_dir(&preview.working_folder).map_err(|e| {
            format!(
                "could not prepare {}: {e}",
                preview.working_folder.display()
            )
        })?;
        let state = &mut self.scaffolds;
        let id = GeneratorRunId(state.next_run);
        state.next_run += 1;
        let slot = Arc::new(Mutex::new(None));
        let cancel = ide_languages::provider::CancelToken::new();
        let environment = self.task_environment(None);
        let job = Job {
            preview: preview.clone(),
            path: environment.path,
            supervisor: self.scaffolds.supervisor.clone(),
            cancel: cancel.clone(),
            slot: Arc::clone(&slot),
            waker: Arc::clone(&self.waker),
            operation: id.0,
        };
        let state = &mut self.scaffolds;
        state.runs.push_back(GeneratorRun {
            id,
            preview,
            state: GeneratorState::Running,
            output: String::new(),
        });
        while state.runs.len() > MAX_GENERATOR_RUNS {
            match state
                .runs
                .iter()
                .position(|r| r.state != GeneratorState::Running)
            {
                Some(i) => {
                    state.runs.remove(i);
                }
                None => break,
            }
        }
        state.pending.push((id, slot));
        state.cancels.push((id, cancel));
        let spawned = std::thread::Builder::new()
            .name("project-generator".into())
            .spawn(move || job.run());
        if let Err(e) = spawned {
            let state = &mut self.scaffolds;
            state.pending.retain(|(p, _)| *p != id);
            state.cancels.retain(|(p, _)| *p != id);
            if let Some(run) = state.runs.iter_mut().find(|r| r.id == id) {
                let _ = std::fs::remove_dir_all(&run.preview.working_folder);
                run.state = GeneratorState::Failed(format!("could not start: {e}"));
            }
        }
        log::info!(
            "project generator {id:?} started for {}",
            consented.template
        );
        self.mark(Invalidation::ProjectGenerators);
        Ok(id)
    }

    /// Generator runs, oldest first.
    pub fn project_generator_runs(&self) -> Vec<GeneratorRun> {
        self.scaffolds.runs.iter().cloned().collect()
    }

    /// Stop a running generator; its staging folder is removed.
    pub fn cancel_project_generator(&mut self, id: GeneratorRunId) {
        if let Some((_, cancel)) = self.scaffolds.cancels.iter().find(|(r, _)| *r == id) {
            cancel.cancel();
        }
    }
}

fn checked_parent(parent: &Path) -> Result<PathBuf, String> {
    if !parent.is_absolute() {
        return Err("choose a folder to put the project in".into());
    }
    let parent =
        crate::workspace::canonicalize(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    if !parent.is_dir() {
        return Err(format!("{} is not a folder", parent.display()));
    }
    Ok(parent)
}

fn free(target: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(format!(
            "{} already exists; choose another name",
            target.display()
        )),
        Err(e) => Err(format!("{}: {e}", target.display())),
    }
}

/// A generator run on its own thread.
struct Job {
    preview: GeneratorPreview,
    path: Vec<PathBuf>,
    supervisor: ide_process::Supervisor,
    cancel: ide_languages::provider::CancelToken,
    slot: Arc<Mutex<Option<Finished>>>,
    waker: Arc<dyn Fn() + Send + Sync>,
    operation: u64,
}

impl Job {
    fn run(self) {
        let staging = Staging(Some(self.preview.working_folder.clone()));
        let finished = self.generate();
        drop(staging);
        log::info!(
            "project generator {} ended: {:?}",
            self.operation,
            match &finished.state {
                GeneratorState::Created(_) => "created",
                GeneratorState::Failed(_) => "failed",
                GeneratorState::Cancelled => "cancelled",
                GeneratorState::Running => "running",
            }
        );
        *self
            .slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(finished);
        (self.waker)();
    }

    fn generate(&self) -> Finished {
        let p = &self.preview;
        let invocation = ide_languages::provider::Invocation {
            program: p.program.clone(),
            args: p.args.clone(),
            cwd: PathBuf::new(),
            env: p.env.iter().cloned().collect(),
        };
        let parent = p.destination.parent().unwrap_or(Path::new("/"));
        let run = crate::tool_runs::ToolRun {
            invocation: &invocation,
            root: parent,
            cwd_base: &p.working_folder,
            path: &self.path,
            homes: &[],
            supervisor: &self.supervisor,
            cancel: &self.cancel,
            owner: format!("template:{}", p.template),
            operation: self.operation,
            holder: ide_process::Holder::Person,
            deadline: GENERATOR_DEADLINE,
            limit: GENERATOR_OUTPUT,
            stderr_lines: 40,
        };
        let failed = |reason: String| Finished {
            state: GeneratorState::Failed(reason),
            output: String::new(),
        };
        let report = match crate::tool_runs::run_tool(&run) {
            Ok(report) => report,
            Err(crate::tool_runs::ToolError::Cancelled) => {
                return Finished {
                    state: GeneratorState::Cancelled,
                    output: String::new(),
                };
            }
            Err(
                crate::tool_runs::ToolError::Refused(e)
                | crate::tool_runs::ToolError::Missing(e)
                | crate::tool_runs::ToolError::Failed(e),
            ) => return failed(e),
        };
        let output = {
            let mut text = String::from_utf8_lossy(&report.stdout).into_owned();
            for line in &report.stderr_tail {
                text.push_str(line);
                text.push('\n');
            }
            text
        };
        if !report.success {
            let last = report
                .stderr_tail
                .iter()
                .rev()
                .map(|l| l.trim())
                .find(|l| !l.is_empty())
                .unwrap_or("no message");
            return Finished {
                output,
                ..failed(format!(
                    "{} ended with {}: {last}",
                    p.program.file_name().map_or_else(
                        || p.program.display().to_string(),
                        |n| n.to_string_lossy().into_owned()
                    ),
                    report.status
                ))
            };
        }
        if self.cancel.is_cancelled() {
            return Finished {
                state: GeneratorState::Cancelled,
                output: String::new(),
            };
        }
        let made = p.working_folder.join(&p.name);
        if let Err(e) = check_generated(&made) {
            return failed(e);
        }
        if let Err(e) = free(&p.destination) {
            return failed(format!("{e} (it appeared meanwhile)"));
        }
        if let Err(e) = std::fs::rename(&made, &p.destination) {
            return failed(format!("could not create {}: {e}", p.destination.display()));
        }
        Finished {
            state: GeneratorState::Created(CreatedProject {
                path: p.destination.clone(),
                open: p.open.clone().filter(|o| o.is_file()),
            }),
            output,
        }
    }
}

/// What a generator made: a real folder, bounded, without symbolic links.
fn check_generated(made: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(made)
        .map_err(|_| "the tool did not make the project folder".to_owned())?;
    if !meta.is_dir() {
        return Err("the tool did not make a project folder".into());
    }
    let mut entries = 0usize;
    let mut bytes = 0u64;
    let mut stack = vec![made.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let listing = std::fs::read_dir(&dir)
            .map_err(|e| format!("could not read {}: {e}", dir.display()))?;
        for entry in listing {
            let entry = entry.map_err(|e| e.to_string())?;
            entries += 1;
            if entries > MAX_GENERATED_ENTRIES {
                return Err(format!(
                    "the tool made more than {MAX_GENERATED_ENTRIES} files; nothing was kept"
                ));
            }
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_symlink() {
                return Err(format!(
                    "the tool made a symbolic link ({}); nothing was kept",
                    entry.path().display()
                ));
            } else if kind.is_dir() {
                stack.push(entry.path());
            } else {
                bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
                if bytes > MAX_GENERATED_BYTES {
                    return Err("the tool made more than 64 MiB; nothing was kept".into());
                }
            }
        }
    }
    Ok(())
}
