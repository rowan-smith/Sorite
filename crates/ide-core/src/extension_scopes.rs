//! Global and workspace extension enablement (EM-012, ADR 0072).
//!
//! Preferences are layered: the built-in default, then the active
//! profile, then the person's global choice, then their choice for the
//! open workspace. Every layer lives in the person's own settings file;
//! nothing is read from workspace files, so a cloned repository cannot
//! enable anything. Restrictions (an invalid or incompatible package, a
//! clash, permissions not granted in this workspace) are applied by the
//! registry after the preference and are never overridden by it;
//! requirements resolve last, so a dependent whose requirement is off in
//! this workspace reports the missing dependency.
//!
//! The workspace key is the one grants use
//! ([`Ide::extension_workspace_key`]). Switching workspaces applies the
//! new set without a restart: extensions the new workspace turns off are
//! disabled through the same ordered disable as the Extensions view
//! (EM-008), without recording a preference.

use crate::Ide;
use crate::config::{
    DEFAULT_DISABLED_EXTENSIONS, MAX_WORKSPACE_EXTENSION_IDS, MAX_WORKSPACE_PREFERENCES,
};
use crate::extension_disable::{
    DisableChoice, DisableError, DisableOutcome, DisablePlan, OperationKind,
};

/// How many stopped operations a workspace switch names.
const MAX_NAMED_OPERATIONS: usize = 3;

/// Where a preference is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnablementScope {
    /// Every workspace without its own preference.
    Global,
    /// The open workspace only.
    Workspace,
}

/// The layer that decided whether an extension is wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EnablementLayer {
    /// On, or off for the bundled extensions that start off.
    Default,
    /// Off in the active profile.
    Profile,
    Global,
    Workspace,
}

impl EnablementLayer {
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Profile => "profile",
            Self::Global => "all workspaces",
            Self::Workspace => "this workspace",
        }
    }
}

/// One extension's effective enablement and what decided it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionEnablement {
    pub extension: String,
    /// The preference after every layer.
    pub wanted: bool,
    pub decided_by: EnablementLayer,
    /// The default and profile layers alone.
    pub default: bool,
    pub global: Option<bool>,
    pub workspace: Option<bool>,
    /// A workspace is open (workspace preferences can be set).
    pub has_workspace: bool,
    /// The registry's state after restrictions and dependencies.
    pub status: ide_extensions::Status,
    /// Why it is not enabled although wanted (a restriction or a missing
    /// requirement), or why it cannot be enabled.
    pub restriction: Option<String>,
}

impl Ide {
    /// The default and profile layers for `id`.
    fn default_enablement(&self, id: &str) -> (bool, EnablementLayer) {
        if self.profile.extensions.disabled.iter().any(|d| d == id) {
            (false, EnablementLayer::Profile)
        } else {
            (
                !DEFAULT_DISABLED_EXTENSIONS.contains(&id),
                EnablementLayer::Default,
            )
        }
    }

    /// Whether `id` is wanted in the open workspace, and which layer
    /// decided it.
    pub(crate) fn preferred_enablement(&self, id: &str) -> (bool, EnablementLayer) {
        let key = self.extension_workspace_key();
        if let Some(on) = self.settings.workspace_extension_preference(&key, id) {
            (on, EnablementLayer::Workspace)
        } else if let Some(on) = self.settings.global_extension_preference(id) {
            (on, EnablementLayer::Global)
        } else {
            self.default_enablement(id)
        }
    }

    /// `id`'s effective enablement (EM-012), or `None` if not installed.
    pub fn extension_enablement(&self, id: &str) -> Option<ExtensionEnablement> {
        let record = self.extensions.get(id)?;
        let key = self.extension_workspace_key();
        let (wanted, decided_by) = self.preferred_enablement(id);
        let shown = record.status();
        let restriction = (!shown.status.is_enabled()
            && shown.status != ide_extensions::Status::Disabled)
            .then(|| {
                shown
                    .reason
                    .clone()
                    .unwrap_or_else(|| shown.status.label().to_owned())
            });
        Some(ExtensionEnablement {
            extension: id.to_owned(),
            wanted,
            decided_by,
            default: self.default_enablement(id).0,
            global: self.settings.global_extension_preference(id),
            workspace: self.settings.workspace_extension_preference(&key, id),
            has_workspace: !key.is_empty(),
            status: shown.status,
            restriction,
        })
    }

