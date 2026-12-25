//! The presentation registry (PF-010, ADR 0051): what can be shown.
//!
//! Views, activities (groups of views), status items and settings sections
//! are descriptors, data only. The core says what exists; where it is, and
//! whether it is visible or focused, belongs to each frontend's layout
//! (today the stored `WorkbenchLayout`, later `ide-workbench`).
//!
//! A view is either **built in** (drawn by first-party code in each
//! frontend, chosen by id) or **declarative**: a bounded tree, table, list,
//! form, text or Markdown model that a frontend renders with its own
//! components from the result of a registered capability query. Isolated
//! views (an extension's own surface) need an enforceable boundary and are
//! refused until one exists.
//!
//! Contributed text is plain text: it is length-bounded, control
//! characters are removed, and frontends render it as text, never markup.
//! Commands named by a contribution must be registered. Safety-critical
//! chrome (trust and sharing state, AI approval, extension attribution) has
//! reserved ids that only built-ins may hold.

use std::collections::HashMap;

use ide_contracts::Origin;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Ide;
use crate::capabilities::origin_label;

/// Longest title, tooltip or cell text, in characters.
pub const MAX_TEXT: usize = 256;
/// Most rows on one page of a declarative view.
pub const MAX_ROWS: usize = 500;
/// Deepest nesting of a declarative tree (the top level is depth 1).
pub const MAX_DEPTH: usize = 8;
/// Most cells beside a row's label.
pub const MAX_CELLS: usize = 8;
/// Most actions on one row.
pub const MAX_ACTIONS: usize = 4;
/// Longest text of a text view, in bytes.
pub const MAX_VIEW_TEXT: usize = 64 * 1024;
/// Largest declarative result accepted from a capability, in bytes.
pub const MAX_DATA_BYTES: usize = 256 * 1024;
/// Most entries of each kind a single origin other than the built-ins may
/// register.
pub const MAX_PER_ORIGIN: usize = 64;

/// Invalidation kinds a declarative view may refresh on.
pub use ide_extensions::surfaces::REFRESH_KINDS;

/// Ids only built-ins may hold: the chrome that shows trust, sharing, AI
/// approval and who contributed what.
pub const RESERVED_IDS: &[&str] = &[
    "sorite.status.trust",
    "sorite.status.sharing",
    "sorite.status.ai_approval",
    "sorite.status.attribution",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Dock {
    Left,
    Right,
    Bottom,
}

/// When a view is offered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum ViewCondition {
    /// A folder is open.
    Workspace,
    /// A frontend capability or a registered capability is present.
    Capability(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewModelKind {
    Tree,
    Table,
    List,
    Form,
    Text,
    Markdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ViewContent {
    /// Drawn by first-party frontend code, selected by id.
    BuiltIn,
    /// Rendered by the frontend's own components from the capability
    /// `source`'s result.
    Declarative {
        model: ViewModelKind,
        source: String,
    },
    /// Content written in the extension's manifest (P4-035), read from
    /// there when a frontend shows it.
    Packaged { model: ViewModelKind },
    /// An extension's own surface. Refused until an enforceable boundary
    /// exists (security model).
    Isolated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewDescriptor {
    pub id: String,
    pub title: String,
    /// An icon name from the host's icon set (`[a-z0-9-]`), never a path
    /// or markup.
    pub icon: Option<String>,
    pub default_dock: Dock,
    pub when: Vec<ViewCondition>,
    pub content: ViewContent,
    /// Kinds of invalidation (their wire `kind`, such as `vcs` or
    /// `diagnostics`) after which a shown declarative view pulls its data
    /// again. `presentation` always does.
    #[serde(default)]
    pub refresh_on: Vec<String>,
    /// A registered query answering the view's badge (`{count, level}`,
    /// ADR 0080 decision 5), asked as the contributor when the window
    /// shows the view's entry and again after the invalidations in
    /// `refresh_on`; never polled.
    #[serde(default)]
    pub badge: Option<String>,
    pub origin: Origin,
}

/// A view's badge: a count and how much it matters. There is no level
/// for trust, sharing or approvals: those are reserved chrome, and an
/// answer naming one is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewBadge {
    pub count: u32,
    pub level: BadgeLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BadgeLevel {
    Info,
    Warning,
    Error,
}

/// Levels a badge answer may not use: they would imitate reserved chrome.
pub const RESERVED_BADGE_LEVELS: &[&str] = &["approval", "trust", "sharing", "attribution"];
/// Largest badge answer, in bytes.
pub const MAX_BADGE_BYTES: usize = 256;

/// The state of a view's requested badge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadgeData {
    Pending,
    /// `None`: nothing to show (a count of zero).
    Ready(Option<ViewBadge>),
    Failed(String),
}

/// Read a badge query's answer: `{"count": n, "level": "info" | "warning"
/// | "error"}`; a count of zero shows nothing.
pub fn badge_from_result(content: &str) -> Result<Option<ViewBadge>, String> {
    if content.len() > MAX_BADGE_BYTES {
        return Err("the badge answer is too large".into());
    }
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(content) else {
        return Err("the badge answer is not an object".into());
    };
    let count = map
        .get("count")
        .and_then(Value::as_u64)
        .ok_or("the badge has no whole `count`")?;
    let level = match map.get("level").and_then(Value::as_str) {
        None | Some("info") => BadgeLevel::Info,
        Some("warning") => BadgeLevel::Warning,
        Some("error") => BadgeLevel::Error,
        Some(l) if RESERVED_BADGE_LEVELS.contains(&l) => {
            return Err(format!("the badge level `{l}` is reserved"));
        }
        Some(l) => return Err(format!("unknown badge level `{}`", plain_text(l))),
    };
    Ok((count > 0).then(|| ViewBadge {
        count: u32::try_from(count).unwrap_or(u32::MAX),
        level,
    }))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityDescriptor {
    pub id: String,
    pub title: String,
    pub views: Vec<String>,
    pub origin: Origin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Right,
}

/// Where a status item's text comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum StatusText {
    /// Computed by first-party frontend code.
    BuiltIn,
    /// The result of a registered capability query, after the item's
    /// `label` when it has one.
    Capability(String),
    /// The item's `label` alone.
    Fixed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusItemDescriptor {
    pub id: String,
    pub side: Side,
    /// Items on one side are drawn left to right by ascending priority,
    /// then by id.
    pub priority: i32,
    /// Run when the item is clicked; must be registered.
    pub command: Option<String>,
    pub text: StatusText,
    /// Plain text: what the item says, or what comes before its answer.
    #[serde(default)]
    pub label: Option<String>,
    /// Kinds of invalidation after which a shown item asks again, as for
    /// [`ViewDescriptor::refresh_on`].
    #[serde(default)]
    pub refresh_on: Vec<String>,
    /// Plain text shown on hover.
    #[serde(default)]
    pub tooltip: Option<String>,
    pub origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSectionDescriptor {
    pub id: String,
    pub title: String,
    pub origin: Origin,
}

/// How many instances of a tab type may be open at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TabInstances {
    /// One instance per window; opening it again shows the open one.
    Single,
    /// Up to `max` instances (at most [`MAX_TAB_INSTANCES`]).
    Many { max: u32 },
}

/// A kind of editor-area tab that is not a file (ADR 0080): a conversation,
/// an inspector, a report. It splits, moves, pins, closes and restores like
/// a file tab; what it shows is drawn by first-party code chosen by id
/// (built in) or rendered from a registered query (declarative). Each open
/// tab is an *instance*, named by a token the owning service gives (plain
/// text, at most [`MAX_TAB_TOKEN`] bytes); the service says the instance's
/// title, icon and unsaved state through the `describe` query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabTypeDescriptor {
    pub id: String,
    /// The type's name, for menus and placeholders.
    pub title: String,
    /// An icon name from the host's icon set.
    pub icon: Option<String>,
    pub content: ViewContent,
    pub instances: TabInstances,
    /// A registered query answering `{"instance": token}` with
    /// `{"title", "icon"?, "dirty"?, "closeReason"?}`. Without one, the
    /// tab shows the type's title.
    #[serde(default)]
    pub describe: Option<String>,
    /// Whether open instances are restored with the layout (P4-010 stores
    /// the type id and token; nothing else).
    #[serde(default)]
    pub restore: bool,
    /// Whether closing asks first. It asks only when the service gives a
    /// reason (`closeReason`); closing never cancels the service's work.
    #[serde(default)]
    pub confirm_close: bool,
    pub origin: Origin,
}

/// Most instances of one tab type open at once.
pub const MAX_TAB_INSTANCES: u32 = 32;
/// Longest instance token, in bytes.
pub const MAX_TAB_TOKEN: usize = 128;
/// Largest `describe` answer accepted, in bytes.
pub const MAX_TAB_INFO_BYTES: usize = 4 * 1024;

/// What the owning service says about one open instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabInfo {
    pub title: String,
    pub icon: Option<String>,
    pub dirty: bool,
    /// Why closing should be confirmed (only for types with
    /// `confirm_close`).
    pub close_reason: Option<String>,
}

/// The state of a requested [`TabInfo`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabInfoData {
    Pending,
    Ready(TabInfo),
    Failed(String),
}

/// Whether `token` can name a tab instance: plain text, bounded.
pub fn valid_tab_token(token: &str) -> bool {
    token.len() <= MAX_TAB_TOKEN && !token.chars().any(char::is_control)
}

/// Parse a `describe` answer.
pub fn tab_info_from_result(content: &str, confirm_close: bool) -> Result<TabInfo, String> {
    if content.len() > MAX_TAB_INFO_BYTES {
        return Err(format!(
            "the tab's description is larger than {} KiB",
            MAX_TAB_INFO_BYTES / 1024
        ));
    }
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(content) else {
        return Err("the tab's description is not an object".into());
    };
    let text = |key: &str| -> Result<Option<String>, String> {
        match map.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(t)) => Ok(Some(plain_text(t))),
            Some(_) => Err(format!("the tab's `{key}` is not text")),
        }
    };
    let title = text("title")?
        .filter(|t| !t.trim().is_empty())
        .ok_or("the tab's description has no `title`")?;
    let icon = text("icon")?.filter(|i| valid_icon(i));
    let dirty = match map.get("dirty") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("the tab's `dirty` is not true or false".into()),
    };
    let close_reason = text("closeReason")?.filter(|r| confirm_close && !r.trim().is_empty());
    Ok(TabInfo {
        title,
        icon,
        dirty,
        close_reason,
    })
}

