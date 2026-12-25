//! Appearance vocabulary (ADR 0065): the semantic key registry, the
//! pack-independent [`Classification`] of an item, and the [`IconRef`] a
//! resolver answers with.
//!
//! Keys and classifications are **process-local values**: the ids of
//! open-family keys (`language.rust`, `framework.aspnetcore`) are interned
//! per process by the host, so a [`Key`] or a [`Classification`] is never
//! serialised. Keys cross boundaries as their names ([`key_name`] and
//! [`parse_key`]); everything here is fixed-size and `Copy`, so storing a
//! classification in a row or answering a lookup never allocates.
//!
//! # Registry versions
//!
//! [`REGISTRY_VERSION`] is 1.0. A published closed key is never renamed or
//! removed (it can be deprecated with an alias); adding a closed key or a
//! family is a minor version. The closed keys keep their ids within a
//! process only: ids are never stored, so the table may be reordered by a
//! major version.

use crate::{ContractVersion, IconTone, MAX_ICON_BADGE_BYTES};

/// Version of the semantic key registry.
pub const REGISTRY_VERSION: ContractVersion = ContractVersion::new(1, 0);

/// Longest key name in bytes.
pub const MAX_KEY_BYTES: usize = 64;
/// Most interned open-family identifiers per process.
pub const MAX_INTERNED_KEYS: usize = 8192;
/// Most roles a classification holds.
pub const MAX_ROLES: usize = 6;
/// Most project, framework and build-system keys a classification holds.
pub const MAX_PROJECT_KEYS: usize = 4;
/// Most modifier keys a classification holds.
pub const MAX_MODIFIERS: usize = 4;

/// The closed keys of registry version 1, in **role priority order** for
/// the role families: code roles, then test and build roles, then file
/// roles, then folder roles. A key's id is its index here.
const CLOSED: &[&str] = &[
    // Resource
    "resource.file",
    "resource.folder",
    "resource.folder.open",
    "resource.root",
    "resource.root.open",
    "resource.symlink",
    "resource.unreadable",
    // Code role (highest priority)
    "role.controller",
    "role.service",
    "role.model",
    "role.entity",
    "role.migration",
    "role.component",
    "role.route",
    "role.view-template",
    // Test and build role
    "role.test",
    "role.test-fixture",
    "role.generated",
    "role.build-manifest",
    "role.lockfile",
    // File role
    "role.config",
    "role.docs",
    "role.readme",
    "role.license",
    "role.changelog",
    "role.ignore-file",
    "role.env",
    "role.secret",
    "role.schema",
    "role.resource",
    // Folder role
    "folder-role.source",
    "folder-role.test",
    "folder-role.generated",
    "folder-role.resources",
    "folder-role.dependencies",
    "folder-role.output",
    "folder-role.docs",
    "folder-role.config",
    // Target
    "target.library",
    "target.binary",
    "target.test",
    "target.example",
    "target.package",
    // Symbol: the 26 LSP symbol kinds, then Sorite's
    "symbol.file",
    "symbol.module",
    "symbol.namespace",
    "symbol.package",
    "symbol.class",
    "symbol.method",
    "symbol.property",
    "symbol.field",
    "symbol.constructor",
    "symbol.enum",
    "symbol.interface",
    "symbol.function",
    "symbol.variable",
    "symbol.constant",
    "symbol.string",
    "symbol.number",
    "symbol.boolean",
    "symbol.array",
    "symbol.object",
    "symbol.key",
    "symbol.null",
    "symbol.enum-member",
    "symbol.struct",
    "symbol.event",
    "symbol.operator",
    "symbol.type-parameter",
    "symbol.record",
    "symbol.trait",
    "symbol.macro",
    "symbol.test",
    "symbol.keyword",
    "symbol.snippet",
    "symbol.text",
    // Modifier
    "modifier.static",
    "modifier.abstract",
    "modifier.deprecated",
    "modifier.async",
    "modifier.readonly",
    "visibility.public",
    "visibility.protected",
    "visibility.internal",
    "visibility.private",
    // Database (used once database tooling is approved, P4-028)
    "db.connection",
    "db.database",
    "db.schema",
    "db.table",
    "db.view",
    "db.column",
    "db.key",
    "db.index",
    "db.procedure",
    "db.function",
    "db.trigger",
    "db.sequence",
    // Workbench: one key per glyph of the workbench set
    "workbench.menu",
    "workbench.folder",
    "workbench.search",
    "workbench.git",
    "workbench.play",
    "workbench.bug",
    "workbench.settings",
    "workbench.database",
    "workbench.bell",
    "workbench.terminal",
    "workbench.alert",
    "workbench.chevron",
    "workbench.down",
    "workbench.plus",
    "workbench.minus",
    "workbench.refresh",
    "workbench.target",
    "workbench.files",
    "workbench.collapse",
    "workbench.more",
    "workbench.close",
    "workbench.check",
    "workbench.shield",
    "workbench.layers",
    "workbench.file",
    "workbench.box",
    "workbench.table",
    "workbench.stop",
    "workbench.pause",
    "workbench.arrow",
    "workbench.external",
    "workbench.keyboard",
    "workbench.sun",
    "workbench.code",
    "workbench.filter",
    "workbench.info",
    "workbench.eye",
    "workbench.clock",
    "workbench.output",
    "workbench.tasks",
    "workbench.sparkle",
    "workbench.pin",
    "workbench.split",
    "workbench.step-over",
    "workbench.step-into",
    "workbench.step-out",
    "workbench.restart",
    "workbench.outline",
    "workbench.extensions",
    "workbench.problems",
    // Safety: reserved to built-ins
    "safety.trust",
    "safety.untrusted",
    "safety.permission",
    "safety.warning",
    "safety.ai-approval",
    "safety.attribution",
    "safety.sharing",
];

