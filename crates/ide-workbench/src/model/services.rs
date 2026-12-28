//! The Services tool window (DS-002, ADR 0067): the rows of its tree, what
//! is chosen in it, and the question it asks before something is removed or
//! run. The core owns the services; this only says what to show.
//!
//! Rows are built when something changed, not on every frame, and only for
//! what is open. A text filter is applied by a service that can; for the
//! others it narrows what has been read, and the window says so.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use ide_core::Ide;
use ide_core::contracts::{
    ActionPlacement, ContractError, NodeId, ResourceNode, ServiceAction, ServiceClass,
    ServiceConnectionId, ServiceFacet, ServiceFilter, Tone,
};
pub use ide_core::services::SERVICES_VIEW;
use ide_core::services::{
    ConnectionState, ConnectionView, Invoked, OperationState, ServiceConfirmation, ServiceFileView,
    StreamState, StreamView,
};

use super::declarative::cell_text;
use super::service_fields::{FieldsForm, Purpose};
use super::service_log;

/// A row's identity: a connection, or a resource of one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowKey {
    pub connection: ServiceConnectionId,
    /// The path of ids from the top; empty for the connection itself.
    pub path: Vec<NodeId>,
}

impl RowKey {
    pub fn node(&self) -> Option<&NodeId> {
        self.path.last()
    }
}

/// What rows under a resource use now, as a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// What a row stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowKind {
    Connection,
    Resource,
    /// Reading, an error, a limit: words, not a resource.
    Note(NoteKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Busy,
    Error,
    Info,
    /// Reads the next page when chosen.
    More,
    /// The person has to allow the connection first.
    Access,
    /// The person disconnected it.
    Disconnected,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: RowKey,
    pub kind: RowKind,
    /// 1 for a connection.
    pub level: usize,
    /// `None`: nothing can be under it.
    pub expanded: Option<bool>,
    pub icon: Option<String>,
    /// Its declared kind; `None` unless it is a resource.
    pub resource_kind: Option<String>,
    /// The workspace file it is described by.
    pub file: Option<String>,
    pub label: String,
    pub description: String,
    pub status: Option<(String, Tone)>,
    /// Badges and other cells, as text.
    pub cells: Vec<String>,
}

impl Row {
    /// What a screen reader says.
    pub fn name(&self) -> String {
        let status = self.status.as_ref().map(|(s, _)| s.clone());
        std::iter::once(self.label.clone())
            .chain(status)
            .chain(Some(self.description.clone()))
            .chain(self.cells.iter().cloned())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn selectable(&self) -> bool {
        !matches!(self.kind, RowKind::Note(_))
    }
}

/// An action as the window offers it for the selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub action: ServiceAction,
    /// Why it cannot run now.
    pub refused: Option<String>,
}

/// A click's modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pick {
    #[default]
    Only,
    /// Add or take away (Ctrl or Command).
    Toggle,
    /// From the last picked row to this one (Shift).
    Range,
}

/// What is shown of the chosen resource.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum DetailTab {
    #[default]
    Details,
    /// A declared stream.
    Stream(String),
    Measurements,
}

#[derive(Debug, Default)]
pub struct ServicesView {
    /// The tab last chosen: kept for the next resource that has it.
    pub tab: DetailTab,
    /// The stream on screen.
    stream: Option<u64>,
    /// Why there is none.
    pub stream_refused: Option<String>,
    collapsed: BTreeSet<ServiceConnectionId>,
    expanded: BTreeSet<RowKey>,
    selected: BTreeSet<RowKey>,
    /// Where the keyboard is, and where a range starts.
    pub focused: Option<RowKey>,
    anchor: Option<RowKey>,
    /// Move the keyboard focus to `focused` when it is next drawn.
    pub reveal: bool,
    pub filter: String,
    pub facets: BTreeMap<String, String>,
    rows: Vec<Row>,
    fresh: bool,
    /// What the last refused request said.
    pub message: Option<String>,
    /// What the person fills in now.
    pub form: Option<FieldsForm>,
}

fn tone_of(state: &ConnectionState) -> (String, Tone) {
    match state {
        ConnectionState::Idle => ("Not connected".into(), Tone::Neutral),
        ConnectionState::NeedsAccess(_) => ("Not allowed yet".into(), Tone::Warning),
        ConnectionState::Disconnected => ("Disconnected".into(), Tone::Neutral),
        ConnectionState::Connecting => ("Connecting".into(), Tone::Busy),
        ConnectionState::Connected(_) => ("Connected".into(), Tone::Success),
        ConnectionState::Unavailable(_) => ("Unavailable".into(), Tone::Error),
    }
}

impl ServicesView {
    /// Something changed: build the rows again when they are next asked
    /// for.
    pub fn stale(&mut self) {
        self.fresh = false;
    }

    /// The window is drawn. Tells the core what is open, so that it reads
    /// what is missing and keeps what is on screen.
    pub fn shown(&mut self, ide: &mut Ide) {
        ide.services_shown(true);
        for c in ide.service_connections() {
            if !matches!(c.state, ConnectionState::Connected(_)) || self.collapsed.contains(&c.id) {
                continue;
            }
            ide.service_expand(c.id, None);
        }
        // A resource inside a closed group is not on screen.
        for key in self.expanded.iter().filter(|k| self.visible(k)) {
            ide.service_expand(key.connection, key.node());
        }
        self.follow_tab(ide);
    }

