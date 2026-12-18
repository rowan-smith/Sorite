//! Extension settings (format 2 to 5; PF-013, EM-004A, ADR 0074).
//!
//! Each declared setting becomes one field with a control chosen from its
//! type, so any frontend can draw a settings section without knowing the
//! extension. This module also holds the values: the user's store
//! ([`ExtensionSettingValues`], kept by the host in the user's settings),
//! validation of every write, the effective value with the layer it came
//! from, and the [`ExtensionSettingsView`] that the Extensions tool window
//! and the Settings dialog both draw.
//!
//! Effective value, first that applies (only layers the setting declares):
//!
//! 1. the open workspace's value for the document's language,
//! 2. the open workspace's value,
//! 3. the language's value,
//! 4. the user's value,
//! 5. the declared default.
//!
//! Workspace and language values live in user-owned tables keyed by the
//! workspace's identity and the language id; nothing is read from
//! workspace files. Colour settings bound to appearance roles keep no
//! value here: their value is the ADR 0065 user override of the roles and
//! their default the theme's colours.
//!
//! Everything here is plain data built on request: reading, writing or
//! previewing settings never activates an extension.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::manifest::valid_color;
use crate::{
    Contributed, ExtensionRegistry, SettingContribution, SettingLiteral, SettingScope, SettingValue,
};
use ide_contracts::colour_roles;

/// Values one layer of one extension may hold.
pub const MAX_VALUES_PER_LAYER: usize = 256;
/// Workspaces or languages one extension may hold values for.
pub const MAX_SCOPED_TABLES: usize = 64;
/// Extensions the user's settings may hold values for.
pub const MAX_STORED_EXTENSIONS: usize = 512;
/// Longest search text the settings view accepts.
pub const MAX_SEARCH: usize = 256;

/// How a field is edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingControl {
    Toggle,
    Number {
        min: i64,
        max: i64,
        /// Increment; 1 unless declared.
        step: i64,
        slider: bool,
    },
    Text {
        max_length: usize,
    },
    /// One of `values`, shown as `labels`.
    Choice {
        values: Vec<String>,
        labels: Vec<String>,
    },
    List {
        max_items: usize,
        max_length: usize,
        reorderable: bool,
    },
    /// One colour, `#rrggbb` or `#rrggbbaa`.
    Colour,
    /// Colours in order; bound sequences have `min == max` (one per role).
    /// Always reorderable.
    ColourSequence {
        min: usize,
        max: usize,
    },
}

/// One row of a generated settings section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingField {
    /// `extension/setting`.
    pub key: String,
    pub extension: String,
    pub title: String,
    pub description: String,
    pub scope: SettingScope,
    pub control: SettingControl,
    /// The default, as the control shows it.
    pub default: String,
}

/// The control for a declared value.
pub fn control(value: &SettingValue) -> SettingControl {
    match value {
        SettingValue::Bool { .. } => SettingControl::Toggle,
        SettingValue::Integer {
            min,
            max,
            step,
            slider,
            ..
        } => SettingControl::Number {
            min: *min,
            max: *max,
            step: step.unwrap_or(1),
            slider: *slider,
        },
        SettingValue::String { max_length, .. } => SettingControl::Text {
            max_length: *max_length,
        },
        SettingValue::Enum { values, labels, .. } => SettingControl::Choice {
            values: values.clone(),
            labels: if labels.is_empty() {
                values.clone()
            } else {
                labels.clone()
            },
        },
        SettingValue::List {
            max_items,
            max_length,
            reorderable,
            ..
        } => SettingControl::List {
            max_items: *max_items,
            max_length: *max_length,
            reorderable: *reorderable,
        },
        SettingValue::Colour { .. } => SettingControl::Colour,
        SettingValue::ColourSequence { role, .. } => {
            match role.as_deref().and_then(colour_roles::sequence) {
                Some(sequence) => SettingControl::ColourSequence {
                    min: sequence.len(),
                    max: sequence.len(),
                },
                None => SettingControl::ColourSequence {
                    min: colour_roles::MIN_SEQUENCE,
                    max: colour_roles::MAX_SEQUENCE,
                },
            }
        }
    }
}

