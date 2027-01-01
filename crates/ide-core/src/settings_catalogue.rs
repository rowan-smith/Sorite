//! The catalogue of Sorite's own settings, for a settings dialog (NF-R21).
//!
//! One source: the bundled `sorite-settings` JSON schema, which already
//! describes `settings.toml` for validation and completion, gives each
//! setting's key, description, type, bounds, values and default. This
//! module adds only what the schema cannot say: a title, a category, how a
//! change applies (live or after a restart) and which settings are not
//! edited here (approvals, download sources, extension enablement, AI
//! sharing). Extension settings have their own view
//! ([`crate::extension_settings`]).
//!
//! Scopes are the ones that exist: the application (`settings.toml`) for
//! every setting, and a language (`[language.<id>]`) for the editor
//! settings the schema lets a language override. Writes are validated
//! against the descriptor, saved with the atomic configuration write, then
//! applied through the owning subsystem's own setter where it has one, and
//! reported with one `Invalidation::Settings` naming the key.

use std::sync::OnceLock;

use serde_json::{Map, Value};

use super::Ide;
use crate::config::{MAX_LANGUAGE_SETTINGS, Settings};
use crate::invalidations::Invalidation;

/// Longest text a string setting takes, unless its schema says less.
pub const MAX_TEXT: usize = 256;
/// Most items a list setting takes.
pub const MAX_LIST: usize = 64;

/// Where a setting appears in the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettingCategory {
    General,
    Appearance,
    Editor,
    Languages,
    Build,
    Debugger,
    VersionControl,
    Terminal,
    Ai,
    Security,
    Performance,
    Advanced,
}

impl SettingCategory {
    pub fn title(self) -> &'static str {
        match self {
            SettingCategory::General => "General",
            SettingCategory::Appearance => "Appearance",
            SettingCategory::Editor => "Editor",
            SettingCategory::Languages => "Languages and frameworks",
            SettingCategory::Build => "Build, execution, deployment",
            SettingCategory::Debugger => "Debugger",
            SettingCategory::VersionControl => "Version control",
            SettingCategory::Terminal => "Terminal",
            SettingCategory::Ai => "AI assistance",
            SettingCategory::Security => "Security and workspace trust",
            SettingCategory::Performance => "Performance",
            SettingCategory::Advanced => "Advanced",
        }
    }
}

/// What a value is, with its bounds.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingKind {
    Bool,
    Integer {
        min: Option<i64>,
        max: Option<i64>,
    },
    Number {
        min: Option<f64>,
        max: Option<f64>,
    },
    Text {
        max_len: usize,
    },
    /// One of these values, each with a title.
    Choice {
        values: Vec<(String, String)>,
    },
    /// A list of text; of these values only, when given.
    List {
        values: Option<Vec<String>>,
    },
    Colour,
}

/// The scopes a setting can be set in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScopeKind {
    Application,
    Language,
}

/// One scope to read or write.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SettingScope {
    Application,
    /// A language id, such as `rust`.
    Language(String),
}

/// Whether the dialog edits it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Editable {
    Yes,
    /// Shown, not edited here: why, and the command that changes it.
    ReadOnly {
        reason: &'static str,
        command: Option<&'static str>,
    },
}

/// How a change takes effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    Live,
    NeedsRestart,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingDescriptor {
    /// Dotted key in `settings.toml` (`editor.tab_size`).
    pub key: String,
    pub title: String,
    pub description: String,
    pub category: SettingCategory,
    pub kind: SettingKind,
    /// As the schema states it; `None` when it states none.
    pub default: Option<Value>,
    pub scopes: Vec<ScopeKind>,
    pub restart_needed: bool,
    /// Never shown or logged in full. No catalogued setting is secret
    /// today; credentials are never settings.
    pub secret: bool,
    pub editable: Editable,
}

/// Where the effective value comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingOrigin {
    Default,
    Application,
    Language(String),
}

/// A setting's value in a scope.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingValue {
    pub effective: Value,
    pub origin: SettingOrigin,
    /// The application value (also when it equals the default).
    pub application: Value,
    /// The language's own value, when a language scope was asked for and
    /// it sets one.
    pub language: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error("there is no setting {0}")]
    Unknown(String),
    #[error("{0}")]
    ReadOnly(String),
    #[error("{key} cannot be set for a language")]
    Scope { key: String },
    #[error("{0}")]
    Invalid(String),
    #[error("the settings could not be saved: {0}")]
    Persist(String),
}

/// Per-key facts the schema cannot state.
struct Meta {
    key: &'static str,
    title: &'static str,
    category: SettingCategory,
    applied: Applied,
    editable: Editable,
}