    /// Read what the chosen tab shows, and only that.
    fn follow_tab(&mut self, ide: &mut Ide) {
        self.stream = None;
        self.stream_refused = None;
        let mut measured = None;
        if let Some(key) = self.detail_of().cloned()
            && let Some(node) = key.node()
        {
            match self.current_tab(ide) {
                DetailTab::Details => ide.service_open_detail(key.connection, node),
                DetailTab::Stream(stream) => {
                    match ide.service_open_stream(key.connection, node, &stream) {
                        Ok(id) => self.stream = Some(id),
                        Err(err) => self.stream_refused = Some(refusal(&err)),
                    }
                }
                DetailTab::Measurements => {
                    let below = self.measured_rows(ide, &key);
                    let below = below.iter().filter_map(|r| r.key.node().cloned());
                    let nodes: Vec<NodeId> = Some(node.clone()).into_iter().chain(below).collect();
                    measured = Some((key.connection, nodes));
                }
            }
        }
        ide.service_streams_shown(&self.stream.into_iter().collect());
        for c in ide.service_connections() {
            let nodes = measured
                .as_ref()
                .filter(|(id, _)| *id == c.id)
                .map(|(_, nodes)| nodes.as_slice());
            ide.service_measure(c.id, nodes.unwrap_or_default());
        }
    }

    /// The rows directly under this one that have measurements.
    fn measured_rows(&self, ide: &Ide, key: &RowKey) -> Vec<&Row> {
        let connections = ide.service_connections();
        let Some(c) = connections.iter().find(|c| c.id == key.connection) else {
            return Vec::new();
        };
        let has = |kind: &String| c.kind.metrics.iter().any(|m| m.kinds.contains(kind));
        let depth = key.path.len();
        self.rows
            .iter()
            .filter(|r| {
                r.key.connection == key.connection
                    && r.key.path.len() == depth + 1
                    && r.key.path.starts_with(&key.path)
                    && r.selectable()
                    && r.resource_kind.as_ref().is_some_and(has)
            })
            .collect()
    }

    /// What each of the rows under this one uses now: the columns, and a
    /// line for each. `None` when there are none.
    pub fn measured_below(&self, ide: &Ide, key: &RowKey) -> Option<Measured> {
        let rows = self.measured_rows(ide, key);
        let connections = ide.service_connections();
        let c = connections.iter().find(|c| c.id == key.connection)?;
        let kinds: BTreeSet<&String> = rows
            .iter()
            .filter_map(|r| r.resource_kind.as_ref())
            .collect();
        let metrics: Vec<_> = c
            .kind
            .metrics
            .iter()
            .filter(|m| m.kinds.iter().any(|k| kinds.contains(k)))
            .collect();
        (!rows.is_empty()).then(|| Measured {
            columns: Some("Name".to_owned())
                .into_iter()
                .chain(metrics.iter().map(|m| m.title.clone()))
                .collect(),
            rows: rows
                .iter()
                .map(|r| {
                    let view = r.key.node().map(|n| ide.service_measured(c.id, n));
                    let now = |id: &str| {
                        let series = view.iter().flat_map(|v| &v.series);
                        series
                            .filter(|s| s.metric == id)
                            .find_map(|s| Some(service_log::amount(s.unit, *s.samples.last()?)))
                            .unwrap_or_default()
                    };
                    Some(r.label.clone())
                        .into_iter()
                        .chain(metrics.iter().map(|m| now(&m.id)))
                        .collect()
                })
                .collect(),
        })
    }

    /// The tabs of the chosen resource, by what its kind declares.
    pub fn tabs(&self, ide: &Ide) -> Vec<(DetailTab, String)> {
        let mut out = vec![(DetailTab::Details, "Details".to_owned())];
        let Some(key) = self.detail_of() else {
            return out;
        };
        let (Some(c), Some(node)) = (
            ide.service_connections()
                .into_iter()
                .find(|c| c.id == key.connection),
            self.rows
                .iter()
                .find(|r| r.key == *key && r.selectable())
                .and_then(|r| r.resource_kind.as_ref()),
        ) else {
            return out;
        };
        for s in c.kind.streams.iter().filter(|s| s.kinds.contains(node)) {
            out.push((DetailTab::Stream(s.id.clone()), s.title.clone()));
        }
        if c.kind.metrics.iter().any(|m| m.kinds.contains(node)) {
            out.push((DetailTab::Measurements, "Measurements".to_owned()));
        }
        out
    }

    /// The chosen tab, or the details when this resource has no such tab.
    pub fn current_tab(&self, ide: &Ide) -> DetailTab {
        if self.tab != DetailTab::Details && self.tabs(ide).iter().any(|(t, _)| *t == self.tab) {
            self.tab.clone()
        } else {
            DetailTab::Details
        }
    }

    /// Pinned streams that go on out of sight, by id and words.
    pub fn pinned(&self, ide: &Ide) -> Vec<(u64, String)> {
        ide.service_streams()
            .filter(|s| s.kept && Some(s.id) != self.stream)
            .filter(|s| s.state == StreamState::Following)
            .map(|s| (s.id, format!("Still reading {}", s.label)))
            .collect()
    }

