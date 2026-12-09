//! The extension manifest (`extension.toml`), formats 1 to 3.
//!
//! Extensions are *declarative*: they contribute data (themes, language
//! associations, decoration rules, commands with built-in actions, settings)
//! and never execute code. Unknown fields are rejected so that a manifest
//! written for a future code-executing runtime cannot be silently loaded with
//! weaker semantics.
//!
//! Format 2 adds dependencies (`requires`), language provider references
//! (qualified ids of trusted providers compiled into the IDE), a provider
//! contract version and settings. Format 1 manifests load unchanged: they
//! are read into the same model with those fields empty, and using a
//! format 2 field in a format 1 manifest is an error.
//!
//! Format 3 adds capability bindings (`contributes.capabilities`: a
//! [contract](crate::contracts) bound to a compiled-in provider) and
//! command metadata (description, category, icon, default key, contexts,
//! menus, permission). Format 2 language provider references are migrated
//! to capability bindings by [`Manifest::capability_bindings`], so both
//! forms reach the host as one model.

use std::collections::BTreeMap;

use regex::RegexBuilder;
use semver::{Version, VersionReq};
use serde::Deserialize;

/// The extension API version implemented by this build. Manifests declare a
/// semver requirement against it in `engine`.
pub const EXTENSION_API_VERSION: Version = Version::new(0, 1, 0);

/// The newest manifest format understood by this build.
pub const MANIFEST_FORMAT: u32 = 3;
/// The oldest manifest format still accepted.
pub const MIN_MANIFEST_FORMAT: u32 = 1;
/// Upper bound on `requires` entries.
pub const MAX_REQUIRES: usize = 16;
/// Upper bound on a string setting's length.
pub const MAX_SETTING_STRING: usize = 4096;

pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
pub const MAX_CONTRIBUTIONS_PER_KIND: usize = 64;
pub const MAX_PATTERN_LEN: usize = 512;
const REGEX_SIZE_LIMIT: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("manifest is larger than {MAX_MANIFEST_BYTES} bytes")]
    TooLarge,
    #[error("manifest is not valid TOML: {0}")]
    Syntax(String),
    #[error(
        "unsupported manifest_version {0}; this build understands versions {MIN_MANIFEST_FORMAT} to {MANIFEST_FORMAT}"
    )]
    UnsupportedFormat(u32),
    #[error("`{0}` needs manifest_version 2")]
    NeedsFormat2(&'static str),
    #[error("`{0}` needs manifest_version 3")]
    NeedsFormat3(&'static str),
    #[error("invalid dependency `{0}`: {1}")]
    InvalidDependency(String, String),
    #[error(
        "invalid extension id `{0}`: use lowercase `publisher.name` with letters, digits and `-`"
    )]
    InvalidId(String),
    #[error("invalid version `{0}`: {1}")]
    InvalidVersion(String, String),
    #[error("invalid engine requirement `{0}`: {1}")]
    InvalidEngine(String, String),
    #[error("{kind} `{id}`: {message}")]
    InvalidContribution {
        kind: &'static str,
        id: String,
        message: String,
    },
    #[error("too many {0} contributions (limit {MAX_CONTRIBUTIONS_PER_KIND})")]
    TooManyContributions(&'static str),
    #[error("duplicate {kind} id `{id}`")]
    DuplicateContribution { kind: &'static str, id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    /// Semver requirement on [`EXTENSION_API_VERSION`], e.g. `^0.1`.
    pub engine: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub publisher: String,
    /// Extension ids that must be active for this one to activate (format 2).
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub contributes: Contributes,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contributes {
    #[serde(default)]
    pub themes: Vec<ThemeContribution>,
    #[serde(default)]
    pub languages: Vec<LanguageContribution>,
    #[serde(default)]
    pub decorations: Vec<DecorationContribution>,
    #[serde(default)]
    pub commands: Vec<CommandContribution>,
    /// Settings with typed defaults (format 2).
    #[serde(default)]
    pub settings: Vec<SettingContribution>,
    /// Capability contracts bound to compiled-in providers (format 3).
    #[serde(default)]
    pub capabilities: Vec<CapabilityContribution>,
}

/// A contract bound to a trusted, compiled-in provider (format 3).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapabilityContribution {
    /// Qualified contract id, e.g. `sorite.language.tasks`.
    pub contract: String,
    /// The contract version this binding was written for.
    pub version: u32,
    /// Qualified provider id, `publisher.extension/name`.
    pub provider: String,
    /// Language ids it applies to; empty for any.
    #[serde(default)]
    pub languages: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeKind {
    Light,
    Dark,
}

/// An editor theme: colours keyed by editor element and syntax class.
/// Keys are validated by the core against its theme model; values must be
/// `#rrggbb` or `#rrggbbaa`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeContribution {
    pub id: String,
    pub label: String,
    pub kind: ThemeKind,
    #[serde(default)]
    pub editor: BTreeMap<String, String>,
    #[serde(default)]
    pub syntax: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageContribution {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub file_names: Vec<String>,
    /// Name of a built-in grammar to reuse (e.g. `javascript`), if any.
    #[serde(default)]
    pub grammar: Option<String>,
    /// Provider contract version the providers were chosen for (format 2).
    #[serde(default)]
    pub provider_contract: Option<u32>,
    /// Trusted providers by role (format 2). Values are qualified ids such
    /// as `axiom.rust/project`; they name code compiled into the IDE.
    #[serde(default)]
    pub providers: ProviderRefs,
}

/// Provider references of a language, one optional id per role.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderRefs {
    pub project: Option<String>,
    pub toolchain: Option<String>,
    pub semantic: Option<String>,
    pub tasks: Option<String>,
    pub debug: Option<String>,
    pub prediction: Option<String>,
    pub ai_context: Option<String>,
}

impl ProviderRefs {
    /// `(role, id)` pairs that are set, in a fixed order.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("project", &self.project),
            ("toolchain", &self.toolchain),
            ("semantic", &self.semantic),
            ("tasks", &self.tasks),
            ("debug", &self.debug),
            ("prediction", &self.prediction),
            ("ai_context", &self.ai_context),
        ]
        .into_iter()
        .filter_map(|(role, id)| id.as_deref().map(|id| (role, id)))
    }

    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }
}