const fn meta(
    key: &'static str,
    title: &'static str,
    category: SettingCategory,
    applied: Applied,
) -> Meta {
    Meta {
        key,
        title,
        category,
        applied,
        editable: Editable::Yes,
    }
}

const fn read_only(
    key: &'static str,
    title: &'static str,
    category: SettingCategory,
    reason: &'static str,
    command: Option<&'static str>,
) -> Meta {
    Meta {
        key,
        title,
        category,
        applied: Applied::Live,
        editable: Editable::ReadOnly { reason, command },
    }
}

use Applied::{Live, NeedsRestart};
use SettingCategory as C;

/// Every catalogued setting. A schema leaf missing here, or an entry
/// missing from the schema, fails `every_schema_setting_is_catalogued`.
const META: &[Meta] = &[
    // A profile also picks the default theme and the profile's tools,
    // which are read when the session starts.
    meta("profile", "Profile", C::General, NeedsRestart),
    meta("keymap", "Base keymap", C::General, Live),
    meta(
        "appearance.color_theme",
        "Colour theme",
        C::Appearance,
        Live,
    ),
    meta("appearance.file_icons", "File icons", C::Appearance, Live),
    meta(
        "appearance.project_icons",
        "Project icons",
        C::Appearance,
        Live,
    ),
    meta(
        "appearance.workbench_icons",
        "Workbench icons",
        C::Appearance,
        Live,
    ),
    meta(
        "appearance.symbol_icons",
        "Symbol icons",
        C::Appearance,
        Live,
    ),
    meta("appearance.icon_size", "Icon size", C::Appearance, Live),
    meta(
        "appearance.high_contrast",
        "High-contrast icons",
        C::Appearance,
        Live,
    ),
    meta("appearance.typography", "Font profile", C::Appearance, Live),
    meta(
        "appearance.interface_font",
        "Interface font",
        C::Appearance,
        Live,
    ),
    meta(
        "appearance.interface_font_size",
        "Interface text size",
        C::Appearance,
        Live,
    ),
    meta("appearance.editor_font", "Editor font", C::Appearance, Live),
    meta(
        "appearance.editor_line_height",
        "Line height",
        C::Appearance,
        Live,
    ),
    meta(
        "appearance.editor_ligatures",
        "Ligatures",
        C::Appearance,
        Live,
    ),
    meta("font_size", "Font size", C::Editor, Live),
    meta("editor.auto_indent", "Auto-indent", C::Editor, Live),
    meta(
        "editor.auto_close_brackets",
        "Close brackets and quotes",
        C::Editor,
        Live,
    ),
    meta(
        "editor.auto_completion",
        "Complete while typing",
        C::Editor,
        Live,
    ),
    meta(
        "editor.completion_delay_ms",
        "Completion delay (ms)",
        C::Editor,
        Live,
    ),
    meta("editor.indent_guides", "Indent guides", C::Editor, Live),
    meta("editor.format_on_save", "Format on save", C::Editor, Live),
    meta("editor.tab_size", "Tab size", C::Editor, Live),
    meta(
        "editor.insert_spaces",
        "Indent with spaces",
        C::Editor,
        Live,
    ),
    meta(
        "editor.detect_indentation",
        "Detect indentation from the file",
        C::Editor,
        Live,
    ),
    meta("editor.minimap", "Show the minimap", C::Editor, Live),
    meta("inspections.profile", "Inspection profile", C::Editor, Live),
    meta(
        "schemas.enabled",
        "Validate with schemas",
        C::Languages,
        Live,
    ),
    meta(
        "language.analysis",
        "Who answers in general",
        C::Languages,
        Live,
    ),
    meta(
        "language.features.diagnostics",
        "Problems",
        C::Languages,
        Live,
    ),
    meta(
        "language.features.completion",
        "Completion",
        C::Languages,
        Live,
    ),
    meta("language.features.outline", "Outline", C::Languages, Live),
    meta("language.features.folding", "Folding", C::Languages, Live),
    meta(
        "language.features.formatting",
        "Formatting",
        C::Languages,
        Live,
    ),
    meta(
        "language.features.inlay_hints",
        "Inlay hints",
        C::Languages,
        Live,
    ),
    meta(
        "language.features.semantic_colors",
        "Colours by meaning",
        C::Languages,
        Live,
    ),
    meta(
        "language.features.code_lenses",
        "Code lenses",
        C::Languages,
        Live,
    ),
    meta(
        "language.features.symbol_highlights",
        "Symbol highlights",
        C::Languages,
        Live,
    ),
    meta(
        "language_servers.mode",
        "Language server mode",
        C::Languages,
        Live,
    ),
    meta(
        "experiments.servers_load_less",
        "Language servers load less ahead (experimental)",
        C::Languages,
        Live,
    ),
    meta("tests.continuous", "Continuous testing", C::Build, Live),
    meta(
        "experiments.change_impact",
        "Change impact analysis (experimental)",
        C::VersionControl,
        Live,
    ),
    meta(
        "tests.continuous_selection",
        "Continuous testing runs",
        C::Build,
        Live,
    ),
    meta(
        "tests.history_days",
        "Keep test history (days)",
        C::Build,
        Live,
    ),
    meta(
        "profiling.kept_days",
        "Keep kept profiles (days)",
        C::Build,
        Live,
    ),
    meta("startup.mode", "On startup", C::General, Live),
    meta("startup.splash", "Splash screen", C::General, NeedsRestart),
    meta(
        "hosting.enabled",
        "Pull and merge requests (GitHub, GitLab)",
        C::VersionControl,
        Live,
    ),
    meta(
        "resources.sample_when_hidden",
        "Sample resources while the view is hidden",
        C::Performance,
        Live,
    ),
    meta(
        "search.text_index",
        "Text search index",
        C::Performance,
        Live,
    ),
    meta("search.symbol_index", "Symbol index", C::Performance, Live),
    // Read by the host at every request (ADR 0092 budgets, 036).
    meta(
        "ai.budgets.context_tokens",
        "Context per request (tokens)",
        C::Ai,
        Live,
    ),
    meta(
        "ai.budgets.context_items",
        "Context pieces per request",
        C::Ai,
        Live,
    ),
    meta(
        "ai.budgets.agent_tokens",
        "Tokens per agent run",
        C::Ai,
        Live,
    ),
    meta(
        "ai.budgets.agent_tool_calls",
        "Tool calls per agent run",
        C::Ai,
        Live,
    ),
    meta(
        "ai.budgets.agent_minutes",
        "Minutes per agent run",
        C::Ai,
        Live,
    ),
    meta("ai.budgets.agent_cost", "Cost per agent run", C::Ai, Live),
    meta(
        "ai.budgets.session_tokens",
        "Tokens per session (0: no limit)",
        C::Ai,
        Live,
    ),
    // Read at every agent debug start (ADR 0102 budgets, AG-012).
    meta(
        "ai.agent.limits.memory_mib",
        "Agent processes: memory (MiB)",
        C::Ai,
        Live,
    ),
    meta(
        "ai.agent.limits.processes",
        "Agent processes: process count",
        C::Ai,
        Live,
    ),
    meta(
        "ai.agent.limits.cpu_cores",
        "Agent processes: CPU cores",
        C::Ai,
        Live,
    ),
    meta(
        "ai.agent.limits.cpu_minutes",
        "Agent processes: CPU minutes",
        C::Ai,
        Live,
    ),
    meta(
        "ai.agent.limits.sample_ms",
        "Agent processes: sampling interval (ms)",
        C::Ai,
        Live,
    ),
    // Read once per session.
    meta(
        "toolchains.import_login_shell",
        "Use the login shell's PATH",
        C::Build,
        NeedsRestart,
    ),
    read_only(
        "toolchains.sources",
        "Download sources",
        C::Security,
        "Allowing a download source is an approval: change it in settings.toml; every download still asks",
        None,
    ),
    read_only(
        "disabled_extensions",
        "Disabled extensions",
        C::Advanced,
        "Turned on and off in the Extensions view",
        Some(crate::commands::ids::MANAGE_EXTENSIONS),
    ),
    read_only(
        "enabled_extensions",
        "Enabled optional extensions",
        C::Advanced,
        "Turned on and off in the Extensions view",
        Some(crate::commands::ids::MANAGE_EXTENSIONS),
    ),
    // The native app reads `[native]` before its first window.
    meta("native.renderer", "Renderer", C::Advanced, NeedsRestart),
    meta("native.caret", "Caret", C::Appearance, NeedsRestart),
    meta(
        "native.transient_notifications",
        "Notifications shown briefly",
        C::General,
        NeedsRestart,
    ),
];

