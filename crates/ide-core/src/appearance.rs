//! Appearance (ADR 0065, NF-R13): which icon each item gets, from the
//! selected packs, and the `[appearance]` settings.
//!
//! - [`classify`] says *what an item is* from facts the caller already
//!   holds (language, roles from the language modules' `classify` rules,
//!   generated and excluded paths, target kinds, symbol and completion
//!   kinds). It never depends on the selected pack.
//! - [`Appearance::resolve`] says *how it looks*: it walks the tiers of
//!   the specification (name with parent, name, role, compound extension,
//!   extension, language, project, generic) through the layers (the
//!   person's overrides, then the selected pack), then the built-in pack.
//!   It allocates nothing.
//!
//! Built-in packs are data in the mapping schema of packs
//! (`builtin/appearance/*.toml`) plus the language modules' badges
//! (NF-R10). Third-party packs, manifest format 5 and SVG assets come in
//! P4-035; until then every slot resolves to its built-in pack.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use ide_contracts::IconTone;
use ide_contracts::appearance::{
    AssetRef, Badge, Classification, ClassifyRule, Family, Glyph, IconRef, ItemKind, Key,
    MAX_INTERNED_KEYS, ParsedKey, RuleMatch, Slot, Tint, parse_key,
};
use ide_languages::LanguageRegistry;
use ide_languages::lsp::lsp_types::{CompletionItemKind, SymbolKind};
use ide_languages::provider::TargetKind;
use serde::{Deserialize, Serialize};

use crate::subsystem::Subsystem;

/// Longest name (or `parent/name`) the name and extension tiers look at.
const MAX_NAME: usize = 255;
/// Most folders above an item that folder rules look at.
const MAX_RULE_DEPTH: usize = 32;
/// Most overrides per table in `[appearance.overrides]`.
pub const MAX_OVERRIDES: usize = 256;

const FILES: &str = include_str!("builtin/appearance/files.toml");
const PROJECTS: &str = include_str!("builtin/appearance/projects.toml");
const WORKBENCH: &str = include_str!("builtin/appearance/workbench.toml");
const SYMBOLS: &str = include_str!("builtin/appearance/symbols.toml");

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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AppearanceSettings {
    pub file_icons: String,
    pub project_icons: String,
    pub workbench_icons: String,
    pub symbol_icons: String,
    /// Colour theme id; `None` uses the profile's default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_theme: Option<String>,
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
            Slot::Typography => None,
        }
    }

    /// Whether this is the default (written as an empty table).
    pub fn is_default(&self) -> bool {
        self == &AppearanceSettings::default()
    }
}

// ---------------------------------------------------------------------
// Packs
// ---------------------------------------------------------------------

/// A mapping file (the schema of section 6, built-in glyph assets only).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct MappingFile {
    defaults: BTreeMap<String, String>,
    assets: BTreeMap<String, AssetSpec>,
    names: BTreeMap<String, String>,
    extensions: BTreeMap<String, String>,
    folders: BTreeMap<String, String>,
    map: BTreeMap<String, String>,
    overlays: BTreeMap<String, String>,
}

/// One drawable entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Entry {
    asset: AssetRef,
    tint: Tint,
}

impl AssetSpec {
    fn entry(&self) -> Result<Entry, String> {
        let glyph = Glyph::parse(&self.glyph)
            .ok_or_else(|| format!("`{}` is not a built-in glyph", short(&self.glyph)))?;
        let badge = self.badge.as_deref().map(Badge::new).transpose()?;
        let tint = match self.tint.as_deref() {
            None | Some("text") => Tint::Text,
            Some("original") => Tint::Original,
            Some(tone) => Tint::Tone(
                IconTone::parse(tone).ok_or_else(|| format!("`{}` is not a tint", short(tone)))?,
            ),
        };
        Ok(Entry {
            asset: AssetRef::Builtin { glyph, badge },
            tint,
        })
    }
}

fn short(text: &str) -> String {
    text.chars().take(64).collect()
}

