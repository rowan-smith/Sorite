//! Solution-wide navigation (P4-011): usages and implementations asked
//! of every running language server whose project can reference the
//! symbol, merged into one result list that streams in, grouped by
//! project, with each result's class and the parts that are missing.
//!
//! The project graph (P4-007) decides who is asked: the server of the
//! document's project, and the servers of the projects that depend on it
//! (transitively, bounded). A server that is not running is never started
//! for a query; its project is named as not searched. A selected project
//! configuration or variant that the answering server does not apply is
//! said beside the results ([`Ide::semantic_context`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use ide_languages::lsp::semantic::{SemanticOp, SemanticRequest, SemanticResponse};
use ide_languages::lsp::{ServiceKey, ServiceState};

use super::{LocationItem, LocationList, ResultClass};
use crate::Ide;
use crate::documents::DocumentId;

/// Projects searched beyond the document's own, at most.
pub const MAX_FANOUT_PROJECTS: usize = 32;
/// Extra servers asked for one query, at most.
pub const MAX_FANOUT_SERVERS: usize = 8;
/// Results kept for one query (beyond this the list says it is cut).
pub const MAX_RESULTS: usize = 10_000;

/// A query asked of several servers.
#[derive(Debug)]
pub(super) struct Fanout {
    op: SemanticOp,
    document: DocumentId,
    revision: ide_text::Revision,
    epoch: u64,
    /// The request of the document's own server.
    primary: u64,
    primary_done: bool,
    /// Extra requests by tag: the server asked and its generation.
    extra: HashMap<u64, (ServiceKey, u64)>,
    items: Vec<LocationItem>,
    partial: Vec<String>,
    context: Vec<String>,
    cut: bool,
}

/// Whether a project's explicit selections reach its language server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticContext {
    /// The project's explicit selections: (setting key, value), such as
    /// `project.configuration = Release` or `project.variant = net8.0`.
    pub selected: Vec<(String, String)>,
    /// How far each selection reached, in the order of `selected`.
    pub states: Vec<ContextState>,
    /// Whether the semantic answers for this project follow every
    /// selection: each is at least [`ContextState::Applied`].
    pub applied: bool,
}

/// How far one selected build context reached the project's language
/// server. Each state includes the ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContextState {
    /// Chosen by the person; the server cannot be told about it, so its
    /// answers follow its own default.
    Selected,
    /// The server's launch carries it (its provider changes the launch
    /// for it), but the process answering now was not started from that
    /// launch: it is not running, or it still runs the launch from
    /// before the selection changed.
    Requested,
    /// The process answering now (starting or running) was launched with
    /// it. Sorite changed the launch; the server has not confirmed it.
    Applied,
    /// The server reported evidence that it uses it. No server reports
    /// its build context today, so nothing reaches this state yet.
    Verified,
}

impl ContextState {
    fn words(self) -> &'static str {
        match self {
            Self::Selected => "not applied by its language server",
            Self::Requested => "requested, but its language server has not restarted with it yet",
            Self::Applied => {
                "applied when its language server started, not confirmed by the server"
            }
            Self::Verified => "confirmed by its language server",
        }
    }
}

impl SemanticContext {
    /// A sentence for a result list, when a selection is not applied.
    pub fn note(&self, project: &str) -> Option<String> {
        if self.applied || self.selected.is_empty() {
            return None;
        }
        let (state, chosen) = self.least();
        let tail = match state {
            ContextState::Requested => "results may still follow its previous configuration",
            _ => "results follow the server's default",
        };
        Some(format!(
            "{project}: the selected {} is {}; {tail}",
            chosen.join(" and "),
            state.words()
        ))
    }

    /// One sentence per selection state, for a project's details (also
    /// when every selection is applied), or `None` with no selection.
    pub fn describe(&self, project: &str) -> Option<String> {
        if self.selected.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        for state in [
            ContextState::Selected,
            ContextState::Requested,
            ContextState::Applied,
            ContextState::Verified,
        ] {
            let chosen = self.with_state(state);
            if !chosen.is_empty() {
                parts.push(format!("{} {}", chosen.join(" and "), state.words()));
            }
        }
        Some(format!("{project}: selected {}", parts.join("; ")))
    }

    /// The lowest state any selection reached, and those selections.
    fn least(&self) -> (ContextState, Vec<String>) {
        let state = self
            .states
            .iter()
            .copied()
            .min()
            .unwrap_or(ContextState::Selected);
        (state, self.with_state(state))
    }

