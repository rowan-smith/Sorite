//! The settings dialog (unified UI U16, NF-023): a searchable modal with
//! categories on the left and the chosen page on the right.
//!
//! Every field shows a real setting of the core, its effective value and
//! where that value comes from. A category is listed only when it has
//! something to show. Values are kept as a draft until Apply or OK, with
//! one exception: appearance changes are applied at once so the whole
//! window previews them, and Cancel puts the values the dialog opened with
//! back. Extension settings are written as they are changed, as in the
//! Extensions tool window, whose component the Extensions page embeds.
//!
//! Most fields come from the core's settings catalogue (NF-R21): its
//! descriptors say the kind, bounds, scopes and whether a restart is
//! needed, and the core validates every write. A few settings have their
//! own fields here: appearance (for the live preview), the keymap (a
//! choice of the keymaps extensions contribute), predictive debugging and
//! continuous testing (an experiment).

use ide_core::Ide;
use ide_core::appearance::{AppearanceSettings, IconSize, builtin_pack};
use ide_core::contracts::appearance::Slot;
use ide_core::settings_catalogue::{
    Editable, ScopeKind, SettingCategory, SettingDescriptor, SettingKind, SettingOrigin,
    SettingScope, SettingValue,
};
use serde_json::Value as Json;

use super::extensions::Pane;
use super::tokens;
use super::toolchains::Toolchains;

/// A category of the dialog, in the order U16 lists them; Experiments is
/// always last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    General,
    Appearance,
    Editor,
    Languages,
    Extensions,
    Keymap,
    Build,
    Debugger,
    VersionControl,
    Database,
    Terminal,
    Ai,
    Security,
    Performance,
    Advanced,
    Experiments,
}

impl Category {
    pub const ALL: [Category; 16] = [
        Category::General,
        Category::Appearance,
        Category::Editor,
        Category::Languages,
        Category::Extensions,
        Category::Keymap,
        Category::Build,
        Category::Debugger,
        Category::VersionControl,
        Category::Database,
        Category::Terminal,
        Category::Ai,
        Category::Security,
        Category::Performance,
        Category::Advanced,
        Category::Experiments,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Category::General => "General",
            Category::Appearance => "Appearance",
            Category::Editor => "Editor",
            Category::Languages => "Languages and Frameworks",
            Category::Extensions => "Extensions",
            Category::Keymap => "Keymap",
            Category::Build => "Build, Execution and Deployment",
            Category::Debugger => "Debugger",
            Category::VersionControl => "Version Control",
            Category::Database => "Database",
            Category::Terminal => "Terminal",
            Category::Ai => "AI Assistance",
            Category::Security => "Security and Workspace Trust",
            Category::Performance => "Performance",
            Category::Advanced => "Advanced",
            Category::Experiments => "Experiments",
        }
    }
}

/// What a field holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// One of `options` (value, label).
    Choice {
        selected: String,
        options: Vec<(String, String)>,
    },
    Toggle(bool),
    Number {
        value: f64,
        min: Option<f64>,
        max: Option<f64>,
        integer: bool,
    },
    Text {
        text: String,
        max_len: usize,
    },
    /// A list of text, edited as one comma-separated line.
    List(Vec<String>),
    /// `#rrggbb` or `#rrggbbaa`.
    Colour(String),
    /// Shown, not edited here: the value, why, and the command that
    /// changes it.
    ReadOnly {
        text: String,
        reason: &'static str,
        command: Option<&'static str>,
    },
}

/// The value a field is set to.
#[derive(Debug, Clone, PartialEq)]
pub enum Set {
    Choice(String),
    Toggle(bool),
    /// A catalogued setting's new value (the core validates it on Apply).
    Json(Json),
}

impl Set {
    /// A number (rounded for an integer setting).
    pub fn number(v: f64, integer: bool) -> Self {
        Set::Json(if integer {
            Json::from(v.round() as i64)
        } else {
            Json::from(v)
        })
    }

    pub fn text(t: &str) -> Self {
        Set::Json(Json::String(t.to_owned()))
    }

    /// A comma-separated line as a list (empty items dropped).
    pub fn list(line: &str) -> Self {
        Set::Json(Json::Array(
            line.split(',')
                .map(str::trim)
                .filter(|i| !i.is_empty())
                .map(|i| Json::String(i.to_owned()))
                .collect(),
        ))
    }
}

/// A pending change of a catalogued setting.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Set(Json),
    /// Back to the default (or, in a language scope, the application's).
    Reset,
}

/// One setting on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub id: &'static str,
    pub category: Category,
    pub title: &'static str,
    pub description: String,
    /// The draft value.
    pub value: Value,
    /// Where the effective value comes from: "Default" or the layer that
    /// sets it.
    pub origin: String,
    /// The draft differs from what is saved.
    pub changed: bool,
    /// Applied at once for a live preview (Cancel restores it).
    pub live: bool,
    /// Takes effect after a restart.
    pub restart: bool,
    /// Can be set for one language (the page offers the scope).
    pub scoped: bool,
}

/// A planned feature the Experiments page lists as not available yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub name: String,
    pub place: String,
    pub missing: String,
    pub package: String,
}

