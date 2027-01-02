//! Schema migrations (`sorite.dotnet.efcore`, P4E-015, proposed ADR 0127):
//! the host's side. What the source says is read when a person asks, and
//! nothing runs for it ([`found`]). What the framework's own tool can do is
//! run when a person has read what will run ([`run`]).
//!
//! The host knows no framework. A provider of the language reads its files
//! and says how its tool is called ([`ide_languages::migrations`]).
//!
//! - **No database is changed here**, and there is no operation for it.
//! - **Source is changed by the person.** The tool works in a copy of the
//!   projects. What it wrote there is a proposal to review.
//! - One operation at a time. Nothing runs by itself, and nothing when the
//!   folder may not run code.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ide_languages::migrations::{MigrationProvider, Operation};

use crate::background::{Job, JobId, Outcome};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::DocumentId;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::search::SearchLimits;
use crate::{Ide, ProjectsState};
use ide_contracts::Origin;
use ide_extensions::settings::SettingData;

#[path = "migrations/found.rs"]
pub mod found;
#[path = "migrations/run.rs"]
pub mod run;

pub use found::{Found, Migration, Set, Unit};
pub use ide_languages::migrations as contract;
pub use run::{Ended, PlanView, Ran};

pub const EXTENSION: &str = "sorite.dotnet.efcore";
const COMMAND_OWNER: &str = EXTENSION;
/// The tool window.
pub const VIEW: &str = "sorite.dotnet.efcore.manager";
/// Reads the projects and shows the window.
pub const SHOW: &str = "sorite.dotnet.efcore.show";
/// Asks for the name of a new migration.
pub const ADD: &str = "sorite.dotnet.efcore.add";
const COMMANDS: [(&str, &str); 2] = [(SHOW, "Show Migrations"), (ADD, "Add Migration")];
const MAX_LISTED: usize = 200_000;

struct Reading {
    job: JobId,
    stop: Arc<AtomicBool>,
}

/// Empty while the extension is off.
#[derive(Default)]
pub(crate) struct Migrations {
    on: bool,
    /// Where a person's own tools are.
    home: Option<PathBuf>,
    /// The projects are being looked for; then they are read.
    waiting: bool,
    found: Option<Arc<Found>>,
    reading: Option<Reading>,
    failure: Option<String>,
    /// Counts what changed, for what is made of it.
    times: u64,
    plan: Option<run::Stored>,
    running: Option<run::Running>,
    last: Option<Arc<Ran>>,
    next: u64,
}

impl Migrations {
    pub(crate) fn at(home: Option<PathBuf>) -> Self {
        Self {
            home,
            ..Self::default()
        }
    }
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Migrations".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

impl Ide {
    pub fn migrations_on(&self) -> bool {
        self.migrations.on
    }

    /// Register the window and the commands while the extension is on, and
    /// stop and forget everything when it goes.
    pub(crate) fn migrations_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.migrations.on {
            return;
        }
        self.forget_migrations();
        self.migrations.on = want;
        if want {
            let all = COMMANDS.map(|(id, title)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, "View", &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Migrations command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Migrations view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, ..) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
        }
    }

    fn forget_migrations(&mut self) {
        self.cancel_migration_reading();
        self.cancel_migration_run();
        self.migrations = Migrations {
            on: self.migrations.on,
            home: self.migrations.home.take(),
            times: self.migrations.times + 1,
            next: self.migrations.next,
            ..Migrations::default()
        };
    }

    /// The providers of the languages that are here.
    fn migration_providers(
        &self,
        project: &ide_languages::provider::ProjectDescriptor,
    ) -> Vec<Arc<dyn MigrationProvider>> {
        self.language_provider(
            &project.language,
            ide_languages::provider::ProviderRole::Project,
        )
        .map(|p| p.migrations())
        .unwrap_or_default()
    }

    /// Read what the source of the open projects says about migrations.
    /// Nothing of them is run.
    ///
    /// # Errors
    ///
    /// Why it is not done.
    pub fn read_migrations(&mut self) -> Result<(), String> {
        if !self.migrations.on {
            return Err("Sorite EF Core is off.".into());
        }
        if self.roots().is_empty() {
            return Err("Open a folder first.".into());
        }
        self.cancel_migration_reading();
        self.migrations.failure = None;
        self.request_projects()
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.migrations.waiting = true;
        self.start_migration_reading();
        Ok(())
    }

    /// Read when the projects are known.
    pub(super) fn start_migration_reading(&mut self) {
        if !self.migrations.waiting {
            return;
        }
        match self.projects() {
            ProjectsState::Ready(_) => {
                self.migrations.waiting = false;
                if let Err(why) = self.read_migrations_of_projects() {
                    self.migrations.failure = Some(why);
                }
            }
            ProjectsState::Failed(why) => {
                let why = why.clone();
                self.migrations.waiting = false;
                self.migrations.failure = Some(why);
            }
            // Given up for a change meanwhile: ask again, now or at the next
            // tick.
            ProjectsState::NotRequested if !self.roots().is_empty() => {
                let _ = self.request_projects();
            }
            ProjectsState::NotRequested => self.migrations.waiting = false,
            ProjectsState::Discovering => {}
        }
    }

