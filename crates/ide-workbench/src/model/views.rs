//! Where each view lives: the left and right side bars and the bottom
//! panel, over the core's stored `WorkbenchLayout` (kept per workspace by
//! [`super::layouts`]). A port of the WebView workbench's `dock.ts` with
//! the same rules, plus [`ViewSet`]: views are built lazily, only when
//! shown, and a hidden view does no work (its counters prove it).
//!
//! [`VIEWS`] are the window's first-party views. Views that extensions
//! contribute through the core's presentation registry (PF-010) join them
//! through [`set_contributed`] (NF-022) and are placed by the same rules:
//! nothing here special-cases a view by id.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use ide_core::presentation::{PresentationRegistry, ViewContent, ViewModelKind};

use ide_core::config::WorkbenchLayout;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dock {
    Left,
    Right,
    Bottom,
}

impl Dock {
    pub const ALL: [Dock; 3] = [Dock::Left, Dock::Right, Dock::Bottom];

    /// The name stored in `WorkbenchLayout::docks`.
    pub fn name(self) -> &'static str {
        match self {
            Dock::Left => "left",
            Dock::Right => "right",
            Dock::Bottom => "bottom",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "left" => Some(Dock::Left),
            "right" => Some(Dock::Right),
            "bottom" => Some(Dock::Bottom),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewDef {
    pub id: &'static str,
    pub title: &'static str,
    pub dock: Dock,
    /// On its activity bar by default (unified UI U6, U7). Other views
    /// are reached through the View menu, the palette and the bar's own
    /// menu until the user puts them on the bar ([`BarChoices`]).
    pub bar: bool,
    /// `Some` for a view an extension contributed: drawn by the window's
    /// own components from the data of the core's capability (PF-010).
    pub declarative: Option<ViewModelKind>,
    /// The icon a contributed view names, from the host's set.
    pub icon: Option<&'static str>,
}

const fn view(id: &'static str, title: &'static str, dock: Dock, bar: bool) -> ViewDef {
    ViewDef {
        id,
        title,
        dock,
        bar,
        declarative: None,
        icon: None,
    }
}

/// Distinct contributed ids and titles kept for the process (each is
/// stored once, whatever the number of registrations). Past this, further
/// contributed views are not offered.
pub const MAX_INTERNED: usize = 512;

static INTERNED: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

/// `text` as a string that lives as long as the process, stored once.
/// None when [`MAX_INTERNED`] distinct strings are already kept.
fn intern(text: &str) -> Option<&'static str> {
    let mut set = INTERNED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(kept) = set.get(text) {
        return Some(kept);
    }
    if set.len() >= MAX_INTERNED {
        return None;
    }
    let kept: &'static str = Box::leak(text.to_owned().into_boxed_str());
    set.insert(kept);
    Some(kept)
}

thread_local! {
    /// The contributed views of the window on this (the interface) thread.
    static CONTRIBUTED: RefCell<Vec<ViewDef>> = const { RefCell::new(Vec::new()) };
}

/// The views extensions contribute in `registry`, as the window places
/// them: declarative views only (an isolated view is refused by the core
/// until an enforceable boundary exists), never one that shadows a
/// first-party view, off the activity bar by default (U6, U11: the person
/// puts it there; it is reachable through the View menu and the palette).
pub fn contributed_views(registry: &PresentationRegistry) -> Vec<ViewDef> {
    registry
        .views()
        .iter()
        .filter(|v| VIEWS.iter().all(|b| b.id != v.id))
        .filter_map(|v| {
            // A built-in view outside [`VIEWS`] is a first-party
            // contribution (the AI workbench's, AW-004): the window draws
            // it with a renderer chosen by its id, or says it cannot.
            let declarative = match &v.content {
                ViewContent::Declarative { model, .. } | ViewContent::Packaged { model } => {
                    Some(*model)
                }
                ViewContent::BuiltIn if v.origin == ide_core::contracts::Origin::BuiltIn => None,
                _ => return None,
            };
            Some(ViewDef {
                id: intern(&v.id)?,
                title: intern(&v.title)?,
                dock: match v.default_dock {
                    ide_core::presentation::Dock::Left => Dock::Left,
                    ide_core::presentation::Dock::Right => Dock::Right,
                    ide_core::presentation::Dock::Bottom => Dock::Bottom,
                },
                bar: false,
                declarative,
                icon: v.icon.as_deref().and_then(intern),
            })
        })
        .collect()
}

/// Set the contributed views of this thread's window (the host calls it
/// when the presentation registry changes).
pub fn set_contributed(views: Vec<ViewDef>) {
    CONTRIBUTED.with(|c| *c.borrow_mut() = views);
}

/// Every view this thread's window knows: [`VIEWS`], then the
/// contributed ones in the registry's order.
pub fn all_views() -> Vec<ViewDef> {
    let mut all = VIEWS.to_vec();
    CONTRIBUTED.with(|c| all.extend(c.borrow().iter().copied()));
    all
}

/// Every view, in default order. The ids are the WebView workbench's
/// (one layout file serves both); the titles, docks and bar entries are
/// the unified shell's (U4, U6, U8): Project, Search and Git at the top of
/// the left bar, Problems, Debug, Run and Terminal at its foot (they open
/// in the bottom dock), the AI assistant on the right bar. Views a
/// session cannot offer (no workspace, a missing capability, not built
/// natively yet) are filtered out by the caller's `available`.
pub const VIEWS: &[ViewDef] = &[
    view("explorer", "Project", Dock::Left, true),
    view("search", "Search", Dock::Left, true),
    view("vcs", "Version Control", Dock::Left, true),
    view("history", "Local History", Dock::Left, false),
    view("toolchains", "Development Environment", Dock::Left, false),
    view("tests", "Tests", Dock::Left, false),
    view("extensions", "Extensions", Dock::Left, false),
    view("notifications", "Notifications", Dock::Right, true),
    view("outline", "Structure", Dock::Right, true),
    view("preview", "Markdown Preview", Dock::Right, false),
    view("resources", "Resources", Dock::Right, false),
    view("dependencies", "Dependencies", Dock::Right, false),
    view("http", "HTTP Requests", Dock::Right, false),
    view("documentation", "Documentation", Dock::Right, false),
    view("hierarchy", "Hierarchy", Dock::Right, false),
    view("frameworks", "Frameworks", Dock::Right, false),
    view("queries", "LINQ Inspector", Dock::Right, false),
    view("architecture", "Architecture", Dock::Right, false),
    view("problems", "Problems", Dock::Bottom, true),
    view("debug", "Debug", Dock::Bottom, true),
    view("tasks", "Run", Dock::Bottom, true),
    view("terminal", "Terminal", Dock::Bottom, true),
    view("locations", "References", Dock::Bottom, false),
    view("output", "Output", Dock::Bottom, false),
    view("profiler", "Profiler", Dock::Bottom, false),
    view("refactoring", "Refactoring Preview", Dock::Bottom, false),
    view("services", "Services", Dock::Bottom, false),
];

/// Views of the native window itself, which the core's presentation
/// registry does not list (the WebView workbench has none of them): always
/// offered. The notification centre (UI-006) reads the core's notification
/// service but is the window's own tool window; so is the Extensions view
/// (EM-005), over the core's extension view model.
pub const WINDOW_VIEWS: &[&str] = &["notifications", "extensions"];

/// Views of the native window offered only with a workspace open: the
/// Version Control tool window (NF-019) reads the core's repositories.
pub const WORKSPACE_WINDOW_VIEWS: &[&str] = &["vcs"];

/// The native shell's first layout (U4 sizes; the bottom dock opens on
/// Problems). Used when a workspace has no layout of its own yet, that is
/// when the stored one is still the core's default.
pub fn native_default() -> WorkbenchLayout {
    WorkbenchLayout {
        sidebar_width: 260,
        right_width: 305,
        panel_height: 230,
        panel_activity: "problems".into(),
        right_activity: "notifications".into(),
        ..WorkbenchLayout::default()
    }
}

/// The AI tool window of NF-020 (`ai`), retired by AW-009: its chat moved
/// into conversation tabs and its agent into the Agents window, so a
/// stored layout that names it names the Agents window instead.
pub const RETIRED_AI_VIEW: &str = "ai";

/// Rename the retired `ai` view to the Agents window wherever a stored
/// layout names it (its dock, order, bar choice and the shown view).
/// Returns whether anything changed.
pub fn migrate_retired_views(layout: &mut WorkbenchLayout) -> bool {
    let to = ide_core::ai_workbench::AGENTS_VIEW;
    let mut changed = false;
    for active in [
        &mut layout.activity,
        &mut layout.right_activity,
        &mut layout.panel_activity,
    ] {
        if active == RETIRED_AI_VIEW {
            *active = to.to_owned();
            changed = true;
        }
    }
    if let Some(dock) = layout.docks.remove(RETIRED_AI_VIEW) {
        layout.docks.entry(to.to_owned()).or_insert(dock);
        changed = true;
    }
    if let Some(on) = layout.bar.remove(RETIRED_AI_VIEW) {
        layout.bar.entry(to.to_owned()).or_insert(on);
        changed = true;
    }
    if let Some(i) = layout.order.iter().position(|id| id == RETIRED_AI_VIEW) {
        if layout.order.iter().any(|id| id == to) {
            layout.order.remove(i);
        } else {
            layout.order[i] = to.to_owned();
        }
        changed = true;
    }
    changed
}

/// Whether `id` sits on its activity bar: the user's choice stored in
/// the layout (`WorkbenchLayout::bar`, NF-R4), else [`ViewDef::bar`].
pub fn on_bar(layout: &WorkbenchLayout, id: &str) -> bool {
    layout
        .bar
        .get(id)
        .copied()
        .unwrap_or_else(|| view_def(id).is_some_and(|v| v.bar))
}

/// Put `id` on its bar (`true`) or take it off. A choice equal to the
/// default is dropped; at most [`ide_core::config::MAX_LAYOUT_VIEWS`]
/// choices are kept.
pub fn set_on_bar(layout: &mut WorkbenchLayout, id: &str, on: bool) {
    if view_def(id).is_some_and(|v| v.bar == on) {
        layout.bar.remove(id);
    } else if layout.bar.contains_key(id) || layout.bar.len() < ide_core::config::MAX_LAYOUT_VIEWS {
        layout.bar.insert(id.into(), on);
    }
}

/// The entries of the two activity bars.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityBars {
    /// Left bar, top group: views of the left tool window.
    pub left: Vec<ViewDef>,
    /// Left bar, bottom group: views of the bottom dock.
    pub bottom: Vec<ViewDef>,
    /// Right bar: views of the right tool window.
    pub right: Vec<ViewDef>,
}

