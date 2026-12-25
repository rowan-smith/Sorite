//! Appearance (ADR 0065, NF-R13): which icon each item gets, from the
//! selected packs, and the `[appearance]` settings.
//!
//! - [`classify`] says *what an item is* from facts the caller already
//!   holds (language, roles from the language modules' `classify` rules,
//!   generated and excluded paths, target kinds, symbol and completion
//!   kinds). It never depends on the selected pack.
//! - [`Appearance::resolve`] says *how it looks*: it walks the tiers of
//!   the specification (name with parent, name, role, compound extension,
//!   extension, language, project, generic), asking the layers (the
//!   person's overrides, the selected pack, the pack it extends) in each
//!   tier, then the built-in pack. It allocates nothing.
//!
//! Built-in packs are data in the mapping schema of packs
//! (`builtin/appearance/*.toml`) plus the language modules' badges
//! (NF-R10). Packs that extensions contribute (manifest format 6) are
//! read by [`crate::icon_packs`] when they are chosen; until one is ready,
//! and whenever it cannot be used, its slot resolves to the built-in pack.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use ide_contracts::appearance::{
    AssetRef, Badge, Classification, ClassifyRule, Family, Glyph, IconRef, ItemKind, Key,
    MAX_INTERNED_KEYS, RuleMatch, Slot, Tint,
};
use ide_languages::LanguageRegistry;
use ide_languages::lsp::lsp_types::{CompletionItemKind, SymbolKind};
use ide_languages::provider::TargetKind;
use serde::{Deserialize, Serialize};

use crate::fonts::{Bundle, FontProfile};
use crate::icon_packs::{
    Entry, IconPackOffer, LoadJob, LoadOutcome, LoadedPack, Pack, fold, short,
};
use crate::subsystem::Subsystem;

/// Longest name (or `parent/name`) the name and extension tiers look at.
pub(crate) const MAX_NAME: usize = 255;
/// Most folders above an item that folder rules look at.
const MAX_RULE_DEPTH: usize = 32;
/// Most overrides per table in `[appearance.overrides]`.
pub const MAX_OVERRIDES: usize = 256;

const FILES: &str = include_str!("builtin/appearance/files.toml");
const PROJECTS: &str = include_str!("builtin/appearance/projects.toml");
const WORKBENCH: &str = include_str!("builtin/appearance/workbench.toml");
const SYMBOLS: &str = include_str!("builtin/appearance/symbols.toml");

/// Whether `id` names one of the packs built into Sorite.
fn is_builtin(id: &str) -> bool {
    Slot::ICONS.into_iter().any(|s| builtin_pack(s) == id)
}

/// The built-in pack id of each icon slot.
pub fn builtin_pack(slot: Slot) -> &'static str {
    match slot {
        Slot::FileIcons => "sorite.icons/files",
        Slot::ProjectIcons => "sorite.icons/projects",
        Slot::WorkbenchIcons => "sorite.icons/workbench",
        Slot::SymbolIcons => "sorite.icons/symbols",
        Slot::ColorTheme => "sorite.themes/default",
        Slot::Typography => "sorite.typography/default",
    }
}

// ---------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------

/// Icon size, which scales with the interface scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconSize {
    Small,
    #[default]
    Medium,
    Large,
}

/// A built-in asset as written in a mapping file or an override:
/// `{ glyph = "file", badge = "MF", tint = "orange" }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetSpec {
    pub glyph: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    /// `text` (default), `original`, or a tone (`green`, `blue`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<String>,
}

/// `[appearance.overrides]`: per-entry overrides that win over the
/// selected pack, in the mapping schema's tables, with built-in assets
/// written inline.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Overrides {
    pub names: BTreeMap<String, AssetSpec>,
    pub extensions: BTreeMap<String, AssetSpec>,
    pub folders: BTreeMap<String, AssetSpec>,
    pub map: BTreeMap<String, AssetSpec>,
    pub overlays: BTreeMap<String, AssetSpec>,
    /// Colour role overrides (`editor.bracketNesting.1 = "#ff0000"`), the
    /// one store for user colours of roles (ADR 0065, ADR 0074). Only
    /// roles in [`ide_contracts::colour_roles`]; never `safety.*`. Edited
    /// through the owning extension's colour settings.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub colours: BTreeMap<String, String>,
}

/// Most colour role overrides kept.
pub const MAX_COLOUR_OVERRIDES: usize = 256;

impl Overrides {
    /// Why the colour overrides cannot be applied, if they cannot.
    pub fn check_colours(&self) -> Result<(), String> {
        if self.colours.len() > MAX_COLOUR_OVERRIDES {
            return Err(format!("at most {MAX_COLOUR_OVERRIDES} colour overrides"));
        }
        for (role, colour) in &self.colours {
            if !ide_contracts::colour_roles::is_overridable(role) {
                return Err(format!(
                    "`{role}` is not a colour role that can be overridden"
                ));
            }
            if !ide_extensions::settings::is_colour(colour) {
                return Err(format!("`{colour}` is not #rrggbb or #rrggbbaa"));
            }
        }
        Ok(())
    }
}

impl Overrides {
    fn is_empty(&self) -> bool {
        self == &Overrides::default()
    }
}

/// `[appearance]` user settings. Workspace and project settings cannot set
/// appearance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AppearanceSettings {
    pub file_icons: String,
    pub project_icons: String,
    pub workbench_icons: String,
    pub symbol_icons: String,
    /// Colour theme id; `None` uses the profile's default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_theme: Option<String>,
    /// Font profile id; `None` is Sorite's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typography: Option<String>,
    /// The person's own fonts, over the profile's ([`crate::fonts`]). The
    /// editor's text size is `font_size`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface_font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface_font_size: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor_font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor_line_height: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor_ligatures: Option<bool>,
    pub icon_size: IconSize,
    /// Draw tones in the text role, and colour assets as built-ins.
    pub high_contrast: bool,
    #[serde(skip_serializing_if = "Overrides::is_empty")]
    pub overrides: Overrides,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            file_icons: builtin_pack(Slot::FileIcons).into(),
            project_icons: builtin_pack(Slot::ProjectIcons).into(),
            workbench_icons: builtin_pack(Slot::WorkbenchIcons).into(),
            symbol_icons: builtin_pack(Slot::SymbolIcons).into(),
            color_theme: None,
            typography: None,
            interface_font: None,
            interface_font_size: None,
            editor_font: None,
            editor_line_height: None,
            editor_ligatures: None,
            icon_size: IconSize::Medium,
            high_contrast: false,
            overrides: Overrides::default(),
        }
    }
}

