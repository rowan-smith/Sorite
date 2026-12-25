//! Data of the Services contract (`sorite.services.resources`, ADR 0067):
//! resources outside the workspace as lazily read trees, the actions a
//! provider declares on them, and their details.
//!
//! Resource kinds, actions and facets are opaque ids a provider declares
//! as data; nothing here knows any service. Every reply is bounded and
//! cleaned by the functions of this module before anything stores or shows
//! it. All text is plain text.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use super::{ContractError, ContractVersion, ExtensionId, QualifiedId};

/// The Services contract.
pub const SERVICES_CONTRACT: &str = "sorite.services.resources";
/// Its version in this build.
pub const SERVICES_VERSION: ContractVersion = ContractVersion::new(1, 2);

/// Longest node id, in bytes.
pub const MAX_NODE_ID: usize = 256;
/// Most nodes on one page of children, and most ids one read or change
/// names.
pub const MAX_SERVICE_PAGE: usize = 500;
/// Most changed node ids kept apart; more collapse to the whole
/// connection.
pub const MAX_CHANGED_NODES: usize = 256;
/// Most cells beside a node's label.
pub const MAX_SERVICE_CELLS: usize = 8;
/// Longest label, description, status, heading, key or cell, in characters.
pub const MAX_SERVICE_TEXT: usize = 256;
/// Most metrics a service declares: each is one line of a chart.
pub const MAX_METRICS: usize = 8;
/// Fields one way to reach a service has.
pub const MAX_CONNECTION_FIELDS: usize = 16;
/// Longest page cursor, in bytes.
pub const MAX_SERVICE_CURSOR: usize = 1024;
/// Longest filter text, in characters.
pub const MAX_FILTER_TEXT: usize = 256;
/// Largest detail, in bytes of text over all sections.
pub const MAX_DETAIL_BYTES: usize = 256 * 1024;
/// Most sections of a detail.
pub const MAX_DETAIL_SECTIONS: usize = 64;
/// Most rows of a detail, over all its fields and tables.
pub const MAX_DETAIL_ROWS: usize = 1_000;
/// Most entries of each list a service kind declares.
pub const MAX_KIND_ENTRIES: usize = 64;
/// Most nodes one action may take at once.
pub const MAX_ACTION_NODES: u32 = 100;

/// One typed cell of a row. Every string is plain text.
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

/// A configured service, numbered by the host for one session. Never
/// chosen by a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ServiceConnectionId(pub u64);

/// A resource, named by its provider: opaque to the host, and the same for
/// as long as the resource exists.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NodeId(std::sync::Arc<str>);

impl NodeId {
    pub fn parse(text: &str) -> Result<Self, ContractError> {
        if text.is_empty() || text.len() > MAX_NODE_ID || text.chars().any(char::is_control) {
            return Err(ContractError::invalid(
                "node id",
                format!("1 to {MAX_NODE_ID} bytes without control characters"),
            ));
        }
        Ok(Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NodeId({:?})", &*self.0)
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for NodeId {
    type Error = ContractError;
    fn try_from(text: String) -> Result<Self, ContractError> {
        Self::parse(&text)
    }
}

impl From<NodeId> for String {
    fn from(id: NodeId) -> String {
        id.0.to_string()
    }
}

/// What a status means. Never a colour: themes colour it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    #[default]
    Neutral,
    Active,
    Success,
    Warning,
    Error,
    Busy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub label: String,
    #[serde(default)]
    pub tone: Tone,
}

/// One resource, or a group of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceNode {
    pub id: NodeId,
    /// A kind the provider declares; it decides the icon and the actions.
    pub kind: String,
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub status: Option<Status>,
    #[serde(default)]
    pub cells: Vec<Cell>,
    /// It has resources under it, read when it is opened.
    #[serde(default)]
    pub has_children: bool,
}

/// What a person narrows a tree to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceFilter {
    #[serde(default)]
    pub text: String,
    /// Declared facet id to one of its values.
    #[serde(default)]
    pub facets: std::collections::BTreeMap<String, String>,
}

impl ServiceFilter {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.facets.is_empty()
    }
}

