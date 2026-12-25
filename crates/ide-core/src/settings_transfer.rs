//! Exporting and importing settings without secrets (Phase 3 035).
//!
//! Both go through the settings catalogue ([`crate::settings_catalogue`]),
//! so they cover exactly what the settings dialog edits, with the same
//! validation and the same owners applying each change:
//!
//! - **Export** writes the editable settings that differ from their
//!   defaults (application and language scopes), the map settings and the
//!   person's key bindings, as TOML. A setting the catalogue marks secret,
//!   a value that looks like a credential (the shared redaction rules) and
//!   a URL with a user name or password are left out and listed.
//! - **Import** sets each value through [`Ide::set_setting`] (or the map
//!   and key binding setters), so every value is validated and applied by
//!   its owner. Read-only settings (approvals, download sources,
//!   extension enablement, AI sharing), unknown keys and values that do
//!   not validate are skipped and listed; nothing else changes.

use std::path::Path;

use serde_json::{Map, Value};

use crate::Ide;
use crate::settings_catalogue::{
    Editable, MAP_SETTINGS, ScopeKind, SettingScope, catalogue, language_field,
};

/// Largest settings file imported.
pub const MAX_IMPORT_BYTES: usize = 256 * 1024;
/// Most key bindings imported.
pub const MAX_IMPORTED_BINDINGS: usize = 1000;

/// An export: the text and what was left out, with why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsExport {
    pub text: String,
    pub omitted: Vec<(String, String)>,
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Keys set (`editor.tab_size`, `language.rust.tab_size`,
    /// `keybindings.<command>`, `files.associations.<glob>`).
    pub applied: Vec<String>,
    /// Keys already at the imported value.
    pub unchanged: usize,
    /// Keys not imported, and why.
    pub skipped: Vec<(String, String)>,
    /// Some applied settings take effect after a restart.
    pub restart_needed: bool,
}

fn lookup<'a>(root: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(root, |v, part| v.get(part))
}

fn insert(root: &mut Map<String, Value>, key: &str, value: Value) {
    let mut parts: Vec<&str> = key.split('.').collect();
    let last = parts.pop().unwrap_or_default();
    let mut node = root;
    for part in parts {
        node = node
            .entry(part.to_owned())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .expect("settings keys are never both a value and a table");
    }
    node.insert(last.to_owned(), value);
}

/// Why `value` may not leave the machine, if it may not.
fn secret_reason(value: &Value) -> Option<&'static str> {
    let mut texts = Vec::new();
    collect_strings(value, &mut texts);
    for text in texts {
        let (_, found) = ide_process::redaction::redact(text, ide_process::redaction::Profile::Log);
        if found > 0 {
            return Some("it looks like a credential");
        }
        if let Some(rest) = text.split_once("://").map(|(_, r)| r) {
            let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
            if authority.contains('@') {
                return Some("its address carries a user name or password");
            }
        }
    }
    None
}

fn collect_strings<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(s) => out.push(s),
        Value::Array(items) => items.iter().for_each(|v| collect_strings(v, out)),
        Value::Object(map) => map.values().for_each(|v| collect_strings(v, out)),
        _ => {}
    }
}

impl Ide {
    /// The person's settings as TOML, without secrets.
    pub fn export_settings(&self) -> Result<SettingsExport, String> {
        let now = serde_json::to_value(&self.settings).map_err(|e| e.to_string())?;
        let defaults =
            serde_json::to_value(crate::config::Settings::default()).map_err(|e| e.to_string())?;
        let mut out = Map::new();
        let mut omitted = Vec::new();
        let mut keep = |key: String, value: Value, secret: bool, out: &mut Map<String, Value>| {
            let why = if secret {
                Some("it is a secret")
            } else {
                secret_reason(&value)
            };
            match why {
                Some(why) => omitted.push((key, why.to_owned())),
                None => insert(out, &key, value),
            }
        };
        let languages: Vec<String> = self.settings.language.keys().cloned().collect();
        for d in catalogue() {
            if !matches!(d.editable, Editable::Yes) || MAP_SETTINGS.contains(&d.key.as_str()) {
                continue;
            }
            if d.scopes.contains(&ScopeKind::Application)
                && let Some(value) = lookup(&now, &d.key).filter(|v| !v.is_null())
                && lookup(&defaults, &d.key) != Some(value)
            {
                keep(d.key.clone(), value.clone(), d.secret, &mut out);
            }
            if d.scopes.contains(&ScopeKind::Language) {
                let field = language_field(&d.key);
                for id in &languages {
                    let key = format!("language.{id}.{field}");
                    if let Some(value) = lookup(&now, &key).filter(|v| !v.is_null()) {
                        keep(key, value.clone(), d.secret, &mut out);
                    }
                }
            }
        }
        for key in MAP_SETTINGS {
            let entries = self.setting_entries(key).map_err(|e| e.to_string())?;
            for (glob, value) in entries {
                // Globs may hold dots: the map is one table under its key.
                if let Some(why) = secret_reason(&Value::String(value.clone())) {
                    omitted.push((format!("{key}.{glob}"), why.to_owned()));
                    continue;
                }
                let mut table = lookup(&Value::Object(out.clone()), key)
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                table.insert(glob, Value::String(value));
                insert(&mut out, key, Value::Object(table));
            }
        }
        if !self.settings.keybindings.is_empty() {
            let table: Map<String, Value> = self
                .settings
                .keybindings
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                .collect();
            out.insert("keybindings".into(), Value::Object(table));
        }
        let body = toml::to_string_pretty(&Value::Object(out)).map_err(|e| e.to_string())?;
        let mut text = String::from(
            "# Sorite settings, exported without secrets. Import them with\n# \"Import Settings…\"; values that do not validate are skipped.\n",
        );
        for (key, why) in &omitted {
            text.push_str(&format!("# Left out: {key} ({why})\n"));
        }
        text.push('\n');
        text.push_str(&body);
        Ok(SettingsExport { text, omitted })
    }