impl AppearanceSettings {
    /// The pack selected for an icon slot.
    pub fn selected(&self, slot: Slot) -> Option<&str> {
        match slot {
            Slot::FileIcons => Some(&self.file_icons),
            Slot::ProjectIcons => Some(&self.project_icons),
            Slot::WorkbenchIcons => Some(&self.workbench_icons),
            Slot::SymbolIcons => Some(&self.symbol_icons),
            Slot::ColorTheme => self.color_theme.as_deref(),
            Slot::Typography => self.typography.as_deref(),
        }
    }

    /// Choose what a slot shows. The built-in id of the colour theme and
    /// of the typography clears the choice; choosing typography also
    /// clears the person's own fonts, which would hide it.
    pub fn select(&mut self, slot: Slot, pack: String) {
        match slot {
            Slot::FileIcons => self.file_icons = pack,
            Slot::ProjectIcons => self.project_icons = pack,
            Slot::WorkbenchIcons => self.workbench_icons = pack,
            Slot::SymbolIcons => self.symbol_icons = pack,
            Slot::ColorTheme => {
                self.color_theme = Some(pack).filter(|p| p != builtin_pack(slot));
            }
            Slot::Typography => {
                self.typography = Some(pack).filter(|p| p != builtin_pack(slot));
                self.interface_font = None;
                self.interface_font_size = None;
                self.editor_font = None;
                self.editor_line_height = None;
                self.editor_ligatures = None;
            }
        }
    }

    /// Whether the person chose any font setting besides the profile.
    pub fn has_own_fonts(&self) -> bool {
        self.interface_font.is_some()
            || self.interface_font_size.is_some()
            || self.editor_font.is_some()
            || self.editor_line_height.is_some()
            || self.editor_ligatures.is_some()
    }

    /// Whether this is the default (written as an empty table).
    pub fn is_default(&self) -> bool {
        self == &AppearanceSettings::default()
    }
}

// ---------------------------------------------------------------------
// Classification
// ---------------------------------------------------------------------

/// Identifiers of the open key families, interned per process. Append
/// only, so a key stored in a row never changes meaning; at most
/// [`MAX_INTERNED_KEYS`].
#[derive(Debug, Default, Clone)]
struct Interner {
    names: Vec<(Family, Box<str>)>,
    ids: HashMap<Family, HashMap<Box<str>, Key>>,
    /// Identifiers refused because the interner was full.
    refused: usize,
}

impl Interner {
    fn intern(&mut self, family: Family, id: &str) -> Option<Key> {
        if let Some(key) = self.get(family, id) {
            return Some(key);
        }
        let Some(key) = Key::open(self.names.len()) else {
            self.refused += 1;
            return None;
        };
        self.names.push((family, id.into()));
        self.ids.entry(family).or_default().insert(id.into(), key);
        Some(key)
    }

    fn get(&self, family: Family, id: &str) -> Option<Key> {
        self.ids.get(&family)?.get(id).copied()
    }

    fn name(&self, key: Key) -> Option<(Family, &str)> {
        let (family, id) = self.names.get(key.open_index()?)?;
        Some((*family, id))
    }
}

/// The host's bounded matcher over every language module's `classify`
/// rules and Sorite's own file and folder rules.
#[derive(Debug, Default)]
struct Rules {
    names: HashMap<Box<str>, Vec<Key>>,
    /// Folded suffixes, longest first.
    suffixes: Vec<(Box<str>, Key)>,
    folders: HashMap<Box<str>, Vec<Key>>,
}

/// Sorite's own rules, independent of any language.
const FILE_RULES: &[(&str, &str)] = &[
    ("README", "readme"),
    ("README.md", "readme"),
    ("README.txt", "readme"),
    ("README.rst", "readme"),
    ("LICENSE", "license"),
    ("LICENSE.md", "license"),
    ("LICENSE.txt", "license"),
    ("COPYING", "license"),
    ("CHANGELOG", "changelog"),
    ("CHANGELOG.md", "changelog"),
    (".gitignore", "ignore-file"),
    (".dockerignore", "ignore-file"),
    (".npmignore", "ignore-file"),
    (".gitattributes", "config"),
    (".editorconfig", "config"),
    (".env", "env"),
];

/// Folder names and their folder roles. Output folders count only when
/// the exclusion service excludes them (`build` may hold sources).
const FOLDER_ROLES: &[(&str, &str, bool)] = &[
    ("src", "folder-role.source", false),
    ("tests", "folder-role.test", false),
    ("test", "folder-role.test", false),
    ("__tests__", "folder-role.test", false),
    ("docs", "folder-role.docs", false),
    ("resources", "folder-role.resources", false),
    ("node_modules", "folder-role.dependencies", false),
    ("vendor", "folder-role.dependencies", false),
    (".venv", "folder-role.dependencies", false),
    ("target", "folder-role.output", true),
    ("bin", "folder-role.output", true),
    ("obj", "folder-role.output", true),
    ("dist", "folder-role.output", true),
    ("out", "folder-role.output", true),
    ("build", "folder-role.output", true),
    (".github", "folder-role.config", false),
    (".vscode", "folder-role.config", false),
    (".sorite", "folder-role.config", false),
];

