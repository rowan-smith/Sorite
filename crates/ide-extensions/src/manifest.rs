//! The extension manifest (`extension.toml`), formats 1 to 6.
//!
//! Extensions are *declarative*: they contribute data (themes, language
//! associations, decoration rules, commands with built-in actions, settings)
//! and never execute code. Unknown fields are rejected so that a manifest
//! written for a future code-executing runtime cannot be silently loaded with
//! weaker semantics.
//!
//! Format 2 adds dependencies (`requires`), language provider references
//! (qualified ids of trusted providers compiled into the IDE), a provider
//! contract version and settings. Format 3 adds capability bindings
//! (`contributes.capabilities`) and command metadata.
//!
//! Format 4 (PF-013) adds what any model beyond pure data needs: the host
//! API range and where the extension runs (`[host]`), dependencies with
//! version ranges and `conflicts`, `permissions` with the reason shown to
//! the user, `activation` events, requested `[limits]`, and richer settings
//! (enumerations, lists, scope). `engine` is replaced by `host.api`.
//!
//! Every format is read into one model, the format 4 shape: older formats
//! are upgraded in memory with no permissions and `onStartup` activation,
//! which is how they behaved before. Using a field in a format older than
//! the one that introduced it is an error. [`check`] returns every problem
//! with its key path; [`crate::validate`] adds positions.

use std::collections::{BTreeMap, BTreeSet};

use ide_contracts::appearance::Slot;
use regex::RegexBuilder;
use semver::{Version, VersionReq};
use serde::Deserialize;

use crate::activation::{ActivationEvent, MAX_ACTIVATION_EVENTS};
use crate::permissions::{MAX_PERMISSION_REASON, MAX_PERMISSIONS, Permission};

/// The extension API version implemented by this build. Manifests declare a
/// semver requirement against it (`host.api`, `engine` before format 4).
pub const EXTENSION_API_VERSION: Version = Version::new(0, 1, 0);

/// The newest manifest format understood by this build.
pub const MANIFEST_FORMAT: u32 = 7;
/// The oldest manifest format still accepted.
pub const MIN_MANIFEST_FORMAT: u32 = 1;
/// Upper bound on `requires` entries.
pub const MAX_REQUIRES: usize = 16;
/// Upper bound on `conflicts` entries.
pub const MAX_CONFLICTS: usize = 16;
/// Upper bound on a string setting's length.
pub const MAX_SETTING_STRING: usize = 4096;
/// Longest name, description or publisher.
pub const MAX_TEXT: usize = 1024;

pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
pub const MAX_CONTRIBUTIONS_PER_KIND: usize = 64;
pub const MAX_PATTERN_LEN: usize = 512;
/// Deepest nesting of tables and arrays a manifest may use.
pub const MAX_NESTING: usize = 16;
const REGEX_SIZE_LIMIT: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("manifest is larger than {MAX_MANIFEST_BYTES} bytes")]
    TooLarge,
    #[error("manifest nests tables or arrays deeper than {MAX_NESTING} levels")]
    TooDeep,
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
    #[error("`{0}` needs manifest_version 4")]
    NeedsFormat4(&'static str),
    #[error("`{0}` needs manifest_version 5")]
    NeedsFormat5(&'static str),
    #[error("`{0}` needs manifest_version 6")]
    NeedsFormat6(&'static str),
    #[error("`{0}` needs manifest_version 7")]
    NeedsFormat7(&'static str),
    #[error("code: {0}")]
    InvalidCode(&'static str),
    #[error("{0}")]
    InvalidMetadata(String),
    #[error("{0}")]
    Replaced(&'static str),
    #[error("missing `{0}`")]
    Missing(&'static str),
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
    #[error("invalid permission: {0}")]
    InvalidPermission(String),
    #[error("invalid activation event: {0}")]
    InvalidActivation(String),
    #[error("invalid limit: {0}")]
    InvalidLimit(String),
    #[error("{0} is too long (limit {MAX_TEXT} bytes)")]
    TooLong(&'static str),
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

/// Where an extension's logic runs when the workspace is remote.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunsOn {
    /// Beside the user interface.
    #[default]
    Ui,
    /// Beside the workspace files.
    Workspace,
}

/// `[host]` (format 4): what host the extension needs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Host {
    /// Semver requirement on [`EXTENSION_API_VERSION`], e.g. `^0.1`.
    pub api: String,
    #[serde(default)]
    pub runs_on: RunsOn,
}

/// Another extension this one needs, with an optional version range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub id: String,
    /// Semver requirement on the dependency's version (format 4).
    pub version: Option<String>,
}

impl Dependency {
    /// Whether `version` satisfies the range (no range: any).
    pub fn accepts(&self, version: &Version) -> bool {
        self.version
            .as_deref()
            .is_none_or(|r| VersionReq::parse(r).is_ok_and(|r| r.matches(version)))
    }
}

/// One requested permission and the reason shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRequest {
    pub permission: Permission,
    pub reason: String,
}

/// `[code]` (format 7, ADR 0116): code of the extension's own. Whether a
/// build runs any is the host's to say ([`crate::ExtensionRegistry::set_runs_code`]).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Code {
    pub kind: CodeKind,
    /// The file, in the extension's folder.
    pub file: String,
    /// The file's SHA-256 in lower-case hexadecimal digits, so that this
    /// manifest's own digest stands for the code too.
    pub sha256: String,
}

/// How the code is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodeKind {
    /// A WebAssembly module that answers calls.
    Module,
}

impl Code {
    pub fn digest(&self) -> Option<[u8; 32]> {
        let text = self.sha256.as_bytes();
        if text.len() != 64 {
            return None;
        }
        let digit = |b: u8| match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            _ => None,
        };
        let mut digest = [0; 32];
        for (to, pair) in digest.iter_mut().zip(text.chunks(2)) {
            *to = digit(pair[0])? << 4 | digit(pair[1])?;
        }
        Some(digest)
    }
}

/// `[limits]` (format 4): ceilings the extension asks for. The host
/// applies its own maximum ([`HOST_LIMITS`]) and may lower them further.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub memory_mib: Option<u32>,
    pub call_timeout_ms: Option<u32>,
    pub concurrent_calls: Option<u32>,
    pub calls_per_minute: Option<u32>,
}

/// The most the host grants any extension, whatever it asks for.
pub const HOST_LIMITS: Limits = Limits {
    memory_mib: Some(512),
    call_timeout_ms: Some(30_000),
    concurrent_calls: Some(4),
    calls_per_minute: Some(120),
};

impl Limits {
    /// The ceilings that apply: the request, lowered to the host's maximum;
    /// the host's maximum where nothing was asked.
    pub fn effective(&self) -> Limits {
        let min = |asked: Option<u32>, host: Option<u32>| match (asked, host) {
            (Some(a), Some(h)) => Some(a.min(h)),
            (a, h) => h.or(a),
        };
        Limits {
            memory_mib: min(self.memory_mib, HOST_LIMITS.memory_mib),
            call_timeout_ms: min(self.call_timeout_ms, HOST_LIMITS.call_timeout_ms),
            concurrent_calls: min(self.concurrent_calls, HOST_LIMITS.concurrent_calls),
            calls_per_minute: min(self.calls_per_minute, HOST_LIMITS.calls_per_minute),
        }
    }
}

/// A validated manifest in the format 4 model.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    /// The format as written (older formats are upgraded in memory).
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub publisher: String,
    pub host: Host,
    /// Extensions that must be active for this one to activate.
    pub requires: Vec<Dependency>,
    /// Extensions that cannot be enabled together with this one.
    pub conflicts: Vec<String>,
    pub permissions: Vec<PermissionRequest>,
    /// Declared activation events (`onStartup` for formats 1 to 3).
    pub activation: Vec<ActivationEvent>,
    pub limits: Limits,
    pub contributes: Contributes,
    /// Code of its own (format 7).
    pub code: Option<Code>,
    /// Discovery metadata (format 5; empty for older formats).
    pub metadata: crate::metadata::Metadata,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    manifest_version: u32,
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    engine: Option<String>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    publisher: String,
    #[serde(default)]
    host: Option<Host>,
    #[serde(default)]
    requires: Vec<RawDependency>,
    #[serde(default)]
    conflicts: Vec<String>,
    #[serde(default)]
    permissions: Vec<RawPermission>,
    #[serde(default)]
    activation: Vec<String>,
    #[serde(default)]
    limits: Option<Limits>,
    #[serde(default)]
    contributes: Contributes,
    #[serde(default)]
    code: Option<Code>,
    // Format 5 discovery metadata.
    #[serde(default)]
    authors: Vec<crate::metadata::RawAuthor>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    license: Option<String>,
    #[serde(default)]
    repository: Option<String>,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    compatibility: Option<crate::metadata::RawCompatibility>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawDependency {
    Id(String),
    Ranged(RangedDependency),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RangedDependency {
    id: String,
    #[serde(default)]
    version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPermission {
    name: String,
    reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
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
    /// Declared language servers and debug adapters (format 4, PF-014).
    #[serde(default)]
    pub adapters: Vec<crate::adapters::AdapterContribution>,
    /// Named base keymaps (format 4; EM-010 brought forward).
    #[serde(default)]
    pub keymaps: Vec<KeymapContribution>,
    /// Groups that order an extension's settings (format 5, EM-004A).
    #[serde(default)]
    pub setting_groups: Vec<SettingGroup>,
    /// Icon packs (format 6, P4-035).
    #[serde(default)]
    pub icon_packs: Vec<IconPackContribution>,
    /// Colour themes of the whole window (format 6, P4-035).
    #[serde(default)]
    pub color_themes: Vec<ColorThemeContribution>,
    /// Font profiles (format 6, P4-035).
    #[serde(default)]
    pub typography: Vec<TypographyContribution>,
    /// Choices for several appearance slots at once (format 6, P4-035).
    #[serde(default)]
    pub appearance_bundles: Vec<AppearanceBundleContribution>,
    /// Tool windows (format 6, P4-035).
    #[serde(default)]
    pub views: Vec<crate::surfaces::ViewContribution>,
    /// Editor-area tabs (format 6, P4-035).
    #[serde(default)]
    pub tabs: Vec<crate::surfaces::TabContribution>,
    /// Status bar items (format 6, P4-035).
    #[serde(default)]
    pub status_items: Vec<crate::surfaces::StatusItemContribution>,
    /// Schemas for the files they name (format 6).
    #[serde(default)]
    pub schemas: Vec<crate::project_data::SchemaContribution>,
    /// Run configurations to start from (format 6).
    #[serde(default)]
    pub run_templates: Vec<crate::project_data::RunTemplateContribution>,
    /// Values that name a key of their file or another file (format 6,
    /// DS-014).
    #[serde(default)]
    pub references: Vec<crate::project_data::ReferenceContribution>,
    /// Live templates (format 6, DS-014).
    #[serde(default)]
    pub templates: Vec<crate::project_data::LiveTemplateContribution>,
    /// Services shown in the Services window (format 6, DS-002).
    #[serde(default)]
    pub services: Vec<crate::services::ServiceContribution>,
}

/// An icon pack (format 6; ADR 0065): data only. The mapping file and its
/// assets are read and checked by the core, never here.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IconPackContribution {
    pub id: String,
    pub label: String,
    /// The slots it can be chosen for (`file-icons`, `project-icons`,
    /// `workbench-icons`, `symbol-icons`).
    pub slots: Vec<String>,
    /// The mapping file, relative to the extension's folder.
    pub mapping: String,
    /// Semantic key registry version it was written for.
    #[serde(default = "first_registry")]
    pub registry: u32,
    /// Another pack that answers what this one does not map, one level:
    /// `publisher.extension/id`, or the id of a pack of this extension.
    #[serde(default)]
    pub extends: Option<String>,
    /// SPDX expression of the icons' licence, shown and not interpreted.
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub attribution: Option<String>,
}

fn first_registry() -> u32 {
    1
}

/// Longest pack label and attribution, in characters.
const MAX_PACK_LABEL: usize = 256;
const MAX_ATTRIBUTION: usize = 1024;

/// Text a person reads as the pack's: one line without control characters
/// or characters that change the direction of what follows.
pub(crate) fn plain(text: &str, max: usize) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= max
        && !text
            .chars()
            .any(|c| c.is_control() || ide_contracts::reorders_text(c))
}