/// Lowercase ASCII, as every name and extension table is keyed.
fn fold(text: &str) -> String {
    text.to_ascii_lowercase()
}

/// A pack's tables, keyed for allocation-free lookups.
#[derive(Debug, Default)]
struct Pack {
    /// Folded `name` and `parent/name`.
    names: HashMap<Box<str>, Entry>,
    /// Folded `ext`, `compound.ext` and `parent/ext`.
    extensions: HashMap<Box<str>, Entry>,
    /// Folded folder names, with `.open` variants.
    folders: HashMap<Box<str>, Entry>,
    /// Closed keys.
    map: HashMap<Key, Entry>,
    /// Open-family keys by family, kept as identifiers: bound whenever the
    /// identifier is registered.
    open: HashMap<Family, HashMap<Box<str>, Entry>>,
    /// Roles and modifiers drawn as overlays.
    overlays: HashMap<Key, Entry>,
}

/// Problems found loading a pack or the overrides.
#[derive(Debug, Default)]
struct Report {
    errors: Vec<String>,
    /// Keys of a newer registry: ignored.
    ignored: Vec<String>,
}

impl Pack {
    fn parse(text: &str) -> Result<(Pack, Report), String> {
        let file: MappingFile = toml::from_str(text).map_err(|e| e.to_string())?;
        let mut report = Report::default();
        let mut assets = HashMap::new();
        for (name, spec) in &file.assets {
            match spec.entry() {
                Ok(entry) => {
                    assets.insert(name.as_str(), entry);
                }
                Err(e) => report.errors.push(format!("asset `{}`: {e}", short(name))),
            }
        }
        let asset = |report: &mut Report, name: &str| {
            let found = assets.get(name).copied();
            if found.is_none() {
                report
                    .errors
                    .push(format!("`{}` is not an asset of this pack", short(name)));
            }
            found
        };
        let mut pack = Pack::default();
        for (default, name) in &file.defaults {
            let key = match default.as_str() {
                "file" => "resource.file",
                "folder" => "resource.folder",
                "folder_open" => "resource.folder.open",
                "root" => "resource.root",
                "root_open" => "resource.root.open",
                other => {
                    report
                        .errors
                        .push(format!("`{}` is not a default", short(other)));
                    continue;
                }
            };
            if let Some(entry) = asset(&mut report, name) {
                pack.map.insert(Key::of(key), entry);
            }
        }
        let tables = [
            (&file.names, &mut pack.names, "names"),
            (&file.extensions, &mut pack.extensions, "extensions"),
            (&file.folders, &mut pack.folders, "folders"),
        ];
        for (from, into, table) in tables {
            for (name, target) in from {
                if let Some(entry) = asset(&mut report, target) {
                    insert_folded(&mut report, into, table, name, entry);
                }
            }
        }
        for (key, target) in &file.map {
            if let Some(entry) = asset(&mut report, target) {
                pack.insert_key(&mut report, key, entry, false);
            }
        }
        for (key, target) in &file.overlays {
            if let Some(entry) = asset(&mut report, target) {
                pack.insert_key(&mut report, key, entry, true);
            }
        }
        Ok((pack, report))
    }

    fn from_overrides(overrides: &Overrides) -> (Pack, Report) {
        let mut report = Report::default();
        let mut pack = Pack::default();
        let tables = [
            (&overrides.names, &mut pack.names, "names"),
            (&overrides.extensions, &mut pack.extensions, "extensions"),
            (&overrides.folders, &mut pack.folders, "folders"),
        ];
        for (from, into, table) in tables {
            for (name, spec) in from.iter().take(MAX_OVERRIDES) {
                match spec.entry() {
                    Ok(entry) => insert_folded(&mut report, into, table, name, entry),
                    Err(e) => report
                        .errors
                        .push(format!("{table} `{}`: {e}", short(name))),
                }
            }
        }
        for (overlay, from) in [(false, &overrides.map), (true, &overrides.overlays)] {
            for (key, spec) in from.iter().take(MAX_OVERRIDES) {
                match spec.entry() {
                    Ok(entry) => pack.insert_key(&mut report, key, entry, overlay),
                    Err(e) => report.errors.push(format!("`{}`: {e}", short(key))),
                }
            }
        }
        (pack, report)
    }