/// Why a registration was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PresentationError {
    #[error("`{id}` from {new} is already registered by {existing}")]
    Duplicate {
        id: String,
        existing: String,
        new: String,
    },
    #[error("`{id}` is reserved for Sorite's own interface")]
    Reserved { id: String },
    #[error("`{id}`: {why}")]
    Invalid { id: String, why: String },
    #[error("{origin} has registered the most entries it may")]
    TooMany { origin: String },
    #[error("`{id}` is not registered by {origin}")]
    NotOwner { id: String, origin: String },
}

/// Everything that can be shown, by kind, in registration order.
#[derive(Debug, Default)]
pub struct PresentationRegistry {
    views: Vec<ViewDescriptor>,
    tab_types: Vec<TabTypeDescriptor>,
    activities: Vec<ActivityDescriptor>,
    status: Vec<StatusItemDescriptor>,
    settings: Vec<SettingsSectionDescriptor>,
    /// Id -> owning origin, across all kinds (one namespace).
    owners: HashMap<String, Origin>,
    /// Ids that were removed, with the origin that owned them. Only that
    /// origin may register the id again, so an id never names two
    /// different things and frontends can tell a removal from a rename.
    retired: HashMap<String, Origin>,
}

/// The state of a declarative view's requested page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "camelCase")]
pub enum ViewData {
    Pending,
    Ready(TreePage),
    Failed(String),
}

/// The state of a status item's requested text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "camelCase")]
pub enum StatusData {
    Pending,
    Ready {
        text: String,
        tooltip: Option<String>,
    },
    Failed(String),
}

/// One registration of any kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Presentation {
    View(ViewDescriptor),
    TabType(TabTypeDescriptor),
    Activity(ActivityDescriptor),
    StatusItem(StatusItemDescriptor),
    SettingsSection(SettingsSectionDescriptor),
}

impl Presentation {
    pub fn id(&self) -> &str {
        match self {
            Presentation::View(v) => &v.id,
            Presentation::TabType(t) => &t.id,
            Presentation::Activity(a) => &a.id,
            Presentation::StatusItem(s) => &s.id,
            Presentation::SettingsSection(s) => &s.id,
        }
    }

    fn origin(&self) -> &Origin {
        match self {
            Presentation::View(v) => &v.origin,
            Presentation::TabType(t) => &t.origin,
            Presentation::Activity(a) => &a.origin,
            Presentation::StatusItem(s) => &s.origin,
            Presentation::SettingsSection(s) => &s.origin,
        }
    }
}

fn valid_id(id: &str, origin: &Origin) -> bool {
    let plain = !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-/".contains(&b));
    match origin {
        // Built-in view ids are the short ids frontends already use.
        Origin::BuiltIn => plain,
        // Contributions are namespaced by the extension.
        Origin::Extension { id: ext } => plain && id.starts_with(&format!("{ext}/")),
        _ => plain && id.contains('/'),
    }
}

fn known_kinds(kinds: &[String]) -> bool {
    kinds.len() <= REFRESH_KINDS.len() && kinds.iter().all(|k| REFRESH_KINDS.contains(&k.as_str()))
}

fn status_order(item: &StatusItemDescriptor) -> (Side, i32, &str) {
    (item.side, item.priority, &item.id)
}

