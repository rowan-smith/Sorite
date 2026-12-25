//! How core changes reach views. The core marks typed invalidations
//! (PF-004, ADR 0052); the host drains them once per turn and passes them
//! to [`route`], which marks the affected views stale in the [`ViewSet`]
//! (a hidden view only pulls when shown again) and returns what the shell
//! itself must refresh. Nothing here compares state to find changes.
//!
//! Views with no core event yet are listed in [`WITHOUT_EVENTS`]; they
//! pull when shown and after their own actions until the core marks them
//! (requested in the ledger).

use std::collections::BTreeSet;

use ide_core::contracts::{DocumentId, Invalidation, RegistryKind};

use super::views::ViewSet;

/// Views whose data the core does not yet mark when it changes, and why
/// that is acceptable for now.
pub const WITHOUT_EVENTS: &[(&str, &str)] = &[
    (
        "locations",
        "shows the result of a request it made; nothing to invalidate",
    ),
    (
        "hierarchy",
        "shows the tree the person asked for; each answer comes with a Changed event",
    ),
    (
        "frameworks",
        "shows the scan the person asked for; the finished scan marks Search and repaints",
    ),
    (
        "architecture",
        "draws the graph from memory while shown; a finished boundary check marks Diagnostics and repaints",
    ),
    (
        "queries",
        "shows the facts the person asked for; each answer marks Search and repaints",
    ),
];

/// The views an invalidation affects.
pub fn views_for(invalidation: &Invalidation) -> &'static [&'static str] {
    match invalidation {
        Invalidation::Explorer | Invalidation::Roots | Invalidation::Permissions { .. } => {
            &["explorer"]
        }
        Invalidation::Diagnostics { .. } => &["problems"],
        Invalidation::Semantics { .. } => &["outline"],
        Invalidation::Tasks => &["tasks"],
        Invalidation::Debug => &["debug"],
        Invalidation::Terminals | Invalidation::Terminal { .. } => &["terminal"],
        Invalidation::Search => &["search"],
        // Undo history, journalled saves and the refactoring preview.
        Invalidation::History => &["history", "refactoring"],
        // Version control badges are drawn in the Explorer until its own
        // views arrive (NF-019).
        Invalidation::Vcs | Invalidation::VcsDiff { .. } => &["explorer", "vcs"],
        Invalidation::Ai => &["ai"],
        Invalidation::Toolchains => &["toolchains"],
        Invalidation::Resources => &["resources"],
        Invalidation::Tests | Invalidation::Coverage => &["tests"],
        Invalidation::Dependencies => &["dependencies"],
        Invalidation::Profiling => &["profiler"],
        Invalidation::HttpClient => &["http"],
        Invalidation::Documentation => &["documentation"],
        Invalidation::Services { .. } | Invalidation::ServiceSamples { .. } => &["services"],
        Invalidation::Notifications => &["notifications"],
        Invalidation::Extensions | Invalidation::ExtensionSettings { .. } => &["extensions"],
        Invalidation::Output { .. }
        | Invalidation::Registry {
            registry: RegistryKind::OutputChannels,
        } => &["output"],
        _ => &[],
    }
}

/// What the shell refreshes besides views.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Effects {
    /// Views marked stale (built ones only; see [`ViewSet::invalidate`]).
    pub views: BTreeSet<&'static str>,
    /// Pull everything again (`Resync`).
    pub resync: bool,
    /// The command registry changed: menus and the palette list again.
    pub commands: bool,
    /// The presentation registry changed (status items, view titles).
    pub presentation: bool,
    /// Status bar: language, connection or extension state.
    pub status: bool,
    /// The core's notifications changed: the centre reads them (its badge
    /// and the status bar's progress follow it even while it is hidden).
    pub notifications: bool,
    /// Documents whose text changed: (document, revision). Editors follow
    /// them through their replica; previews of them refresh.
    pub documents: Vec<(DocumentId, u64)>,
    /// Documents the core closed: drop their tabs.
    pub closed: Vec<DocumentId>,
    /// Documents whose language results changed: their editors take them
    /// on the next frame.
    pub semantics: Vec<DocumentId>,
    /// The projects may have changed (the core marks `Tasks` when project
    /// discovery starts, finishes or is forgotten): the Explorer's project
    /// views read them again.
    pub projects: bool,
    /// The run configurations, their sessions, or what decides whether
    /// one can start (trust, folders, toolchains, tasks) may have changed:
    /// the toolbar's selection and the run status item are read again.
    pub run: bool,
    /// The installed extensions, their states, grants or settings changed:
    /// the Extensions view and an open extension settings page read again.
    pub extensions: bool,
    /// Icon packs, the colour theme or an appearance setting changed:
    /// the window draws again, and rows, tabs and crumbs resolve their
    /// icons again as they are drawn (NF-R11).
    pub appearance: bool,
    /// The wire kinds of the batch's invalidations (`vcs`, `diagnostics`,
    /// ...): a shown contributed view pulls again when one is in its
    /// `refresh_on` (PF-010).
    pub kinds: BTreeSet<String>,
}