/// The planned controls of the UI-001 inventory (its source data, built
/// in; regenerated with the inventory).
pub fn planned() -> Vec<Planned> {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../docs/docs/roadmap/data/unified-ui-inventory.json"
    ))
    .unwrap_or_default();
    let text = |v: &serde_json::Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
    data["planned"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .map(|r| Planned {
                    name: text(r, "name"),
                    place: text(r, "place"),
                    missing: text(r, "missing"),
                    package: text(r, "package"),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The values the dialog edits.
#[derive(Debug, Clone, PartialEq)]
pub struct Values {
    pub appearance: AppearanceSettings,
    pub keymap: Option<String>,
    pub prediction: bool,
    pub continuous_tests: bool,
    /// The text index in the open workspace, while it is on at all.
    pub text_index_here: bool,
    /// Experimental language servers, by provider id: on or off.
    pub experimental_servers: std::collections::BTreeMap<&'static str, bool>,
}

impl Values {
    pub fn read(ide: &Ide) -> Self {
        let s = ide.settings();
        Self {
            appearance: ide.appearance().settings().clone(),
            keymap: ide.selected_keymap().map(str::to_owned),
            prediction: s.prediction.enabled,
            continuous_tests: s.tests.continuous,
            text_index_here: !ide.text_index_off_here(),
            experimental_servers: ide
                .experimental_servers()
                .into_iter()
                .map(|(server, on)| (server.id, on))
                .collect(),
        }
    }
}

/// An extension listed on the Extensions page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionEntry {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

/// Bound on the extensions the Extensions page lists.
pub const MAX_EXTENSIONS: usize = 256;

/// The open dialog.
#[derive(Debug, Clone)]
pub struct Settings {
    pub query: String,
    pub category: Category,
    /// What the settings were when the dialog opened or last applied.
    pub original: Values,
    pub draft: Values,
    /// The theme in use when the dialog opened or last applied (it can
    /// come from an older `theme` key that `[appearance]` does not hold).
    pub theme_at_open: String,
    /// Refusals from the core, shown above the page until the next change.
    pub errors: Vec<String>,
    /// Extensions with settings (read when the dialog opens and when the
    /// core says extensions changed).
    pub extensions: Vec<ExtensionEntry>,
    /// The embedded extension settings component (ADR 0074).
    pub pane: Pane,
    /// The development environment pages (read only while they show).
    pub toolchains: Toolchains,
    /// Where catalogued settings are read and written.
    pub scope: SettingScope,
    /// Catalogued settings' values in `scope` (read when the dialog opens,
    /// the scope changes, or the core says settings changed).
    pub values: std::collections::BTreeMap<&'static str, SettingValue>,
    /// Pending changes of catalogued settings, with their scope.
    pub edits: Vec<(&'static str, SettingScope, Edit)>,
    /// Catalogued settings that can be set per language.
    pub scoped: std::collections::BTreeSet<&'static str>,
    /// The scopes offered (read when the dialog opens).
    pub languages: Vec<(SettingScope, String)>,
    /// The installed font families and whether each has a fixed width,
    /// from the frontend (none until it has read them).
    pub installed_fonts: Vec<(String, bool)>,
}

/// Longest comma-separated line a list field takes.
pub const MAX_LIST_TEXT: usize = 4096;

/// Settings with their own fields in this dialog, left out of the
/// catalogue's.
const OWN_FIELDS: &[&str] = &[
    "appearance.typography",
    "appearance.interface_font",
    "appearance.interface_font_size",
    "appearance.editor_font",
    "appearance.editor_line_height",
    "appearance.editor_ligatures",
    "appearance.color_theme",
    "appearance.file_icons",
    "appearance.project_icons",
    "appearance.workbench_icons",
    "appearance.symbol_icons",
    "appearance.icon_size",
    "appearance.high_contrast",
    "keymap",
    "tests.continuous",
];

/// The dialog's category of a catalogue category.
pub fn category_of(c: SettingCategory) -> Category {
    match c {
        SettingCategory::General => Category::General,
        SettingCategory::Appearance => Category::Appearance,
        SettingCategory::Editor => Category::Editor,
        SettingCategory::Languages => Category::Languages,
        SettingCategory::Build => Category::Build,
        SettingCategory::Debugger => Category::Debugger,
        SettingCategory::VersionControl => Category::VersionControl,
        SettingCategory::Terminal => Category::Terminal,
        SettingCategory::Ai => Category::Ai,
        SettingCategory::Security => Category::Security,
        SettingCategory::Performance => Category::Performance,
        SettingCategory::Advanced => Category::Advanced,
    }
}

/// The catalogued settings this dialog shows through the catalogue.
pub fn catalogued(ide: &Ide) -> impl Iterator<Item = &'static SettingDescriptor> {
    ide.settings_catalogue()
        .iter()
        .filter(|d| !d.secret && !OWN_FIELDS.contains(&d.key.as_str()))
}

/// "1,200 of 50,000 tokens" or "1,200 tokens (no limit)".
pub fn spend_text(spent: u64, limit: Option<u64>) -> String {
    fn grouped(n: u64) -> String {
        let digits = n.to_string();
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(c);
        }
        out
    }
    match limit {
        Some(limit) => format!("{} of {} tokens", grouped(spent), grouped(limit)),
        None => format!("{} tokens (no limit)", grouped(spent)),
    }
}

fn json_text(v: &Json) -> String {
    match v {
        Json::String(s) => s.clone(),
        Json::Null => String::new(),
        other => other.to_string(),
    }
}

fn origin_text(o: &SettingOrigin) -> String {
    match o {
        SettingOrigin::Default => "Default".into(),
        SettingOrigin::Application => "Application settings".into(),
        SettingOrigin::Language(id) => format!("Language settings ({id})"),
    }
}

/// A catalogued setting's field from its descriptor and value.
fn catalogue_field(
    d: &'static SettingDescriptor,
    v: &Json,
    origin: String,
    changed: bool,
) -> Field {
    let value = match (&d.editable, &d.kind) {
        (Editable::ReadOnly { reason, command }, _) => Value::ReadOnly {
            text: match v {
                Json::Array(items) => items.iter().map(json_text).collect::<Vec<_>>().join(", "),
                other => json_text(other),
            },
            reason,
            command: *command,
        },
        (_, SettingKind::Bool) => Value::Toggle(v.as_bool().unwrap_or(false)),
        (_, SettingKind::Integer { min, max }) => Value::Number {
            value: v.as_f64().unwrap_or(0.0),
            min: min.map(|m| m as f64),
            max: max.map(|m| m as f64),
            integer: true,
        },
        (_, SettingKind::Number { min, max }) => Value::Number {
            value: v.as_f64().unwrap_or(0.0),
            min: *min,
            max: *max,
            integer: false,
        },
        (_, SettingKind::Text { max_len }) => Value::Text {
            text: json_text(v),
            max_len: *max_len,
        },
        (_, SettingKind::Choice { values }) => Value::Choice {
            selected: json_text(v),
            options: values.clone(),
        },
        (_, SettingKind::List { .. }) => Value::List(
            v.as_array()
                .map(|a| a.iter().map(json_text).collect())
                .unwrap_or_default(),
        ),
        (_, SettingKind::Colour) => Value::Colour(json_text(v)),
    };
    Field {
        id: d.key.as_str(),
        category: category_of(d.category),
        title: d.title.as_str(),
        description: d.description.clone(),
        value,
        origin,
        changed,
        live: false,
        restart: d.restart_needed,
        scoped: d.scopes.contains(&ScopeKind::Language),
    }
}

/// Say what the choices of who answers a language feature mean.
fn name_owners(value: &mut Value) {
    let Value::Choice { options, .. } = value else {
        return;
    };
    for (id, title) in options {
        let words = match id.as_str() {
            "auto" => "Automatic",
            "external" => "Language server, else Sorite",
            "native" => "Sorite only",
            "off" => "Off",
            "merge" => "Automatic, problems of both",
            "server" => "Language server only",
            "analyser" => "Sorite first",
            _ => continue,
        };
        *title = words.into();
    }
}

/// The pages drawn from a subsystem rather than from fields, with the
/// words a search finds them by.
pub fn section(category: Category) -> Option<(&'static str, &'static str)> {
    match category {
        Category::Languages => Some((
            "Toolchains",
            "toolchains installations sdk runtime compiler interpreter override download install managed discovery",
        )),
        Category::Build => Some((
            "Project requirements",
            "project requirements toolchain version tools missing ambiguous choose folder needs setup",
        )),
        _ => None,
    }
}

const THEME: &str = "appearance.colorTheme";
/// The icon packs, one setting for each slot.
const ICON_PACKS: [(&str, Slot, &str, &str); 4] = [
    (
        "appearance.fileIcons",
        Slot::FileIcons,
        "File icons",
        "Icons of files and folders, in the project tree, tabs and lists.",
    ),
    (
        "appearance.projectIcons",
        Slot::ProjectIcons,
        "Project icons",
        "Icons of projects, their groups and their targets.",
    ),
    (
        "appearance.workbenchIcons",
        Slot::WorkbenchIcons,
        "Workbench icons",
        "Icons of buttons and tool windows. Warnings keep Sorite's own.",
    ),
    (
        "appearance.symbolIcons",
        Slot::SymbolIcons,
        "Symbol icons",
        "Icons of classes, methods and other symbols. No view shows them yet.",
    ),
];
const BUNDLE: &str = "appearance.bundle";
const TYPOGRAPHY: &str = "appearance.typography";
const INTERFACE_FONT: &str = "appearance.interfaceFont";
const INTERFACE_SIZE: &str = "appearance.interfaceFontSize";
const EDITOR_FONT: &str = "appearance.editorFont";
const LINE_HEIGHT: &str = "appearance.editorLineHeight";
const LIGATURES: &str = "appearance.editorLigatures";
const INTERFACE_SIZES: [f64; 8] = [11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0];
const LINE_HEIGHTS: [f64; 8] = [1.0, 1.15, 1.3, 1.45, 1.6, 1.75, 2.0, 2.5];
const ICON_SIZE: &str = "appearance.iconSize";
const HIGH_CONTRAST: &str = "appearance.highContrast";
const KEYMAP: &str = "keymap";
const PREDICTION: &str = "prediction.enabled";
const CONTINUOUS: &str = "tests.continuous";
const TEXT_INDEX: &str = "search.text_index";
const TEXT_INDEX_HERE: &str = "search.text_index_off";

fn icon_size_id(size: IconSize) -> &'static str {
    match size {
        IconSize::Small => "small",
        IconSize::Medium => "medium",
        IconSize::Large => "large",
    }
}

impl Settings {
    /// Open on `category`, or on the first one with settings.
    pub fn open(ide: &Ide, category: Option<Category>) -> Self {
        let values = Values::read(ide);
        let mut s = Self {
            installed_fonts: Vec::new(),
            query: String::new(),
            category: Category::Appearance,
            original: values.clone(),
            draft: values,
            theme_at_open: ide.theme().id.clone(),
            errors: Vec::new(),
            extensions: Vec::new(),
            pane: Pane::default(),
            toolchains: Toolchains::default(),
            scope: SettingScope::Application,
            values: Default::default(),
            edits: Vec::new(),
            scoped: Default::default(),
            languages: Self::scopes(ide),
        };
        s.read_extensions(ide);
        s.read_values(ide);
        let shown = s.categories(ide);
        s.category = category
            .filter(|c| shown.contains(c))
            .or_else(|| shown.first().copied())
            .unwrap_or(Category::Experiments);
        s
    }

    /// Open on `category` with `query` in the search field (a setting
    /// chosen in Search Everywhere).
    pub fn open_at(ide: &Ide, category: Category, query: &str) -> Self {
        let mut s = Self::open(ide, Some(category));
        s.query = query.to_owned();
        s.category = category;
        s
    }

    /// Read the catalogued settings' values again (after the scope
    /// changed, an Apply, or `Invalidation::Settings`).
    pub fn read_values(&mut self, ide: &Ide) {
        self.scoped = catalogued(ide)
            .filter(|d| d.scopes.contains(&ScopeKind::Language))
            .map(|d| d.key.as_str())
            .collect();
        self.values = catalogued(ide)
            .filter_map(|d| {
                let scope = if d.scopes.contains(&ScopeKind::Language) {
                    &self.scope
                } else {
                    &SettingScope::Application
                };
                ide.setting(&d.key, scope).ok().map(|v| (d.key.as_str(), v))
            })
            .collect();
    }

    /// The scope catalogued settings are read and written in. Pending
    /// changes keep the scope they were made in.
    pub fn set_scope(&mut self, ide: &Ide, scope: SettingScope) {
        self.scope = scope;
        self.read_values(ide);
    }

    /// The scopes a page with language-scoped settings offers: the
    /// application, then each language (id, title).
    pub fn scopes(ide: &Ide) -> Vec<(SettingScope, String)> {
        let mut out = vec![(SettingScope::Application, "All languages".to_owned())];
        let mut langs: Vec<_> = ide
            .languages()
            .iter()
            .map(|l| (l.id.as_str().to_owned(), l.name.clone()))
            .collect();
        langs.sort_by_key(|l| l.1.to_lowercase());
        out.extend(
            langs
                .into_iter()
                .map(|(id, name)| (SettingScope::Language(id), name)),
        );
        out
    }

    /// The scope a write of `key` goes to: the page's scope for a
    /// language-scoped setting, else the application.
    fn scope_for(&self, key: &str) -> SettingScope {
        if self.scoped.contains(key) {
            self.scope.clone()
        } else {
            SettingScope::Application
        }
    }

    fn edit_of(&self, key: &str) -> Option<&Edit> {
        let scope = self.scope_for(key);
        self.edits
            .iter()
            .rev()
            .find(|(k, s, _)| *k == key && *s == scope)
            .map(|(_, _, e)| e)
    }

    /// Read the extensions with settings again (after
    /// `Invalidation::Extensions`).
    pub fn read_extensions(&mut self, ide: &Ide) {
        self.extensions = ide
            .extensions_view("")
            .rows
            .into_iter()
            .filter(|r| r.has_settings)
            .take(MAX_EXTENSIONS)
            .map(|r| ExtensionEntry {
                enabled: r.status.status.is_enabled(),
                id: r.id,
                name: r.name,
            })
            .collect();
        if let Some(id) = self.pane.settings_extension().map(str::to_owned) {
            if self.extensions.iter().any(|e| e.id == id) {
                self.pane.open_settings(ide, &id);
            } else {
                self.pane.back_to(0);
            }
        }
    }

    /// The font profile and the person's own fonts. A choice left empty
    /// follows the profile.
    fn font_fields(&self, ide: &Ide) -> Vec<Field> {
        let (d, o) = (&self.draft.appearance, &self.original.appearance);
        let builtin = builtin_pack(Slot::Typography);
        let now = ide.fonts();
        let named = |name: &Option<String>| name.clone().unwrap_or_else(|| "Sorite's own".into());
        // What the profile alone gives, shown beside "From the profile".
        let profile = |own: bool, shown: String| {
            if own {
                "From the font profile".to_owned()
            } else {
                format!("From the font profile ({shown})")
            }
        };
        let mut profiles = vec![(builtin.to_owned(), "Sorite".to_owned())];
        profiles.extend(
            ide.appearance()
                .font_profiles()
                .iter()
                .map(|p| (p.id.clone(), p.font.label.clone())),
        );
        let selected = d.typography.clone().unwrap_or_else(|| builtin.to_owned());
        if !profiles.iter().any(|(id, _)| *id == selected) {
            profiles.push((selected.clone(), format!("{selected} (missing)")));
        }
        let families = |chosen: &Option<String>, fixed: bool, shown: String| {
            let mut options = vec![(String::new(), profile(chosen.is_some(), shown))];
            options.extend(
                self.installed_fonts
                    .iter()
                    .filter(|(_, f)| *f || !fixed)
                    .map(|(name, _)| (name.clone(), name.clone())),
            );
            if let Some(name) = chosen
                && !options.iter().any(|(id, _)| id == name)
            {
                options.push((name.clone(), name.clone()));
            }
            Value::Choice {
                selected: chosen.clone().unwrap_or_default(),
                options,
            }
        };
        let numbers = |chosen: Option<f64>, steps: &[f64], shown: f32| {
            let mut options = vec![(String::new(), profile(chosen.is_some(), shown.to_string()))];
            options.extend(steps.iter().map(|v| (v.to_string(), v.to_string())));
            let selected = chosen.map(|v| v.to_string()).unwrap_or_default();
            if !options.iter().any(|(id, _)| *id == selected) {
                options.push((selected.clone(), selected.clone()));
            }
            Value::Choice { selected, options }
        };
        let field = |id, title, description: &str, value, default: bool, changed| Field {
            id,
            category: Category::Appearance,
            title,
            description: description.into(),
            value,
            origin: if default {
                "Default"
            } else {
                "Application settings"
            }
            .into(),
            changed,
            live: true,
            restart: false,
            scoped: false,
        };
        vec![
            field(
                TYPOGRAPHY,
                "Font profile",
                "Fonts and sizes from an extension. Choosing one clears your own choices below.",
                Value::Choice {
                    selected,
                    options: profiles,
                },
                d.typography.is_none(),
                d.typography != o.typography,
            ),
            field(
                INTERFACE_FONT,
                "Interface font",
                "Any installed font.",
                families(&d.interface_font, false, named(&now.interface_family)),
                d.interface_font.is_none(),
                d.interface_font != o.interface_font,
            ),
            field(
                INTERFACE_SIZE,
                "Interface text size",
                "In points. The editor's is Font size under Editor.",
                numbers(d.interface_font_size, &INTERFACE_SIZES, now.interface_size),
                d.interface_font_size.is_none(),
                d.interface_font_size != o.interface_font_size,
            ),
            field(
                EDITOR_FONT,
                "Editor font",
                "Installed fonts of fixed width, for the editor and the terminal.",
                families(&d.editor_font, true, named(&now.editor_family)),
                d.editor_font.is_none(),
                d.editor_font != o.editor_font,
            ),
            field(
                LINE_HEIGHT,
                "Line height",
                "Of the editor, as a multiple of the text size.",
                numbers(d.editor_line_height, &LINE_HEIGHTS, now.line_height),
                d.editor_line_height.is_none(),
                d.editor_line_height != o.editor_line_height,
            ),
            field(
                LIGATURES,
                "Ligatures",
                "Draw signs such as => as one, where the editor font can.",
                Value::Choice {
                    selected: match d.editor_ligatures {
                        None => String::new(),
                        Some(on) => if on { "on" } else { "off" }.into(),
                    },
                    options: vec![
                        (
                            String::new(),
                            profile(
                                d.editor_ligatures.is_some(),
                                if now.ligatures { "on" } else { "off" }.into(),
                            ),
                        ),
                        ("on".into(), "On".into()),
                        ("off".into(), "Off".into()),
                    ],
                },
                d.editor_ligatures.is_none(),
                d.editor_ligatures != o.editor_ligatures,
            ),
        ]
    }

    /// Every field, drafts included, in page order.
    pub fn fields(&self, ide: &Ide) -> Vec<Field> {
        let d = &self.draft;
        let o = &self.original;
        let defaults = AppearanceSettings::default();
        let origin = |is_default: bool| {
            if is_default {
                "Default"
            } else {
                "Application settings"
            }
        };
        let mut themes: Vec<(String, String)> = ide
            .themes()
            .iter()
            .map(|t| (t.id.clone(), tokens::theme_label(t).to_owned()))
            .collect();
        themes.sort_by_key(|t| t.1.to_lowercase());
        let theme = d
            .appearance
            .color_theme
            .clone()
            .unwrap_or_else(|| ide.theme().id.clone());
        let mut keymaps = vec![(String::new(), "Sorite (default)".to_owned())];
        keymaps.extend(
            ide.keymaps()
                .iter()
                .map(|k| (k.id.clone(), k.label.clone())),
        );
        let keymap_missing = d
            .keymap
            .as_ref()
            .is_some_and(|k| !ide.keymaps().iter().any(|m| &m.id == k));
        let mut bundles: Vec<(String, String)> = ide
            .appearance()
            .bundles()
            .iter()
            .map(|b| (b.id.clone(), b.label.clone()))
            .collect();
        let bundle = ide
            .appearance()
            .bundles()
            .iter()
            .find(|b| b.is_chosen(&d.appearance))
            .map_or(String::new(), |b| b.id.clone());
        if bundle.is_empty() {
            bundles.push((String::new(), "Own mix".into()));
        }
        let mut out = vec![Field {
            id: BUNDLE,
            category: Category::Appearance,
            title: "Look",
            description: "Sets the colour theme, icons and fonts below in one go. Change any of them afterwards."
                .into(),
            origin: origin(bundle == ide_core::fonts::SORITE_BUNDLE).into(),
            value: Value::Choice {
                selected: bundle,
                options: bundles,
            },
            changed: false,
            live: true,
            restart: false,
            scoped: false,
        }];
        out.push(Field {
            id: THEME,
            category: Category::Appearance,
            title: "Colour theme",
            description: "The colours of the workbench and the editor.".into(),
            value: Value::Choice {
                selected: theme,
                options: themes,
            },
            origin: origin(d.appearance.color_theme.is_none()).into(),
            changed: d.appearance.color_theme != o.appearance.color_theme,
            live: true,
            restart: false,
            scoped: false,
        });
        for (id, slot, title, description) in ICON_PACKS {
            let chosen = d.appearance.selected(slot).unwrap_or_default();
            let builtin = builtin_pack(slot);
            let mut options = vec![(builtin.to_owned(), "Sorite".to_owned())];
            let packs = ide.appearance().icon_packs();
            options.extend(
                packs
                    .iter()
                    .filter(|p| p.slots.contains(&slot))
                    .map(|p| (p.id.clone(), p.label.clone())),
            );
            // Say why the chosen icons are not on the screen.
            let missing = !options.iter().any(|(id, _)| id == chosen);
            if missing {
                options.push((chosen.to_owned(), format!("{chosen} (missing)")));
            }
            let problem = ide
                .appearance()
                .diagnostics()
                .iter()
                .find_map(|p| p.strip_prefix(&format!("{}: ", slot.as_str())))
                .filter(|_| chosen == ide.appearance().settings().selected(slot).unwrap_or(""));
            out.push(Field {
                id,
                category: Category::Appearance,
                title,
                description: match problem {
                    Some(problem) => format!("{description} Now: {problem}."),
                    None => description.into(),
                },
                value: Value::Choice {
                    selected: chosen.to_owned(),
                    options,
                },
                origin: origin(chosen == builtin).into(),
                changed: d.appearance.selected(slot) != o.appearance.selected(slot),
                live: true,
                restart: false,
                scoped: false,
            });
        }
        out.extend(self.font_fields(ide));
        out.extend([
            Field {
                id: ICON_SIZE,
                category: Category::Appearance,
                title: "Icon size",
                description: "Icons in rows, tabs and buttons: small 14, medium 16 or large 20 points."
                    .into(),
                value: Value::Choice {
                    selected: icon_size_id(d.appearance.icon_size).into(),
                    options: [IconSize::Small, IconSize::Medium, IconSize::Large]
                        .into_iter()
                        .map(|s| {
                            let id = icon_size_id(s);
                            let mut label = id.to_owned();
                            label[..1].make_ascii_uppercase();
                            (id.to_owned(), label)
                        })
                        .collect(),
                },
                origin: origin(d.appearance.icon_size == defaults.icon_size).into(),
                changed: d.appearance.icon_size != o.appearance.icon_size,
                live: true,
                restart: false,
                scoped: false,
            },
            Field {
                id: HIGH_CONTRAST,
                category: Category::Appearance,
                title: "High-contrast icons",
                description: "Draw icon tones in the text colour.".into(),
                value: Value::Toggle(d.appearance.high_contrast),
                origin: origin(!d.appearance.high_contrast).into(),
                changed: d.appearance.high_contrast != o.appearance.high_contrast,
                live: true,
                restart: false,
                scoped: false,
            },
            Field {
                id: KEYMAP,
                category: Category::Keymap,
                title: "Base keymap",
                description: if keymap_missing {
                    "The chosen keymap's extension is disabled or missing: Sorite's default is in use until it comes back.".into()
                } else {
                    "Shortcuts start from this keymap; your own shortcuts still win.".into()
                },
                value: Value::Choice {
                    selected: d.keymap.clone().unwrap_or_default(),
                    options: keymaps,
                },
                origin: origin(d.keymap.is_none()).into(),
                changed: d.keymap != o.keymap,
                live: false,
                restart: false,
                scoped: false,
            },
            Field {
                id: PREDICTION,
                category: Category::Debugger,
                title: "Predictive debugging",
                description: "Predict values from the code before it runs, for languages without their own setting.".into(),
                value: Value::Toggle(d.prediction),
                origin: origin(d.prediction).into(),
                changed: d.prediction != o.prediction,
                live: false,
                restart: false,
                scoped: false,
            },
            Field {
                id: CONTINUOUS,
                category: Category::Experiments,
                title: "Continuous testing",
                description: "Experimental. Runs the affected tests after files change. Off by default: nothing runs in the background unless you turn it on.".into(),
                value: Value::Toggle(d.continuous_tests),
                origin: origin(!d.continuous_tests).into(),
                changed: d.continuous_tests != o.continuous_tests,
                live: false,
                restart: false,
                scoped: false,
            },
        ]);
        for (server, _) in ide.experimental_servers() {
            let on = |v: &Values| v.experimental_servers.get(server.id).copied() == Some(true);
            out.push(Field {
                id: server.id,
                category: Category::Experiments,
                title: server.title,
                description: server.description.into(),
                value: Value::Toggle(on(d)),
                origin: origin(!on(d)).into(),
                changed: on(d) != on(o),
                live: false,
                restart: false,
                scoped: false,
            });
        }
        // What this session has spent against the budget above it (the
        // core enforces the limit; this only shows it).
        if let Some(budget) = ide.ai().token_budget() {
            out.push(Field {
                id: "ai.session_spend",
                category: Category::Ai,
                title: "AI tokens spent this session",
                description: "Counted by the AI service for every request of this session. Requests past the session limit are refused.".into(),
                value: Value::ReadOnly {
                    text: spend_text(budget.spent, budget.limit),
                    reason: "Counted by Sorite; it cannot be edited.",
                    command: None,
                },
                origin: "This session".into(),
                changed: false,
                live: false,
                restart: false,
                scoped: false,
            });
        }
        let owners = match &self.scope {
            SettingScope::Language(id) => ide.feature_states(id),
            SettingScope::Application => Vec::new(),
        };
        for d in catalogued(ide) {
            let key = d.key.as_str();
            let Some(v) = self.values.get(key) else {
                continue;
            };
            let (value, origin, changed) = match self.edit_of(key) {
                Some(Edit::Set(new)) => (new.clone(), origin_text(&v.origin), true),
                Some(Edit::Reset) => (
                    d.default.clone().unwrap_or(Json::Null),
                    "Default".to_owned(),
                    true,
                ),
                None => (v.effective.clone(), origin_text(&v.origin), false),
            };
            let mut field = catalogue_field(d, &value, origin, changed);
            if let Some(state) = owners.iter().find(|s| s.feature.key() == key) {
                // The core's words for who answers now, which a choice not
                // applied yet has not changed.
                field.description = format!("{} {}", field.description, state.text());
            }
            if key.starts_with("language.") {
                name_owners(&mut field.value);
            }
            out.push(field);
            if key == TEXT_INDEX && !ide.roots().is_empty() {
                out.push(Field {
                    id: TEXT_INDEX_HERE,
                    category: Category::Performance,
                    title: "Text search index in this workspace",
                    description: "Off removes this workspace's text index and keeps its other indexes. It only counts while the text search index is on. The choice is kept in your settings, not in the workspace.".into(),
                    value: Value::Toggle(self.draft.text_index_here),
                    origin: if self.draft.text_index_here {
                        "Default"
                    } else {
                        "Application settings"
                    }
                    .into(),
                    changed: self.draft.text_index_here != self.original.text_index_here,
                    live: false,
                    restart: false,
                    scoped: false,
                });
            }
        }
        out
    }

    fn query_words(&self) -> Vec<String> {
        self.query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect()
    }

    /// The fields the query matches (all without a query).
    pub fn matching_fields(&self, ide: &Ide) -> Vec<Field> {
        let words = self.query_words();
        self.fields(ide)
            .into_iter()
            .filter(|f| {
                let text =
                    format!("{} {} {}", f.category.title(), f.title, f.description).to_lowercase();
                words.iter().all(|w| text.contains(w))
            })
            .collect()
    }

    /// The extensions the query matches.
    pub fn matching_extensions(&self) -> Vec<&ExtensionEntry> {
        let words = self.query_words();
        self.extensions
            .iter()
            .filter(|e| {
                let text = format!("extensions {} {}", e.name, e.id).to_lowercase();
                words.iter().all(|w| text.contains(w))
            })
            .collect()
    }

    /// The planned features the query matches.
    pub fn matching_planned(&self) -> Vec<Planned> {
        let words = self.query_words();
        planned()
            .into_iter()
            .filter(|p| {
                let text = format!("experiments planned {} {} {}", p.name, p.missing, p.package)
                    .to_lowercase();
                words.iter().all(|w| text.contains(w))
            })
            .collect()
    }

    /// The query finds the category's subsystem page.
    pub fn section_matches(&self, category: Category) -> bool {
        let Some((title, words)) = section(category) else {
            return false;
        };
        let text = format!("{} {title} {words}", category.title()).to_lowercase();
        self.query_words().iter().all(|w| text.contains(w))
    }

    /// The categories listed: those with something the query matches.
    pub fn categories(&self, ide: &Ide) -> Vec<Category> {
        let fields = self.matching_fields(ide);
        let extensions = !self.matching_extensions().is_empty();
        let planned = !self.matching_planned().is_empty();
        Category::ALL
            .into_iter()
            .filter(|c| match c {
                Category::Extensions => extensions,
                Category::Languages | Category::Build if self.section_matches(*c) => true,
                Category::Experiments if planned => true,
                _ => fields.iter().any(|f| f.category == *c),
            })
            .collect()
    }

    /// The fields of the current page.
    pub fn page(&self, ide: &Ide) -> Vec<Field> {
        self.matching_fields(ide)
            .into_iter()
            .filter(|f| f.category == self.category)
            .collect()
    }

    pub fn select(&mut self, category: Category) {
        self.category = category;
    }

    /// Filter by `query`; the page moves to the first listed category
    /// when the current one no longer matches.
    pub fn set_query(&mut self, ide: &Ide, query: &str) {
        self.query = query.to_owned();
        let shown = self.categories(ide);
        if !shown.contains(&self.category)
            && let Some(first) = shown.first()
        {
            self.category = *first;
        }
    }

    /// Move the selection one category up or down the list.
    pub fn step(&mut self, ide: &Ide, down: bool) {
        let shown = self.categories(ide);
        let Some(at) = shown.iter().position(|c| *c == self.category) else {
            if let Some(first) = shown.first() {
                self.category = *first;
            }
            return;
        };
        let next = if down {
            (at + 1).min(shown.len().saturating_sub(1))
        } else {
            at.saturating_sub(1)
        };
        self.category = shown[next];
    }

    /// Change a field's draft. Appearance fields apply at once (the live
    /// preview); a refusal keeps the previous value and says why.
    pub fn set(&mut self, ide: &mut Ide, id: &str, value: Set) {
        self.errors.clear();
        let d = &mut self.draft;
        match (id, value) {
            (THEME, Set::Choice(theme)) => {
                let mut a = d.appearance.clone();
                a.color_theme = Some(theme);
                self.preview(ide, a);
            }
            (BUNDLE, Set::Choice(bundle)) => {
                match ide.with_appearance_bundle(&bundle, &d.appearance) {
                    Ok((a, missing)) => {
                        self.preview(ide, a);
                        self.errors.extend(missing);
                    }
                    Err(e) => self.errors.push(e),
                }
            }
            (
                TYPOGRAPHY | INTERFACE_FONT | INTERFACE_SIZE | EDITOR_FONT | LINE_HEIGHT
                | LIGATURES,
                Set::Choice(value),
            ) => {
                let mut a = d.appearance.clone();
                let own = Some(value.clone()).filter(|v| !v.is_empty());
                let number = value.parse::<f64>().ok();
                match id {
                    TYPOGRAPHY => a.select(Slot::Typography, value),
                    INTERFACE_FONT => a.interface_font = own,
                    INTERFACE_SIZE => a.interface_font_size = number,
                    EDITOR_FONT => a.editor_font = own,
                    LINE_HEIGHT => a.editor_line_height = number,
                    _ => a.editor_ligatures = own.map(|v| v == "on"),
                }
                self.preview(ide, a);
            }
            (id, Set::Choice(pack)) if ICON_PACKS.iter().any(|p| p.0 == id) => {
                let mut a = d.appearance.clone();
                for (known, slot, ..) in ICON_PACKS {
                    if known == id {
                        a.select(slot, pack.clone());
                    }
                }
                self.preview(ide, a);
            }
            (ICON_SIZE, Set::Choice(size)) => {
                let mut a = d.appearance.clone();
                a.icon_size = match size.as_str() {
                    "small" => IconSize::Small,
                    "large" => IconSize::Large,
                    _ => IconSize::Medium,
                };
                self.preview(ide, a);
            }
            (HIGH_CONTRAST, Set::Toggle(on)) => {
                let mut a = d.appearance.clone();
                a.high_contrast = on;
                self.preview(ide, a);
            }
            (KEYMAP, Set::Choice(k)) => d.keymap = (!k.is_empty()).then_some(k),
            (PREDICTION, Set::Toggle(on)) => d.prediction = on,
            (CONTINUOUS, Set::Toggle(on)) => d.continuous_tests = on,
            (TEXT_INDEX_HERE, Set::Toggle(on)) => d.text_index_here = on,
            (server, Set::Toggle(on)) if d.experimental_servers.contains_key(server) => {
                if let Some(value) = d.experimental_servers.get_mut(server) {
                    *value = on;
                }
            }
            (key, value) => {
                let Some(key) = self.values.keys().find(|k| **k == key).copied() else {
                    return;
                };
                let edit = match value {
                    Set::Json(v) => Edit::Set(v),
                    Set::Toggle(on) => Edit::Set(Json::Bool(on)),
                    Set::Choice(c) => Edit::Set(Json::String(c)),
                };
                self.put_edit(key, edit);
            }
        }
    }

    fn preview(&mut self, ide: &mut Ide, appearance: AppearanceSettings) {
        match ide.set_appearance(appearance) {
            Ok(()) => self.draft.appearance = ide.appearance().settings().clone(),
            Err(e) => self.errors.push(e),
        }
    }

    /// Put the defaults of the current page in the draft (appearance at
    /// once, as a preview).
    pub fn restore_defaults(&mut self, ide: &mut Ide) {
        self.errors.clear();
        match self.category {
            Category::Appearance => {
                let a = AppearanceSettings {
                    // Overrides are not edited here: keep them.
                    overrides: self.draft.appearance.overrides.clone(),
                    ..AppearanceSettings::default()
                };
                self.preview(ide, a);
            }
            Category::Keymap => self.draft.keymap = None,
            Category::Debugger => self.draft.prediction = true,
            Category::Performance => self.draft.text_index_here = true,
            Category::Experiments => {
                self.draft.continuous_tests = false;
                for on in self.draft.experimental_servers.values_mut() {
                    *on = false;
                }
            }
            _ => {}
        }
        // Catalogued settings of the page that are not at their default.
        let keys: Vec<&'static str> = self
            .fields(ide)
            .into_iter()
            .filter(|f| {
                f.category == self.category
                    && f.origin != "Default"
                    && self.values.contains_key(f.id)
                    && !matches!(f.value, Value::ReadOnly { .. })
            })
            .map(|f| f.id)
            .collect();
        for key in keys {
            self.put_edit(key, Edit::Reset);
        }
    }

    /// Record a pending change of a catalogued setting (replacing an
    /// earlier one in the same scope); a value equal to the saved one
    /// drops the change.
    fn put_edit(&mut self, key: &'static str, edit: Edit) {
        let scope = self.scope_for(key);
        self.edits.retain(|(k, s, _)| !(*k == key && *s == scope));
        let saved = self.values.get(key).map(|v| &v.effective);
        if let Edit::Set(v) = &edit
            && Some(v) == saved
        {
            return;
        }
        self.edits.push((key, scope, edit));
    }

    /// The current page has a value that is not its default.
    pub fn page_has_overrides(&self, ide: &Ide) -> bool {
        self.fields(ide)
            .iter()
            .any(|f| f.category == self.category && f.origin != "Default")
    }

    /// Something is not applied yet (appearance previews count: Cancel
    /// would undo them).
    pub fn changed(&self) -> bool {
        self.draft != self.original || !self.edits.is_empty()
    }

    /// Write the draft. Returns false, with the reasons in `errors`, when
    /// the core refused a value; the rest are still written.
    pub fn apply(&mut self, ide: &mut Ide) -> bool {
        self.errors.clear();
        let d = self.draft.clone();
        if d.keymap != self.original.keymap
            && let Err(e) = ide.set_keymap(d.keymap.as_deref())
        {
            self.errors.push(e);
        }
        if d.prediction != self.original.prediction {
            ide.set_prediction_enabled(d.prediction);
        }
        if d.continuous_tests != self.original.continuous_tests {
            ide.set_continuous_tests(d.continuous_tests);
        }
        if d.text_index_here != self.original.text_index_here
            && let Err(e) = ide.set_text_index_here(d.text_index_here)
        {
            self.errors.push(e);
        }
        for (server, on) in &d.experimental_servers {
            if self.original.experimental_servers.get(server) != Some(on)
                && let Err(e) = ide.set_experimental_server(server, *on)
            {
                self.errors.push(e);
            }
        }
        let titles: std::collections::BTreeMap<&str, &str> = catalogued(ide)
            .map(|d| (d.key.as_str(), d.title.as_str()))
            .collect();
        let mut kept = Vec::new();
        for (key, scope, edit) in std::mem::take(&mut self.edits) {
            let done = match &edit {
                Edit::Set(v) => ide.set_setting(key, &scope, v.clone()),
                Edit::Reset => ide.reset_setting(key, &scope),
            };
            if let Err(e) = done {
                self.errors
                    .push(format!("{}: {e}", titles.get(key).copied().unwrap_or(key)));
                // A refused value stays pending, to be corrected.
                kept.push((key, scope, edit));
            }
        }
        self.edits = kept;
        self.read_values(ide);
        self.original = Values::read(ide);
        self.draft = self.original.clone();
        self.theme_at_open = ide.theme().id.clone();
        self.errors.is_empty()
    }

    /// Close without applying: undo the appearance preview.
    pub fn cancel(&mut self, ide: &mut Ide) {
        if self.draft.appearance != self.original.appearance
            && let Err(e) = ide.set_appearance(self.original.appearance.clone())
        {
            self.errors.push(e);
        }
        // An older `theme` key is gone once `[appearance]` is written:
        // keep the theme that was in use.
        if ide.theme().id != self.theme_at_open
            && let Err(e) = ide.set_theme(&self.theme_at_open.clone())
        {
            self.errors.push(e);
        }
        self.draft = self.original.clone();
        self.edits.clear();
    }
}

/// What the indexes take on disk, below the Performance page's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexSpace {
    pub lines: Vec<String>,
    /// This workspace's store has space that nothing uses.
    pub unused: bool,
    /// Other workspaces have stores, which can hold a text index.
    pub elsewhere: bool,
}