    /// Keep `value` as `id`'s preference in `scope` (`None` clears it) in
    /// the settings, without applying it. Bounded: refuses a new
    /// workspace past [`MAX_WORKSPACE_PREFERENCES`] and a new id past
    /// [`MAX_WORKSPACE_EXTENSION_IDS`].
    fn store_preference(
        &mut self,
        scope: EnablementScope,
        id: &str,
        value: Option<bool>,
    ) -> Result<(), String> {
        match scope {
            EnablementScope::Global => {
                let settings = &mut self.settings;
                settings.enabled_extensions.remove(id);
                settings.disabled_extensions.remove(id);
                match value {
                    Some(true) => {
                        settings.enabled_extensions.insert(id.to_owned());
                    }
                    Some(false) => {
                        settings.disabled_extensions.insert(id.to_owned());
                    }
                    None => {}
                }
            }
            EnablementScope::Workspace => {
                let key = self.extension_workspace_key();
                if key.is_empty() {
                    return Err(
                        "open a folder first: workspace preferences are kept per workspace".into(),
                    );
                }
                let map = &mut self.settings.workspace_extensions;
                if value.is_some()
                    && !map.contains_key(&key)
                    && map.len() >= MAX_WORKSPACE_PREFERENCES
                {
                    return Err(format!(
                        "extension preferences are kept for at most {MAX_WORKSPACE_PREFERENCES} workspaces; clear one first"
                    ));
                }
                let entry = map.entry(key.clone()).or_default();
                if value.is_some()
                    && entry.preference(id).is_none()
                    && entry.enabled.len() + entry.disabled.len() >= MAX_WORKSPACE_EXTENSION_IDS
                {
                    return Err(format!(
                        "at most {MAX_WORKSPACE_EXTENSION_IDS} extensions have a preference in one workspace"
                    ));
                }
                entry.enabled.remove(id);
                entry.disabled.remove(id);
                match value {
                    Some(true) => {
                        entry.enabled.insert(id.to_owned());
                    }
                    Some(false) => {
                        entry.disabled.insert(id.to_owned());
                    }
                    None => {}
                }
                if entry.is_empty() {
                    map.remove(&key);
                }
            }
        }
        Ok(())
    }

    /// Keep the person's choice made with the Enable and Disable buttons
    /// (not persisted here) in the scope that decides `id` now: the
    /// workspace when it has a preference, else globally. A global enable
    /// is kept only where a lower layer would otherwise disable it.
    pub(crate) fn record_enablement(&mut self, id: &str, enabled: bool) {
        let key = self.extension_workspace_key();
        let scope = if self
            .settings
            .workspace_extension_preference(&key, id)
            .is_some()
        {
            EnablementScope::Workspace
        } else {
            EnablementScope::Global
        };
        let value = match scope {
            EnablementScope::Global if enabled && self.default_enablement(id).0 => None,
            _ => Some(enabled),
        };
        if let Err(err) = self.store_preference(scope, id, value) {
            self.notices.push(crate::Notice::Warning(err));
        }
    }