/// First id given to interned open-family keys.
const OPEN_BASE: u16 = 0x8000;

/// A semantic key: a closed key of the registry or an interned open-family
/// identifier. Process-local; compare and hash by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key(u16);

impl Key {
    /// The closed key named `name`, if registry version 1 has it.
    pub fn closed(name: &str) -> Option<Key> {
        CLOSED
            .iter()
            .position(|k| *k == name)
            .map(|i| Key(i as u16))
    }

    /// Like [`Key::closed`] for names the host itself writes; panics on a
    /// name the registry lacks (a test covers every use).
    pub fn of(name: &str) -> Key {
        Key::closed(name).unwrap_or_else(|| panic!("`{name}` is not a registry key"))
    }

    /// The key of the `index`th interned identifier (hosts' interners).
    pub fn open(index: usize) -> Option<Key> {
        (index < MAX_INTERNED_KEYS).then(|| Key(OPEN_BASE + index as u16))
    }

    /// The interner index of an open key.
    pub fn open_index(self) -> Option<usize> {
        self.0.checked_sub(OPEN_BASE).map(usize::from)
    }

    /// The name of a closed key (open keys are named by their interner).
    pub fn closed_name(self) -> Option<&'static str> {
        CLOSED.get(usize::from(self.0)).copied()
    }

    pub fn family(self) -> Option<Family> {
        self.closed_name()
            .and_then(|n| Family::of(n).map(|(f, _)| f))
    }

    /// Whether this is a role or folder-role key.
    pub fn is_role(self) -> bool {
        matches!(self.family(), Some(Family::Role | Family::FolderRole))
    }

    /// Whether this key is matched in the semantic tier (tier 3): roles,
    /// folder roles, symbol kinds and database objects.
    pub fn is_semantic(self) -> bool {
        matches!(
            self.family(),
            Some(Family::Role | Family::FolderRole | Family::Symbol | Family::Database)
        )
    }

    /// Lower is stronger, for role keys (the registry's fixed order).
    fn priority(self) -> u16 {
        self.0
    }
}

/// Every closed key of this registry, in id order.
pub fn closed_keys() -> impl Iterator<Item = (Key, &'static str)> {
    CLOSED.iter().enumerate().map(|(i, k)| (Key(i as u16), *k))
}

