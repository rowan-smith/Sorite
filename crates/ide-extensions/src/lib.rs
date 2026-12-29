//! Extension contracts: manifests, discovery, identity, resolution,
//! consent, lifecycle and the registry of contributions.
//!
//! # Lifecycle (PF-013)
//!
//! Each record moves through [`Lifecycle`] with typed transitions:
//! `Installed → Resolved → Inactive → Activating → Active`, back through
//! `Deactivating`, or to `Failed` / `Disabled`. Resolution checks the
//! manifest, the host API range, the id (unique, `sorite.*` reserved for
//! built-ins), consent for requested permissions, `conflicts`, and
//! `requires` (versions in range, acyclic, at most
//! [`MAX_DEPENDENCY_DEPTH`] deep) before anything is listed; a failure
//! leaves the record with a reason and nothing registered.
//!
//! Extensions are declarative (Tier 0): "activating" one registers its
//! behaviour (decorations, capability bindings); what lets an activation
//! event fire (languages, commands, settings, themes) is listed once it is
//! resolved. No extension code runs.
//!
//! Extensions are only discovered from bundled data and the user's
//! extension directory, never from the opened workspace.

pub mod activation;
pub mod adapters;
pub mod categories;
pub mod contracts;
mod diagnostics;
pub mod history;
pub mod install;
mod lifecycle;
mod manifest;
pub mod metadata;
pub mod package;
pub mod permissions;
pub mod profiles;
pub mod project_data;
pub mod query;
pub mod services;
pub mod settings;
mod status;
pub mod surfaces;
pub mod view;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ide_contracts::wire::AccessClass;
use ide_contracts::{ExtensionId, InstallId};

pub use activation::ActivationEvent;
pub use adapters::{AdapterContribution, AdapterKind};
pub use diagnostics::{Diagnostic, Severity, validate};
pub use history::{ActivationTime, EventKind, ExtensionEvent, History};
pub use install::{
    AdapterApproval, Grants, InstallRecord, Installations, PackageOrigin, Provenance,
};
pub use lifecycle::{Lifecycle, TransitionError};
pub use manifest::{
    AppearanceBundleContribution, COMMAND_ICONS, CapabilityContribution, Checked, Code, CodeKind,
    ColorThemeContribution, ColorThemeKind, CommandAction, CommandContext, CommandContribution,
    Contributes, DecorationContribution, DecorationStyle, Dependency, EDITOR_SIZES,
    EXTENSION_API_VERSION, EditorFont, HOST_LIMITS, Host, INTERFACE_SIZES, IconPackContribution,
    InterfaceFont, LINE_HEIGHTS, LanguageContribution, Limits, MANIFEST_FORMAT,
    MAX_COMMAND_CATEGORY, MAX_COMMAND_DESCRIPTION, MAX_CONTRIBUTIONS_PER_KIND, MAX_REQUIRES,
    MIN_MANIFEST_FORMAT, Manifest, ManifestError, MenuLocation, PermissionRequest, Problem,
    ProviderRefs, RunsOn, SettingContribution, SettingGroup, SettingLiteral, SettingScope,
    SettingValue, ThemeContribution, ThemeKind, TypographyContribution, VisibleWhen, check,
    is_font_family,
};
pub use permissions::Permission;
pub use query::ExtensionQuery;
pub use settings::{
    Effective, ExtensionSettingValues, ExtensionSettingsView, SettingControl, SettingData,
    SettingError, SettingField, SettingGroupView, SettingLayer, SettingView, SettingsContext,
    setting_fields,
};
pub use status::{DisplayStatus, Status};
pub use view::{ExtensionDetails, ExtensionRow, ExtensionsView, Facets, ListState};

pub const MANIFEST_FILE: &str = "extension.toml";

/// Upper bound on extensions read from one directory.
pub const MAX_DISCOVERED: usize = 256;
/// Longest `requires` chain resolution follows.
pub const MAX_DEPENDENCY_DEPTH: usize = 8;
/// The publisher reserved for extensions compiled into Sorite.
pub const BUILT_IN_PUBLISHER: &str = "sorite";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtensionSource {
    /// Shipped inside the application binary.
    Bundled,
    /// Installed by the user in their extension directory.
    User(PathBuf),
}

/// How far an extension is trusted, derived by the host from where it came
/// from (ADR 0070), never from anything a manifest declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Trust {
    /// Compiled into this build (`BUNDLED_EXTENSIONS`).
    Bundled,
    /// Published by Sorite through a trust anchor. No anchor exists yet,
    /// so nothing is classified Official today; bundled extensions count
    /// as official ([`Trust::is_official`]).
    Official,
    /// Everything else: a folder in the user's extension directory.
    ThirdParty,
}

impl Trust {
    /// Bundled or published by Sorite.
    pub fn is_official(self) -> bool {
        matches!(self, Self::Bundled | Self::Official)
    }

    /// "Verified" needs signing, which is deferred: nothing is verified,
    /// and frontends show no badge.
    pub fn is_verified(self) -> bool {
        false
    }
}

/// The outcome of resolution for one record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtensionState {
    /// Resolved and listed; see [`ExtensionRecord::lifecycle`] for whether
    /// it is active.
    Enabled,
    Disabled,
    /// Enabled by the user, but a required extension is not active, is out
    /// of the required range, or the requirements form a cycle.
    MissingDependency(String),
    Incompatible(String),
    Invalid(String),
    /// Asks for permissions the user has not granted in this workspace
    /// (their names).
    NeedsConsent(Vec<String>),
    /// Clashes with another installation (same id) or a `conflicts` entry;
    /// the user resolves it.
    Conflict(String),
}

#[derive(Debug, Clone)]
pub struct ExtensionRecord {
    /// Extension id, or the directory name when the manifest was unreadable.
    pub id: String,
    pub manifest: Option<Manifest>,
    pub source: ExtensionSource,
    /// The installation the host identified (`None`: unreadable and never
    /// recorded).
    pub install: Option<InstallId>,
    pub provenance: Option<Provenance>,
    pub state: ExtensionState,
    pub lifecycle: Lifecycle,
    /// Accepted problems to show (old ids, for example).
    pub notes: Vec<String>,
    /// Ends each time the record stops being enabled (EM-008): work the
    /// host started under an earlier value is stale and its results are
    /// dropped ([`ExtensionRegistry::lease_live`]).
    pub generation: u64,
    /// The host is still stopping work it owned after a disable, or could
    /// not (EM-008). While set it cannot be enabled again.
    pub teardown: Option<Teardown>,
    /// What happened to it since Sorite started (EM-014), bounded.
    pub history: History,
    wanted: bool,
    fixed: Option<ExtensionState>,
}

/// A disable whose owned work has not all ended (EM-008).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Teardown {
    /// What is still running, or why it failed.
    pub reason: String,
    /// A bound was exceeded or a step failed: reported as *disable failed*.
    pub failed: bool,
    /// When the disable began (the bound runs from here).
    pub started: std::time::Instant,
}