impl IconPackContribution {
    /// The slots it serves, in the host's order.
    pub fn icon_slots(&self) -> Vec<Slot> {
        Slot::ICONS
            .into_iter()
            .filter(|s| self.slots.iter().any(|n| n == s.as_str()))
            .collect()
    }

    fn problem(&self) -> Option<String> {
        if !plain(&self.label, MAX_PACK_LABEL) {
            return Some(format!(
                "`label` is one line of at most {MAX_PACK_LABEL} characters"
            ));
        }
        if self.slots.is_empty()
            || self.slots.len() > Slot::ICONS.len()
            || self.icon_slots().len() != self.slots.len()
        {
            return Some(format!(
                "`slots` names each of {} at most once",
                Slot::ICONS.map(Slot::as_str).join(", ")
            ));
        }
        if !self.mapping.ends_with(".toml") || !crate::package::is_package_path(&self.mapping) {
            return Some("`mapping` is a `.toml` file in the extension's folder".into());
        }
        if self.registry == 0 {
            return Some("`registry` starts at 1".into());
        }
        if let Some(parent) = &self.extends {
            let ok = match parent.split_once('/') {
                Some((extension, id)) => valid_extension_id(extension) && valid_local_id(id),
                None => valid_local_id(parent) && *parent != self.id,
            };
            if !ok {
                return Some("`extends` names another pack, as `publisher.extension/id`".into());
            }
        }
        if let Some(license) = &self.license
            && let Err(message) = crate::metadata::check_license(license)
        {
            return Some(message);
        }
        if let Some(attribution) = &self.attribution
            && !plain(attribution, MAX_ATTRIBUTION)
        {
            return Some(format!(
                "`attribution` is one line of at most {MAX_ATTRIBUTION} characters"
            ));
        }
        None
    }
}

/// A titled group of settings (format 5).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingGroup {
    pub id: String,
    pub title: String,
    /// Lower first; ties keep declaration order.
    #[serde(default)]
    pub order: i32,
}

/// A setting shown only while another setting of the same extension has
/// one value (format 5): one equality, no expressions.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisibleWhen {
    pub setting: String,
    pub equals: SettingLiteral,
}

/// A literal compared by [`VisibleWhen`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum SettingLiteral {
    Bool(bool),
    Integer(i64),
    String(String),
}

/// Most bindings one keymap may list.
pub const MAX_KEYMAP_BINDINGS: usize = 512;

/// A named base keymap: command id to chord (`Ctrl+Alt+L`), data only.
/// Selected with the `keymap` setting (`publisher.extension/id`); it
/// replaces the default chords of the commands it lists, an empty chord
/// unbinds one, and the user's `[keybindings]` still win. Chords are
/// checked when the keymap is built: a chord or command this build does
/// not know is reported and skipped.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeymapContribution {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    pub bindings: BTreeMap<String, String>,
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

/// What a colour theme is made for. The built-in theme of the same kind
/// answers for every colour it leaves out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColorThemeKind {
    Dark,
    Light,
    HighContrastDark,
    HighContrastLight,
}

/// A colour theme of the editor and the window (format 6; ADR 0065).
/// `workbench` names roles of `ide_contracts::colour_roles`, never a
/// surface; the core reports the names it does not know, and the
/// workbench replaces colours that cannot be read on one another.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorThemeContribution {
    pub id: String,
    pub label: String,
    pub kind: ColorThemeKind,
    #[serde(default)]
    pub editor: BTreeMap<String, String>,
    #[serde(default)]
    pub syntax: BTreeMap<String, String>,
    #[serde(default)]
    pub workbench: BTreeMap<String, String>,
}

impl ColorThemeContribution {
    fn problem(&self) -> Option<String> {
        if !plain(&self.label, MAX_PACK_LABEL) {
            return Some(format!(
                "`label` is one line of at most {MAX_PACK_LABEL} characters"
            ));
        }
        let colours = || {
            self.editor
                .iter()
                .chain(&self.syntax)
                .chain(&self.workbench)
        };
        if colours().count() > 4 * MAX_CONTRIBUTIONS_PER_KIND {
            return Some("too many colours".into());
        }
        colours()
            .find(|(_, value)| !valid_color(value))
            .map(|(key, value)| format!("`{key}` = `{value}` is not #rrggbb or #rrggbbaa"))
    }
}

/// Text sizes of the interface that its rows and controls have room for.
pub const INTERFACE_SIZES: std::ops::RangeInclusive<f64> = 11.0..=18.0;
/// Text sizes of the editor.
pub const EDITOR_SIZES: std::ops::RangeInclusive<f64> = 6.0..=72.0;
/// Line heights of the editor, as multiples of the text size.
pub const LINE_HEIGHTS: std::ops::RangeInclusive<f64> = 1.0..=2.5;
/// Longest name of a font family.
pub const MAX_FONT_FAMILY: usize = 64;

/// Whether `name` can be the name of one font family: it goes into a
/// comma-separated list, so it has no separators and no quotes.
pub fn is_font_family(name: &str) -> bool {
    plain(name, MAX_FONT_FAMILY)
        && name.trim() == name
        && !name.chars().any(|c| ",;:\"'`\\/{}()<>".contains(c))
}

/// Fonts of the window and the editor (format 6; ADR 0065). It names
/// families, never files: a family that is not installed is not used.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypographyContribution {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub interface: InterfaceFont,
    #[serde(default)]
    pub editor: EditorFont,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct InterfaceFont {
    pub family: Option<String>,
    pub size: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct EditorFont {
    pub family: Option<String>,
    pub size: Option<f64>,
    /// A multiple of the size.
    pub line_height: Option<f64>,
    pub ligatures: Option<bool>,
}

impl TypographyContribution {
    fn problem(&self) -> Option<String> {
        if !plain(&self.label, MAX_PACK_LABEL) {
            return Some(format!(
                "`label` is one line of at most {MAX_PACK_LABEL} characters"
            ));
        }
        for family in self.interface.family.iter().chain(&self.editor.family) {
            if !is_font_family(family) {
                return Some(format!(
                    "`family` names one font family in at most {MAX_FONT_FAMILY} characters"
                ));
            }
        }
        [
            ("interface.size", self.interface.size, INTERFACE_SIZES),
            ("editor.size", self.editor.size, EDITOR_SIZES),
            ("editor.line_height", self.editor.line_height, LINE_HEIGHTS),
        ]
        .into_iter()
        .find(|(_, value, range)| value.is_some_and(|v| !range.contains(&v)))
        .map(|(name, _, range)| format!("`{name}` is from {} to {}", range.start(), range.end()))
    }
}

/// A choice for several appearance slots at once (format 6; ADR 0065).
/// Each names a contribution as `publisher.extension/id`, or by its id
/// alone in the same extension.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct AppearanceBundleContribution {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub file_icons: Option<String>,
    #[serde(default)]
    pub project_icons: Option<String>,
    #[serde(default)]
    pub workbench_icons: Option<String>,
    #[serde(default)]
    pub symbol_icons: Option<String>,
    #[serde(default)]
    pub color_theme: Option<String>,
    #[serde(default)]
    pub typography: Option<String>,
}

impl AppearanceBundleContribution {
    /// What it names, by the slot's name.
    pub fn choices(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("file-icons", &self.file_icons),
            ("project-icons", &self.project_icons),
            ("workbench-icons", &self.workbench_icons),
            ("symbol-icons", &self.symbol_icons),
            ("color-theme", &self.color_theme),
            ("typography", &self.typography),
        ]
        .into_iter()
        .filter_map(|(slot, id)| Some((slot, id.as_deref()?)))
    }

    fn problem(&self) -> Option<String> {
        if !plain(&self.label, MAX_PACK_LABEL) {
            return Some(format!(
                "`label` is one line of at most {MAX_PACK_LABEL} characters"
            ));
        }
        if self.choices().next().is_none() {
            return Some("it names nothing to choose".into());
        }
        self.choices()
            .find(|(_, id)| {
                id.is_empty()
                    || id.len() > MAX_PACK_LABEL
                    || !id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c))
            })
            .map(|(slot, _)| format!("`{slot}` is not an id such as `publisher.extension/id`"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageContribution {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    /// Whole names, or `Name.*` for a name with anything after it. A whole
    /// name of any language comes first.
    #[serde(default)]
    pub file_names: Vec<String>,
    /// Name of a built-in grammar to reuse (e.g. `javascript`), if any.
    #[serde(default)]
    pub grammar: Option<String>,
    /// Provider contract version the providers were chosen for (format 2).
    #[serde(default)]
    pub provider_contract: Option<u32>,
    /// Trusted providers by role (format 2). Values are qualified ids such
    /// as `sorite.rust/project`; they name code compiled into the IDE.
    #[serde(default)]
    pub providers: ProviderRefs,
    /// File-type icon (format 4): `icon = { badge = "RS", tone = "orange" }`.
    #[serde(default)]
    pub icon: Option<IconContribution>,
    /// Classification rules (format 4, NF-R13): which files have which
    /// roles (`classify = [{ name = "Cargo.toml", role = "build-manifest" }]`).
    #[serde(default)]
    pub classify: Vec<ClassifyContribution>,
    /// Comment tokens (P4-023): `comments = { line = "//", block =
    /// ["/*", "*/"] }`, for comment toggling.
    #[serde(default)]
    pub comments: Option<CommentContribution>,
}

/// A language's comment tokens as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommentContribution {
    #[serde(default)]
    pub line: Option<String>,
    #[serde(default)]
    pub block: Option<[String; 2]>,
}

/// A line token and a block pair, as [`LanguageContribution::comment_tokens`]
/// gives them.
pub type CommentTokens = (Option<String>, Option<(String, String)>);

/// Longest comment token accepted.
pub const MAX_COMMENT_TOKEN: usize = 16;

impl CommentContribution {
    /// Why the tokens are unusable, if they are: empty, too long, or with
    /// whitespace or line breaks.
    pub fn problem(&self) -> Option<String> {
        let tokens = self.line.iter().chain(self.block.iter().flatten());
        for token in tokens {
            if token.is_empty()
                || token.len() > MAX_COMMENT_TOKEN
                || token.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Some(format!(
                    "comment token {token:?} must be 1 to {MAX_COMMENT_TOKEN} bytes without spaces"
                ));
            }
        }
        (self.line.is_none() && self.block.is_none())
            .then(|| "comments names neither a line nor a block token".to_owned())
    }
}