/// The views on `dock`'s bar group: the ones the user keeps there, plus
/// the dock's current view (whatever is open can always be closed from
/// its bar), in the dock's order.
pub fn bar_entries(
    layout: &WorkbenchLayout,
    dock: Dock,
    available: &dyn Fn(&str) -> bool,
) -> Vec<ViewDef> {
    // The view the dock shows, or would show again when expanded.
    let current = if dock_visible(layout, dock) {
        active_in(layout, dock, available)
    } else {
        Some(active_ref(layout, dock))
    };
    views_in(layout, dock, available)
        .into_iter()
        .filter(|v| on_bar(layout, v.id) || current == Some(v.id))
        .collect()
}

pub fn activity_bars(layout: &WorkbenchLayout, available: &dyn Fn(&str) -> bool) -> ActivityBars {
    ActivityBars {
        left: bar_entries(layout, Dock::Left, available),
        bottom: bar_entries(layout, Dock::Bottom, available),
        right: bar_entries(layout, Dock::Right, available),
    }
}

pub fn view_def(id: &str) -> Option<ViewDef> {
    VIEWS
        .iter()
        .find(|v| v.id == id)
        .copied()
        .or_else(|| CONTRIBUTED.with(|c| c.borrow().iter().find(|v| v.id == id).copied()))
}