impl Rules {
    fn build(languages: &LanguageRegistry) -> Rules {
        let mut rules = Rules::default();
        let mut add = |rule: &ClassifyRule| match &rule.matches {
            RuleMatch::Name(n) => {
                let list = rules.names.entry(fold(n).into()).or_default();
                if !list.contains(&rule.role) {
                    list.push(rule.role);
                }
            }
            RuleMatch::Suffix(s) => {
                let s: Box<str> = fold(s).into();
                if !rules
                    .suffixes
                    .iter()
                    .any(|(x, r)| *x == s && *r == rule.role)
                {
                    rules.suffixes.push((s, rule.role));
                }
            }
            RuleMatch::Folder(f) => {
                let list = rules.folders.entry(fold(f).into()).or_default();
                if !list.contains(&rule.role) {
                    list.push(rule.role);
                }
            }
        };
        for (name, role) in FILE_RULES {
            let rule = ClassifyRule::new(Some(name), None, None, role)
                .ok()
                .flatten()
                .expect("Sorite's file rules are valid");
            add(&rule);
        }
        for language in languages.iter() {
            for rule in &language.classify {
                add(rule);
            }
        }
        rules
            .suffixes
            .sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(&b.0)));
        rules
    }
}

/// Facts about an item, from the subsystems that own them. Everything is
/// optional: a row passes what it has and gets more specific icons as
/// later facts arrive.
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts<'a> {
    pub kind: ItemKind,
    /// The item's path, relative to its root when `root_relative`
    /// (folder rules look only at folders inside the root).
    pub path: Option<&'a Path>,
    /// The detected language id.
    pub language: Option<&'a str>,
    /// Marked generated (Git's `linguist-generated`, generated sources).
    pub generated: bool,
    /// Excluded from indexing or ignored by version control.
    pub excluded: bool,
    /// A member of a test target (from the project provider), or the
    /// kind of a target row.
    pub test_member: bool,
    pub target: Option<TargetKind>,
    /// `project.<kind>`, `framework.<id>` and `build-system.<id>` keys as
    /// family and identifier, primary first.
    pub project: &'a [(Family, &'a str)],
    pub symbol: Option<SymbolKind>,
    pub completion: Option<CompletionItemKind>,
    pub modifiers: &'a [Key],
}

/// The tables `classify` and `resolve` read, swapped as one value when
/// they change.
#[derive(Debug)]
struct Tables {
    generation: u64,
    rules: Rules,
    builtin: [Pack; 4],
    overrides: Pack,
    /// The selected pack of each icon slot, then the one it extends.
    layers: [Layers; 4],
}

type Layers = [Option<Arc<LoadedPack>>; 2];

impl Tables {
    /// The packs asked before the built-in one, first first.
    fn layers(&self, slot: usize) -> [Option<&Pack>; 3] {
        let [selected, parent] = &self.layers[slot];
        [
            Some(&self.overrides),
            selected.as_ref().map(|p| &p.pack),
            parent.as_ref().map(|p| &p.pack),
        ]
    }
}

/// A chosen pack, from its choice to its tables.
#[derive(Debug)]
enum PackState {
    /// Its mapping file has to be read, or is being read as `serial`.
    Loading {
        serial: u32,
        asked: bool,
    },
    Ready(Arc<LoadedPack>),
    Failed(Vec<String>),
}

fn slot_index(slot: Slot) -> Option<usize> {
    Slot::ICONS.iter().position(|s| *s == slot)
}

/// What [`Appearance::resolve`] needs besides the classification.
#[derive(Debug, Clone, Copy, Default)]
pub struct Item<'a> {
    /// The item's name (a file or folder name, borrowed from the row).
    pub name: &'a str,
    /// The name of the folder it is in, for `parent/name` entries.
    pub parent: Option<&'a str>,
    /// An expanded folder.
    pub open: bool,
    /// The item could not be read.
    pub unreadable: bool,
}

/// The subsystem: selection, the built-in packs, overrides, the key
/// interner and the classification rules.
pub struct Appearance {
    settings: AppearanceSettings,
    /// The active colour theme is a high contrast one.
    theme_high_contrast: bool,
    interner: Interner,
    tables: Arc<Tables>,
    diagnostics: Vec<String>,
    /// The packs of the enabled extensions.
    offers: Vec<IconPackOffer>,
    /// The font profiles and bundles of the enabled extensions.
    profiles: Vec<FontProfile>,
    bundles: Vec<Bundle>,
    /// The extensions were read: a choice without an offer is missing.
    offers_known: bool,
    /// The chosen ones and those they extend, by id.
    chosen: BTreeMap<String, (IconPackOffer, PackState)>,
    next_serial: u32,
    /// Choices that could not be used and were said to be so once.
    told: BTreeSet<String>,
    notices: Vec<String>,
}

impl std::fmt::Debug for Appearance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Appearance")
            .field("generation", &self.tables.generation)
            .field("interned", &self.interner.names.len())
            .finish_non_exhaustive()
    }
}

impl Appearance {
    pub(crate) fn new(settings: AppearanceSettings, languages: &LanguageRegistry) -> Self {
        let mut appearance = Appearance {
            settings,
            theme_high_contrast: false,
            interner: Interner::default(),
            tables: Arc::new(Tables {
                generation: 0,
                rules: Rules::default(),
                builtin: Default::default(),
                overrides: Pack::default(),
                layers: Default::default(),
            }),
            diagnostics: Vec::new(),
            offers: Vec::new(),
            profiles: Vec::new(),
            bundles: vec![Bundle::sorite()],
            offers_known: false,
            chosen: BTreeMap::new(),
            next_serial: 0,
            told: BTreeSet::new(),
            notices: Vec::new(),
        };
        appearance.rebuild(languages);
        appearance
    }

    pub fn settings(&self) -> &AppearanceSettings {
        &self.settings
    }

    /// Changes whenever any table does; frontends drop icons drawn from
    /// an older generation.
    pub fn generation(&self) -> u64 {
        self.tables.generation
    }