/// One classification rule as written: exactly one of `name`, `suffix`
/// and `folder`, and a file role (the last part of a `role.*` key).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassifyContribution {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub suffix: Option<String>,
    #[serde(default)]
    pub folder: Option<String>,
    pub role: String,
}

impl ClassifyContribution {
    /// The rule; `Ok(None)` for a role of a newer key registry.
    pub fn rule(&self) -> Result<Option<ide_contracts::appearance::ClassifyRule>, String> {
        ide_contracts::appearance::ClassifyRule::new(
            self.name.as_deref(),
            self.suffix.as_deref(),
            self.folder.as_deref(),
            &self.role,
        )
    }
}

/// A language's file-type icon as written: a badge of 1 to 3 visible
/// characters and a tone (`green`, `blue`, `yellow`, `orange`, `purple`,
/// `red`, `teal` or `muted`), which the theme turns into a colour.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IconContribution {
    pub badge: String,
    pub tone: String,
}

impl LanguageContribution {
    /// The icon, when it is valid (validation reports it otherwise).
    pub fn icon(&self) -> Option<ide_contracts::LanguageIcon> {
        let icon = self.icon.as_ref()?;
        ide_contracts::LanguageIcon::new(&icon.badge, ide_contracts::IconTone::parse(&icon.tone)?)
            .ok()
    }

    /// The language's comment tokens, when declared and valid
    /// (validation reports invalid ones).
    pub fn comment_tokens(&self) -> Option<CommentTokens> {
        let c = self.comments.as_ref().filter(|c| c.problem().is_none())?;
        Some((c.line.clone(), c.block.clone().map(|[a, b]| (a, b))))
    }

    /// The valid classification rules (validation reports the rest), at
    /// most [`ide_contracts::appearance::MAX_CLASSIFY_RULES`].
    pub fn classify_rules(&self) -> Vec<ide_contracts::appearance::ClassifyRule> {
        self.classify
            .iter()
            .take(ide_contracts::appearance::MAX_CLASSIFY_RULES)
            .filter_map(|c| c.rule().ok().flatten())
            .collect()
    }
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
    pub tests: Option<String>,
    pub dependencies: Option<String>,
    pub profiling: Option<String>,
    pub analysis: Option<String>,
    pub literals: Option<String>,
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
            ("tests", &self.tests),
            ("dependencies", &self.dependencies),
            ("profiling", &self.profiling),
            ("analysis", &self.analysis),
            ("literals", &self.literals),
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
    /// Where the setting may be set (format 4); default: user settings.
    #[serde(default)]
    pub scope: Option<SettingScope>,
    /// Every scope the setting may be set in (format 5), instead of
    /// `scope`: `["workspace", "language"]` also offers the workspace's
    /// value per language. User settings are always offered.
    #[serde(default)]
    pub scopes: Vec<SettingScope>,
    /// A [`SettingGroup`] id (format 5).
    #[serde(default)]
    pub group: Option<String>,
    /// Lower first within its group; ties keep declaration order (format 5).
    #[serde(default)]
    pub order: Option<i32>,
    /// Shown only while another setting has a value (format 5).
    #[serde(default)]
    pub visible_when: Option<VisibleWhen>,
}

impl SettingContribution {
    /// The widest single scope declared (the format 4 view).
    pub fn scope(&self) -> SettingScope {
        self.scope
            .or_else(|| self.scopes.iter().copied().max())
            .unwrap_or_default()
    }

    /// Whether values may be stored in `scope`.
    pub fn allows(&self, scope: SettingScope) -> bool {
        scope == SettingScope::User || self.scope == Some(scope) || self.scopes.contains(&scope)
    }

    /// The appearance role (or role prefix) a colour setting edits.
    pub fn role(&self) -> Option<&str> {
        match &self.value {
            SettingValue::Colour { role, .. } | SettingValue::ColourSequence { role, .. } => {
                role.as_deref()
            }
            _ => None,
        }
    }

    /// Whether the setting uses anything introduced by format 5.
    fn uses_format5(&self) -> bool {
        !self.scopes.is_empty()
            || self.group.is_some()
            || self.order.is_some()
            || self.visible_when.is_some()
            || match &self.value {
                SettingValue::Integer { step, slider, .. } => step.is_some() || *slider,
                SettingValue::List { reorderable, .. } => *reorderable,
                SettingValue::Colour { .. } | SettingValue::ColourSequence { .. } => true,
                _ => false,
            }
    }
}

/// Where a setting may be set (format 4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingScope {
    /// Only in the user's settings.
    #[default]
    User,
    /// In user settings, overridable per workspace.
    Workspace,
    /// In user settings, overridable per language.
    Language,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SettingValue {
    Bool {
        default: bool,
    },
    Integer {
        default: i64,
        min: i64,
        max: i64,
        /// Increment for the control (format 5).
        #[serde(default)]
        step: Option<i64>,
        /// Draw as a slider (format 5).
        #[serde(default)]
        slider: bool,
    },
    String {
        default: String,
        max_length: usize,
    },
    /// One of a fixed list (format 4).
    Enum {
        default: String,
        values: Vec<String>,
        /// Labels shown for `values`, in the same order; default: the values.
        #[serde(default)]
        labels: Vec<String>,
    },
    /// A list of strings (format 4).
    List {
        #[serde(default)]
        default: Vec<String>,
        max_items: usize,
        max_length: usize,
        /// The person may reorder items (format 5).
        #[serde(default)]
        reorderable: bool,
    },
    /// `#rrggbb` or `#rrggbbaa` (format 5). With `role`, the value is the
    /// user's ADR 0065 override of that role and the default the theme's.
    Colour {
        #[serde(default)]
        default: Option<String>,
        #[serde(default)]
        role: Option<String>,
    },
    /// 2 to 12 colours in order (format 5). With `role` (a role sequence
    /// prefix), one colour per role of the sequence.
    ColourSequence {
        #[serde(default)]
        default: Vec<String>,
        #[serde(default)]
        role: Option<String>,
    },
}

/// Most values an enumeration or list setting may have.
pub const MAX_SETTING_ITEMS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecorationStyle {
    Info,
    Warning,
    Error,
    Highlight,
}

/// How a word left for later in a comment is marked (P4E-035).
impl From<ide_contracts::decorations::Urgency> for DecorationStyle {
    fn from(urgency: ide_contracts::decorations::Urgency) -> Self {
        use ide_contracts::decorations::Urgency;
        match urgency {
            Urgency::High => DecorationStyle::Error,
            Urgency::Normal => DecorationStyle::Warning,
            Urgency::Low => DecorationStyle::Info,
        }
    }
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
    /// Commands of this extension with the same group stand together in a
    /// context menu, after the built-in groups (format 6).
    #[serde(default)]
    pub menu_group: Option<String>,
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
    /// An entry of the recent projects list (Phase 3 035).
    RecentProjectContext,
    /// Subject menus (ADR 0080 decision 4): the menu of a symbol, a
    /// problem, a test, a changed file, a stack frame or a reference. The
    /// command runs on a subject the core resolved; only built-in commands
    /// are listed there until manifests can say which subject a command
    /// takes (P4-035).
    SymbolContext,
    DiagnosticContext,
    TestContext,
    ChangeContext,
    StackFrameContext,
    ReferenceContext,
}

impl MenuLocation {
    /// A subject menu ([`MenuLocation::SymbolContext`] and the rest).
    pub fn is_subject_menu(self) -> bool {
        matches!(
            self,
            Self::SymbolContext
                | Self::DiagnosticContext
                | Self::TestContext
                | Self::ChangeContext
                | Self::StackFrameContext
                | Self::ReferenceContext
        )
    }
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
    /// The same, as a comment of the document's language (format 7). In a
    /// language without comments the text stands alone.
    InsertComment(String),
    /// Switch the editor theme to a theme id (qualified or from the same extension).
    SetEditorTheme(String),
    /// Show a view of the same extension (format 6).
    OpenView(String),
    /// Open a tab of the same extension, or show it where it is open
    /// (format 6).
    OpenTab(String),
    /// Call the extension's own code by this name (format 7). What it
    /// answers is shown as its own words.
    Call(String),
}

pub(crate) fn valid_local_id(id: &str) -> bool {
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

/// One problem found in a manifest, with the key path it belongs to
/// (`contributes.commands.2.icon`; empty for the whole file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub path: String,
    pub error: ManifestError,
    /// Accepted, but should be fixed (an old id, for example).
    pub warning: bool,
    /// Byte range, when the parser reported one.
    pub span: Option<std::ops::Range<usize>>,
}

#[derive(Default)]
pub(crate) struct Problems(Vec<Problem>);

impl Problems {
    pub(crate) fn error(&mut self, path: impl Into<String>, error: ManifestError) {
        self.0.push(Problem {
            path: path.into(),
            error,
            warning: false,
            span: None,
        });
    }

    pub(crate) fn warn(&mut self, path: impl Into<String>, error: ManifestError) {
        self.0.push(Problem {
            path: path.into(),
            error,
            warning: true,
            span: None,
        });
    }

    fn has_errors(&self) -> bool {
        self.0.iter().any(|p| !p.warning)
    }
}