pub fn dock_of(layout: &WorkbenchLayout, id: &str) -> Dock {
    layout
        .docks
        .get(id)
        .and_then(|d| Dock::from_name(d))
        .or_else(|| view_def(id).map(|v| v.dock))
        .unwrap_or(Dock::Left)
}

/// Views in `dock`, in the user's order, then the default order.
pub fn views_in(
    layout: &WorkbenchLayout,
    dock: Dock,
    available: &dyn Fn(&str) -> bool,
) -> Vec<ViewDef> {
    let all = all_views();
    let rank = |id: &str| match layout.order.iter().position(|o| o == id) {
        Some(i) => i,
        None => layout.order.len() + all.iter().position(|v| v.id == id).unwrap_or(0),
    };
    let mut views: Vec<_> = all
        .iter()
        .filter(|v| available(v.id) && dock_of(layout, v.id) == dock)
        .copied()
        .collect();
    views.sort_by_key(|v| rank(v.id));
    views
}

fn active_mut(layout: &mut WorkbenchLayout, dock: Dock) -> &mut String {
    match dock {
        Dock::Left => &mut layout.activity,
        Dock::Right => &mut layout.right_activity,
        Dock::Bottom => &mut layout.panel_activity,
    }
}

fn active_ref(layout: &WorkbenchLayout, dock: Dock) -> &str {
    match dock {
        Dock::Left => &layout.activity,
        Dock::Right => &layout.right_activity,
        Dock::Bottom => &layout.panel_activity,
    }
}