/// Ask for the resources under `parent` (the top level when `None`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildrenRequest {
    pub parent: Option<NodeId>,
    /// Empty unless the kind declares that it filters.
    #[serde(default)]
    pub filter: ServiceFilter,
    /// The `next` of the page before.
    #[serde(default)]
    pub page: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChildrenPage {
    pub nodes: Vec<ResourceNode>,
    #[serde(default)]
    pub next: Option<String>,
    /// How many there are in all, when the service says.
    #[serde(default)]
    pub total: Option<u64>,
}

/// What changed in the service, as a provider's watch reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ServiceChange {
    /// These resources themselves changed or went away.
    Nodes { ids: Vec<NodeId> },
    /// Resources were added under, or removed from, `root` (the top level
    /// when `None`), or anything below it changed.
    Subtree { root: Option<NodeId> },
    /// Anything may have changed (also after a reconnection).
    All,
}

/// What an operation may do to a service (ADR 0068).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceClass {
    /// List and read.
    Inspect,
    /// Change the state of something that exists.
    Operate,
    /// Remove something for good.
    Destroy,
    /// Run code.
    Execute,
}

impl ServiceClass {
    pub const ALL: [Self; 4] = [Self::Inspect, Self::Operate, Self::Destroy, Self::Execute];

    pub fn label(self) -> &'static str {
        match self {
            Self::Inspect => "inspect",
            Self::Operate => "operate",
            Self::Destroy => "destroy",
            Self::Execute => "execute",
        }
    }

    /// Asked about every time, whatever the provider declares.
    pub fn always_confirmed(self) -> bool {
        matches!(self, Self::Destroy | Self::Execute)
    }
}

/// Where an action is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionPlacement {
    Toolbar,
    ContextMenu,
    /// Beside the row.
    Inline,
}

/// A resource kind a service has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceResourceKind {
    pub id: String,
    pub title: String,
    /// A name from the host's icon set, never a path.
    #[serde(default)]
    pub icon: Option<String>,
}

/// Something a person can do with resources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceAction {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    /// The resource kinds it applies to.
    pub kinds: Vec<String>,
    /// The classes its effects need, at least one.
    pub classes: Vec<ServiceClass>,
    /// Classes some of its effects may need besides, depending on the
    /// resource. The provider is asked each time ([`ActionNeeds`]).
    /// Since 1.2.
    #[serde(default)]
    pub may_need: Vec<ServiceClass>,
    /// Empty: the context menu.
    #[serde(default)]
    pub placement: Vec<ActionPlacement>,
    /// Ask first, with this sentence. Destroy and Execute are asked about
    /// whether or not there is one.
    #[serde(default)]
    pub confirm: Option<String>,
    /// How many resources it takes at once.
    #[serde(default = "one")]
    pub max_nodes: u32,
}

fn one() -> u32 {
    1
}

impl ServiceAction {
    pub fn needs_confirmation(&self) -> bool {
        self.confirm.is_some() || self.classes.iter().any(|c| c.always_confirmed())
    }

    pub fn is_placed(&self, at: ActionPlacement) -> bool {
        self.placement.contains(&at)
            || (self.placement.is_empty() && at == ActionPlacement::ContextMenu)
    }
}

/// What one action on certain resources really does, as the provider finds
/// out before it is carried out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionNeeds {
    /// Besides the declared classes; each one of the action's `may_need`.
    pub classes: Vec<ServiceClass>,
    /// Why it can do more than usual (`It can change files of this
    /// computer`), shown before the person agrees.
    pub elevated: Option<String>,
}

/// A way to reach a service of this kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceConnectionKind {
    pub id: String,
    pub title: String,
    /// What the person fills in. Since 1.2.
    #[serde(default)]
    pub fields: Vec<ServiceConnectionField>,
    /// It reaches another computer. Since 1.2.
    #[serde(default)]
    pub remote: bool,
}

/// What a field of a connection holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionFieldKind {
    #[default]
    Text,
    /// One of its `values`.
    Choice,
    /// Kept in the credential store and given to the provider for one call
    /// at a time.
    Secret,
}