/// Work started for an extension under one of its generations (EM-008).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Lease {
    pub extension: String,
    pub generation: u64,
}

impl ExtensionRecord {
    /// Whether the host wants it enabled (the effective preference, before
    /// restrictions and dependencies decide its state).
    pub fn wanted(&self) -> bool {
        self.wanted
    }

    /// Resolved and listed (inactive or active).
    pub fn is_enabled(&self) -> bool {
        self.state == ExtensionState::Enabled
    }

    /// Activated: its behaviour is registered.
    pub fn is_active(&self) -> bool {
        self.lifecycle == Lifecycle::Active
    }

    pub fn is_built_in(&self) -> bool {
        self.provenance == Some(Provenance::BuiltIn)
    }

    /// Trust derived from provenance (or, for a manifest that could not be
    /// read, from where the host found it). A signer is not a trust anchor
    /// yet, so a signed folder is still third party.
    pub fn trust(&self) -> Trust {
        match (&self.provenance, &self.source) {
            (Some(Provenance::BuiltIn), _) | (None, ExtensionSource::Bundled) => Trust::Bundled,
            _ => Trust::ThirdParty,
        }
    }
}

/// A contribution with the id of the extension that made it. Contribution
/// ids are exposed qualified as `extension.id/contribution-id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contributed<T> {
    pub extension_id: String,
    pub item: T,
}

impl<T> Contributed<T> {
    pub fn qualified_id(&self, local: &str) -> String {
        format!("{}/{local}", self.extension_id)
    }
}

/// Contributions of enabled extensions, in deterministic order: themes,
/// languages, commands and settings of every enabled extension; decorations
/// and capability bindings of active ones only.
#[derive(Debug, Clone, Default)]
pub struct ActiveContributions {
    pub themes: Vec<Contributed<ThemeContribution>>,
    pub languages: Vec<Contributed<LanguageContribution>>,
    pub decorations: Vec<Contributed<DecorationContribution>>,
    pub commands: Vec<Contributed<CommandContribution>>,
    pub settings: Vec<Contributed<SettingContribution>>,
    /// Capability bindings, format 2 language references migrated
    /// (see [`Manifest::capability_bindings`]).
    pub capabilities: Vec<Contributed<contracts::CapabilityBinding>>,
    /// Declared language servers and debug adapters (active extensions).
    pub adapters: Vec<Contributed<AdapterContribution>>,
    /// Named base keymaps (data; enabled extensions).
    pub keymaps: Vec<Contributed<crate::manifest::KeymapContribution>>,
    /// Icon packs (data; enabled extensions).
    pub icon_packs: Vec<Contributed<crate::manifest::IconPackContribution>>,
    /// Colour themes of the whole window (data; enabled extensions).
    pub color_themes: Vec<Contributed<crate::manifest::ColorThemeContribution>>,
    /// Font profiles (data; enabled extensions).
    pub typography: Vec<Contributed<crate::manifest::TypographyContribution>>,
    /// Appearance bundles (data; enabled extensions).
    pub appearance_bundles: Vec<Contributed<crate::manifest::AppearanceBundleContribution>>,
    /// Tool windows, editor tabs and status items (data; enabled
    /// extensions).
    pub views: Vec<Contributed<surfaces::ViewContribution>>,
    pub tabs: Vec<Contributed<surfaces::TabContribution>>,
    pub status_items: Vec<Contributed<surfaces::StatusItemContribution>>,
    /// Schemas and run templates (data; enabled extensions).
    pub schemas: Vec<Contributed<project_data::SchemaContribution>>,
    pub run_templates: Vec<Contributed<project_data::RunTemplateContribution>>,
    pub references: Vec<Contributed<project_data::ReferenceContribution>>,
    pub templates: Vec<Contributed<project_data::LiveTemplateContribution>>,
}

impl ActiveContributions {
    /// Whether anything here came from `extension` (the leak check after
    /// deactivation).
    pub fn mentions(&self, extension: &str) -> bool {
        let by = |id: &str| id == extension;
        self.themes.iter().any(|c| by(&c.extension_id))
            || self.languages.iter().any(|c| by(&c.extension_id))
            || self.decorations.iter().any(|c| by(&c.extension_id))
            || self.commands.iter().any(|c| by(&c.extension_id))
            || self.settings.iter().any(|c| by(&c.extension_id))
            || self.capabilities.iter().any(|c| by(&c.extension_id))
            || self.adapters.iter().any(|c| by(&c.extension_id))
            || self.keymaps.iter().any(|c| by(&c.extension_id))
            || self.icon_packs.iter().any(|c| by(&c.extension_id))
            || self.color_themes.iter().any(|c| by(&c.extension_id))
            || self.typography.iter().any(|c| by(&c.extension_id))
            || self.appearance_bundles.iter().any(|c| by(&c.extension_id))
            || self.views.iter().any(|c| by(&c.extension_id))
            || self.tabs.iter().any(|c| by(&c.extension_id))
            || self.status_items.iter().any(|c| by(&c.extension_id))
            || self.schemas.iter().any(|c| by(&c.extension_id))
            || self.run_templates.iter().any(|c| by(&c.extension_id))
            || self.references.iter().any(|c| by(&c.extension_id))
            || self.templates.iter().any(|c| by(&c.extension_id))
    }
}

/// What the user is asked before an extension may be enabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentRequest {
    pub extension: String,
    pub name: String,
    pub install: InstallId,
    /// Every permission requested, with the reasons the manifest gives.
    pub permissions: Vec<PermissionRequest>,
    /// The names not granted yet in this workspace.
    pub missing: Vec<String>,
}

#[derive(Debug, Default)]
pub struct ExtensionRegistry {
    records: Vec<ExtensionRecord>,
    /// Incremented whenever the listed or active set changes, so hosts can
    /// rebuild derived state lazily.
    generation: u64,
    installs: Installations,
    grants: Grants,
    /// The workspace grants are read for (a stable key the host chooses).
    workspace: String,
    /// Activations wait for the host to say how long registering them
    /// took.
    untimed: bool,
    /// Whether this build can run an extension's own code.
    runs_code: bool,
}

/// Why an extension with code is not used where none can run.
const NO_CODE: &str = "it has code of its own, and this Sorite does not run any";

