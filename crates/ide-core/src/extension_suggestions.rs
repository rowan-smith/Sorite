//! Which extensions suit the open workspace (P4-035, ADR 0114).
//!
//! The host collects facts it can read without running anything: the
//! project model's languages, the frameworks and packages the projects'
//! own files name, and whether a few files are there. A worker matches
//! them against the extension profiles ([`ide_extensions::profiles`]) and
//! the repository's advice. The result is a list with reasons. It turns
//! nothing on: a person reviews it and [`Ide::turn_on_extensions`] records
//! their choice as an ordinary preference (EM-012).
//!
//! It runs after project discovery, and again when the projects, their
//! manifests or a profile file change; nothing polls and nothing uses the
//! network. What could not be read is reported as not known.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use ide_extensions::profiles::{
    self, Catalogue, Choice, Entry, ExtensionProfile, Fit, Known, Level, MAX_PROFILES_BYTES,
    ProfileKind, ProfileOrigin, ProjectFacts, RepositoryAdvice, UsedFact, When,
};
use ide_languages::provider::{LanguageProvider, ProjectDescriptor, SnapshotLimits};
use serde::{Deserialize, Serialize};

use super::extension_disable::DisableChoice;
use super::extension_scopes::EnablementScope;
use super::{Ide, Notice};
use crate::invalidations::Invalidation;

/// A repository's advice, relative to a workspace folder. Names only.
pub const ADVICE_FILE: &str = ".sorite/extensions.toml";
/// Projects read for suggestions; past it the result says so.
pub const MAX_SUGGESTION_PROJECTS: usize = 64;
/// Profile files read from the person's folder.
pub const MAX_USER_PROFILE_FILES: usize = 64;
/// Workspaces whose dismissals are kept, and extensions in each.
const MAX_KEPT_WORKSPACES: usize = 256;
const MAX_KEPT_IDS: usize = 512;
const MAX_KEPT_BYTES: usize = 1024 * 1024;
/// Extensions the quiet notice names.
const MAX_NAMED: usize = 3;

/// Where a profile's match comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchSource {
    /// The project's facts.
    Detected,
    /// The repository's advice file names it.
    Repository,
    /// The application profile suggests it everywhere.
    ApplicationProfile,
}

/// Why a profile fits: one project (or workspace folder) and what it said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectEvidence {
    pub project: String,
    pub evidence: Vec<String>,
    /// Only file names say so.
    pub weak: bool,
}

/// A profile that fits the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedProfile {
    pub id: String,
    pub name: String,
    pub kind: ProfileKind,
    pub purpose: String,
    pub source: MatchSource,
    pub projects: Vec<ProjectEvidence>,
}

impl MatchedProfile {
    /// Nothing but file names speaks for it.
    pub fn weak(&self) -> bool {
        self.source == MatchSource::Detected && self.projects.iter().all(|p| p.weak)
    }
}

/// What the registry says about a named extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    On,
    Off,
    /// On, but waiting for the person to allow what it asks for.
    AwaitingPermission,
    /// Installed and cannot run, with why.
    Unavailable(String),
    NotInstalled,
}

impl Availability {
    pub fn label(&self) -> &'static str {
        match self {
            Self::On => "On",
            Self::Off => "Off",
            Self::AwaitingPermission => "Waiting for permission",
            Self::Unavailable(_) => "Cannot run",
            Self::NotInstalled => "Not installed",
        }
    }
}

/// An extension the fitting profiles name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedExtension {
    pub id: String,
    pub name: String,
    pub level: Level,
    /// `(profile or source, reason)`.
    pub reasons: Vec<(String, String)>,
    /// The profiles that name it, by id.
    pub profiles: Vec<String>,
    pub availability: Availability,
    /// Only file names speak for every profile that names it.
    pub weak: bool,
    /// The person put it away here, or the repository asks not to suggest it.
    pub hidden: Option<Hidden>,
}

impl SuggestedExtension {
    /// Something the person can act on now.
    pub fn is_suggestion(&self) -> bool {
        self.hidden.is_none()
            && self.level > Level::Optional
            && matches!(
                self.availability,
                Availability::Off | Availability::AwaitingPermission
            )
    }
}

/// Why an extension is not suggested here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hidden {
    /// Dismissed until another profile names it.
    Dismissed,
    /// Never in this workspace.
    Never,
    /// Excluded by the repository's advice.
    Repository,
}