/// A setting an extension declares, with a typed, bounded default.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingContribution {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub value: SettingValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SettingValue {
    Bool { default: bool },
    Integer { default: i64, min: i64, max: i64 },
    String { default: String, max_length: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecorationStyle {
    Info,
    Warning,
    Error,
    Highlight,
}

/// A pattern-based editor decoration, evaluated only on visible lines.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecorationContribution {
    pub id: String,
    /// Regular expression (Rust `regex` syntax: linear time, no backtracking).
    pub pattern: String,
    pub style: DecorationStyle,
    /// Language ids, or `*` for all.
    #[serde(default = "all_languages")]
    pub languages: Vec<String>,
}

fn all_languages() -> Vec<String> {
    vec!["*".into()]
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandContribution {
    pub id: String,
    pub title: String,
    pub action: CommandAction,
    /// One sentence for the palette and tooltips (format 3).
    #[serde(default)]
    pub description: String,
    /// Palette and menu group, e.g. `Edit` (format 3).
    #[serde(default)]
    pub category: String,
    /// One of [`COMMAND_ICONS`] (format 3).
    #[serde(default)]
    pub icon: Option<String>,
    /// Default shortcut, e.g. `Ctrl+Alt+T`; the user's keymap wins
    /// (format 3).
    #[serde(default)]
    pub key: Option<String>,
    /// Where the command applies; all must hold (format 3).
    #[serde(default)]
    pub when: Vec<CommandContext>,
    /// Where the command is shown besides key bindings (format 3);
    /// default: the palette.
    #[serde(default)]
    pub menus: Vec<MenuLocation>,
}

/// A condition for a command to be available.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandContext {
    /// A folder is open.
    Workspace,
    /// The workspace is trusted.
    Trusted,
    /// An editor is active.
    Editor,
    /// The active editor has a non-empty selection.
    Selection,
    /// Invoked on a file in the Explorer.
    ExplorerFile,
    /// Invoked on a folder in the Explorer.
    ExplorerFolder,
}

