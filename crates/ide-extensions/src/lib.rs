//! Extension contracts: manifests, discovery, compatibility, enablement and
//! the registry of active contributions.
//!
//! # Lifecycle
//!
//! `discovered → validated → compatible? → enabled? → active`
//!
//! An extension whose manifest fails validation is recorded as
//! [`ExtensionState::Invalid`]; one whose `engine` requirement does not match
//! [`EXTENSION_API_VERSION`] is [`ExtensionState::Incompatible`]. Only
//! enabled, compatible extensions contribute. Manifest format 1 is
//! declarative, so "activation" means the host registers the contributions;
//! no extension code runs. See the extension ADR for the planned
//! out-of-process runtime.
//!
//! Extensions are only discovered from bundled data and the user's
//! extension directory, never from the opened workspace.

pub mod contracts;
mod manifest;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub use manifest::{
    COMMAND_ICONS, CapabilityContribution, CommandAction, CommandContext, CommandContribution,
    Contributes, DecorationContribution, DecorationStyle, EXTENSION_API_VERSION,
    LanguageContribution, MANIFEST_FORMAT, MAX_COMMAND_CATEGORY, MAX_COMMAND_DESCRIPTION,
    MAX_CONTRIBUTIONS_PER_KIND, MAX_REQUIRES, MIN_MANIFEST_FORMAT, Manifest, ManifestError,
    MenuLocation, ProviderRefs, SettingContribution, SettingValue, ThemeContribution, ThemeKind,
};

pub const MANIFEST_FILE: &str = "extension.toml";