/// A key family: the part of a key before its last segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Resource,
    Role,
    FolderRole,
    Target,
    Symbol,
    Modifier,
    Visibility,
    Database,
    Workbench,
    Safety,
    /// Open: `language.<language id>`.
    Language,
    /// Open: `project.group.<kind>`.
    ProjectGroup,
    /// Open: `project.<kind>`.
    Project,
    /// Open: `framework.<id>`.
    Framework,
    /// Open: `build-system.<id>`.
    BuildSystem,
    /// Open: `command.<command id>`.
    Command,
}

impl Family {
    /// Whether the family takes a registered identifier as its last part.
    pub fn is_open(self) -> bool {
        matches!(
            self,
            Family::Language
                | Family::ProjectGroup
                | Family::Project
                | Family::Framework
                | Family::BuildSystem
                | Family::Command
        )
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Family::Resource => "resource.",
            Family::Role => "role.",
            Family::FolderRole => "folder-role.",
            Family::Target => "target.",
            Family::Symbol => "symbol.",
            Family::Modifier => "modifier.",
            Family::Visibility => "visibility.",
            Family::Database => "db.",
            Family::Workbench => "workbench.",
            Family::Safety => "safety.",
            Family::Language => "language.",
            Family::ProjectGroup => "project.group.",
            Family::Project => "project.",
            Family::Framework => "framework.",
            Family::BuildSystem => "build-system.",
            Family::Command => "command.",
        }
    }

    const ALL: [Family; 16] = [
        // `project.group.` before `project.`: longest prefix first.
        Family::ProjectGroup,
        Family::Resource,
        Family::Role,
        Family::FolderRole,
        Family::Target,
        Family::Symbol,
        Family::Modifier,
        Family::Visibility,
        Family::Database,
        Family::Workbench,
        Family::Safety,
        Family::Language,
        Family::Project,
        Family::Framework,
        Family::BuildSystem,
        Family::Command,
    ];

    /// The family of a key name and the rest after its prefix.
    pub fn of(name: &str) -> Option<(Family, &str)> {
        Family::ALL
            .into_iter()
            .find_map(|f| name.strip_prefix(f.prefix()).map(|rest| (f, rest)))
    }
}

/// What a key name is, for a pack or a setting that names one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParsedKey<'a> {
    /// A closed key of this registry.
    Closed(Key),
    /// A key of a closed family this registry does not list (a newer
    /// registry): ignored and reported, never an error.
    Forward(Family),
    /// An open-family key: bound when its identifier is registered.
    Open { family: Family, id: &'a str },
}

/// Why a key name is invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    Syntax(String),
    UnknownFamily(String),
    /// `safety.*` keys are reserved to built-ins.
    Reserved(String),
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::Syntax(k) => write!(
                f,
                "`{k}` is not a key: lowercase ASCII letters, digits, `-` and `_` in dot-separated parts, at most {MAX_KEY_BYTES} bytes"
            ),
            KeyError::UnknownFamily(k) => write!(f, "`{k}` has no known key family"),
            KeyError::Reserved(k) => write!(f, "`{k}` is reserved to Sorite's built-in icons"),
        }
    }
}

/// Validate a key name and say what it is. Open-family identifiers may
/// also hold `/` and uppercase letters, which host registries allow
/// (`command.` ids, language ids).
pub fn parse_key(name: &str) -> Result<ParsedKey<'_>, KeyError> {
    let syntax = || KeyError::Syntax(name.to_owned());
    if name.is_empty() || name.len() > MAX_KEY_BYTES {
        return Err(syntax());
    }
    let (family, rest) = Family::of(name).ok_or_else(|| {
        if name.contains('.') {
            KeyError::UnknownFamily(name.to_owned())
        } else {
            syntax()
        }
    })?;
    if family == Family::Safety {
        return Err(KeyError::Reserved(name.to_owned()));
    }
    let part_ok = |p: &str, open: bool| {
        !p.is_empty()
            && p.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || b == b'-'
                    || b == b'_'
                    || (open && (b.is_ascii_uppercase() || b == b'/' || b == b'+' || b == b'#'))
            })
    };
    if !rest.split('.').all(|p| part_ok(p, family.is_open())) {
        return Err(syntax());
    }
    if family.is_open() {
        return Ok(ParsedKey::Open { family, id: rest });
    }
    Ok(match Key::closed(name) {
        Some(key) => ParsedKey::Closed(key),
        None => ParsedKey::Forward(family),
    })
}