fn depth(value: &toml::Value) -> usize {
    match value {
        toml::Value::Array(items) => 1 + items.iter().map(depth).max().unwrap_or(0),
        toml::Value::Table(table) => 1 + table.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// A manifest, unless it is refused, and everything found in it.
pub type Checked = (Option<Manifest>, Vec<Problem>);

/// Parse and validate, returning every problem found. The manifest is
/// returned when there are no errors (warnings allowed).
pub fn check(source: &str) -> Checked {
    let mut problems = Problems::default();
    if source.len() > MAX_MANIFEST_BYTES {
        problems.error("", ManifestError::TooLarge);
        return (None, problems.0);
    }
    let syntax = |err: toml::de::Error| Problem {
        path: String::new(),
        error: ManifestError::Syntax(err.message().trim().to_owned()),
        warning: false,
        span: err.span(),
    };
    let value = match toml::from_str::<toml::Value>(source) {
        Err(err) => return (None, vec![syntax(err)]),
        Ok(value) if depth(&value) > MAX_NESTING => {
            problems.error("", ManifestError::TooDeep);
            return (None, problems.0);
        }
        // A newer format may have another shape: name the format, not the
        // first key this build cannot read.
        Ok(value) => {
            if let Some(format) = value.get("manifest_version").and_then(|v| v.as_integer())
                && !(i64::from(MIN_MANIFEST_FORMAT)..=i64::from(MANIFEST_FORMAT)).contains(&format)
            {
                problems.error(
                    "manifest_version",
                    ManifestError::UnsupportedFormat(u32::try_from(format).unwrap_or(0)),
                );
                return (None, problems.0);
            }
            value
        }
    };
    // From the value just read: the text is read a second time only to say
    // where a mistake is, which a value does not know.
    let raw = match value.try_into::<RawManifest>() {
        Ok(raw) => raw,
        Err(_) => match toml::from_str(source) {
            Ok(raw) => raw,
            Err(err) => return (None, vec![syntax(err)]),
        },
    };
    let manifest = raw.upgrade(&mut problems);
    match manifest {
        Some(manifest) => {
            manifest.validate(&mut problems);
            if problems.has_errors() {
                (None, problems.0)
            } else {
                (Some(manifest), problems.0)
            }
        }
        None => (None, problems.0),
    }
}

impl RawManifest {
    /// Check format gates and build the format 4 model.
    fn upgrade(self, p: &mut Problems) -> Option<Manifest> {
        let format = self.manifest_version;
        if !(MIN_MANIFEST_FORMAT..=MANIFEST_FORMAT).contains(&format) {
            p.error("manifest_version", ManifestError::UnsupportedFormat(format));
            return None;
        }
        let id = self.id.clone();
        for (field, text) in [
            ("name", &self.name),
            ("description", &self.description),
            ("publisher", &self.publisher),
        ] {
            if text.len() > MAX_TEXT {
                p.error(field, ManifestError::TooLong(field));
            }
        }

        // Format gates.
        if format < 2 {
            if !self.requires.is_empty() {
                p.error("requires", ManifestError::NeedsFormat2("requires"));
            }
            if !self.contributes.settings.is_empty() {
                p.error(
                    "contributes.settings",
                    ManifestError::NeedsFormat2("contributes.settings"),
                );
            }
            for (i, language) in self.contributes.languages.iter().enumerate() {
                if !language.providers.is_empty() {
                    p.error(
                        format!("contributes.languages.{i}.providers"),
                        ManifestError::NeedsFormat2("languages.providers"),
                    );
                }
                if language.provider_contract.is_some() {
                    p.error(
                        format!("contributes.languages.{i}.provider_contract"),
                        ManifestError::NeedsFormat2("languages.provider_contract"),
                    );
                }
            }
        }
        if format < 3 {
            if !self.contributes.capabilities.is_empty() {
                p.error(
                    "contributes.capabilities",
                    ManifestError::NeedsFormat3("contributes.capabilities"),
                );
            }
            for (i, command) in self.contributes.commands.iter().enumerate() {
                if !command.description.is_empty()
                    || !command.category.is_empty()
                    || command.icon.is_some()
                    || command.key.is_some()
                    || !command.when.is_empty()
                    || !command.menus.is_empty()
                {
                    p.error(
                        format!("contributes.commands.{i}"),
                        ManifestError::NeedsFormat3("command metadata"),
                    );
                }
            }
        }
        if format < 4 {
            let gates: [(&'static str, bool); 6] = [
                ("host", self.host.is_some()),
                ("conflicts", !self.conflicts.is_empty()),
                ("permissions", !self.permissions.is_empty()),
                ("activation", !self.activation.is_empty()),
                ("limits", self.limits.is_some()),
                (
                    "requires",
                    self.requires
                        .iter()
                        .any(|d| matches!(d, RawDependency::Ranged(_))),
                ),
            ];
            for (field, used) in gates {
                if used {
                    p.error(field, ManifestError::NeedsFormat4(field));
                }
            }
            if !self.contributes.adapters.is_empty() {
                p.error(
                    "contributes.adapters",
                    ManifestError::NeedsFormat4("contributes.adapters"),
                );
            }
            if !self.contributes.keymaps.is_empty() {
                p.error(
                    "contributes.keymaps",
                    ManifestError::NeedsFormat4("contributes.keymaps"),
                );
            }
            for (i, language) in self.contributes.languages.iter().enumerate() {
                if language.icon.is_some() {
                    p.error(
                        format!("contributes.languages.{i}.icon"),
                        ManifestError::NeedsFormat4("languages.icon"),
                    );
                }
                if !language.classify.is_empty() {
                    p.error(
                        format!("contributes.languages.{i}.classify"),
                        ManifestError::NeedsFormat4("languages.classify"),
                    );
                }
            }
            for (i, setting) in self.contributes.settings.iter().enumerate() {
                if setting.scope.is_some()
                    || matches!(
                        setting.value,
                        SettingValue::Enum { .. } | SettingValue::List { .. }
                    )
                {
                    p.error(
                        format!("contributes.settings.{i}"),
                        ManifestError::NeedsFormat4("setting scope, enum and list"),
                    );
                }
            }
        }

        let metadata = crate::metadata::RawMetadata {
            authors: self.authors,
            categories: self.categories,
            tags: self.tags,
            license: self.license,
            repository: self.repository,
            homepage: self.homepage,
            compatibility: self.compatibility,
        };
        if format < 5 {
            for field in metadata.used() {
                p.error(field, ManifestError::NeedsFormat5(field));
            }
            if !self.contributes.setting_groups.is_empty() {
                p.error(
                    "contributes.setting_groups",
                    ManifestError::NeedsFormat5("contributes.setting_groups"),
                );
            }
            for (i, setting) in self.contributes.settings.iter().enumerate() {
                if setting.uses_format5() {
                    p.error(
                        format!("contributes.settings.{i}"),
                        ManifestError::NeedsFormat5(
                            "setting scopes, group, order, visible_when, step, slider, reorderable and colours",
                        ),
                    );
                }
            }
        }
        if format < 6 {
            let c = &self.contributes;
            let gates: [(&'static str, bool); 12] = [
                ("contributes.icon_packs", !c.icon_packs.is_empty()),
                ("contributes.color_themes", !c.color_themes.is_empty()),
                ("contributes.typography", !c.typography.is_empty()),
                (
                    "contributes.appearance_bundles",
                    !c.appearance_bundles.is_empty(),
                ),
                ("contributes.views", !c.views.is_empty()),
                ("contributes.tabs", !c.tabs.is_empty()),
                ("contributes.status_items", !c.status_items.is_empty()),
                ("contributes.schemas", !c.schemas.is_empty()),
                ("contributes.run_templates", !c.run_templates.is_empty()),
                ("contributes.references", !c.references.is_empty()),
                ("contributes.templates", !c.templates.is_empty()),
                ("contributes.services", !c.services.is_empty()),
            ];
            for (field, used) in gates {
                if used {
                    p.error(field, ManifestError::NeedsFormat6(field));
                }
            }
            for (i, command) in c.commands.iter().enumerate() {
                if command.menu_group.is_some()
                    || matches!(
                        command.action,
                        CommandAction::OpenView(_) | CommandAction::OpenTab(_)
                    )
                {
                    p.error(
                        format!("contributes.commands.{i}"),
                        ManifestError::NeedsFormat6("menu_group, open_view and open_tab"),
                    );
                }
            }
        }
        if format < 7 {
            if self.code.is_some() {
                p.error("code", ManifestError::NeedsFormat7("code"));
            }
            for (i, command) in self.contributes.commands.iter().enumerate() {
                let action = match command.action {
                    CommandAction::Call(_) => "call",
                    CommandAction::InsertComment(_) => "insert_comment",
                    _ => continue,
                };
                p.error(
                    format!("contributes.commands.{i}"),
                    ManifestError::NeedsFormat7(action),
                );
            }
        }
        let metadata = metadata.validate(p);

        let host = match (format, self.host, self.engine) {
            (4.., Some(host), None) => host,
            (4.., _, Some(_)) => {
                p.error(
                    "engine",
                    ManifestError::Replaced("`engine` is `host.api` from manifest format 4"),
                );
                return None;
            }
            (4.., None, None) => {
                p.error("host", ManifestError::Missing("[host] with `api`"));
                return None;
            }
            (_, _, Some(engine)) => Host {
                api: engine,
                runs_on: RunsOn::Ui,
            },
            (_, _, None) => {
                p.error("engine", ManifestError::Missing("engine"));
                return None;
            }
        };

        let requires = self
            .requires
            .into_iter()
            .map(|d| {
                let (id, version) = match d {
                    RawDependency::Id(id) => (id, None),
                    RawDependency::Ranged(r) => (r.id, r.version),
                };
                Dependency { id, version }
            })
            .collect();
        let conflicts = self.conflicts.clone();
        let mut permissions = Vec::new();
        if self.permissions.len() > MAX_PERMISSIONS {
            p.error(
                "permissions",
                ManifestError::InvalidPermission(format!("more than {MAX_PERMISSIONS}")),
            );
        }
        for (i, raw) in self.permissions.iter().take(MAX_PERMISSIONS).enumerate() {
            match Permission::parse(&raw.name) {
                Ok(permission) => permissions.push(PermissionRequest {
                    permission,
                    reason: raw.reason.trim().to_owned(),
                }),
                Err(message) => p.error(
                    format!("permissions.{i}.name"),
                    ManifestError::InvalidPermission(message),
                ),
            }
        }
        let mut activation = Vec::new();
        if self.activation.len() > MAX_ACTIVATION_EVENTS {
            p.error(
                "activation",
                ManifestError::InvalidActivation(format!("more than {MAX_ACTIVATION_EVENTS}")),
            );
        }
        for (i, text) in self
            .activation
            .iter()
            .take(MAX_ACTIVATION_EVENTS)
            .enumerate()
        {
            match ActivationEvent::parse(text, &id) {
                Ok(event) => activation.push(event),
                Err(message) => p.error(
                    format!("activation.{i}"),
                    ManifestError::InvalidActivation(message),
                ),
            }
        }
        if format < 4 {
            activation.push(ActivationEvent::Startup);
        }

        let contributes = self.contributes;

        Some(Manifest {
            manifest_version: format,
            id,
            name: self.name,
            version: self.version,
            description: self.description,
            publisher: self.publisher,
            host,
            requires,
            conflicts,
            permissions,
            activation,
            limits: self.limits.unwrap_or_default(),
            contributes,
            code: self.code,
            metadata,
        })
    }
}

impl Manifest {
    /// Parse and validate a manifest; the first error if it is invalid.
    pub fn parse(source: &str) -> Result<Self, ManifestError> {
        match check(source) {
            (Some(manifest), _) => Ok(manifest),
            (None, problems) => Err(problems
                .into_iter()
                .find(|p| !p.warning)
                .map(|p| p.error)
                .unwrap_or_else(|| ManifestError::Syntax("invalid".into()))),
        }
    }

    pub fn parsed_version(&self) -> Version {
        Version::parse(&self.version).expect("validated")
    }

    /// Whether this extension can run on this build's extension API.
    pub fn is_compatible(&self) -> Result<(), String> {
        let requirement = VersionReq::parse(&self.host.api).map_err(|e| e.to_string())?;
        if requirement.matches(&EXTENSION_API_VERSION) {
            self.metadata.platform_supported()
        } else {
            Err(format!(
                "requires extension API {}, this build provides {EXTENSION_API_VERSION}",
                self.host.api
            ))
        }
    }

    /// Declared events plus the implicit ones: each contributed language
    /// (`onLanguage`) and command (`onCommand`).
    pub fn activation_events(&self) -> BTreeSet<ActivationEvent> {
        let mut events: BTreeSet<ActivationEvent> = self.activation.iter().cloned().collect();
        for language in &self.contributes.languages {
            events.insert(ActivationEvent::Language(language.id.clone()));
        }
        for command in &self.contributes.commands {
            events.insert(ActivationEvent::Command(command.id.clone()));
        }
        // A surface wakes its extension when it is asked for data.
        let c = &self.contributes;
        for id in (c.views.iter().map(|v| &v.id))
            .chain(c.tabs.iter().map(|t| &t.id))
            .chain(c.status_items.iter().map(|s| &s.id))
        {
            events.insert(ActivationEvent::View(format!("{}/{id}", self.id)));
        }
        events
    }

    /// Registers anything only while active (adapters, decorations,
    /// capabilities other than language roles). A language extension
    /// without any is fully served by its detection data (EM-007).
    pub fn has_behaviour(&self) -> bool {
        !self.contributes.adapters.is_empty()
            || !self.contributes.decorations.is_empty()
            || !self.declared_capability_bindings().is_empty()
    }

    /// Activates as soon as it is registered.
    pub fn activates_at_startup(&self) -> bool {
        self.activation.contains(&ActivationEvent::Startup)
    }

    /// The permission names, sorted (what consent covers).
    pub fn permission_names(&self) -> BTreeSet<String> {
        self.permissions
            .iter()
            .map(|r| r.permission.name())
            .collect()
    }

    fn validate(&self, p: &mut Problems) {
        if !valid_extension_id(&self.id) {
            p.error("id", ManifestError::InvalidId(self.id.clone()));
        }
        if self.requires.len() > MAX_REQUIRES {
            p.error("requires", ManifestError::TooManyContributions("requires"));
        }
        if self.conflicts.len() > MAX_CONFLICTS {
            p.error(
                "conflicts",
                ManifestError::TooManyContributions("conflicts"),
            );
        }
        for (i, dependency) in self.requires.iter().enumerate() {
            let path = format!("requires.{i}");
            if !valid_extension_id(&dependency.id) {
                p.error(
                    &path,
                    ManifestError::InvalidDependency(
                        dependency.id.clone(),
                        "not a valid extension id".into(),
                    ),
                );
            }
            if dependency.id == self.id {
                p.error(
                    &path,
                    ManifestError::InvalidDependency(
                        dependency.id.clone(),
                        "an extension cannot require itself".into(),
                    ),
                );
            }
            if let Some(range) = &dependency.version
                && let Err(err) = VersionReq::parse(range)
            {
                p.error(
                    format!("{path}.version"),
                    ManifestError::InvalidDependency(dependency.id.clone(), err.to_string()),
                );
            }
        }
        if let Some(twice) = duplicate(self.requires.iter().map(|d| d.id.as_str())) {
            p.error(
                "requires",
                ManifestError::InvalidDependency(twice.into(), "listed twice".into()),
            );
        }
        for (i, other) in self.conflicts.iter().enumerate() {
            if !valid_extension_id(other) || *other == self.id {
                p.error(
                    format!("conflicts.{i}"),
                    ManifestError::InvalidDependency(
                        other.clone(),
                        "not another extension's id".into(),
                    ),
                );
            }
            if self.requires.iter().any(|d| d.id == *other) {
                p.error(
                    format!("conflicts.{i}"),
                    ManifestError::InvalidDependency(
                        other.clone(),
                        "both required and in conflict".into(),
                    ),
                );
            }
        }
        if let Err(err) = Version::parse(&self.version) {
            p.error(
                "version",
                ManifestError::InvalidVersion(self.version.clone(), err.to_string()),
            );
        }
        if let Err(err) = VersionReq::parse(&self.host.api) {
            let path = if self.manifest_version < 4 {
                "engine"
            } else {
                "host.api"
            };
            p.error(
                path,
                ManifestError::InvalidEngine(self.host.api.clone(), err.to_string()),
            );
        }
        let mut seen = BTreeSet::new();
        for (i, request) in self.permissions.iter().enumerate() {
            if !seen.insert(&request.permission) {
                p.error(
                    format!("permissions.{i}.name"),
                    ManifestError::InvalidPermission(format!(
                        "`{}` is listed twice",
                        request.permission
                    )),
                );
            }
            if request.reason.is_empty() || request.reason.len() > MAX_PERMISSION_REASON {
                p.error(
                    format!("permissions.{i}.reason"),
                    ManifestError::InvalidPermission(format!(
                        "`{}` needs a reason of 1 to {MAX_PERMISSION_REASON} bytes, shown to the user",
                        request.permission
                    )),
                );
            }
            if request.permission == Permission::UiCustomView {
                p.error(
                    format!("permissions.{i}.name"),
                    ManifestError::InvalidPermission(
                        "`ui.customView` is reserved until isolated views exist".into(),
                    ),
                );
            }
        }
        if let Some(twice) = duplicate_of(&self.activation) {
            p.error(
                "activation",
                ManifestError::InvalidActivation(format!("`{}` is listed twice", twice.name())),
            );
        }
        for event in &self.activation {
            if let ActivationEvent::Command(id) = event
                && !self.contributes.commands.iter().any(|c| c.id == *id)
            {
                p.error(
                    "activation",
                    ManifestError::InvalidActivation(format!(
                        "`{}`: the extension contributes no command `{id}`",
                        event.name()
                    )),
                );
            }
        }
        for (field, value) in [
            ("memory_mib", self.limits.memory_mib),
            ("call_timeout_ms", self.limits.call_timeout_ms),
            ("concurrent_calls", self.limits.concurrent_calls),
            ("calls_per_minute", self.limits.calls_per_minute),
        ] {
            if value == Some(0) {
                p.error(
                    format!("limits.{field}"),
                    ManifestError::InvalidLimit(format!("`{field}` must be at least 1")),
                );
            }
        }

        let c = &self.contributes;
        check_ids(p, "theme", "themes", c.themes.iter().map(|t| t.id.as_str()));
        check_ids(
            p,
            "language",
            "languages",
            c.languages.iter().map(|l| l.id.as_str()),
        );
        check_ids(
            p,
            "decoration",
            "decorations",
            c.decorations.iter().map(|d| d.id.as_str()),
        );
        check_ids(
            p,
            "command",
            "commands",
            c.commands.iter().map(|d| d.id.as_str()),
        );
        check_ids(p, "view", "views", c.views.iter().map(|v| v.id.as_str()));
        check_ids(p, "tab", "tabs", c.tabs.iter().map(|t| t.id.as_str()));
        check_ids(
            p,
            "status item",
            "status_items",
            c.status_items.iter().map(|s| s.id.as_str()),
        );
        check_ids(
            p,
            "schema",
            "schemas",
            c.schemas.iter().map(|s| s.id.as_str()),
        );
        check_ids(
            p,
            "run template",
            "run_templates",
            c.run_templates.iter().map(|t| t.id.as_str()),
        );
        check_ids(
            p,
            "reference",
            "references",
            c.references.iter().map(|r| r.id.as_str()),
        );
        check_ids(
            p,
            "template",
            "templates",
            c.templates.iter().map(|t| t.id.as_str()),
        );
        check_ids(
            p,
            "service",
            "services",
            c.services.iter().map(|s| s.id.as_str()),
        );
        for (path, id, message) in crate::services::problems(self) {
            p.error(path, invalid("service", &id, message));
        }
        for (path, kind, id, message) in crate::surfaces::problems(self)
            .into_iter()
            .chain(crate::project_data::problems(self))
        {
            p.error(path, invalid(kind, &id, message));
        }
        check_ids(
            p,
            "setting",
            "settings",
            c.settings.iter().map(|d| d.id.as_str()),
        );
        check_ids(
            p,
            "adapter",
            "adapters",
            c.adapters.iter().map(|d| d.id.as_str()),
        );
        for (path, id, message) in crate::adapters::problems(self) {
            p.error(path, invalid("adapter", &id, message));
        }
        check_ids(
            p,
            "keymap",
            "keymaps",
            c.keymaps.iter().map(|d| d.id.as_str()),
        );
        for (i, keymap) in c.keymaps.iter().enumerate() {
            let path = format!("contributes.keymaps.{i}");
            if keymap.label.len() > MAX_TEXT || keymap.description.len() > MAX_TEXT {
                p.error(path.clone(), ManifestError::TooLong("label"));
            }
            if keymap.bindings.len() > MAX_KEYMAP_BINDINGS {
                p.error(
                    path.clone(),
                    invalid(
                        "keymap",
                        &keymap.id,
                        format!("more than {MAX_KEYMAP_BINDINGS} bindings"),
                    ),
                );
            }
            for (command, chord) in &keymap.bindings {
                let command_ok = !command.is_empty()
                    && command.len() <= 128
                    && command
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c));
                let chord_ok = chord.len() <= 64
                    && chord.chars().all(|c| c.is_ascii_alphanumeric() || c == '+');
                if !command_ok || !chord_ok {
                    p.error(
                        path.clone(),
                        invalid(
                            "keymap",
                            &keymap.id,
                            format!(
                                "`{}` = `{}` is not a command id and a chord such as `Ctrl+Alt+L`",
                                command.chars().take(64).collect::<String>(),
                                chord.chars().take(64).collect::<String>()
                            ),
                        ),
                    );
                }
            }
        }

        check_ids(
            p,
            "icon pack",
            "icon_packs",
            c.icon_packs.iter().map(|d| d.id.as_str()),
        );
        for (i, pack) in c.icon_packs.iter().enumerate() {
            if let Some(message) = pack.problem() {
                p.error(
                    format!("contributes.icon_packs.{i}"),
                    invalid("icon pack", &pack.id, message),
                );
            }
        }

        // Both kinds of theme are chosen by one setting: one set of ids.
        check_ids(
            p,
            "colour theme",
            "color_themes",
            c.color_themes.iter().map(|t| t.id.as_str()),
        );
        for (i, theme) in c.color_themes.iter().enumerate() {
            if c.themes.iter().any(|t| t.id == theme.id) {
                p.error(
                    format!("contributes.color_themes.{i}.id"),
                    ManifestError::DuplicateContribution {
                        kind: "theme",
                        id: theme.id.clone(),
                    },
                );
            }
            if let Some(message) = theme.problem() {
                p.error(
                    format!("contributes.color_themes.{i}"),
                    invalid("colour theme", &theme.id, message),
                );
            }
        }

        check_ids(
            p,
            "font profile",
            "typography",
            c.typography.iter().map(|t| t.id.as_str()),
        );
        for (i, profile) in c.typography.iter().enumerate() {
            if let Some(message) = profile.problem() {
                p.error(
                    format!("contributes.typography.{i}"),
                    invalid("font profile", &profile.id, message),
                );
            }
        }
        check_ids(
            p,
            "appearance bundle",
            "appearance_bundles",
            c.appearance_bundles.iter().map(|b| b.id.as_str()),
        );
        for (i, bundle) in c.appearance_bundles.iter().enumerate() {
            if let Some(message) = bundle.problem() {
                p.error(
                    format!("contributes.appearance_bundles.{i}"),
                    invalid("appearance bundle", &bundle.id, message),
                );
            }
        }

        for (i, theme) in c.themes.iter().enumerate() {
            if theme.label.len() > MAX_TEXT {
                p.error(
                    format!("contributes.themes.{i}.label"),
                    ManifestError::TooLong("label"),
                );
            }
            if theme.editor.len() + theme.syntax.len() > 4 * MAX_CONTRIBUTIONS_PER_KIND {
                p.error(
                    format!("contributes.themes.{i}"),
                    invalid("theme", &theme.id, "too many colours".into()),
                );
            }
            for (key, value) in theme.editor.iter().chain(&theme.syntax) {
                if !valid_color(value) {
                    p.error(
                        format!("contributes.themes.{i}"),
                        invalid(
                            "theme",
                            &theme.id,
                            format!("`{key}` = `{value}` is not #rrggbb or #rrggbbaa"),
                        ),
                    );
                }
            }
        }
        for (i, language) in c.languages.iter().enumerate() {
            let path = format!("contributes.languages.{i}");
            if let Some(icon) = &language.icon {
                let problem = match ide_contracts::IconTone::parse(&icon.tone) {
                    None => Some(format!(
                        "icon tone `{}` is not one of {}",
                        icon.tone.chars().take(32).collect::<String>(),
                        ide_contracts::IconTone::ALL
                            .iter()
                            .map(|t| t.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                    Some(tone) => ide_contracts::LanguageIcon::new(&icon.badge, tone).err(),
                };
                if let Some(message) = problem {
                    p.error(
                        format!("{path}.icon"),
                        invalid("language", &language.id, message),
                    );
                }
            }
            if language.classify.len() > ide_contracts::appearance::MAX_CLASSIFY_RULES {
                p.error(
                    format!("{path}.classify"),
                    invalid(
                        "language",
                        &language.id,
                        format!(
                            "has more than {} classification rules",
                            ide_contracts::appearance::MAX_CLASSIFY_RULES
                        ),
                    ),
                );
            }
            if let Some(message) = language.comments.as_ref().and_then(|c| c.problem()) {
                p.error(
                    format!("{path}.comments"),
                    invalid("language", &language.id, message),
                );
            }
            for (r, rule) in language.classify.iter().enumerate() {
                match rule.rule() {
                    Ok(Some(_)) => {}
                    Ok(None) => p.warn(
                        format!("{path}.classify.{r}"),
                        invalid(
                            "language",
                            &language.id,
                            format!(
                                "role `{}` is not in this version's key registry; the rule is ignored",
                                rule.role.chars().take(64).collect::<String>()
                            ),
                        ),
                    ),
                    Err(message) => p.error(
                        format!("{path}.classify.{r}"),
                        invalid("language", &language.id, message),
                    ),
                }
            }
            // A language no file maps to is reachable only as embedded code
            // (ADR 0096), and only an analyser can serve it there, so such a
            // language must name one.
            if language.extensions.is_empty()
                && language.file_names.is_empty()
                && language.providers.analysis.is_none()
            {
                p.error(
                    &path,
                    invalid(
                        "language",
                        &language.id,
                        "needs at least one extension or file name, or an analysis provider for embedded use"
                            .into(),
                    ),
                );
            }
            if language.extensions.len() + language.file_names.len() > MAX_CONTRIBUTIONS_PER_KIND
                || language
                    .extensions
                    .iter()
                    .chain(&language.file_names)
                    .any(|e| e.len() > 128)
            {
                p.error(
                    &path,
                    invalid(
                        "language",
                        &language.id,
                        "too many or too long extensions or file names".into(),
                    ),
                );
            }
            if language
                .extensions
                .iter()
                .any(|e| e.is_empty() || e.contains(['.', '/', '\\']))
            {
                p.error(
                    &path,
                    invalid(
                        "language",
                        &language.id,
                        "extensions are written without dots or slashes".into(),
                    ),
                );
            }
            if language.file_names.iter().any(|name| {
                name.strip_suffix(".*")
                    .unwrap_or(name)
                    .contains(['*', '/', '\\'])
                    || name == ".*"
            }) {
                p.error(
                    &path,
                    invalid(
                        "language",
                        &language.id,
                        "a file name has no slash, and `*` only as a last part: `Name.*`".into(),
                    ),
                );
            }
            if language.provider_contract == Some(0) {
                p.error(
                    format!("{path}.provider_contract"),
                    invalid(
                        "language",
                        &language.id,
                        "provider_contract starts at 1".into(),
                    ),
                );
            }
            for (role, id) in language.providers.iter() {
                if !valid_provider_id(id) {
                    p.error(
                        format!("{path}.providers.{role}"),
                        invalid(
                            "language",
                            &language.id,
                            format!("{role} provider `{id}` must be `publisher.extension/name`"),
                        ),
                    );
                }
            }
        }
        for (i, decoration) in c.decorations.iter().enumerate() {
            let path = format!("contributes.decorations.{i}.pattern");
            if decoration.pattern.len() > MAX_PATTERN_LEN {
                p.error(
                    path,
                    invalid(
                        "decoration",
                        &decoration.id,
                        format!("pattern exceeds {MAX_PATTERN_LEN} bytes"),
                    ),
                );
                continue;
            }
            match RegexBuilder::new(&decoration.pattern)
                .size_limit(REGEX_SIZE_LIMIT)
                .build()
            {
                Err(e) => p.error(path, invalid("decoration", &decoration.id, e.to_string())),
                Ok(regex) if regex.is_match("") => p.error(
                    path,
                    invalid(
                        "decoration",
                        &decoration.id,
                        "pattern must not match empty text".into(),
                    ),
                ),
                Ok(_) => {}
            }
            if decoration.languages.len() > MAX_CONTRIBUTIONS_PER_KIND {
                p.error(
                    format!("contributes.decorations.{i}.languages"),
                    invalid("decoration", &decoration.id, "too many languages".into()),
                );
            }
        }
        if let Some(code) = &self.code {
            if !crate::package::is_package_path(&code.file) || code.file.contains('/') {
                p.error(
                    "code.file",
                    ManifestError::InvalidCode("`file` names a file beside the manifest"),
                );
            }
            if code.digest().is_none() {
                p.error(
                    "code.sha256",
                    ManifestError::InvalidCode("`sha256` is 64 lower-case hexadecimal digits"),
                );
            }
        }
        for (i, command) in c.commands.iter().enumerate() {
            let path = format!("contributes.commands.{i}");
            let mut bad = |field: &str, message: &str| {
                p.error(
                    format!("{path}.{field}"),
                    invalid("command", &command.id, message.into()),
                );
            };
            if command.title.trim().is_empty() {
                bad("title", "title is empty");
            }
            if command.description.len() > MAX_COMMAND_DESCRIPTION
                || command.category.len() > MAX_COMMAND_CATEGORY
                || command.title.len() > MAX_COMMAND_DESCRIPTION
            {
                bad("title", "title, description or category is too long");
            }
            if let CommandAction::InsertText(text)
            | CommandAction::InsertComment(text)
            | CommandAction::SetEditorTheme(text)
            | CommandAction::Call(text) = &command.action
                && text.len() > MAX_SETTING_STRING
            {
                bad("action", "the action's text is too long");
            }
            match &command.action {
                CommandAction::OpenView(id) if !c.views.iter().any(|v| v.id == *id) => {
                    bad("action", &format!("this extension has no view `{id}`"));
                }
                CommandAction::OpenTab(id) if !c.tabs.iter().any(|t| t.id == *id) => {
                    bad("action", &format!("this extension has no tab `{id}`"));
                }
                CommandAction::Call(_) if self.code.is_none() => {
                    bad("action", "this extension has no code to call");
                }
                CommandAction::Call(name) if !valid_local_id(name) => {
                    bad(
                        "action",
                        "a call's name is lower-case letters, digits, `-` and `_`",
                    );
                }
                _ => {}
            }
            if let Some(group) = &command.menu_group
                && !plain(group, crate::surfaces::MAX_MENU_GROUP)
            {
                bad("menu_group", "a group is one short line");
            }
            if let Some(icon) = &command.icon
                && !COMMAND_ICONS.contains(&icon.as_str())
            {
                bad("icon", &format!("unknown icon `{icon}`"));
            }
            if let Some(key) = &command.key
                && (key.is_empty() || key.len() > 64)
            {
                bad("key", "invalid key");
            }
            if duplicate_of(&command.when).is_some() || duplicate_of(&command.menus).is_some() {
                bad("when", "a context or menu is listed twice");
            }
            if command.menus.iter().any(|m| m.is_subject_menu()) {
                bad(
                    "menus",
                    "subject menus list only built-in commands: a declarative action cannot take a subject",
                );
            }
            if command.when.contains(&CommandContext::ExplorerFile)
                && command.when.contains(&CommandContext::ExplorerFolder)
            {
                bad("when", "explorerFile and explorerFolder cannot both hold");
            }
        }
        if c.capabilities.len() > MAX_CONTRIBUTIONS_PER_KIND {
            p.error(
                "contributes.capabilities",
                ManifestError::TooManyContributions("capability"),
            );
        }
        let mut bindings = BTreeSet::new();
        for (i, capability) in c
            .capabilities
            .iter()
            .take(MAX_CONTRIBUTIONS_PER_KIND)
            .enumerate()
        {
            let path = format!("contributes.capabilities.{i}");
            let id = &capability.contract;
            if !crate::contracts::valid_contract_id(id) {
                p.error(
                    format!("{path}.contract"),
                    invalid(
                        "capability",
                        id,
                        "contract ids look like `sorite.area.name`".into(),
                    ),
                );
            }
            if capability.version == 0 {
                p.error(
                    format!("{path}.version"),
                    invalid("capability", id, "versions start at 1".into()),
                );
            }
            if !valid_provider_id(&capability.provider) {
                p.error(
                    format!("{path}.provider"),
                    invalid(
                        "capability",
                        id,
                        format!(
                            "provider `{}` must be `publisher.extension/name`",
                            capability.provider
                        ),
                    ),
                );
            }
            if capability.languages.len() > MAX_CONTRIBUTIONS_PER_KIND
                || capability.languages.iter().any(|l| !valid_local_id(l))
            {
                p.error(
                    format!("{path}.languages"),
                    invalid("capability", id, "invalid language id".into()),
                );
            }
            let mut languages = capability.languages.clone();
            languages.sort();
            if !bindings.insert((id.clone(), capability.provider.clone(), languages)) {
                p.error(
                    &path,
                    ManifestError::DuplicateContribution {
                        kind: "capability",
                        id: format!("{id} by {}", capability.provider),
                    },
                );
            }
        }
        for (i, setting) in c.settings.iter().enumerate() {
            let path = format!("contributes.settings.{i}");
            let mut bad = |field: &str, message: String| {
                p.error(
                    format!("{path}.{field}"),
                    invalid("setting", &setting.id, message),
                );
            };
            if setting.title.trim().is_empty() {
                bad("title", "title is empty".into());
            }
            if setting.title.len() > MAX_TEXT || setting.description.len() > MAX_TEXT {
                bad("description", "title or description is too long".into());
            }
            match &setting.value {
                SettingValue::Bool { .. } => {}
                SettingValue::Integer {
                    default,
                    min,
                    max,
                    step,
                    ..
                } => {
                    if !(min <= default && default <= max) {
                        bad(
                            "value",
                            format!("default {default} is outside {min}..={max}"),
                        );
                    }
                    if let Some(step) = step
                        && (*step < 1 || i128::from(*step) > i128::from(*max) - i128::from(*min))
                    {
                        bad(
                            "value",
                            format!("step {step} must be at least 1 and fit {min}..={max}"),
                        );
                    }
                }
                SettingValue::String {
                    default,
                    max_length,
                } => {
                    if *max_length > MAX_SETTING_STRING || default.len() > *max_length {
                        bad(
                            "value",
                            format!(
                                "max_length must be at most {MAX_SETTING_STRING} and fit the default"
                            ),
                        );
                    }
                }
                SettingValue::Enum {
                    default,
                    values,
                    labels,
                } => {
                    if values.is_empty() || values.len() > MAX_SETTING_ITEMS {
                        bad(
                            "value",
                            format!("an enumeration has 1 to {MAX_SETTING_ITEMS} values"),
                        );
                    }
                    if values.iter().chain(labels).any(|v| v.len() > 256) {
                        bad("value", "values and labels are at most 256 bytes".into());
                    }
                    if duplicate(values.iter().map(String::as_str)).is_some() {
                        bad("value", "a value is listed twice".into());
                    }
                    if !values.contains(default) {
                        bad(
                            "value",
                            format!("default `{default}` is not one of the values"),
                        );
                    }
                    if !labels.is_empty() && labels.len() != values.len() {
                        bad("value", "give one label per value, or none".into());
                    }
                }
                SettingValue::List {
                    default,
                    max_items,
                    max_length,
                    ..
                } => {
                    if *max_items == 0
                        || *max_items > MAX_SETTING_ITEMS
                        || *max_length == 0
                        || *max_length > MAX_SETTING_STRING
                    {
                        bad(
                            "value",
                            format!(
                                "max_items is 1 to {MAX_SETTING_ITEMS}, max_length 1 to {MAX_SETTING_STRING}"
                            ),
                        );
                    } else if default.len() > *max_items
                        || default.iter().any(|v| v.len() > *max_length)
                    {
                        bad(
                            "value",
                            "the default does not fit max_items or max_length".into(),
                        );
                    }
                }
                SettingValue::Colour { default, role } => match (default, role) {
                    (Some(_), Some(_)) => bad(
                        "value",
                        "a colour bound to a role takes its default from the theme".into(),
                    ),
                    (Some(colour), None) if !valid_color(colour) => bad(
                        "value",
                        format!("default `{colour}` is not #rrggbb or #rrggbbaa"),
                    ),
                    (None, None) => bad("value", "give a default or a role".into()),
                    (_, Some(role)) => match ide_contracts::colour_roles::role(role) {
                        Some((sequence, _)) if sequence.owner == self.id => {}
                        _ => bad(
                            "value",
                            format!("`{role}` is not a colour role this extension owns"),
                        ),
                    },
                    _ => {}
                },
                SettingValue::ColourSequence { default, role } => {
                    use ide_contracts::colour_roles::{MAX_SEQUENCE, MIN_SEQUENCE, sequence};
                    match role {
                        Some(prefix) => {
                            if !default.is_empty() {
                                bad(
                                    "value",
                                    "a sequence bound to roles takes its default from the theme"
                                        .into(),
                                );
                            }
                            if !sequence(prefix).is_some_and(|s| s.owner == self.id) {
                                bad(
                                    "value",
                                    format!(
                                        "`{prefix}` is not a role sequence this extension owns"
                                    ),
                                );
                            }
                        }
                        None => {
                            if !(MIN_SEQUENCE..=MAX_SEQUENCE).contains(&default.len()) {
                                bad(
                                    "value",
                                    format!(
                                        "a colour sequence has {MIN_SEQUENCE} to {MAX_SEQUENCE} colours"
                                    ),
                                );
                            }
                            if let Some(colour) = default.iter().find(|c| !valid_color(c)) {
                                bad("value", format!("`{colour}` is not #rrggbb or #rrggbbaa"));
                            }
                        }
                    }
                }
            }
        }
        self.validate_setting_structure(p);
    }

    /// Groups, scopes, conditional visibility, role binding and the
    /// refusal of credential-like settings (format 5, EM-004A).
    fn validate_setting_structure(&self, p: &mut Problems) {
        let c = &self.contributes;
        if c.setting_groups.len() > MAX_CONTRIBUTIONS_PER_KIND {
            p.error(
                "contributes.setting_groups",
                ManifestError::TooManyContributions("setting group"),
            );
        }
        let mut groups = BTreeSet::new();
        for (i, group) in c.setting_groups.iter().enumerate() {
            let path = format!("contributes.setting_groups.{i}");
            if !valid_local_id(&group.id) {
                p.error(
                    &path,
                    invalid("setting group", &group.id, "invalid id".into()),
                );
            }
            if group.title.trim().is_empty() || group.title.len() > MAX_TEXT {
                p.error(
                    format!("{path}.title"),
                    invalid(
                        "setting group",
                        &group.id,
                        "title is empty or too long".into(),
                    ),
                );
            }
            if !groups.insert(group.id.as_str()) {
                p.error(
                    &path,
                    ManifestError::DuplicateContribution {
                        kind: "setting group",
                        id: group.id.clone(),
                    },
                );
            }
        }
        for (i, setting) in c.settings.iter().enumerate() {
            let path = format!("contributes.settings.{i}");
            let mut bad = |field: &str, message: String| {
                p.error(
                    format!("{path}.{field}"),
                    invalid("setting", &setting.id, message),
                );
            };
            if let Some(group) = &setting.group
                && !groups.contains(group.as_str())
            {
                bad("group", format!("no setting group `{group}`"));
            }
            if setting.scope.is_some() && !setting.scopes.is_empty() {
                bad("scopes", "give `scope` or `scopes`, not both".into());
            }
            if duplicate_of(&{
                let mut scopes = setting.scopes.clone();
                scopes.sort();
                scopes
            })
            .is_some()
            {
                bad("scopes", "a scope is listed twice".into());
            }
            if setting.role().is_some() && setting.scope() != SettingScope::User {
                bad(
                    "scope",
                    "a setting bound to appearance roles is a user setting only".into(),
                );
            }
            if let Some(when) = &setting.visible_when {
                let target = c.settings.iter().find(|s| s.id == when.setting);
                let fits = match (target.map(|t| &t.value), &when.equals) {
                    (Some(SettingValue::Bool { .. }), SettingLiteral::Bool(_)) => true,
                    (Some(SettingValue::Integer { .. }), SettingLiteral::Integer(_)) => true,
                    (Some(SettingValue::String { .. }), SettingLiteral::String(_)) => true,
                    (Some(SettingValue::Enum { values, .. }), SettingLiteral::String(v)) => {
                        values.contains(v)
                    }
                    _ => false,
                };
                if target.is_some_and(|t| t.visible_when.is_some()) {
                    bad(
                        "visible_when",
                        format!(
                            "`{}` is itself conditional; name a setting that is always shown",
                            when.setting
                        ),
                    );
                }
                if when.setting == setting.id || !fits {
                    bad(
                        "visible_when",
                        format!(
                            "`{}` must be another toggle, number, text or choice setting of this extension, compared with a value of its type",
                            when.setting
                        ),
                    );
                }
            }
            if matches!(
                setting.value,
                SettingValue::String { .. } | SettingValue::List { .. }
            ) && looks_like_credential(&setting.id, &setting.title)
            {
                bad(
                    "id",
                    "settings cannot hold passwords, API keys, tokens or other credentials; use the credential store".into(),
                );
            }
        }
    }

    /// Every capability this manifest offers, as one model: format 3
    /// `capabilities`, plus format 2 language provider references migrated
    /// to their `sorite.language.*` contracts (version: the language's
    /// `provider_contract`, 1 when unset).
    pub fn capability_bindings(&self) -> Vec<crate::contracts::CapabilityBinding> {
        let mut out = self.language_bindings();
        out.extend(self.declared_capability_bindings());
        out
    }

    /// The language providers each contributed language names: detection
    /// data (EM-007, owner amendment 4). They point at compiled-in
    /// providers, which start nothing until first used, so they are
    /// registered for an enabled extension whether or not it is active.
    pub fn language_bindings(&self) -> Vec<crate::contracts::CapabilityBinding> {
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
        out.extend(
            self.declared_capability_bindings_all()
                .into_iter()
                .filter(|b| is_language_role(&b.contract)),
        );
        out
    }

    /// The `[[contributes.capabilities]]` bindings other than language
    /// roles: behaviour, registered only while the extension is active.
    pub fn declared_capability_bindings(&self) -> Vec<crate::contracts::CapabilityBinding> {
        self.declared_capability_bindings_all()
            .into_iter()
            .filter(|b| !is_language_role(&b.contract))
            .collect()
    }

    fn declared_capability_bindings_all(&self) -> Vec<crate::contracts::CapabilityBinding> {
        use crate::contracts::CapabilityBinding;
        let mut out = Vec::new();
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
}

fn is_language_role(contract: &str) -> bool {
    crate::contracts::LANGUAGE_ROLE_CONTRACTS
        .iter()
        .any(|(_, c)| *c == contract)
}

fn valid_provider_id(id: &str) -> bool {
    id.len() <= 128
        && id
            .split_once('/')
            .is_some_and(|(owner, local)| valid_extension_id(owner) && valid_local_id(local))
}

fn duplicate_of<T: Ord>(items: &[T]) -> Option<&T> {
    let mut seen = BTreeSet::new();
    items.iter().find(|item| !seen.insert(*item))
}

/// Whether a text setting's id or title names a credential (ADR 0074:
/// ordinary settings never store secrets).
fn looks_like_credential(id: &str, title: &str) -> bool {
    const WORDS: &[&str] = &[
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "apikey",
        "credential",
        "privatekey",
        "accesskey",
    ];
    [id, title].iter().any(|text| {
        let squashed: String = text
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        WORDS.iter().any(|w| squashed.contains(w))
    })
}

fn duplicate<'a>(mut items: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut seen = BTreeSet::new();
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
    p: &mut Problems,
    kind: &'static str,
    field: &str,
    ids: impl Iterator<Item = &'a str>,
) {
    let mut seen = std::collections::HashSet::new();
    for (i, id) in ids.enumerate() {
        let path = format!("contributes.{field}.{i}.id");
        if !valid_local_id(id) {
            p.error(
                path,
                invalid(
                    kind,
                    id,
                    "ids use lowercase letters, digits, `-` and `_`".into(),
                ),
            );
        } else if !seen.insert(id) {
            p.error(
                path,
                ManifestError::DuplicateContribution {
                    kind,
                    id: id.to_owned(),
                },
            );
        }
        if i == MAX_CONTRIBUTIONS_PER_KIND {
            p.error(
                format!("contributes.{field}"),
                ManifestError::TooManyContributions(kind),
            );
            break;
        }
    }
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
providers = { project = "sorite.rust/project", semantic = "sorite.rust/rust-analyzer" }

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
                ("project", "sorite.rust/project"),
                ("semantic", "sorite.rust/rust-analyzer")
            ]
        );
        assert_eq!(
            manifest.requires,
            [Dependency {
                id: "example.base".into(),
                version: None
            }]
        );
        assert_eq!(
            manifest.contributes.settings[0].value,
            SettingValue::Integer {
                default: 3,
                min: 0,
                max: 10,
                step: None,
                slider: false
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
                "project = \"sorite.rust/project\"",
                "project = \"/usr/bin/cargo\"",
            ),
            ("project = \"sorite.rust/project\"", "project = \"rust\""),
            (
                "project = \"sorite.rust/project\"",
                "launcher = \"sorite.rust/project\"",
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
providers = { tasks = "sorite.rust/project" }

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
            // Subject menus take built-in commands only (AW-003).
            (
                "menus = [\"palette\", \"editorContext\"]",
                "menus = [\"testContext\"]",
            ),
            (
                "menus = [\"palette\", \"editorContext\"]",
                "menus = [\"palette\", \"stackFrameContext\"]",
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

    fn icon_manifest(format: u32, icon: &str) -> String {
        let header = if format >= 4 {
            "[host]\napi = \"^0.1\"\n"
        } else {
            "engine = \"^0.1\"\n"
        };
        format!(
            "manifest_version = {format}\nid = \"example.lang\"\nname = \"Lang\"\nversion = \"1.0.0\"\n{header}\
             [[contributes.languages]]\nid = \"lang\"\nname = \"Lang\"\nextensions = [\"lng\"]\n{icon}\n"
        )
    }

    #[test]
    fn a_language_icon_is_a_short_badge_and_a_tone_in_format_4() {
        let (manifest, problems) = check(&icon_manifest(
            4,
            "icon = { badge = \"C#\", tone = \"green\" }",
        ));
        assert!(problems.is_empty(), "{problems:?}");
        let icon = manifest.unwrap().contributes.languages[0].icon().unwrap();
        assert_eq!(
            (icon.badge(), icon.tone()),
            ("C#", ide_contracts::IconTone::Green)
        );
        // No icon is fine: frontends use a generic one.
        let (manifest, problems) = check(&icon_manifest(4, ""));
        assert!(problems.is_empty(), "{problems:?}");
        assert!(manifest.unwrap().contributes.languages[0].icon().is_none());
    }

    #[test]
    fn bad_language_icons_are_typed_errors() {
        for (icon, expect) in [
            (
                "icon = { badge = \"RUST\", tone = \"orange\" }",
                "1 to 3 characters",
            ),
            (
                "icon = { badge = \"\", tone = \"orange\" }",
                "1 to 3 characters",
            ),
            ("icon = { badge = \"R S\", tone = \"orange\" }", "no spaces"),
            (
                "icon = { badge = \"R\\u202E\", tone = \"orange\" }",
                "invisible",
            ),
            (
                "icon = { badge = \"RS\", tone = \"#ff0000\" }",
                "is not one of green",
            ),
            (
                "icon = { badge = \"RS\", tone = \"Orange\" }",
                "is not one of",
            ),
        ] {
            let (_, problems) = check(&icon_manifest(4, icon));
            let problem = problems
                .iter()
                .find(|p| p.path == "contributes.languages.0.icon")
                .unwrap_or_else(|| panic!("{icon}: {problems:?}"));
            assert!(
                matches!(&problem.error, ManifestError::InvalidContribution { kind: "language", message, .. } if message.contains(expect)),
                "{icon}: {problem:?}"
            );
        }
        // Unknown keys and wrong types are refused by the format itself.
        for icon in [
            "icon = { badge = \"RS\", tone = \"orange\", colour = \"#fff\" }",
            "icon = { badge = 1, tone = \"orange\" }",
            "icon = \"RS\"",
        ] {
            let (manifest, problems) = check(&icon_manifest(4, icon));
            assert!(manifest.is_none() || !problems.is_empty(), "{icon}");
        }
    }

    #[test]
    fn languages_declare_classification_rules_in_format_4() {
        let rules = "classify = [{ name = \"Lang.toml\", role = \"build-manifest\" }, \
                     { suffix = \"_test.lng\", role = \"test\" }, \
                     { folder = \"Migrations\", role = \"migration\" }, \
                     { name = \"x.stories\", role = \"storybook\" }]";
        let (manifest, problems) = check(&icon_manifest(4, rules));
        // The role from a newer registry is a warning; the rule is dropped.
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].warning);
        assert_eq!(problems[0].path, "contributes.languages.0.classify.3");
        let language = &manifest.unwrap().contributes.languages[0];
        let rules = language.classify_rules();
        assert_eq!(rules.len(), 3);
        assert_eq!(
            rules[0].role,
            ide_contracts::appearance::Key::of("role.build-manifest")
        );
        for bad in [
            "classify = [{ name = \"a\", suffix = \"b\", role = \"test\" }]",
            "classify = [{ role = \"test\" }]",
            "classify = [{ name = \"a/b\", role = \"test\" }]",
            "classify = [{ name = \"a\", role = \"Test\" }]",
            "classify = [{ name = \"a\", role = \"folder-role.test\" }]",
        ] {
            let (_, problems) = check(&icon_manifest(4, bad));
            assert!(
                problems
                    .iter()
                    .any(|p| !p.warning && p.path.starts_with("contributes.languages.0.classify")),
                "{bad}: {problems:?}"
            );
        }
        let many = format!(
            "classify = [{}]",
            (0..65)
                .map(|i| format!("{{ name = \"f{i}\", role = \"config\" }}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let (_, problems) = check(&icon_manifest(4, &many));
        assert!(
            problems
                .iter()
                .any(|p| p.path == "contributes.languages.0.classify")
        );
        let (_, problems) = check(&icon_manifest(3, rules_v3()));
        assert!(
            problems
                .iter()
                .any(|p| p.error == ManifestError::NeedsFormat4("languages.classify")),
            "{problems:?}"
        );
    }

    fn keymap_manifest(format: u32, bindings: &str) -> String {
        let header = if format >= 4 {
            "[host]\napi = \"^0.1\"\n"
        } else {
            "engine = \"^0.1\"\n"
        };
        format!(
            "manifest_version = {format}\nid = \"example.keys\"\nname = \"Keys\"\nversion = \"1.0.0\"\n{header}\
             [[contributes.keymaps]]\nid = \"classic\"\nlabel = \"Classic\"\n\
             [contributes.keymaps.bindings]\n{bindings}\n"
        )
    }

    #[test]
    fn keymaps_are_bounded_data_in_format_4() {
        let (manifest, problems) = check(&keymap_manifest(
            4,
            "\"language.gotoDefinition\" = \"Ctrl+B\"\n\"file.save\" = \"\"",
        ));
        assert!(problems.is_empty(), "{problems:?}");
        let keymap = &manifest.unwrap().contributes.keymaps[0];
        assert_eq!(keymap.bindings["language.gotoDefinition"], "Ctrl+B");
        for bad in [
            "\"a b\" = \"Ctrl+B\"",
            "\"go.x\" = \"Ctrl B\"",
            "\"go.x\" = \"Ctrl+\\u0000\"",
        ] {
            let (_, problems) = check(&keymap_manifest(4, bad));
            assert!(
                problems
                    .iter()
                    .any(|p| !p.warning && p.path == "contributes.keymaps.0"),
                "{bad}: {problems:?}"
            );
        }
        let many = (0..=MAX_KEYMAP_BINDINGS)
            .map(|i| format!("\"c.n{i}\" = \"F1\""))
            .collect::<Vec<_>>()
            .join("\n");
        let (_, problems) = check(&keymap_manifest(4, &many));
        assert!(problems.iter().any(|p| p.path == "contributes.keymaps.0"));
        let (_, problems) = check(&keymap_manifest(3, "\"go.x\" = \"F1\""));
        assert!(
            problems
                .iter()
                .any(|p| p.error == ManifestError::NeedsFormat4("contributes.keymaps")),
            "{problems:?}"
        );
    }

    fn rules_v3() -> &'static str {
        "classify = [{ name = \"Lang.toml\", role = \"build-manifest\" }]"
    }

    #[test]
    fn language_icons_need_format_4() {
        for format in [2, 3] {
            let (_, problems) = check(&icon_manifest(
                format,
                "icon = { badge = \"RS\", tone = \"orange\" }",
            ));
            assert!(
                problems
                    .iter()
                    .any(|p| p.error == ManifestError::NeedsFormat4("languages.icon")),
                "{format}: {problems:?}"
            );
        }
    }
}