fn valid_icon(icon: &str) -> bool {
    !icon.is_empty()
        && icon.len() <= 48
        && icon
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Plain text: control characters removed, at most [`MAX_TEXT`] chars.
pub fn plain_text(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect()
}

/// Plain text that keeps its line breaks and tabs: other control
/// characters removed, at most [`MAX_VIEW_TEXT`] bytes.
pub fn plain_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(MAX_VIEW_TEXT));
    for c in text.chars() {
        if out.len() + c.len_utf8() > MAX_VIEW_TEXT {
            break;
        }
        if !c.is_control() || matches!(c, '\n' | '\t') {
            out.push(c);
        }
    }
    out
}

impl PresentationRegistry {
    /// The first-party entries, with the ids frontends already use.
    pub(crate) fn builtin() -> Self {
        let mut registry = Self::default();
        for entry in builtin_entries() {
            let id = entry.id().to_owned();
            if let Err(err) = registry.add(entry, &|_| true, &|_| true) {
                debug_assert!(false, "built-in presentation {id}: {err}");
            }
        }
        registry
    }

    pub fn views(&self) -> &[ViewDescriptor] {
        &self.views
    }

    /// Contributed editor-area tab types (ADR 0080).
    pub fn tab_types(&self) -> &[TabTypeDescriptor] {
        &self.tab_types
    }

    pub fn tab_type(&self, id: &str) -> Option<&TabTypeDescriptor> {
        self.tab_types.iter().find(|t| t.id == id)
    }

    /// Every id `origin` registered, of any kind.
    pub fn ids_of(&self, origin: &Origin) -> Vec<String> {
        let mut ids: Vec<String> = self
            .owners
            .iter()
            .filter(|(_, o)| *o == origin)
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort();
        ids
    }

    pub fn activities(&self) -> &[ActivityDescriptor] {
        &self.activities
    }

    pub fn status_items(&self) -> &[StatusItemDescriptor] {
        &self.status
    }

    pub fn status_item(&self, id: &str) -> Option<&StatusItemDescriptor> {
        self.status.iter().find(|s| s.id == id)
    }

    pub fn settings_sections(&self) -> &[SettingsSectionDescriptor] {
        &self.settings
    }

    /// Heap bytes the descriptors hold, counted from capacities (an
    /// estimate: allocator overhead and the hash maps' control bytes are
    /// left out). Used by the advisory memory example.
    pub fn heap_bytes(&self) -> usize {
        use std::mem::size_of;
        let s = |x: &String| x.capacity();
        let origin = |o: &Origin| match o {
            Origin::Extension { id } => id.as_str().len(),
            _ => 0,
        };
        let views: usize = self
            .views
            .iter()
            .map(|v| {
                s(&v.id)
                    + s(&v.title)
                    + v.icon.as_ref().map_or(0, s)
                    + v.when.capacity() * size_of::<ViewCondition>()
                    + v.refresh_on.iter().map(s).sum::<usize>()
                    + v.refresh_on.capacity() * size_of::<String>()
                    + v.badge.as_ref().map_or(0, s)
                    + match &v.content {
                        ViewContent::Declarative { source, .. } => s(source),
                        _ => 0,
                    }
                    + origin(&v.origin)
            })
            .sum();
        let tabs: usize = self
            .tab_types
            .iter()
            .map(|t| {
                s(&t.id)
                    + s(&t.title)
                    + t.icon.as_ref().map_or(0, s)
                    + t.describe.as_ref().map_or(0, s)
                    + match &t.content {
                        ViewContent::Declarative { source, .. } => s(source),
                        _ => 0,
                    }
                    + origin(&t.origin)
            })
            .sum();
        let activities: usize = self
            .activities
            .iter()
            .map(|a| s(&a.id) + s(&a.title) + a.views.iter().map(s).sum::<usize>())
            .sum();
        let status: usize = self
            .status
            .iter()
            .map(|x| s(&x.id) + x.command.as_ref().map_or(0, s) + x.tooltip.as_ref().map_or(0, s))
            .sum();
        let keys: usize = self.owners.keys().chain(self.retired.keys()).map(s).sum();
        views
            + tabs
            + activities
            + status
            + keys
            + self.views.capacity() * size_of::<ViewDescriptor>()
            + self.tab_types.capacity() * size_of::<TabTypeDescriptor>()
            + self.activities.capacity() * size_of::<ActivityDescriptor>()
            + self.status.capacity() * size_of::<StatusItemDescriptor>()
            + self.settings.capacity() * size_of::<SettingsSectionDescriptor>()
            + (self.owners.capacity() + self.retired.capacity())
                * (size_of::<String>() + size_of::<Origin>())
    }

    pub fn view(&self, id: &str) -> Option<&ViewDescriptor> {
        self.views.iter().find(|v| v.id == id)
    }

    /// The entry registered as `id`, whatever its kind.
    pub fn entry(&self, id: &str) -> Option<Presentation> {
        (self.view(id).cloned().map(Presentation::View))
            .or_else(|| self.tab_type(id).cloned().map(Presentation::TabType))
            .or_else(|| self.status_item(id).cloned().map(Presentation::StatusItem))
            .or_else(|| {
                let a = self.activities.iter().find(|a| a.id == id)?;
                Some(Presentation::Activity(a.clone()))
            })
            .or_else(|| {
                let s = self.settings.iter().find(|s| s.id == id)?;
                Some(Presentation::SettingsSection(s.clone()))
            })
    }