fn visible_mut(layout: &mut WorkbenchLayout, dock: Dock) -> &mut bool {
    match dock {
        Dock::Left => &mut layout.sidebar_visible,
        Dock::Right => &mut layout.right_visible,
        Dock::Bottom => &mut layout.panel_visible,
    }
}

fn visible_ref(layout: &WorkbenchLayout, dock: Dock) -> bool {
    match dock {
        Dock::Left => layout.sidebar_visible,
        Dock::Right => layout.right_visible,
        Dock::Bottom => layout.panel_visible,
    }
}

pub fn dock_visible(layout: &WorkbenchLayout, dock: Dock) -> bool {
    !layout.zen && visible_ref(layout, dock)
}

/// The view a dock shows: its stored one if still there, else its first.
pub fn active_in(
    layout: &WorkbenchLayout,
    dock: Dock,
    available: &dyn Fn(&str) -> bool,
) -> Option<&'static str> {
    let views = views_in(layout, dock, available);
    let stored = active_ref(layout, dock);
    views
        .iter()
        .find(|v| v.id == stored)
        .or(views.first())
        .map(|v| v.id)
}

/// Whether `id` is on screen.
pub fn is_shown(layout: &WorkbenchLayout, id: &str, available: &dyn Fn(&str) -> bool) -> bool {
    let dock = dock_of(layout, id);
    dock_visible(layout, dock) && active_in(layout, dock, available) == Some(id)
}

/// Show `id` in its dock (leaving distraction-free mode).
pub fn show_view(layout: &mut WorkbenchLayout, id: &str) {
    let dock = dock_of(layout, id);
    *active_mut(layout, dock) = id.into();
    *visible_mut(layout, dock) = true;
    layout.zen = false;
}

/// The rail button: show `id`, or collapse its dock when it is shown.
pub fn toggle_view(layout: &mut WorkbenchLayout, id: &str, available: &dyn Fn(&str) -> bool) {
    if is_shown(layout, id, available) {
        let dock = dock_of(layout, id);
        *visible_mut(layout, dock) = false;
    } else {
        show_view(layout, id);
    }
}