impl ExtensionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry over the host's installation records and grants, reading
    /// grants for `workspace`.
    pub fn with_identity(mut installs: Installations, grants: Grants, workspace: &str) -> Self {
        installs.number_after(&grants);
        Self {
            installs,
            grants,
            workspace: workspace.to_owned(),
            ..Self::default()
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Say whether code of extensions can run. Without it, an extension
    /// that has some is incompatible as a whole: half of it would mislead.
    pub fn set_runs_code(&mut self, runs: bool) {
        if self.runs_code != runs {
            self.runs_code = runs;
            self.resolve();
        }
    }

    pub fn records(&self) -> &[ExtensionRecord] {
        &self.records
    }

    /// The enabled record for `id` first, else the first one.
    pub fn get(&self, id: &str) -> Option<&ExtensionRecord> {
        self.records
            .iter()
            .find(|r| r.id == id && r.is_enabled())
            .or_else(|| self.records.iter().find(|r| r.id == id))
    }

    pub fn installations(&self) -> &Installations {
        &self.installs
    }

    pub fn installations_mut(&mut self) -> &mut Installations {
        &mut self.installs
    }

    pub fn grants(&self) -> &Grants {
        &self.grants
    }

    pub fn grants_mut(&mut self) -> &mut Grants {
        &mut self.grants
    }

    pub fn workspace(&self) -> &str {
        &self.workspace
    }

    /// Read grants for another workspace from now on.
    pub fn set_workspace(&mut self, workspace: &str) {
        if self.workspace != workspace {
            self.workspace = workspace.to_owned();
            self.resolve();
        }
    }

    /// Add an extension from manifest text. Returns the recorded state.
    /// A bundled extension is built in (trusted, no consent); a user one is
    /// identified by its folder ([`Installations::identify`]).
    pub fn add(
        &mut self,
        source: ExtensionSource,
        manifest_text: &str,
        disabled: &BTreeSet<String>,
    ) -> &ExtensionRecord {
        self.add_checked(
            source,
            manifest_text,
            manifest::check(manifest_text),
            disabled,
        )
    }

    /// As [`add`](Self::add), with what [`check`] said about this
    /// very text: the caller may have checked it earlier, on another thread.
    pub fn add_checked(
        &mut self,
        source: ExtensionSource,
        manifest_text: &str,
        checked: manifest::Checked,
        disabled: &BTreeSet<String>,
    ) -> &ExtensionRecord {
        let fallback_id = match &source {
            ExtensionSource::User(path) => path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
            ExtensionSource::Bundled => "bundled".into(),
        };
        let (manifest, problems) = checked;
        let notes: Vec<String> = problems
            .iter()
            .filter(|p| p.warning)
            .map(|p| p.error.to_string())
            .collect();
        let record = match manifest {
            None => {
                let reason = problems
                    .into_iter()
                    .find(|p| !p.warning)
                    .map_or_else(|| "invalid manifest".to_owned(), |p| p.error.to_string());
                let install = match &source {
                    ExtensionSource::User(path) => self.installs.at(path).and_then(|r| {
                        ExtensionId::parse(&r.extension)
                            .ok()
                            .map(|id| InstallId::new(r.key.clone(), id))
                    }),
                    ExtensionSource::Bundled => None,
                };
                ExtensionRecord {
                    id: fallback_id,
                    manifest: None,
                    source,
                    install,
                    provenance: None,
                    state: ExtensionState::Invalid(reason.clone()),
                    lifecycle: Lifecycle::Failed,
                    notes,
                    generation: 0,
                    teardown: None,
                    history: History::default(),
                    wanted: false,
                    fixed: Some(ExtensionState::Invalid(reason)),
                }
            }
            Some(manifest) => self.record(source, manifest, notes, manifest_text, disabled),
        };
        if let Some(reason) = &record.fixed {
            log::warn!("extension `{}` not loaded: {reason:?}", record.id);
        }
        self.generation += 1;
        self.records.push(record);
        let index = self.records.len() - 1;
        self.resolve();
        &self.records[index]
    }

    fn record(
        &mut self,
        source: ExtensionSource,
        manifest: Manifest,
        notes: Vec<String>,
        text: &str,
        disabled: &BTreeSet<String>,
    ) -> ExtensionRecord {
        let id = manifest.id.clone();
        let extension = ExtensionId::parse(&id).expect("validated");
        let (install, provenance) = match &source {
            ExtensionSource::Bundled => (
                InstallId::new(format!("builtin:{id}"), extension),
                Provenance::BuiltIn,
            ),
            ExtensionSource::User(path) => {
                let digest = install::digest(text.as_bytes());
                let asked = manifest.permission_names();
                let found = self.installs.identify(path, &id, &digest, &asked);
                self.grants.retain(&found.key, &asked);
                (
                    InstallId::new(found.key, extension),
                    Provenance::Folder {
                        location: path.clone(),
                        digest,
                        signer: None,
                    },
                )
            }
        };
        let built_in_twin = self.records.iter().any(|r| r.id == id && r.is_built_in());
        let fixed = if matches!(source, ExtensionSource::User(_))
            && id.split('.').next() == Some(BUILT_IN_PUBLISHER)
        {
            Some(ExtensionState::Invalid(format!(
                "`{BUILT_IN_PUBLISHER}.*` ids belong to Sorite's own extensions"
            )))
        } else if built_in_twin
            || (matches!(source, ExtensionSource::Bundled)
                && self.records.iter().any(|r| r.id == id))
        {
            Some(ExtensionState::Invalid(format!(
                "an extension with id `{id}` is already installed"
            )))
        } else if matches!(source, ExtensionSource::Bundled) && manifest.code.is_some() {
            Some(ExtensionState::Invalid(
                "only an installed extension has code of its own".into(),
            ))
        } else if let Err(reason) = manifest.is_compatible() {
            Some(ExtensionState::Incompatible(reason))
        } else {
            None
        };
        let wanted = !disabled.contains(&id);
        ExtensionRecord {
            id,
            manifest: Some(manifest),
            source,
            install: Some(install),
            provenance: Some(provenance),
            state: ExtensionState::Disabled,
            lifecycle: Lifecycle::Installed,
            notes,
            generation: 0,
            teardown: None,
            history: History::default(),
            wanted,
            fixed,
        }
    }

    /// Recompute every record's state and move its lifecycle there. Runs
    /// after any change; bounded by the number of records (at most
    /// [`MAX_DISCOVERED`] plus the bundled ones) and
    /// [`MAX_DEPENDENCY_DEPTH`].
    fn resolve(&mut self) {
        let n = self.records.len();
        let mut target: Vec<Option<ExtensionState>> = vec![None; n];
        // Fixed outcomes, the user's choice, clashes and consent.
        let mut users_by_id: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, record) in self.records.iter().enumerate() {
            if record.fixed.is_none() && matches!(record.source, ExtensionSource::User(_)) {
                users_by_id.entry(record.id.as_str()).or_default().push(i);
            }
        }
        for (i, record) in self.records.iter().enumerate() {
            target[i] = if let Some(fixed) = &record.fixed {
                Some(fixed.clone())
            } else if !self.runs_code && record.manifest.as_ref().is_some_and(|m| m.code.is_some())
            {
                Some(ExtensionState::Incompatible(NO_CODE.into()))
            } else if !record.wanted {
                Some(ExtensionState::Disabled)
            } else if let Some(others) = users_by_id.get(record.id.as_str())
                && others.len() > 1
            {
                let places: Vec<String> = others
                    .iter()
                    .filter(|&&j| j != i)
                    .filter_map(|&j| match &self.records[j].source {
                        ExtensionSource::User(path) => Some(path.display().to_string()),
                        ExtensionSource::Bundled => None,
                    })
                    .collect();
                Some(ExtensionState::Conflict(format!(
                    "another installation declares `{}` ({}); remove one",
                    record.id,
                    places.join(", ")
                )))
            } else {
                let missing = self.missing_grants(record);
                (!missing.is_empty()).then_some(ExtensionState::NeedsConsent(missing))
            };
        }
        // `conflicts`: the extension that declares one gives way.
        let candidates: BTreeSet<&str> = (0..n)
            .filter(|&i| target[i].is_none())
            .map(|i| self.records[i].id.as_str())
            .collect();
        for (i, slot) in target.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            let manifest = self.records[i].manifest.as_ref().expect("resolved");
            if let Some(other) = manifest
                .conflicts
                .iter()
                .find(|c| candidates.contains(c.as_str()))
            {
                *slot = Some(ExtensionState::Conflict(format!(
                    "conflicts with `{other}`, which is enabled; disable one"
                )));
            }
        }
        // Cycles and depth over the requirement graph.
        let index: BTreeMap<&str, usize> = (0..n)
            .filter(|&i| target[i].is_none())
            .map(|i| (self.records[i].id.as_str(), i))
            .collect();
        for (i, slot) in target.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            if let Some(reason) = self.chain_problem(i, &index) {
                *slot = Some(ExtensionState::MissingDependency(reason));
            }
        }
        // Missing, inactive or out-of-range requirements, to a fixed point.
        loop {
            let mut changed = false;
            // Indexed: the body reads other entries of `target` while it sets this one.
            #[allow(clippy::needless_range_loop)]
            for i in 0..n {
                if target[i].is_some() {
                    continue;
                }
                let manifest = self.records[i].manifest.as_ref().expect("resolved");
                for dependency in &manifest.requires {
                    let found = self
                        .records
                        .iter()
                        .enumerate()
                        .find(|(j, r)| r.id == dependency.id && target[*j].is_none());
                    let reason = match found {
                        None => Some(format!("requires `{}`, which is not active", dependency.id)),
                        Some((_, r)) => {
                            let version = r.manifest.as_ref().expect("resolved").parsed_version();
                            (!dependency.accepts(&version)).then(|| {
                                format!(
                                    "requires `{}` {}, but {version} is installed",
                                    dependency.id,
                                    dependency.version.as_deref().unwrap_or("")
                                )
                            })
                        }
                    };
                    if let Some(reason) = reason {
                        target[i] = Some(ExtensionState::MissingDependency(reason));
                        changed = true;
                        break;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut changed = false;
        for (slot, record) in target.into_iter().zip(self.records.iter_mut()) {
            let state = slot.unwrap_or(ExtensionState::Enabled);
            let was_active = record.is_active();
            let lifecycle = match &state {
                ExtensionState::Enabled => match record.lifecycle {
                    Lifecycle::Active => Lifecycle::Active,
                    _ if record
                        .manifest
                        .as_ref()
                        .is_some_and(Manifest::activates_at_startup) =>
                    {
                        Lifecycle::Active
                    }
                    _ => Lifecycle::Inactive,
                },
                ExtensionState::Disabled => Lifecycle::Disabled,
                ExtensionState::NeedsConsent(_) => Lifecycle::Installed,
                _ => Lifecycle::Failed,
            };
            if record.state != state {
                if record.state == ExtensionState::Enabled {
                    // Its generation ends: later results of earlier work
                    // are dropped by the host.
                    record.generation += 1;
                }
                record.state = state;
                changed = true;
                note_state(record);
            }
            changed |= move_to(record, lifecycle);
            if record.is_active() && !was_active {
                self.untimed = true;
                record.history.push(EventKind::Activated, "start-up");
            }
        }
        // An active extension's requirements are active too.
        for i in 0..n {
            if self.records[i].is_active() {
                changed |= self.activate_requirements(i);
            }
        }
        if changed {
            self.generation += 1;
        }
    }

    /// A requirement cycle through `start`, or a chain deeper than
    /// [`MAX_DEPENDENCY_DEPTH`].
    fn chain_problem(&self, start: usize, index: &BTreeMap<&str, usize>) -> Option<String> {
        let mut path = vec![start];
        let mut next = vec![0usize];
        while let Some(&at) = path.last() {
            let requires = &self.records[at]
                .manifest
                .as_ref()
                .expect("resolved")
                .requires;
            let k = next.last_mut().expect("same length");
            if *k >= requires.len() {
                path.pop();
                next.pop();
                continue;
            }
            let dependency = &requires[*k].id;
            *k += 1;
            let Some(&j) = index.get(dependency.as_str()) else {
                continue;
            };
            if let Some(from) = path.iter().position(|&p| p == j) {
                if path[from] != start {
                    // A cycle further down; its members report it.
                    continue;
                }
                let names: Vec<&str> = path[from..]
                    .iter()
                    .chain(std::iter::once(&j))
                    .map(|&p| self.records[p].id.as_str())
                    .collect();
                return Some(format!("requirement cycle: {}", names.join(" → ")));
            }
            if path.len() >= MAX_DEPENDENCY_DEPTH {
                return Some(format!(
                    "requirements are nested deeper than {MAX_DEPENDENCY_DEPTH}"
                ));
            }
            path.push(j);
            next.push(0);
        }
        None
    }

    fn missing_grants(&self, record: &ExtensionRecord) -> Vec<String> {
        let (Some(manifest), Some(install)) = (&record.manifest, &record.install) else {
            return Vec::new();
        };
        if record.is_built_in() {
            return Vec::new();
        }
        let granted = self.grants.granted(install.key(), &self.workspace);
        manifest
            .permission_names()
            .into_iter()
            .filter(|p| !granted.is_some_and(|g| g.contains(p)))
            .collect()
    }

    /// Activate the enabled requirements of record `i` (dependency order).
    fn activate_requirements(&mut self, i: usize) -> bool {
        let mut changed = false;
        let dependent = self.records[i].id.clone();
        let mut stack: Vec<String> = self.records[i]
            .manifest
            .as_ref()
            .map(|m| m.requires.iter().map(|d| d.id.clone()).collect())
            .unwrap_or_default();
        let mut seen = BTreeSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) || seen.len() > MAX_DISCOVERED {
                continue;
            }
            if let Some(record) = self
                .records
                .iter_mut()
                .find(|r| r.id == id && r.is_enabled())
            {
                if move_to(record, Lifecycle::Active) {
                    changed = true;
                    self.untimed = true;
                    record
                        .history
                        .push(EventKind::Activated, &format!("required by {dependent}"));
                }
                if let Some(m) = &record.manifest {
                    stack.extend(m.requires.iter().map(|d| d.id.clone()));
                }
            }
        }
        changed
    }

    /// Activate the enabled, inactive extensions `event` wakes, with their
    /// requirements. `only` limits it to one extension (its own command).
    /// Returns the ids activated.
    pub fn activate(&mut self, event: &ActivationEvent, only: Option<&str>) -> Vec<String> {
        self.activate_caused(event, only, &BTreeSet::new()).0
    }

    /// [`Self::activate`] for an event that is itself the consequence of
    /// activating `cause` (the host's cascade): an extension in `cause`,
    /// or one whose requirements are, would be woken by its own
    /// consequence, so it is refused and returned second (EM-007, no
    /// cycles). Returns (woken, refused).
    pub fn activate_caused(
        &mut self,
        event: &ActivationEvent,
        only: Option<&str>,
        cause: &BTreeSet<String>,
    ) -> (Vec<String>, Vec<String>) {
        let mut activated = Vec::new();
        let mut refused = Vec::new();
        for i in 0..self.records.len() {
            let record = &self.records[i];
            if record.lifecycle != Lifecycle::Inactive
                || only.is_some_and(|o| o != record.id)
                || !record
                    .manifest
                    .as_ref()
                    .is_some_and(|m| m.activation_events().contains(event))
            {
                continue;
            }
            let requires_cause = record
                .manifest
                .as_ref()
                .is_some_and(|m| m.requires.iter().any(|r| cause.contains(&r.id)));
            if cause.contains(&record.id) || requires_cause {
                refused.push(record.id.clone());
                continue;
            }
            activated.push(record.id.clone());
            move_to(&mut self.records[i], Lifecycle::Active);
            self.untimed = true;
            self.records[i]
                .history
                .push(EventKind::Activated, &event.name());
            self.activate_requirements(i);
        }
        if !activated.is_empty() {
            self.generation += 1;
        }
        (activated, refused)
    }

    /// The active extensions that register behaviour (EM-007): when an
    /// activation leaves this unchanged, the host's registries are
    /// unchanged too and need no rebuild.
    pub fn active_behaviour(&self) -> Vec<&str> {
        self.records
            .iter()
            .filter(|r| r.is_active() && r.manifest.as_ref().is_some_and(Manifest::has_behaviour))
            .map(|r| r.id.as_str())
            .collect()
    }

    /// `onWorkspaceContains` paths that would wake an inactive extension
    /// (for the host's bounded check of the workspace roots).
    pub fn pending_workspace_paths(&self) -> BTreeSet<String> {
        self.records
            .iter()
            .filter(|r| r.lifecycle == Lifecycle::Inactive)
            .filter_map(|r| r.manifest.as_ref())
            .flat_map(|m| m.activation.iter())
            .filter_map(|e| match e {
                ActivationEvent::WorkspaceContains(path) => Some(path.clone()),
                _ => None,
            })
            .collect()
    }

    /// Discover `<dir>/<name>/extension.toml`. Missing directories are not an
    /// error. Per-extension failures are recorded, not returned.
    pub fn discover(&mut self, dir: &Path, disabled: &BTreeSet<String>) -> std::io::Result<usize> {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(err) => return Err(err),
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .take(MAX_DISCOVERED)
            .collect();
        paths.sort();
        let mut count = 0;
        for path in paths {
            if self.add_folder(path, disabled) {
                count += 1;
            }
        }
        Ok(count)
    }

    /// Add the extension in the folder `path`, or a record that says why it
    /// cannot be read. Whether the folder holds a manifest at all.
    pub fn add_folder(&mut self, path: PathBuf, disabled: &BTreeSet<String>) -> bool {
        let manifest_path = path.join(MANIFEST_FILE);
        if !manifest_path.is_file() {
            return false;
        }
        let text = match fs::metadata(&manifest_path) {
            Ok(meta) if meta.len() as usize > manifest::MAX_MANIFEST_BYTES => {
                Err(ManifestError::TooLarge.to_string())
            }
            _ => fs::read_to_string(&manifest_path).map_err(|e| e.to_string()),
        };
        match text {
            Ok(text) => {
                self.add(ExtensionSource::User(path), &text, disabled);
            }
            Err(message) => {
                self.generation += 1;
                let install = self.installs.at(&path).and_then(|r| {
                    ExtensionId::parse(&r.extension)
                        .ok()
                        .map(|id| InstallId::new(r.key.clone(), id))
                });
                self.records.push(ExtensionRecord {
                    id: path
                        .file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                    manifest: None,
                    source: ExtensionSource::User(path),
                    install,
                    provenance: None,
                    state: ExtensionState::Invalid(message.clone()),
                    lifecycle: Lifecycle::Failed,
                    notes: Vec::new(),
                    generation: 0,
                    teardown: None,
                    history: History::default(),
                    wanted: false,
                    fixed: Some(ExtensionState::Invalid(message)),
                });
            }
        }
        true
    }

    /// Take the record of the folder `location` out of the registry. With
    /// `forget`, its installation and every grant go too, so whatever is
    /// installed there next starts with none.
    pub fn remove_folder(&mut self, location: &Path, forget: bool) -> bool {
        let before = self.records.len();
        self.records
            .retain(|r| !matches!(&r.source, ExtensionSource::User(path) if path == location));
        if forget {
            for key in self.installs.forget(location) {
                self.grants.forget(&key);
            }
        }
        let removed = self.records.len() != before;
        if removed {
            self.generation += 1;
            self.resolve();
        }
        removed
    }

    /// Enable or disable an extension (every installation declaring `id`).
    /// Invalid and incompatible extensions cannot be enabled. Returns
    /// whether anything changed.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<bool, String> {
        let mut found = false;
        let mut changed = false;
        for record in self.records.iter_mut().filter(|r| r.id == id) {
            found = true;
            if enabled
                && let Some(ExtensionState::Invalid(reason) | ExtensionState::Incompatible(reason)) =
                    &record.fixed
            {
                return Err(format!("extension `{id}` cannot be enabled: {reason}"));
            }
            if enabled && let Some(teardown) = &record.teardown {
                return Err(if teardown.failed {
                    format!(
                        "extension `{id}` could not be disabled completely ({}); disable it again to retry",
                        teardown.reason
                    )
                } else {
                    format!(
                        "extension `{id}` is still stopping its work ({}); enable it when that ends",
                        teardown.reason
                    )
                });
            }
            if record.fixed.is_none() && record.wanted != enabled {
                record.wanted = enabled;
                changed = true;
            }
        }
        if !found {
            return Err(format!("extension `{id}` is not installed"));
        }
        if changed {
            self.generation += 1;
            self.resolve();
        }
        Ok(changed)
    }

    /// A lease on `id`'s current generation, while it is enabled.
    pub fn lease(&self, id: &str) -> Option<Lease> {
        self.records
            .iter()
            .find(|r| r.id == id && r.is_enabled())
            .map(|r| Lease {
                extension: r.id.clone(),
                generation: r.generation,
            })
    }

    /// Work under `lease` may still publish: the extension is enabled and
    /// in the same generation.
    pub fn lease_live(&self, lease: &Lease) -> bool {
        self.records
            .iter()
            .any(|r| r.id == lease.extension && r.is_enabled() && r.generation == lease.generation)
    }

    /// Record that `id`'s owned work is still ending (`failed`: it could
    /// not be ended), or clear it with `None`. Changes the status shown.
    pub fn set_teardown(&mut self, id: &str, teardown: Option<Teardown>) {
        for record in self.records.iter_mut().filter(|r| r.id == id) {
            if record.teardown != teardown {
                let (kind, reason) = match &teardown {
                    Some(t) if t.failed => (EventKind::StopFailed, t.reason.as_str()),
                    Some(t) => (EventKind::Stopping, t.reason.as_str()),
                    None => (EventKind::Stopped, "the work it owned has ended"),
                };
                record.history.push(kind, reason);
                record.teardown = teardown.clone();
                self.generation += 1;
            }
        }
    }

    /// The host registered every activation that was waiting, in one pass
    /// that took `took` (EM-014).
    pub fn time_activations(&mut self, took: Duration) {
        if !std::mem::take(&mut self.untimed) {
            return;
        }
        let mut events: Vec<&mut ExtensionEvent> = self
            .records
            .iter_mut()
            .flat_map(|r| r.history.untimed())
            .collect();
        let together = events.len();
        for event in &mut events {
            event.activation = Some(ActivationTime { took, together });
        }
    }

    /// Something `id` provides failed while it ran (the host saw it).
    pub fn note_error(&mut self, id: &str, reason: &str) {
        for record in self.records.iter_mut().filter(|r| r.id == id) {
            record.history.push(EventKind::Error, reason);
        }
    }

    /// The extensions found at start-up are resolved again as each one is
    /// added, so a requirement added later reads as a failure that was
    /// repaired: keep only what each record ended up as.
    pub fn finish_loading(&mut self) {
        for record in &mut self.records {
            let activated = record
                .history
                .iter()
                .next_back()
                .filter(|e| e.kind == EventKind::Activated)
                .map(|e| e.reason.clone());
            record.history.clear();
            if let Some(reason) = activated {
                record.history.push(EventKind::Activated, &reason);
            } else if !matches!(
                record.state,
                ExtensionState::Enabled | ExtensionState::Disabled
            ) {
                note_state(record);
            }
        }
    }

    /// The enabled extensions that require `id`, directly or not, in
    /// dependency order (nearest first).
    pub fn dependents_of(&self, id: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut frontier = vec![id.to_owned()];
        while let Some(next) = frontier.pop() {
            for record in self.records.iter().filter(|r| r.is_enabled()) {
                let requires = record
                    .manifest
                    .as_ref()
                    .is_some_and(|m| m.requires.iter().any(|d| d.id == next));
                if requires && record.id != id && !out.contains(&record.id) {
                    out.push(record.id.clone());
                    frontier.push(record.id.clone());
                }
            }
        }
        out
    }

    /// What the user must approve before `id` may be enabled here, if
    /// anything.
    pub fn consent_request(&self, id: &str) -> Option<ConsentRequest> {
        let record = self
            .records
            .iter()
            .find(|r| r.id == id && matches!(r.state, ExtensionState::NeedsConsent(_)))?;
        let ExtensionState::NeedsConsent(missing) = &record.state else {
            return None;
        };
        let manifest = record.manifest.as_ref()?;
        Some(ConsentRequest {
            extension: id.to_owned(),
            name: manifest.name.clone(),
            install: record.install.clone()?,
            permissions: manifest.permissions.clone(),
            missing: missing.clone(),
        })
    }

    /// What the user must approve before a built-in extension may start the
    /// programs it declares, if they did not here. The extension itself
    /// works without them, so its state does not wait for this.
    pub fn program_request(&self, id: &str) -> Option<ConsentRequest> {
        let record = self
            .records
            .iter()
            .find(|r| r.id == id && r.is_built_in() && r.is_enabled())?;
        let (manifest, install) = (record.manifest.as_ref()?, record.install.as_ref()?);
        let granted = self.grants.granted(install.key(), &self.workspace);
        let approved = self.grants.approvals(install.key(), &self.workspace);
        let missing: BTreeSet<String> = manifest
            .contributes
            .adapters
            .iter()
            .filter(|a| {
                let needed = a.kind.permission().name();
                !granted.is_some_and(|g| g.contains(&needed))
                    || !approved.iter().any(|p| p.adapter == a.id)
            })
            .map(|a| a.kind.permission().name())
            .collect();
        (!missing.is_empty()).then(|| ConsentRequest {
            extension: id.to_owned(),
            name: manifest.name.clone(),
            install: install.clone(),
            permissions: manifest.permissions.clone(),
            missing: missing.into_iter().collect(),
        })
    }

    /// Record the user's consent for `install` in this workspace: every
    /// permission its manifest asks for. Only the host calls this, after
    /// the user approved the request in a native prompt.
    pub fn grant(&mut self, install: &InstallId) -> Result<(), String> {
        let record = self
            .records
            .iter()
            .find(|r| r.install.as_ref() == Some(install) && r.manifest.is_some())
            .ok_or_else(|| format!("{install} is not installed"))?;
        let asked = record
            .manifest
            .as_ref()
            .expect("checked")
            .permission_names();
        let workspace = self.workspace.clone();
        self.grants.grant(install.key(), &workspace, asked);
        self.resolve();
        Ok(())
    }

    /// Withdraw the grants of `install` in this workspace.
    pub fn revoke(&mut self, install: &InstallId) {
        let workspace = self.workspace.clone();
        self.grants.revoke(install.key(), &workspace);
        self.resolve();
    }

    /// The installation enabled under `id`.
    pub fn install_of(&self, id: &str) -> Option<&InstallId> {
        self.records
            .iter()
            .find(|r| r.id == id && r.is_enabled())
            .and_then(|r| r.install.as_ref())
    }

    /// Whether the user's grants let `install` make a call of `class` in
    /// this workspace. Built-in extensions hold what their manifest asks
    /// for; any enabled extension may observe events.
    pub fn permits(&self, install: &InstallId, class: AccessClass) -> bool {
        let Some(record) = self.records.iter().find(|r| {
            r.install.as_ref() == Some(install) && r.is_enabled() && r.manifest.is_some()
        }) else {
            return false;
        };
        if class == AccessClass::Event {
            return true;
        }
        let manifest = record.manifest.as_ref().expect("checked");
        let granted = if record.is_built_in() {
            None
        } else {
            match self.grants.granted(install.key(), &self.workspace) {
                Some(granted) => Some(granted),
                None => return false,
            }
        };
        manifest.permissions.iter().any(|request| {
            request.permission.class() == Some(class)
                && granted.is_none_or(|g| g.contains(&request.permission.name()))
        })
    }

    /// Contributions of enabled extensions (see [`ActiveContributions`]).
    pub fn active_contributions(&self) -> ActiveContributions {
        let mut out = ActiveContributions::default();
        for record in self.records.iter().filter(|r| r.is_enabled()) {
            let Some(manifest) = &record.manifest else {
                continue;
            };
            let wrap = |item| Contributed {
                extension_id: record.id.clone(),
                item,
            };
            let c = &manifest.contributes;
            out.themes.extend(c.themes.iter().cloned().map(wrap));
            out.languages
                .extend(c.languages.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.commands
                .extend(c.commands.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.settings
                .extend(c.settings.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.keymaps
                .extend(c.keymaps.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.views
                .extend(c.views.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.tabs
                .extend(c.tabs.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.status_items
                .extend(c.status_items.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.schemas
                .extend(c.schemas.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.run_templates
                .extend(c.run_templates.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.references
                .extend(c.references.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.templates
                .extend(c.templates.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.icon_packs
                .extend(c.icon_packs.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.typography
                .extend(c.typography.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            out.appearance_bundles
                .extend(
                    c.appearance_bundles
                        .iter()
                        .cloned()
                        .map(|item| Contributed {
                            extension_id: record.id.clone(),
                            item,
                        }),
                );
            out.color_themes
                .extend(c.color_themes.iter().cloned().map(|item| Contributed {
                    extension_id: record.id.clone(),
                    item,
                }));
            // Language providers are detection data (EM-007): project
            // discovery and tasks work before the extension activates.
            out.capabilities
                .extend(
                    manifest
                        .language_bindings()
                        .into_iter()
                        .map(|item| Contributed {
                            extension_id: record.id.clone(),
                            item,
                        }),
                );
            if record.is_active() {
                out.adapters
                    .extend(c.adapters.iter().cloned().map(|item| Contributed {
                        extension_id: record.id.clone(),
                        item,
                    }));
                out.decorations
                    .extend(c.decorations.iter().cloned().map(|item| Contributed {
                        extension_id: record.id.clone(),
                        item,
                    }));
                out.capabilities
                    .extend(
                        manifest
                            .declared_capability_bindings()
                            .into_iter()
                            .map(|item| Contributed {
                                extension_id: record.id.clone(),
                                item,
                            }),
                    );
            }
        }
        out
    }
}

/// Record the state a record was just given.
fn note_state(record: &mut ExtensionRecord) {
    let (kind, reason) = match &record.state {
        // One that starts at once is recorded as activated instead.
        ExtensionState::Enabled
            if record
                .manifest
                .as_ref()
                .is_some_and(Manifest::activates_at_startup) =>
        {
            return;
        }
        ExtensionState::Enabled => (
            EventKind::Enabled,
            "waiting for an activation event".to_owned(),
        ),
        ExtensionState::Disabled => (EventKind::Disabled, "turned off".to_owned()),
        ExtensionState::NeedsConsent(missing) => {
            (EventKind::AwaitingPermissions, missing.join(", "))
        }
        ExtensionState::Invalid(why)
        | ExtensionState::Incompatible(why)
        | ExtensionState::Conflict(why)
        | ExtensionState::MissingDependency(why) => (EventKind::Failed, why.clone()),
    };
    record.history.push(kind, &reason);
}

/// Move a record along its lifecycle route; whether it moved.
fn move_to(record: &mut ExtensionRecord, to: Lifecycle) -> bool {
    let route = record.lifecycle.route(to);
    for step in &route {
        record.lifecycle = record
            .lifecycle
            .step(*step)
            .expect("lifecycle routes use allowed steps");
    }
    !route.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(id: &str, engine: &str) -> String {
        format!(
            r#"
manifest_version = 1
id = "{id}"
name = "Test"
version = "0.1.0"
engine = "{engine}"

[[contributes.commands]]
id = "hello"
title = "Say hello"
action = {{ insert_text = "hello" }}
"#
        )
    }

    #[test]
    fn registers_selects_and_toggles_contributions() {
        let mut registry = ExtensionRegistry::new();
        let none = BTreeSet::new();
        registry.add(ExtensionSource::Bundled, &manifest("a.one", "^0.1"), &none);
        registry.add(ExtensionSource::Bundled, &manifest("a.two", "^0.1"), &none);
        let contributions = registry.active_contributions();
        let ids: Vec<_> = contributions
            .commands
            .iter()
            .map(|c| c.qualified_id(&c.item.id))
            .collect();
        assert_eq!(ids, ["a.one/hello", "a.two/hello"]);

        let generation = registry.generation();
        assert_eq!(registry.set_enabled("a.one", false), Ok(true));
        assert!(registry.generation() > generation);
        assert_eq!(registry.set_enabled("a.one", false), Ok(false));
        assert_eq!(registry.active_contributions().commands.len(), 1);
        assert_eq!(registry.set_enabled("a.one", true), Ok(true));
        assert_eq!(registry.active_contributions().commands.len(), 2);
    }

    #[test]
    fn incompatible_invalid_duplicate_and_disabled_records() {
        let mut registry = ExtensionRegistry::new();
        let disabled: BTreeSet<String> = ["a.off".to_owned()].into();
        registry.add(
            ExtensionSource::Bundled,
            &manifest("a.ok", "^0.1"),
            &disabled,
        );
        let state = registry
            .add(
                ExtensionSource::Bundled,
                &manifest("a.future", "^9"),
                &disabled,
            )
            .state
            .clone();
        assert!(matches!(state, ExtensionState::Incompatible(_)));
        let state = registry
            .add(
                ExtensionSource::Bundled,
                &manifest("a.ok", "^0.1"),
                &disabled,
            )
            .state
            .clone();
        assert!(matches!(state, ExtensionState::Invalid(ref m) if m.contains("already installed")));
        let state = registry
            .add(ExtensionSource::Bundled, "not toml [", &disabled)
            .state
            .clone();
        assert!(matches!(state, ExtensionState::Invalid(_)));
        assert_eq!(
            registry
                .add(
                    ExtensionSource::Bundled,
                    &manifest("a.off", "^0.1"),
                    &disabled
                )
                .state,
            ExtensionState::Disabled
        );
        assert!(registry.set_enabled("a.future", true).is_err());
        assert_eq!(registry.active_contributions().commands.len(), 1);
    }

    #[test]
    fn discovers_user_extensions_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in [
            ("good", manifest("user.good", "^0.1")),
            ("bad", "garbage".to_owned()),
        ] {
            let ext = dir.path().join(name);
            fs::create_dir(&ext).unwrap();
            fs::write(ext.join(MANIFEST_FILE), text).unwrap();
        }
        fs::create_dir(dir.path().join("empty")).unwrap();
        let mut registry = ExtensionRegistry::new();
        assert_eq!(registry.discover(dir.path(), &BTreeSet::new()).unwrap(), 2);
        assert!(registry.get("user.good").unwrap().is_active());
        assert!(matches!(
            registry.get("bad").unwrap().state,
            ExtensionState::Invalid(_)
        ));
        assert_eq!(
            registry
                .discover(&dir.path().join("missing"), &BTreeSet::new())
                .unwrap(),
            0
        );
    }

    #[test]
    fn dependencies_gate_activation_and_follow_toggles() {
        let v2 = |id: &str, requires: &str| {
            format!(
                "manifest_version = 2\nid = \"{id}\"\nname = \"T\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\nrequires = [{requires}]\n"
            )
        };
        let mut registry = ExtensionRegistry::new();
        let none = BTreeSet::new();
        // Added before its dependency: waits, then activates.
        let state = registry
            .add(ExtensionSource::Bundled, &v2("a.top", "\"a.base\""), &none)
            .state
            .clone();
        assert!(
            matches!(state, ExtensionState::MissingDependency(_)),
            "{state:?}"
        );
        registry.add(ExtensionSource::Bundled, &v2("a.base", ""), &none);
        assert!(registry.get("a.top").unwrap().is_active());
        // Disabling the dependency deactivates the dependant; re-enabling restores it.
        assert_eq!(registry.set_enabled("a.base", false), Ok(true));
        assert!(matches!(
            registry.get("a.top").unwrap().state,
            ExtensionState::MissingDependency(_)
        ));
        assert_eq!(registry.set_enabled("a.base", true), Ok(true));
        assert!(registry.get("a.top").unwrap().is_active());
        // A user can still disable a waiting extension.
        assert_eq!(registry.set_enabled("a.base", false), Ok(true));
        assert_eq!(registry.set_enabled("a.top", false), Ok(true));
        assert_eq!(
            registry.get("a.top").unwrap().state,
            ExtensionState::Disabled
        );
        // Unknown dependency.
        let state = registry
            .add(
                ExtensionSource::Bundled,
                &v2("a.lone", "\"a.nowhere\""),
                &none,
            )
            .state
            .clone();
        assert!(
            matches!(state, ExtensionState::MissingDependency(ref m) if m.contains("a.nowhere"))
        );
    }

    fn kinds(registry: &ExtensionRegistry, id: &str) -> Vec<EventKind> {
        let record = registry.get(id).unwrap();
        record.history.iter().map(|e| e.kind).collect()
    }

    /// EM-014: every transition leaves one event saying why.
    #[test]
    fn transitions_are_recorded_with_their_reason() {
        let v5 = |id: &str, more: &str| {
            format!(
                "manifest_version = 5\nid = \"{id}\"\nname = \"T\"\nversion = \"0.1.0\"\n{more}\n[host]\napi = \"^0.1\"\n"
            )
        };
        let none = BTreeSet::new();
        let mut registry = ExtensionRegistry::new();
        let lazy = "activation = [\"onLanguage:x\"]\nrequires = [\"a.base\"]\n";
        registry.add(ExtensionSource::Bundled, &v5("a.top", lazy), &none);
        registry.add(
            ExtensionSource::Bundled,
            &v5("a.base", "activation = [\"onLanguage:y\"]\n"),
            &none,
        );
        registry.add(
            ExtensionSource::Bundled,
            &v5("a.auto", "activation = [\"onStartup\"]\n"),
            &none,
        );
        registry.add(
            ExtensionSource::Bundled,
            &v5("a.lone", "requires = [\"a.nowhere\"]\n"),
            &none,
        );
        registry.finish_loading();
        // The requirement that was added later is not kept as a failure.
        assert_eq!(kinds(&registry, "a.top"), []);
        assert_eq!(kinds(&registry, "a.auto"), [EventKind::Activated]);
        assert_eq!(kinds(&registry, "a.lone"), [EventKind::Failed]);
        registry.time_activations(Duration::from_millis(3));
        let auto = registry
            .get("a.auto")
            .unwrap()
            .history
            .iter()
            .next()
            .unwrap();
        assert_eq!(auto.reason, "start-up");
        assert_eq!(auto.activation.unwrap().together, 1);

        registry.activate(&ActivationEvent::Language("x".into()), None);
        registry.time_activations(Duration::from_millis(5));
        for (id, reason) in [("a.top", "onLanguage:x"), ("a.base", "required by a.top")] {
            let record = registry.get(id).unwrap();
            let event = record.history.iter().next_back().unwrap();
            assert_eq!(event.kind, EventKind::Activated, "{id}");
            assert_eq!(event.reason, reason);
            let time = event.activation.unwrap();
            assert_eq!((time.took, time.together), (Duration::from_millis(5), 2));
        }
        // A later pass changes no earlier time.
        registry.time_activations(Duration::from_secs(9));
        let base = registry
            .get("a.base")
            .unwrap()
            .history
            .iter()
            .next()
            .unwrap();
        assert_eq!(base.activation.unwrap().took, Duration::from_millis(5));

        registry.set_enabled("a.base", false).unwrap();
        let top = registry.get("a.top").unwrap().history.iter().next_back();
        assert_eq!(top.unwrap().kind, EventKind::Failed);
        assert!(top.unwrap().reason.contains("a.base"));
        let stopping = |failed| {
            Some(Teardown {
                reason: "1 run".into(),
                failed,
                started: std::time::Instant::now(),
            })
        };
        registry.set_teardown("a.base", stopping(false));
        registry.set_teardown("a.base", stopping(true));
        registry.set_teardown("a.base", None);
        registry.set_enabled("a.base", true).unwrap();
        assert_eq!(
            kinds(&registry, "a.base"),
            [
                EventKind::Activated,
                EventKind::Disabled,
                EventKind::Stopping,
                EventKind::StopFailed,
                EventKind::Stopped,
                EventKind::Enabled,
            ]
        );
    }

    /// EM-014: sixteen events, the rest counted; repeats and long text do
    /// not grow it.
    #[test]
    fn the_history_is_bounded() {
        let mut registry = ExtensionRegistry::new();
        registry.add(
            ExtensionSource::Bundled,
            &manifest("a.b", "^0.1"),
            &BTreeSet::new(),
        );
        registry.finish_loading();
        for _ in 0..1000 {
            registry.note_error("a.b", &"e".repeat(5000));
        }
        let history = &registry.get("a.b").unwrap().history;
        let last = history.iter().next_back().unwrap();
        assert_eq!(last.times, 1000);
        assert_eq!(last.reason.len(), history::MAX_REASON);
        let before = history.len();
        for i in 0..40 {
            registry.note_error("a.b", &format!("error {i}"));
        }
        let history = &registry.get("a.b").unwrap().history;
        assert_eq!(history.len(), history::MAX_EVENTS);
        assert_eq!(
            history.dropped() as usize,
            before + 40 - history::MAX_EVENTS
        );
        assert_eq!(history.iter().next_back().unwrap().reason, "error 39");
    }
}
