//! The extension manifest (`extension.toml`), formats 1 and 2.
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

use std::collections::BTreeMap;

use regex::RegexBuilder;
use semver::{Version, VersionReq};
use serde::Deserialize;

/// The extension API version implemented by this build. Manifests declare a
/// semver requirement against it in `engine`.
pub const EXTENSION_API_VERSION: Version = Version::new(0, 1, 0);

/// The newest manifest format understood by this build.
pub const MANIFEST_FORMAT: u32 = 2;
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
}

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

fn valid_extension_id(id: &str) -> bool {
    id.len() <= 64 && id.contains('.') && id.split('.').all(valid_local_id)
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
            ("manifest_version = 1", "manifest_version = 3"),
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
}