/// One thing a person fills in to reach a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceConnectionField {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub kind: ConnectionFieldKind,
    #[serde(default)]
    pub values: Vec<ServiceFacetValue>,
    #[serde(default)]
    pub required: bool,
    /// What it is when left empty, in words.
    #[serde(default)]
    pub hint: Option<String>,
}

impl ServiceConnectionKind {
    pub fn field(&self, id: &str) -> Option<&ServiceConnectionField> {
        self.fields.iter().find(|f| f.id == id)
    }

    /// Check the settings of a connection against the declared fields and
    /// drop empty ones. A secret is never a setting. Whether required ones
    /// are there is [`Self::missing`]: a connection may be kept unfinished.
    pub fn check(
        &self,
        settings: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, String> {
        let mut out = BTreeMap::new();
        for (id, value) in settings {
            let field = self
                .field(id)
                .ok_or_else(|| format!("{} has no field `{}`", self.title, one_word(id)))?;
            if field.kind == ConnectionFieldKind::Secret {
                return Err(format!("{} is kept in the credential store", field.title));
            }
            if value.trim().is_empty() {
                continue;
            }
            if !one_line(value, MAX_SERVICE_TEXT) {
                return Err(format!(
                    "{} is one line of at most {MAX_SERVICE_TEXT} characters",
                    field.title
                ));
            }
            if field.kind == ConnectionFieldKind::Choice
                && !field.values.iter().any(|v| v.id == *value)
            {
                return Err(format!("{} is not one of its choices", field.title));
            }
            out.insert(id.clone(), value.trim().to_owned());
        }
        Ok(out)
    }

    /// The first required field that has no value.
    pub fn missing(
        &self,
        settings: &BTreeMap<String, String>,
        secrets: &BTreeSet<String>,
    ) -> Option<&ServiceConnectionField> {
        self.fields
            .iter()
            .find(|f| f.required && !settings.contains_key(&f.id) && !secrets.contains(&f.id))
    }
}

/// An id somebody else wrote, short enough for a message.
fn one_word(id: &str) -> String {
    clean(id, 64, &mut false)
}

/// A choice that narrows the tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceFacet {
    pub id: String,
    pub title: String,
    pub values: Vec<ServiceFacetValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceFacetValue {
    pub id: String,
    pub title: String,
}

/// Text a resource keeps writing (a log), followed while it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceStream {
    pub id: String,
    pub title: String,
    /// The resource kinds that have it.
    pub kinds: Vec<String>,
}

/// What a metric's numbers count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricUnit {
    Count,
    Percent,
    Bytes,
    BytesPerSecond,
    Milliseconds,
}

/// A number a resource has over time, measured while it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceMetric {
    pub id: String,
    pub title: String,
    pub unit: MetricUnit,
    /// The resource kinds that have it.
    pub kinds: Vec<String>,
}

/// Where a line of a stream came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineLevel {
    #[default]
    Normal,
    /// Written to the error output, or marked as an error.
    Error,
}

/// One measurement of one metric of one resource.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub node: NodeId,
    pub metric: String,
    pub value: f64,
}

/// Everything a service kind declares, as data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceKindDescriptor {
    pub id: QualifiedId,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub connection_kinds: Vec<ServiceConnectionKind>,
    pub resource_kinds: Vec<ServiceResourceKind>,
    #[serde(default)]
    pub actions: Vec<ServiceAction>,
    #[serde(default)]
    pub facets: Vec<ServiceFacet>,
    /// The provider narrows its own answers to the filter's text. Without
    /// it, the host filters what has been read.
    #[serde(default)]
    pub filters_text: bool,
    /// Since 1.1.
    #[serde(default)]
    pub streams: Vec<ServiceStream>,
    /// Since 1.1.
    #[serde(default)]
    pub metrics: Vec<ServiceMetric>,
    /// What somebody who may use the service can do to the computer it
    /// runs on. Shown when access is asked for. Since 1.2.
    #[serde(default)]
    pub access_note: Option<String>,
}

impl ServiceKindDescriptor {
    pub fn connection_kind(&self, id: &str) -> Option<&ServiceConnectionKind> {
        self.connection_kinds.iter().find(|k| k.id == id)
    }