/// The name of a closed key (`None` for open keys, which their interner
/// names).
pub fn key_name(key: Key) -> Option<&'static str> {
    key.closed_name()
}

/// What an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ItemKind {
    #[default]
    File,
    Folder,
    /// A workspace root folder.
    Root,
    Symlink,
    ProjectGroup,
    Project,
    Target,
    Symbol,
    DatabaseObject,
    WorkbenchItem,
}

impl ItemKind {
    /// Whether the item is drawn with folder tables and folder roles.
    pub fn is_folder_like(self) -> bool {
        matches!(
            self,
            ItemKind::Folder | ItemKind::Root | ItemKind::ProjectGroup | ItemKind::Project
        )
    }
}

/// A bounded, ordered list of keys stored inline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Keys<const N: usize> {
    keys: [Key; N],
    len: u8,
}

impl<const N: usize> Default for Keys<N> {
    fn default() -> Self {
        Self {
            keys: [Key(0); N],
            len: 0,
        }
    }
}

impl<const N: usize> Keys<N> {
    pub fn as_slice(&self) -> &[Key] {
        &self.keys[..usize::from(self.len)]
    }

    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn contains(&self, key: Key) -> bool {
        self.as_slice().contains(&key)
    }

    /// Append unless present or full; returns whether it was added.
    fn push(&mut self, key: Key) -> bool {
        if self.contains(key) || self.len() == N {
            return false;
        }
        self.keys[self.len()] = key;
        self.len += 1;
        true
    }

    /// Insert keeping `rank` ascending; when full, the weakest key (the
    /// highest rank, this one included) is dropped. Returns whether the
    /// list kept `key`.
    fn insert_ranked(&mut self, key: Key, rank: impl Fn(Key) -> u16) -> bool {
        if self.contains(key) {
            return true;
        }
        let at = self
            .as_slice()
            .iter()
            .position(|k| rank(*k) > rank(key))
            .unwrap_or(self.len());
        if at == N {
            return false;
        }
        let end = self.len().min(N - 1);
        self.keys.copy_within(at..end, at + 1);
        self.keys[at] = key;
        self.len = (end + 1) as u8;
        true
    }
}

/// What an item is, independent of any pack: kind, roles, language,
/// project facts and modifiers. Fixed size, no strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Classification {
    pub kind: ItemKind,
    roles: Keys<MAX_ROLES>,
    language: Option<Key>,
    project: Keys<MAX_PROJECT_KEYS>,
    modifiers: Keys<MAX_MODIFIERS>,
}

impl Classification {
    pub fn new(kind: ItemKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    /// Semantic keys (roles, folder roles, the symbol kind or database
    /// object), strongest first (the registry's fixed priority).
    pub fn roles(&self) -> &[Key] {
        self.roles.as_slice()
    }

    pub fn language(&self) -> Option<Key> {
        self.language
    }

    /// Project, framework, build-system and target keys, primary first.
    pub fn project(&self) -> &[Key] {
        self.project.as_slice()
    }

    pub fn modifiers(&self) -> &[Key] {
        self.modifiers.as_slice()
    }

    /// Add a semantic key ([`Key::is_semantic`]). Past [`MAX_ROLES`] the
    /// weakest is dropped, deterministically. Returns whether `role` is
    /// kept; other keys are refused.
    pub fn add_role(&mut self, role: Key) -> bool {
        role.is_semantic() && self.roles.insert_ranked(role, Key::priority)
    }

    pub fn set_language(&mut self, language: Option<Key>) {
        self.language = language;
    }

    /// Add a project, framework, build-system or target key after those
    /// already present; refused when [`MAX_PROJECT_KEYS`] are held.
    pub fn add_project(&mut self, key: Key) -> bool {
        self.project.push(key)
    }

    /// Add a modifier or visibility key; refused when full.
    pub fn add_modifier(&mut self, key: Key) -> bool {
        matches!(key.family(), Some(Family::Modifier | Family::Visibility))
            && self.modifiers.push(key)
    }

    /// The generic (tier 8) key of this item: what is drawn when nothing
    /// more specific is mapped. `open` is an expanded folder.
    pub fn generic(&self, open: bool) -> Key {
        let name = match (self.kind, open) {
            (ItemKind::Folder | ItemKind::ProjectGroup, false) => "resource.folder",
            (ItemKind::Folder | ItemKind::ProjectGroup, true) => "resource.folder.open",
            (ItemKind::Root | ItemKind::Project, false) => "resource.root",
            (ItemKind::Root | ItemKind::Project, true) => "resource.root.open",
            (ItemKind::Symlink, _) => "resource.symlink",
            (ItemKind::Symbol, _) => "symbol.text",
            (
                ItemKind::File
                | ItemKind::Target
                | ItemKind::DatabaseObject
                | ItemKind::WorkbenchItem,
                _,
            ) => "resource.file",
        };
        Key::of(name)
    }
}

/// Most classification rules one language contributes.
pub const MAX_CLASSIFY_RULES: usize = 64;
/// Longest name, suffix or folder name in a rule, in bytes.
pub const MAX_RULE_TEXT: usize = 255;

/// What a classification rule matches. Exact names, suffixes and folder
/// names only, compared ASCII case-insensitively: no globs, no content.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RuleMatch {
    /// The file's whole name (`Cargo.toml`).
    Name(String),
    /// The end of the file's name (`_test.go`, `.spec.ts`).
    Suffix(String),
    /// A folder the file is in, at any depth below its root
    /// (`Migrations`).
    Folder(String),
}

