//! Installing and removing local extension packages (P4-035, ADR 0113).
//!
//! Installing takes two steps by the person: opening a package checks it
//! and says what it holds ([`PackageReview`]); only then can it be
//! installed, and only the bytes that were checked. Replacing or removing
//! an installation runs the disable contract first (ADR 0072) and waits
//! until its work has ended; its files are touched only then. No restart
//! is needed and no other extension stops.
//!
//! Reading, writing and moving files happens on a worker. One package is
//! handled at a time. Nothing here is a command or a tool an agent can
//! call: a frontend shows the native prompt and calls these for the person.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ide_extensions::package::{self, Folders, Kept, Package};
use ide_extensions::{ExtensionSource, PackageOrigin, PermissionRequest, view::contributed};

use super::extension_disable::{DisableChoice, DisableError, DisablePlan};
use super::{Ide, PendingJob};
use crate::background::{Job, Outcome};
use crate::invalidations::Invalidation;

/// What a checked package holds and would do, for the person to decide on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageReview {
    /// The package file.
    pub path: PathBuf,
    pub id: String,
    pub name: String,
    pub version: String,
    /// As the manifest claims it; nothing verifies it.
    pub publisher: String,
    pub description: String,
    pub license: Option<String>,
    pub digest: String,
    pub files: usize,
    pub bytes: u64,
    /// `(kind, names)` for each kind it contributes.
    pub contributions: Vec<(&'static str, Vec<String>)>,
    /// What it will ask for, workspace by workspace, once installed.
    pub permissions: Vec<PermissionRequest>,
    /// Programs on this computer it would start, by tool name.
    pub programs: Vec<String>,
    /// It has code of its own (EM-017).
    pub has_code: bool,
    /// Extensions it needs that are not enabled now, with the versions.
    pub missing: Vec<String>,
    /// Problems accepted in its manifest.
    pub notes: Vec<String>,
    /// The installation it would replace.
    pub replaces: Option<Replaced>,
    /// Off after installing, because the person's settings say so.
    pub stays_off: bool,
    /// Why it cannot be installed.
    pub refused: Option<String>,
}

/// The installation a package would replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replaced {
    pub version: String,
    pub location: PathBuf,
    /// The same package, unchanged: its permissions are kept. Otherwise
    /// the package is a new installation and asks again.
    pub same: bool,
    /// Older than what is installed.
    pub downgrade: bool,
}

/// Where the package being handled is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PackageState {
    #[default]
    Idle,
    /// Reading the package.
    Checking(PathBuf),
    /// Checked: waiting for the person.
    Review(Box<PackageReview>),
    /// Waiting for the work of this extension to end.
    Stopping(String),
    /// Writing or removing its files.
    Working(String),
    /// What was done, or what went wrong.
    Done(String),
    Failed(String),
}

impl PackageState {
    /// Something is being read, stopped or written.
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking(_) | Self::Stopping(_) | Self::Working(_)
        )
    }
}

/// A change waiting for its extension to stop, then for its files.
#[derive(Debug, Clone)]
enum Change {
    Install {
        review: Box<PackageReview>,
    },
    Remove {
        id: String,
        name: String,
        location: PathBuf,
    },
}

#[derive(Debug, Default)]
pub(crate) struct ExtensionPackages {
    state: PackageState,
    /// `Stopping` or `Working`: the change, and whether the extension it
    /// stopped was on (turned on again if the change fails).
    change: Option<(Change, bool)>,
}

/// Work on package files, run on a worker.
#[derive(Debug)]
pub(crate) enum PackageJob {
    Check(PathBuf),
    Install {
        path: PathBuf,
        digest: String,
        replace: Option<PathBuf>,
        folders: Folders,
    },
    Remove {
        location: PathBuf,
        folders: Folders,
    },
}