/// Less than this is not offered back: a store always keeps a little.
const UNUSED_FROM: u64 = 1024 * 1024;

/// The sizes as last measured; `None` until they are.
pub fn index_space(ide: &Ide) -> Option<IndexSpace> {
    use ide_core::indexing::TextIndexState;
    let u = ide.index_usage()?;
    let mib = |bytes: u64| format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0));
    let mut lines = Vec::new();
    if u.here == 0 {
        lines.push("This workspace: no index on disk.".to_owned());
    } else {
        lines.push(format!(
            "This workspace: {}. Text index {}, symbols and file lists {}, unused {}.",
            mib(u.here),
            mib(u.text),
            mib(u.others),
            mib(u.unused)
        ));
    }
    match ide.text_index_state() {
        TextIndexState::NoRoom => lines.push(
            "The disk was full, so this workspace has no text index in this session. Turn it off \
             and on again to build it."
                .into(),
        ),
        TextIndexState::NotOnDisk => lines.push(
            "The cache folder cannot be used, so this workspace has no text index in this session."
                .into(),
        ),
        _ => {}
    }
    if u.elsewhere_stores > 0 {
        let stores = match u.elsewhere_stores {
            1 => "1 index".to_owned(),
            n => format!("{n} indexes"),
        };
        lines.push(format!("Other workspaces: {stores}, {}.", mib(u.elsewhere)));
    }
    Some(IndexSpace {
        lines,
        unused: u.unused >= UNUSED_FROM,
        elsewhere: u.elsewhere_stores > 0,
    })
}