    fn with_state(&self, state: ContextState) -> Vec<String> {
        self.selected
            .iter()
            .zip(&self.states)
            .filter(|(_, s)| **s == state)
            .map(|((key, value), _)| {
                format!(
                    "{} {value}",
                    key.strip_prefix("project.").unwrap_or(key.as_str())
                )
            })
            .collect()
    }
}

impl Ide {
    /// How semantic answers for `project` relate to its explicitly
    /// selected configuration, target or environment. A selection is
    /// requested when the project's language server's launch follows it
    /// (P4-022: clangd reads the selected configuration's compile
    /// database, rust-analyzer enables a selected feature variant), and
    /// applied once the process answering was started from that launch.
    /// Anything short of applied leaves the project not applied, so
    /// operations that change code on its strength refuse (P4-013) and
    /// results say so ([`ContextState`]).
    pub fn semantic_context(&self, project: &str) -> SemanticContext {
        let selected = self.project_selections(project);
        if selected.is_empty() {
            return SemanticContext {
                selected,
                states: Vec::new(),
                applied: true,
            };
        }
        let requested = self.requested_selections(project);
        let launched = self.launched_selections(project, &selected);
        let verified = self.verified_selections(project);
        let states: Vec<ContextState> = selected
            .iter()
            .map(|(key, _)| {
                if !requested.contains(key) {
                    ContextState::Selected
                } else if launched.contains(key) && verified.contains(key) {
                    ContextState::Verified
                } else if launched.contains(key) {
                    ContextState::Applied
                } else {
                    ContextState::Requested
                }
            })
            .collect();
        SemanticContext {
            applied: states.iter().all(|s| *s >= ContextState::Applied),
            selected,
            states,
        }
    }

    /// The display name of the project each path belongs to (closest
    /// first), looked up once per folder.
    pub(super) fn label_projects(&self, items: &mut [LocationItem]) {
        let model = self.project_model.model();
        if model.projects.is_empty() {
            return;
        }
        let mut by_folder: HashMap<PathBuf, Option<String>> = HashMap::new();
        for item in items {
            let folder = item
                .path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default();
            let name = by_folder
                .entry(folder)
                .or_insert_with(|| {
                    let m = model.membership(&item.path).into_iter().next()?;
                    let project = &model.projects[m.project];
                    Some(target_of(project, &item.path).unwrap_or_else(|| project.name()))
                })
                .clone();
            item.project = name;
        }
    }

    /// Notes for the projects in `items` whose selections are not applied.
    pub(super) fn context_notes(&self, items: &[LocationItem]) -> Vec<String> {
        let model = self.project_model.model();
        let mut seen = HashSet::new();
        let mut notes = Vec::new();
        for item in items {
            for m in model.membership(&item.path).into_iter().take(1) {
                let project = &model.projects[m.project];
                if seen.insert(m.project)
                    && let Some(note) = self.semantic_context(project.id()).note(&project.name())
                {
                    notes.push(note);
                }
            }
        }
        notes
    }

    /// The servers of the projects that depend on the project `key`
    /// serves (transitively, bounded), other than `key`; and the names of
    /// those projects whose server is not running (not searched).
    fn dependent_services(&self, key: &ServiceKey) -> (Vec<ServiceKey>, Vec<String>) {
        let model = self.project_model.model();
        let Some(start) = model
            .projects
            .iter()
            .position(|p| p.root() == key.root.as_path())
        else {
            return (Vec::new(), Vec::new());
        };
        let mut seen = HashSet::from([start]);
        let mut queue = VecDeque::from([start]);
        let mut dependents = Vec::new();
        while let Some(p) = queue.pop_front() {
            for d in model.dependents(p) {
                if dependents.len() >= MAX_FANOUT_PROJECTS {
                    break;
                }
                if seen.insert(d) {
                    dependents.push(d);
                    queue.push_back(d);
                }
            }
        }
        let mut keys: Vec<ServiceKey> = Vec::new();
        let mut not_searched = Vec::new();
        for d in dependents {
            let project = &model.projects[d];
            let candidate = ServiceKey {
                root: project.root().to_path_buf(),
                server_id: key.server_id.clone(),
                target: key.target.clone(),
            };
            if candidate == *key || keys.contains(&candidate) {
                continue;
            }
            match self.services.state(&candidate) {
                Some(ServiceState::Running | ServiceState::Starting)
                    if keys.len() < MAX_FANOUT_SERVERS =>
                {
                    keys.push(candidate)
                }
                Some(ServiceState::Running | ServiceState::Starting) => not_searched.push(format!(
                    "{}: not searched (more than {MAX_FANOUT_SERVERS} servers would be asked)",
                    project.name()
                )),
                _ => not_searched.push(format!(
                    "{}: not searched (its language server is not running; open one of its files to start it)",
                    project.name()
                )),
            }
        }
        (keys, not_searched)
    }