/// Fields for every contributed setting, grouped by extension in the
/// order contributed.
pub fn setting_fields(settings: &[Contributed<SettingContribution>]) -> Vec<SettingField> {
    settings
        .iter()
        .map(|contributed| {
            let item = &contributed.item;
            let default = match declared_default(&item.value) {
                Some(SettingData::Bool(b)) => b.to_string(),
                Some(SettingData::Integer(n)) => n.to_string(),
                Some(SettingData::Text(t)) => t,
                Some(SettingData::List(items)) => items.join(", "),
                None => String::new(),
            };
            SettingField {
                key: contributed.qualified_id(&item.id),
                extension: contributed.extension_id.clone(),
                title: item.title.clone(),
                description: item.description.clone(),
                scope: item.scope(),
                control: control(&item.value),
                default,
            }
        })
        .collect()
}

/// A setting's value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingData {
    Bool(bool),
    Integer(i64),
    /// Text, a choice or a colour.
    Text(String),
    /// A list or a colour sequence.
    List(Vec<String>),
}

impl SettingData {
    /// The stored form.
    pub fn to_toml(&self) -> toml::Value {
        match self {
            SettingData::Bool(b) => toml::Value::Boolean(*b),
            SettingData::Integer(n) => toml::Value::Integer(*n),
            SettingData::Text(t) => toml::Value::String(t.clone()),
            SettingData::List(items) => {
                toml::Value::Array(items.iter().cloned().map(toml::Value::String).collect())
            }
        }
    }

    /// Read a stored value; `None` for a shape no setting has.
    pub fn from_toml(value: &toml::Value) -> Option<SettingData> {
        Some(match value {
            toml::Value::Boolean(b) => SettingData::Bool(*b),
            toml::Value::Integer(n) => SettingData::Integer(*n),
            toml::Value::String(s) => SettingData::Text(s.clone()),
            toml::Value::Array(items) => SettingData::List(
                items
                    .iter()
                    .map(|v| v.as_str().map(str::to_owned))
                    .collect::<Option<_>>()?,
            ),
            _ => return None,
        })
    }

    fn matches(&self, literal: &SettingLiteral) -> bool {
        match (self, literal) {
            (SettingData::Bool(a), SettingLiteral::Bool(b)) => a == b,
            (SettingData::Integer(a), SettingLiteral::Integer(b)) => a == b,
            (SettingData::Text(a), SettingLiteral::String(b)) => a == b,
            _ => false,
        }
    }
}