/// The suggestions for the open workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Suggestions {
    /// Facts are being read; what is listed is from before.
    pub reading: bool,
    /// A result exists.
    pub ready: bool,
    pub profiles: Vec<MatchedProfile>,
    /// Every extension the profiles name, most needed first.
    pub extensions: Vec<SuggestedExtension>,
    /// Profiles that could not be decided: `(name, why)`.
    pub unknown: Vec<(String, String)>,
    /// Profile and advice files that were not used, and bounds reached.
    pub problems: Vec<String>,
}

impl Suggestions {
    /// What the person can turn on.
    pub fn open(&self) -> impl Iterator<Item = &SuggestedExtension> {
        self.extensions.iter().filter(|e| e.is_suggestion())
    }
}

/// What turning an extension on would mean, shown before anything changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedChange {
    pub id: String,
    pub name: String,
    pub availability: Availability,
    /// What it will ask permission for.
    pub permissions: Vec<String>,
    /// Extensions it needs that are off or missing.
    pub needs: Vec<String>,
    /// Extensions that are on and cannot run beside it.
    pub conflicts: Vec<String>,
}

impl PlannedChange {
    /// Turning it on would have an effect and can work.
    pub fn can_turn_on(&self) -> bool {
        self.availability == Availability::Off && self.needs.is_empty() && self.conflicts.is_empty()
    }
}

/// What the person put away, per workspace key. Kept outside the settings:
/// it is about this computer's folders.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    workspaces: BTreeMap<String, KeptWorkspace>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptWorkspace {
    /// Extension ids never suggested here.
    never: BTreeSet<String>,
    /// Extension id and the profiles that named it when it was dismissed.
    dismissed: BTreeMap<String, BTreeSet<String>>,
    /// Extensions the notice already named.
    announced: BTreeSet<String>,
}

impl KeptWorkspace {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn len(&self) -> usize {
        self.never.len() + self.dismissed.len() + self.announced.len()
    }
}

/// A framework a project's own files name (its manifest, not its code).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFramework {
    /// The framework's part of its module's id (`aspnetcore`), as in the
    /// appearance key `framework.<id>`.
    pub id: String,
    pub name: String,
    pub version: Option<String>,
}

/// What the worker found.
#[derive(Debug, Default)]
struct Found {
    catalogue: Arc<Catalogue>,
    profiles: Vec<MatchedProfile>,
    unknown: Vec<(String, String)>,
    problems: Vec<String>,
    advice: RepositoryAdvice,
    /// The frameworks each project's own files name, by project id.
    frameworks: BTreeMap<String, Vec<ProjectFramework>>,
    /// Files that would change the result.
    files: BTreeSet<PathBuf>,
}

#[derive(Debug)]
struct Running {
    rx: Receiver<Found>,
    cancel: Arc<AtomicBool>,
    /// The folders it reads for.
    roots: u64,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Debug, Default)]
pub(crate) struct SuggestionState {
    found: Option<Found>,
    running: Option<Running>,
    /// Something changed while a worker ran.
    again: bool,
    kept: Option<Kept>,
}

/// One project as the worker reads it.
struct ProjectAsk {
    name: String,
    descriptor: ProjectDescriptor,
    /// What discovered it: its framework modules.
    provider: Option<Arc<dyn LanguageProvider>>,
    /// What reads its manifests and lockfiles.
    dependencies: Option<Arc<dyn LanguageProvider>>,
}

struct Ask {
    roots: Vec<(String, PathBuf)>,
    projects: Vec<ProjectAsk>,
    left_out: usize,
    limits: SnapshotLimits,
    user_profiles: PathBuf,
    /// Profiles the application profile suggests.
    everywhere: Vec<String>,
}