#[derive(Debug)]
pub(crate) enum PackageOutcome {
    /// The package, and what is wrong with its icon packs.
    Checked(Box<Result<(Package, Vec<String>), String>>),
    Installed(Box<Result<package::Installed, String>>),
    Removed(Result<Kept, String>),
}

impl PackageJob {
    pub(crate) fn run(self) -> PackageOutcome {
        match self {
            Self::Check(path) => {
                let checked = package::load(&path)
                    .map(|(package, files)| {
                        let problems = crate::icon_packs::check(&package.manifest, &files);
                        (package, problems)
                    })
                    .map_err(|e| e.to_string());
                PackageOutcome::Checked(Box::new(checked))
            }
            Self::Install {
                path,
                digest,
                replace,
                folders,
            } => PackageOutcome::Installed(Box::new(
                package::install(&path, &digest, replace.as_deref(), &folders)
                    .map_err(|e| e.to_string()),
            )),
            Self::Remove { location, folders } => PackageOutcome::Removed(
                package::remove(&location, &folders).map_err(|e| e.to_string()),
            ),
        }
    }
}

/// `sorite --check-extension` and `--pack-extension`: what an author runs
/// on an extension's folder or package. The report, and whether it passed.
pub fn check_report(path: &Path) -> (String, bool) {
    check_report_with(path, &|_| Vec::new())
}

/// [`check_report`], with what else a frontend has to say about the
/// manifest (which colours of a theme it would replace): warnings, which
/// never make the check fail.
pub fn check_report_with(
    path: &Path,
    notes: &dyn Fn(&ide_extensions::Manifest) -> Vec<String>,
) -> (String, bool) {
    let manifest = path.join(ide_extensions::MANIFEST_FILE);
    let mut out = String::new();
    let mut failed = false;
    let checked = if path.is_dir() {
        // Every problem with its place, then what packing would refuse.
        if let Ok(text) = std::fs::read_to_string(&manifest) {
            for d in ide_extensions::validate(&text) {
                let error = d.severity == ide_extensions::Severity::Error;
                failed |= error;
                out.push_str(&format!(
                    "{}:{}:{}: {}: {}{}\n",
                    manifest.display(),
                    d.line,
                    d.column,
                    if error { "error" } else { "warning" },
                    if d.path.is_empty() {
                        String::new()
                    } else {
                        format!("{}: ", d.path)
                    },
                    d.message
                ));
            }
        }
        package::load_folder(path)
    } else {
        package::load(path)
    };
    match checked {
        Ok((package, files)) => {
            out.push_str(&describe(&package));
            for note in notes(&package.manifest) {
                out.push_str(&format!("warning: {note}\n"));
            }
            for problem in crate::icon_packs::check(&package.manifest, &files) {
                out.push_str(&format!("error: {problem}\n"));
                failed = true;
            }
            let surfaces = crate::extension_surfaces::check(&package.manifest);
            let data = crate::extension_data::check(&package.manifest, &files);
            for problem in surfaces.into_iter().chain(data) {
                out.push_str(&format!("error: {problem}\n"));
                failed = true;
            }
            if let Err(reason) = usable(&package) {
                out.push_str(&format!("error: {reason}\n"));
                failed = true;
            }
        }
        // Its problems are listed already.
        Err(package::PackageError::Manifest(_)) if failed => {}
        Err(err) => {
            out.push_str(&format!("error: {err}\n"));
            failed = true;
        }
    }
    (out, !failed)
}

/// Check `folder`, then pack it into `into`.
pub fn pack_report(folder: &Path, into: &Path) -> (String, bool) {
    pack_report_with(folder, into, &|_| Vec::new())
}

/// [`pack_report`] with the notes of [`check_report_with`].
pub fn pack_report_with(
    folder: &Path,
    into: &Path,
    notes: &dyn Fn(&ide_extensions::Manifest) -> Vec<String>,
) -> (String, bool) {
    let (mut out, passed) = check_report_with(folder, notes);
    if !passed {
        return (out, false);
    }
    match package::build(folder, into) {
        Ok((path, package)) => {
            out.push_str(&format!("Packed {}\n{}\n", path.display(), package.digest));
            (out, true)
        }
        Err(err) => {
            out.push_str(&format!("error: {err}\n"));
            (out, false)
        }
    }
}