    /// Validate and add one entry. `command` and `capability` say whether
    /// a named command or query capability is registered.
    pub(crate) fn add(
        &mut self,
        entry: Presentation,
        command: &dyn Fn(&str) -> bool,
        capability: &dyn Fn(&str) -> bool,
    ) -> Result<(), PresentationError> {
        let id = entry.id().to_owned();
        let origin = entry.origin().clone();
        let invalid = |why: &str| PresentationError::Invalid {
            id: id.clone(),
            why: why.to_owned(),
        };
        if origin != Origin::BuiltIn && RESERVED_IDS.contains(&id.as_str()) {
            return Err(PresentationError::Reserved { id });
        }
        if !valid_id(&id, &origin) {
            return Err(invalid(
                "ids are lowercase, and a contribution's id starts with its extension id and `/`",
            ));
        }
        if let Some(previous) = self.retired.get(&id)
            && *previous != origin
        {
            return Err(PresentationError::Duplicate {
                id,
                existing: format!("{} (removed)", origin_label(previous)),
                new: origin_label(&origin),
            });
        }
        if let Some(existing) = self.owners.get(&id) {
            return Err(PresentationError::Duplicate {
                id,
                existing: origin_label(existing),
                new: origin_label(&origin),
            });
        }
        if origin != Origin::BuiltIn
            && self.owners.values().filter(|o| **o == origin).count() >= MAX_PER_ORIGIN
        {
            return Err(PresentationError::TooMany {
                origin: origin_label(&origin),
            });
        }
        let title_ok = |t: &str| !t.trim().is_empty() && plain_text(t) == t;
        match &entry {
            Presentation::View(v) => {
                if !title_ok(&v.title) {
                    return Err(invalid("a title is plain text of at most 256 characters"));
                }
                if !known_kinds(&v.refresh_on) {
                    return Err(invalid("it refreshes on an unknown invalidation"));
                }
                if v.icon.as_deref().is_some_and(|i| !valid_icon(i)) {
                    return Err(invalid("an icon is a name from the host's icon set"));
                }
                if v.badge.as_deref().is_some_and(|b| !capability(b)) {
                    return Err(invalid("its badge is not a registered query"));
                }
                match &v.content {
                    ViewContent::BuiltIn if origin != Origin::BuiltIn => {
                        return Err(invalid("only Sorite draws built-in views"));
                    }
                    ViewContent::Isolated => {
                        return Err(invalid(
                            "isolated views need an enforceable boundary, which this build does not have",
                        ));
                    }
                    ViewContent::Declarative { source, .. } if !capability(source) => {
                        return Err(invalid("its data source is not a registered query"));
                    }
                    _ => {}
                }
            }
            Presentation::TabType(t) => {
                if !title_ok(&t.title) {
                    return Err(invalid("a title is plain text of at most 256 characters"));
                }
                if t.icon.as_deref().is_some_and(|i| !valid_icon(i)) {
                    return Err(invalid("an icon is a name from the host's icon set"));
                }
                if let TabInstances::Many { max } = t.instances
                    && !(1..=MAX_TAB_INSTANCES).contains(&max)
                {
                    return Err(invalid("a tab type allows 1 to 32 open instances"));
                }
                if t.describe.as_deref().is_some_and(|d| !capability(d)) {
                    return Err(invalid("its describe source is not a registered query"));
                }
                match &t.content {
                    ViewContent::BuiltIn if origin != Origin::BuiltIn => {
                        return Err(invalid("only Sorite draws built-in tabs"));
                    }
                    ViewContent::Isolated => {
                        return Err(invalid(
                            "isolated tabs need an enforceable boundary, which this build does not have",
                        ));
                    }
                    ViewContent::Declarative { source, .. } if !capability(source) => {
                        return Err(invalid("its data source is not a registered query"));
                    }
                    _ => {}
                }
            }
            Presentation::Activity(a) => {
                if !title_ok(&a.title) {
                    return Err(invalid("a title is plain text of at most 256 characters"));
                }
                if let Some(missing) = a.views.iter().find(|v| self.view(v).is_none()) {
                    return Err(invalid(&format!("view `{missing}` is not registered")));
                }
            }
            Presentation::StatusItem(s) => {
                if s.tooltip.as_deref().is_some_and(|t| plain_text(t) != t) {
                    return Err(invalid("a tooltip is plain text of at most 256 characters"));
                }
                if s.label.as_deref().is_some_and(|l| !title_ok(l)) {
                    return Err(invalid("a label is plain text of at most 256 characters"));
                }
                if !known_kinds(&s.refresh_on) {
                    return Err(invalid("it refreshes on an unknown invalidation"));
                }
                if s.command.as_deref().is_some_and(|c| !command(c)) {
                    return Err(invalid("its command is not registered"));
                }
                match &s.text {
                    StatusText::BuiltIn if origin != Origin::BuiltIn => {
                        return Err(invalid("only Sorite computes built-in status text"));
                    }
                    StatusText::Fixed if s.label.is_none() => {
                        return Err(invalid("it has no text"));
                    }
                    StatusText::Capability(source) if !capability(source) => {
                        return Err(invalid("its text source is not a registered query"));
                    }
                    _ => {}
                }
            }
            Presentation::SettingsSection(s) => {
                if !title_ok(&s.title) {
                    return Err(invalid("a title is plain text of at most 256 characters"));
                }
            }
        }
        self.retired.remove(&id);
        self.owners.insert(id, origin);
        match entry {
            Presentation::View(v) => self.views.push(v),
            Presentation::TabType(t) => self.tab_types.push(t),
            Presentation::Activity(a) => self.activities.push(a),
            Presentation::StatusItem(s) => {
                // Stable order for every frontend: side, then ascending
                // priority, then id.
                let at = self
                    .status
                    .partition_point(|x| status_order(x) <= status_order(&s));
                self.status.insert(at, s);
            }
            Presentation::SettingsSection(s) => self.settings.push(s),
        }
        Ok(())
    }

    /// Remove `id`; only its own origin may, and built-ins stay.
    pub(crate) fn remove(&mut self, id: &str, origin: &Origin) -> Result<(), PresentationError> {
        match self.owners.get(id) {
            Some(owner) if owner == origin && *owner != Origin::BuiltIn => {}
            _ => {
                return Err(PresentationError::NotOwner {
                    id: id.to_owned(),
                    origin: origin_label(origin),
                });
            }
        }
        if let Some(owner) = self.owners.remove(id) {
            self.retired.insert(id.to_owned(), owner);
        }
        self.drop_entry(id);
        Ok(())
    }

    /// Remove a first-party entry a core feature registers only while it
    /// is on (the AI workbench, AW-004). Built-in entries of the table
    /// are never passed here.
    pub(crate) fn remove_first_party(&mut self, id: &str) -> bool {
        if self.owners.get(id) != Some(&Origin::BuiltIn) {
            return false;
        }
        self.owners.remove(id);
        self.drop_entry(id);
        true
    }

    fn drop_entry(&mut self, id: &str) {
        self.views.retain(|v| v.id != id);
        self.tab_types.retain(|t| t.id != id);
        self.status.retain(|s| s.id != id);
        self.settings.retain(|s| s.id != id);
        self.activities.retain(|a| a.id != id);
        for activity in &mut self.activities {
            activity.views.retain(|v| v != id);
        }
    }
}