/// A classification rule a language module declares as data
/// (`classify = [{ name = "Cargo.toml", role = "build-manifest" }]`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClassifyRule {
    pub matches: RuleMatch,
    /// A `role.*` key.
    pub role: Key,
}

impl ClassifyRule {
    /// A rule from its written parts: exactly one of `name`, `suffix` and
    /// `folder`, and `role`, the last part of a `role.*` key
    /// (`build-manifest`). `Ok(None)`: a role of a newer registry, which
    /// is ignored (the caller reports it).
    pub fn new(
        name: Option<&str>,
        suffix: Option<&str>,
        folder: Option<&str>,
        role: &str,
    ) -> Result<Option<ClassifyRule>, String> {
        let matches = match (name, suffix, folder) {
            (Some(n), None, None) => RuleMatch::Name(n.to_owned()),
            (None, Some(s), None) => RuleMatch::Suffix(s.to_owned()),
            (None, None, Some(f)) => RuleMatch::Folder(f.to_owned()),
            _ => return Err("a rule has exactly one of `name`, `suffix` and `folder`".into()),
        };
        let text = match &matches {
            RuleMatch::Name(t) | RuleMatch::Suffix(t) | RuleMatch::Folder(t) => t,
        };
        if text.is_empty()
            || text.len() > MAX_RULE_TEXT
            || text
                .chars()
                .any(|c| matches!(c, '/' | '\\') || c.is_control())
            || matches!(text.as_str(), "." | "..")
        {
            return Err(format!(
                "`{}` is not a file or folder name (1 to {MAX_RULE_TEXT} bytes, no separators)",
                text.chars().take(64).collect::<String>()
            ));
        }
        let key = format!("role.{role}");
        let parsed = if role.contains('.') {
            Err(KeyError::Syntax(key.clone()))
        } else {
            parse_key(&key)
        };
        match parsed {
            Ok(ParsedKey::Closed(role)) => Ok(Some(ClassifyRule { matches, role })),
            Ok(ParsedKey::Forward(Family::Role)) => Ok(None),
            _ => Err(format!(
                "role `{}` is not a file role",
                role.chars().take(64).collect::<String>()
            )),
        }
    }
}

/// An icon slot a person selects independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Slot {
    FileIcons,
    ProjectIcons,
    WorkbenchIcons,
    SymbolIcons,
    ColorTheme,
    Typography,
}

impl Slot {
    pub const ALL: [Slot; 6] = [
        Slot::FileIcons,
        Slot::ProjectIcons,
        Slot::WorkbenchIcons,
        Slot::SymbolIcons,
        Slot::ColorTheme,
        Slot::Typography,
    ];