/// Upper bound on extensions read from one directory.
pub const MAX_DISCOVERED: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtensionSource {
    /// Shipped inside the application binary.
    Bundled,
    /// Installed by the user in their extension directory.
    User(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtensionState {
    Enabled,
    Disabled,
    /// Enabled by the user, but a required extension is not active.
    MissingDependency(String),
    Incompatible(String),
    Invalid(String),
}

#[derive(Debug, Clone)]
pub struct ExtensionRecord {
    /// Extension id, or the directory name when the manifest was unreadable.
    pub id: String,
    pub manifest: Option<Manifest>,
    pub source: ExtensionSource,
    pub state: ExtensionState,
}

impl ExtensionRecord {
    pub fn is_active(&self) -> bool {
        self.state == ExtensionState::Enabled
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

/// All contributions of active extensions, in deterministic order.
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
}

#[derive(Debug, Default)]
pub struct ExtensionRegistry {
    records: Vec<ExtensionRecord>,
    /// Incremented whenever the active set changes, so hosts can rebuild
    /// derived state lazily.
    generation: u64,
}

impl ExtensionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn records(&self) -> &[ExtensionRecord] {
        &self.records
    }

    pub fn get(&self, id: &str) -> Option<&ExtensionRecord> {
        self.records.iter().find(|r| r.id == id)
    }

    /// Add an extension from manifest text. Returns the recorded state.
    /// Duplicate ids are rejected: the first registration wins.
    pub fn add(
        &mut self,
        source: ExtensionSource,
        manifest_text: &str,
        disabled: &BTreeSet<String>,
    ) -> &ExtensionRecord {
        let fallback_id = match &source {
            ExtensionSource::User(path) => path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
            ExtensionSource::Bundled => "bundled".into(),
        };
        let record = match Manifest::parse(manifest_text) {
            Err(err) => ExtensionRecord {
                id: fallback_id,
                manifest: None,
                source,
                state: ExtensionState::Invalid(err.to_string()),
            },
            Ok(manifest) => {
                let id = manifest.id.clone();
                let state = if self.get(&id).is_some() {
                    ExtensionState::Invalid(format!(
                        "an extension with id `{id}` is already installed"
                    ))
                } else if let Err(reason) = manifest.is_compatible() {
                    ExtensionState::Incompatible(reason)
                } else if disabled.contains(&id) {
                    ExtensionState::Disabled
                } else {
                    ExtensionState::Enabled
                };
                ExtensionRecord {
                    id,
                    manifest: Some(manifest),
                    source,
                    state,
                }
            }
        };
        if let ExtensionState::Invalid(reason) | ExtensionState::Incompatible(reason) =
            &record.state
        {
            log::warn!("extension `{}` not loaded: {reason}", record.id);
        }
        self.generation += 1;
        let id = record.id.clone();
        self.records.push(record);
        self.resolve_dependencies();
        // Duplicate ids keep the first record; return the one just added.
        self.records
            .iter()
            .rev()
            .find(|r| r.id == id)
            .expect("just pushed")
    }

    /// Recompute which user-enabled extensions can be active: an extension
    /// is active only when every extension it `requires` is active.
    fn resolve_dependencies(&mut self) {
        let wanted = |state: &ExtensionState| {
            matches!(
                state,
                ExtensionState::Enabled | ExtensionState::MissingDependency(_)
            )
        };
        let mut active: BTreeSet<String> = self
            .records
            .iter()
            .filter(|r| wanted(&r.state))
            .map(|r| r.id.clone())
            .collect();
        let mut missing: std::collections::BTreeMap<String, String> = Default::default();
        loop {
            let before = active.len();
            for record in &self.records {
                let Some(manifest) = &record.manifest else {
                    continue;
                };
                if !active.contains(&record.id) {
                    continue;
                }
                if let Some(dependency) = manifest.requires.iter().find(|d| !active.contains(*d)) {
                    missing.insert(
                        record.id.clone(),
                        format!("requires `{dependency}`, which is not active"),
                    );
                    active.remove(&record.id);
                }
            }
            if active.len() == before {
                break;
            }
        }
        let mut changed = false;
        for record in &mut self.records {
            if !wanted(&record.state) {
                continue;
            }
            let state = match missing.get(&record.id) {
                Some(reason) if !active.contains(&record.id) => {
                    ExtensionState::MissingDependency(reason.clone())
                }
                _ => ExtensionState::Enabled,
            };
            if record.state != state {
                record.state = state;
                changed = true;
            }
        }
        if changed {
            self.generation += 1;
        }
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
            let manifest_path = path.join(MANIFEST_FILE);
            if !manifest_path.is_file() {
                continue;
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
                    self.records.push(ExtensionRecord {
                        id: path
                            .file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                        manifest: None,
                        source: ExtensionSource::User(path),
                        state: ExtensionState::Invalid(message),
                    });
                }
            }
            count += 1;
        }
        Ok(count)
    }

    /// Enable or disable an extension. Invalid and incompatible extensions
    /// cannot be enabled. Returns whether the state changed.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<bool, String> {
        let record = self
            .records
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| format!("extension `{id}` is not installed"))?;
        let target = match (&record.state, enabled) {
            (ExtensionState::Invalid(reason) | ExtensionState::Incompatible(reason), true) => {
                return Err(format!("extension `{id}` cannot be enabled: {reason}"));
            }
            (ExtensionState::Enabled | ExtensionState::MissingDependency(_), true)
            | (ExtensionState::Disabled, false) => {
                return Ok(false);
            }
            (_, true) => ExtensionState::Enabled,
            (_, false) => match &record.state {
                ExtensionState::Enabled | ExtensionState::MissingDependency(_) => {
                    ExtensionState::Disabled
                }
                other => other.clone(),
            },
        };
        let changed = record.state != target;
        record.state = target;
        if changed {
            self.generation += 1;
            self.resolve_dependencies();
        }
        Ok(changed)
    }

    /// Contributions of all active extensions.
    pub fn active_contributions(&self) -> ActiveContributions {
        let mut out = ActiveContributions::default();
        for record in self.records.iter().filter(|r| r.is_active()) {
            let Some(manifest) = &record.manifest else {
                continue;
            };
            let wrap = |extension_id: &str| extension_id.to_owned();
            let c = &manifest.contributes;
            out.themes
                .extend(c.themes.iter().cloned().map(|item| Contributed {
                    extension_id: wrap(&record.id),
                    item,
                }));
            out.languages
                .extend(c.languages.iter().cloned().map(|item| Contributed {
                    extension_id: wrap(&record.id),
                    item,
                }));
            out.decorations
                .extend(c.decorations.iter().cloned().map(|item| Contributed {
                    extension_id: wrap(&record.id),
                    item,
                }));
            out.commands
                .extend(c.commands.iter().cloned().map(|item| Contributed {
                    extension_id: wrap(&record.id),
                    item,
                }));
            out.settings
                .extend(c.settings.iter().cloned().map(|item| Contributed {
                    extension_id: wrap(&record.id),
                    item,
                }));
            out.capabilities
                .extend(
                    manifest
                        .capability_bindings()
                        .into_iter()
                        .map(|item| Contributed {
                            extension_id: wrap(&record.id),
                            item,
                        }),
                );
        }
        out
    }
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
}