fn builtin_entries() -> Vec<Presentation> {
    use Dock::{Bottom, Left, Right};
    let view = |id: &str, title: &str, dock: Dock, when: Vec<ViewCondition>| {
        Presentation::View(ViewDescriptor {
            id: id.into(),
            title: title.into(),
            icon: Some(id.into()),
            default_dock: dock,
            when,
            content: ViewContent::BuiltIn,
            refresh_on: Vec::new(),
            badge: None,
            origin: Origin::BuiltIn,
        })
    };
    let ws = || vec![ViewCondition::Workspace];
    let cap = |c: &str| vec![ViewCondition::Capability(c.into())];
    let mut all = vec![
        view("explorer", "Explorer", Left, ws()),
        view("search", "Search", Left, ws()),
        view("debug", "Run and Debug", Left, ws()),
        view("history", "Local History", Left, cap("localHistory")),
        // Offered by a frontend once a project has a tests provider
        // (Phase 3 026).
        view("tests", "Tests", Left, cap("tests")),
        view("outline", "Outline", Left, Vec::new()),
        view(
            "toolchains",
            "Development Environment",
            Left,
            cap("developmentEnvironment"),
        ),
        view("ai", "AI", Right, cap("ai")),
        view("preview", "Markdown Preview", Right, cap("markdownPreview")),
        // The dependency graph (Phase 3 028), offered once a project has a
        // dependencies provider; its packages also appear as nodes of the
        // project tool window (unified UI U7, U11).
        view("dependencies", "Dependencies", Right, cap("dependencies")),
        // What Sorite and its processes use, with owner controls (Phase 3
        // 030). Always offered; frontends keep it hidden until opened
        // (unified UI U11), and it samples only while shown.
        view("resources", "Resources", Right, Vec::new()),
        // Requests sent from .http files and the environments they use
        // (Phase 3 034); requests are edited as documents and responses
        // open beside them (unified UI U11).
        view("http", "HTTP Requests", Right, Vec::new()),
        // Project pages, symbol and package documentation (Phase 3 034).
        view("documentation", "Documentation", Right, Vec::new()),
        // Pull requests (GitHub) and merge requests (GitLab) of the open
        // repositories (Phase 3 037); shown as a section of the version
        // control tool window (unified UI U10).
        view(
            "changerequests",
            "Pull and Merge Requests",
            Left,
            Vec::new(),
        ),
        // The Problems badge counts errors and warnings (AW-003).
        match view("problems", "Problems", Bottom, Vec::new()) {
            Presentation::View(mut v) => {
                v.badge = Some("sorite.problem_counts".into());
                v.refresh_on = vec!["diagnostics".into()];
                Presentation::View(v)
            }
            other => other,
        },
        view("locations", "References", Bottom, Vec::new()),
        view("tasks", "Tasks", Bottom, ws()),
        view("terminal", "Terminal", Bottom, ws()),
        view("output", "Output", Bottom, Vec::new()),
        // Profiles and benchmark runs (Phase 3 031); flame graphs and
        // comparisons open as editor tabs (unified UI).
        view("profiler", "Profiler", Bottom, ws()),
    ];
    let activity = |id: &str, title: &str, views: &[&str]| {
        Presentation::Activity(ActivityDescriptor {
            id: id.into(),
            title: title.into(),
            views: views.iter().map(|v| (*v).to_owned()).collect(),
            origin: Origin::BuiltIn,
        })
    };
    all.push(activity(
        "sorite.activity.primary",
        "Primary side bar",
        &[
            "explorer",
            "search",
            "debug",
            "history",
            "tests",
            "outline",
            "toolchains",
            "changerequests",
        ],
    ));
    all.push(activity(
        "sorite.activity.secondary",
        "Secondary side bar",
        &[
            "ai",
            "preview",
            "dependencies",
            "resources",
            "http",
            "documentation",
        ],
    ));
    all.push(activity(
        "sorite.activity.panel",
        "Panel",
        &[
            "problems",
            "locations",
            "tasks",
            "terminal",
            "output",
            "profiler",
        ],
    ));
    // Clicking an item runs its command (Phase 3 035): the same command
    // the palette and menus run.
    let status = |id: &str, side: Side, priority: i32| {
        use crate::commands::ids;
        let command = match id {
            "sorite.status.trust" | "sorite.status.sharing" => Some(ids::SHOW_TRUST),
            "sorite.status.vcs" => Some(ids::SWITCH_BRANCH),
            "sorite.status.caret" => Some(ids::GO_TO_LINE),
            "sorite.status.language" => Some(ids::CHANGE_LANGUAGE),
            "sorite.status.language_service" => Some(ids::LANGUAGE_STATUS),
            "sorite.status.indent" => Some(ids::CHANGE_INDENTATION),
            "sorite.status.eol" => Some(ids::CHANGE_LINE_ENDINGS),
            "sorite.status.activity" => Some(ids::SHOW_ACTIVITY),
            "sorite.status.indexing" => Some(ids::PAUSE_INDEXING),
            "sorite.status.power_save" => Some(ids::TOGGLE_POWER_SAVE),
            "sorite.status.ai" => Some(ids::AI_CHAT),
            _ => None,
        };
        Presentation::StatusItem(StatusItemDescriptor {
            id: id.into(),
            side,
            priority,
            command: command.map(str::to_owned),
            text: StatusText::BuiltIn,
            label: None,
            refresh_on: Vec::new(),
            tooltip: None,
            origin: Origin::BuiltIn,
        })
    };
    for (i, id) in [
        "sorite.status.trust",
        "sorite.status.sharing",
        "sorite.status.profile",
        "sorite.status.vcs",
    ]
    .iter()
    .enumerate()
    {
        all.push(status(id, Side::Left, 10 * i as i32));
    }
    // The selected run configuration and its running sessions (018);
    // clicking picks another.
    all.push(Presentation::StatusItem(StatusItemDescriptor {
        id: "sorite.status.run".into(),
        side: Side::Left,
        priority: 40,
        command: Some(crate::commands::ids::SELECT_CONFIGURATION.into()),
        text: StatusText::BuiltIn,
        label: None,
        refresh_on: Vec::new(),
        tooltip: None,
        origin: Origin::BuiltIn,
    }));
    // Continuous testing (Phase 3 027, P2): shown only while it is on and
    // running or waiting; clicking pauses or resumes it.
    all.push(Presentation::StatusItem(StatusItemDescriptor {
        id: "sorite.status.tests".into(),
        side: Side::Left,
        priority: 50,
        command: Some(crate::commands::ids::TEST_PAUSE_CONTINUOUS.into()),
        text: StatusText::BuiltIn,
        label: None,
        refresh_on: Vec::new(),
        tooltip: None,
        origin: Origin::BuiltIn,
    }));
    for (i, id) in [
        "sorite.status.caret",
        "sorite.status.indent",
        "sorite.status.encoding",
        "sorite.status.eol",
        "sorite.status.language",
        "sorite.status.language_service",
        "sorite.status.generated",
        "sorite.status.editing",
        "sorite.status.schema",
        "sorite.status.saved",
        "sorite.status.revision",
        "sorite.status.sync",
        "sorite.status.indexing",
        "sorite.status.power_save",
        "sorite.status.activity",
        "sorite.status.ai",
    ]
    .iter()
    .enumerate()
    {
        all.push(status(id, Side::Right, 10 * i as i32));
    }
    all
}

// ---- declarative view data ----------------------------------------------------------

/// One typed cell. Every string is plain text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Cell {
    Text(String),
    Number(f64),
    Badge(String),
    Icon(String),
    /// A workspace-relative path, shown as text.
    Path(String),
    /// Milliseconds since the Unix epoch.
    Timestamp(i64),
}

/// A registered command with arguments, run when the person picks it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowAction {
    pub title: String,
    pub command: String,
    #[serde(default)]
    pub args: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeRow {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub cells: Vec<Cell>,
    #[serde(default)]
    pub actions: Vec<RowAction>,
    #[serde(default)]
    pub children: Vec<TreeRow>,
}