    /// The icon slots.
    pub const ICONS: [Slot; 4] = [
        Slot::FileIcons,
        Slot::ProjectIcons,
        Slot::WorkbenchIcons,
        Slot::SymbolIcons,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Slot::FileIcons => "file-icons",
            Slot::ProjectIcons => "project-icons",
            Slot::WorkbenchIcons => "workbench-icons",
            Slot::SymbolIcons => "symbol-icons",
            Slot::ColorTheme => "color-theme",
            Slot::Typography => "typography",
        }
    }

    pub fn parse(name: &str) -> Option<Slot> {
        Slot::ALL.into_iter().find(|s| s.as_str() == name)
    }

    /// The icon slot that draws items of `kind`.
    pub fn for_kind(kind: ItemKind) -> Slot {
        match kind {
            ItemKind::File | ItemKind::Folder | ItemKind::Root | ItemKind::Symlink => {
                Slot::FileIcons
            }
            ItemKind::ProjectGroup | ItemKind::Project | ItemKind::Target => Slot::ProjectIcons,
            ItemKind::Symbol | ItemKind::DatabaseObject => Slot::SymbolIcons,
            ItemKind::WorkbenchItem => Slot::WorkbenchIcons,
        }
    }
}

macro_rules! glyphs {
    ($($variant:ident = $name:literal,)*) => {
        /// A glyph of Sorite's built-in outline set (UI-002). Frontends map
        /// each to their drawing of it.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Glyph { $($variant,)* }

        impl Glyph {
            pub const ALL: &[Glyph] = &[$(Glyph::$variant,)*];

            pub fn as_str(self) -> &'static str {
                match self { $(Glyph::$variant => $name,)* }
            }
        }
    };
}

glyphs! {
    Menu = "menu",
    Folder = "folder",
    Search = "search",
    Git = "git",
    Play = "play",
    Bug = "bug",
    Settings = "settings",
    Database = "database",
    Bell = "bell",
    Terminal = "terminal",
    Alert = "alert",
    Chevron = "chevron",
    Down = "down",
    Plus = "plus",
    Minus = "minus",
    Refresh = "refresh",
    Target = "target",
    Files = "files",
    Collapse = "collapse",
    More = "more",
    Close = "close",
    Check = "check",
    Shield = "shield",
    Layers = "layers",
    File = "file",
    Box = "box",
    Table = "table",
    Stop = "stop",
    Pause = "pause",
    Arrow = "arrow",
    External = "external",
    Keyboard = "keyboard",
    Sun = "sun",
    Code = "code",
    Filter = "filter",
    Info = "info",
    Eye = "eye",
    Clock = "clock",
    Output = "output",
    Tasks = "tasks",
    Sparkle = "sparkle",
    Pin = "pin",
    Split = "split",
    StepOver = "step-over",
    StepInto = "step-into",
    StepOut = "step-out",
    Restart = "restart",
    Outline = "outline",
    Extensions = "extensions",
    Problems = "problems",
}

impl Glyph {
    pub fn parse(name: &str) -> Option<Glyph> {
        Glyph::ALL.iter().copied().find(|g| g.as_str() == name)
    }

    /// Whether the workbench uses it to warn, or to say what a statement
    /// rests on. A contributed pack cannot replace these: they have to
    /// mean the same whatever is installed (ADR 0065, protected chrome).
    pub fn is_protected(self) -> bool {
        matches!(
            self,
            Glyph::Alert | Glyph::Shield | Glyph::Eye | Glyph::Sparkle
        )
    }
}

/// A short badge (1 to 3 visible characters) stored inline.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Badge {
    bytes: [u8; MAX_ICON_BADGE_BYTES],
    len: u8,
}

impl Badge {
    /// A badge of 1 to [`crate::MAX_ICON_BADGE_CHARS`] printable characters, with
    /// no whitespace, control or invisible characters.
    pub fn new(text: &str) -> Result<Badge, String> {
        crate::wire::check_badge(text)?;
        let mut bytes = [0; MAX_ICON_BADGE_BYTES];
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        Ok(Badge {
            bytes,
            len: text.len() as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        // Built only from a `&str` in `new`.
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or_default()
    }
}

impl std::fmt::Debug for Badge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Badge({:?})", self.as_str())
    }
}