pub fn toggle_dock(layout: &mut WorkbenchLayout, dock: Dock) {
    if layout.zen {
        layout.zen = false;
        *visible_mut(layout, dock) = true;
    } else {
        let v = visible_mut(layout, dock);
        *v = !*v;
    }
}

/// Move `id` to `dock` and show it there. Its old dock shows another view.
pub fn move_view(layout: &mut WorkbenchLayout, id: &str, dock: Dock) {
    if view_def(id).is_some_and(|v| v.dock == dock) {
        layout.docks.remove(id);
    } else {
        layout.docks.insert(id.into(), dock.name().into());
    }
    *active_mut(layout, dock) = id.into();
    *visible_mut(layout, dock) = true;
    layout.zen = false;
}

/// Move `id` one place up (-1) or down (1) among the views of its dock.
/// False when it cannot move.
pub fn reorder_view(
    layout: &mut WorkbenchLayout,
    id: &str,
    delta: isize,
    available: &dyn Fn(&str) -> bool,
) -> bool {
    let mut ids: Vec<&str> = views_in(layout, dock_of(layout, id), available)
        .iter()
        .map(|v| v.id)
        .collect();
    let Some(i) = ids.iter().position(|v| *v == id) else {
        return false;
    };
    let j = i as isize + delta;
    if j < 0 || j as usize >= ids.len() {
        return false;
    }
    let moved = ids.remove(i);
    ids.insert(j as usize, moved);
    // The dock's order goes first; other stored ids keep theirs after it.
    let mut order: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
    order.extend(
        layout
            .order
            .iter()
            .filter(|o| !ids.contains(&o.as_str()))
            .cloned(),
    );
    layout.order = order;
    true
}

/// Back to the default places, sizes kept.
pub fn reset_layout(layout: &mut WorkbenchLayout) {
    let defaults = native_default();
    layout.docks.clear();
    layout.order.clear();
    layout.bar.clear();
    layout.zen = false;
    layout.toolbar.clear();
    layout.sidebar_visible = true;
    layout.right_visible = false;
    layout.panel_visible = false;
    layout.activity = defaults.activity;
    layout.right_activity = defaults.right_activity;
    layout.panel_activity = defaults.panel_activity;
}

/// Collapse the dock showing `id`.
pub fn hide_view(layout: &mut WorkbenchLayout, id: &str) {
    let dock = dock_of(layout, id);
    *visible_mut(layout, dock) = false;
}

/// What the host does with one shown view this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub id: &'static str,
    pub dock: Dock,
    /// First time shown: construct it.
    pub build: bool,
    /// Changed while hidden or since the last frame: pull its data again.
    pub refresh: bool,
}

/// Counters of one view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewCounters {
    pub builds: u64,
    pub refreshes: u64,
    /// Changes that arrived while hidden (coalesced into one refresh).
    pub deferred: u64,
}

/// Lazily built views. A view is built the first time it is shown; a
/// change to a hidden view only marks it stale (bounded: one flag per
/// view), and it pulls once when shown again. Nothing runs for a view that
/// was never shown.
#[derive(Debug, Default)]
pub struct ViewSet {
    built: BTreeSet<&'static str>,
    stale: BTreeSet<&'static str>,
    counters: BTreeMap<&'static str, ViewCounters>,
}

impl ViewSet {
    /// The views on screen this frame, building and refreshing as needed.
    pub fn frame(
        &mut self,
        layout: &WorkbenchLayout,
        available: &dyn Fn(&str) -> bool,
    ) -> Vec<Shown> {
        let mut shown = Vec::new();
        for dock in Dock::ALL {
            if !dock_visible(layout, dock) {
                continue;
            }
            let Some(id) = active_in(layout, dock, available) else {
                continue;
            };
            let build = self.built.insert(id);
            let refresh = !build && self.stale.remove(id);
            let c = self.counters.entry(id).or_default();
            if build {
                c.builds += 1;
                self.stale.remove(id);
            }
            if refresh {
                c.refreshes += 1;
            }
            shown.push(Shown {
                id,
                dock,
                build,
                refresh,
            });
        }
        shown
    }