/// Schema keys that are deliberately not catalogued, with why.
#[cfg(test)]
const LEFT_OUT: &[(&str, &str)] = &[
    ("theme", "deprecated: moved to appearance.color_theme"),
    (
        "editor.rainbow_brackets",
        "deprecated: the Rainbow Brackets extension",
    ),
    (
        "experiments.language_servers",
        "one switch per server on the Experiments page",
    ),
    (
        "search.text_index_off",
        "the switch for this workspace on the Performance page",
    ),
    ("search.defaults", "Sorite's own mark"),
];

/// The settings of `[language.<id>]`, as the schema lists them: those that
/// share their name with an `editor.*` setting override it, and the others
/// exist for languages only (`language.analysis`,
/// `language.features.outline`).
fn language_leaves(schema: &Value) -> Vec<(String, Value)> {
    schema
        .pointer("/properties/language/additionalProperties")
        .map(leaves)
        .unwrap_or_default()
}

fn schema() -> &'static Value {
    static SCHEMA: OnceLock<Value> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        ide_schemas::bundled::find("sorite-settings")
            .map(|b| (*b.value()).clone())
            .unwrap_or(Value::Null)
    })
}

/// Every setting of the schema: those of the application, then those only a
/// language has.
fn all_leaves(schema: &Value) -> Vec<(String, Value)> {
    let mut out = leaves(schema);
    let only: Vec<_> = language_leaves(schema)
        .into_iter()
        .filter(|(k, _)| !out.iter().any(|(o, _)| *o == format!("editor.{k}")))
        .map(|(k, def)| (format!("{LANGUAGE_ONLY}{k}"), def))
        .collect();
    out.extend(only);
    out
}