/// One page of a declarative tree, as the frontend receives it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreePage {
    pub rows: Vec<TreeRow>,
    /// The cursor for the next page, when there is one.
    #[serde(default)]
    pub next: Option<String>,
    /// A table's headings, the label's column first.
    #[serde(default)]
    pub columns: Vec<String>,
    /// The content of a text view; line breaks are kept.
    #[serde(default)]
    pub text: Option<String>,
    /// Something was cut or dropped to fit the bounds.
    #[serde(default)]
    pub truncated: bool,
    /// Who supplied the data, shown by the host beside the view.
    #[serde(default)]
    pub attribution: String,
}

/// Bound and clean a tree page from an untrusted source: rows, depth,
/// cells, actions and text are cut to the limits; actions naming an
/// unregistered command are dropped. Anything cut sets `truncated`.
pub fn sanitize_tree(mut page: TreePage, command: &dyn Fn(&str) -> bool) -> TreePage {
    let mut budget = MAX_ROWS;
    let mut cut = false;
    fn row(
        mut r: TreeRow,
        depth: usize,
        budget: &mut usize,
        cut: &mut bool,
        command: &dyn Fn(&str) -> bool,
    ) -> TreeRow {
        *budget -= 1;
        let clean = |s: &str, cut: &mut bool| {
            let t = plain_text(s);
            if t != s {
                *cut = true;
            }
            t
        };
        r.id = clean(&r.id, cut);
        r.label = clean(&r.label, cut);
        if r.cells.len() > MAX_CELLS {
            r.cells.truncate(MAX_CELLS);
            *cut = true;
        }
        for c in &mut r.cells {
            match c {
                Cell::Text(s) | Cell::Badge(s) | Cell::Path(s) => *s = clean(s, cut),
                Cell::Icon(s) => {
                    if !valid_icon(s) {
                        *s = "unknown".into();
                        *cut = true;
                    }
                }
                Cell::Number(n) if !n.is_finite() => {
                    *n = 0.0;
                    *cut = true;
                }
                _ => {}
            }
        }
        let before = r.actions.len();
        r.actions.retain(|a| command(&a.command));
        r.actions.truncate(MAX_ACTIONS);
        if r.actions.len() != before {
            *cut = true;
        }
        for a in &mut r.actions {
            a.title = clean(&a.title, cut);
            if a.args.to_string().len() > 4096 {
                a.args = Value::Null;
                *cut = true;
            }
        }
        let children = std::mem::take(&mut r.children);
        if depth >= MAX_DEPTH {
            *cut |= !children.is_empty();
        } else {
            for child in children {
                if *budget == 0 {
                    *cut = true;
                    break;
                }
                r.children.push(row(child, depth + 1, budget, cut, command));
            }
        }
        r
    }
    let rows = std::mem::take(&mut page.rows);
    for r in rows {
        if budget == 0 {
            cut = true;
            break;
        }
        page.rows.push(row(r, 1, &mut budget, &mut cut, command));
    }
    if page.columns.len() > MAX_CELLS + 1 {
        page.columns.truncate(MAX_CELLS + 1);
        cut = true;
    }
    for column in &mut page.columns {
        let clean = plain_text(column);
        cut |= clean != *column;
        *column = clean;
    }
    if let Some(text) = &page.text {
        let clean = plain_lines(text);
        cut |= clean != *text;
        page.text = Some(clean);
    }
    if let Some(next) = &page.next {
        let clean = plain_text(next);
        cut |= clean != *next;
        page.next = Some(clean);
    }
    page.truncated |= cut;
    page
}

/// Who a contribution's queries run as: the person for Sorite's own
/// entries, the extension for an extension's, and the adapter's extension
/// for an entry reached through an adapter. `None` when there is no such
/// identity, and then nothing is called. Frontends use the same rule for
/// any contributed query they run (status item text, for example).
///
/// An extension caller is its installation as the host identified it
/// (`install_of`, PF-013). An id no installation is enabled under gets an
/// identity that holds no grants, so it is refused rather than run as
/// someone else.
pub fn contributor_caller(
    origin: &Origin,
    install_of: impl Fn(&ide_contracts::ExtensionId) -> Option<ide_contracts::InstallId>,
) -> Option<ide_contracts::Caller> {
    let extension = |id: ide_contracts::ExtensionId| {
        let install =
            install_of(&id).unwrap_or_else(|| ide_contracts::InstallId::new(NOT_INSTALLED, id));
        ide_contracts::Caller::Extension(install)
    };
    match origin {
        Origin::BuiltIn => Some(ide_contracts::Caller::User),
        Origin::Extension { id } => Some(extension(id.clone())),
        Origin::External { adapter, .. } => ide_contracts::ExtensionId::parse(adapter.extension())
            .ok()
            .map(extension),
        _ => None,
    }
}

/// The installation key of an extension id that is not installed (holds
/// no grants).
pub const NOT_INSTALLED: &str = "not-installed";

/// How a query's answer is read; `None` for content that is a page already.
fn query_model(content: &ViewContent) -> Option<ViewModelKind> {
    match content {
        ViewContent::Declarative { model, .. } => Some(*model),
        _ => None,
    }
}

/// Largest status item answer accepted, in bytes.
pub const MAX_STATUS_BYTES: usize = 4 * 1024;

/// Parse a capability result as a status item's text: `{"text": ..,
/// "tooltip": ..}`, a JSON string, or the content as plain text. Both are
/// made [`plain_text`].
pub fn status_from_result(content: &str) -> Result<(String, Option<String>), String> {
    if content.len() > MAX_STATUS_BYTES {
        return Err(format!(
            "the status text is larger than {} KiB",
            MAX_STATUS_BYTES / 1024
        ));
    }
    match serde_json::from_str::<Value>(content) {
        Ok(Value::Object(map)) => {
            // A badge query's `{count, level}` reads as its count.
            let count = map
                .get("count")
                .and_then(Value::as_u64)
                .map(|c| c.to_string());
            let text = map
                .get("text")
                .and_then(Value::as_str)
                .or(count.as_deref())
                .ok_or("the status answer has no `text`")?;
            let tooltip = match map.get("tooltip") {
                None | Some(Value::Null) => None,
                Some(Value::String(t)) => Some(plain_text(t)),
                Some(_) => return Err("the status answer's `tooltip` is not text".into()),
            };
            Ok((plain_text(text), tooltip))
        }
        Ok(Value::String(text)) => Ok((plain_text(&text), None)),
        Ok(_) => Err("the status answer is not text".into()),
        Err(_) => Ok((plain_text(content), None)),
    }
}

/// A query's answer as a text page.
pub fn text_page(content: &str, attribution: String) -> TreePage {
    let page = TreePage {
        rows: Vec::new(),
        next: None,
        columns: Vec::new(),
        text: Some(content.to_owned()),
        truncated: false,
        attribution,
    };
    sanitize_tree(page, &|_| false)
}

