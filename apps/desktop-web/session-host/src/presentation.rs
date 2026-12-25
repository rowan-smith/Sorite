//! What can be shown (PF-010, ADR 0051): the core's views, activities and
//! status items, and declarative views' data.
//!
//! The page lays the list out and keeps its own renderers for built-in
//! views; it only reads the list here. A declarative view's data is asked
//! for when the view is shown (`view_data_request`); the answer, or its
//! failure, is kept per view and announced with `viewDataChanged`, so the
//! page draws a pending state without polling. Contributed text arrives as
//! plain data and is rendered as text.

use std::collections::HashMap;

use ide_core::capabilities::{CallTicket, origin_label};
use ide_core::presentation::{
    Cell, Dock, RowAction, Side, StatusText, TreePage, TreeRow, ViewCondition, ViewContent,
    ViewData, ViewModelKind,
};
use serde::Serialize;

use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireDock {
    Left,
    Right,
    Bottom,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireViewKind {
    BuiltIn,
    Tree,
    Table,
    List,
    Form,
    Text,
    Markdown,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireView {
    pub id: String,
    /// Plain text.
    pub title: String,
    /// A name from the page's icon set.
    pub icon: Option<String>,
    pub dock: WireDock,
    /// Offered only with a folder open.
    pub requires_workspace: bool,
    /// Offered only when the host reports these capabilities.
    pub capabilities: Vec<String>,
    pub kind: WireViewKind,
    /// Who contributed it, shown by the page beside contributed content.
    pub attribution: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireViewGroup {
    pub id: String,
    pub title: String,
    pub views: Vec<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireStatusItem {
    pub id: String,
    /// `true` on the right of the status bar.
    pub right: bool,
    pub priority: i32,
    pub command: Option<String>,
    /// Drawn by the page's own code (`true`), or from a query's text.
    pub built_in: bool,
    pub tooltip: Option<String>,
    pub attribution: String,
}

/// The lists, in the order the core keeps them (status items by side,
/// then ascending priority, then id).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WirePresentation {
    pub views: Vec<WireView>,
    pub activities: Vec<WireViewGroup>,
    pub status: Vec<WireStatusItem>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum WireCell {
    Text(String),
    Number(f64),
    Badge(String),
    Icon(String),
    Path(String),
    /// Milliseconds since the Unix epoch.
    Timestamp(#[cfg_attr(feature = "ts", ts(type = "number"))] i64),
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WireRowAction {
    pub title: String,
    /// A registered command, run through `execute_command`.
    pub command: String,
    #[cfg_attr(feature = "ts", ts(type = "unknown"))]
    pub args: serde_json::Value,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WireTreeRow {
    pub id: String,
    pub label: String,
    pub cells: Vec<WireCell>,
    pub actions: Vec<WireRowAction>,
    pub children: Vec<WireTreeRow>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WireTreePage {
    pub rows: Vec<WireTreeRow>,
    /// Cursor for the next page.
    pub next: Option<String>,
    /// Something was cut or cleaned to fit the limits.
    pub truncated: bool,
    pub attribution: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum WireViewData {
    /// Not asked for since the view was last shown or refreshed.
    Idle,
    Pending,
    Ready {
        page: WireTreePage,
    },
    Failed {
        error: String,
    },
}

/// Per declarative view: the call in flight and the last answer.
#[derive(Debug, Default)]
pub(crate) struct ViewRequests {
    calls: HashMap<String, CallTicket>,
    answers: HashMap<String, WireViewData>,
}

fn dock(d: Dock) -> WireDock {
    match d {
        Dock::Left => WireDock::Left,
        Dock::Right => WireDock::Right,
        Dock::Bottom => WireDock::Bottom,
    }
}

fn kind(content: &ViewContent) -> WireViewKind {
    match content {
        ViewContent::Declarative { model, .. } | ViewContent::Packaged { model } => match model {
            ViewModelKind::Tree => WireViewKind::Tree,
            ViewModelKind::Table => WireViewKind::Table,
            ViewModelKind::List => WireViewKind::List,
            ViewModelKind::Form => WireViewKind::Form,
            ViewModelKind::Text => WireViewKind::Text,
            ViewModelKind::Markdown => WireViewKind::Markdown,
        },
        _ => WireViewKind::BuiltIn,
    }
}

fn cell(c: Cell) -> WireCell {
    match c {
        Cell::Text(s) => WireCell::Text(s),
        Cell::Number(n) => WireCell::Number(n),
        Cell::Badge(s) => WireCell::Badge(s),
        Cell::Icon(s) => WireCell::Icon(s),
        Cell::Path(s) => WireCell::Path(s),
        Cell::Timestamp(t) => WireCell::Timestamp(t),
    }
}

fn row(r: TreeRow) -> WireTreeRow {
    WireTreeRow {
        id: r.id,
        label: r.label,
        cells: r.cells.into_iter().map(cell).collect(),
        actions: r
            .actions
            .into_iter()
            .map(
                |RowAction {
                     title,
                     command,
                     args,
                 }| WireRowAction {
                    title,
                    command,
                    args,
                },
            )
            .collect(),
        children: r.children.into_iter().map(row).collect(),
    }
}

fn page(p: TreePage) -> WireTreePage {
    WireTreePage {
        rows: p.rows.into_iter().map(row).collect(),
        next: p.next,
        truncated: p.truncated,
        attribution: p.attribution,
    }
}

fn wire(data: ViewData) -> WireViewData {
    match data {
        ViewData::Pending => WireViewData::Pending,
        ViewData::Ready(p) => WireViewData::Ready { page: page(p) },
        ViewData::Failed(error) => WireViewData::Failed { error },
    }
}

/// The wire `kind` of an invalidation (`vcs`, `diagnostics`, ...).
fn invalidation_kind(value: &ide_core::invalidations::Invalidation) -> Option<String> {
    serde_json::to_value(value)
        .ok()?
        .get("kind")?
        .as_str()
        .map(str::to_owned)
}

impl Owner {
    pub fn presentation(&self) -> WirePresentation {
        let p = self.ide.presentation();
        WirePresentation {
            views: p
                .views()
                .iter()
                .map(|v| WireView {
                    id: v.id.clone(),
                    title: v.title.clone(),
                    icon: v.icon.clone(),
                    dock: dock(v.default_dock),
                    requires_workspace: v.when.contains(&ViewCondition::Workspace),
                    capabilities: v
                        .when
                        .iter()
                        .filter_map(|c| match c {
                            ViewCondition::Capability(id) => Some(id.clone()),
                            _ => None,
                        })
                        .collect(),
                    kind: kind(&v.content),
                    attribution: origin_label(&v.origin),
                })
                .collect(),
            activities: p
                .activities()
                .iter()
                .map(|a| WireViewGroup {
                    id: a.id.clone(),
                    title: a.title.clone(),
                    views: a.views.clone(),
                })
                .collect(),
            status: p
                .status_items()
                .iter()
                .map(|s| WireStatusItem {
                    id: s.id.clone(),
                    right: s.side == Side::Right,
                    priority: s.priority,
                    command: s.command.clone(),
                    built_in: s.text == StatusText::BuiltIn,
                    tooltip: s.tooltip.clone(),
                    attribution: origin_label(&s.origin),
                })
                .collect(),
        }
    }

    /// Ask for a page of a shown declarative view. Replaces an earlier
    /// request for the same view (its answer is dropped).
    pub fn view_data_request(
        &mut self,
        view: &str,
        cursor: Option<&str>,
    ) -> Result<WireViewData, BridgeError> {
        if let Some(old) = self.view_requests.calls.remove(view) {
            self.ide.cancel_capability(old);
        }
        let ticket = self
            .ide
            .request_view_data(view, cursor)
            .map_err(BridgeError::Refused)?;
        let data = wire(self.ide.view_data(view, ticket));
        if data == WireViewData::Pending {
            self.view_requests.calls.insert(view.to_owned(), ticket);
        }
        self.view_requests
            .answers
            .insert(view.to_owned(), data.clone());
        Ok(data)
    }

    /// The last answer for `view` (`idle` when not asked for).
    pub fn view_data(&self, view: &str) -> WireViewData {
        self.view_requests
            .answers
            .get(view)
            .cloned()
            .unwrap_or(WireViewData::Idle)
    }

    /// The view is no longer shown: stop its call and forget its answer.
    pub fn view_data_release(&mut self, view: &str) {
        if let Some(ticket) = self.view_requests.calls.remove(view) {
            self.ide.cancel_capability(ticket);
        }
        self.view_requests.answers.remove(view);
    }

    /// Answers that arrived since the last turn.
    pub(crate) fn report_view_data(&mut self) {
        if self.view_requests.calls.is_empty() {
            return;
        }
        let calls: Vec<(String, CallTicket)> = self
            .view_requests
            .calls
            .iter()
            .map(|(v, t)| (v.clone(), *t))
            .collect();
        for (view, ticket) in calls {
            let data = wire(self.ide.view_data(&view, ticket));
            if data == WireViewData::Pending {
                continue;
            }
            self.view_requests.calls.remove(&view);
            self.view_requests.answers.insert(view.clone(), data);
            self.emit(Event::ViewDataChanged { view, stale: false });
        }
    }

    /// Core invalidations that concern presentation: the list itself, or
    /// the data of views shown now.
    pub(crate) fn report_presentation_invalidation(
        &mut self,
        value: &ide_core::invalidations::Invalidation,
    ) {
        use ide_core::invalidations::{Invalidation, RegistryKind};
        if let Invalidation::Registry {
            registry: RegistryKind::Presentation,
        } = value
        {
            // Views that are gone lose their answers.
            let known: Vec<String> = self.view_requests.answers.keys().cloned().collect();
            for view in known {
                if self.ide.presentation().view(&view).is_none() {
                    self.view_data_release(&view);
                }
            }
            self.emit(Event::PresentationChanged);
            return;
        }
        if self.view_requests.answers.is_empty() {
            return;
        }
        let all = matches!(
            value,
            Invalidation::Presentation | Invalidation::Resync { .. }
        );
        let kind = invalidation_kind(value);
        let shown: Vec<String> = self.view_requests.answers.keys().cloned().collect();
        for view in shown {
            let refresh = all
                || self.ide.presentation().view(&view).is_some_and(|d| {
                    kind.as_ref()
                        .is_some_and(|k| d.refresh_on.iter().any(|r| r == k))
                });
            if refresh {
                self.emit(Event::ViewDataChanged { view, stale: true });
            }
        }
    }
}