    pub fn stream(&self, id: &str) -> Option<&ServiceStream> {
        self.streams.iter().find(|s| s.id == id)
    }

    pub fn metric(&self, id: &str) -> Option<&ServiceMetric> {
        self.metrics.iter().find(|m| m.id == id)
    }

    pub fn extension(&self) -> ExtensionId {
        ExtensionId::parse(self.id.extension()).expect("part of a qualified id")
    }

    pub fn resource_kind(&self, id: &str) -> Option<&ServiceResourceKind> {
        self.resource_kinds.iter().find(|k| k.id == id)
    }

    pub fn action(&self, id: &str) -> Option<&ServiceAction> {
        self.actions.iter().find(|a| a.id == id)
    }

    /// The first problem, as (key path inside the declaration, message).
    pub fn problem(&self) -> Option<(String, String)> {
        self.problems().into_iter().next()
    }

    /// Everything wrong with the declaration.
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut title = |path: String, text: &str| {
            if !one_line(text, MAX_SERVICE_TEXT) {
                out.push((
                    path,
                    format!("this is one line of at most {MAX_SERVICE_TEXT} characters"),
                ));
            }
        };
        title("title".into(), &self.title);
        for (i, k) in self.connection_kinds.iter().enumerate() {
            title(format!("connection_kinds.{i}.title"), &k.title);
            for (j, f) in k.fields.iter().enumerate() {
                let at = format!("connection_kinds.{i}.fields.{j}");
                title(format!("{at}.title"), &f.title);
                if let Some(hint) = &f.hint {
                    title(format!("{at}.hint"), hint);
                }
                for (n, v) in f.values.iter().enumerate() {
                    title(format!("{at}.values.{n}.title"), &v.title);
                }
            }
        }
        if let Some(note) = &self.access_note {
            title("access_note".into(), note);
        }
        for (i, k) in self.resource_kinds.iter().enumerate() {
            title(format!("resource_kinds.{i}.title"), &k.title);
        }
        for (i, a) in self.actions.iter().enumerate() {
            title(format!("actions.{i}.title"), &a.title);
            if let Some(text) = &a.confirm {
                title(format!("actions.{i}.confirm"), text);
            }
        }
        for (i, f) in self.facets.iter().enumerate() {
            title(format!("facets.{i}.title"), &f.title);
            for (j, v) in f.values.iter().enumerate() {
                title(format!("facets.{i}.values.{j}.title"), &v.title);
            }
        }
        for (i, s) in self.streams.iter().enumerate() {
            title(format!("streams.{i}.title"), &s.title);
        }
        for (i, m) in self.metrics.iter().enumerate() {
            title(format!("metrics.{i}.title"), &m.title);
        }
        fn ids<'a>(
            out: &mut Vec<(String, String)>,
            field: &str,
            all: impl Iterator<Item = &'a str>,
        ) {
            let mut seen = BTreeSet::new();
            for (i, id) in all.enumerate() {
                if i == MAX_KIND_ENTRIES {
                    out.push((field.into(), format!("at most {MAX_KIND_ENTRIES} entries")));
                    return;
                }
                if !valid_service_local_id(id) {
                    out.push((
                        format!("{field}.{i}.id"),
                        "ids use lowercase letters, digits, `-` and `_`, at most 64".into(),
                    ));
                } else if !seen.insert(id) {
                    out.push((format!("{field}.{i}.id"), format!("`{id}` is used twice")));
                }
            }
        }
        ids(
            &mut out,
            "connection_kinds",
            self.connection_kinds.iter().map(|k| k.id.as_str()),
        );
        ids(
            &mut out,
            "resource_kinds",
            self.resource_kinds.iter().map(|k| k.id.as_str()),
        );
        ids(
            &mut out,
            "actions",
            self.actions.iter().map(|a| a.id.as_str()),
        );
        ids(
            &mut out,
            "facets",
            self.facets.iter().map(|f| f.id.as_str()),
        );
        ids(
            &mut out,
            "streams",
            self.streams.iter().map(|s| s.id.as_str()),
        );
        ids(
            &mut out,
            "metrics",
            self.metrics.iter().map(|m| m.id.as_str()),
        );
        for (i, k) in self
            .connection_kinds
            .iter()
            .take(MAX_KIND_ENTRIES)
            .enumerate()
        {
            let at = format!("connection_kinds.{i}.fields");
            if k.fields.len() > MAX_CONNECTION_FIELDS {
                out.push((at.clone(), format!("at most {MAX_CONNECTION_FIELDS}")));
            }
            ids(&mut out, &at, k.fields.iter().map(|f| f.id.as_str()));
            for (j, f) in k.fields.iter().take(MAX_CONNECTION_FIELDS).enumerate() {
                let choice = f.kind == ConnectionFieldKind::Choice;
                if choice == f.values.is_empty() {
                    out.push((
                        format!("{at}.{j}.values"),
                        "a choice has values, other fields have none".into(),
                    ));
                }
                ids(
                    &mut out,
                    &format!("{at}.{j}.values"),
                    f.values.iter().map(|v| v.id.as_str()),
                );
            }
        }
        if self.metrics.len() > MAX_METRICS {
            out.push(("metrics".into(), format!("at most {MAX_METRICS}")));
        }
        let of = |list: &str, i: usize, kinds: &[String]| {
            if kinds.is_empty() || kinds.len() > MAX_KIND_ENTRIES {
                Some((
                    format!("{list}.{i}.kinds"),
                    format!("1 to {MAX_KIND_ENTRIES} resource kinds"),
                ))
            } else {
                let unknown = kinds.iter().find(|k| self.resource_kind(k).is_none())?;
                Some((
                    format!("{list}.{i}.kinds"),
                    format!("`{unknown}` is not a resource kind of this service"),
                ))
            }
        };
        for (i, s) in self.streams.iter().take(MAX_KIND_ENTRIES).enumerate() {
            out.extend(of("streams", i, &s.kinds));
        }
        for (i, m) in self.metrics.iter().take(MAX_KIND_ENTRIES).enumerate() {
            out.extend(of("metrics", i, &m.kinds));
        }
        if self.resource_kinds.is_empty() {
            out.push(("resource_kinds".into(), "a service has at least one".into()));
        }
        for (i, a) in self.actions.iter().take(MAX_KIND_ENTRIES).enumerate() {
            if a.kinds.is_empty() || a.kinds.len() > MAX_KIND_ENTRIES {
                out.push((
                    format!("actions.{i}.kinds"),
                    format!("1 to {MAX_KIND_ENTRIES} resource kinds"),
                ));
            } else if let Some(k) = a.kinds.iter().find(|k| self.resource_kind(k).is_none()) {
                out.push((
                    format!("actions.{i}.kinds"),
                    format!("`{k}` is not a resource kind of this service"),
                ));
            }
            if a.classes.is_empty() || a.classes.len() > ServiceClass::ALL.len() {
                out.push((
                    format!("actions.{i}.classes"),
                    "name what it does: inspect, operate, destroy or execute".into(),
                ));
            }
            if let Some(c) = a.may_need.iter().find(|c| a.classes.contains(c)) {
                out.push((
                    format!("actions.{i}.may_need"),
                    format!("it always needs to {}", c.label()),
                ));
            }
            if a.placement.len() > 3 {
                out.push((
                    format!("actions.{i}.placement"),
                    "a place is listed twice".into(),
                ));
            }
            if a.max_nodes == 0 || a.max_nodes > MAX_ACTION_NODES {
                out.push((
                    format!("actions.{i}.max_nodes"),
                    format!("1 to {MAX_ACTION_NODES}"),
                ));
            }
        }
        for (i, f) in self.facets.iter().take(MAX_KIND_ENTRIES).enumerate() {
            if f.values.is_empty() {
                out.push((format!("facets.{i}.values"), "at least one value".into()));
            }
            ids(
                &mut out,
                &format!("facets.{i}.values"),
                f.values.iter().map(|v| v.id.as_str()),
            );
        }
        out
    }

    /// Drop what this kind does not declare from a filter and bound it.
    pub fn clean_filter(&self, mut filter: ServiceFilter) -> ServiceFilter {
        filter.text = clean(&filter.text, MAX_FILTER_TEXT, &mut false);
        filter.facets.retain(|id, value| {
            self.facets
                .iter()
                .any(|f| f.id == *id && f.values.iter().any(|v| v.id == *value))
        });
        filter
    }
}