    pub fn stream<'a>(&self, ide: &'a Ide) -> Option<&'a StreamView> {
        ide.service_stream(self.stream?)
    }

    fn visible(&self, key: &RowKey) -> bool {
        !self.collapsed.contains(&key.connection)
            && (1..key.path.len()).all(|n| {
                self.expanded.contains(&RowKey {
                    connection: key.connection,
                    path: key.path[..n].to_vec(),
                })
            })
    }

    pub fn rows(&mut self, ide: &Ide) -> &[Row] {
        if !self.fresh {
            self.rows = self.build(ide);
            self.fresh = true;
            let known: BTreeSet<&RowKey> = self
                .rows
                .iter()
                .filter(|r| r.selectable())
                .map(|r| &r.key)
                .collect();
            self.selected.retain(|k| known.contains(k));
            if self.focused.as_ref().is_some_and(|k| !known.contains(k)) {
                self.focused = self.selected.first().cloned();
            }
        }
        &self.rows
    }

    /// The rows as last built.
    pub fn built(&self) -> &[Row] {
        &self.rows
    }

    fn build(&self, ide: &Ide) -> Vec<Row> {
        let mut rows = Vec::new();
        for c in ide.service_connections() {
            let open = !self.collapsed.contains(&c.id);
            let description = match &c.state {
                ConnectionState::Connected(what) => what.clone(),
                _ => c.kind.title.clone(),
            };
            let key = RowKey {
                connection: c.id,
                path: Vec::new(),
            };
            rows.push(Row {
                key: key.clone(),
                kind: RowKind::Connection,
                level: 1,
                expanded: Some(open),
                icon: c.kind.icon.clone(),
                resource_kind: None,
                file: None,
                label: c.name.clone(),
                description,
                status: Some(tone_of(&c.state)),
                cells: Vec::new(),
            });
            if !open {
                continue;
            }
            match &c.state {
                ConnectionState::Connected(_) => {
                    let text = (!c.kind.filters_text)
                        .then(|| self.filter.trim().to_lowercase())
                        .filter(|t| !t.is_empty());
                    if let Some(why) = &c.unwatched {
                        rows.push(note(&key, 2, NoteKind::Info, why.clone()));
                    }
                    self.walk(ide, &c, &key, 2, text.as_deref(), &mut rows);
                }
                ConnectionState::Unavailable(why) => {
                    rows.push(note(&key, 2, NoteKind::Error, why.clone()));
                }
                ConnectionState::NeedsAccess(why) => {
                    rows.push(note(&key, 2, NoteKind::Access, why.clone()));
                }
                ConnectionState::Disconnected => {
                    let words = "You disconnected it.".into();
                    rows.push(note(&key, 2, NoteKind::Disconnected, words));
                }
                ConnectionState::Connecting | ConnectionState::Idle => {
                    rows.push(note(&key, 2, NoteKind::Busy, "Connecting…".into()));
                }
            }
        }
        rows
    }

    /// Add the resources under `parent`. Returns whether any was kept.
    fn walk(
        &self,
        ide: &Ide,
        c: &ConnectionView,
        parent: &RowKey,
        level: usize,
        text: Option<&str>,
        rows: &mut Vec<Row>,
    ) -> bool {
        let Some(list) = ide.service_children(c.id, parent.node()) else {
            rows.push(note(parent, level, NoteKind::Busy, "Reading…".into()));
            return true;
        };
        let mut kept = false;
        for n in &list.nodes {
            let mut key = parent.clone();
            key.path.push(n.id.clone());
            let open = n.has_children && self.expanded.contains(&key);
            let at = rows.len();
            rows.push(self.row(c, n, key.clone(), level, open));
            // Under a resource that matches, everything is shown.
            let matches = text.is_none_or(|t| {
                n.label.to_lowercase().contains(t)
                    || n.description
                        .as_ref()
                        .is_some_and(|d| d.to_lowercase().contains(t))
            });
            let below = open && self.walk(ide, c, &key, level + 1, text.filter(|_| !matches), rows);
            // A closed group may hold matches nobody read.
            if matches || below || (n.has_children && !open) {
                kept = true;
            } else {
                rows.truncate(at);
            }
        }
        if let Some(why) = &list.error {
            rows.push(note(parent, level, NoteKind::Error, why.clone()));
        } else if list.loading && list.nodes.is_empty() {
            rows.push(note(parent, level, NoteKind::Busy, "Reading…".into()));
        } else if list.nodes.is_empty() {
            let filtered = !self.filter.trim().is_empty() || !self.facets.is_empty();
            let words = if filtered {
                "No matches"
            } else {
                "Nothing here"
            };
            rows.push(note(parent, level, NoteKind::Info, words.into()));
        }
        if list.full {
            rows.push(note(
                parent,
                level,
                NoteKind::Info,
                "More was left out: this is as much as Sorite keeps. Filter to see the rest."
                    .into(),
            ));
        } else if list.more {
            let of = list.total.map(|t| format!(" of {t}")).unwrap_or_default();
            let words = if list.loading {
                "Reading more…".to_owned()
            } else {
                format!("{}{of} read. Read More", list.nodes.len())
            };
            rows.push(note(parent, level, NoteKind::More, words));
        }
        if list.truncated {
            rows.push(note(
                parent,
                level,
                NoteKind::Info,
                "Some of this was cut or cleaned to fit Sorite's limits.".into(),
            ));
        }
        kept
    }

    fn row(
        &self,
        c: &ConnectionView,
        n: &ResourceNode,
        key: RowKey,
        level: usize,
        open: bool,
    ) -> Row {
        Row {
            key,
            kind: RowKind::Resource,
            level,
            expanded: n.has_children.then_some(open),
            icon: c.kind.resource_kind(&n.kind).and_then(|k| k.icon.clone()),
            resource_kind: Some(n.kind.clone()),
            file: n.file.clone(),
            label: n.label.clone(),
            description: n.description.clone().unwrap_or_default(),
            status: n.status.as_ref().map(|s| (s.label.clone(), s.tone)),
            cells: n
                .cells
                .iter()
                .map(cell_text)
                .filter(|t| !t.is_empty())
                .collect(),
        }
    }

    /// What to say while there are no connections: also which declared
    /// services this build cannot reach, and why.
    pub fn empty_message(ide: &Ide) -> String {
        let mut out = "No services yet. Add one to see what it runs and to control it.".to_owned();
        for k in ide.service_kinds() {
            if let Some(why) = &k.off {
                out.push_str(&format!("\n{}: {why}", k.descriptor.title));
            }
        }
        out
    }

    // ---- choosing ---------------------------------------------------------

    pub fn is_selected(&self, key: &RowKey) -> bool {
        self.selected.contains(key)
    }

    pub fn selected(&self) -> impl Iterator<Item = &RowKey> {
        self.selected.iter()
    }

    /// Open or close a row.
    pub fn toggle(&mut self, key: &RowKey) {
        if key.path.is_empty() {
            if !self.collapsed.remove(&key.connection) {
                self.collapsed.insert(key.connection);
            }
        } else if !self.expanded.remove(key) {
            self.expanded.insert(key.clone());
        }
        self.fresh = false;
    }

    /// Pick row `at` of the rows last built.
    pub fn pick(&mut self, at: usize, how: Pick) {
        let Some(row) = self.rows.get(at).filter(|r| r.selectable()) else {
            return;
        };
        let key = row.key.clone();
        self.message = None;
        match how {
            Pick::Only => {
                self.selected.clear();
                self.selected.insert(key.clone());
                self.anchor = Some(key.clone());
            }
            Pick::Toggle => {
                if !self.selected.remove(&key) {
                    self.selected.insert(key.clone());
                }
                self.anchor = Some(key.clone());
            }
            Pick::Range => {
                let from = self
                    .anchor
                    .as_ref()
                    .and_then(|a| self.rows.iter().position(|r| r.key == *a && r.selectable()))
                    .unwrap_or(at);
                self.selected = self.rows[from.min(at)..=from.max(at)]
                    .iter()
                    .filter(|r| r.selectable())
                    .map(|r| r.key.clone())
                    .collect();
            }
        }
        self.focused = Some(key);
    }

    /// The row an arrow leads to from `at`; Left and Right also open and
    /// close.
    pub fn step(&mut self, at: usize, key: super::declarative::TreeKey) {
        use super::declarative::TreeKey as K;
        let selectable = |i: &usize| self.rows[*i].selectable();
        let Some(row) = self.rows.get(at) else {
            return;
        };
        let to = match key {
            K::Down => (at + 1..self.rows.len()).find(selectable),
            K::Up => (0..at).rev().find(selectable),
            K::Home => (0..self.rows.len()).find(selectable),
            K::End => (0..self.rows.len()).rev().find(selectable),
            K::Right if row.expanded == Some(false) => {
                let key = row.key.clone();
                self.toggle(&key);
                None
            }
            K::Right => (at + 1..self.rows.len())
                .take(1)
                .find(|i| self.rows[*i].level > row.level && selectable(i)),
            K::Left if row.expanded == Some(true) => {
                let key = row.key.clone();
                self.toggle(&key);
                None
            }
            K::Left => (0..at)
                .rev()
                .find(|i| self.rows[*i].level < row.level && selectable(i)),
            K::Enter => {
                if row.expanded.is_some() {
                    let key = row.key.clone();
                    self.toggle(&key);
                }
                None
            }
        };
        if let Some(to) = to {
            self.pick(to, Pick::Only);
            self.reveal = true;
        }
    }

    /// Choose a connection's own row.
    pub fn choose_connection(&mut self, connection: ServiceConnectionId) {
        let key = RowKey {
            connection,
            path: Vec::new(),
        };
        self.selected = BTreeSet::from([key.clone()]);
        self.anchor = Some(key.clone());
        self.focused = Some(key);
    }

    /// The one selected row, whose details are shown.
    pub fn detail_of(&self) -> Option<&RowKey> {
        let mut all = self.selected.iter();
        all.next().filter(|_| all.next().is_none())
    }

    // ---- narrowing --------------------------------------------------------

    /// Facets of the shown connections, once each.
    pub fn facet_choices(ide: &Ide) -> Vec<ServiceFacet> {
        let mut out: Vec<ServiceFacet> = Vec::new();
        for c in ide.service_connections() {
            for f in &c.kind.facets {
                if out.iter().all(|o| o.id != f.id) {
                    out.push(f.clone());
                }
            }
        }
        out
    }

    /// Give every connection the filter as it is now.
    pub fn apply_filter(&mut self, ide: &mut Ide) {
        for c in ide.service_connections() {
            ide.service_filter(
                c.id,
                ServiceFilter {
                    text: self.filter.clone(),
                    facets: self.facets.clone(),
                },
            );
        }
        self.fresh = false;
    }

    /// Some connection only narrows what was read.
    pub fn filters_read_only(&self, ide: &Ide) -> bool {
        !self.filter.trim().is_empty()
            && ide
                .service_connections()
                .iter()
                .any(|c| !c.kind.filters_text)
    }

    // ---- acting -----------------------------------------------------------

    /// The connection and resources an action would take: the selection,
    /// when it is resources of one connection.
    fn targets(&self) -> Option<(ServiceConnectionId, Vec<NodeId>)> {
        let connection = self.selected.first()?.connection;
        let nodes: Option<Vec<NodeId>> = self
            .selected
            .iter()
            .map(|k| {
                (k.connection == connection)
                    .then(|| k.node().cloned())
                    .flatten()
            })
            .collect();
        Some((connection, nodes?))
    }

    /// The actions that apply to everything selected, at `place`.
    pub fn offers(&self, ide: &Ide, place: ActionPlacement) -> Vec<Offer> {
        let Some((id, nodes)) = self.targets() else {
            return Vec::new();
        };
        let Some(c) = ide.service_connections().into_iter().find(|c| c.id == id) else {
            return Vec::new();
        };
        c.kind
            .actions
            .iter()
            .filter(|a| a.is_placed(place))
            .filter_map(|a| {
                let refused = match ide.service_action_check(id, &a.id, &nodes) {
                    Ok(()) => None,
                    // It is for other kinds of resources.
                    Err(ContractError::Unsupported) => return None,
                    Err(err) => Some(refusal(&err)),
                };
                Some(Offer {
                    action: a.clone(),
                    refused,
                })
            })
            .collect()
    }

    /// Ask for `action` on the selection. A question comes back through
    /// [`Ide::service_confirmation`].
    pub fn act(&mut self, ide: &mut Ide, action: &str) {
        let Some((id, nodes)) = self.targets() else {
            return;
        };
        self.message = None;
        let wanted = ide
            .service_connections()
            .into_iter()
            .find(|c| c.id == id)
            .and_then(|c| c.kind.action(action).cloned())
            .filter(|a| !a.fields.is_empty());
        if let Some(a) = wanted {
            let names: Vec<String> = self
                .rows
                .iter()
                .filter(|r| r.selectable() && self.selected.contains(&r.key))
                .map(|r| r.label.clone())
                .collect();
            self.form = Some(FieldsForm {
                purpose: Purpose::Action {
                    connection: id,
                    action: a.id,
                    nodes,
                },
                button: a.title.trim_end_matches('…').to_owned(),
                title: a.title.trim_end_matches('…').to_owned(),
                about: names.join(", "),
                fields: a.fields,
                values: BTreeMap::new(),
                error: None,
            });
            return;
        }
        self.message = match ide.service_invoke(id, action, &nodes) {
            Ok(Invoked::Confirm(_) | Invoked::Started(_) | Invoked::Preparing) => None,
            Err(err) => Some(refusal(&err)),
        };
    }

    /// The workspace file that describes the one chosen resource, and its
    /// service.
    pub fn file(&self, ide: &Ide) -> Option<(String, ServiceFileView)> {
        let key = self.detail_of()?;
        let id = self.rows.iter().find(|r| &r.key == key)?.file.as_ref()?;
        let c = ide
            .service_connections()
            .into_iter()
            .find(|c| c.id == key.connection)?;
        let service = c.kind.id.as_str().to_owned();
        let file = ide
            .service_files(&service)
            .into_iter()
            .find(|f| &f.file.id == id)?;
        Some((service, file))
    }

    /// Why files that describe resources are not read, for the services
    /// that have such files.
    pub fn files_note(ide: &Ide) -> Option<String> {
        let mut held: Vec<String> = ide
            .service_connections()
            .iter()
            .filter(|c| ide.service_files_held_back(c.kind.id.as_str()))
            .map(|c| c.kind.title.clone())
            .collect();
        held.dedup();
        (!held.is_empty()).then(|| {
            format!(
                "Files for {} in the open folders are not read: a folder there may not run \
                 programs.",
                held.join(", ")
            )
        })
    }

    /// Answer the question.
    pub fn answer(&mut self, ide: &mut Ide, question: u64, yes: bool) {
        self.message = None;
        if !yes {
            ide.service_decline();
        } else if let Err(err) = ide.service_confirm(question) {
            self.message = Some(match err {
                ContractError::Stale => {
                    "Nothing was done: something you were asked about changed meanwhile. \
                     Try again."
                        .into()
                }
                err => refusal(&err),
            });
        }
    }

    /// What is running or ended last on the connection of the selection,
    /// newest first, at most `max`.
    pub fn operations(&self, ide: &Ide, max: usize) -> Vec<(u64, String, OperationState)> {
        let Some(id) = self
            .selected
            .first()
            .map(|k| k.connection)
            .or_else(|| ide.service_connections().first().map(|c| c.id))
        else {
            return Vec::new();
        };
        ide.service_operations(id)
            .into_iter()
            .rev()
            .take(max)
            .map(|o| {
                (
                    o.id,
                    format!("{} {}", o.title, o.targets.join(", ")),
                    o.state,
                )
            })
            .collect()
    }
}