/// Parse a capability result as a tree page and bound it.
pub fn tree_from_result(
    content: &str,
    attribution: String,
    command: &dyn Fn(&str) -> bool,
) -> Result<TreePage, String> {
    if content.len() > MAX_DATA_BYTES {
        return Err(format!(
            "the view's data is larger than {} KiB",
            MAX_DATA_BYTES / 1024
        ));
    }
    let mut page: TreePage =
        serde_json::from_str(content).map_err(|e| format!("the view's data is not a tree: {e}"))?;
    page.attribution = attribution;
    Ok(sanitize_tree(page, command))
}

impl Ide {
    /// What can be shown.
    pub fn presentation(&self) -> &PresentationRegistry {
        &self.presentation
    }

    /// Register a view, activity, status item or settings section. Marks
    /// `Registry{Presentation}`.
    pub fn register_presentation(&mut self, entry: Presentation) -> Result<(), PresentationError> {
        let commands = &self.commands;
        let capabilities = &self.capabilities.registry;
        let command = |id: &str| commands.get(id).is_some();
        let capability = |id: &str| {
            capabilities
                .get(id)
                .is_some_and(|c| matches!(c.descriptor.class, ide_contracts::AccessClass::Query(_)))
        };
        self.presentation.add(entry, &command, &capability)?;
        self.mark(crate::invalidations::Invalidation::Registry {
            registry: crate::invalidations::RegistryKind::Presentation,
        });
        Ok(())
    }

    /// Remove an entry `origin` registered. Marks `Registry{Presentation}`
    /// (the list changed) and `Presentation` (shown declarative data may
    /// name what was removed, so it is pulled again).
    pub fn unregister_presentation(
        &mut self,
        id: &str,
        origin: &Origin,
    ) -> Result<(), PresentationError> {
        self.presentation.remove(id, origin)?;
        self.mark(crate::invalidations::Invalidation::Registry {
            registry: crate::invalidations::RegistryKind::Presentation,
        });
        self.mark(crate::invalidations::Invalidation::Presentation);
        Ok(())
    }

    /// Remove a first-party entry a core feature registered while it was
    /// on. Marks as [`Ide::unregister_presentation`] does.
    pub(crate) fn unregister_first_party_presentation(&mut self, id: &str) {
        if self.presentation.remove_first_party(id) {
            self.mark(crate::invalidations::Invalidation::Registry {
                registry: crate::invalidations::RegistryKind::Presentation,
            });
            self.mark(crate::invalidations::Invalidation::Presentation);
        }
    }

    /// Remove everything `origin` registered (its extension was disabled,
    /// uninstalled or lost its grants). Marks as
    /// [`Ide::unregister_presentation`] does when anything went.
    pub(crate) fn unregister_presentation_of(&mut self, origin: &Origin) {
        let ids = self.presentation.ids_of(origin);
        if ids.is_empty() {
            return;
        }
        for id in ids {
            let _ = self.presentation.remove(&id, origin);
        }
        self.mark(crate::invalidations::Invalidation::Registry {
            registry: crate::invalidations::RegistryKind::Presentation,
        });
        self.mark(crate::invalidations::Invalidation::Presentation);
    }

    /// Ask view `view`'s badge query (as its contributor). The window asks
    /// while it shows the view's entry, and again after the view's
    /// `refresh_on` invalidations.
    pub fn request_view_badge(
        &mut self,
        view: &str,
    ) -> Result<crate::capabilities::CallTicket, String> {
        let descriptor = self
            .presentation
            .view(view)
            .ok_or_else(|| format!("no view `{view}` is registered"))?;
        let source = descriptor
            .badge
            .clone()
            .ok_or_else(|| format!("`{view}` has no badge"))?;
        let origin = descriptor.origin.clone();
        self.ask_as_contributor(view, &origin, &source, serde_json::json!({}))
    }

    /// The badge asked for by [`Ide::request_view_badge`].
    pub fn view_badge(&mut self, ticket: crate::capabilities::CallTicket) -> BadgeData {
        let Some(result) = self.poll_capability(ticket) else {
            return if self.capability_call_pending(ticket) {
                BadgeData::Pending
            } else {
                BadgeData::Failed("the request is unknown or has already been answered".into())
            };
        };
        match result
            .map_err(|e| e.message)
            .and_then(|output| badge_from_result(&output.content))
        {
            Ok(badge) => BadgeData::Ready(badge),
            Err(why) => BadgeData::Failed(why),
        }
    }

    /// Ask the owning service of tab type `tab_type` what instance `token`
    /// is called (its `describe` query, as its contributor). Opening a
    /// contributed tab wakes only the extensions waiting for that type.
    pub fn request_tab_info(
        &mut self,
        tab_type: &str,
        token: &str,
    ) -> Result<crate::capabilities::CallTicket, String> {
        let descriptor = self
            .presentation
            .tab_type(tab_type)
            .ok_or_else(|| format!("no tab type `{tab_type}` is registered"))?;
        if !valid_tab_token(token) {
            return Err("the tab's instance is not plain text of at most 128 bytes".into());
        }
        let source = descriptor
            .describe
            .clone()
            .ok_or_else(|| format!("`{tab_type}` describes no instances"))?;
        let origin = descriptor.origin.clone();
        self.ask_as_contributor(
            tab_type,
            &origin,
            &source,
            serde_json::json!({ "instance": token }),
        )
    }

    /// The answer asked for by [`Ide::request_tab_info`].
    pub fn tab_info(
        &mut self,
        tab_type: &str,
        ticket: crate::capabilities::CallTicket,
    ) -> TabInfoData {
        let Some(result) = self.poll_capability(ticket) else {
            return if self.capability_call_pending(ticket) {
                TabInfoData::Pending
            } else {
                TabInfoData::Failed("the request is unknown or has already been answered".into())
            };
        };
        let confirm = self
            .presentation
            .tab_type(tab_type)
            .is_some_and(|t| t.confirm_close);
        match result
            .map_err(|e| e.message)
            .and_then(|output| tab_info_from_result(&output.content, confirm))
        {
            Ok(info) => TabInfoData::Ready(info),
            Err(why) => TabInfoData::Failed(why),
        }
    }

    /// Ask for a page of a declarative tab instance's data (its type's
    /// source, with `{"instance": token, "page"?}`), as its contributor.
    pub fn request_tab_data(
        &mut self,
        tab_type: &str,
        token: &str,
        page: Option<&str>,
    ) -> Result<crate::capabilities::CallTicket, String> {
        let descriptor = self
            .presentation
            .tab_type(tab_type)
            .ok_or_else(|| format!("no tab type `{tab_type}` is registered"))?;
        if matches!(descriptor.content, ViewContent::Packaged { .. }) {
            let origin = descriptor.origin.clone();
            return self.packaged_page(tab_type, &origin);
        }
        let ViewContent::Declarative { source, .. } = &descriptor.content else {
            return Err(format!("`{tab_type}` is not a declarative tab"));
        };
        if !valid_tab_token(token) {
            return Err("the tab's instance is not plain text of at most 128 bytes".into());
        }
        let source = source.clone();
        let origin = descriptor.origin.clone();
        let mut args = serde_json::json!({ "instance": token });
        if let Some(cursor) = page {
            args["page"] = Value::String(cursor.to_owned());
        }
        self.ask_as_contributor(tab_type, &origin, &source, args)
    }