/// `[a-z0-9_-]`, 1 to 64 bytes.
pub fn valid_service_local_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
}

/// Characters that reorder text and could make it read as something else.
pub fn reorders_text(c: char) -> bool {
    reorders(c)
}

fn reorders(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn one_line(text: &str, max: usize) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= max
        && !text.chars().any(|c| c.is_control() || reorders(c))
}

/// One line of plain text of at most `max` characters; `cut` is set when
/// something was removed.
fn clean(text: &str, max: usize, cut: &mut bool) -> String {
    let mut out = String::with_capacity(text.len().min(max * 4));
    let mut n = 0;
    for c in text.chars() {
        if c.is_control() || reorders(c) {
            *cut = true;
        } else if n == max {
            *cut = true;
            break;
        } else {
            out.push(c);
            n += 1;
        }
    }
    out
}

/// Text that keeps its line breaks and tabs, of at most `max` bytes.
fn clean_lines(text: &str, max: usize, cut: &mut bool) -> String {
    let mut out = String::with_capacity(text.len().min(max));
    for c in text.chars() {
        if (c.is_control() && !matches!(c, '\n' | '\t')) || reorders(c) {
            // A carriage return before a line feed is no loss.
            *cut |= c != '\r';
        } else if out.len() + c.len_utf8() > max {
            *cut = true;
            break;
        } else {
            out.push(c);
        }
    }
    out
}