pub(super) fn refusal(err: &ContractError) -> String {
    match err {
        ContractError::Stale => "It changed or went away. Try again.".into(),
        ContractError::Denied { reason, .. } => reason.clone(),
        ContractError::Limit { what } => what.clone(),
        other => other.to_string(),
    }
}

fn note(parent: &RowKey, level: usize, kind: NoteKind, words: String) -> Row {
    Row {
        key: parent.clone(),
        kind: RowKind::Note(kind),
        level,
        expanded: None,
        icon: None,
        resource_kind: None,
        file: None,
        label: words,
        description: String::new(),
        status: None,
        cells: Vec::new(),
    }
}

/// What the confirmation says besides the names: what the action may do,
/// in Sorite's own words. The provider's sentence is shown apart from it.
pub fn consequences(q: &ServiceConfirmation) -> Vec<&'static str> {
    let mut out = Vec::new();
    for class in &q.classes {
        out.push(match class {
            ServiceClass::Inspect => continue,
            ServiceClass::Operate => "It changes something that is running or stored there.",
            ServiceClass::Destroy => "It removes things for good. Sorite cannot bring them back.",
            ServiceClass::Execute => "It runs code in the service.",
        });
    }
    out
}

/// Text of a line of Markdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStyle {
    Plain,
    Strong,
    Code,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownLine {
    Heading(String),
    Bullet(Vec<(String, RunStyle)>),
    Text(Vec<(String, RunStyle)>),
    Code(String),
    Gap,
}