    /// The core changed what `id` shows. A built view is marked stale and
    /// refreshes when next drawn; one never built ignores it (it pulls
    /// everything when built).
    pub fn invalidate(&mut self, id: &str) {
        let Some(id) = self.built.get(id).copied() else {
            return;
        };
        if !self.stale.insert(id) {
            return;
        }
        self.counters.entry(id).or_default().deferred += 1;
    }

    /// Every built view pulls again (`Resync`).
    pub fn invalidate_all(&mut self) {
        let built: Vec<_> = self.built.iter().copied().collect();
        for id in built {
            self.invalidate(id);
        }
    }

    /// Drop a hidden view's state (the host frees it); it is built again
    /// when shown.
    pub fn release(&mut self, id: &str) {
        self.built.remove(id);
        self.stale.remove(id);
    }

    pub fn is_built(&self, id: &str) -> bool {
        self.built.contains(id)
    }

    pub fn counters(&self, id: &str) -> ViewCounters {
        self.counters.get(id).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> WorkbenchLayout {
        WorkbenchLayout::default()
    }
    fn all(_: &str) -> bool {
        true
    }
    fn ids(views: Vec<ViewDef>) -> Vec<&'static str> {
        views.iter().map(|v| v.id).collect()
    }

    #[test]
    fn places_views_by_default_and_lists_them_in_order() {
        let l = base();
        assert_eq!(
            ids(views_in(&l, Dock::Left, &all)),
            [
                "explorer",
                "search",
                "vcs",
                "history",
                "toolchains",
                "tests",
                "extensions"
            ]
        );
        assert_eq!(
            ids(views_in(&l, Dock::Right, &all)),
            [
                "notifications",
                "outline",
                "preview",
                "resources",
                "dependencies",
                "http",
                "documentation",
                "hierarchy",
                "frameworks",
                "queries",
                "architecture"
            ]
        );
        assert_eq!(
            ids(views_in(&l, Dock::Bottom, &|id| id != "terminal")),
            [
                "problems",
                "debug",
                "tasks",
                "locations",
                "output",
                "profiler",
                "refactoring",
                "services"
            ]
        );
    }

    #[test]
    fn rails_collapse_independently() {
        let mut l = base();
        toggle_view(&mut l, "outline", &all);
        assert!(l.right_visible && l.sidebar_visible);
        toggle_view(&mut l, "explorer", &all);
        assert!(!l.sidebar_visible);
        assert!(is_shown(&l, "outline", &all));
        toggle_view(&mut l, "search", &all);
        assert!(is_shown(&l, "search", &all) && l.sidebar_visible);
    }

    #[test]
    fn moves_a_view_to_another_dock_and_back_to_its_default() {
        let mut l = base();
        move_view(&mut l, "history", Dock::Right);
        assert_eq!(dock_of(&l, "history"), Dock::Right);
        assert!(is_shown(&l, "history", &all));
        assert_eq!(active_in(&l, Dock::Left, &all), Some("explorer"));
        move_view(&mut l, "terminal", Dock::Left);
        assert!(ids(views_in(&l, Dock::Left, &all)).contains(&"terminal"));
        move_view(&mut l, "history", Dock::Left);
        assert_eq!(
            l.docks.iter().collect::<Vec<_>>(),
            [(&"terminal".to_string(), &"left".to_string())]
        );
    }

    #[test]
    fn a_dock_whose_view_moved_away_shows_its_first_view() {
        let mut l = WorkbenchLayout {
            activity: "search".into(),
            ..base()
        };
        move_view(&mut l, "search", Dock::Bottom);
        assert_eq!(active_in(&l, Dock::Left, &all), Some("explorer"));
        let l = WorkbenchLayout {
            activity: "debug".into(),
            ..base()
        };
        assert_eq!(
            active_in(&l, Dock::Left, &|id| id != "debug"),
            Some("explorer")
        );
    }