fn clean_cell(cell: &mut Cell, cut: &mut bool) {
    match cell {
        Cell::Text(s) | Cell::Badge(s) | Cell::Path(s) => *s = clean(s, MAX_SERVICE_TEXT, cut),
        Cell::Icon(s) => {
            if !valid_service_local_id(s) {
                *cell = Cell::Text(String::new());
                *cut = true;
            }
        }
        Cell::Number(n) if !n.is_finite() => {
            *cell = Cell::Text(String::new());
            *cut = true;
        }
        Cell::Number(_) | Cell::Timestamp(_) => {}
    }
}

/// Bound and clean nodes from a provider: undeclared kinds and repeated
/// ids are dropped, text is cut to its limit. Returns whether anything was
/// dropped or cut.
pub fn bound_nodes(nodes: &mut Vec<ResourceNode>, kind: &ServiceKindDescriptor) -> bool {
    let mut cut = nodes.len() > MAX_SERVICE_PAGE;
    nodes.truncate(MAX_SERVICE_PAGE);
    let mut seen = BTreeSet::new();
    nodes.retain(|n| {
        let keep = kind.resource_kind(&n.kind).is_some() && seen.insert(n.id.clone());
        cut |= !keep;
        keep
    });
    for n in nodes {
        n.label = clean(&n.label, MAX_SERVICE_TEXT, &mut cut);
        if n.label.trim().is_empty() {
            n.label = clean(n.id.as_str(), MAX_SERVICE_TEXT, &mut cut);
        }
        if let Some(d) = &mut n.description {
            *d = clean(d, MAX_SERVICE_TEXT, &mut cut);
        }
        if let Some(s) = &mut n.status {
            s.label = clean(&s.label, MAX_SERVICE_TEXT, &mut cut);
        }
        cut |= n.cells.len() > MAX_SERVICE_CELLS;
        n.cells.truncate(MAX_SERVICE_CELLS);
        for cell in &mut n.cells {
            clean_cell(cell, &mut cut);
        }
    }
    cut
}

impl ChildrenPage {
    /// [`bound_nodes`] for a page; a cursor that is too long ends the list.
    pub fn bound(&mut self, kind: &ServiceKindDescriptor) -> bool {
        let mut cut = bound_nodes(&mut self.nodes, kind);
        if self
            .next
            .as_ref()
            .is_some_and(|n| n.len() > MAX_SERVICE_CURSOR)
        {
            self.next = None;
            cut = true;
        }
        cut
    }
}

/// One line of a form. The value of a sensitive field is never printed by
/// `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailField {
    pub key: String,
    pub value: String,
    /// Shown only after the person asks to see it.
    #[serde(default)]
    pub sensitive: bool,
}

