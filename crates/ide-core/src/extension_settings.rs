//! Extension settings in the host (EM-004A, ADR 0074): reading, writing
//! and resetting any extension's declared settings, enabled or disabled,
//! without activating it.
//!
//! Values live in the user's settings (`[extensions."<id>"]`, see
//! [`ide_extensions::ExtensionSettingValues`]); colour settings bound to
//! appearance roles write the ADR 0065 colour overrides
//! (`[appearance.overrides.colours]`), never a second store. Every write
//! is validated against the declaration, saved with the atomic
//! configuration write and only then applied: a refused or failed write
//! leaves both the file and the running state unchanged. Each applied
//! write marks one `Invalidation::ExtensionSettings` naming only the
//! changed keys. Settings never change grants, trust or access.
//!
//! Values stored under an old extension id (see
//! [`ide_extensions::aliases`]) are read for the new id and moved to it
//! on the next write.

use std::collections::BTreeMap;

use ide_contracts::wire::MAX_SETTING_KEYS;
use ide_extensions::settings::{self, MAX_STORED_EXTENSIONS};
use ide_extensions::{
    Effective, ExtensionSettingValues, ExtensionSettingsView, SettingContribution, SettingData,
    SettingError, SettingLayer, SettingsContext,
};

use super::Ide;
use crate::config::Settings;
use crate::invalidations::Invalidation;

impl Ide {
    /// The settings view of extension `id` (enabled or disabled), for the
    /// open workspace and `language` (the active document's), filtered by
    /// `search`. `None` for an unknown id. Built on request; activates
    /// nothing.
    pub fn extension_settings_view(
        &self,
        id: &str,
        language: Option<&str>,
        search: &str,
    ) -> Option<ExtensionSettingsView> {
        let id = ide_extensions::aliases::resolve(id).0;
        let workspace = self.extension_workspace_key();
        let theme = self.theme_role_colours();
        let cx = self.settings_context(&workspace, language, &theme);
        ExtensionSettingsView::build(
            &self.extensions,
            &id,
            stored(&self.settings, &id),
            &cx,
            search,
        )
    }

    /// The effective value of one setting, for providers: `extension` and
    /// `key` (the setting id), in the open workspace for `language`.
    /// `None` when the extension or setting is unknown.
    pub fn extension_setting(
        &self,
        extension: &str,
        key: &str,
        language: Option<&str>,
    ) -> Option<Effective> {
        let id = ide_extensions::aliases::resolve(extension).0;
        let declaration = self.setting_declaration(&id, key).ok()?;
        let workspace = self.extension_workspace_key();
        let theme = self.theme_role_colours();
        let cx = self.settings_context(&workspace, language, &theme);
        Some(settings::effective(
            &declaration,
            stored(&self.settings, &id),
            &cx,
        ))
    }

    /// Set one setting in one layer. The value is validated against the
    /// declaration and the layer against its declared scopes; colour
    /// settings bound to roles write the appearance overrides (user layer
    /// only). Saved, then applied.
    pub fn set_extension_setting(
        &mut self,
        extension: &str,
        key: &str,
        layer: SettingLayer,
        value: SettingData,
    ) -> Result<(), SettingError> {
        let id = ide_extensions::aliases::resolve(extension).0;
        let declaration = self.setting_declaration(&id, key)?;
        let workspace = self.extension_workspace_key();
        {
            let theme = self.theme_role_colours();
            let cx = self.settings_context(&workspace, None, &theme);
            settings::check_layer(&declaration, &layer, &cx)?;
        }
        let value = settings::validate(&declaration.value, &value)?;
        let roles = settings::bound_roles(&declaration);
        let changed_colours = !roles.is_empty();
        self.write_settings(&id, &[key], changed_colours, |next| {
            if changed_colours {
                let colours: Vec<String> = match value {
                    SettingData::Text(c) => vec![c],
                    SettingData::List(c) => c,
                    _ => return Err(SettingError::WrongType("a colour")),
                };
                let overrides = &mut next.appearance.overrides.colours;
                for (role, colour) in roles.iter().zip(colours) {
                    overrides.insert(role.clone(), colour);
                }
                next.appearance
                    .overrides
                    .check_colours()
                    .map_err(SettingError::Persist)
            } else {
                entry(next, &id)?.set(&layer, &workspace, key, value.to_toml())
            }
        })
    }

    /// Remove one layer's value so the inherited value applies again. For
    /// a colour bound to roles, removes the appearance overrides (never a
    /// copy of the theme's colours). Whether anything was removed.
    pub fn reset_extension_setting(
        &mut self,
        extension: &str,
        key: &str,
        layer: SettingLayer,
    ) -> Result<bool, SettingError> {
        let id = ide_extensions::aliases::resolve(extension).0;
        let declaration = self.setting_declaration(&id, key)?;
        let roles = settings::bound_roles(&declaration);
        let workspace = self.extension_workspace_key();
        let removed = if roles.is_empty() {
            stored(&self.settings, &id).is_some_and(|s| s.get(&layer, &workspace, key).is_some())
        } else {
            layer == SettingLayer::User
                && roles
                    .iter()
                    .any(|r| self.settings.appearance.overrides.colours.contains_key(r))
        };
        if !removed {
            return Ok(false);
        }
        self.write_settings(&id, &[key], !roles.is_empty(), |next| {
            if roles.is_empty() {
                entry(next, &id)?.remove(&layer, &workspace, key);
            } else {
                for role in &roles {
                    next.appearance.overrides.colours.remove(role);
                }
            }
            Ok(())
        })?;
        Ok(true)
    }