    /// Problems with the selection, the overrides or a pack: each says
    /// what fell back to the built-in pack.
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    /// Make `framework.<id>` keys known for the frameworks found.
    pub(crate) fn register_frameworks<'a>(&mut self, ids: impl Iterator<Item = &'a str>) {
        for id in ids {
            self.interner.intern(Family::Framework, id);
        }
    }

    /// Rebuild every table: the language registry (badges, rules, ids) or
    /// the settings changed.
    pub(crate) fn rebuild(&mut self, languages: &LanguageRegistry) {
        let mut diagnostics = Vec::new();
        let mut builtin: [Pack; 4] = Default::default();
        for (i, (slot, text)) in [
            (Slot::FileIcons, FILES),
            (Slot::ProjectIcons, PROJECTS),
            (Slot::WorkbenchIcons, WORKBENCH),
            (Slot::SymbolIcons, SYMBOLS),
        ]
        .into_iter()
        .enumerate()
        {
            match Pack::builtin(text) {
                Ok((pack, report)) => {
                    // Built-in data is checked by tests; report rather
                    // than panic in a release build.
                    for e in report.errors {
                        diagnostics.push(format!("{}: {e}", builtin_pack(slot)));
                    }
                    builtin[i] = pack;
                }
                Err(e) => diagnostics.push(format!("{}: {e}", builtin_pack(slot))),
            }
        }
        // Language badges are the built-in file pack's `language.*`
        // entries.
        let files = &mut builtin[0];
        for language in languages.iter() {
            let id = language.id.as_str();
            if self.interner.intern(Family::Language, id).is_none() {
                continue;
            }
            if let Some(icon) = &language.icon
                && let Ok(badge) = Badge::new(icon.badge())
            {
                files.open.entry(Family::Language).or_default().insert(
                    id.into(),
                    Entry::builtin(
                        AssetRef::Builtin {
                            glyph: Glyph::File,
                            badge: Some(badge),
                        },
                        Tint::Tone(icon.tone()),
                    ),
                );
            }
        }
        if self.interner.refused > 0 {
            diagnostics.push(format!(
                "{} identifiers were not interned (limit {MAX_INTERNED_KEYS}); their items use generic icons",
                self.interner.refused
            ));
        }
        let (overrides, report) = Pack::from_overrides(&self.settings.overrides);
        for e in report.errors {
            diagnostics.push(format!("[appearance.overrides]: {e}; ignored"));
        }
        for key in report.ignored {
            diagnostics.push(format!(
                "[appearance.overrides]: `{}` is from a newer key registry; ignored",
                short(&key)
            ));
        }
        let layers = self.choose_packs(&mut diagnostics);
        self.tables = Arc::new(Tables {
            generation: self.tables.generation + 1,
            rules: Rules::build(languages),
            builtin,
            overrides,
            layers,
        });
        self.diagnostics = diagnostics;
    }

    /// The layers of every slot from the packs chosen now. Packs no
    /// longer chosen are dropped, new ones wait to be read.
    fn choose_packs(&mut self, diagnostics: &mut Vec<String>) -> [Layers; 4] {
        let mut layers: [Layers; 4] = Default::default();
        if !self.offers_known {
            return layers;
        }
        let mut wanted = BTreeSet::new();
        for (i, slot) in Slot::ICONS.into_iter().enumerate() {
            let selected = self.settings.selected(slot).unwrap_or_default().to_owned();
            if selected == builtin_pack(slot) {
                continue;
            }
            let offer = self.offers.iter().find(|o| o.id == selected).cloned();
            let problem = match &offer {
                None => Some("is not installed or its extension is off".to_owned()),
                Some(o) if !o.slots.contains(&slot) => {
                    Some(format!("has no {}", slot.as_str().replace('-', " ")))
                }
                Some(_) => None,
            };
            if let Some(problem) = problem {
                self.unusable(diagnostics, slot, &selected, &problem);
                continue;
            }
            let offer = offer.expect("no problem without one");
            wanted.insert(selected.clone());
            layers[i][0] = self.pack(&offer);
            match self.chosen.get(&selected) {
                Some((_, PackState::Failed(problems))) => {
                    let problem = format!("cannot be used: {}", problems.join("; "));
                    self.unusable(diagnostics, slot, &selected, &problem);
                }
                Some((_, PackState::Ready(pack))) => {
                    self.told.remove(&selected);
                    if offer.newer || !pack.ignored.is_empty() {
                        diagnostics.push(format!(
                            "{}: icon pack `{}` was written for a newer Sorite; {} of its keys are not known here",
                            slot.as_str(),
                            short(&selected),
                            pack.ignored.len()
                        ));
                    }
                }
                _ => {}
            }
            // The built-in packs answer last anyway.
            let Some(parent) = offer.extends.as_ref().filter(|p| !is_builtin(p)) else {
                continue;
            };
            let found = self.offers.iter().find(|o| o.id == *parent).cloned();
            let problem = match found {
                None => Some("is not installed or its extension is off".to_owned()),
                Some(offer) => {
                    wanted.insert(parent.clone());
                    layers[i][1] = self.pack(&offer);
                    match self.chosen.get(parent) {
                        Some((_, PackState::Failed(p))) => {
                            Some(format!("cannot be used: {}", p.join("; ")))
                        }
                        _ => None,
                    }
                }
            };
            if let Some(problem) = problem {
                diagnostics.push(format!(
                    "{}: `{}`, which `{}` extends, {problem}",
                    slot.as_str(),
                    short(parent),
                    short(&selected)
                ));
            }
        }
        self.chosen.retain(|id, _| wanted.contains(id));
        layers
    }

    /// The tables of `offer` when they are ready; otherwise it is loading
    /// or failed. Read again when the extension it comes from changed.
    fn pack(&mut self, offer: &IconPackOffer) -> Option<Arc<LoadedPack>> {
        match self.chosen.get(&offer.id) {
            Some((known, state)) if known == offer => match state {
                PackState::Ready(pack) => Some(pack.clone()),
                PackState::Loading { .. } | PackState::Failed(_) => None,
            },
            _ => {
                self.next_serial += 1;
                let state = PackState::Loading {
                    serial: self.next_serial,
                    asked: false,
                };
                self.chosen.insert(offer.id.clone(), (offer.clone(), state));
                None
            }
        }
    }

    /// The slot keeps its built-in icons and the choice stays recorded;
    /// said once until the pack works again.
    fn unusable(&mut self, diagnostics: &mut Vec<String>, slot: Slot, id: &str, problem: &str) {
        let id = short(id);
        diagnostics.push(format!(
            "{}: icon pack `{id}` {problem}; using the built-in pack",
            slot.as_str()
        ));
        if self.told.insert(id.clone()) {
            self.notices.push(format!(
                "Icon pack `{id}` {problem}. Sorite's own icons are shown; the choice is kept."
            ));
        }
    }

    /// The packs the enabled extensions contribute; rebuild after it.
    pub(crate) fn set_offers(&mut self, offers: Vec<IconPackOffer>) {
        self.offers = offers;
        self.offers_known = true;
    }

    /// The font profiles and bundles the enabled extensions contribute.
    pub(crate) fn set_profiles(&mut self, profiles: Vec<FontProfile>, bundles: Vec<Bundle>) {
        self.profiles = profiles;
        self.bundles = std::iter::once(Bundle::sorite()).chain(bundles).collect();
        self.tell_missing_profile();
    }

    /// Say once that the chosen font profile is not there.
    fn tell_missing_profile(&mut self) {
        let Some(id) = self.settings.typography.clone() else {
            return;
        };
        if self.font_profile().is_some() {
            self.told.remove(&id);
        } else if self.offers_known && self.told.insert(id.clone()) {
            self.notices.push(format!(
                "Font profile `{}` is not installed or its extension is off. Sorite's own fonts are used; the choice is kept.",
                short(&id)
            ));
        }
    }

    /// The font profiles that can be chosen, besides Sorite's own.
    pub fn font_profiles(&self) -> &[FontProfile] {
        &self.profiles
    }

    /// The chosen font profile, if its extension is there.
    pub fn font_profile(&self) -> Option<&FontProfile> {
        let id = self.settings.typography.as_ref()?;
        self.profiles.iter().find(|p| p.id == *id)
    }

    /// The bundles that can be chosen; the first is Sorite's own.
    pub fn bundles(&self) -> &[Bundle] {
        &self.bundles
    }

    /// The icon packs that can be chosen, besides the built-in ones.
    pub fn icon_packs(&self) -> &[IconPackOffer] {
        &self.offers
    }

    /// Read the packs of `extension` again: its files changed.
    pub(crate) fn forget_packs(&mut self, extension: &str) {
        self.chosen.retain(|_, (o, _)| o.extension != extension);
    }

    /// The next chosen pack nothing reads yet.
    pub(crate) fn next_load(&mut self) -> Option<LoadJob> {
        self.chosen.iter_mut().find_map(|(id, (offer, state))| {
            let PackState::Loading { serial, asked } = state else {
                return None;
            };
            (!std::mem::replace(asked, true)).then(|| LoadJob {
                id: id.clone(),
                serial: *serial,
                folder: offer.folder.clone(),
                mapping: offer.mapping.clone(),
            })
        })
    }

    /// The job [`Self::next_load`] gave could not be handed over.
    pub(crate) fn load_later(&mut self, id: &str) {
        if let Some((_, PackState::Loading { asked, .. })) = self.chosen.get_mut(id) {
            *asked = false;
        }
    }

    /// A pack was read. Whether it is still the one asked for; the tables
    /// are rebuilt then.
    pub(crate) fn loaded(&mut self, outcome: LoadOutcome, languages: &LanguageRegistry) -> bool {
        let Some((_, state)) = self.chosen.get_mut(&outcome.id) else {
            return false;
        };
        if !matches!(state, PackState::Loading { serial, .. } if *serial == outcome.serial) {
            return false;
        }
        *state = match outcome.result {
            Ok(pack) => PackState::Ready(pack),
            Err(problems) => PackState::Failed(problems),
        };
        self.rebuild(languages);
        true
    }

    /// Whether icons other than the built-in packs' may be drawn: a pack
    /// was chosen, or the person overrode something.
    pub fn has_own_icons(&self) -> bool {
        !self.chosen.is_empty() || !self.settings.overrides.is_empty()
    }

    /// A chosen pack is still being read.
    pub fn is_loading(&self) -> bool {
        self.chosen
            .values()
            .any(|(_, s)| matches!(s, PackState::Loading { .. }))
    }

    /// The packs in use, each once.
    pub(crate) fn loaded_packs(&self) -> Vec<Arc<LoadedPack>> {
        self.chosen
            .values()
            .filter_map(|(_, s)| match s {
                PackState::Ready(pack) => Some(pack.clone()),
                _ => None,
            })
            .collect()
    }

    /// What the person should be told, once.
    pub(crate) fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// Estimated memory of the tables of contributed packs.
    pub fn pack_bytes(&self) -> usize {
        self.chosen
            .values()
            .map(|(_, s)| match s {
                PackState::Ready(pack) => pack.pack.bytes(),
                _ => 0,
            })
            .sum()
    }

    /// Whether icons are drawn for strong contrast: the person asked for
    /// it, or chose a high contrast colour theme.
    pub fn high_contrast(&self) -> bool {
        self.settings.high_contrast || self.theme_high_contrast
    }

    /// The active colour theme changed.
    pub(crate) fn set_theme_contrast(&mut self, high: bool, languages: &LanguageRegistry) {
        let before = self.high_contrast();
        self.theme_high_contrast = high;
        if self.high_contrast() != before {
            self.rebuild(languages);
        }
    }

    /// Replace the settings; returns the slots whose look changed.
    pub(crate) fn set_settings(
        &mut self,
        settings: AppearanceSettings,
        languages: &LanguageRegistry,
    ) -> Vec<Option<Slot>> {
        let old = std::mem::replace(&mut self.settings, settings);
        let mut changed = Vec::new();
        let icons_changed = old.overrides != self.settings.overrides
            || old.high_contrast != self.settings.high_contrast
            || old.icon_size != self.settings.icon_size;
        if icons_changed {
            changed.push(None);
        } else {
            for slot in Slot::ICONS {
                if old.selected(slot) != self.settings.selected(slot) {
                    changed.push(Some(slot));
                }
            }
        }
        if old.color_theme != self.settings.color_theme {
            changed.push(Some(Slot::ColorTheme));
        }
        // Fonts are in no table of icons.
        if !changed.is_empty() {
            self.rebuild(languages);
        }
        let fonts = |s: &AppearanceSettings| {
            (
                s.typography.clone(),
                s.interface_font.clone(),
                s.interface_font_size,
                s.editor_font.clone(),
                s.editor_line_height,
                s.editor_ligatures,
            )
        };
        if fonts(&old) != fonts(&self.settings) {
            changed.push(Some(Slot::Typography));
            self.tell_missing_profile();
        }
        changed
    }

    /// The key of an open-family identifier, if it is registered.
    pub fn open_key(&self, family: Family, id: &str) -> Option<Key> {
        self.interner.get(family, id)
    }

    /// The name of a key (`language.rust`).
    pub fn key_name(&self, key: Key) -> Option<String> {
        if let Some(name) = key.closed_name() {
            return Some(name.to_owned());
        }
        let (family, id) = self.interner.name(key)?;
        Some(format!("{}{id}", family.prefix()))
    }

    /// What an item is (pure over the facts and the rules).
    pub fn classify(&self, facts: &Facts<'_>) -> Classification {
        classify(&self.tables.rules, &self.interner, facts)
    }

    /// The icon of an item.
    pub fn resolve(&self, class: &Classification, item: &Item<'_>) -> IconRef {
        let slot = Slot::for_kind(class.kind);
        resolve(
            &self.tables,
            &self.interner,
            slot,
            class,
            item,
            self.high_contrast(),
        )
    }

    /// The icon of a workbench action: `command.<id>`, then
    /// `workbench.<glyph>`.
    pub fn workbench(&self, command: Option<&str>, glyph: Glyph) -> IconRef {
        let t = &*self.tables;
        let slot = slot_index(Slot::WorkbenchIcons).unwrap_or(0);
        let layers = t.layers(slot);
        let key = Key::closed(&workbench_key(glyph));
        let find = |p: &Pack| {
            command
                .and_then(|c| p.open_entry(Family::Command, c))
                .or_else(|| key.and_then(|k| p.map.get(&k).copied()))
        };
        let builtin = || {
            find(&t.builtin[slot])
                .unwrap_or_else(|| Entry::builtin(AssetRef::glyph(glyph), Tint::Text))
        };
        let base = layers.into_iter().flatten().find_map(find);
        finish(base, builtin, None, self.high_contrast())
    }
}