/// A setting or page Search Everywhere found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub title: String,
    pub category: Category,
}

/// Settings and settings pages matching `text`, for Search Everywhere
/// (at most `limit`; nothing for fewer than two characters). Reads no
/// extension list, so it is cheap enough for every keystroke.
pub fn search(ide: &Ide, text: &str, limit: usize) -> Vec<Found> {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    if text.trim().chars().count() < 2 {
        return Vec::new();
    }
    let matches = |t: &str| {
        let t = t.to_lowercase();
        words.iter().all(|w| t.contains(w))
    };
    let values = Values::read(ide);
    let probe = Settings {
        installed_fonts: Vec::new(),
        query: String::new(),
        category: Category::Appearance,
        original: values.clone(),
        draft: values,
        theme_at_open: String::new(),
        errors: Vec::new(),
        extensions: Vec::new(),
        pane: Pane::default(),
        toolchains: Toolchains::default(),
        scope: SettingScope::Application,
        values: Default::default(),
        edits: Vec::new(),
        scoped: Default::default(),
        languages: Vec::new(),
    };
    let mut probe = probe;
    probe.read_values(ide);
    let mut out: Vec<Found> = probe
        .fields(ide)
        .into_iter()
        .filter(|f| {
            matches(&format!(
                "{} {} {}",
                f.category.title(),
                f.title,
                f.description
            ))
        })
        .map(|f| Found {
            title: f.title.to_owned(),
            category: f.category,
        })
        .collect();
    for c in Category::ALL {
        if let Some((title, words)) = section(c)
            && matches(&format!("{} {title} {words}", c.title()))
        {
            out.push(Found {
                title: title.to_owned(),
                category: c,
            });
        }
    }
    // What is named so comes before what only mentions it.
    out.sort_by_key(|f| !matches(&f.title));
    out.truncate(limit);
    out
}