/// The parts of Markdown a detail may use: headings, lists, paragraphs,
/// bold and code. Everything else, HTML, links and images among it, stays
/// the text it is.
pub fn markdown(text: &str) -> Vec<MarkdownLine> {
    let mut out = Vec::new();
    let mut code = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            code = !code;
            continue;
        }
        if code {
            out.push(MarkdownLine::Code(line.to_owned()));
            continue;
        }
        let heading = trimmed.trim_start_matches('#');
        if heading.len() < trimmed.len() && heading.starts_with(' ') {
            out.push(MarkdownLine::Heading(heading.trim().to_owned()));
        } else if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            out.push(MarkdownLine::Bullet(runs(item)));
        } else if trimmed.is_empty() {
            if !matches!(out.last(), None | Some(MarkdownLine::Gap)) {
                out.push(MarkdownLine::Gap);
            }
        } else {
            match out.last_mut() {
                // A paragraph goes on over its lines.
                Some(MarkdownLine::Text(last)) => {
                    last.push((" ".into(), RunStyle::Plain));
                    last.extend(runs(trimmed));
                }
                _ => out.push(MarkdownLine::Text(runs(trimmed))),
            }
        }
    }
    if out.last() == Some(&MarkdownLine::Gap) {
        out.pop();
    }
    out
}