    fn insert_key(&mut self, report: &mut Report, key: &str, entry: Entry, overlay: bool) {
        match parse_key(key) {
            Ok(ParsedKey::Closed(k)) => {
                let modifier = matches!(k.family(), Some(Family::Modifier | Family::Visibility));
                if overlay {
                    if k.is_role() || modifier {
                        self.overlays.insert(k, entry);
                    } else {
                        report
                            .errors
                            .push(format!("`{key}`: only roles and modifiers are overlays"));
                    }
                } else if modifier {
                    report
                        .errors
                        .push(format!("`{key}`: modifiers are only drawn as overlays"));
                } else {
                    self.map.insert(k, entry);
                }
            }
            Ok(ParsedKey::Open { family, id }) if !overlay => {
                self.open
                    .entry(family)
                    .or_default()
                    .insert(id.into(), entry);
            }
            Ok(ParsedKey::Open { .. }) => report
                .errors
                .push(format!("`{key}`: only roles and modifiers are overlays")),
            Ok(ParsedKey::Forward(_)) => report.ignored.push(key.to_owned()),
            Err(e) => report.errors.push(e.to_string()),
        }
    }

    fn open_entry(&self, family: Family, id: &str) -> Option<Entry> {
        self.open.get(&family)?.get(id).copied()
    }
}