/// Where a command is listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MenuLocation {
    Palette,
    MainMenu,
    Toolbar,
    EditorContext,
    ExplorerContext,
    TabContext,
}

/// Icons a command may name (drawn by the workbench).
pub const COMMAND_ICONS: &[&str] = &[
    "file", "folder", "search", "play", "debug", "stop", "gear", "history", "terminal", "sparkle",
    "check", "close", "edit", "copy", "link", "list", "tag", "beaker",
];
/// Longest command description and category.
pub const MAX_COMMAND_DESCRIPTION: usize = 300;
pub const MAX_COMMAND_CATEGORY: usize = 32;

/// Built-in actions a declarative command may perform. Extensions cannot
/// run arbitrary code in manifest format 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CommandAction {
    /// Replace the active selection with text (an undoable edit).
    InsertText(String),
    /// Switch the editor theme to a theme id (qualified or from the same extension).
    SetEditorTheme(String),
}

fn valid_local_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.split(['-', '_']).all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

/// `publisher.extension`: the shared grammar of [`ide_contracts::ExtensionId`].
fn valid_extension_id(id: &str) -> bool {
    ide_contracts::ExtensionId::parse(id).is_ok()
}

pub(crate) fn valid_color(value: &str) -> bool {
    value
        .strip_prefix('#')
        .is_some_and(|hex| matches!(hex.len(), 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit()))
}