    fn read_migrations_of_projects(&mut self) -> Result<(), String> {
        let model = self.project_model();
        let mut projects = Vec::new();
        for project in &model.projects {
            let descriptor = &project.descriptor;
            for provider in self.migration_providers(descriptor) {
                let detector = (self.language_provider(
                    &descriptor.language,
                    ide_languages::provider::ProviderRole::Project,
                ))
                .into_iter()
                .flat_map(|p| p.framework_modules())
                .find(|m| m.spec().id == provider.framework());
                projects.push(found::Project {
                    descriptor: descriptor.clone(),
                    provider,
                    detector,
                });
            }
        }
        if projects.is_empty() {
            self.migrations.found = Some(Arc::new(Found::default()));
            self.migrations.times += 1;
            return Ok(());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let listing = self.file_listing_job(
            SearchLimits {
                max_files: MAX_LISTED,
                ..SearchLimits::default()
            },
            Arc::clone(&stop),
        )?;
        let work = found::Work {
            listing,
            projects,
            roots: (self.roots().iter())
                .map(|r| r.root().to_path_buf())
                .collect(),
            open: (self.documents.values())
                .filter(|d| d.is_dirty())
                .map(|d| (d.path.clone(), d.text.text()))
                .collect(),
            home: self.migrations.home.clone(),
            stop: Arc::clone(&stop),
        };
        let job = (self.background.submit(Job::Migrations(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::Migrations);
        self.migrations.reading = Some(Reading { job, stop });
        Ok(())
    }

    /// Stop reading; what was found stays.
    pub fn cancel_migration_reading(&mut self) {
        self.migrations.waiting = false;
        if let Some(reading) = self.migrations.reading.take() {
            reading.stop.store(true, Ordering::Relaxed);
            self.background.cancel(reading.job);
        }
    }

    pub(super) fn finish_migration_reading(&mut self, outcome: Outcome) {
        let Outcome::Migrations(done) = outcome else {
            return;
        };
        let state = &mut self.migrations;
        let ours = |r: &mut Reading| Arc::ptr_eq(&r.stop, &done.stop);
        if state.reading.take_if(ours).is_none() {
            return;
        }
        match done.found {
            Ok(found) => {
                state.found = Some(Arc::new(found));
                state.times += 1;
                // It was made for what was there before.
                state.plan = None;
                let waits = |r: &mut Arc<Ran>| matches!(r.ended, Ended::Proposed(_));
                state.last.take_if(waits);
            }
            Err(why) => state.failure = Some(why),
        }
    }

    /// What was read is of other folders: forget it.
    pub(crate) fn recheck_migrations(&mut self) {
        let Some(found) = &self.migrations.found else {
            return;
        };
        let now = self.roots().iter().map(|r| r.root());
        if !now.eq(found.roots.iter().map(PathBuf::as_path)) {
            self.forget_migrations();
        }
    }

    /// What was read last, with a number that changes with it.
    pub fn migrations(&self) -> Option<(&Arc<Found>, u64)> {
        let found = self.migrations.found.as_ref()?;
        Some((found, self.migrations.times))
    }

    pub fn reading_migrations(&self) -> bool {
        self.migrations.reading.is_some() || self.migrations.waiting
    }

    /// Why nothing was read.
    pub fn migrations_failure(&self) -> Option<&str> {
        self.migrations.failure.as_deref()
    }

    /// A new, unsaved document with statements of a database.
    pub fn migration_script_document(&mut self, text: &str) -> DocumentId {
        self.new_untitled_as(text, "sql")
    }

    fn migration_environment(&self) -> Option<String> {
        match self
            .extension_setting(EXTENSION, "environment", None)?
            .value
        {
            SettingData::Text(name) if !name.trim().is_empty() => Some(name.trim().to_owned()),
            _ => None,
        }
    }
}

/// An operation in words, for lists and titles.
pub fn label(operation: &Operation) -> String {
    match operation {
        Operation::Add { name } => format!("Add migration {name}"),
        Operation::Remove => "Remove the last migration".into(),
        Operation::Pending => "Compare the model with the last migration".into(),
        Operation::Script {
            from,
            to,
            any_state,
        } => {
            let mut out = String::from("SQL");
            if let Some(from) = from {
                out.push_str(&format!(" from {from}"));
            }
            if let Some(to) = to {
                out.push_str(&format!(" to {to}"));
            }
            if from.is_none() && to.is_none() {
                out.push_str(" of all migrations");
            }
            if *any_state {
                out.push_str(", for a database in any state");
            }
            out
        }
        Operation::Bundle { .. } => "Build a program with the migrations".into(),
        Operation::Describe => "Ask the context what it connects to".into(),
    }
}

/// `path` under one of `roots`, and which.
fn root_of<'a>(roots: &'a [PathBuf], path: &Path) -> Option<&'a PathBuf> {
    (roots.iter().filter(|r| path.starts_with(r))).max_by_key(|r| r.as_os_str().len())
}