fn runs(text: &str) -> Vec<(String, RunStyle)> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let styled = [("**", RunStyle::Strong), ("`", RunStyle::Code)]
            .into_iter()
            .find_map(|(mark, style)| {
                let inner = rest.strip_prefix(mark)?;
                let end = inner.find(mark).filter(|e| *e > 0)?;
                Some((&inner[..end], &inner[end + mark.len()..], style))
            });
        if let Some((inner, after, style)) = styled {
            if !plain.is_empty() {
                out.push((std::mem::take(&mut plain), RunStyle::Plain));
            }
            out.push((inner.to_owned(), style));
            rest = after;
        } else {
            let mut chars = rest.chars();
            plain.extend(chars.next());
            rest = chars.as_str();
        }
    }
    if !plain.is_empty() {
        out.push((plain, RunStyle::Plain));
    }
    out
}

/// Which rows of the tree show which resource, for tests.
pub fn labels(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|r| format!("{}{}", "  ".repeat(r.level - 1), r.label))
        .collect()
}

/// Sensitive values the person asked to see, by resource, section and row.
#[derive(Debug, Default)]
pub struct Revealed(HashMap<RowKey, BTreeSet<(usize, usize)>>);

impl Revealed {
    pub fn is(&self, key: &RowKey, field: (usize, usize)) -> bool {
        self.0.get(key).is_some_and(|s| s.contains(&field))
    }

    /// Show or hide a value; the core decides whether it may be shown.
    pub fn toggle(&mut self, ide: &mut Ide, key: &RowKey, field: (usize, usize)) {
        let Some(node) = key.node() else {
            return;
        };
        let set = self.0.entry(key.clone()).or_default();
        let show = set.insert(field);
        if !show {
            set.remove(&field);
        }
        ide.service_reveal(key.connection, node, field.0, field.1, show);
    }