fn insert_folded(
    report: &mut Report,
    into: &mut HashMap<Box<str>, Entry>,
    table: &str,
    name: &str,
    entry: Entry,
) {
    if name.is_empty() || name.len() > MAX_NAME {
        report
            .errors
            .push(format!("{table}: `{}` is empty or too long", short(name)));
        return;
    }
    if into.insert(fold(name).into(), entry).is_some() {
        report.errors.push(format!(
            "{table}: `{}` is mapped twice (names compare without case)",
            short(name)
        ));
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
    interner: Interner,
    tables: Arc<Tables>,
    diagnostics: Vec<String>,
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
            interner: Interner::default(),
            tables: Arc::new(Tables {
                generation: 0,
                rules: Rules::default(),
                builtin: Default::default(),
                overrides: Pack::default(),
            }),
            diagnostics: Vec::new(),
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
            match Pack::parse(text) {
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
                    Entry {
                        asset: AssetRef::Builtin {
                            glyph: Glyph::File,
                            badge: Some(badge),
                        },
                        tint: Tint::Tone(icon.tone()),
                    },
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
        for slot in Slot::ICONS {
            let selected = self.settings.selected(slot).unwrap_or_default();
            if selected != builtin_pack(slot) {
                diagnostics.push(format!(
                    "{}: icon pack `{}` is not installed; using the built-in pack",
                    slot.as_str(),
                    short(selected)
                ));
            }
        }
        self.tables = Arc::new(Tables {
            generation: self.tables.generation + 1,
            rules: Rules::build(languages),
            builtin,
            overrides,
        });
        self.diagnostics = diagnostics;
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
        if !changed.is_empty() {
            self.rebuild(languages);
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
            self.settings.high_contrast,
        )
    }

    /// The icon of a workbench action: `command.<id>`, then
    /// `workbench.<glyph>`.
    pub fn workbench(&self, command: Option<&str>, glyph: Glyph) -> IconRef {
        let t = &*self.tables;
        let pack = &t.builtin[slot_index(Slot::WorkbenchIcons).unwrap_or(0)];
        let key = Key::closed(&workbench_key(glyph));
        let find = |p: &Pack| {
            command
                .and_then(|c| p.open_entry(Family::Command, c))
                .or_else(|| key.and_then(|k| p.map.get(&k).copied()))
        };
        let entry = find(&t.overrides).or_else(|| find(pack)).unwrap_or(Entry {
            asset: AssetRef::glyph(glyph),
            tint: Tint::Text,
        });
        finish(entry, None, self.settings.high_contrast)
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
    let builtin = &t.builtin[slot_index(slot).unwrap_or(0)];
    // The overrides layer, then the selected pack (the built-in until
    // P4-035 installs others).
    let layers: [&Pack; 1] = [&t.overrides];
    let overlay = class.roles().iter().chain(class.modifiers()).find_map(|k| {
        layers
            .iter()
            .find_map(|p| p.overlays.get(k).copied())
            .or_else(|| builtin.overlays.get(k).copied())
    });
    if item.unreadable
        && let Some(entry) = layers
            .iter()
            .copied()
            .chain([builtin])
            .find_map(|p| p.map.get(&Key::of("resource.unreadable")).copied())
    {
        return finish(entry, None, high_contrast);
    }
    let base = layers
        .iter()
        .find_map(|p| tier_walk(p, interner, class, item))
        .or_else(|| tier_walk(builtin, interner, class, item))
        .unwrap_or(Entry {
            asset: AssetRef::glyph(Glyph::File),
            tint: Tint::Text,
        });
    // A colour asset without a high-contrast variant falls back to the
    // built-in procedural icon.
    let base = if high_contrast && base.tint == Tint::Original {
        tier_walk(builtin, interner, class, item).unwrap_or(base)
    } else {
        base
    };
    finish(base, overlay, high_contrast)
}

fn finish(base: Entry, overlay: Option<Entry>, high_contrast: bool) -> IconRef {
    let tint = match base.tint {
        Tint::Tone(_) if high_contrast => Tint::Text,
        tint => tint,
    };
    IconRef {
        base: base.asset,
        tint,
        overlay: overlay.map(|o| o.asset),
    }
}

/// Tiers 1 to 8 in one pack. The specification walks tiers outside and
/// layers inside; with the overrides as the only layer before the built-in
/// pack the two orders give the same answer. P4-035, adding the selected
/// and `extends` layers, must interleave them per tier.
fn tier_walk(
    pack: &Pack,
    interner: &Interner,
    class: &Classification,
    item: &Item<'_>,
) -> Option<Entry> {
    let mut buf = [0u8; MAX_NAME];
    let folder = class.kind.is_folder_like();
    let named = !item.name.is_empty()
        && matches!(
            class.kind,
            ItemKind::File | ItemKind::Folder | ItemKind::Root | ItemKind::Symlink
        );
    if named {
        let table = if folder { &pack.folders } else { &pack.names };
        // Tiers 1 and 2: name with parent, then name (folders try their
        // `.open` entry first when expanded).
        for parent in [item.parent, None] {
            let opens: &[&str] = if folder && item.open {
                &[".open", ""]
            } else {
                &[""]
            };
            for open in opens {
                let parts: &[&str] = match parent {
                    Some(p) => &[p, "/", item.name, open],
                    None => &[item.name, open],
                };
                if let Some(key) = fold_into(&mut buf, parts)
                    && let Some(e) = table.get(key)
                {
                    return Some(*e);
                }
            }
            if parent.is_none() {
                break;
            }
        }
    }
    // Tier 3: semantic roles in classification order (overlays never
    // stop the walk: they are not in `map`).
    for role in class.roles() {
        if let Some(e) = pack.map.get(role) {
            return Some(*e);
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
                    && let Some(e) = pack.extensions.get(key)
                {
                    return Some(*e);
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
        && let Some(e) = pack.open_entry(family, id)
    {
        return Some(e);
    }
    // Tier 7: project, framework and target keys.
    for key in class.project() {
        let found = match key.closed_name() {
            Some(_) => pack.map.get(key).copied(),
            None => interner
                .name(*key)
                .and_then(|(family, id)| pack.open_entry(family, id)),
        };
        if found.is_some() {
            return found;
        }
    }
    // Tier 8: generic.
    pack.map.get(&class.generic(item.open)).copied()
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