/// Starts the key of a setting that only a language has.
const LANGUAGE_ONLY: &str = "language.";

/// The schema's leaves that hold one value: dotted key and definition.
fn leaves(schema: &Value) -> Vec<(String, Value)> {
    fn walk(prefix: &str, props: &Map<String, Value>, out: &mut Vec<(String, Value)>) {
        for (name, def) in props {
            let key = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            if let Some(children) = def.get("properties").and_then(Value::as_object) {
                walk(&key, children, out);
                continue;
            }
            let scalar = matches!(
                def.get("type").and_then(Value::as_str),
                Some("boolean" | "integer" | "number" | "string")
            ) || def.get("enum").is_some();
            let list = def.get("type").and_then(Value::as_str) == Some("array")
                && def.get("items").is_some_and(|i| {
                    i.get("enum").is_some() || i.get("type") == Some(&"string".into())
                });
            if scalar || list {
                out.push((key, def.clone()));
            }
        }
    }
    let mut out = Vec::new();
    if let Some(props) = schema.get("properties").and_then(Value::as_object) {
        walk("", props, &mut out);
    }
    out
}

fn kind_of(def: &Value) -> SettingKind {
    let words = |v: &Value| -> Vec<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    if let Some(values) = def.get("enum") {
        return SettingKind::Choice {
            values: words(values)
                .into_iter()
                .map(|v| (v.clone(), title_case(&v)))
                .collect(),
        };
    }
    match def.get("type").and_then(Value::as_str) {
        Some("boolean") => SettingKind::Bool,
        Some("integer") => SettingKind::Integer {
            min: def.get("minimum").and_then(Value::as_i64),
            max: def.get("maximum").and_then(Value::as_i64),
        },
        Some("number") => SettingKind::Number {
            min: def.get("minimum").and_then(Value::as_f64),
            max: def.get("maximum").and_then(Value::as_f64),
        },
        Some("array") => SettingKind::List {
            values: def.get("items").and_then(|i| i.get("enum")).map(words),
        },
        _ if def.get("pattern").and_then(Value::as_str)
            == Some("^#([0-9a-fA-F]{6}|[0-9a-fA-F]{8})$") =>
        {
            SettingKind::Colour
        }
        _ => SettingKind::Text {
            max_len: def
                .get("maxLength")
                .and_then(Value::as_u64)
                .map_or(MAX_TEXT, |n| (n as usize).min(MAX_TEXT)),
        },
    }
}

fn title_case(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Every catalogued setting, in category order then as listed.
pub fn catalogue() -> &'static [SettingDescriptor] {
    static CATALOGUE: OnceLock<Vec<SettingDescriptor>> = OnceLock::new();
    CATALOGUE.get_or_init(|| build(schema()))
}

fn build(schema: &Value) -> Vec<SettingDescriptor> {
    let leaves = all_leaves(schema);
    let language: Vec<String> = language_leaves(schema)
        .into_iter()
        .map(|(k, _)| format!("editor.{k}"))
        .collect();
    let mut out: Vec<SettingDescriptor> = META
        .iter()
        .filter_map(|m| {
            let (_, def) = leaves.iter().find(|(k, _)| k == m.key)?;
            let mut scopes = Vec::new();
            if !m.key.starts_with(LANGUAGE_ONLY) {
                scopes.push(ScopeKind::Application);
            }
            if scopes.is_empty() || language.iter().any(|k| k == m.key) {
                scopes.push(ScopeKind::Language);
            }
            Some(SettingDescriptor {
                key: m.key.to_owned(),
                title: m.title.to_owned(),
                description: def
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                category: m.category,
                kind: kind_of(def),
                default: def.get("default").cloned(),
                scopes,
                restart_needed: m.applied == NeedsRestart,
                secret: false,
                editable: m.editable.clone(),
            })
        })
        .collect();
    out.sort_by_key(|d| d.category);
    out
}