    /// Only the shown resource keeps its values open.
    pub fn keep(&mut self, ide: &mut Ide, shown: Option<&RowKey>) {
        let gone: Vec<RowKey> = self
            .0
            .keys()
            .filter(|k| Some(*k) != shown)
            .cloned()
            .collect();
        for key in gone {
            let fields = self.0.remove(&key).unwrap_or_default();
            if let Some(node) = key.node() {
                for (s, r) in fields {
                    ide.service_reveal(key.connection, node, s, r, false);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use ide_core::services::synthetic::Control;
    use ide_core::{IdeOptions, config::ConfigPaths};

    struct Fixture {
        _dir: tempfile::TempDir,
        ide: Ide,
        control: Arc<Control>,
        view: ServicesView,
        id: ServiceConnectionId,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
        let control = ide.register_synthetic_service();
        let id = ide.connect_synthetic_service("Farm");
        Fixture {
            _dir: dir,
            ide,
            control,
            view: ServicesView::default(),
            id,
        }
    }

    impl Fixture {
        fn wait(&mut self, what: &str, done: impl Fn(&[String]) -> bool) -> Vec<String> {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                self.ide.poll(Instant::now());
                self.ide.take_invalidations();
                self.view.stale();
                self.view.shown(&mut self.ide);
                let shown = labels(self.view.rows(&self.ide));
                if done(&shown) {
                    return shown;
                }
                assert!(Instant::now() < deadline, "never {what}: {shown:?}");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        fn at(&mut self, label: &str) -> usize {
            self.view
                .rows(&self.ide)
                .iter()
                .position(|r| r.label == label)
                .unwrap_or_else(|| panic!("no row {label}"))
        }

        fn toggle(&mut self, label: &str) {
            let at = self.at(label);
            let key = self.view.rows(&self.ide)[at].key.clone();
            self.view.toggle(&key);
        }
    }

    #[test]
    fn an_empty_window_says_which_services_cannot_be_reached() {
        let dir = tempfile::tempdir().unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
        ide.register_service_kind(ide_core::services::synthetic::descriptor())
            .unwrap();
        assert_eq!(
            ServicesView::empty_message(&ide),
            "No services yet. Add one to see what it runs and to control it.\n\
             Example farm: this build of Sorite has no provider for it"
        );
        ide.register_synthetic_service();
        assert!(!ServicesView::empty_message(&ide).contains("Example farm"));
    }

    #[test]
    fn groups_open_on_request_and_closed_ones_are_not_read() {
        let mut f = fixture();
        let shown = f.wait("groups", |r| r.len() == 4);
        assert_eq!(shown, ["Farm", "  Workers", "  Stores", "  Jobs"]);
        f.toggle("Workers");
        f.wait("workers", |r| r.contains(&"    mailer".into()));
        let row = f.at("mailer");
        let row = &f.view.rows(&f.ide)[row];
        assert_eq!(row.name(), "mailer, Running, queue-1, 7 jobs");
        assert_eq!(row.icon.as_deref(), Some("gear"));
        assert_eq!(
            f.control
                .children_calls
                .load(std::sync::atomic::Ordering::SeqCst),
            2
        );
        f.toggle("Farm");
        assert_eq!(labels(f.view.rows(&f.ide)), ["Farm"]);
    }

    #[test]
    fn rows_are_picked_alone_in_ranges_and_one_by_one() {
        let mut f = fixture();
        f.wait("groups", |r| r.len() == 4);
        f.toggle("Workers");
        f.wait("workers", |r| r.contains(&"    billing-export".into()));
        let (a, b) = (f.at("mailer"), f.at("thumbnails"));
        f.view.pick(a, Pick::Only);
        assert!(f.view.detail_of().is_some());
        f.view.pick(b, Pick::Range);
        assert_eq!(f.view.selected().count(), 3);
        assert!(f.view.detail_of().is_none(), "details are of one");
        f.view.pick(a, Pick::Toggle);
        assert_eq!(f.view.selected().count(), 2);
        let all = f.view.offers(&f.ide, ActionPlacement::Toolbar);
        assert_eq!(
            all.iter()
                .map(|o| (o.action.id.as_str(), o.refused.as_deref()))
                .collect::<Vec<_>>(),
            [
                ("start", Some("Farm may not be used to operate")),
                ("stop", Some("Farm may not be used to operate")),
                ("remove", Some("Farm may not be used to destroy")),
                ("terminal", Some("Open Terminal is for one at a time")),
            ]
        );
        // A group has no actions.
        let group = f.at("Stores");
        f.view.pick(group, Pick::Only);
        assert!(f.view.offers(&f.ide, ActionPlacement::Toolbar).is_empty());
    }

    /// DS-017.
    #[test]
    fn each_row_below_has_its_figures_in_a_table() {
        let mut f = fixture();
        f.wait("groups", |r| r.len() == 4);
        f.toggle("Workers");
        f.wait("workers", |r| r.contains(&"    mailer".into()));
        f.view.rows(&f.ide);
        let at = f.at("Workers");
        let group = f.view.built()[at].key.clone();
        let table = f.view.measured_below(&f.ide, &group).unwrap();
        assert_eq!(table.columns, ["Name", "Processor", "Memory"]);
        assert!(table.rows.iter().any(|r| *r == ["mailer", "", ""]));
        // A worker has nothing under it.
        let at = f.at("mailer");
        let mailer = f.view.built()[at].key.clone();
        assert_eq!(f.view.measured_below(&f.ide, &mailer), None);
        f.ide
            .service_measure(mailer.connection, &[mailer.node().unwrap().clone()]);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            f.control.measure();
            f.ide.poll(Instant::now());
            let table = f.view.measured_below(&f.ide, &group).unwrap();
            let row = table.rows.iter().find(|r| r[0] == "mailer").unwrap();
            if row[2].ends_with(" MiB") && row[1].ends_with('%') {
                break;
            }
            assert!(Instant::now() < deadline, "{row:?}");
        }
    }

    #[test]
    fn tabs_follow_the_resource_and_only_the_shown_one_is_read() {
        use std::sync::atomic::Ordering;
        let mut f = fixture();
        f.wait("groups", |r| r.len() == 4);
        f.toggle("Workers");
        f.toggle("Stores");
        f.wait("both", |r| {
            r.contains(&"    mailer".into()) && r.contains(&"    store-1".into())
        });
        let mailer = f.at("mailer");
        f.view.pick(mailer, Pick::Only);
        let titles = |f: &Fixture| -> Vec<String> {
            f.view.tabs(&f.ide).into_iter().map(|(_, t)| t).collect()
        };
        assert_eq!(titles(&f), ["Details", "Log", "History", "Measurements"]);
        f.view.tab = DetailTab::Stream("log".into());
        let details = f.control.detail_calls.load(Ordering::SeqCst);
        let mut log = crate::model::service_log::LogView::default();
        let deadline = Instant::now() + Duration::from_secs(20);
        while log.matches().len() < 40 {
            f.view.shown(&mut f.ide);
            f.ide.poll(Instant::now());
            if let Some(s) = f.view.stream(&f.ide) {
                log.pull(&f.ide, s);
            }
            assert!(Instant::now() < deadline);
        }
        assert_eq!(f.control.detail_calls.load(Ordering::SeqCst), details);
        assert!(!log.left_out());
        log.search = "TRYING".into();
        assert_eq!(log.matches().len(), 3);
        assert_eq!(
            log.text().lines().next().unwrap(),
            "08:30:12 could not reach queue-1, trying again"
        );
        // Paused: what comes is counted, not shown.
        log.paused = true;
        f.control.write("trying once more");
        let s = f.view.stream(&f.ide).unwrap().clone();
        while log.waiting(&f.ide, &s) == 0 {
            f.ide.poll(Instant::now());
            assert!(Instant::now() < deadline);
        }
        log.pull(&f.ide, &s);
        assert_eq!(log.matches().len(), 3);
        log.paused = false;
        log.pull(&f.ide, &s);
        assert_eq!(log.matches().len(), 4);

        // A store has no log: its details are shown, and the log is back
        // with the next worker.
        let store = f.at("store-1");
        f.view.pick(store, Pick::Only);
        assert_eq!(titles(&f), ["Details"]);
        assert_eq!(f.view.current_tab(&f.ide), DetailTab::Details);
        f.view.pick(mailer, Pick::Only);
        assert_eq!(f.view.current_tab(&f.ide), DetailTab::Stream("log".into()));
        f.view.tab = DetailTab::Measurements;
        f.view.shown(&mut f.ide);
        while f.control.samplers() == 0 {
            assert!(Instant::now() < deadline);
        }
        f.view.tab = DetailTab::Details;
        f.view.shown(&mut f.ide);
        while f.control.samplers() != 0 {
            assert!(Instant::now() < deadline);
        }
    }

    #[test]
    fn a_question_answered_with_no_does_nothing() {
        let mut f = fixture();
        f.ide.service_allow_for_test(f.id, ServiceClass::Destroy);
        f.wait("groups", |r| r.len() == 4);
        f.toggle("Workers");
        f.wait("workers", |r| r.contains(&"    mailer".into()));
        let at = f.at("mailer");
        f.view.pick(at, Pick::Only);
        f.view.act(&mut f.ide, "remove");
        let q = f.ide.service_confirmation().unwrap().clone();
        assert_eq!(
            consequences(&q),
            ["It removes things for good. Sorite cannot bring them back."]
        );
        f.view.answer(&mut f.ide, q.id, false);
        assert!(f.ide.service_confirmation().is_none());
        f.view.answer(&mut f.ide, q.id, true);
        assert!(f.view.message.as_ref().unwrap().starts_with("Nothing was"));
        assert!(f.control.invocations.lock().unwrap().is_empty());
    }

    #[test]
    fn a_filter_reaches_the_service_and_the_rest_says_no_matches() {
        let mut f = fixture();
        f.wait("groups", |r| r.len() == 4);
        f.toggle("Workers");
        f.wait("workers", |r| r.contains(&"    mailer".into()));
        f.view.filter = "index".into();
        f.view.apply_filter(&mut f.ide);
        assert!(!f.view.filters_read_only(&f.ide));
        f.wait("one", |r| {
            r.contains(&"    indexer".into()) && !r.contains(&"    mailer".into())
        });
        f.view.filter = "nothing like it".into();
        f.view.apply_filter(&mut f.ide);
        f.wait("none", |r| r.contains(&"    No matches".into()));
    }

    #[test]
    fn arrows_move_open_and_close() {
        use super::super::declarative::TreeKey as K;
        let mut f = fixture();
        f.wait("groups", |r| r.len() == 4);
        f.view.pick(0, Pick::Only);
        f.view.step(0, K::Down);
        assert_eq!(f.view.focused.as_ref().unwrap().path.len(), 1);
        f.view.step(1, K::Right);
        f.wait("workers", |r| r.contains(&"    mailer".into()));
        f.view.step(1, K::Right);
        let at = f.at("mailer");
        let key = f.view.rows(&f.ide)[at].key.clone();
        assert_eq!(f.view.focused, Some(key));
        f.view.step(at, K::Left);
        assert_eq!(f.view.focused.as_ref().unwrap().path.len(), 1);
        f.view.step(1, K::Left);
        assert!(!labels(f.view.rows(&f.ide)).contains(&"    mailer".into()));
    }

    #[test]
    fn markdown_keeps_what_it_does_not_know_as_text() {
        use RunStyle::{Code, Plain, Strong};
        let run = |t: &str, s| (t.to_owned(), s);
        assert_eq!(
            markdown(
                "## Notes\nSends **mail**\nin `batches`.\n\n- one\n<b>x</b> [a](http://b) ** `\n```\n**raw**\n```\n"
            ),
            [
                MarkdownLine::Heading("Notes".into()),
                MarkdownLine::Text(vec![
                    run("Sends ", Plain),
                    run("mail", Strong),
                    run(" ", Plain),
                    run("in ", Plain),
                    run("batches", Code),
                    run(".", Plain),
                ]),
                MarkdownLine::Gap,
                MarkdownLine::Bullet(vec![run("one", Plain)]),
                MarkdownLine::Text(vec![run("<b>x</b> [a](http://b) ** `", Plain)]),
                MarkdownLine::Code("**raw**".into()),
            ]
        );
    }
}