fn workbench_key(glyph: Glyph) -> String {
    format!("workbench.{}", glyph.as_str())
}

/// No background work, no folder state: the root rebuilds the tables
/// when the language registry or the settings change.
impl Subsystem for Appearance {}

fn symbol_key(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::FILE => "symbol.file",
        SymbolKind::MODULE => "symbol.module",
        SymbolKind::NAMESPACE => "symbol.namespace",
        SymbolKind::PACKAGE => "symbol.package",
        SymbolKind::CLASS => "symbol.class",
        SymbolKind::METHOD => "symbol.method",
        SymbolKind::PROPERTY => "symbol.property",
        SymbolKind::FIELD => "symbol.field",
        SymbolKind::CONSTRUCTOR => "symbol.constructor",
        SymbolKind::ENUM => "symbol.enum",
        SymbolKind::INTERFACE => "symbol.interface",
        SymbolKind::FUNCTION => "symbol.function",
        SymbolKind::VARIABLE => "symbol.variable",
        SymbolKind::CONSTANT => "symbol.constant",
        SymbolKind::STRING => "symbol.string",
        SymbolKind::NUMBER => "symbol.number",
        SymbolKind::BOOLEAN => "symbol.boolean",
        SymbolKind::ARRAY => "symbol.array",
        SymbolKind::OBJECT => "symbol.object",
        SymbolKind::KEY => "symbol.key",
        SymbolKind::NULL => "symbol.null",
        SymbolKind::ENUM_MEMBER => "symbol.enum-member",
        SymbolKind::STRUCT => "symbol.struct",
        SymbolKind::EVENT => "symbol.event",
        SymbolKind::OPERATOR => "symbol.operator",
        SymbolKind::TYPE_PARAMETER => "symbol.type-parameter",
        _ => "symbol.text",
    }
}