fn describe(package: &Package) -> String {
    let m = &package.manifest;
    let mut out = format!(
        "{} {} ({}), {} files, {} bytes\n",
        m.id, m.version, m.name, package.files, package.bytes
    );
    for (kind, names) in contributed(m) {
        out.push_str(&format!("  {kind}: {}\n", names.join(", ")));
    }
    for p in &m.permissions {
        out.push_str(&format!("  asks for {} ({})\n", p.permission, p.reason));
    }
    out
}

/// Why this build could not use the package at all.
fn usable(package: &Package) -> Result<(), String> {
    let m = &package.manifest;
    if m.id.split('.').next() == Some(ide_extensions::BUILT_IN_PUBLISHER) {
        return Err(format!(
            "`{}.*` ids belong to Sorite's own extensions",
            ide_extensions::BUILT_IN_PUBLISHER
        ));
    }
    m.is_compatible()
}

/// The folders packages are installed to, below the configuration.
pub(crate) fn folders(paths: &crate::config::ConfigPaths) -> Folders {
    Folders {
        extensions: paths.extensions(),
        work: paths.extension_work(),
        removed: paths.removed_extensions(),
    }
}

impl Ide {
    /// Where the package being handled is.
    pub fn extension_package(&self) -> &PackageState {
        &self.extension_packages.state
    }

    /// Check the package at `path`; [`PackageState::Review`] follows.
    pub fn check_extension_package(&mut self, path: &Path) -> Result<(), String> {
        self.package_idle()?;
        self.submit_package(PackageJob::Check(path.to_owned()))?;
        self.set_package_state(PackageState::Checking(path.to_owned()));
        Ok(())
    }

    /// Forget a review or a message. Work that started goes on.
    pub fn dismiss_extension_package(&mut self) {
        if !self.extension_packages.state.is_busy() {
            self.set_package_state(PackageState::Idle);
        }
    }

    /// What replacing the reviewed package's installation would stop.
    pub fn extension_package_plan(&self) -> Option<DisablePlan> {
        let PackageState::Review(review) = &self.extension_packages.state else {
            return None;
        };
        review
            .replaces
            .as_ref()
            .and_then(|_| self.extension_disable_plan(&review.id).ok())
    }

    /// Install the reviewed package. When it replaces an installation with
    /// running work or dependents, `choice` must allow stopping them.
    /// Dependents are not turned off: they come back with the new version
    /// if it still suits them.
    pub fn install_extension_package(&mut self, choice: DisableChoice) -> Result<(), DisableError> {
        let PackageState::Review(review) = self.extension_packages.state.clone() else {
            return Err(DisableError::Refused("no package is open".into()));
        };
        // The review may be old: decide on what is installed now.
        let review = Box::new(PackageReview {
            replaces: None,
            ..*review
        });
        let review = self.reconsider(review);
        if let Some(reason) = &review.refused {
            let reason = reason.clone();
            self.set_package_state(PackageState::Review(review));
            return Err(DisableError::Refused(reason));
        }
        let id = review.id.clone();
        let stop = review.replaces.is_some();
        self.start_change(&id, stop, Change::Install { review }, choice)
    }

    /// What removing `id` would stop and leave without a requirement, or
    /// why it cannot be removed.
    pub fn extension_removal_plan(&self, id: &str) -> Result<DisablePlan, String> {
        self.removable(id)?;
        self.extension_disable_plan(id)
    }