/// The descriptor of `key`.
pub fn descriptor(key: &str) -> Option<&'static SettingDescriptor> {
    catalogue().iter().find(|d| d.key == key)
}

fn get<'a>(root: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(root, |v, k| v.get(k))
}

fn set(root: &mut Value, key: &str, value: Value) -> Result<(), SettingsError> {
    let mut parts: Vec<&str> = key.split('.').collect();
    let last = parts
        .pop()
        .ok_or_else(|| SettingsError::Unknown(key.into()))?;
    let mut at = root;
    for p in parts {
        at = at
            .as_object_mut()
            .ok_or_else(|| SettingsError::Unknown(key.into()))?
            .entry(p)
            .or_insert_with(|| Value::Object(Map::new()));
    }
    at.as_object_mut()
        .ok_or_else(|| SettingsError::Unknown(key.into()))?
        .insert(last.to_owned(), value);
    Ok(())
}

/// The value checked against the descriptor's kind and bounds.
fn validate(d: &SettingDescriptor, value: &Value) -> Result<Value, SettingsError> {
    let bad = |what: &str| {
        Err(SettingsError::Invalid(format!(
            "{} must be {what}",
            d.title
        )))
    };
    match &d.kind {
        SettingKind::Bool if value.is_boolean() => Ok(value.clone()),
        SettingKind::Bool => bad("on or off"),
        SettingKind::Integer { min, max } => match value.as_i64() {
            Some(n) if min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m) => {
                Ok(value.clone())
            }
            _ => bad(&format!(
                "a whole number from {} to {}",
                min.map_or("any".into(), |m| m.to_string()),
                max.map_or("any".into(), |m| m.to_string())
            )),
        },
        SettingKind::Number { min, max } => match value.as_f64() {
            Some(n)
                if n.is_finite() && min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m) =>
            {
                Ok(value.clone())
            }
            _ => bad(&format!(
                "a number from {} to {}",
                min.map_or("any".into(), |m| m.to_string()),
                max.map_or("any".into(), |m| m.to_string())
            )),
        },
        SettingKind::Text { max_len } => match value.as_str() {
            Some(t) if t.chars().count() <= *max_len && !t.chars().any(char::is_control) => {
                Ok(value.clone())
            }
            _ => bad(&format!("text of at most {max_len} characters")),
        },
        SettingKind::Colour => match value.as_str() {
            Some(t)
                if t.starts_with('#')
                    && matches!(t.len(), 7 | 9)
                    && t[1..].chars().all(|c| c.is_ascii_hexdigit()) =>
            {
                Ok(value.clone())
            }
            _ => bad("a colour such as #1e1e2e"),
        },
        SettingKind::Choice { values } => match value.as_str() {
            Some(t) if values.iter().any(|(v, _)| v == t) => Ok(value.clone()),
            _ => bad(&format!(
                "one of {}",
                values
                    .iter()
                    .map(|(v, _)| v.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        },
        SettingKind::List { values } => {
            let items = value.as_array().filter(|a| a.len() <= MAX_LIST);
            let ok = items.is_some_and(|a| {
                let mut seen = std::collections::HashSet::new();
                a.iter().all(|i| {
                    i.as_str().is_some_and(|t| {
                        t.chars().count() <= MAX_TEXT
                            && seen.insert(t)
                            && values.as_ref().is_none_or(|v| v.iter().any(|x| x == t))
                    })
                })
            });
            if ok {
                Ok(value.clone())
            } else {
                bad(&format!("a list of at most {MAX_LIST} different entries"))
            }
        }
    }
}

fn language_id(id: &str) -> Result<&str, SettingsError> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    ok.then_some(id)
        .ok_or_else(|| SettingsError::Invalid(format!("{id:?} is not a language id")))
}

/// The field of `[language.<id>]` a language-scoped key writes.
pub(crate) fn language_field(key: &str) -> &str {
    key.strip_prefix("editor.")
        .or_else(|| key.strip_prefix(LANGUAGE_ONLY))
        .unwrap_or(key)
}

/// Whether a table holds a value anywhere.
fn holds_value(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Object(o) => o.values().any(holds_value),
        _ => true,
    }
}

fn as_json(settings: &Settings) -> Value {
    serde_json::to_value(settings).unwrap_or(Value::Null)
}

/// Settings that are maps of glob to text, edited one entry at a time
/// (NF-R22): `files.associations` (glob to language id) and
/// `schemas.associations` (glob to a bundled schema id, an `https://` URL
/// or a relative path).
pub const MAP_SETTINGS: &[&str] = &["files.associations", "schemas.associations"];