fn completion_key(kind: CompletionItemKind) -> &'static str {
    match kind {
        CompletionItemKind::METHOD => "symbol.method",
        CompletionItemKind::FUNCTION => "symbol.function",
        CompletionItemKind::CONSTRUCTOR => "symbol.constructor",
        CompletionItemKind::FIELD => "symbol.field",
        CompletionItemKind::VARIABLE => "symbol.variable",
        CompletionItemKind::CLASS => "symbol.class",
        CompletionItemKind::INTERFACE => "symbol.interface",
        CompletionItemKind::MODULE => "symbol.module",
        CompletionItemKind::PROPERTY => "symbol.property",
        CompletionItemKind::UNIT => "symbol.number",
        CompletionItemKind::VALUE => "symbol.constant",
        CompletionItemKind::ENUM => "symbol.enum",
        CompletionItemKind::KEYWORD => "symbol.keyword",
        CompletionItemKind::SNIPPET => "symbol.snippet",
        CompletionItemKind::COLOR => "symbol.constant",
        CompletionItemKind::FILE => "symbol.file",
        CompletionItemKind::FOLDER => "symbol.file",
        CompletionItemKind::ENUM_MEMBER => "symbol.enum-member",
        CompletionItemKind::CONSTANT => "symbol.constant",
        CompletionItemKind::STRUCT => "symbol.struct",
        CompletionItemKind::EVENT => "symbol.event",
        CompletionItemKind::OPERATOR => "symbol.operator",
        CompletionItemKind::TYPE_PARAMETER => "symbol.type-parameter",
        _ => "symbol.text",
    }
}