    /// Set or clear `id`'s preference in `scope` (EM-012) and apply the
    /// result to the open workspace. Turning it off goes through the
    /// disable plan (EM-008): when that would stop work or disable
    /// dependents the person has not confirmed in `choice`, nothing
    /// changes and the plan is returned. Dependents disabled with it get
    /// the same preference in the same scope. A restriction is not
    /// lifted by a preference: the preference is kept and the registry
    /// reports why the extension is not enabled. `Some` when it disabled
    /// the extension, with what the disable did.
    pub fn set_extension_preference(
        &mut self,
        id: &str,
        scope: EnablementScope,
        value: Option<bool>,
        choice: DisableChoice,
    ) -> Result<Option<DisableOutcome>, DisableError> {
        let Some(record) = self.extensions.get(id) else {
            return Err(DisableError::Refused(format!(
                "extension `{id}` is not installed"
            )));
        };
        if value == Some(true)
            && let ide_extensions::ExtensionState::Invalid(reason)
            | ide_extensions::ExtensionState::Incompatible(reason) = &record.state
        {
            return Err(DisableError::Refused(format!(
                "extension `{id}` cannot be enabled: {reason}"
            )));
        }
        let was = record.wanted();
        let before = self.settings.clone();
        self.store_preference(scope, id, value)
            .map_err(DisableError::Refused)?;
        let (wanted, _) = self.preferred_enablement(id);
        let outcome = match (was, wanted) {
            (true, false) => {
                let plan = match self.extension_disable_plan(id) {
                    Ok(plan) => plan,
                    Err(err) => {
                        self.settings = before;
                        return Err(DisableError::Refused(err));
                    }
                };
                if (!plan.dependents.is_empty() && !choice.disable_dependents)
                    || (!plan.operations.is_empty() && !choice.stop_operations)
                {
                    self.settings = before;
                    return Err(DisableError::NeedsConfirmation(Box::new(plan)));
                }
                if choice.disable_dependents {
                    for dependent in &plan.dependents {
                        if let Err(err) = self.store_preference(scope, dependent, Some(false)) {
                            self.settings = before;
                            return Err(DisableError::Refused(err));
                        }
                    }
                }
                Some(
                    self.apply_disable(&plan, choice.disable_dependents, false)
                        .map_err(DisableError::Refused)?,
                )
            }
            (false, true) => match self.extensions.set_enabled(id, true) {
                Ok(_) => {
                    self.extensions_changed();
                    None
                }
                Err(err) => {
                    self.settings = before;
                    return Err(DisableError::Refused(err));
                }
            },
            _ => None,
        };
        self.persist_settings();
        self.mark(crate::invalidations::Invalidation::Extensions);
        Ok(outcome)
    }

    /// Bring every extension to its preference for the open workspace
    /// (after the workspace changed). Extensions turned off are disabled
    /// in the EM-008 order without recording a preference; ones turned on
    /// are enabled unless a restriction refuses it (kept as reported).
    /// Bounded by the number of records. Whether anything changed.
    pub(crate) fn apply_enablement_scopes(&mut self) -> bool {
        let mut on = Vec::new();
        let mut off = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for record in self.extensions.records() {
            if record.manifest.is_none() || !seen.insert(record.id.clone()) {
                continue;
            }
            let (wanted, _) = self.preferred_enablement(&record.id);
            match (record.wanted(), wanted) {
                (false, true) => on.push(record.id.clone()),
                (true, false) => off.push(record.id.clone()),
                _ => {}
            }
        }
        let mut changed = false;
        for id in &off {
            match self.extension_disable_plan(id) {
                Ok(plan) => {
                    let stopped = self.stopped_by_switch(&plan);
                    match self.apply_disable(&plan, false, false) {
                        Ok(outcome) => {
                            changed |= outcome != DisableOutcome::Unchanged;
                            self.notices.extend(stopped.map(crate::Notice::Info));
                        }
                        Err(err) => log::warn!("{id}: not disabled for this workspace: {err}"),
                    }
                }
                Err(err) => log::warn!("{id}: not disabled for this workspace: {err}"),
            }
        }
        let mut enabled = false;
        for id in &on {
            match self.extensions.set_enabled(id, true) {
                Ok(c) => enabled |= c,
                Err(err) => log::warn!("{id}: not enabled for this workspace: {err}"),
            }
        }
        if enabled {
            self.extensions_changed();
        }
        changed || enabled
    }

    /// What a workspace switch is about to stop and why, as a notice:
    /// nobody is asked, so the person learns it here. Runs that were
    /// already ending are left out.
    fn stopped_by_switch(&self, plan: &DisablePlan) -> Option<String> {
        let ending: Vec<u64> = self
            .task_runs()
            .into_iter()
            .filter(|r| r.state == crate::tasks::RunState::Cancelling)
            .map(|r| r.id.0)
            .collect();
        let stopped: Vec<String> = plan
            .operations
            .iter()
            .filter(|o| o.kind != OperationKind::Task || !ending.contains(&o.id))
            .map(|o| format!("{} \"{}\"", o.kind.label(), o.title))
            .collect();
        if stopped.is_empty() {
            return None;
        }
        let named = stopped.len().min(MAX_NAMED_OPERATIONS);
        let more = match stopped.len() - named {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        let extension = self
            .extensions
            .get(&plan.extension)
            .map_or(plan.extension.as_str(), |r| {
                r.manifest
                    .as_ref()
                    .map_or(plan.extension.as_str(), |m| m.name.as_str())
            });
        Some(format!(
            "Stopped {}{more}: {extension} is off in this workspace.",
            stopped[..named].join(", ")
        ))
    }
}