impl Ide {
    /// Read the workspace's facts again and match them. Without a folder
    /// only the profiles are read. A request during a read runs once after
    /// it.
    pub fn request_extension_suggestions(&mut self) {
        let discovered = matches!(self.projects, crate::ProjectsState::Ready(_));
        let state = &mut self.extension_suggestions;
        if state.running.is_some() {
            state.again = true;
            return;
        }
        if !discovered && !self.roots.is_empty() && state.found.is_some() {
            // The projects are about to be found again, which asks for
            // this: what is listed stays until then.
            return;
        }
        let mut projects = Vec::new();
        let mut left_out = 0;
        if let crate::ProjectsState::Ready(report) = &self.projects {
            left_out = report
                .projects
                .len()
                .saturating_sub(MAX_SUGGESTION_PROJECTS);
            for descriptor in report.projects.iter().take(MAX_SUGGESTION_PROJECTS) {
                projects.push(ProjectAsk {
                    name: descriptor
                        .root
                        .file_name()
                        .map_or_else(|| descriptor.id.clone(), |n| n.to_string_lossy().into()),
                    descriptor: descriptor.clone(),
                    provider: self
                        .providers()
                        .iter()
                        .find(|p| *p.id() == descriptor.provider)
                        .cloned(),
                    dependencies: self.dependencies.provider_of(&descriptor.id),
                });
            }
        }
        let ask = Ask {
            roots: self
                .roots
                .iter()
                .map(|r| (r.label().to_owned(), r.root().to_path_buf()))
                .collect(),
            projects,
            left_out,
            limits: self.snapshot_limits.clone(),
            user_profiles: self.paths.extension_profiles(),
            everywhere: self.profile.extensions.suggest.clone(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        let spawned = std::thread::Builder::new()
            .name("extension-suggestions".into())
            .spawn(move || {
                if let Some(found) = read(&ask, &stop) {
                    let _ = tx.send(found);
                    waker();
                }
            });
        match spawned {
            Ok(_) => {
                self.extension_suggestions.running = Some(Running {
                    rx,
                    cancel,
                    roots: self.roots_generation,
                });
                self.mark(Invalidation::Extensions);
            }
            Err(err) => log::warn!("extension suggestions not read: {err}"),
        }
    }

    /// The frameworks project `id`'s own files name, once they were read
    /// after discovery; empty until then. Show Frameworks also finds the
    /// ones only the source files show.
    pub fn project_frameworks(&self, id: &str) -> &[ProjectFramework] {
        self.extension_suggestions
            .found
            .as_ref()
            .and_then(|f| f.frameworks.get(id))
            .map_or(&[], Vec::as_slice)
    }

    /// The workspace folders changed: results for the old ones go.
    pub(crate) fn suggestions_roots_changed(&mut self) {
        let state = &mut self.extension_suggestions;
        state.running = None;
        state.again = false;
        if state.found.take().is_some() {
            self.mark(Invalidation::Extensions);
        }
    }

    /// Files changed on disk: read again when one of them matters.
    pub(crate) fn suggestions_paths_changed(&mut self, paths: &[PathBuf], rescan: bool) {
        let Some(found) = &self.extension_suggestions.found else {
            return;
        };
        let advice = Path::new(ADVICE_FILE);
        if rescan
            || paths
                .iter()
                .any(|p| found.files.contains(p) || p.ends_with(advice))
        {
            self.request_extension_suggestions();
        }
    }

    /// Collect a finished read (from [`Ide::poll`]).
    pub(crate) fn extension_suggestions_tick(&mut self) {
        let Some(running) = &self.extension_suggestions.running else {
            return;
        };
        let current = running.roots == self.roots_generation;
        match running.rx.try_recv() {
            Ok(found) => {
                self.extension_suggestions.running = None;
                if current {
                    let before = self.extension_suggestions.found.replace(found);
                    let now = self.extension_suggestions.found.as_ref();
                    let now = now.map(|f| &f.frameworks);
                    if before.as_ref().map(|f| &f.frameworks) != now {
                        // Their ids are a host registry's (the framework
                        // modules'), so packs may name them.
                        let ids = now.into_iter().flat_map(|f| f.values()).flatten();
                        self.appearance
                            .register_frameworks(ids.map(|f| f.id.as_str()));
                        self.mark(Invalidation::Appearance { slot: None });
                    }
                    self.announce_suggestions();
                }
            }
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => self.extension_suggestions.running = None,
        }
        self.mark(Invalidation::Extensions);
        if !current || std::mem::take(&mut self.extension_suggestions.again) {
            self.extension_suggestions.again = false;
            self.request_extension_suggestions();
        }
    }

    /// The suggestions as they stand, with each extension's state now.
    pub fn extension_suggestions(&self) -> Suggestions {
        let state = &self.extension_suggestions;
        let Some(found) = &state.found else {
            return Suggestions {
                reading: state.running.is_some(),
                ..Suggestions::default()
            };
        };
        let kept = self.kept_workspace();
        let mut entries: Vec<(Entry, Vec<String>)> = found
            .catalogue
            .compose(found.profiles.iter().map(|p| p.id.as_str()))
            .into_iter()
            .map(|e| {
                let naming = found
                    .profiles
                    .iter()
                    .filter(|p| {
                        found
                            .catalogue
                            .compose([p.id.as_str()])
                            .iter()
                            .any(|n| n.extension == e.extension)
                    })
                    .map(|p| p.id.clone())
                    .collect();
                (e, naming)
            })
            .collect();
        for id in &found.advice.recommend {
            let reason = (
                "This repository".to_owned(),
                format!("named in {ADVICE_FILE}"),
            );
            match entries.iter_mut().find(|(e, _)| e.extension == *id) {
                Some((entry, _)) => {
                    entry.level = entry.level.max(Level::Recommended);
                    entry.reasons.push(reason);
                }
                None => entries.push((
                    Entry {
                        extension: id.clone(),
                        level: Level::Recommended,
                        reasons: vec![reason],
                    },
                    Vec::new(),
                )),
            }
        }
        entries.sort_by_key(|(e, _)| std::cmp::Reverse(e.level));
        let extensions = entries
            .into_iter()
            .map(|(entry, profiles)| {
                let hidden = if kept.never.contains(&entry.extension) {
                    Some(Hidden::Never)
                } else if kept
                    .dismissed
                    .get(&entry.extension)
                    .is_some_and(|seen| profiles.iter().all(|p| seen.contains(p)))
                {
                    Some(Hidden::Dismissed)
                } else if found.advice.exclude.contains(&entry.extension) {
                    Some(Hidden::Repository)
                } else {
                    None
                };
                let weak = !found.advice.recommend.contains(&entry.extension)
                    && found
                        .profiles
                        .iter()
                        .filter(|p| profiles.contains(&p.id))
                        .all(MatchedProfile::weak);
                SuggestedExtension {
                    name: self.extension_name(&entry.extension),
                    availability: self.extension_availability(&entry.extension),
                    id: entry.extension,
                    level: entry.level,
                    reasons: entry.reasons,
                    profiles,
                    weak,
                    hidden,
                }
            })
            .collect();
        Suggestions {
            reading: state.running.is_some(),
            ready: true,
            profiles: found.profiles.clone(),
            extensions,
            unknown: found.unknown.clone(),
            problems: found.problems.clone(),
        }
    }

    fn extension_name(&self, id: &str) -> String {
        self.extensions
            .get(id)
            .and_then(|r| r.manifest.as_ref())
            .map_or_else(|| id.to_owned(), |m| m.name.clone())
    }

    fn extension_availability(&self, id: &str) -> Availability {
        use ide_extensions::Status;
        let Some(record) = self.extensions.get(id) else {
            return Availability::NotInstalled;
        };
        let shown = record.status();
        match shown.status {
            Status::Disabled => Availability::Off,
            Status::AwaitingPermissions => Availability::AwaitingPermission,
            s if s.is_enabled() => Availability::On,
            s => Availability::Unavailable(shown.reason.unwrap_or_else(|| s.label().to_owned())),
        }
    }

    /// Every profile that can be reviewed: Sorite's and the person's own.
    /// Empty until the first read.
    pub fn extension_profiles(&self) -> Vec<(ExtensionProfile, ProfileOrigin)> {
        let Some(found) = &self.extension_suggestions.found else {
            return Vec::new();
        };
        found
            .catalogue
            .profiles()
            .map(|p| {
                let origin = found
                    .catalogue
                    .origin(&p.id)
                    .cloned()
                    .unwrap_or(ProfileOrigin::Bundled);
                (p.clone(), origin)
            })
            .collect()
    }

    /// The extensions of profile `id` and what it includes, with what
    /// turning each on would mean now. Changes nothing.
    pub fn extension_profile_plan(&self, id: &str) -> Option<Vec<(Entry, PlannedChange)>> {
        let found = self.extension_suggestions.found.as_ref()?;
        found.catalogue.get(id)?;
        Some(
            found
                .catalogue
                .compose([id])
                .into_iter()
                .map(|e| {
                    let change = self.plan_extension(&e.extension);
                    (e, change)
                })
                .collect(),
        )
    }

    /// What turning `id` on would mean now. Changes nothing.
    pub fn plan_extension(&self, id: &str) -> PlannedChange {
        let details = self.extension_details(id);
        let on = |id: &str| self.extension_availability(id) == Availability::On;
        PlannedChange {
            id: id.to_owned(),
            name: self.extension_name(id),
            availability: self.extension_availability(id),
            permissions: details
                .iter()
                .flat_map(|d| d.permissions.iter().map(|(p, _)| p.clone()))
                .collect(),
            needs: details
                .iter()
                .flat_map(|d| &d.requires)
                .filter(|d| !d.satisfied)
                .map(|d| self.extension_name(&d.id))
                .collect(),
            conflicts: details
                .iter()
                .flat_map(|d| &d.conflicts)
                .filter(|c| on(c))
                .map(|c| self.extension_name(c))
                .collect(),
        }
    }

    /// Turn on the extensions the person picked, as a preference in
    /// `scope`. Each is its own change: one that is refused leaves the
    /// others as they are, and nothing else is turned on or off.
    /// Permissions are asked for as always.
    pub fn turn_on_extensions(
        &mut self,
        ids: &[String],
        scope: EnablementScope,
    ) -> Vec<(String, Result<(), String>)> {
        ids.iter()
            .map(|id| {
                let plan = self.plan_extension(id);
                let result = if !plan.needs.is_empty() {
                    Err(format!("needs {}, which is off", plan.needs.join(", ")))
                } else if !plan.conflicts.is_empty() {
                    Err(format!("cannot run beside {}", plan.conflicts.join(", ")))
                } else {
                    self.set_extension_preference(id, scope, Some(true), DisableChoice::default())
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                };
                (id.clone(), result)
            })
            .collect()
    }

    // ---- putting suggestions away -----------------------------------------

    fn kept_workspace(&self) -> KeptWorkspace {
        self.extension_suggestions
            .kept
            .as_ref()
            .and_then(|k| k.workspaces.get(&self.extension_workspace_key()))
            .cloned()
            .unwrap_or_default()
    }

    /// What was put away, read at the first use.
    fn kept_loaded(&mut self) -> &Kept {
        let (path, notices) = (self.paths.extension_suggestions(), &mut self.notices);
        self.extension_suggestions.kept.get_or_insert_with(|| {
            load_kept(&path).unwrap_or_else(|why| {
                notices.push(crate::Notice::Warning(format!(
                    "Extensions you do not want suggested may be suggested again: {why}"
                )));
                Kept::default()
            })
        })
    }

    fn change_kept(&mut self, change: impl FnOnce(&mut KeptWorkspace)) -> Result<(), String> {
        let key = self.extension_workspace_key();
        if key.is_empty() {
            return Err("open a folder first".into());
        }
        let path = self.paths.extension_suggestions();
        let mut next = self.kept_loaded().clone();
        let mut entry = next.workspaces.remove(&key).unwrap_or_default();
        change(&mut entry);
        if entry.len() > MAX_KEPT_IDS || next.workspaces.len() >= MAX_KEPT_WORKSPACES {
            return Err("too many suggestions are put away; show some again first".into());
        }
        if !entry.is_empty() {
            next.workspaces.insert(key, entry);
        }
        if self.extension_suggestions.kept.as_ref() == Some(&next) {
            return Ok(());
        }
        let text = toml::to_string(&next).map_err(|e| e.to_string())?;
        if load_kept(&path).is_err() {
            crate::config::keep_damaged(&path).map_err(|e| e.to_string())?;
        }
        crate::config::write_config_file(&path, &text).map_err(|e| e.to_string())?;
        self.extension_suggestions.kept = Some(next);
        self.mark(Invalidation::Extensions);
        Ok(())
    }

    /// Put a suggestion away until another profile names the extension.
    pub fn dismiss_extension_suggestion(&mut self, id: &str) -> Result<(), String> {
        let profiles: BTreeSet<String> = self
            .extension_suggestions()
            .extensions
            .into_iter()
            .find(|e| e.id == id)
            .map(|e| e.profiles.into_iter().collect())
            .ok_or_else(|| format!("{id} is not suggested here"))?;
        self.change_kept(|k| {
            k.dismissed.insert(id.to_owned(), profiles);
        })
    }

    /// Never suggest `id` in this workspace.
    pub fn never_suggest_extension(&mut self, id: &str) -> Result<(), String> {
        self.change_kept(|k| {
            k.dismissed.remove(id);
            k.never.insert(id.to_owned());
        })
    }

    /// Suggest again what was put away in this workspace.
    pub fn reset_extension_suggestions(&mut self) -> Result<(), String> {
        self.change_kept(|k| {
            k.dismissed.clear();
            k.never.clear();
        })
    }

    /// One quiet notice for suggestions this workspace has not named
    /// before. File names alone are not worth one.
    fn announce_suggestions(&mut self) {
        if self.roots.is_empty() {
            return;
        }
        self.kept_loaded();
        let announced = self.kept_workspace().announced;
        let fresh: Vec<(String, String)> = self
            .extension_suggestions()
            .open()
            .filter(|e| !e.weak && !announced.contains(&e.id))
            .map(|e| (e.id.clone(), e.name.clone()))
            .collect();
        if fresh.is_empty() {
            return;
        }
        let kept = self.change_kept(|k| {
            k.announced.extend(fresh.iter().map(|(id, _)| id.clone()));
        });
        if let Err(err) = kept {
            // Not remembered: say nothing rather than repeat it each time.
            log::warn!("extension suggestions not announced: {err}");
            return;
        }
        let names: Vec<&str> = fresh
            .iter()
            .take(MAX_NAMED)
            .map(|(_, n)| n.as_str())
            .collect();
        let more = match fresh.len() - names.len() {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        self.notices.push(Notice::Info(format!(
            "Suggested for this workspace: {}{more}. Review them in the Extensions window.",
            names.join(", ")
        )));
    }

    // ---- the person's own profiles ------------------------------------------

    /// Read a profile file to show before importing it. Changes nothing.
    pub fn check_profile_file(&self, file: &Path) -> Result<Vec<ExtensionProfile>, String> {
        let profiles = profiles::parse_profiles(&read_text(file)?).map_err(|e| e.to_string())?;
        if profiles.is_empty() {
            return Err("the file has no profile".into());
        }
        if let Some(p) = profiles.iter().find(|p| p.id.starts_with("sorite.")) {
            return Err(format!("`{}`: `sorite.` ids belong to Sorite", p.id));
        }
        Ok(profiles)
    }

    /// Keep `profiles` (as [`Self::check_profile_file`] returned them) as
    /// the person's own. They are listed; nothing is turned on.
    pub fn import_extension_profiles(
        &mut self,
        profiles: &[ExtensionProfile],
    ) -> Result<PathBuf, String> {
        let first = profiles.first().ok_or("there is no profile to keep")?;
        let file = self
            .paths
            .extension_profiles()
            .join(format!("{}.toml", first.id));
        if file.exists() {
            return Err(format!(
                "you already have a profile `{}`; remove {} first",
                first.id,
                file.display()
            ));
        }
        write_profile_file(&file, profiles)?;
        self.request_extension_suggestions();
        Ok(file)
    }

    /// Write the extensions that are on here and would not be by default
    /// as a profile others can import. Names only: no settings, no
    /// permissions.
    pub fn export_extension_profile(&self, file: &Path, name: &str) -> Result<usize, String> {
        let mut chosen: Vec<Choice> = self
            .extensions
            .records()
            .iter()
            .filter(|r| r.is_enabled())
            .filter(|r| {
                r.source != ide_extensions::ExtensionSource::Bundled
                    || crate::config::DEFAULT_DISABLED_EXTENSIONS.contains(&r.id.as_str())
            })
            .map(|r| Choice {
                id: r.id.clone(),
                reason: String::new(),
            })
            .collect();
        chosen.sort_by(|a, b| a.id.cmp(&b.id));
        chosen.dedup_by(|a, b| a.id == b.id);
        if chosen.is_empty() {
            return Err("nothing to export: only extensions that are on by default are on".into());
        }
        let slug: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
            .split('-')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let count = chosen.len();
        let profile = ExtensionProfile {
            id: format!("user.{}", if slug.is_empty() { "profile" } else { &slug }),
            name: name.trim().to_owned(),
            kind: ProfileKind::User,
            purpose: String::new(),
            includes: Vec::new(),
            when: When::default(),
            baseline: Vec::new(),
            recommended: chosen,
            optional: Vec::new(),
        };
        write_profile_file(file, &[profile])?;
        Ok(count)
    }
}

fn write_profile_file(file: &Path, profiles: &[ExtensionProfile]) -> Result<(), String> {
    let text = profiles::write_profiles(profiles)?;
    crate::config::write_config_file(file, &text).map_err(|e| e.to_string())
}

fn read_text(file: &Path) -> Result<String, String> {
    let (bytes, _) =
        crate::fsio::read_bounded(file, MAX_PROFILES_BYTES).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| "not UTF-8 text".into())
}

/// What was put away; `Err` when the file is there and cannot be read.
fn load_kept(path: &Path) -> Result<Kept, String> {
    let bad = |why: String| format!("{} cannot be read: {why}", path.display());
    let bytes = match crate::fsio::read_bounded(path, MAX_KEPT_BYTES) {
        Ok((bytes, _)) => bytes,
        Err(crate::fsio::ReadError::NotFound) => return Ok(Kept::default()),
        Err(err) => return Err(bad(err.to_string())),
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| bad("it is not text".into()))?;
    toml::from_str(text).map_err(|e| bad(e.message().to_owned()))
}

// ---- the worker -------------------------------------------------------------

/// Read and match; `None` when cancelled.
fn read(ask: &Ask, stop: &AtomicBool) -> Option<Found> {
    let mut found = Found::default();
    let mut catalogue = Catalogue::bundled();
    user_profiles(&ask.user_profiles, &mut catalogue, &mut found.problems);
    for (label, root) in &ask.roots {
        let file = root.join(ADVICE_FILE);
        // A plain file inside the folder only: no link to somewhere else.
        let plain = std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file())
            && std::fs::symlink_metadata(root.join(".sorite")).is_ok_and(|m| m.is_dir());
        if !plain {
            continue;
        }
        match read_text(&file)
            .and_then(|text| profiles::parse_advice(&text).map_err(|e| e.to_string()))
        {
            Ok(advice) => {
                found.advice.profiles.extend(advice.profiles);
                found.advice.recommend.extend(advice.recommend);
                found.advice.exclude.extend(advice.exclude);
            }
            Err(why) => found
                .problems
                .push(format!("{label}: {ADVICE_FILE} is not used: {why}")),
        }
    }
    if ask.left_out > 0 {
        found.problems.push(format!(
            "{} more projects were not read ({MAX_SUGGESTION_PROJECTS} are).",
            ask.left_out
        ));
    }
    let names = catalogue.file_names();
    let packages = catalogue.dependency_languages();
    let mut matched: BTreeMap<String, Vec<ProjectEvidence>> = BTreeMap::new();
    let mut unknown: BTreeMap<String, String> = BTreeMap::new();
    let mut fit = |project: &str, facts: &ProjectFacts, folder: bool| {
        for profile in catalogue.profiles() {
            match profiles::fit(profile, facts) {
                Fit::Fits { evidence, weak } => {
                    let list = matched.entry(profile.id.clone()).or_default();
                    // The folder itself adds nothing to what its projects say.
                    if !(folder && list.iter().any(|e| !e.weak)) {
                        list.push(ProjectEvidence {
                            project: project.to_owned(),
                            evidence,
                            weak,
                        });
                    }
                }
                Fit::Unknown(why) => {
                    unknown
                        .entry(profile.id.clone())
                        .or_insert_with(|| format!("{project}: {why}"));
                }
                Fit::No => {}
            }
        }
    };
    for project in &ask.projects {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let facts = project_facts(project, &names, &packages, &ask.limits, &mut found.files);
        fit(&project.name, &facts, false);
        if let Known::All(used) = &facts.frameworks
            && !used.is_empty()
        {
            found.frameworks.insert(
                project.descriptor.id.clone(),
                used.iter()
                    .map(|f| ProjectFramework {
                        id: f.id.rsplit('.').next().unwrap_or(&f.id).to_owned(),
                        name: f.name.clone(),
                        version: f.version.clone(),
                    })
                    .collect(),
            );
        }
    }
    for (label, root) in &ask.roots {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let facts = ProjectFacts {
            language: String::new(),
            frameworks: Known::All(Vec::new()),
            possible: BTreeMap::new(),
            packages: Known::All(Vec::new()),
            files: present(root, &names, &mut found.files),
        };
        fit(label, &facts, true);
    }
    for profile in catalogue.profiles() {
        let source = if matched.contains_key(&profile.id) {
            MatchSource::Detected
        } else if found.advice.profiles.contains(&profile.id) {
            MatchSource::Repository
        } else if ask.everywhere.contains(&profile.id) {
            MatchSource::ApplicationProfile
        } else {
            if let Some(why) = unknown.remove(&profile.id) {
                found.unknown.push((profile.name.clone(), why));
            }
            continue;
        };
        found.profiles.push(MatchedProfile {
            id: profile.id.clone(),
            name: profile.name.clone(),
            kind: profile.kind,
            purpose: profile.purpose.clone(),
            source,
            projects: matched.remove(&profile.id).unwrap_or_default(),
        });
    }
    let missing: BTreeSet<&String> = found
        .advice
        .profiles
        .iter()
        .chain(&ask.everywhere)
        .filter(|id| catalogue.get(id).is_none())
        .collect();
    for id in missing {
        found
            .problems
            .push(format!("the profile `{id}` is not one this Sorite knows"));
    }
    found.catalogue = Arc::new(catalogue);
    Some(found)
}

fn user_profiles(dir: &Path, catalogue: &mut Catalogue, problems: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .take(MAX_USER_PROFILE_FILES)
        .collect();
    files.sort();
    for file in files {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let read = read_text(&file)
            .and_then(|text| profiles::parse_profiles(&text).map_err(|e| e.to_string()));
        match read {
            Ok(list) => {
                for problem in catalogue.add(list, &ProfileOrigin::User(name.clone())) {
                    problems.push(format!("{name}: {problem}"));
                }
            }
            Err(why) => problems.push(format!("{name} is not used: {why}")),
        }
    }
}

/// The names of `names` that are in `dir`.
fn present(
    dir: &Path,
    names: &BTreeSet<String>,
    files: &mut BTreeSet<PathBuf>,
) -> BTreeSet<String> {
    names
        .iter()
        .filter(|name| {
            if !name.contains('*') {
                files.insert(dir.join(name));
            }
            super::extension_host::contains(dir, name)
        })
        .cloned()
        .collect()
}

/// A package's name with what its ecosystem qualifies it by: the id
/// without its version when that ends in the name (`group:artifact` in
/// Maven), else the name.
fn full_name(package: &ide_languages::dependencies::Package) -> &str {
    let id = match &package.version {
        Some(v) => package
            .id
            .strip_suffix(v.as_str())
            .and_then(|rest| rest.strip_suffix('@'))
            .unwrap_or(&package.id),
        None => &package.id,
    };
    if id.ends_with(package.name.as_str()) {
        id
    } else {
        &package.name
    }
}

fn project_facts(
    project: &ProjectAsk,
    names: &BTreeSet<String>,
    packages: &BTreeSet<Option<String>>,
    limits: &SnapshotLimits,
    files: &mut BTreeSet<PathBuf>,
) -> ProjectFacts {
    let descriptor = &project.descriptor;
    let language = descriptor.language.as_str().to_owned();
    let mut facts = ProjectFacts {
        frameworks: Known::Unknown("its language support is off".into()),
        possible: BTreeMap::new(),
        packages: Known::Unknown("its language support is off".into()),
        files: present(&descriptor.root, names, files),
        language,
    };
    let Some(provider) = &project.provider else {
        return facts;
    };
    // A provider is compiled in, but one that panics must not take the
    // others' suggestions with it.
    let modules = provider.framework_modules();
    let detected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::frameworks::detected_in(descriptor, &modules)
    }));
    match detected {
        Ok(detected) => {
            let mut used = Vec::new();
            for (framework, needs_scan) in detected {
                if let Some(file) = &framework.file {
                    files.insert(file.clone());
                }
                if needs_scan {
                    facts.possible.insert(
                        framework.module.to_owned(),
                        format!("only its source files can tell ({})", framework.evidence),
                    );
                } else {
                    used.push(UsedFact {
                        id: framework.module.to_owned(),
                        name: framework.name.to_owned(),
                        version: framework.version,
                        evidence: framework.evidence,
                    });
                }
            }
            facts.frameworks = Known::All(used);
        }
        Err(_) => facts.frameworks = Known::Unknown("its project files could not be read".into()),
    }
    let wanted = packages
        .iter()
        .any(|l| l.as_ref().is_none_or(|l| *l == facts.language));
    let reader = match &project.dependencies {
        Some(reader) if wanted => reader,
        _ => {
            facts.packages = Known::Unknown("its packages are not read".into());
            return facts;
        }
    };
    match crate::dependencies::declared_graph(descriptor, reader.as_ref(), limits) {
        Ok((graph, read)) => {
            files.extend(read);
            let list = crate::dependencies::direct_of(&graph)
                .into_iter()
                .map(|i| &graph.packages[i])
                .map(|p| {
                    let name = full_name(p);
                    UsedFact {
                        id: name.to_owned(),
                        name: name.to_owned(),
                        evidence: match &p.version {
                            Some(v) => format!("{name} {v}"),
                            None => name.to_owned(),
                        },
                        version: p.version.clone(),
                    }
                })
                .collect();
            facts.packages = match (graph.truncated, graph.notes.first()) {
                (true, _) => Known::Partial(list, "it has more packages than are read".into()),
                (_, Some(note)) => Known::Partial(list, note.clone()),
                _ => Known::All(list),
            };
        }
        Err(why) => facts.packages = Known::Unknown(why),
    }
    facts
}