/// An asset of a contributed icon pack (manifest format 6, P4-035): a
/// handle the core turns into pixels, meaningful only while that pack is
/// loaded. A handle from an earlier load finds nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PackAsset {
    /// The load of the pack, never used twice in a process.
    pub pack: u32,
    /// The asset in that pack.
    pub asset: u16,
}

/// What to draw: a built-in glyph, optionally with a badge, or an asset
/// of a contributed pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AssetRef {
    /// A glyph of the built-in set. With a badge, frontends draw the badge
    /// text (at the badge type size) in place of the glyph, as the
    /// language file-type icons of NF-R10.
    Builtin { glyph: Glyph, badge: Option<Badge> },
    /// An asset that has to be read and rasterised before it can be drawn.
    /// [`IconRef::placeholder`] stands in until then, or when it cannot be.
    Pack(PackAsset),
}

impl AssetRef {
    pub const fn glyph(glyph: Glyph) -> AssetRef {
        AssetRef::Builtin { glyph, badge: None }
    }
}

/// How an asset is coloured. Tones and text are token roles: the theme
/// decides the colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tint {
    /// The asset's own colours (colour packs, P4-035).
    Original,
    /// The interface's secondary text role.
    Text,
    /// A tone role.
    Tone(IconTone),
}

/// A resolver's answer: what to draw for an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IconRef {
    pub base: AssetRef,
    pub tint: Tint,
    /// A small mark drawn over the base (a role listed as an overlay, or a
    /// modifier).
    pub overlay: Option<AssetRef>,
    /// The built-in icon to draw while `base` is a pack asset that is not
    /// ready, or that failed. `None` when `base` is built in.
    pub placeholder: Option<(AssetRef, Tint)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_closed_key_is_well_formed_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for (key, name) in closed_keys() {
            assert!(seen.insert(name), "{name} twice");
            assert!(name.len() <= MAX_KEY_BYTES);
            let family = Family::of(name).map(|(f, _)| f).expect(name);
            assert!(!family.is_open(), "{name}");
            if family == Family::Safety {
                assert_eq!(parse_key(name), Err(KeyError::Reserved(name.into())));
            } else {
                assert_eq!(parse_key(name), Ok(ParsedKey::Closed(key)), "{name}");
            }
            assert_eq!(key_name(key), Some(name));
        }
        // 26 LSP symbol kinds plus 7 of Sorite's.
        let symbols = closed_keys()
            .filter(|(_, n)| n.starts_with("symbol."))
            .count();
        assert_eq!(symbols, 33);
        // One workbench key per glyph, by the same name.
        for glyph in Glyph::ALL {
            assert!(Key::closed(&format!("workbench.{}", glyph.as_str())).is_some());
            assert_eq!(Glyph::parse(glyph.as_str()), Some(*glyph));
        }
        assert!(closed_keys().count() < usize::from(OPEN_BASE));
    }

    #[test]
    fn keys_are_validated_by_family() {
        assert!(matches!(
            parse_key("language.rust"),
            Ok(ParsedKey::Open {
                family: Family::Language,
                id: "rust"
            })
        ));
        assert!(matches!(
            parse_key("project.group.dotnet"),
            Ok(ParsedKey::Open {
                family: Family::ProjectGroup,
                id: "dotnet"
            })
        ));
        assert!(matches!(
            parse_key("command.run.run"),
            Ok(ParsedKey::Open {
                family: Family::Command,
                ..
            })
        ));
        assert_eq!(
            parse_key("role.storybook"),
            Ok(ParsedKey::Forward(Family::Role))
        );
        assert!(matches!(
            parse_key("colour.red"),
            Err(KeyError::UnknownFamily(_))
        ));
        assert!(matches!(
            parse_key("safety.trust"),
            Err(KeyError::Reserved(_))
        ));
        for bad in [
            "",
            "role",
            "role.",
            "Role.test",
            "role.Test",
            "role..x",
            "role.a b",
        ] {
            assert!(parse_key(bad).is_err(), "{bad:?}");
        }
        let long = format!("language.{}", "a".repeat(MAX_KEY_BYTES));
        assert!(parse_key(&long).is_err());
    }

    #[test]
    fn roles_keep_the_registry_priority_and_drop_the_weakest() {
        let k = Key::of;
        let mut c = Classification::new(ItemKind::File);
        for role in [
            "role.config",
            "role.test",
            "role.controller",
            "role.readme",
            "role.generated",
            "role.license",
            "role.migration",
        ] {
            c.add_role(k(role));
        }
        // Seven offered, six kept: `role.license` (weakest) is gone.
        assert_eq!(
            c.roles(),
            [
                "role.controller",
                "role.migration",
                "role.test",
                "role.generated",
                "role.config",
                "role.readme"
            ]
            .map(k)
        );
        // A weaker role than all six is refused; a stronger one evicts.
        assert!(!c.add_role(k("role.resource")));
        assert!(c.add_role(k("role.service")));
        assert_eq!(c.roles()[1], k("role.service"));
        assert!(!c.roles().contains(&k("role.readme")));
        // Same input in any order gives the same roles.
        let mut d = Classification::new(ItemKind::File);
        for role in c.roles().iter().rev() {
            d.add_role(*role);
        }
        assert_eq!(c, d);
        // Only semantic keys are roles.
        assert!(!c.add_role(k("target.test")));
        assert!(!c.add_role(k("resource.file")));
        let mut s = Classification::new(ItemKind::Symbol);
        assert!(s.add_role(k("symbol.class")));
    }

    #[test]
    fn bounded_lists_refuse_past_their_size() {
        let mut c = Classification::new(ItemKind::Project);
        for i in 0..6 {
            let added = c.add_project(Key::open(i).unwrap());
            assert_eq!(added, i < MAX_PROJECT_KEYS);
        }
        assert_eq!(c.project().len(), MAX_PROJECT_KEYS);
        assert!(!c.add_modifier(Key::of("role.test")));
        assert!(c.add_modifier(Key::of("visibility.private")));
        assert!(Key::open(MAX_INTERNED_KEYS).is_none());
        assert_eq!(Key::open(5).unwrap().open_index(), Some(5));
        assert_eq!(Key::of("resource.file").open_index(), None);
        assert!(std::mem::size_of::<Classification>() <= 64);
    }

    #[test]
    fn generic_keys_cover_every_kind() {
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
                Classification::new(kind).generic(open);
            }
        }
        assert_eq!(
            Classification::new(ItemKind::Folder).generic(true),
            Key::of("resource.folder.open")
        );
    }

    #[test]
    fn classify_rules_take_one_matcher_and_a_role() {
        let rule = ClassifyRule::new(Some("Cargo.toml"), None, None, "build-manifest")
            .unwrap()
            .unwrap();
        assert_eq!(rule.matches, RuleMatch::Name("Cargo.toml".into()));
        assert_eq!(rule.role, Key::of("role.build-manifest"));
        assert!(
            ClassifyRule::new(None, Some("_test.go"), None, "test")
                .unwrap()
                .is_some()
        );
        // A role of a newer registry is ignored, not an error.
        assert_eq!(
            ClassifyRule::new(None, None, Some("stories"), "storybook"),
            Ok(None)
        );
        for (name, suffix, folder, role) in [
            (Some("a"), Some("b"), None, "test"),
            (None, None, None, "test"),
            (Some("a/b"), None, None, "test"),
            (Some(""), None, None, "test"),
            (Some(".."), None, None, "test"),
            (Some("x"), None, None, "Test"),
        ] {
            assert!(
                ClassifyRule::new(name, suffix, folder, role).is_err(),
                "{name:?} {role}"
            );
        }
        // Folder roles are not file roles.
        assert!(ClassifyRule::new(Some("x"), None, None, "folder-role.test").is_err());
    }

    #[test]
    fn badges_are_inline_and_validated() {
        assert_eq!(Badge::new("C++").unwrap().as_str(), "C++");
        assert_eq!(Badge::new("M↓").unwrap().as_str(), "M↓");
        assert!(Badge::new("RUST").is_err());
        assert!(Badge::new("").is_err());
        assert!(Badge::new("A\u{200B}").is_err());
        assert_eq!(crate::MAX_ICON_BADGE_CHARS, 3);
    }
}