/// Why a value or a write was refused. Refused writes change nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingError {
    #[error("no extension `{0}`")]
    UnknownExtension(String),
    #[error("`{0}` is not a setting of this extension")]
    UnknownSetting(String),
    #[error("expected {0}")]
    WrongType(&'static str),
    #[error("{value} is outside {min} to {max}")]
    OutOfRange { value: i64, min: i64, max: i64 },
    #[error("{value} is not a multiple of {step} from {min}")]
    OffStep { value: i64, step: i64, min: i64 },
    #[error("longer than {0} bytes")]
    TooLong(usize),
    #[error("`{0}` is not one of the choices")]
    NotAChoice(String),
    #[error("more than {0} items")]
    TooManyItems(usize),
    #[error("`{0}` is not a colour (#rrggbb or #rrggbbaa)")]
    NotAColour(String),
    #[error("give {min} to {max} colours")]
    SequenceLength { min: usize, max: usize },
    #[error("this setting cannot be set for {0}")]
    ScopeNotDeclared(&'static str),
    #[error("open a workspace to set a workspace value")]
    NoWorkspace,
    #[error("too many stored values (limit {0})")]
    TooManyValues(usize),
    #[error("could not save settings: {0}")]
    Persist(String),
}

/// Check `data` against a declaration; the value to store (colours in
/// lower case).
pub fn validate(value: &SettingValue, data: &SettingData) -> Result<SettingData, SettingError> {
    let colour = |c: &str| {
        if valid_color(c) {
            Ok(c.to_ascii_lowercase())
        } else {
            Err(SettingError::NotAColour(c.to_owned()))
        }
    };
    match (value, data) {
        (SettingValue::Bool { .. }, SettingData::Bool(_)) => Ok(data.clone()),
        (SettingValue::Integer { min, max, step, .. }, SettingData::Integer(n)) => {
            if n < min || n > max {
                return Err(SettingError::OutOfRange {
                    value: *n,
                    min: *min,
                    max: *max,
                });
            }
            if let Some(step) = step
                && (i128::from(*n) - i128::from(*min)) % i128::from(*step) != 0
            {
                return Err(SettingError::OffStep {
                    value: *n,
                    step: *step,
                    min: *min,
                });
            }
            Ok(data.clone())
        }
        (SettingValue::String { max_length, .. }, SettingData::Text(t)) => {
            if t.len() > *max_length {
                Err(SettingError::TooLong(*max_length))
            } else {
                Ok(data.clone())
            }
        }
        (SettingValue::Enum { values, .. }, SettingData::Text(t)) => {
            if values.contains(t) {
                Ok(data.clone())
            } else {
                Err(SettingError::NotAChoice(t.clone()))
            }
        }
        (
            SettingValue::List {
                max_items,
                max_length,
                ..
            },
            SettingData::List(items),
        ) => {
            if items.len() > *max_items {
                Err(SettingError::TooManyItems(*max_items))
            } else if items.iter().any(|i| i.len() > *max_length) {
                Err(SettingError::TooLong(*max_length))
            } else {
                Ok(data.clone())
            }
        }
        (SettingValue::Colour { .. }, SettingData::Text(t)) => Ok(SettingData::Text(colour(t)?)),
        (SettingValue::ColourSequence { role, .. }, SettingData::List(items)) => {
            let (min, max) = match role.as_deref().and_then(colour_roles::sequence) {
                Some(s) => (s.len(), s.len()),
                None => (colour_roles::MIN_SEQUENCE, colour_roles::MAX_SEQUENCE),
            };
            if !(min..=max).contains(&items.len()) {
                return Err(SettingError::SequenceLength { min, max });
            }
            Ok(SettingData::List(
                items.iter().map(|c| colour(c)).collect::<Result<_, _>>()?,
            ))
        }
        (value, _) => Err(SettingError::WrongType(match value {
            SettingValue::Bool { .. } => "true or false",
            SettingValue::Integer { .. } => "a whole number",
            SettingValue::String { .. } | SettingValue::Enum { .. } => "text",
            SettingValue::List { .. } => "a list of text",
            SettingValue::Colour { .. } => "a colour",
            SettingValue::ColourSequence { .. } => "a list of colours",
        })),
    }
}

/// The declared default; `None` for colours bound to roles (the theme's).
pub fn declared_default(value: &SettingValue) -> Option<SettingData> {
    Some(match value {
        SettingValue::Bool { default } => SettingData::Bool(*default),
        SettingValue::Integer { default, .. } => SettingData::Integer(*default),
        SettingValue::String { default, .. } | SettingValue::Enum { default, .. } => {
            SettingData::Text(default.clone())
        }
        SettingValue::List { default, .. } => SettingData::List(default.clone()),
        SettingValue::Colour { role: Some(_), .. }
        | SettingValue::ColourSequence { role: Some(_), .. } => return None,
        SettingValue::Colour { default, .. } => SettingData::Text(default.clone()?),
        SettingValue::ColourSequence { default, .. } => SettingData::List(default.clone()),
    })
}

/// Where a value is stored or came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "scope", content = "language")]
pub enum SettingLayer {
    /// The declaration's default, or for role-bound colours the theme's.
    Default,
    /// The user's settings; for role-bound colours the appearance override.
    User,
    /// The user's value for one language.
    Language(String),
    /// The user's value for the open workspace.
    Workspace,
    /// The user's value for the open workspace and one language.
    WorkspaceLanguage(String),
}

impl SettingLayer {
    fn scope_name(&self) -> &'static str {
        match self {
            SettingLayer::Default => "the default",
            SettingLayer::User => "user settings",
            SettingLayer::Language(_) => "a language",
            SettingLayer::Workspace => "a workspace",
            SettingLayer::WorkspaceLanguage(_) => "a workspace language",
        }
    }
}