    /// Remove the installation of `id`: stop it (`choice` as for
    /// [`Ide::disable_extension`]; dependents stay installed and wait for
    /// it), take its files out, and forget its permissions. Its settings
    /// are kept.
    pub fn remove_extension(
        &mut self,
        id: &str,
        choice: DisableChoice,
    ) -> Result<(), DisableError> {
        self.package_idle().map_err(DisableError::Refused)?;
        let location = self.removable(id).map_err(DisableError::Refused)?;
        let name = self
            .extensions
            .get(id)
            .and_then(|r| r.manifest.as_ref())
            .map_or_else(|| id.to_owned(), |m| m.name.clone());
        let change = Change::Remove {
            id: id.to_owned(),
            name,
            location,
        };
        self.start_change(id, true, change, choice)
    }

    fn removable(&self, id: &str) -> Result<PathBuf, String> {
        let mut found: Vec<&PathBuf> = Vec::new();
        let mut any = false;
        for record in self.extensions.records().iter().filter(|r| r.id == id) {
            any = true;
            if let ExtensionSource::User(path) = &record.source {
                found.push(path);
            }
        }
        match found.as_slice() {
            // A folder that clashes with a bundled extension is the one
            // removed.
            [one] => Ok((*one).clone()),
            [] if any => Err(format!(
                "`{id}` is part of Sorite; disable it instead of removing it"
            )),
            [] => Err(format!("extension `{id}` is not installed")),
            several => Err(format!(
                "`{id}` is installed more than once ({}); remove one of the folders",
                several
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    fn package_idle(&self) -> Result<(), String> {
        if self.extension_packages.state.is_busy() {
            Err("another extension is being installed or removed".into())
        } else {
            Ok(())
        }
    }

    fn set_package_state(&mut self, state: PackageState) {
        if self.extension_packages.state != state {
            self.extension_packages.state = state;
            self.mark(Invalidation::Extensions);
        }
    }

    fn submit_package(&mut self, job: PackageJob) -> Result<(), String> {
        let id = self
            .background
            .submit(Job::ExtensionPackage(job))
            .map_err(|_| "Sorite is busy with other files; try again".to_owned())?;
        self.jobs.insert(id, PendingJob::ExtensionPackage);
        Ok(())
    }

    /// Fill in what depends on the extensions installed now.
    fn reconsider(&self, mut review: Box<PackageReview>) -> Box<PackageReview> {
        let records = self.extensions.records();
        let installed: Vec<(&PathBuf, &ide_extensions::ExtensionRecord)> = records
            .iter()
            .filter(|r| r.id == review.id)
            .filter_map(|r| match &r.source {
                ExtensionSource::User(path) => Some((path, r)),
                ExtensionSource::Bundled => None,
            })
            .collect();
        review.stays_off = !self.preferred_enablement(&review.id).0;
        match installed.as_slice() {
            [] => {
                let folders = records
                    .iter()
                    .filter(|r| matches!(r.source, ExtensionSource::User(_)))
                    .count();
                if folders >= ide_extensions::MAX_DISCOVERED {
                    review.refused.get_or_insert(format!(
                        "at most {} extensions can be installed",
                        ide_extensions::MAX_DISCOVERED
                    ));
                }
            }
            [(location, record)] => {
                let version = record
                    .manifest
                    .as_ref()
                    .map_or_else(String::new, |m| m.version.clone());
                review.replaces = Some(Replaced {
                    downgrade: package::is_older(&review.version, &version),
                    same: self.same_package(location, &review.digest),
                    location: (*location).clone(),
                    version,
                });
            }
            _ => {
                review.refused.get_or_insert(format!(
                    "`{}` is installed more than once; remove one of the folders first",
                    review.id
                ));
            }
        }
        review
    }

    /// The installation at `location` came from exactly this package and
    /// its manifest is still the package's.
    fn same_package(&self, location: &Path, digest: &str) -> bool {
        self.extensions
            .installations()
            .at(location)
            .is_some_and(|r| {
                r.package
                    .as_ref()
                    .is_some_and(|p| p.digest == digest && p.manifest == r.digest)
            })
    }

    fn review_of(&self, path: PathBuf, package: &Package) -> Box<PackageReview> {
        let m = &package.manifest;
        let missing = m
            .requires
            .iter()
            .filter(|d| {
                !self.extensions.records().iter().any(|r| {
                    r.id == d.id
                        && r.is_enabled()
                        && r.manifest
                            .as_ref()
                            .is_some_and(|m| d.accepts(&m.parsed_version()))
                })
            })
            .map(|d| match &d.version {
                Some(version) => format!("{} {version}", d.id),
                None => d.id.clone(),
            })
            .collect();
        let programs: BTreeSet<String> = m
            .contributes
            .adapters
            .iter()
            .map(|a| a.tool.clone())
            .collect();
        self.reconsider(Box::new(PackageReview {
            path,
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            publisher: m.publisher.clone(),
            description: m.description.clone(),
            license: m.metadata.license.clone(),
            digest: package.digest.clone(),
            files: package.files,
            bytes: package.bytes,
            contributions: contributed(m),
            permissions: m.permissions.clone(),
            programs: programs.into_iter().collect(),
            has_code: m.code.is_some(),
            missing,
            notes: package.notes.clone(),
            replaces: None,
            stays_off: false,
            refused: usable(package).err(),
        }))
    }

    /// Stop what is installed as `id` if there is anything (`stop`), then
    /// go on with `change`.
    fn start_change(
        &mut self,
        id: &str,
        stop: bool,
        change: Change,
        choice: DisableChoice,
    ) -> Result<(), DisableError> {
        let mut was_on = false;
        if stop {
            let plan = self
                .extension_disable_plan(id)
                .map_err(DisableError::Refused)?;
            if (!plan.dependents.is_empty() && !choice.disable_dependents)
                || (!plan.operations.is_empty() && !choice.stop_operations)
            {
                return Err(DisableError::NeedsConfirmation(Box::new(plan)));
            }
            was_on = self
                .extensions
                .get(id)
                .is_some_and(ide_extensions::ExtensionRecord::wanted);
            // Not the person's preference: it is not recorded.
            self.apply_disable(&plan, false, false)
                .map_err(DisableError::Refused)?;
        }
        self.extension_packages.change = Some((change, was_on));
        self.set_package_state(PackageState::Stopping(id.to_owned()));
        self.extension_packages_tick();
        Ok(())
    }

    /// Once per turn while an extension stops for a change: go on when its
    /// work has ended, give up when it could not be ended.
    pub(crate) fn extension_packages_tick(&mut self) {
        let PackageState::Stopping(id) = &self.extension_packages.state else {
            return;
        };
        let id = id.clone();
        match self.extensions.get(&id).and_then(|r| r.teardown.clone()) {
            Some(teardown) if teardown.failed => {
                self.change_failed(&format!("{id} could not be stopped ({})", teardown.reason));
                return;
            }
            Some(_) => return,
            None => {}
        }
        let Some((change, _)) = &self.extension_packages.change else {
            return;
        };
        let folders = folders(&self.paths);
        let (job, name) = match change {
            Change::Install { review } => (
                PackageJob::Install {
                    path: review.path.clone(),
                    digest: review.digest.clone(),
                    replace: review.replaces.as_ref().map(|r| r.location.clone()),
                    folders,
                },
                review.name.clone(),
            ),
            Change::Remove { name, location, .. } => (
                PackageJob::Remove {
                    location: location.clone(),
                    folders,
                },
                name.clone(),
            ),
        };
        match self.submit_package(job) {
            Ok(()) => self.set_package_state(PackageState::Working(name)),
            Err(err) => self.change_failed(&err),
        }
    }

    /// Nothing was changed on disk: turn on what was turned off for it.
    fn change_failed(&mut self, reason: &str) {
        if let Some((change, was_on)) = self.extension_packages.change.take()
            && was_on
        {
            let id = match &change {
                Change::Install { review } => &review.id,
                Change::Remove { id, .. } => id,
            };
            match self.extensions.set_enabled(id, true) {
                Ok(_) => self.extensions_changed(),
                Err(err) => log::warn!("{id}: not enabled again: {err}"),
            }
        }
        self.set_package_state(PackageState::Failed(reason.to_owned()));
    }

    pub(crate) fn finish_extension_package(&mut self, outcome: Outcome) {
        let Outcome::ExtensionPackage(outcome) = outcome else {
            log::error!("mismatched extension package result");
            self.change_failed("the package could not be read");
            return;
        };
        match outcome {
            PackageOutcome::Checked(result) => {
                let PackageState::Checking(path) = self.extension_packages.state.clone() else {
                    return;
                };
                let state = match *result {
                    Ok((package, problems)) => {
                        let mut review = self.review_of(path, &package);
                        // It can be installed; the pack will not be used.
                        review.notes.extend(problems);
                        PackageState::Review(review)
                    }
                    Err(err) => PackageState::Failed(format!(
                        "{} cannot be installed: {err}",
                        file_name(&path)
                    )),
                };
                self.set_package_state(state);
            }
            PackageOutcome::Installed(result) => match *result {
                Ok(done) => self.package_installed(done),
                Err(err) => self.change_failed(&err),
            },
            PackageOutcome::Removed(Ok(kept)) => {
                let Some((Change::Remove { name, location, .. }, _)) =
                    self.extension_packages.change.take()
                else {
                    return;
                };
                self.extensions.remove_folder(&location, true);
                self.save_extension_identity();
                self.extensions_changed();
                let done = format!("{name} was removed.{}", kept_text(Some(&kept)));
                self.set_package_state(PackageState::Done(done));
            }
            PackageOutcome::Removed(Err(err)) => self.change_failed(&err),
        }
    }

    fn package_installed(&mut self, done: package::Installed) {
        let package::Installed {
            location: dest,
            package,
            replaced: kept,
        } = done;
        let Some((Change::Install { review }, _)) = self.extension_packages.change.take() else {
            return;
        };
        let id = &package.manifest.id;
        // Nothing is signed, so only the very same package continues the
        // installation it replaces (ADR 0055): any other one starts with
        // no permissions, whatever name it declares.
        let same = review
            .replaces
            .as_ref()
            .is_some_and(|r| r.location == dest && self.same_package(&dest, &package.digest));
        if let Some(replaced) = &review.replaces {
            self.extensions.remove_folder(&replaced.location, !same);
        }
        // An earlier folder of this name that was deleted by hand.
        if !same {
            self.extensions.remove_folder(&dest, true);
        }
        let disabled: BTreeSet<String> = (!self.preferred_enablement(id).0)
            .then(|| id.clone())
            .into_iter()
            .collect();
        self.extensions.add_folder(dest.clone(), &disabled);
        let key = self
            .extensions
            .records()
            .iter()
            .find(|r| matches!(&r.source, ExtensionSource::User(p) if *p == dest))
            .and_then(|r| r.install.as_ref())
            .map(|i| i.key().to_owned());
        if let Some(key) = key {
            self.extensions.installations_mut().set_package(
                &key,
                PackageOrigin {
                    file: file_name(&review.path),
                    digest: package.digest.clone(),
                    manifest: package.manifest_digest.clone(),
                },
            );
        }
        self.save_extension_identity();
        self.appearance.forget_packs(&package.manifest.id);
        self.extensions_changed();
        let done = format!(
            "{} {} was installed.{}",
            package.manifest.name,
            package.manifest.version,
            kept_text(kept.as_ref())
        );
        self.set_package_state(PackageState::Done(done));
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn kept_text(kept: Option<&Kept>) -> String {
    match kept {
        None | Some(Kept::Deleted) => String::new(),
        Some(Kept::At(path) | Kept::Left(path)) => format!(
            " Its earlier files were changed by hand, so they are kept in {}.",
            path.display()
        ),
    }
}