    #[test]
    fn reorders_within_a_dock_and_keeps_other_stored_orders() {
        let mut l = base();
        assert!(reorder_view(&mut l, "search", -1, &all));
        assert_eq!(
            ids(views_in(&l, Dock::Left, &all)),
            [
                "search",
                "explorer",
                "vcs",
                "history",
                "toolchains",
                "tests",
                "extensions"
            ]
        );
        assert!(reorder_view(&mut l, "output", -1, &all));
        assert_eq!(
            ids(views_in(&l, Dock::Bottom, &all))[4..],
            ["output", "locations", "profiler", "refactoring", "services"]
        );
        assert_eq!(views_in(&l, Dock::Left, &all)[0].id, "search");
        let before = l.clone();
        assert!(!reorder_view(&mut l, "search", -1, &all));
        assert_eq!(l, before);
    }

    #[test]
    fn distraction_free_hides_every_dock_until_one_is_shown_and_reset_restores_defaults() {
        let mut l = WorkbenchLayout {
            panel_visible: true,
            zen: true,
            ..base()
        };
        assert!(!is_shown(&l, "explorer", &all));
        show_view(&mut l, "terminal");
        assert!(!l.zen);
        assert!(is_shown(&l, "terminal", &all));
        l.zen = true;
        toggle_dock(&mut l, Dock::Right);
        assert!(!l.zen);
        assert!(l.right_visible);
        l.docks.insert("outline".into(), "left".into());
        l.order = vec!["outline".into()];
        l.sidebar_width = 300;
        reset_layout(&mut l);
        assert_eq!(dock_of(&l, "outline"), Dock::Right);
        assert_eq!(l.sidebar_width, 300, "sizes are kept");
        hide_view(&mut l, "explorer");
        assert!(!l.sidebar_visible);
    }

    #[test]
    fn a_hidden_view_builds_nothing_and_refreshes_once_when_shown() {
        let mut l = base();
        let mut set = ViewSet::default();
        let shown = set.frame(&l, &all);
        assert_eq!(
            shown,
            [Shown {
                id: "explorer",
                dock: Dock::Left,
                build: true,
                refresh: false
            }]
        );
        // Never shown: built nothing, changes ignored.
        set.invalidate("problems");
        set.invalidate("terminal");
        assert_eq!(set.counters("problems"), ViewCounters::default());
        assert!(!set.is_built("terminal"));
        // Show search, then hide it again behind explorer.
        show_view(&mut l, "search");
        set.frame(&l, &all);
        show_view(&mut l, "explorer");
        for _ in 0..5 {
            set.invalidate("search");
        }
        for _ in 0..3 {
            set.frame(&l, &all);
        }
        let c = set.counters("search");
        assert_eq!((c.builds, c.refreshes, c.deferred), (1, 0, 1));
        show_view(&mut l, "search");
        let shown = set.frame(&l, &all);
        assert!(shown[0].refresh && !shown[0].build);
        set.frame(&l, &all);
        assert_eq!(set.counters("search").refreshes, 1);
        // Released views are built again.
        set.release("explorer");
        show_view(&mut l, "explorer");
        assert!(set.frame(&l, &all)[0].build);
        assert_eq!(set.counters("explorer").builds, 2);
        // Distraction-free: nothing is drawn.
        l.zen = true;
        assert!(set.frame(&l, &all).is_empty());
    }