/// Most entries of one map setting (the limit its reader keeps).
pub const MAX_MAP_ENTRIES: usize = 256;
/// Longest schema reference.
const MAX_SCHEMA_REFERENCE: usize = 2048;

/// The entry's glob must compile the way its reader compiles it.
fn check_glob(glob: &str) -> Result<(), SettingsError> {
    let bad = |why: &str| Err(SettingsError::Invalid(format!("{glob:?} {why}")));
    if glob.trim().is_empty() || glob.len() > MAX_TEXT {
        return bad("is not a pattern");
    }
    if glob.chars().any(char::is_control) {
        return bad("has control characters");
    }
    let pattern = if !glob.contains('/') || glob.starts_with("**/") {
        glob.to_owned()
    } else {
        format!("**/{}", glob.trim_start_matches('/'))
    };
    match globset::GlobBuilder::new(&pattern)
        .literal_separator(true)
        .build()
    {
        Ok(_) => Ok(()),
        Err(e) => bad(&format!("is not a valid pattern: {}", e.kind())),
    }
}

fn check_schema_reference(target: &str) -> Result<(), SettingsError> {
    let bad = |why: &str| Err(SettingsError::Invalid(format!("{target:?} {why}")));
    if target.trim().is_empty() || target.len() > MAX_SCHEMA_REFERENCE {
        return bad("is not a schema reference");
    }
    if target.chars().any(char::is_control) {
        return bad("has control characters");
    }
    let lower = target.to_ascii_lowercase();
    if lower.contains("://") && !lower.starts_with("https://") {
        return bad("must be a bundled schema id, an https:// URL or a relative path");
    }
    Ok(())
}

impl Ide {
    /// The entries of a map setting ([`MAP_SETTINGS`]).
    pub fn setting_entries(
        &self,
        key: &str,
    ) -> Result<std::collections::BTreeMap<String, String>, SettingsError> {
        match key {
            "files.associations" => Ok(self.settings.files.associations.clone()),
            "schemas.associations" => Ok(self.settings.schemas.associations.clone()),
            _ => Err(SettingsError::Unknown(key.into())),
        }
    }

    /// Set (`Some`) or remove (`None`) one entry of a map setting.
    /// Validated, saved, then applied: open documents take their language
    /// or schema again. Removing an entry that is not there changes
    /// nothing.
    pub fn set_setting_entry(
        &mut self,
        key: &str,
        entry: &str,
        value: Option<&str>,
    ) -> Result<Applied, SettingsError> {
        if !MAP_SETTINGS.contains(&key) {
            return Err(SettingsError::Unknown(key.into()));
        }
        let mut next = self.settings.clone();
        let map = if key == "files.associations" {
            &mut next.files.associations
        } else {
            &mut next.schemas.associations
        };
        match value {
            Some(value) => {
                check_glob(entry)?;
                if key == "files.associations" {
                    language_id(value)?;
                } else {
                    check_schema_reference(value)?;
                }
                if !map.contains_key(entry) && map.len() >= MAX_MAP_ENTRIES {
                    return Err(SettingsError::Invalid(format!(
                        "at most {MAX_MAP_ENTRIES} associations"
                    )));
                }
                map.insert(entry.to_owned(), value.to_owned());
            }
            None => {
                map.remove(entry);
            }
        }
        if next == self.settings {
            return Ok(Live);
        }
        next.save(&self.config_paths().settings())
            .map_err(|e| SettingsError::Persist(e.to_string()))?;
        self.settings = next;
        if key == "files.associations" {
            self.associations = crate::config::Associations::new(&self.settings.files);
            self.apply_language_changes();
        } else {
            self.rebuild_schema_associations();
        }
        self.mark(Invalidation::Settings {
            keys: vec![key.to_owned()],
        });
        Ok(Live)
    }