fn target_key(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Library => "target.library",
        TargetKind::Binary => "target.binary",
        TargetKind::Test => "target.test",
        TargetKind::Example => "target.example",
        TargetKind::Package | TargetKind::Solution => "target.package",
    }
}

/// Lowercase ASCII into a stack buffer; `None` when too long.
fn fold_into<'b>(buf: &'b mut [u8; MAX_NAME], parts: &[&str]) -> Option<&'b str> {
    let mut len = 0;
    for part in parts {
        let bytes = part.as_bytes();
        let end = len + bytes.len();
        if end > MAX_NAME {
            return None;
        }
        buf[len..end].copy_from_slice(bytes);
        len = end;
    }
    buf[..len].make_ascii_lowercase();
    std::str::from_utf8(&buf[..len]).ok()
}

fn classify(rules: &Rules, interner: &Interner, facts: &Facts<'_>) -> Classification {
    let mut c = Classification::new(facts.kind);
    let key = Key::of;
    match facts.kind {
        ItemKind::Symbol => {
            let name = facts
                .symbol
                .map(symbol_key)
                .or_else(|| facts.completion.map(completion_key))
                .unwrap_or("symbol.text");
            c.add_role(key(name));
            if facts.test_member {
                c.add_role(key("symbol.test"));
            }
        }
        ItemKind::Target | ItemKind::Project | ItemKind::ProjectGroup => {
            if let Some(target) = facts.target {
                c.add_project(key(target_key(target)));
            }
        }
        _ => {}
    }
    for (family, id) in facts.project {
        if let Some(k) = interner.get(*family, id) {
            c.add_project(k);
        }
    }
    for m in facts.modifiers {
        c.add_modifier(*m);
    }
    if let Some(language) = facts.language {
        c.set_language(interner.get(Family::Language, language));
    }
    let Some(path) = facts.path else {
        return c;
    };
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let mut buf = [0u8; MAX_NAME];
    if facts.kind.is_folder_like() {
        if let Some(folded) = fold_into(&mut buf, &[name])
            && let Some((_, role, needs_exclusion)) = FOLDER_ROLES
                .iter()
                .find(|(n, _, _)| n.eq_ignore_ascii_case(folded))
            && (!needs_exclusion || facts.excluded)
        {
            c.add_role(key(role));
        }
        if facts.generated {
            c.add_role(key("folder-role.generated"));
        }
        return c;
    }
    if matches!(facts.kind, ItemKind::File | ItemKind::Symlink) {
        if let Some(folded) = fold_into(&mut buf, &[name]) {
            if let Some(roles) = rules.names.get(folded) {
                for r in roles {
                    c.add_role(*r);
                }
            }
            for (suffix, role) in &rules.suffixes {
                if folded.len() > suffix.len() && folded.ends_with(&**suffix) {
                    c.add_role(*role);
                }
            }
        }
        if let Some(parent) = path.parent() {
            for folder in parent.iter().rev().take(MAX_RULE_DEPTH) {
                let Some(folder) = folder.to_str() else {
                    continue;
                };
                if let Some(folded) = fold_into(&mut buf, &[folder])
                    && let Some(roles) = rules.folders.get(folded)
                {
                    for r in roles {
                        c.add_role(*r);
                    }
                }
            }
        }
        if facts.generated {
            c.add_role(key("role.generated"));
        }
        if facts.test_member {
            c.add_role(key("role.test"));
        }
    }
    c
}

fn resolve(
    t: &Tables,
    interner: &Interner,
    slot: Slot,
    class: &Classification,
    item: &Item<'_>,
    high_contrast: bool,
) -> IconRef {
    let slot = slot_index(slot).unwrap_or(0);
    let builtin = [Some(&t.builtin[slot]), None, None];
    let layers = t.layers(slot);
    let overlay = class.roles().iter().chain(class.modifiers()).find_map(|k| {
        layers
            .iter()
            .chain(&builtin)
            .flatten()
            .find_map(|p| p.overlays.get(k).copied())
    });
    if item.unreadable {
        let key = Key::of("resource.unreadable");
        let find = |packs: [Option<&Pack>; 3]| {
            packs
                .into_iter()
                .flatten()
                .find_map(|p| p.map.get(&key).copied())
        };
        if let Some(own) = find(builtin) {
            return finish(find(layers), || own, None, high_contrast);
        }
    }
    finish(
        tier_walk(layers, interner, class, item),
        || {
            tier_walk(builtin, interner, class, item)
                .unwrap_or_else(|| Entry::builtin(AssetRef::glyph(Glyph::File), Tint::Text))
        },
        overlay,
        high_contrast,
    )
}

/// The answer: `found` in the layers, else the built-in entry. In high
/// contrast, tones are drawn in the text role, and an icon in its own
/// colours needs a file made for it, else the built-in icon is drawn.
fn finish(
    found: Option<Entry>,
    builtin: impl Fn() -> Entry,
    overlay: Option<Entry>,
    high_contrast: bool,
) -> IconRef {
    let tint = |tint: Tint| match tint {
        Tint::Tone(_) if high_contrast => Tint::Text,
        tint => tint,
    };
    let own = |e: &Entry| !high_contrast || e.tint != Tint::Original || e.high_contrast;
    let base = found.filter(own).unwrap_or_else(&builtin);
    let placeholder = matches!(base.asset, AssetRef::Pack(_)).then(|| {
        let entry = builtin();
        (entry.asset, tint(entry.tint))
    });
    IconRef {
        base: base.asset,
        tint: tint(base.tint),
        overlay: overlay.map(|o| o.asset),
        placeholder,
    }
}