/// Route one drained batch. Bounded by the batch, which the core bounds.
pub fn route(batch: impl IntoIterator<Item = Invalidation>, views: &mut ViewSet) -> Effects {
    let mut fx = Effects::default();
    for inv in batch {
        if let Some(kind) = serde_json::to_value(&inv)
            .ok()
            .and_then(|v| v.get("kind")?.as_str().map(str::to_owned))
        {
            fx.kinds.insert(kind);
        }
        for id in views_for(&inv) {
            fx.views.insert(id);
            views.invalidate(id);
        }
        match inv {
            Invalidation::Resync { .. } => {
                fx.resync = true;
                fx.commands = true;
                fx.presentation = true;
                fx.status = true;
                fx.notifications = true;
                fx.projects = true;
                fx.run = true;
                fx.extensions = true;
                fx.appearance = true;
                views.invalidate_all();
            }
            Invalidation::Registry {
                registry: RegistryKind::Commands,
            } => fx.commands = true,
            Invalidation::Registry {
                registry: RegistryKind::Presentation,
            }
            | Invalidation::Presentation => fx.presentation = true,
            Invalidation::Language { .. } | Invalidation::Target { .. } => fx.status = true,
            Invalidation::Extensions => {
                fx.status = true;
                fx.extensions = true;
            }
            Invalidation::ExtensionSettings { .. } => fx.extensions = true,
            Invalidation::Notifications => fx.notifications = true,
            Invalidation::Appearance { .. } => fx.appearance = true,
            Invalidation::Tasks => {
                fx.projects = true;
                fx.run = true;
            }
            Invalidation::RunConfigurations
            | Invalidation::Toolchains
            | Invalidation::Roots
            | Invalidation::Permissions { .. } => {
                fx.run = true;
                fx.extensions = true;
            }
            Invalidation::Document { doc, revision } => fx.documents.push((doc, revision)),
            Invalidation::DocumentClosed { doc } => fx.closed.push(doc),
            Invalidation::Semantics { doc } => fx.semantics.push(doc),
            _ => {}
        }
    }
    fx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::views::show_view;
    use ide_core::config::WorkbenchLayout;

    #[test]
    fn changes_mark_built_views_and_hidden_ones_pull_once_when_shown() {
        let mut layout = WorkbenchLayout {
            panel_visible: true,
            panel_activity: "problems".into(),
            ..WorkbenchLayout::default()
        };
        let mut set = ViewSet::default();
        let all = |_: &str| true;
        set.frame(&layout, &all);
        let fx = route(
            [
                Invalidation::Diagnostics { doc: None },
                Invalidation::Tasks,
                Invalidation::Registry {
                    registry: RegistryKind::Commands,
                },
            ],
            &mut set,
        );
        assert!(fx.views.contains("problems") && fx.views.contains("tasks"));
        assert!(fx.commands && !fx.resync);
        assert!(!set.is_built("tasks"), "a hidden view builds nothing");
        assert!(
            set.frame(&layout, &all)
                .iter()
                .any(|s| s.id == "problems" && s.refresh)
        );
        show_view(&mut layout, "tasks");
        let shown = set.frame(&layout, &all);
        assert!(shown.iter().any(|s| s.id == "tasks" && s.build));
    }

    #[test]
    fn an_appearance_change_draws_again() {
        let mut set = ViewSet::default();
        let fx = route([Invalidation::Appearance { slot: None }], &mut set);
        assert!(fx.appearance && !fx.resync);
        assert!(fx.kinds.contains("appearance"));
    }

    #[test]
    fn resync_pulls_everything_and_closed_documents_are_reported() {
        let layout = WorkbenchLayout::default();
        let mut set = ViewSet::default();
        set.frame(&layout, &|_| true);
        let doc = DocumentId(7);
        let fx = route(
            [
                Invalidation::DocumentClosed { doc },
                Invalidation::Document { doc, revision: 3 },
                Invalidation::Resync {
                    target: Default::default(),
                },
            ],
            &mut set,
        );
        assert!(fx.resync && fx.presentation && fx.status && fx.commands);
        assert_eq!(fx.closed, [doc]);
        assert_eq!(fx.documents, [(doc, 3)]);
        assert!(set.frame(&layout, &|_| true)[0].refresh);
    }

    #[test]
    fn every_view_has_an_event_or_a_reason() {
        let marked: BTreeSet<&str> = [
            Invalidation::Explorer,
            Invalidation::Diagnostics { doc: None },
            Invalidation::Tasks,
            Invalidation::Debug,
            Invalidation::Terminals,
            Invalidation::Search,
            Invalidation::History,
            Invalidation::Vcs,
            Invalidation::Ai,
            Invalidation::Semantics { doc: DocumentId(1) },
            Invalidation::Toolchains,
            Invalidation::Resources,
            Invalidation::Tests,
            Invalidation::Coverage,
            Invalidation::Dependencies,
            Invalidation::Profiling,
            Invalidation::HttpClient,
            Invalidation::Documentation,
            Invalidation::Services {
                connection: ide_core::contracts::ServiceConnectionId(1),
                nodes: Vec::new(),
            },
            Invalidation::Notifications,
            Invalidation::Extensions,
            Invalidation::Output {
                channel: "notices".into(),
            },
        ]
        .iter()
        .flat_map(views_for)
        .copied()
        .collect();
        for v in crate::model::views::VIEWS {
            let reason = WITHOUT_EVENTS.iter().any(|(id, _)| *id == v.id);
            // The preview follows its document's `Document` invalidation.
            assert!(
                marked.contains(v.id) || reason || v.id == "preview",
                "{} has no event",
                v.id
            );
        }
    }
}