/// One extension's stored values, in the user's settings as
/// `[extensions."<id>"]`. Values are kept as written: a value that no
/// longer validates is ignored with a note, and values of settings the
/// extension no longer declares are kept until *reset all*.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ExtensionSettingValues {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, toml::Value>,
    /// By language id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub language: BTreeMap<String, BTreeMap<String, toml::Value>>,
    /// By workspace identity (the host's workspace key).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspace: BTreeMap<String, BTreeMap<String, toml::Value>>,
    /// By workspace identity, then language id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspace_language: BTreeMap<String, BTreeMap<String, BTreeMap<String, toml::Value>>>,
}

impl ExtensionSettingValues {
    pub fn is_empty(&self) -> bool {
        self.settings.is_empty()
            && self.language.is_empty()
            && self.workspace.is_empty()
            && self.workspace_language.is_empty()
    }

    fn layer(
        &self,
        layer: &SettingLayer,
        workspace: &str,
    ) -> Option<&BTreeMap<String, toml::Value>> {
        match layer {
            SettingLayer::Default => None,
            SettingLayer::User => Some(&self.settings),
            SettingLayer::Language(l) => self.language.get(l),
            SettingLayer::Workspace => self.workspace.get(workspace),
            SettingLayer::WorkspaceLanguage(l) => self
                .workspace_language
                .get(workspace)
                .and_then(|w| w.get(l)),
        }
    }

    /// The stored value of `key` in one layer.
    pub fn get(&self, layer: &SettingLayer, workspace: &str, key: &str) -> Option<&toml::Value> {
        self.layer(layer, workspace).and_then(|m| m.get(key))
    }

    /// Store a value, refusing past the bounds.
    pub fn set(
        &mut self,
        layer: &SettingLayer,
        workspace: &str,
        key: &str,
        value: toml::Value,
    ) -> Result<(), SettingError> {
        fn put(
            map: &mut BTreeMap<String, toml::Value>,
            key: &str,
            value: toml::Value,
        ) -> Result<(), SettingError> {
            if !map.contains_key(key) && map.len() >= MAX_VALUES_PER_LAYER {
                return Err(SettingError::TooManyValues(MAX_VALUES_PER_LAYER));
            }
            map.insert(key.to_owned(), value);
            Ok(())
        }
        fn table<'a, V: Default>(
            tables: &'a mut BTreeMap<String, V>,
            name: &str,
        ) -> Result<&'a mut V, SettingError> {
            if !tables.contains_key(name) && tables.len() >= MAX_SCOPED_TABLES {
                return Err(SettingError::TooManyValues(MAX_SCOPED_TABLES));
            }
            Ok(tables.entry(name.to_owned()).or_default())
        }
        match layer {
            SettingLayer::Default => Err(SettingError::ScopeNotDeclared("the default")),
            SettingLayer::User => put(&mut self.settings, key, value),
            SettingLayer::Language(l) => put(table(&mut self.language, l)?, key, value),
            SettingLayer::Workspace => put(table(&mut self.workspace, workspace)?, key, value),
            SettingLayer::WorkspaceLanguage(l) => put(
                table(table(&mut self.workspace_language, workspace)?, l)?,
                key,
                value,
            ),
        }
    }

    /// Remove one layer's value; whether there was one. Empty tables go.
    pub fn remove(&mut self, layer: &SettingLayer, workspace: &str, key: &str) -> bool {
        let removed = match layer {
            SettingLayer::Default => false,
            SettingLayer::User => self.settings.remove(key).is_some(),
            SettingLayer::Language(l) => self
                .language
                .get_mut(l)
                .is_some_and(|m| m.remove(key).is_some()),
            SettingLayer::Workspace => self
                .workspace
                .get_mut(workspace)
                .is_some_and(|m| m.remove(key).is_some()),
            SettingLayer::WorkspaceLanguage(l) => self
                .workspace_language
                .get_mut(workspace)
                .and_then(|w| w.get_mut(l))
                .is_some_and(|m| m.remove(key).is_some()),
        };
        self.language.retain(|_, m| !m.is_empty());
        self.workspace.retain(|_, m| !m.is_empty());
        for w in self.workspace_language.values_mut() {
            w.retain(|_, m| !m.is_empty());
        }
        self.workspace_language.retain(|_, w| !w.is_empty());
        removed
    }

    /// Every key stored in any layer.
    pub fn keys(&self) -> std::collections::BTreeSet<&str> {
        let mut keys: std::collections::BTreeSet<&str> =
            self.settings.keys().map(String::as_str).collect();
        for m in self.language.values().chain(self.workspace.values()) {
            keys.extend(m.keys().map(String::as_str));
        }
        for w in self.workspace_language.values() {
            for m in w.values() {
                keys.extend(m.keys().map(String::as_str));
            }
        }
        keys
    }
}