/// What an association maps a file pattern to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssociationKind {
    /// `[files] associations`: a language id.
    Language,
    /// `[schemas] associations`: a bundled schema, a URL or a path.
    Schema,
}

/// One explicit association from the settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Association {
    pub kind: AssociationKind,
    pub pattern: String,
    pub target: String,
}

/// The explicit language and schema associations, as the Languages page
/// lists them (each map at most [`ide_core::config::MAX_ASSOCIATIONS`],
/// as the core keeps them). They are edited in the settings file: the
/// core has no call that writes one entry of a map yet.
pub fn associations(settings: &ide_core::config::Settings) -> Vec<Association> {
    let take = |kind, map: &std::collections::BTreeMap<String, String>| {
        map.iter()
            .take(ide_core::config::MAX_ASSOCIATIONS)
            .map(move |(pattern, target)| Association {
                kind,
                pattern: pattern.clone(),
                target: target.clone(),
            })
            .collect::<Vec<_>>()
    };
    let mut out = take(AssociationKind::Language, &settings.files.associations);
    out.extend(take(
        AssociationKind::Schema,
        &settings.schemas.associations,
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::IdeOptions;
    use ide_core::config::ConfigPaths;

    fn ide(name: &str) -> (Ide, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("nf-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
        (ide, dir)
    }

    #[test]
    fn categories_with_settings_are_listed_in_order_with_experiments_last() {
        let (ide, dir) = ide("categories");
        let s = Settings::open(&ide, None);
        let shown = s.categories(&ide);
        assert_eq!(shown.first(), Some(&Category::General));
        assert!(shown.contains(&Category::Editor) && shown.contains(&Category::Advanced));
        assert_eq!(shown.last(), Some(&Category::Experiments));
        assert!(shown.contains(&Category::Keymap) && shown.contains(&Category::Debugger));
        assert!(shown.contains(&Category::Languages) && shown.contains(&Category::Build));
        // Nothing to show yet: not listed.
        assert!(!shown.contains(&Category::Database));
        assert!(shown.windows(2).all(|w| w[0] < w[1]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_theme_previews_at_once_and_cancel_restores_it() {
        let (mut ide, dir) = ide("preview");
        let before = ide.theme().id.clone();
        let other = if before == ide_core::theme::BUILTIN_DARK {
            ide_core::theme::BUILTIN_LIGHT
        } else {
            ide_core::theme::BUILTIN_DARK
        };
        let mut s = Settings::open(&ide, Some(Category::Appearance));
        s.set(&mut ide, THEME, Set::Choice(other.into()));
        assert_eq!(ide.theme().id, other, "the window previews the theme");
        let theme = s.page(&ide).into_iter().find(|f| f.id == THEME).unwrap();
        assert!(theme.changed && theme.live);
        assert_eq!(theme.origin, "Application settings");
        s.cancel(&mut ide);
        assert_eq!(ide.theme().id, before);
        assert!(!s.changed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fonts_preview_follow_the_profile_and_go_back_with_the_look() {
        let (mut ide, dir) = ide("fonts");
        let mut s = Settings::open(&ide, Some(Category::Appearance));
        s.installed_fonts = vec![("Inter".into(), false), ("Hack".into(), true)];
        let field = |s: &Settings, ide: &Ide, id: &str| {
            s.page(ide).into_iter().find(|f| f.id == id).unwrap()
        };
        let options = |f: &Field| match &f.value {
            Value::Choice { options, .. } => {
                options.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>()
            }
            _ => Vec::new(),
        };
        // Only fonts of fixed width are offered for the editor.
        assert_eq!(options(&field(&s, &ide, EDITOR_FONT)), ["", "Hack"]);
        assert_eq!(
            options(&field(&s, &ide, INTERFACE_FONT)),
            ["", "Inter", "Hack"]
        );
        s.set(&mut ide, EDITOR_FONT, Set::Choice("Hack".into()));
        s.set(&mut ide, LINE_HEIGHT, Set::Choice("1.6".into()));
        s.set(&mut ide, INTERFACE_SIZE, Set::Choice("15".into()));
        s.set(&mut ide, LIGATURES, Set::Choice("off".into()));
        let fonts = ide.fonts();
        assert_eq!(fonts.editor_family.as_deref(), Some("Hack"));
        assert_eq!((fonts.line_height, fonts.interface_size), (1.6, 15.0));
        assert!(!fonts.ligatures);
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert!(field(&s, &ide, EDITOR_FONT).changed);
        let look = |f: Field| match f.value {
            Value::Choice { selected, .. } => selected,
            _ => unreachable!(),
        };
        assert_eq!(look(field(&s, &ide, BUNDLE)), "", "an own mix");
        s.set(&mut ide, INTERFACE_SIZE, Set::Choice("99".into()));
        assert!(s.errors[0].contains("from 11 to 18"), "{:?}", s.errors);
        assert_eq!(ide.fonts().interface_size, 15.0);

        s.set(
            &mut ide,
            BUNDLE,
            Set::Choice(ide_core::fonts::SORITE_BUNDLE.into()),
        );
        assert_eq!(ide.fonts().editor_family, None);
        assert!(ide.fonts().ligatures);
        assert_eq!(
            look(field(&s, &ide, BUNDLE)),
            ide_core::fonts::SORITE_BUNDLE
        );
        s.cancel(&mut ide);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refused_theme_keeps_the_value_and_says_why() {
        let (mut ide, dir) = ide("refused");
        let before = ide.theme().id.clone();
        let mut s = Settings::open(&ide, None);
        s.set(&mut ide, THEME, Set::Choice("nobody.missing/theme".into()));
        assert_eq!(ide.theme().id, before);
        assert!(s.errors[0].contains("not available"), "{:?}", s.errors);
        assert!(!s.changed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn other_pages_wait_for_apply_and_restore_defaults_per_page() {
        let (mut ide, dir) = ide("apply");
        let mut s = Settings::open(&ide, Some(Category::Experiments));
        assert_eq!(s.category, Category::Experiments);
        s.set(&mut ide, CONTINUOUS, Set::Toggle(true));
        assert!(!ide.settings().tests.continuous, "not before Apply");
        assert!(s.changed());
        assert!(s.apply(&mut ide));
        assert!(ide.settings().tests.continuous);
        assert!(!s.changed());
        assert!(s.page_has_overrides(&ide));
        s.restore_defaults(&mut ide);
        assert!(s.changed() && s.apply(&mut ide));
        assert!(!ide.settings().tests.continuous);
        // An experimental language server: off by default, on after Apply,
        // off again with the page's defaults.
        let roslyn = "sorite.csharp/roslyn";
        let on = |ide: &Ide| ide.settings().experiments.language_servers.contains(roslyn);
        assert!(!on(&ide));
        s.set(&mut ide, roslyn, Set::Toggle(true));
        assert!(!on(&ide), "not before Apply");
        assert!(s.apply(&mut ide));
        assert!(on(&ide));
        s.restore_defaults(&mut ide);
        assert!(s.apply(&mut ide));
        assert!(!on(&ide));
        s.select(Category::Debugger);
        s.set(&mut ide, PREDICTION, Set::Toggle(false));
        s.cancel(&mut ide);
        assert!(ide.settings().prediction.enabled, "Cancel drops the draft");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_query_filters_categories_and_moves_the_page() {
        let (ide, dir) = ide("query");
        let mut s = Settings::open(&ide, Some(Category::Appearance));
        s.set_query(&ide, "keymap");
        assert_eq!(s.categories(&ide), vec![Category::Keymap]);
        assert_eq!(s.category, Category::Keymap);
        s.set_query(&ide, "sdk");
        assert_eq!(s.categories(&ide), vec![Category::Languages]);
        // A setting of a page that also has a section of its own.
        s.set_query(&ide, "language server mode");
        assert_eq!(s.categories(&ide), vec![Category::Languages]);
        assert_eq!(s.page(&ide)[0].id, "language_servers.mode");
        assert!(!s.section_matches(Category::Languages));
        s.set_query(&ide, "close project");
        assert_eq!(s.categories(&ide), vec![Category::Experiments]);
        assert!(s.page(&ide).is_empty(), "only the planned list matches");
        assert_eq!(s.matching_planned()[0].name, "Close project");
        s.set_query(&ide, "");
        s.select(Category::Appearance);
        s.step(&ide, true);
        assert_ne!(s.category, Category::Appearance);
        s.step(&ide, false);
        assert_eq!(s.category, Category::Appearance);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_keymap_offers_the_default_and_a_missing_choice_says_so() {
        let (mut ide, dir) = ide("keymap");
        let mut s = Settings::open(&ide, Some(Category::Keymap));
        let field = &s.page(&ide)[0];
        let Value::Choice { options, selected } = &field.value else {
            panic!("a choice");
        };
        assert_eq!(selected, "");
        assert_eq!(options[0].1, "Sorite (default)");
        s.set(&mut ide, KEYMAP, Set::Choice("nobody.keys/none".into()));
        assert!(s.page(&ide)[0].description.contains("disabled or missing"));
        assert!(!s.apply(&mut ide), "the core refuses an unknown keymap");
        assert!(s.errors[0].contains("no keymap"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_everywhere_finds_settings_and_pages() {
        let (ide, dir) = ide("search");
        let found = search(&ide, "theme", 8);
        assert_eq!(found[0].title, "Colour theme");
        assert_eq!(found[0].category, Category::Appearance);
        assert!(
            search(&ide, "sdk", 8)
                .iter()
                .any(|f| f.title == "Toolchains")
        );
        assert!(
            search(&ide, "t", 8).is_empty(),
            "one character finds nothing"
        );
        assert!(search(&ide, "zzzz", 8).is_empty());
        let s = Settings::open_at(&ide, Category::Appearance, "theme");
        // The look sets the theme too.
        let titles: Vec<_> = s.page(&ide).iter().map(|f| f.title).collect();
        assert_eq!(titles, ["Look", "Colour theme"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_ai_page_shows_the_catalogued_budgets_and_the_session_spend() {
        let (ide, _dir) = ide("budgets");
        let s = Settings::open(&ide, Some(Category::Ai));
        let page = s.page(&ide);
        for key in [
            "ai.budgets.context_tokens",
            "ai.budgets.agent_tool_calls",
            "ai.budgets.session_tokens",
        ] {
            let f = page
                .iter()
                .find(|f| f.id == key)
                .unwrap_or_else(|| panic!("{key}"));
            assert!(
                matches!(f.value, Value::Number { integer: true, .. }),
                "{key}"
            );
        }
        assert_eq!(spend_text(1200, Some(50_000)), "1,200 of 50,000 tokens");
        assert_eq!(spend_text(7, None), "7 tokens (no limit)");
    }

    #[test]
    fn catalogued_settings_wait_for_apply_and_scope_by_language() {
        let (mut ide, dir) = ide("catalogue");
        let mut s = Settings::open(&ide, Some(Category::Editor));
        let tab = s
            .page(&ide)
            .into_iter()
            .find(|f| f.id == "editor.tab_size")
            .unwrap();
        assert!(tab.scoped && tab.origin == "Default");
        s.set(&mut ide, "editor.tab_size", Set::Json(serde_json::json!(2)));
        assert!(s.changed());
        assert_eq!(ide.settings().editor.tab_size, 4, "not before Apply");
        assert!(s.apply(&mut ide), "{:?}", s.errors);
        assert_eq!(ide.settings().editor.tab_size, 2);
        let tab = s
            .page(&ide)
            .into_iter()
            .find(|f| f.id == "editor.tab_size")
            .unwrap();
        assert_eq!(tab.origin, "Application settings");
        // A language's own value.
        s.set_scope(&ide, SettingScope::Language("rust".into()));
        s.set(&mut ide, "editor.tab_size", Set::Json(serde_json::json!(8)));
        assert!(s.apply(&mut ide), "{:?}", s.errors);
        let tab = s
            .page(&ide)
            .into_iter()
            .find(|f| f.id == "editor.tab_size")
            .unwrap();
        assert_eq!(tab.origin, "Language settings (rust)");
        assert_eq!(
            ide.settings().editor.tab_size,
            2,
            "the application value stays"
        );
        // A refused value stays pending with the core's reason.
        s.set(
            &mut ide,
            "editor.tab_size",
            Set::Json(serde_json::json!(-3)),
        );
        assert!(!s.apply(&mut ide));
        assert!(s.errors[0].starts_with("Tab size:"), "{:?}", s.errors);
        assert!(s.changed());
        s.cancel(&mut ide);
        // Restore Defaults resets the page in its scope.
        s.set_scope(&ide, SettingScope::Application);
        s.restore_defaults(&mut ide);
        assert!(s.apply(&mut ide), "{:?}", s.errors);
        assert_eq!(ide.settings().editor.tab_size, 4);
        // Read-only settings say why.
        s.select(Category::Security);
        let sources = s
            .page(&ide)
            .into_iter()
            .find(|f| f.id == "toolchains.sources");
        assert!(matches!(
            sources.map(|f| f.value),
            Some(Value::ReadOnly { .. })
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_planned_list_comes_from_the_inventory() {
        let planned = planned();
        assert!(!planned.is_empty());
        assert!(planned.iter().all(|p| !p.package.is_empty()));
    }

    #[test]
    fn associations_list_languages_then_schemas() {
        let mut settings = ide_core::config::Settings::default();
        settings
            .files
            .associations
            .insert("*.conf".into(), "toml".into());
        settings.schemas.associations.insert(
            "deploy/*.json".into(),
            "https://example.invalid/d.json".into(),
        );
        let list = associations(&settings);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].kind, AssociationKind::Language);
        assert_eq!(list[0].pattern, "*.conf");
        assert_eq!(list[1].kind, AssociationKind::Schema);
        assert_eq!(list[1].target, "https://example.invalid/d.json");
        assert!(associations(&Default::default()).is_empty());
    }
}