    /// Ask the dependents' servers the same question as the request just
    /// sent for `id` (tag `primary`), and start collecting the answers.
    pub(super) fn start_fanout(&mut self, id: DocumentId, request: &SemanticRequest, primary: u64) {
        self.semantic.fanout = None;
        let Some(pending) = self.semantic.pending.get(&request.op()) else {
            return;
        };
        let key = pending.key.clone();
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        let (revision, uri, dirty) = (doc.revision(), doc.uri.clone(), doc.is_dirty());
        let Some(uri) = uri else {
            return;
        };
        let (mut keys, mut partial) = self.dependent_services(&key);
        if keys.is_empty() && partial.is_empty() {
            return; // one project: the plain answer is the whole answer
        }
        if dirty && !keys.is_empty() {
            // Other servers read the file from disk: positions in unsaved
            // text would not match.
            partial.push("Dependent projects: not searched (save the file to search them)".into());
            keys.clear();
        }
        let mut extra = HashMap::new();
        for k in keys {
            self.next_tag += 1;
            let tag = self.next_tag;
            match self.services.request(&k, &uri, request, tag) {
                Ok(generation) => {
                    extra.insert(tag, (k, generation));
                }
                Err(err) => partial.push(format!("{}: not searched ({err})", project_label(&k))),
            }
        }
        self.semantic.fanout = Some(Fanout {
            op: request.op(),
            document: id,
            revision,
            epoch: self.permission_epoch,
            primary,
            primary_done: false,
            extra,
            items: Vec::new(),
            partial,
            context: Vec::new(),
            cut: false,
        });
    }

    /// Stop a fan-out (a newer query of the same kind, an edit, a reset):
    /// the servers still asked are cancelled, and a list it was filling
    /// says that not every project answered.
    pub(super) fn cancel_fanout(&mut self, op: SemanticOp) {
        if !self.semantic.fanout.as_ref().is_some_and(|f| f.op == op) {
            return;
        }
        let fanout = self.semantic.fanout.take().expect("checked");
        for (tag, (key, _)) in &fanout.extra {
            self.services.cancel(key, *tag);
        }
        if let Some(list) = self.semantic.locations.as_mut()
            && list.query == fanout.primary
            && list.searching > 0
        {
            list.searching = 0;
            list.partial
                .push("The search stopped before every project answered".into());
        }
    }

    /// The answer of the document's own server for a fan-out query:
    /// merged instead of replacing the list. `false` when no fan-out is
    /// collecting for `tag`. `loading` says why its answer may lack some.
    pub(super) fn fanout_primary(
        &mut self,
        tag: u64,
        items: Vec<LocationItem>,
        loading: Option<String>,
    ) -> bool {
        let Some(fanout) = self.semantic.fanout.as_mut().filter(|f| f.primary == tag) else {
            return false;
        };
        fanout.primary_done = true;
        fanout.partial.extend(loading);
        merge(fanout, items);
        self.publish_fanout();
        true
    }

    /// Cross-language results for the fan-out whose own request was
    /// `query` (P4-015): merged as a separate group. `false` when that
    /// fan-out has finished.
    pub(super) fn fanout_add(&mut self, query: u64, items: Vec<LocationItem>) -> bool {
        let Some(fanout) = self.semantic.fanout.as_mut().filter(|f| f.primary == query) else {
            return false;
        };
        merge(fanout, items);
        self.publish_fanout();
        true
    }