    /// Write [`Ide::export_settings`] to a new file `path` the person
    /// picked; an existing file is never replaced.
    pub fn export_settings_to(&self, path: &Path) -> Result<SettingsExport, String> {
        let export = self.export_settings()?;
        use std::io::Write;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|mut f| f.write_all(export.text.as_bytes()))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(export)
    }

    /// Import settings from a file the person picked (an export, or a
    /// `settings.toml`): read with the size bound, then
    /// [`Ide::import_settings`].
    pub fn import_settings_from(&mut self, path: &std::path::Path) -> Result<ImportReport, String> {
        use std::io::Read as _;
        let shown = || path.display().to_string();
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", shown()))?;
        if !file
            .metadata()
            .map_err(|e| format!("{}: {e}", shown()))?
            .is_file()
        {
            return Err(format!("{} is not a file", shown()));
        }
        let mut bytes = Vec::new();
        file.take(MAX_IMPORT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("{}: {e}", shown()))?;
        if bytes.len() > MAX_IMPORT_BYTES {
            return Err(format!(
                "the file is larger than {} KiB",
                MAX_IMPORT_BYTES / 1024
            ));
        }
        let text =
            String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8 text", shown()))?;
        self.import_settings(&text)
    }

    /// Import settings from TOML text (an export, or a `settings.toml`).
    pub fn import_settings(&mut self, text: &str) -> Result<ImportReport, String> {
        if text.len() > MAX_IMPORT_BYTES {
            return Err(format!(
                "the file is larger than {} KiB",
                MAX_IMPORT_BYTES / 1024
            ));
        }
        let parsed: toml::Table = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        let imported = serde_json::to_value(&parsed).map_err(|e| e.to_string())?;
        let mut report = ImportReport::default();
        let mut known: Vec<String> = Vec::new();
        let now = serde_json::to_value(&self.settings).map_err(|e| e.to_string())?;
        for d in catalogue() {
            if MAP_SETTINGS.contains(&d.key.as_str()) {
                continue;
            }
            known.push(d.key.clone());
            let mut targets = Vec::new();
            if d.scopes.contains(&ScopeKind::Application) {
                targets.push((d.key.clone(), SettingScope::Application));
            }
            if d.scopes.contains(&ScopeKind::Language) {
                let field = language_field(&d.key);
                if let Some(langs) = imported.get("language").and_then(Value::as_object) {
                    for id in langs.keys() {
                        let key = format!("language.{id}.{field}");
                        known.push(key.clone());
                        targets.push((key, SettingScope::Language(id.clone())));
                    }
                }
            }
            for (key, scope) in targets {
                let Some(value) = lookup(&imported, &key) else {
                    continue;
                };
                if lookup(&now, &key) == Some(value) {
                    report.unchanged += 1;
                    continue;
                }
                if let Some(why) = secret_reason(value) {
                    report.skipped.push((key, why.to_owned()));
                    continue;
                }
                match self.set_setting(&d.key, &scope, value.clone()) {
                    Ok(applied) => {
                        report.restart_needed |=
                            applied == crate::settings_catalogue::Applied::NeedsRestart;
                        report.applied.push(key);
                    }
                    Err(e) => report.skipped.push((key, e.to_string())),
                }
            }
        }
        for key in MAP_SETTINGS {
            known.push((*key).to_owned());
            let Some(table) = lookup(&imported, key).and_then(Value::as_object) else {
                continue;
            };
            let current = self.setting_entries(key).unwrap_or_default();
            for (glob, value) in table {
                let name = format!("{key}.{glob}");
                let Some(value) = value.as_str() else {
                    report.skipped.push((name, "not text".into()));
                    continue;
                };
                if current.get(glob).map(String::as_str) == Some(value) {
                    report.unchanged += 1;
                    continue;
                }
                match self.set_setting_entry(key, glob, Some(value)) {
                    Ok(_) => report.applied.push(name),
                    Err(e) => report.skipped.push((name, e.to_string())),
                }
            }
        }
        if let Some(bindings) = imported.get("keybindings").and_then(Value::as_object) {
            for (command, chord) in bindings.iter().take(MAX_IMPORTED_BINDINGS) {
                let name = format!("keybindings.{command}");
                let Some(chord) = chord.as_str() else {
                    report.skipped.push((name, "not text".into()));
                    continue;
                };
                if self.settings.keybindings.get(command).map(String::as_str) == Some(chord) {
                    report.unchanged += 1;
                    continue;
                }
                let chord = (!chord.is_empty()).then_some(chord);
                match self.set_keybinding(command, chord) {
                    Ok(()) => report.applied.push(name),
                    Err(e) => report.skipped.push((name, e)),
                }
            }
        }
        // Everything else: listed, never applied.
        let mut leftovers = Vec::new();
        list_leaves(&imported, "", &mut leftovers);
        for key in leftovers {
            let covered = key.starts_with("keybindings.")
                || known
                    .iter()
                    .any(|k| key == *k || key.starts_with(&format!("{k}.")));
            if !covered {
                report.skipped.push((
                    key,
                    "not a setting Sorite imports (change it in Settings or settings.toml)".into(),
                ));
            }
        }
        Ok(report)
    }
}

fn list_leaves(value: &Value, prefix: &str, out: &mut Vec<String>) {
    match value.as_object() {
        Some(map) if !map.is_empty() => {
            for (k, v) in map {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                list_leaves(v, &key, out);
            }
        }
        _ => out.push(prefix.to_owned()),
    }
}
