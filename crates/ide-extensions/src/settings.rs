//! A settings view generated from contributed settings (format 4, PF-013).
//!
//! Each declared setting becomes one field with a control chosen from its
//! type, its default as text, its scope and its description, so any
//! frontend can draw a settings section without knowing the extension.

use crate::{Contributed, SettingContribution, SettingScope, SettingValue};

/// How a field is edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingControl {
    Toggle,
    Number {
        min: i64,
        max: i64,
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

/// Fields for every contributed setting, grouped by extension in the
/// order contributed.
pub fn setting_fields(settings: &[Contributed<SettingContribution>]) -> Vec<SettingField> {
    settings
        .iter()
        .map(|contributed| {
            let item = &contributed.item;
            let (control, default) = match &item.value {
                SettingValue::Bool { default } => (SettingControl::Toggle, default.to_string()),
                SettingValue::Integer { default, min, max } => (
                    SettingControl::Number {
                        min: *min,
                        max: *max,
                    },
                    default.to_string(),
                ),
                SettingValue::String {
                    default,
                    max_length,
                } => (
                    SettingControl::Text {
                        max_length: *max_length,
                    },
                    default.clone(),
                ),
                SettingValue::Enum {
                    default,
                    values,
                    labels,
                } => (
                    SettingControl::Choice {
                        values: values.clone(),
                        labels: if labels.is_empty() {
                            values.clone()
                        } else {
                            labels.clone()
                        },
                    },
                    default.clone(),
                ),
                SettingValue::List {
                    default,
                    max_items,
                    max_length,
                } => (
                    SettingControl::List {
                        max_items: *max_items,
                        max_length: *max_length,
                    },
                    default.join(", "),
                ),
            };
            SettingField {
                key: contributed.qualified_id(&item.id),
                extension: contributed.extension_id.clone(),
                title: item.title.clone(),
                description: item.description.clone(),
                scope: item.scope(),
                control,
                default,
            }
        })
        .collect()
}