    /// An answer from a dependent's server. `true` when `tag` was one.
    pub(super) fn finish_fanout(
        &mut self,
        tag: u64,
        generation: u64,
        result: &Result<SemanticResponse, String>,
    ) -> bool {
        let Some(fanout) = self.semantic.fanout.as_mut() else {
            return false;
        };
        let Some((key, asked)) = fanout.extra.remove(&tag) else {
            return false;
        };
        let (document, revision, epoch, op) =
            (fanout.document, fanout.revision, fanout.epoch, fanout.op);
        let current = self.documents.get(&document).map(|d| d.revision());
        // References from before an edit are kept; the list says so.
        let kept = op == SemanticOp::References && current.is_some();
        if (current != Some(revision) && !kept) || self.permission_epoch != epoch {
            // The document changed or permissions moved: the whole query
            // is stale, and a list it showed goes with it.
            let primary = self.semantic.fanout.as_ref().map(|f| f.primary);
            self.cancel_fanout(op);
            if self.semantic.locations.as_ref().map(|l| l.query) == primary {
                self.semantic.locations = None;
            }
            return true;
        }
        let note = match result {
            _ if generation != asked => Some("its language server restarted".to_owned()),
            Ok(SemanticResponse::Locations(locations)) => {
                let (items, _) = self.location_items(locations.clone());
                let fanout = self.semantic.fanout.as_mut().expect("checked");
                merge(fanout, items);
                // One started for this query often answers while it loads.
                self.loading_note(&key, self.ready_epoch(&key))
            }
            Ok(_) => Some("unexpected answer".to_owned()),
            Err(message) if message == "cancelled" => None,
            Err(message) => Some(message.clone()),
        };
        if let Some(note) = note {
            let fanout = self.semantic.fanout.as_mut().expect("checked");
            fanout
                .partial
                .push(format!("{}: {note}", project_label(&key)));
        }
        self.publish_fanout();
        true
    }

    /// Show what the fan-out has so far.
    fn publish_fanout(&mut self) {
        let Some(fanout) = self.semantic.fanout.as_ref() else {
            return;
        };
        let mut items = fanout.items.clone();
        self.label_projects(&mut items);
        // Cross-language results (P4-015) come after the server's.
        items.sort_by(|a, b| {
            (
                a.relation.is_some(),
                &a.project,
                a.class,
                &a.path,
                a.position,
            )
                .cmp(&(
                    b.relation.is_some(),
                    &b.project,
                    b.class,
                    &b.path,
                    b.position,
                ))
        });
        let context = self.context_notes(&items);
        let fanout = self.semantic.fanout.as_mut().expect("checked");
        fanout.context = context.clone();
        let searching = fanout.extra.len() + usize::from(!fanout.primary_done);
        let projects: HashSet<&Option<String>> = items.iter().map(|i| &i.project).collect();
        let what = match fanout.op {
            SemanticOp::Implementation => "implementations",
            _ => "references",
        };
        let mut title = format!("{} {what}", items.len());
        if projects.len() > 1 {
            title.push_str(&format!(" in {} projects", projects.len()));
        }
        if fanout.cut {
            title.push_str(&format!(" (first {MAX_RESULTS})"));
        }
        let mut partial = fanout.partial.clone();
        partial.sort();
        partial.dedup();
        let done = searching == 0;
        let query = fanout.primary;
        self.semantic.locations = Some(LocationList {
            query,
            title,
            references: true,
            items,
            partial,
            context,
            searching,
        });
        if done {
            self.semantic.fanout = None;
        }
    }
}

/// The build target a file belongs to inside a project that has several
/// (a solution's projects): the deepest source set holding it, by name.
fn target_of(project: &crate::project_model::ModelProject, path: &Path) -> Option<String> {
    let sets = &project.facts().source_sets;
    let mut targets: Vec<&str> = sets.iter().filter_map(|s| s.target.as_deref()).collect();
    targets.sort();
    targets.dedup();
    if targets.len() < 2 {
        return None;
    }
    sets.iter()
        .filter(|s| path.starts_with(&s.path))
        .max_by_key(|s| s.path.components().count())
        .and_then(|s| s.target.clone())
}

/// A server's project, for notes: the last folder of its root.
fn project_label(key: &ServiceKey) -> String {
    key.root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| key.root.display().to_string())
}

/// Add `items` to the fan-out's results, without duplicates, within the
/// bound.
fn merge(fanout: &mut Fanout, items: Vec<LocationItem>) {
    let mut seen: HashSet<(PathBuf, u32, u32)> = fanout
        .items
        .iter()
        .map(|i| (i.path.clone(), i.position.line, i.position.character))
        .collect();
    for item in items {
        if fanout.items.len() >= MAX_RESULTS {
            fanout.cut = true;
            break;
        }
        if seen.insert((
            item.path.clone(),
            item.position.line,
            item.position.character,
        )) {
            debug_assert!(item.class == ResultClass::Exact || item.relation.is_some());
            fanout.items.push(item);
        }
    }
}