    /// Sorite's own settings, described for a settings dialog.
    pub fn settings_catalogue(&self) -> &'static [SettingDescriptor] {
        catalogue()
    }

    /// The value of `key` in `scope`: effective, where it comes from, and
    /// the application and language values.
    pub fn setting(&self, key: &str, scope: &SettingScope) -> Result<SettingValue, SettingsError> {
        let d = descriptor(key).ok_or_else(|| SettingsError::Unknown(key.into()))?;
        let now = as_json(&self.settings);
        let defaults = as_json(&Settings::default());
        if *scope == SettingScope::Application && !d.scopes.contains(&ScopeKind::Application) {
            return Err(SettingsError::Scope { key: key.into() });
        }
        // What applies without a language's own value; for a setting only
        // languages have, its default.
        let application = get(&now, key)
            .cloned()
            .or_else(|| d.default.clone())
            .unwrap_or(Value::Null);
        let language = match scope {
            SettingScope::Application => None,
            SettingScope::Language(id) => {
                if !d.scopes.contains(&ScopeKind::Language) {
                    return Err(SettingsError::Scope { key: key.into() });
                }
                get(&now, &format!("language.{id}.{}", language_field(key)))
                    .filter(|v| !v.is_null())
                    .cloned()
            }
        };
        let (effective, origin) = match (&language, scope) {
            (Some(v), SettingScope::Language(id)) => {
                (v.clone(), SettingOrigin::Language(id.clone()))
            }
            _ if get(&defaults, key).is_none_or(|v| *v == application) => {
                (application.clone(), SettingOrigin::Default)
            }
            _ => (application.clone(), SettingOrigin::Application),
        };
        Ok(SettingValue {
            effective,
            origin,
            application,
            language,
        })
    }

    /// Set `key` in `scope` to `value`. Validated, saved, then applied;
    /// a refused or failed write changes nothing.
    pub fn set_setting(
        &mut self,
        key: &str,
        scope: &SettingScope,
        value: Value,
    ) -> Result<Applied, SettingsError> {
        let d = descriptor(key).ok_or_else(|| SettingsError::Unknown(key.into()))?;
        if let Editable::ReadOnly { reason, .. } = &d.editable {
            return Err(SettingsError::ReadOnly((*reason).to_owned()));
        }
        let value = validate(d, &value)?;
        self.write_setting(d, scope, Some(value))
    }

    /// Remove `key`'s value in `scope`: the default applies again in the
    /// application scope, the application's value in a language scope.
    pub fn reset_setting(
        &mut self,
        key: &str,
        scope: &SettingScope,
    ) -> Result<Applied, SettingsError> {
        let d = descriptor(key).ok_or_else(|| SettingsError::Unknown(key.into()))?;
        if let Editable::ReadOnly { reason, .. } = &d.editable {
            return Err(SettingsError::ReadOnly((*reason).to_owned()));
        }
        self.write_setting(d, scope, None)
    }

    fn write_setting(
        &mut self,
        d: &SettingDescriptor,
        scope: &SettingScope,
        value: Option<Value>,
    ) -> Result<Applied, SettingsError> {
        let mut next = as_json(&self.settings);
        match scope {
            SettingScope::Application => {
                if !d.scopes.contains(&ScopeKind::Application) {
                    return Err(SettingsError::Scope { key: d.key.clone() });
                }
                let value = match value {
                    Some(v) => v,
                    // The type's own default, which the schema states
                    // (from the schema when the section itself is
                    // optional, such as `[ai]`).
                    None => get(&as_json(&Settings::default()), &d.key)
                        .filter(|v| !v.is_null())
                        .cloned()
                        .or_else(|| d.default.clone())
                        .unwrap_or(Value::Null),
                };
                // A budget written before AI is set up must not turn AI
                // on: the new `[ai]` section starts switched off.
                if d.key.starts_with("ai.")
                    && next.get("ai").is_none_or(Value::is_null)
                    && let Some(root) = next.as_object_mut()
                {
                    root.insert("ai".into(), serde_json::json!({"enabled": false}));
                }
                set(&mut next, &d.key, value)?;
            }
            SettingScope::Language(id) => {
                if !d.scopes.contains(&ScopeKind::Language) {
                    return Err(SettingsError::Scope { key: d.key.clone() });
                }
                let id = language_id(id)?;
                let field = language_field(&d.key);
                let path = format!("language.{id}.{field}");
                set(&mut next, &path, value.unwrap_or(Value::Null))?;
                // An override with nothing left is removed.
                if let Some(langs) = next.get_mut("language").and_then(Value::as_object_mut) {
                    langs.retain(|_, v| holds_value(v));
                    if langs.len() > MAX_LANGUAGE_SETTINGS {
                        return Err(SettingsError::Invalid(format!(
                            "at most {MAX_LANGUAGE_SETTINGS} languages have their own settings"
                        )));
                    }
                }
            }
        }
        let next: Settings = serde_json::from_value(next)
            .map_err(|e| SettingsError::Invalid(format!("{}: {e}", d.title)))?;
        if next == self.settings {
            return Ok(if d.restart_needed {
                Applied::NeedsRestart
            } else {
                Applied::Live
            });
        }
        self.apply_setting(&d.key, next)?;
        self.mark(Invalidation::Settings {
            keys: vec![d.key.clone()],
        });
        Ok(if d.restart_needed {
            Applied::NeedsRestart
        } else {
            Applied::Live
        })
    }

    /// Save `next`, then hand the change to the subsystem that owns it.
    fn apply_setting(&mut self, key: &str, next: Settings) -> Result<(), SettingsError> {
        // Settings with their own setter: it validates against live state
        // (an installed theme, a contributed keymap), applies and saves.
        if key.starts_with("appearance.") {
            return self
                .set_appearance(next.appearance)
                .map_err(SettingsError::Invalid);
        }
        match key {
            "keymap" => {
                return self
                    .set_keymap(next.keymap.as_deref())
                    .map_err(SettingsError::Invalid);
            }
            "inspections.profile" => {
                return self
                    .set_inspection_profile(&next.inspections.profile)
                    .map_err(SettingsError::Invalid);
            }
            "tests.continuous" => {
                self.set_continuous_tests(next.tests.continuous);
                return Ok(());
            }
            "tests.history_days" => {
                self.set_test_history_days(next.tests.history_days);
            }
            "search.text_index" => {
                return self
                    .set_text_index(next.search.text_index)
                    .map_err(SettingsError::Persist);
            }
            "search.symbol_index" => {
                return self
                    .set_symbol_index(next.search.symbol_index)
                    .map_err(SettingsError::Persist);
            }
            "resources.sample_when_hidden" => {
                return self
                    .set_resource_sampling_when_hidden(next.resources.sample_when_hidden)
                    .map_err(SettingsError::Persist);
            }
            _ => {}
        }
        // Read where they are used: saving and replacing is applying.
        next.save(&self.config_paths().settings())
            .map_err(|e| SettingsError::Persist(e.to_string()))?;
        let owners = key
            .starts_with(LANGUAGE_ONLY)
            .then(|| self.hidden_diagnostics());
        self.settings = next;
        self.ai_workbench_sync();
        if key == "experiments.servers_load_less" {
            self.reconfigure_all_services();
        }
        if key == "language_servers.mode" {
            let mode = self.settings.language_servers.mode;
            self.services
                .set_policy(crate::session::service_reclaim::service_policy(
                    &self.profile,
                    mode,
                ));
            self.reconfigure_all_services();
        }
        if let Some(hidden) = owners {
            self.feature_owners_changed(&hidden);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_schema_setting_is_catalogued() {
        let schema = schema();
        assert!(!schema.is_null(), "the bundled settings schema");
        let leaves = all_leaves(schema);
        for (key, _) in &leaves {
            let listed =
                META.iter().any(|m| m.key == key) || LEFT_OUT.iter().any(|(k, _)| k == key);
            assert!(
                listed,
                "{key} is in the schema but not catalogued or left out"
            );
        }
        for m in META {
            assert!(
                leaves.iter().any(|(k, _)| k == m.key),
                "{} is catalogued but not in the schema",
                m.key
            );
        }
        assert_eq!(catalogue().len(), META.len());
    }

    #[test]
    fn descriptors_take_types_bounds_and_defaults_from_the_schema() {
        let tab = descriptor("editor.tab_size").unwrap();
        assert_eq!(
            tab.kind,
            SettingKind::Integer {
                min: Some(1),
                max: Some(16)
            }
        );
        assert_eq!(tab.default, Some(Value::from(4)));
        assert_eq!(tab.scopes, [ScopeKind::Application, ScopeKind::Language]);
        let size = descriptor("appearance.icon_size").unwrap();
        assert!(matches!(&size.kind, SettingKind::Choice { values } if values.len() == 3));
        assert!(descriptor("native.renderer").unwrap().restart_needed);
        assert!(matches!(
            descriptor("toolchains.sources").unwrap().editable,
            Editable::ReadOnly { .. }
        ));
        assert!(descriptor("theme").is_none(), "deprecated");
        assert!(catalogue().iter().all(|d| !d.description.is_empty()));
        // Category order.
        assert!(
            catalogue()
                .windows(2)
                .all(|w| w[0].category <= w[1].category)
        );
    }

    #[test]
    fn values_are_checked_against_their_kind() {
        let tab = descriptor("editor.tab_size").unwrap();
        assert!(validate(tab, &Value::from(8)).is_ok());
        assert!(validate(tab, &Value::from(0)).is_err());
        assert!(validate(tab, &Value::from("8")).is_err());
        let levels = descriptor("native.transient_notifications").unwrap();
        assert!(validate(levels, &serde_json::json!(["error"])).is_ok());
        assert!(validate(levels, &serde_json::json!(["error", "error"])).is_err());
        assert!(validate(levels, &serde_json::json!(["loud"])).is_err());
        let profile = descriptor("profile").unwrap();
        assert!(validate(profile, &Value::from("a\nb")).is_err());
    }
}