/// Tiers 1 to 8, asking every pack of `packs` in each tier before the
/// next: a role the extended pack maps wins over an extension the
/// selected one maps.
fn tier_walk(
    packs: [Option<&Pack>; 3],
    interner: &Interner,
    class: &Classification,
    item: &Item<'_>,
) -> Option<Entry> {
    let first = |find: &dyn Fn(&Pack) -> Option<Entry>| packs.into_iter().flatten().find_map(find);
    let mut buf = [0u8; MAX_NAME];
    let folder = class.kind.is_folder_like();
    let named = !item.name.is_empty()
        && matches!(
            class.kind,
            ItemKind::File | ItemKind::Folder | ItemKind::Root | ItemKind::Symlink
        );
    if named {
        // Tiers 1 and 2: name with parent, then name (folders try their
        // `.open` entry first when expanded).
        for parent in [item.parent, None] {
            let opens: &[&str] = if folder && item.open {
                &[".open", ""]
            } else {
                &[""]
            };
            let found = first(&|pack| {
                let table = if folder { &pack.folders } else { &pack.names };
                let mut buf = [0u8; MAX_NAME];
                opens.iter().find_map(|open| {
                    let parts: &[&str] = match parent {
                        Some(p) => &[p, "/", item.name, open],
                        None => &[item.name, open],
                    };
                    table.get(fold_into(&mut buf, parts)?).copied()
                })
            });
            if found.is_some() {
                return found;
            }
            if parent.is_none() {
                break;
            }
        }
    }
    // Tier 3: semantic roles in classification order (overlays never
    // stop the walk: they are not in `map`).
    for role in class.roles() {
        if let Some(e) = first(&|pack| pack.map.get(role).copied()) {
            return Some(e);
        }
    }
    if named && !folder {
        // Tiers 4 and 5: extensions, longest first, with parent then alone.
        let name = item.name;
        let dots = name
            .char_indices()
            .filter(|(i, c)| *c == '.' && *i > 0)
            .map(|(i, _)| i);
        for at in dots {
            let ext = &name[at + 1..];
            if ext.is_empty() {
                continue;
            }
            for parent in [item.parent, None] {
                let parts: &[&str] = match parent {
                    Some(p) => &[p, "/", ext],
                    None => &[ext],
                };
                if let Some(key) = fold_into(&mut buf, parts)
                    && let Some(e) = first(&|pack| pack.extensions.get(key).copied())
                {
                    return Some(e);
                }
                if parent.is_none() {
                    break;
                }
            }
        }
    }
    // Tier 6: language.
    if let Some(language) = class.language()
        && let Some((family, id)) = interner.name(language)
        && let Some(e) = first(&|pack| pack.open_entry(family, id))
    {
        return Some(e);
    }
    // Tier 7: project, framework and target keys.
    for key in class.project() {
        let found = match key.closed_name() {
            Some(_) => first(&|pack| pack.map.get(key).copied()),
            None => interner
                .name(*key)
                .and_then(|(family, id)| first(&|pack| pack.open_entry(family, id))),
        };
        if found.is_some() {
            return found;
        }
    }
    // Tier 8: generic.
    let generic = class.generic(item.open);
    first(&|pack| pack.map.get(&generic).copied())
}

/// The classification of a path the caller knows the kind of, from the
/// facts that sit in the composition root (language, exclusions,
/// attributes).
pub(crate) fn path_facts<'a>(
    kind: ItemKind,
    path: &'a Path,
    language: Option<&'a str>,
    excluded: bool,
    generated: bool,
) -> Facts<'a> {
    Facts {
        kind,
        path: Some(path),
        language,
        excluded,
        generated,
        ..Facts::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn appearance() -> Appearance {
        Appearance::new(AppearanceSettings::default(), &LanguageRegistry::default())
    }

    #[test]
    fn built_in_packs_load_without_problems_and_map_every_generic_key() {
        let a = appearance();
        assert!(a.diagnostics().is_empty(), "{:?}", a.diagnostics());
        for pack in &a.tables.builtin {
            for kind in [
                ItemKind::File,
                ItemKind::Folder,
                ItemKind::Root,
                ItemKind::Symlink,
                ItemKind::ProjectGroup,
                ItemKind::Project,
                ItemKind::Target,
                ItemKind::Symbol,
                ItemKind::DatabaseObject,
                ItemKind::WorkbenchItem,
            ] {
                for open in [false, true] {
                    let key = Classification::new(kind).generic(open);
                    // Every slot's pack maps the generic keys of the kinds
                    // it draws; `resource.file` is mapped everywhere.
                    if Slot::for_kind(kind)
                        == Slot::ICONS[a
                            .tables
                            .builtin
                            .iter()
                            .position(|p| std::ptr::eq(p, pack))
                            .unwrap()]
                        || key == Key::of("resource.file")
                    {
                        assert!(pack.map.contains_key(&key), "{:?}", key.closed_name());
                    }
                }
            }
        }
        // One workbench entry per glyph.
        for glyph in Glyph::ALL {
            let icon = a.workbench(None, *glyph);
            assert_eq!(icon.base, AssetRef::glyph(*glyph));
        }
    }

    #[test]
    fn the_interner_is_append_only_and_bounded() {
        let mut interner = Interner::default();
        let rust = interner.intern(Family::Language, "rust").unwrap();
        for i in 1..MAX_INTERNED_KEYS {
            assert!(
                interner
                    .intern(Family::Framework, &format!("f{i}"))
                    .is_some()
            );
        }
        // Full: a new identifier is absent; known ones keep their key.
        assert_eq!(interner.intern(Family::Language, "go"), None);
        assert_eq!(interner.refused, 1);
        assert_eq!(interner.intern(Family::Language, "rust"), Some(rust));
        assert_eq!(interner.name(rust), Some((Family::Language, "rust")));
        // The same identifier in another family is another key.
        assert_eq!(interner.get(Family::Framework, "rust"), None);
    }

    #[test]
    fn folding_stays_on_the_stack_and_skips_long_names() {
        let mut buf = [0u8; MAX_NAME];
        assert_eq!(
            fold_into(&mut buf, &["Src", "/", "Main.RS"]),
            Some("src/main.rs")
        );
        let long = "a".repeat(MAX_NAME + 1);
        assert_eq!(fold_into(&mut buf, &[&long]), None);
        assert_eq!(fold_into(&mut buf, &["Ä.TXT"]), Some("Ä.txt"));
    }
}
