//! Where each view lives: the left and right side bars and the bottom
//! panel, over the core's stored `WorkbenchLayout` (kept per workspace by
//! [`super::layouts`]). A port of the WebView workbench's `dock.ts` with
//! the same rules, plus [`ViewSet`]: views are built lazily, only when
//! shown, and a hidden view does no work (its counters prove it).
//!
//! Adapter: [`VIEWS`] is a static table until the presentation registry
//! (PF-010) lists views; then the table becomes the registry's first-party
//! entries and this module only places them.

use std::collections::{BTreeMap, BTreeSet};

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
}

const fn view(id: &'static str, title: &'static str, dock: Dock) -> ViewDef {
    ViewDef { id, title, dock }
}

/// Every view, in default order (the WebView workbench's list). Views a
/// session cannot offer (no workspace, a missing capability) are filtered
/// out by the caller's `available`.
pub const VIEWS: &[ViewDef] = &[
    view("explorer", "Explorer", Dock::Left),
    view("search", "Search", Dock::Left),
    view("debug", "Run and Debug", Dock::Left),
    view("history", "Local History", Dock::Left),
    view("outline", "Outline", Dock::Left),
    view("toolchains", "Development Environment", Dock::Left),
    view("ai", "AI", Dock::Right),
    view("preview", "Markdown Preview", Dock::Right),
    view("problems", "Problems", Dock::Bottom),
    view("locations", "References", Dock::Bottom),
    view("tasks", "Tasks", Dock::Bottom),
    view("terminal", "Terminal", Dock::Bottom),
    view("output", "Output", Dock::Bottom),
];

pub fn view_def(id: &str) -> Option<&'static ViewDef> {
    VIEWS.iter().find(|v| v.id == id)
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
) -> Vec<&'static ViewDef> {
    let rank = |id: &str| match layout.order.iter().position(|o| o == id) {
        Some(i) => i,
        None => layout.order.len() + VIEWS.iter().position(|v| v.id == id).unwrap_or(0),
    };
    let mut views: Vec<_> = VIEWS
        .iter()
        .filter(|v| available(v.id) && dock_of(layout, v.id) == dock)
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
    let defaults = WorkbenchLayout::default();
    layout.docks.clear();
    layout.order.clear();
    layout.zen = false;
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
    fn ids(views: Vec<&'static ViewDef>) -> Vec<&'static str> {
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
                "debug",
                "history",
                "outline",
                "toolchains"
            ]
        );
        assert_eq!(ids(views_in(&l, Dock::Right, &all)), ["ai", "preview"]);
        assert_eq!(
            ids(views_in(&l, Dock::Bottom, &|id| id != "terminal")),
            ["problems", "locations", "tasks", "output"]
        );
    }

    #[test]
    fn rails_collapse_independently() {
        let mut l = base();
        toggle_view(&mut l, "ai", &all);
        assert!(l.right_visible && l.sidebar_visible);
        toggle_view(&mut l, "explorer", &all);
        assert!(!l.sidebar_visible);
        assert!(is_shown(&l, "ai", &all));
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
                "debug",
                "history",
                "outline",
                "toolchains"
            ]
        );
        assert!(reorder_view(&mut l, "output", -1, &all));
        assert_eq!(
            ids(views_in(&l, Dock::Bottom, &all))[3..],
            ["output", "terminal"]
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
        l.docks.insert("ai".into(), "left".into());
        l.order = vec!["ai".into()];
        l.sidebar_width = 300;
        reset_layout(&mut l);
        assert_eq!(dock_of(&l, "ai"), Dock::Right);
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
}