impl fmt::Debug for DetailField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = if self.sensitive {
            "<sensitive>"
        } else {
            &self.value
        };
        f.debug_struct("DetailField")
            .field("key", &self.key)
            .field("value", &value)
            .field("sensitive", &self.sensitive)
            .finish()
    }
}

/// A part of a detail, drawn by the host's own components.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DetailSection {
    Fields {
        title: String,
        rows: Vec<DetailField>,
    },
    Table {
        title: String,
        columns: Vec<String>,
        rows: Vec<Vec<Cell>>,
    },
    Text {
        title: String,
        text: String,
    },
    /// Rendered as text-safe Markdown: no HTML, no images, no programs.
    Markdown {
        title: String,
        text: String,
    },
}

/// What a resource is, in full.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Detail {
    pub title: String,
    pub sections: Vec<DetailSection>,
    /// Something was left out to fit the limits. Set by the host.
    #[serde(default)]
    pub truncated: bool,
}

impl Detail {
    /// Bound and clean a detail from a provider.
    pub fn bound(&mut self) {
        let mut cut = self.sections.len() > MAX_DETAIL_SECTIONS;
        self.sections.truncate(MAX_DETAIL_SECTIONS);
        self.title = clean(&self.title, MAX_SERVICE_TEXT, &mut cut);
        let mut rows_left = MAX_DETAIL_ROWS;
        let mut bytes = MAX_DETAIL_BYTES;
        for section in &mut self.sections {
            match section {
                DetailSection::Fields { title, rows } => {
                    *title = clean(title, MAX_SERVICE_TEXT, &mut cut);
                    cut |= rows.len() > rows_left;
                    rows.truncate(rows_left);
                    rows_left -= rows.len();
                    for r in rows {
                        r.key = clean(&r.key, MAX_SERVICE_TEXT, &mut cut);
                        r.value = clean_lines(&r.value, bytes, &mut cut);
                        bytes = bytes.saturating_sub(r.key.len() + r.value.len());
                    }
                }
                DetailSection::Table {
                    title,
                    columns,
                    rows,
                } => {
                    *title = clean(title, MAX_SERVICE_TEXT, &mut cut);
                    cut |= columns.len() > MAX_SERVICE_CELLS + 1;
                    columns.truncate(MAX_SERVICE_CELLS + 1);
                    for c in columns.iter_mut() {
                        *c = clean(c, MAX_SERVICE_TEXT, &mut cut);
                    }
                    cut |= rows.len() > rows_left;
                    rows.truncate(rows_left);
                    let mut kept = 0;
                    for row in rows.iter_mut() {
                        cut |= row.len() > columns.len();
                        row.truncate(columns.len());
                        let mut size = 0;
                        for cell in row {
                            clean_cell(cell, &mut cut);
                            size += match cell {
                                Cell::Text(s) | Cell::Badge(s) | Cell::Path(s) | Cell::Icon(s) => {
                                    s.len()
                                }
                                Cell::Number(_) | Cell::Timestamp(_) => 8,
                            };
                        }
                        if size > bytes {
                            cut = true;
                            break;
                        }
                        bytes -= size;
                        kept += 1;
                    }
                    rows.truncate(kept);
                    rows_left -= kept;
                }
                DetailSection::Text { title, text } | DetailSection::Markdown { title, text } => {
                    *title = clean(title, MAX_SERVICE_TEXT, &mut cut);
                    *text = clean_lines(text, bytes, &mut cut);
                    bytes -= text.len();
                }
            }
        }
        self.truncated |= cut;
    }
}

/// How an operation the provider carried out ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OperationEnd {
    Completed {
        #[serde(default)]
        message: String,
    },
    /// Only Sorite's own part was stopped; the service was not asked and
    /// may carry on.
    CancelledLocally,
    /// The service was asked to stop.
    CancelRequested,
    /// Nobody knows whether it happened.
    Uncertain { reason: String },
}

/// The one-line text of an operation: cleaned and cut.
pub fn service_line(text: &str) -> String {
    clean(text, MAX_SERVICE_TEXT, &mut false)
}