/// Whether `value` is `#rrggbb` or `#rrggbbaa`.
pub fn is_colour(value: &str) -> bool {
    valid_color(value)
}

/// What resolution needs besides the stored values.
#[derive(Debug, Clone, Copy)]
pub struct SettingsContext<'a> {
    /// The open workspace's identity; `None` without a workspace.
    pub workspace: Option<&'a str>,
    /// The language a value is wanted for (the active document's).
    pub language: Option<&'a str>,
    /// ADR 0065 user colour overrides, by role.
    pub colours: &'a BTreeMap<String, String>,
    /// Colours the active theme defines, by role (EM-005A); the role
    /// sequence's fallbacks apply where it defines none.
    pub theme_colours: &'a BTreeMap<String, String>,
    /// Whether the active theme is dark (picks the fallbacks).
    pub dark: bool,
}

impl SettingsContext<'_> {
    fn theme_colour(&self, role: &str) -> Option<String> {
        if let Some(c) = self.theme_colours.get(role) {
            return Some(c.clone());
        }
        let (sequence, n) = colour_roles::role(role)?;
        Some(sequence.fallback(self.dark)[n - 1].to_owned())
    }

    fn override_colour(&self, role: &str) -> Option<String> {
        self.colours.get(role).filter(|c| valid_color(c)).cloned()
    }
}