    /// Reset every setting of `extension` in every layer, including values
    /// of settings it no longer declares, and the appearance overrides of
    /// the roles its colour settings own. Nothing else changes. The
    /// frontend asks for confirmation first.
    pub fn reset_extension_settings(&mut self, extension: &str) -> Result<(), SettingError> {
        let id = ide_extensions::aliases::resolve(extension).0;
        let record = self
            .extensions
            .get(&id)
            .ok_or_else(|| SettingError::UnknownExtension(id.clone()))?;
        let declared: Vec<SettingContribution> = record
            .manifest
            .as_ref()
            .map(|m| m.contributes.settings.clone())
            .unwrap_or_default();
        let roles: Vec<String> = declared.iter().flat_map(settings::bound_roles).collect();
        let has_roles = roles
            .iter()
            .any(|r| self.settings.appearance.overrides.colours.contains_key(r));
        let has_values = self
            .settings
            .extensions
            .keys()
            .any(|k| ide_extensions::aliases::resolve(k).0 == id);
        if !has_roles && !has_values {
            return Ok(());
        }
        self.write_settings(&id, &[], has_roles, |next| {
            next.extensions
                .retain(|k, _| ide_extensions::aliases::resolve(k).0 != id);
            for role in &roles {
                next.appearance.overrides.colours.remove(role);
            }
            Ok(())
        })
    }

    fn setting_declaration(
        &self,
        id: &str,
        key: &str,
    ) -> Result<SettingContribution, SettingError> {
        let record = self
            .extensions
            .get(id)
            .ok_or_else(|| SettingError::UnknownExtension(id.to_owned()))?;
        record
            .manifest
            .as_ref()
            .and_then(|m| m.contributes.settings.iter().find(|s| s.id == key))
            .cloned()
            .ok_or_else(|| SettingError::UnknownSetting(key.to_owned()))
    }

    fn settings_context<'a>(
        &'a self,
        workspace: &'a str,
        language: Option<&'a str>,
        theme_colours: &'a BTreeMap<String, String>,
    ) -> SettingsContext<'a> {
        SettingsContext {
            workspace: (!workspace.is_empty()).then_some(workspace),
            language,
            colours: &self.settings.appearance.overrides.colours,
            theme_colours,
            dark: self.theme.variant() == crate::theme::ThemeVariant::Dark,
        }
    }

    /// The active theme's role colours as `#rrggbbaa` text.
    fn theme_role_colours(&self) -> BTreeMap<String, String> {
        self.theme
            .editor
            .roles
            .iter()
            .map(|(role, c)| {
                let [r, g, b, a] = c.0;
                let text = if a == 255 {
                    format!("#{r:02x}{g:02x}{b:02x}")
                } else {
                    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
                };
                (role.clone(), text)
            })
            .collect()
    }

    /// Change a copy of the settings, save it atomically, then make it the
    /// running state and mark what changed. A refused change or a failed
    /// save changes nothing.
    fn write_settings(
        &mut self,
        id: &str,
        keys: &[&str],
        colours: bool,
        change: impl FnOnce(&mut Settings) -> Result<(), SettingError>,
    ) -> Result<(), SettingError> {
        let mut next = self.settings.clone();
        migrate_alias(&mut next, id);
        change(&mut next)?;
        next.extensions.retain(|_, v| !v.is_empty());
        save_hook(&next, &self.paths.settings())?;
        let appearance_changed = next.appearance != self.settings.appearance;
        self.settings = next;
        if appearance_changed {
            self.appearance
                .set_settings(self.settings.appearance.clone(), &self.languages);
        }
        let keys = if keys.len() > MAX_SETTING_KEYS {
            Vec::new()
        } else {
            keys.iter().map(|k| (*k).to_owned()).collect()
        };
        self.decorations.settings_changed(id, &keys);
        self.mark(Invalidation::ExtensionSettings {
            extension: id.to_owned(),
            keys,
        });
        if colours {
            self.mark(Invalidation::Appearance { slot: None });
        }
        Ok(())
    }
}

/// The stored values of `id`, under its id or an old one.
fn stored<'a>(settings: &'a Settings, id: &str) -> Option<&'a ExtensionSettingValues> {
    settings.extensions.get(id).or_else(|| {
        settings
            .extensions
            .iter()
            .find(|(k, _)| ide_extensions::aliases::resolve(k).0 == id)
            .map(|(_, v)| v)
    })
}

/// Move values stored under an old id to `id` (values under `id` win).
fn migrate_alias(settings: &mut Settings, id: &str) {
    let old: Vec<String> = settings
        .extensions
        .keys()
        .filter(|k| k.as_str() != id && ide_extensions::aliases::resolve(k).0 == id)
        .cloned()
        .collect();
    for key in old {
        if let Some(values) = settings.extensions.remove(&key) {
            settings.extensions.entry(id.to_owned()).or_insert(values);
        }
    }
}

/// The values of `id`, created within the bound.
fn entry<'a>(
    settings: &'a mut Settings,
    id: &str,
) -> Result<&'a mut ExtensionSettingValues, SettingError> {
    if !settings.extensions.contains_key(id) && settings.extensions.len() >= MAX_STORED_EXTENSIONS {
        return Err(SettingError::TooManyValues(MAX_STORED_EXTENSIONS));
    }
    Ok(settings.extensions.entry(id.to_owned()).or_default())
}

fn save_hook(settings: &Settings, path: &std::path::Path) -> Result<(), SettingError> {
    settings
        .save(path)
        .map_err(|err| SettingError::Persist(err.to_string()))
}