impl Manifest {
    /// Parse and validate a manifest.
    pub fn parse(source: &str) -> Result<Self, ManifestError> {
        if source.len() > MAX_MANIFEST_BYTES {
            return Err(ManifestError::TooLarge);
        }
        let manifest: Manifest =
            toml::from_str(source).map_err(|err| ManifestError::Syntax(err.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn parsed_version(&self) -> Version {
        Version::parse(&self.version).expect("validated")
    }

    /// Whether this extension can run on this build's extension API.
    pub fn is_compatible(&self) -> Result<(), String> {
        let requirement = VersionReq::parse(&self.engine).map_err(|e| e.to_string())?;
        if requirement.matches(&EXTENSION_API_VERSION) {
            Ok(())
        } else {
            Err(format!(
                "requires extension API {}, this build provides {EXTENSION_API_VERSION}",
                self.engine
            ))
        }
    }

    fn validate(&self) -> Result<(), ManifestError> {
        if !(MIN_MANIFEST_FORMAT..=MANIFEST_FORMAT).contains(&self.manifest_version) {
            return Err(ManifestError::UnsupportedFormat(self.manifest_version));
        }
        if !valid_extension_id(&self.id) {
            return Err(ManifestError::InvalidId(self.id.clone()));
        }
        if self.manifest_version < 2 {
            self.reject_format2_fields()?;
        }
        if self.manifest_version < 3 {
            self.reject_format3_fields()?;
        }
        if self.requires.len() > MAX_REQUIRES {
            return Err(ManifestError::TooManyContributions("requires"));
        }
        for dependency in &self.requires {
            if !valid_extension_id(dependency) {
                return Err(ManifestError::InvalidDependency(
                    dependency.clone(),
                    "not a valid extension id".into(),
                ));
            }
            if *dependency == self.id {
                return Err(ManifestError::InvalidDependency(
                    dependency.clone(),
                    "an extension cannot require itself".into(),
                ));
            }
        }
        if let Some(twice) = duplicate(self.requires.iter().map(String::as_str)) {
            return Err(ManifestError::InvalidDependency(
                twice.into(),
                "listed twice".into(),
            ));
        }
        Version::parse(&self.version)
            .map_err(|e| ManifestError::InvalidVersion(self.version.clone(), e.to_string()))?;
        VersionReq::parse(&self.engine)
            .map_err(|e| ManifestError::InvalidEngine(self.engine.clone(), e.to_string()))?;

        let c = &self.contributes;
        check_ids("theme", c.themes.iter().map(|t| t.id.as_str()))?;
        check_ids("language", c.languages.iter().map(|l| l.id.as_str()))?;
        check_ids("decoration", c.decorations.iter().map(|d| d.id.as_str()))?;
        check_ids("command", c.commands.iter().map(|d| d.id.as_str()))?;
        check_ids("setting", c.settings.iter().map(|d| d.id.as_str()))?;

        for theme in &c.themes {
            for (key, value) in theme.editor.iter().chain(&theme.syntax) {
                if !valid_color(value) {
                    return Err(invalid(
                        "theme",
                        &theme.id,
                        format!("`{key}` = `{value}` is not #rrggbb or #rrggbbaa"),
                    ));
                }
            }
        }
        for language in &c.languages {
            if language.extensions.is_empty() && language.file_names.is_empty() {
                return Err(invalid(
                    "language",
                    &language.id,
                    "needs at least one extension or file name".into(),
                ));
            }
            if language
                .extensions
                .iter()
                .any(|e| e.is_empty() || e.contains(['.', '/', '\\']))
            {
                return Err(invalid(
                    "language",
                    &language.id,
                    "extensions are written without dots or slashes".into(),
                ));
            }
        }
        for decoration in &c.decorations {
            if decoration.pattern.len() > MAX_PATTERN_LEN {
                return Err(invalid(
                    "decoration",
                    &decoration.id,
                    format!("pattern exceeds {MAX_PATTERN_LEN} bytes"),
                ));
            }
            let regex = RegexBuilder::new(&decoration.pattern)
                .size_limit(REGEX_SIZE_LIMIT)
                .build()
                .map_err(|e| invalid("decoration", &decoration.id, e.to_string()))?;
            if regex.is_match("") {
                return Err(invalid(
                    "decoration",
                    &decoration.id,
                    "pattern must not match empty text".into(),
                ));
            }
        }
        for command in &c.commands {
            if command.title.trim().is_empty() {
                return Err(invalid("command", &command.id, "title is empty".into()));
            }
            if command.description.len() > MAX_COMMAND_DESCRIPTION
                || command.category.len() > MAX_COMMAND_CATEGORY
                || command.title.len() > MAX_COMMAND_DESCRIPTION
            {
                return Err(invalid(
                    "command",
                    &command.id,
                    "title, description or category is too long".into(),
                ));
            }
            if let Some(icon) = &command.icon
                && !COMMAND_ICONS.contains(&icon.as_str())
            {
                return Err(invalid(
                    "command",
                    &command.id,
                    format!("unknown icon `{icon}`"),
                ));
            }
            if let Some(key) = &command.key
                && (key.is_empty() || key.len() > 64)
            {
                return Err(invalid("command", &command.id, "invalid key".into()));
            }
            if duplicate_of(&command.when).is_some() || duplicate_of(&command.menus).is_some() {
                return Err(invalid(
                    "command",
                    &command.id,
                    "a context or menu is listed twice".into(),
                ));
            }
            if command.when.contains(&CommandContext::ExplorerFile)
                && command.when.contains(&CommandContext::ExplorerFolder)
            {
                return Err(invalid(
                    "command",
                    &command.id,
                    "explorerFile and explorerFolder cannot both hold".into(),
                ));
            }
        }
        if c.capabilities.len() > MAX_CONTRIBUTIONS_PER_KIND {
            return Err(ManifestError::TooManyContributions("capability"));
        }
        let mut bindings = std::collections::BTreeSet::new();
        for capability in &c.capabilities {
            let id = &capability.contract;
            if !crate::contracts::valid_contract_id(id) {
                return Err(invalid(
                    "capability",
                    id,
                    "contract ids look like `sorite.area.name`".into(),
                ));
            }
            if capability.version == 0 {
                return Err(invalid("capability", id, "versions start at 1".into()));
            }
            if !valid_provider_id(&capability.provider) {
                return Err(invalid(
                    "capability",
                    id,
                    format!(
                        "provider `{}` must be `publisher.extension/name`",
                        capability.provider
                    ),
                ));
            }
            if capability.languages.len() > MAX_CONTRIBUTIONS_PER_KIND
                || capability.languages.iter().any(|l| !valid_local_id(l))
            {
                return Err(invalid("capability", id, "invalid language id".into()));
            }
            let mut languages = capability.languages.clone();
            languages.sort();
            if !bindings.insert((id.clone(), capability.provider.clone(), languages)) {
                return Err(ManifestError::DuplicateContribution {
                    kind: "capability",
                    id: format!("{id} by {}", capability.provider),
                });
            }
        }
        for language in &c.languages {
            if language.provider_contract == Some(0) {
                return Err(invalid(
                    "language",
                    &language.id,
                    "provider_contract starts at 1".into(),
                ));
            }
            for (role, id) in language.providers.iter() {
                if !valid_provider_id(id) {
                    return Err(invalid(
                        "language",
                        &language.id,
                        format!("{role} provider `{id}` must be `publisher.extension/name`"),
                    ));
                }
            }
        }
        for setting in &c.settings {
            if setting.title.trim().is_empty() {
                return Err(invalid("setting", &setting.id, "title is empty".into()));
            }
            match &setting.value {
                SettingValue::Bool { .. } => {}
                SettingValue::Integer { default, min, max } => {
                    if !(min <= default && default <= max) {
                        return Err(invalid(
                            "setting",
                            &setting.id,
                            format!("default {default} is outside {min}..={max}"),
                        ));
                    }
                }
                SettingValue::String {
                    default,
                    max_length,
                } => {
                    if *max_length > MAX_SETTING_STRING || default.len() > *max_length {
                        return Err(invalid(
                            "setting",
                            &setting.id,
                            format!(
                                "max_length must be at most {MAX_SETTING_STRING} and fit the default"
                            ),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn reject_format3_fields(&self) -> Result<(), ManifestError> {
        let c = &self.contributes;
        if !c.capabilities.is_empty() {
            return Err(ManifestError::NeedsFormat3("contributes.capabilities"));
        }
        for command in &c.commands {
            if !command.description.is_empty()
                || !command.category.is_empty()
                || command.icon.is_some()
                || command.key.is_some()
                || !command.when.is_empty()
                || !command.menus.is_empty()
            {
                return Err(ManifestError::NeedsFormat3("command metadata"));
            }
        }
        Ok(())
    }

    /// Every capability this manifest offers, as one model: format 3
    /// `capabilities`, plus format 2 language provider references migrated
    /// to their `sorite.language.*` contracts (version: the language's
    /// `provider_contract`, 1 when unset).
    pub fn capability_bindings(&self) -> Vec<crate::contracts::CapabilityBinding> {
        use crate::contracts::{CapabilityBinding, LANGUAGE_ROLE_CONTRACTS};
        let mut out = Vec::new();
        for language in &self.contributes.languages {
            for (role, provider) in language.providers.iter() {
                let contract = LANGUAGE_ROLE_CONTRACTS
                    .iter()
                    .find(|(r, _)| *r == role)
                    .map(|(_, c)| *c)
                    .expect("every role has a contract");
                out.push(CapabilityBinding {
                    contract: contract.to_owned(),
                    version: language.provider_contract.unwrap_or(1),
                    provider: provider.to_owned(),
                    languages: vec![language.id.clone()],
                });
            }
        }
        for capability in &self.contributes.capabilities {
            out.push(CapabilityBinding {
                contract: capability.contract.clone(),
                version: capability.version,
                provider: capability.provider.clone(),
                languages: capability.languages.clone(),
            });
        }
        out
    }

    fn reject_format2_fields(&self) -> Result<(), ManifestError> {
        let c = &self.contributes;
        if !self.requires.is_empty() {
            return Err(ManifestError::NeedsFormat2("requires"));
        }
        if !c.settings.is_empty() {
            return Err(ManifestError::NeedsFormat2("contributes.settings"));
        }
        for language in &c.languages {
            if !language.providers.is_empty() {
                return Err(ManifestError::NeedsFormat2("languages.providers"));
            }
            if language.provider_contract.is_some() {
                return Err(ManifestError::NeedsFormat2("languages.provider_contract"));
            }
        }
        Ok(())
    }
}

fn valid_provider_id(id: &str) -> bool {
    id.len() <= 128
        && id
            .split_once('/')
            .is_some_and(|(owner, local)| valid_extension_id(owner) && valid_local_id(local))
}

fn duplicate_of<T: Ord>(items: &[T]) -> Option<&T> {
    let mut seen = std::collections::BTreeSet::new();
    items.iter().find(|item| !seen.insert(*item))
}

fn duplicate<'a>(mut items: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut seen = std::collections::BTreeSet::new();
    items.find(|item| !seen.insert(*item))
}

fn invalid(kind: &'static str, id: &str, message: String) -> ManifestError {
    ManifestError::InvalidContribution {
        kind,
        id: id.to_owned(),
        message,
    }
}

fn check_ids<'a>(
    kind: &'static str,
    ids: impl Iterator<Item = &'a str>,
) -> Result<(), ManifestError> {
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if !valid_local_id(id) {
            return Err(invalid(
                kind,
                id,
                "ids use lowercase letters, digits, `-` and `_`".into(),
            ));
        }
        if !seen.insert(id) {
            return Err(ManifestError::DuplicateContribution {
                kind,
                id: id.to_owned(),
            });
        }
        if seen.len() > MAX_CONTRIBUTIONS_PER_KIND {
            return Err(ManifestError::TooManyContributions(kind));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r##"
manifest_version = 1
id = "example.todo"
name = "TODO"
version = "1.2.3"
engine = "^0.1"

[[contributes.decorations]]
id = "todo"
pattern = "\\bTODO\\b"
style = "warning"

[[contributes.commands]]
id = "insert-todo"
title = "Insert TODO"
action = { insert_text = "// TODO: " }

[[contributes.themes]]
id = "paper"
label = "Paper"
kind = "light"
editor = { background = "#ffffff" }
syntax = { keyword = "#0000ffcc" }
"##;

    #[test]
    fn parses_valid_manifest() {
        let manifest = Manifest::parse(VALID).unwrap();
        assert_eq!(manifest.id, "example.todo");
        assert_eq!(manifest.contributes.decorations[0].languages, vec!["*"]);
        assert_eq!(
            manifest.contributes.commands[0].action,
            CommandAction::InsertText("// TODO: ".into())
        );
        assert!(manifest.is_compatible().is_ok());
    }

    #[test]
    fn rejects_unknown_fields_such_as_code_entry_points() {
        let source = VALID.replace("engine = \"^0.1\"", "engine = \"^0.1\"\nmain = \"run.js\"");
        assert!(matches!(
            Manifest::parse(&source),
            Err(ManifestError::Syntax(_))
        ));
    }

    #[test]
    fn rejects_bad_metadata() {
        let cases = [
            ("manifest_version = 1", "manifest_version = 4"),
            ("manifest_version = 1", "manifest_version = 0"),
            ("id = \"example.todo\"", "id = \"NoPublisher\""),
            ("version = \"1.2.3\"", "version = \"one\""),
            ("engine = \"^0.1\"", "engine = \"not a req\""),
        ];
        for (from, to) in cases {
            assert!(Manifest::parse(&VALID.replace(from, to)).is_err(), "{to}");
        }
    }

    #[test]
    fn rejects_invalid_contributions() {
        let cases = [
            ("pattern = \"\\\\bTODO\\\\b\"", "pattern = \"(\""),
            ("pattern = \"\\\\bTODO\\\\b\"", "pattern = \"a*\""),
            ("background = \"#ffffff\"", "background = \"white\""),
            ("title = \"Insert TODO\"", "title = \" \""),
            ("id = \"todo\"", "id = \"Bad Id\""),
        ];
        for (from, to) in cases {
            let source = VALID.replace(from, to);
            assert_ne!(source, VALID, "replacement {from} applied");
            assert!(
                matches!(
                    Manifest::parse(&source),
                    Err(ManifestError::InvalidContribution { .. })
                ),
                "{to}: {:?}",
                Manifest::parse(&source)
            );
        }
    }

    #[test]
    fn compatibility_follows_semver() {
        let future = Manifest::parse(&VALID.replace("^0.1", "^0.2")).unwrap();
        assert!(future.is_compatible().unwrap_err().contains("0.1.0"));
        let ranged = Manifest::parse(&VALID.replace("^0.1", ">=0.1, <1")).unwrap();
        assert!(ranged.is_compatible().is_ok());
    }

    const V2: &str = r##"
manifest_version = 2
id = "example.lang"
name = "Lang"
version = "1.0.0"
engine = "^0.1"
requires = ["example.base"]

[[contributes.languages]]
id = "lang"
name = "Lang"
extensions = ["lang"]
provider_contract = 1
providers = { project = "axiom.rust/project", semantic = "axiom.rust/rust-analyzer" }

[[contributes.settings]]
id = "level"
title = "Level"
value = { integer = { default = 3, min = 0, max = 10 } }
"##;

    #[test]
    fn format_1_manifests_load_into_the_format_2_model() {
        let manifest = Manifest::parse(VALID).unwrap();
        assert_eq!(manifest.manifest_version, 1);
        assert!(manifest.requires.is_empty());
        assert!(manifest.contributes.settings.is_empty());
        assert!(
            manifest
                .contributes
                .languages
                .iter()
                .all(|l| l.providers.is_empty())
        );
    }

    #[test]
    fn format_2_fields_parse_and_are_refused_in_format_1() {
        let manifest = Manifest::parse(V2).unwrap();
        let language = &manifest.contributes.languages[0];
        assert_eq!(
            language.providers.iter().collect::<Vec<_>>(),
            [
                ("project", "axiom.rust/project"),
                ("semantic", "axiom.rust/rust-analyzer")
            ]
        );
        assert_eq!(manifest.requires, ["example.base"]);
        assert_eq!(
            manifest.contributes.settings[0].value,
            SettingValue::Integer {
                default: 3,
                min: 0,
                max: 10
            }
        );
        let as_v1 = V2.replace("manifest_version = 2", "manifest_version = 1");
        assert_eq!(
            Manifest::parse(&as_v1),
            Err(ManifestError::NeedsFormat2("requires"))
        );
        let as_v1 = as_v1.replace("requires = [\"example.base\"]", "");
        assert_eq!(
            Manifest::parse(&as_v1),
            Err(ManifestError::NeedsFormat2("contributes.settings"))
        );
    }

    #[test]
    fn format_2_rejects_bad_references_dependencies_and_settings() {
        let cases = [
            (
                "project = \"axiom.rust/project\"",
                "project = \"/usr/bin/cargo\"",
            ),
            ("project = \"axiom.rust/project\"", "project = \"rust\""),
            (
                "project = \"axiom.rust/project\"",
                "launcher = \"axiom.rust/project\"",
            ),
            ("provider_contract = 1", "provider_contract = 0"),
            (
                "requires = [\"example.base\"]",
                "requires = [\"example.lang\"]",
            ),
            (
                "requires = [\"example.base\"]",
                "requires = [\"a.b\", \"a.b\"]",
            ),
            ("requires = [\"example.base\"]", "requires = [\"../x\"]"),
            ("default = 3", "default = 11"),
            ("title = \"Level\"", "title = \"\""),
            (
                "{ integer = { default = 3, min = 0, max = 10 } }",
                "{ string = { default = \"abc\", max_length = 2 } }",
            ),
            (
                "{ integer = { default = 3, min = 0, max = 10 } }",
                "{ script = { default = \"x\" } }",
            ),
        ];
        for (from, to) in cases {
            let source = V2.replace(from, to);
            assert_ne!(source, V2, "replacement {from} applied");
            assert!(Manifest::parse(&source).is_err(), "{to}");
        }
    }

    const V3: &str = r##"
manifest_version = 3
id = "example.tools"
name = "Tools"
version = "1.0.0"
engine = "^0.1"

[[contributes.languages]]
id = "lang"
name = "Lang"
extensions = ["lang"]
provider_contract = 3
providers = { tasks = "axiom.rust/project" }

[[contributes.capabilities]]
contract = "sorite.testing"
version = 1
provider = "example.tools/tests"
languages = ["lang"]

[[contributes.commands]]
id = "stamp"
title = "Insert Stamp"
action = { insert_text = "stamp" }
description = "Inserts a stamp at the caret."
category = "Edit"
icon = "tag"
key = "Ctrl+Alt+S"
when = ["editor", "selection"]
menus = ["palette", "editorContext"]
"##;

    #[test]
    fn format_3_binds_contracts_and_migrates_format_2_roles() {
        let manifest = Manifest::parse(V3).unwrap();
        let bindings = manifest.capability_bindings();
        assert_eq!(bindings.len(), 2);
        assert_eq!(bindings[0].contract, "sorite.language.tasks");
        assert_eq!(bindings[0].version, 3);
        assert_eq!(bindings[0].languages, ["lang"]);
        assert_eq!(bindings[1].contract, "sorite.testing");
        let command = &manifest.contributes.commands[0];
        assert_eq!(
            command.when,
            [CommandContext::Editor, CommandContext::Selection]
        );
        assert_eq!(
            command.menus,
            [MenuLocation::Palette, MenuLocation::EditorContext]
        );
        // A format 2 manifest's references reach the host the same way.
        let old = Manifest::parse(V2).unwrap().capability_bindings();
        assert_eq!(
            old.iter()
                .map(|b| (b.contract.as_str(), b.version))
                .collect::<Vec<_>>(),
            [
                ("sorite.language.project", 1),
                ("sorite.language.semantic", 1)
            ]
        );
    }

    #[test]
    fn format_3_fields_are_refused_in_older_formats_and_checked() {
        let as_v2 = V3.replace("manifest_version = 3", "manifest_version = 2");
        assert_eq!(
            Manifest::parse(&as_v2),
            Err(ManifestError::NeedsFormat3("contributes.capabilities"))
        );
        let cases = [
            ("contract = \"sorite.testing\"", "contract = \"testing\""),
            (
                "contract = \"sorite.testing\"",
                "contract = \"sorite.Testing\"",
            ),
            ("version = 1\nprovider", "version = 0\nprovider"),
            (
                "provider = \"example.tools/tests\"",
                "provider = \"/bin/sh\"",
            ),
            ("languages = [\"lang\"]", "languages = [\"Bad\"]"),
            ("icon = \"tag\"", "icon = \"skull\""),
            (
                "when = [\"editor\", \"selection\"]",
                "when = [\"editor\", \"editor\"]",
            ),
            (
                "when = [\"editor\", \"selection\"]",
                "when = [\"explorerFile\", \"explorerFolder\"]",
            ),
            ("when = [\"editor\", \"selection\"]", "when = [\"always\"]"),
            (
                "menus = [\"palette\", \"editorContext\"]",
                "menus = [\"statusBar\"]",
            ),
            (
                "category = \"Edit\"",
                "category = \"A category name that is far too long\"",
            ),
        ];
        for (from, to) in cases {
            let source = V3.replace(from, to);
            assert_ne!(source, V3, "replacement {from} applied");
            assert!(Manifest::parse(&source).is_err(), "{to}");
        }
        // The same binding twice is a duplicate; unknown contracts parse
        // (they are reported as unsupported by the host, not fatal).
        let twice = format!(
            "{V3}\n[[contributes.capabilities]]\ncontract = \"sorite.testing\"\nversion = 1\nprovider = \"example.tools/tests\"\nlanguages = [\"lang\"]\n"
        );
        assert!(matches!(
            Manifest::parse(&twice),
            Err(ManifestError::DuplicateContribution { .. })
        ));
        let unknown = V3.replace("sorite.testing", "sorite.future.thing");
        assert!(Manifest::parse(&unknown).is_ok());
    }
}