/// The roles a bound colour setting edits, in order.
pub fn bound_roles(setting: &SettingContribution) -> Vec<String> {
    match &setting.value {
        SettingValue::Colour {
            role: Some(role), ..
        } => vec![role.clone()],
        SettingValue::ColourSequence {
            role: Some(prefix), ..
        } => colour_roles::sequence(prefix)
            .map(|s| s.roles().collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// A setting's value, where it came from and why a stored value was
/// passed over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effective {
    pub value: SettingData,
    pub source: SettingLayer,
    /// The default (for bound colours, the theme's colours).
    pub default: SettingData,
    /// A stored value that no longer validates, and why it was ignored.
    pub note: Option<String>,
    /// Layers holding a value for this setting (to offer reset).
    pub stored_in: Vec<SettingLayer>,
}

/// Layers `setting` may be set in, most specific first, for `cx`.
pub fn layers(setting: &SettingContribution, cx: &SettingsContext) -> Vec<SettingLayer> {
    let workspace = setting.allows(SettingScope::Workspace) && cx.workspace.is_some();
    let language = setting.allows(SettingScope::Language);
    let mut layers = Vec::new();
    if let Some(l) = cx.language
        && workspace
        && language
    {
        layers.push(SettingLayer::WorkspaceLanguage(l.to_owned()));
    }
    if workspace {
        layers.push(SettingLayer::Workspace);
    }
    if let Some(l) = cx.language
        && language
    {
        layers.push(SettingLayer::Language(l.to_owned()));
    }
    layers.push(SettingLayer::User);
    layers
}

/// The effective value of one setting.
pub fn effective(
    setting: &SettingContribution,
    stored: Option<&ExtensionSettingValues>,
    cx: &SettingsContext,
) -> Effective {
    let roles = bound_roles(setting);
    if !roles.is_empty() {
        let defaults: Vec<String> = roles
            .iter()
            .map(|r| cx.theme_colour(r).unwrap_or_default())
            .collect();
        let overrides: Vec<Option<String>> = roles.iter().map(|r| cx.override_colour(r)).collect();
        let any = overrides.iter().any(Option::is_some);
        let values: Vec<String> = overrides
            .into_iter()
            .zip(&defaults)
            .map(|(o, d)| o.unwrap_or_else(|| d.clone()))
            .collect();
        let pack = |v: Vec<String>| match setting.value {
            SettingValue::Colour { .. } => {
                SettingData::Text(v.into_iter().next().unwrap_or_default())
            }
            _ => SettingData::List(v),
        };
        let source = if any {
            SettingLayer::User
        } else {
            SettingLayer::Default
        };
        return Effective {
            value: pack(values),
            stored_in: if any {
                vec![SettingLayer::User]
            } else {
                Vec::new()
            },
            source,
            default: pack(defaults),
            note: None,
        };
    }
    let default = declared_default(&setting.value).unwrap_or(SettingData::Text(String::new()));
    let workspace = cx.workspace.unwrap_or_default();
    let mut note = None;
    let mut found = None;
    let mut stored_in = Vec::new();
    for layer in layers(setting, cx) {
        let Some(raw) = stored.and_then(|s| s.get(&layer, workspace, &setting.id)) else {
            continue;
        };
        stored_in.push(layer.clone());
        if found.is_some() {
            continue;
        }
        let checked = SettingData::from_toml(raw)
            .ok_or(SettingError::WrongType("a supported value"))
            .and_then(|data| validate(&setting.value, &data));
        match checked {
            Ok(value) => found = Some((value, layer)),
            Err(why) if note.is_none() => {
                note = Some(format!(
                    "the value in {} is ignored: {why}",
                    layer.scope_name()
                ));
            }
            Err(_) => {}
        }
    }
    let (value, source) = found.unwrap_or_else(|| (default.clone(), SettingLayer::Default));
    Effective {
        value,
        source,
        default,
        note,
        stored_in,
    }
}

/// One field of the settings view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingView {
    /// The setting id within the extension.
    pub id: String,
    /// `extension/setting`.
    pub key: String,
    pub title: String,
    pub description: String,
    pub control: SettingControl,
    pub value: SettingData,
    pub default: SettingData,
    pub source: SettingLayer,
    /// Layers a value may be written to now, most specific first.
    pub writable: Vec<SettingLayer>,
    /// Layers that hold a value (each can be reset).
    pub stored_in: Vec<SettingLayer>,
    /// Whether its `visible_when` holds.
    pub visible: bool,
    /// A stored value that was ignored, and why.
    pub note: Option<String>,
    /// The appearance roles a bound colour setting edits.
    pub roles: Vec<String>,
    /// Colours drawn on the host's fixed sample, for colour sequences.
    pub preview: Vec<String>,
}

/// A titled group of fields, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingGroupView {
    /// `None` for settings outside any group (shown first).
    pub id: Option<String>,
    pub title: String,
    pub fields: Vec<SettingView>,
}

/// One extension's settings, for the Extensions tool window and the
/// Settings dialog (ADR 0074). Built on request; never kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionSettingsView {
    pub extension: String,
    pub name: String,
    pub enabled: bool,
    /// The search text applied (trimmed, bounded).
    pub search: String,
    pub groups: Vec<SettingGroupView>,
    /// Declared settings.
    pub total: usize,
    /// Fields matching the search (visible or not).
    pub matched: usize,
    /// Stored keys this version no longer declares: kept, ignored, and
    /// dropped by reset all.
    pub ignored: Vec<String>,
}