    #[test]
    fn the_bars_hold_the_unified_groups_and_whatever_a_dock_shows() {
        let l = native_default();
        let b = activity_bars(&l, &all);
        assert_eq!(ids(b.left), ["explorer", "search", "vcs"]);
        assert_eq!(ids(b.bottom), ["problems", "debug", "tasks", "terminal"]);
        assert_eq!(ids(b.right), ["notifications", "outline"]);
        // Views not built natively yet are absent, not disabled.
        let b = activity_bars(&l, &|id| id != "debug" && id != "notifications");
        assert_eq!(ids(b.bottom), ["problems", "tasks", "terminal"]);
        assert_eq!(ids(b.right), ["outline"]);
    }

    #[test]
    fn the_user_chooses_what_sits_on_a_bar_and_reset_restores_it() {
        let mut l = native_default();
        set_on_bar(&mut l, "history", true);
        set_on_bar(&mut l, "search", false);
        assert_eq!(l.bar.len(), 2);
        assert_eq!(
            ids(bar_entries(&l, Dock::Left, &all)),
            ["explorer", "vcs", "history"]
        );
        // Shown means on the bar, so it can be closed from there.
        show_view(&mut l, "search");
        assert_eq!(
            ids(bar_entries(&l, Dock::Left, &all)),
            ["explorer", "search", "vcs", "history"]
        );
        toggle_view(&mut l, "search", &all);
        assert!(
            !l.sidebar_visible,
            "collapsed, its entry stays to reopen it"
        );
        assert!(ids(bar_entries(&l, Dock::Left, &all)).contains(&"search"));
        // Setting a default again drops the choice (bounded state).
        set_on_bar(&mut l, "search", true);
        set_on_bar(&mut l, "history", false);
        assert!(l.bar.is_empty());
        for i in 0..200 {
            set_on_bar(&mut l, &format!("x{i}"), true);
        }
        assert_eq!(l.bar.len(), ide_core::config::MAX_LAYOUT_VIEWS);
        reset_layout(&mut l);
        assert!(l.bar.is_empty());
        // A view moved to the right shows on the right bar.
        move_view(&mut l, "output", Dock::Right);
        assert!(ids(bar_entries(&l, Dock::Right, &all)).contains(&"output"));
    }

    #[test]
    fn the_native_default_has_the_unified_sizes_and_reset_keeps_sizes() {
        let l = native_default();
        assert_eq!(
            (l.sidebar_width, l.right_width, l.panel_height),
            (260, 305, 230)
        );
        assert_eq!(l.clone().clamped(), l, "within the core's bounds");
        assert!(l.sidebar_visible && !l.right_visible && !l.panel_visible);
        let mut m = WorkbenchLayout {
            panel_activity: "output".into(),
            sidebar_width: 400,
            ..l
        };
        reset_layout(&mut m);
        assert_eq!(m.panel_activity, "problems");
        assert_eq!(m.sidebar_width, 400);
    }

    #[test]
    fn a_stored_ai_view_becomes_the_agents_window() {
        let to = ide_core::ai_workbench::AGENTS_VIEW;
        let mut l = native_default();
        assert!(!migrate_retired_views(&mut l), "nothing to change");
        l.right_activity = "ai".into();
        l.docks.insert("ai".into(), "left".into());
        l.bar.insert("ai".into(), false);
        l.order = vec!["explorer".into(), "ai".into()];
        assert!(migrate_retired_views(&mut l));
        assert_eq!(l.right_activity, to);
        assert_eq!(l.docks.get(to).map(String::as_str), Some("left"));
        assert_eq!(l.bar.get(to), Some(&false));
        assert_eq!(l.order, ["explorer", to]);
        assert!(!l.docks.contains_key("ai") && !l.bar.contains_key("ai"));
        // A layout that already places the Agents window keeps that.
        let mut l = native_default();
        l.order = vec!["ai".into(), to.into()];
        l.docks.insert(to.into(), "bottom".into());
        l.docks.insert("ai".into(), "left".into());
        migrate_retired_views(&mut l);
        assert_eq!(l.order, [to]);
        assert_eq!(l.docks.get(to).map(String::as_str), Some("bottom"));
        assert!(view_def("ai").is_none(), "the view is gone");
    }
}