    /// The page asked for by [`Ide::request_tab_data`], as
    /// [`Ide::view_data`] gives a view's.
    pub fn tab_data(
        &mut self,
        tab_type: &str,
        ticket: crate::capabilities::CallTicket,
    ) -> ViewData {
        let (origin, model) = match self.presentation.tab_type(tab_type) {
            Some(t) => (origin_label(&t.origin), query_model(&t.content)),
            None => ("unknown".to_owned(), None),
        };
        self.page_of(origin, model, ticket)
    }

    /// Ask for a page of a declarative view's data, as its contributor
    /// ([`contributor_caller`]). Nothing
    /// is queried for a view no frontend asks about.
    pub fn request_view_data(
        &mut self,
        view: &str,
        page: Option<&str>,
    ) -> Result<crate::capabilities::CallTicket, String> {
        let descriptor = self
            .presentation
            .view(view)
            .ok_or_else(|| format!("no view `{view}` is registered"))?;
        if matches!(descriptor.content, ViewContent::Packaged { .. }) {
            let origin = descriptor.origin.clone();
            return self.packaged_page(view, &origin);
        }
        let ViewContent::Declarative { source, .. } = &descriptor.content else {
            return Err(format!("`{view}` is not a declarative view"));
        };
        let source = source.clone();
        let origin = descriptor.origin.clone();
        let args = match page {
            Some(cursor) => serde_json::json!({ "page": cursor }),
            None => serde_json::json!({}),
        };
        self.ask_as_contributor(view, &origin, &source, args)
    }

    /// Call `source` for the surface `surface` (a view or status item) as
    /// its contributor. The surface becoming visible wakes the extensions
    /// waiting for it (`onView`, one namespace for both kinds).
    pub(crate) fn ask_as_contributor(
        &mut self,
        surface: &str,
        origin: &Origin,
        source: &str,
        args: Value,
    ) -> Result<crate::capabilities::CallTicket, String> {
        self.activate_extensions(
            &ide_extensions::ActivationEvent::View(surface.to_owned()),
            None,
        );
        let extensions = self.extensions();
        let caller = contributor_caller(origin, |id| extensions.install_of(id.as_str()).cloned())
            .ok_or_else(|| {
            format!(
                "{} cannot be asked for data: it has no caller identity",
                origin_label(origin)
            )
        })?;
        // The query runs as the contributor, never as the person who looks
        // at it: a contributed view or status item gets its contributor's
        // grants and limits, not the person's permissions.
        let cx = ide_contracts::CallContext::new(
            caller,
            ide_contracts::CancelToken::new(),
            ide_contracts::Deadline::NONE,
        );
        self.call_capability(&cx, source, args).map_err(|e| {
            let missing = (e.kind == crate::ai::tools::ToolErrorKind::Denied)
                .then(|| self.capabilities.registry.get(source))
                .flatten()
                .and_then(|c| ide_extensions::Permission::for_query(c.descriptor.class));
            match (missing, origin) {
                (Some(p), Origin::Extension { .. }) => {
                    format!("{} (`{}`)", e.message, p.name())
                }
                _ => e.message,
            }
        })
    }

    /// The state of the page asked for by [`Ide::request_view_data`]:
    /// pending, or ready (parsed, bounded and attributed to the view's
    /// origin), or failed. A view draws its pending state from this and
    /// redraws when the next poll reports a change.
    pub fn view_data(&mut self, view: &str, ticket: crate::capabilities::CallTicket) -> ViewData {
        let (origin, model) = match self.presentation.view(view) {
            Some(v) => (origin_label(&v.origin), query_model(&v.content)),
            None => ("unknown".to_owned(), None),
        };
        self.page_of(origin, model, ticket)
    }

    fn page_of(
        &mut self,
        origin: String,
        model: Option<ViewModelKind>,
        ticket: crate::capabilities::CallTicket,
    ) -> ViewData {
        let Some(result) = self.poll_capability(ticket) else {
            return if self.capability_call_pending(ticket) {
                ViewData::Pending
            } else {
                ViewData::Failed("the request is unknown or has already been answered".into())
            };
        };
        let commands = self.commands();
        let command = |id: &str| commands.get(id).is_some();
        match result.map_err(|e| e.message).and_then(|output| {
            // A text view shows any query's answer as it is.
            if model == Some(ViewModelKind::Text) {
                let mut page = text_page(&output.content, origin);
                page.truncated |= output.truncated;
                return Ok(page);
            }
            tree_from_result(&output.content, origin, &command)
        }) {
            Ok(page) => ViewData::Ready(page),
            Err(why) => ViewData::Failed(why),
        }
    }

    /// Ask for the text of a status item whose text is a capability query
    /// ([`StatusText::Capability`]), as its contributor, exactly as
    /// [`Ide::request_view_data`] asks for a view's page: the same grants,
    /// refusal and cancellation ([`Ide::cancel_capability`]). Nothing is
    /// queried for an item no frontend shows. A shown item asks again when
    /// `Presentation` or `Registry{Presentation}` is marked.
    pub fn request_status_text(
        &mut self,
        item: &str,
    ) -> Result<crate::capabilities::CallTicket, String> {
        let descriptor = self
            .presentation
            .status_item(item)
            .ok_or_else(|| format!("no status item `{item}` is registered"))?;
        let StatusText::Capability(source) = &descriptor.text else {
            return Err(format!("`{item}` asks no query"));
        };
        let source = source.clone();
        let origin = descriptor.origin.clone();
        self.ask_as_contributor(item, &origin, &source, serde_json::json!({}))
    }

    /// The state of the text asked for by [`Ide::request_status_text`]:
    /// pending, ready (plain text of at most [`MAX_TEXT`] characters, the
    /// tooltip falling back to the item's own), or failed.
    pub fn status_text(
        &mut self,
        item: &str,
        ticket: crate::capabilities::CallTicket,
    ) -> StatusData {
        let Some(result) = self.poll_capability(ticket) else {
            return if self.capability_call_pending(ticket) {
                StatusData::Pending
            } else {
                StatusData::Failed("the request is unknown or has already been answered".into())
            };
        };
        let (label, fallback) = match self.presentation.status_item(item) {
            Some(s) => (s.label.clone(), s.tooltip.clone()),
            None => (None, None),
        };
        match result
            .map_err(|e| e.message)
            .and_then(|output| status_from_result(&output.content))
        {
            Ok((text, tooltip)) => StatusData::Ready {
                // An empty answer hides the item, label and all.
                text: match label {
                    Some(label) if !text.is_empty() => format!("{label}: {text}"),
                    _ => text,
                },
                tooltip: tooltip.or(fallback),
            },
            Err(why) => StatusData::Failed(why),
        }
    }
}