impl ExtensionSettingsView {
    /// Build the view for extension `id` (enabled or not), or `None` for
    /// an unknown id. Activates nothing.
    pub fn build(
        registry: &ExtensionRegistry,
        id: &str,
        stored: Option<&ExtensionSettingValues>,
        cx: &SettingsContext,
        search: &str,
    ) -> Option<ExtensionSettingsView> {
        let record = registry.get(id)?;
        let manifest = record.manifest.as_ref()?;
        let declared = &manifest.contributes.settings;
        let search: String = search.trim().chars().take(MAX_SEARCH).collect();
        let needle = search.to_lowercase();

        let effective: Vec<Effective> = declared.iter().map(|s| effective(s, stored, cx)).collect();
        let value_of = |name: &str| {
            declared
                .iter()
                .position(|s| s.id == name)
                .map(|i| &effective[i].value)
        };

        let mut fields: Vec<(Option<&str>, i32, usize, SettingView)> = Vec::new();
        for (i, (setting, eff)) in declared.iter().zip(&effective).enumerate() {
            let matches = needle.is_empty()
                || [&setting.title, &setting.description, &setting.id]
                    .iter()
                    .any(|t| t.to_lowercase().contains(&needle));
            if !matches {
                continue;
            }
            let visible = setting
                .visible_when
                .as_ref()
                .is_none_or(|w| value_of(&w.setting).is_some_and(|v| v.matches(&w.equals)));
            let roles = bound_roles(setting);
            let preview = match (&setting.value, &eff.value) {
                (SettingValue::ColourSequence { .. }, SettingData::List(c)) => c.clone(),
                _ => Vec::new(),
            };
            let writable = if roles.is_empty() {
                layers(setting, cx)
            } else {
                vec![SettingLayer::User]
            };
            fields.push((
                setting.group.as_deref(),
                setting.order.unwrap_or(0),
                i,
                SettingView {
                    id: setting.id.clone(),
                    key: format!("{}/{}", manifest.id, setting.id),
                    title: setting.title.clone(),
                    description: setting.description.clone(),
                    control: control(&setting.value),
                    value: eff.value.clone(),
                    default: eff.default.clone(),
                    source: eff.source.clone(),
                    writable,
                    stored_in: eff.stored_in.clone(),
                    visible,
                    note: eff.note.clone(),
                    roles,
                    preview,
                },
            ));
        }
        let matched = fields.len();
        fields.sort_by_key(|(_, order, i, _)| (*order, *i));

        let mut order: Vec<(i32, usize, &crate::SettingGroup)> = manifest
            .contributes
            .setting_groups
            .iter()
            .enumerate()
            .map(|(i, g)| (g.order, i, g))
            .collect();
        order.sort_by_key(|(o, i, _)| (*o, *i));
        let mut groups = Vec::new();
        let ungrouped: Vec<SettingView> = fields
            .iter()
            .filter(|(g, ..)| g.is_none())
            .map(|(.., f)| f.clone())
            .collect();
        if !ungrouped.is_empty() {
            groups.push(SettingGroupView {
                id: None,
                title: String::new(),
                fields: ungrouped,
            });
        }
        for (_, _, group) in order {
            let members: Vec<SettingView> = fields
                .iter()
                .filter(|(g, ..)| *g == Some(group.id.as_str()))
                .map(|(.., f)| f.clone())
                .collect();
            if !members.is_empty() {
                groups.push(SettingGroupView {
                    id: Some(group.id.clone()),
                    title: group.title.clone(),
                    fields: members,
                });
            }
        }

        let ignored = stored
            .map(|s| {
                s.keys()
                    .into_iter()
                    .filter(|k| !declared.iter().any(|d| d.id == *k))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Some(ExtensionSettingsView {
            extension: manifest.id.clone(),
            name: manifest.name.clone(),
            enabled: record.state == crate::ExtensionState::Enabled,
            search,
            groups,
            total: declared.len(),
            matched,
            ignored,
        })
    }

    /// Every field, in display order.
    pub fn fields(&self) -> impl Iterator<Item = &SettingView> {
        self.groups.iter().flat_map(|g| g.fields.iter())
    }

    pub fn field(&self, id: &str) -> Option<&SettingView> {
        self.fields().find(|f| f.id == id)
    }
}

/// Whether `setting` may be written to `layer` given the context.
pub fn check_layer(
    setting: &SettingContribution,
    layer: &SettingLayer,
    cx: &SettingsContext,
) -> Result<(), SettingError> {
    let bound = !bound_roles(setting).is_empty();
    let needs_workspace = matches!(
        layer,
        SettingLayer::Workspace | SettingLayer::WorkspaceLanguage(_)
    );
    let declared = match layer {
        SettingLayer::Default => false,
        SettingLayer::User => true,
        SettingLayer::Language(_) => !bound && setting.allows(SettingScope::Language),
        SettingLayer::Workspace => !bound && setting.allows(SettingScope::Workspace),
        SettingLayer::WorkspaceLanguage(_) => {
            !bound
                && setting.allows(SettingScope::Workspace)
                && setting.allows(SettingScope::Language)
        }
    };
    if !declared {
        return Err(SettingError::ScopeNotDeclared(layer.scope_name()));
    }
    if needs_workspace && cx.workspace.is_none() {
        return Err(SettingError::NoWorkspace);
    }
    Ok(())
}
