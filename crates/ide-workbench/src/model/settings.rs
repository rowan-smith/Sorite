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
//! Scoped settings (workspace, project and language layers) wait for the
//! core's settings catalogue (NF-R21); until then the pages show the
//! application-wide settings the core can already read and write.

use ide_core::Ide;
use ide_core::appearance::{AppearanceSettings, IconSize};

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// One of `options` (value, label).
    Choice {
        selected: String,
        options: Vec<(String, String)>,
    },
    Toggle(bool),
}

/// The value a field is set to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Set {
    Choice(String),
    Toggle(bool),
}

/// One setting on a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub id: &'static str,
    pub category: Category,
    pub title: &'static str,
    pub description: String,
    /// The draft value.
    pub value: Value,
    /// Where the effective value comes from: "Default" or the layer that
    /// sets it.
    pub origin: &'static str,
    /// The draft differs from what is saved.
    pub changed: bool,
    /// Applied at once for a live preview (Cancel restores it).
    pub live: bool,
    /// Takes effect after a restart.
    pub restart: bool,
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Values {
    pub appearance: AppearanceSettings,
    pub keymap: Option<String>,
    pub prediction: bool,
    pub continuous_tests: bool,
}

impl Values {
    pub fn read(ide: &Ide) -> Self {
        let s = ide.settings();
        Self {
            appearance: ide.appearance().settings().clone(),
            keymap: ide.selected_keymap().map(str::to_owned),
            prediction: s.prediction.enabled,
            continuous_tests: s.tests.continuous,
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
            "project requirements toolchain version tools missing ambiguous choose",
        )),
        _ => None,
    }
}

const THEME: &str = "appearance.colorTheme";
const ICON_SIZE: &str = "appearance.iconSize";
const HIGH_CONTRAST: &str = "appearance.highContrast";
const KEYMAP: &str = "keymap";
const PREDICTION: &str = "prediction.enabled";
const CONTINUOUS: &str = "tests.continuous";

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
            query: String::new(),
            category: Category::Appearance,
            original: values.clone(),
            draft: values,
            theme_at_open: ide.theme().id.clone(),
            errors: Vec::new(),
            extensions: Vec::new(),
            pane: Pane::default(),
            toolchains: Toolchains::default(),
        };
        s.read_extensions(ide);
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
        vec![
            Field {
                id: THEME,
                category: Category::Appearance,
                title: "Colour theme",
                description: "The colours of the workbench and the editor.".into(),
                value: Value::Choice {
                    selected: theme,
                    options: themes,
                },
                origin: origin(d.appearance.color_theme.is_none()),
                changed: d.appearance.color_theme != o.appearance.color_theme,
                live: true,
                restart: false,
            },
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
                origin: origin(d.appearance.icon_size == defaults.icon_size),
                changed: d.appearance.icon_size != o.appearance.icon_size,
                live: true,
                restart: false,
            },
            Field {
                id: HIGH_CONTRAST,
                category: Category::Appearance,
                title: "High-contrast icons",
                description: "Draw icon tones in the text colour.".into(),
                value: Value::Toggle(d.appearance.high_contrast),
                origin: origin(!d.appearance.high_contrast),
                changed: d.appearance.high_contrast != o.appearance.high_contrast,
                live: true,
                restart: false,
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
                origin: origin(d.keymap.is_none()),
                changed: d.keymap != o.keymap,
                live: false,
                restart: false,
            },
            Field {
                id: PREDICTION,
                category: Category::Debugger,
                title: "Predictive debugging",
                description: "Predict values from the code before it runs, for languages without their own setting.".into(),
                value: Value::Toggle(d.prediction),
                origin: origin(d.prediction),
                changed: d.prediction != o.prediction,
                live: false,
                restart: false,
            },
            Field {
                id: CONTINUOUS,
                category: Category::Experiments,
                title: "Continuous testing",
                description: "Experimental. Runs the affected tests after files change. Off by default: nothing runs in the background unless you turn it on.".into(),
                value: Value::Toggle(d.continuous_tests),
                origin: origin(!d.continuous_tests),
                changed: d.continuous_tests != o.continuous_tests,
                live: false,
                restart: false,
            },
        ]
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
                Category::Languages | Category::Build => self.section_matches(*c),
                Category::Experiments => planned || fields.iter().any(|f| f.category == *c),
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
            _ => {}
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
                    // Packs and overrides are not edited here: keep them.
                    file_icons: self.draft.appearance.file_icons.clone(),
                    project_icons: self.draft.appearance.project_icons.clone(),
                    workbench_icons: self.draft.appearance.workbench_icons.clone(),
                    symbol_icons: self.draft.appearance.symbol_icons.clone(),
                    overrides: self.draft.appearance.overrides.clone(),
                    ..AppearanceSettings::default()
                };
                self.preview(ide, a);
            }
            Category::Keymap => self.draft.keymap = None,
            Category::Debugger => self.draft.prediction = true,
            Category::Experiments => self.draft.continuous_tests = false,
            _ => {}
        }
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
        self.draft != self.original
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
    }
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
        query: String::new(),
        category: Category::Appearance,
        original: values.clone(),
        draft: values,
        theme_at_open: String::new(),
        errors: Vec::new(),
        extensions: Vec::new(),
        pane: Pane::default(),
        toolchains: Toolchains::default(),
    };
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
    out.truncate(limit);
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
        assert_eq!(shown.first(), Some(&Category::Appearance));
        assert_eq!(shown.last(), Some(&Category::Experiments));
        assert!(shown.contains(&Category::Keymap) && shown.contains(&Category::Debugger));
        assert!(shown.contains(&Category::Languages) && shown.contains(&Category::Build));
        // Nothing to show yet: not listed.
        assert!(!shown.contains(&Category::Database) && !shown.contains(&Category::General));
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
        s.set_query(&ide, "power save");
        assert_eq!(s.categories(&ide), vec![Category::Experiments]);
        assert!(s.page(&ide).is_empty(), "only the planned list matches");
        assert_eq!(s.matching_planned()[0].name, "Power Save Mode");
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
        assert_eq!(s.page(&ide).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_planned_list_comes_from_the_inventory() {
        let planned = planned();
        assert!(!planned.is_empty());
        assert!(planned.iter().all(|p| !p.package.is_empty()));
    }
}
